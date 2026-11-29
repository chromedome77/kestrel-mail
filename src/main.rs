#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod classify;
mod commands;
mod db;
mod demo;
mod imap_sync;
mod links;
mod mailparse;
mod oauth;
mod secrets;
mod smtp;
mod storage;

use rusqlite::Connection;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Mutex, MutexGuard, OnceLock};
use std::time::Instant;
use tauri::Emitter;

pub struct AppState {
    db: Mutex<Connection>,
    pub workers: Mutex<HashMap<i64, mpsc::Sender<imap_sync::Job>>>,
    pub tokens: Mutex<HashMap<i64, (String, Instant)>>,
    pub saved_files: Mutex<Vec<PathBuf>>,
    pub picked_files: Mutex<Vec<PathBuf>>,
    pub app: OnceLock<tauri::AppHandle>,
    pub db_path: PathBuf,
    /// Running the throwaway sample mailbox (`--demo`), which is never encrypted.
    pub demo: bool,
    /// The latest sync state and download progress of each account. The first sync starts before the
    /// window is ready to hear about it, so the window asks for these when it opens.
    pub sync_seen: Mutex<HashMap<i64, serde_json::Value>>,
}

impl AppState {
    pub fn db(&self) -> MutexGuard<'_, Connection> {
        self.db.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn emit(&self, event: &str, payload: serde_json::Value) {
        if event == "sync-state" || event == "sync-progress" {
            if let Some(id) = payload["account"].as_i64() {
                let mut seen = self.sync_seen.lock().unwrap_or_else(|p| p.into_inner());
                let e = seen.entry(id).or_insert_with(|| serde_json::json!({"state": null, "progress": null}));
                if event == "sync-progress" {
                    e["progress"] = payload.clone();
                } else {
                    // A finished or failed sync ends its download.
                    if payload["state"] != "syncing" {
                        e["progress"] = serde_json::Value::Null;
                    }
                    e["state"] = payload.clone();
                }
            }
        }
        if let Some(app) = self.app.get() {
            let _ = app.emit(event, payload);
        }
    }

    pub fn job(&self, account_id: i64, job: imap_sync::Job) {
        if let Some(tx) = self.workers.lock().unwrap().get(&account_id) {
            let _ = tx.send(job);
        }
    }
}

fn data_dir(demo: bool) -> PathBuf {
    let base = dirs::data_local_dir().unwrap_or_else(|| PathBuf::from(".")).join("KestrelMail");
    let dir = if demo { base.join("demo") } else { base };
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn main() {
    // `--demo` opens a throwaway sample mailbox kept apart from real data.
    let demo = std::env::args().any(|a| a == "--demo");
    let dir = data_dir(demo);
    let _ = std::fs::write(data_dir(false).join("app.pid"), std::process::id().to_string());

    let db_path = dir.join("mail.db");
    if demo {
        for ext in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(dir.join(format!("mail.db{ext}")));
        }
    }
    // Undo the Windows file encryption earlier builds applied, before the database is opened.
    let base = data_dir(false);
    storage::undo_efs(&base);
    storage::undo_efs(&base.join("demo"));
    // `--recovery-key KEY` unlocks an encrypted mailbox whose key is no longer in Credential Manager.
    let args: Vec<String> = std::env::args().collect();
    let recovery = args.windows(2).find(|w| w[0] == "--recovery-key").map(|w| w[1].clone());
    let conn = if demo {
        Connection::open(&db_path).expect("open database")
    } else {
        match storage::open_mail(&db_path, recovery.as_deref()) {
            Ok(c) => c,
            Err(e) => {
                rfd::MessageDialog::new()
                    .set_level(rfd::MessageLevel::Error)
                    .set_title("Kestrel Mail cannot open your mail")
                    .set_description(format!("{e:#}"))
                    .set_buttons(rfd::MessageButtons::Ok)
                    .show();
                return;
            }
        }
    };
    db::init(&conn).expect("create database");
    links::seed(&conn).expect("load known link domains");
    if demo {
        demo::seed(&conn).expect("seed demo mailbox");
    }
    let accounts = db::accounts(&conn).unwrap_or_default();

    let state = Arc::new(AppState {
        db: Mutex::new(conn),
        workers: Mutex::new(HashMap::new()),
        tokens: Mutex::new(HashMap::new()),
        saved_files: Mutex::new(Vec::new()),
        picked_files: Mutex::new(Vec::new()),
        app: OnceLock::new(),
        db_path: db_path.clone(),
        demo,
        sync_seen: Mutex::new(HashMap::new()),
    });

    // Mail downloaded before search existed is indexed in the background, a little at a time, so the
    // window stays responsive.
    let indexer = state.clone();
    std::thread::spawn(move || {
        let mut after = 0;
        loop {
            let step = db::backfill_index(&indexer.db(), after, 100);
            match step {
                Ok((n, last)) if n > 0 => after = last,
                _ => break,
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
    });

    let setup_state = state.clone();
    tauri::Builder::default()
        .manage(state)
        .setup(move |app| {
            let _ = setup_state.app.set(app.handle().clone());
            for a in accounts.iter().filter(|a| a.auth != "demo") {
                let tx = imap_sync::spawn(setup_state.clone(), a.id);
                let _ = tx.send(imap_sync::Job::SyncAll);
                setup_state.workers.lock().unwrap().insert(a.id, tx);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::bootstrap,
            commands::print_view,
            commands::set_setting,
            commands::add_account,
            commands::add_demo_account,
            commands::remove_account,
            commands::list_folders,
            commands::create_folder,
            commands::delete_folder,
            commands::list_messages,
            commands::get_message,
            commands::set_flag,
            commands::set_pinned,
            commands::move_messages,
            commands::trash_messages,
            commands::mark_spam,
            commands::not_spam,
            commands::sync_now,
            commands::load_older,
            commands::send_mail,
            commands::pick_files,
            commands::save_attachment,
            commands::reveal_file,
            commands::open_link,
            commands::list_senders,
            commands::get_sender,
            commands::save_sender,
            commands::set_sender_status,
            commands::sender_mail,
            commands::set_file_rule,
            commands::list_rules,
            commands::add_rule,
            commands::remove_rule,
            commands::dashboard,
            commands::rdap_lookup,
            commands::pooled_summary,
            commands::inspect_link,
            commands::save_draft,
            commands::list_drafts,
            commands::delete_draft,
            commands::storage_status,
            commands::recovery_key,
            commands::encrypt_storage,
            commands::list_subscriptions,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Kestrel Mail");
}

#[cfg(test)]
mod network_boundary {
    /// The app may only talk to: your mail servers (imap_sync, smtp), the Google/Microsoft sign-in
    /// endpoints (oauth), and the opt-in registry lookup (commands). This fails if network code
    /// appears anywhere else, so a new outbound connection cannot be added without being noticed.
    #[test]
    fn only_known_files_open_connections() {
        let files = [
            ("classify.rs", include_str!("classify.rs")), ("commands.rs", include_str!("commands.rs")), ("db.rs", include_str!("db.rs")),
            ("demo.rs", include_str!("demo.rs")), ("imap_sync.rs", include_str!("imap_sync.rs")), ("links.rs", include_str!("links.rs")),
            ("mailparse.rs", include_str!("mailparse.rs")), ("oauth.rs", include_str!("oauth.rs")), ("secrets.rs", include_str!("secrets.rs")),
            ("smtp.rs", include_str!("smtp.rs")), ("storage.rs", include_str!("storage.rs")),
        ];
        let uses = |needle: &str| -> Vec<&str> { files.iter().filter(|(_, src)| src.contains(needle)).map(|(n, _)| *n).collect() };
        assert_eq!(uses(concat!("ureq", "::")), ["commands.rs", "oauth.rs"]);
        assert_eq!(uses(concat!("TcpStream", "::connect")), ["imap_sync.rs"]);
        assert_eq!(uses(concat!("SmtpTransport", "::")), ["smtp.rs"]);
        // The single third-party request sits behind the setting.
        let c = include_str!("commands.rs");
        let lookup = c.find("pub fn rdap_lookup").unwrap();
        let gate = c[lookup..].find("online_lookups").unwrap();
        let request = c[lookup..].find(concat!("ureq", "::")).unwrap();
        assert!(gate < request);
    }
}
