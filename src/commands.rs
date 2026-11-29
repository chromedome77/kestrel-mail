//! Everything the UI can ask the backend to do.

use crate::classify::{self, Ctx, Hist, Trust};
use crate::db::{self, Account, Folder, Msg, SenderMeta};
use crate::imap_sync::{self, Job};
use crate::{demo, links, mailparse, oauth, secrets, smtp, AppState};
use anyhow::{anyhow, bail, Result};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

type St<'a> = tauri::State<'a, Arc<AppState>>;
type R<T> = Result<T, String>;

fn err(e: anyhow::Error) -> String {
    format!("{e:#}")
}

// ---------- shared view helpers ----------

#[derive(Serialize, Clone)]
pub struct Avatar {
    image: String,
    icon: String,
    color: String,
    initials: String,
}

const PALETTE: &[&str] = &["#5b5bd6", "#0e8fd6", "#12a594", "#d97706", "#d6409f", "#8e4ec6", "#e5484d", "#30a46c", "#5f6b7a"];

fn avatar(meta: Option<&SenderMeta>, trust: &Trust, name: &str, addr: &str) -> Avatar {
    let source = if name.trim().is_empty() { addr } else { name };
    let mut initials: String = source.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).take(2).filter_map(|w| w.chars().next()).collect::<String>().to_uppercase();
    if initials.is_empty() {
        initials = "?".into();
    }
    let hash = addr.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32));
    let mut a = Avatar { image: String::new(), icon: trust.icon.clone().unwrap_or_default(), color: PALETTE[hash as usize % PALETTE.len()].to_string(), initials };
    if let Some(m) = meta {
        if !m.color.is_empty() {
            a.color = m.color.clone();
        }
        if !m.icon.is_empty() {
            a.icon = m.icon.clone();
        }
        a.image = m.image.clone();
    }
    a
}

#[derive(Serialize, Clone)]
pub struct MsgOut {
    id: i64,
    account_id: i64,
    account: String,
    folder_id: i64,
    folder: String,
    folder_role: String,
    from_name: String,
    from_addr: String,
    to: String,
    subject: String,
    snippet: String,
    date: i64,
    seen: bool,
    flagged: bool,
    answered: bool,
    pinned: bool,
    has_attach: bool,
    trackers: i64,
    trust: Trust,
    avatar: Avatar,
}

struct View {
    ctx: Ctx,
    metas: HashMap<String, SenderMeta>,
    folders: HashMap<i64, Folder>,
    accounts: HashMap<i64, String>,
    hist: HashMap<String, Hist>,
}

impl View {
    fn load(conn: &rusqlite::Connection, account_id: i64) -> Result<View> {
        // Folders of every account are loaded so the pooled inbox can label rows from any of them.
        let _ = account_id;
        Ok(View {
            ctx: db::load_ctx(conn)?,
            metas: db::sender_metas(conn)?,
            folders: db::all_folders(conn)?.into_iter().map(|f| (f.id, f)).collect(),
            accounts: db::accounts(conn)?.into_iter().map(|a| (a.id, a.email)).collect(),
            hist: db::sender_history(conn)?,
        })
    }

    fn trust(&self, m: &Msg) -> Trust {
        let t = classify::classify_cached(&self.ctx, &m.from_name, &m.from_addr, m.auth);
        // A sender breaking their own pattern outranks everything except "blocked" and your own address.
        if t.level != "blocked" && !self.ctx.own.contains(&m.from_addr) {
            if let Some(a) = self.hist.get(&m.from_addr).and_then(|h| classify::alarm(h, m.auth, &m.from_addr, &m.reply_to)) {
                return a;
            }
        }
        t
    }

    fn out(&self, m: &Msg) -> MsgOut {
        self.out_with(m, self.trust(m))
    }

    fn out_with(&self, m: &Msg, trust: Trust) -> MsgOut {
        let f = self.folders.get(&m.folder_id);
        MsgOut {
            id: m.id,
            account_id: m.account_id,
            account: self.accounts.get(&m.account_id).cloned().unwrap_or_default(),
            folder_id: m.folder_id,
            folder: f.map(|f| f.name.clone()).unwrap_or_default(),
            folder_role: f.map(|f| f.role.clone()).unwrap_or_default(),
            avatar: avatar(self.metas.get(&m.from_addr), &trust, &m.from_name, &m.from_addr),
            from_name: m.from_name.clone(),
            from_addr: m.from_addr.clone(),
            to: m.to.clone(),
            subject: m.subject.clone(),
            snippet: m.snippet.clone(),
            date: m.date,
            seen: m.seen,
            flagged: m.flagged,
            answered: m.answered,
            pinned: m.pinned,
            has_attach: m.has_attach,
            trackers: m.trackers,
            trust,
        }
    }
}

fn is_demo(a: &Account) -> bool {
    a.auth == "demo"
}

// ---------- startup and settings ----------

const SETTING_KEYS: &[(&str, &str)] = &[("block_images", "1"), ("sync_minutes", "3"), ("junk_suspicious", "0"), ("junk_unverified", "0"), ("images_known", "1"), ("images_verified", "1"),("online_lookups", "0")];

#[tauri::command(async)]
pub fn bootstrap(state: St<'_>) -> R<Value> {
    (|| -> Result<Value> {
        let conn = state.db();
        let settings: BTreeMap<&str, String> = SETTING_KEYS.iter().map(|(k, d)| (*k, db::setting(&conn, k, d))).collect();
        let sync: Vec<Value> = state.sync_seen.lock().unwrap_or_else(|p| p.into_inner()).values().cloned().collect();
        // Accounts with nothing downloaded yet: the start-up screen waits for their first download.
        let empty: Vec<i64> = conn
            .prepare("SELECT id FROM accounts a WHERE auth<>'demo' AND NOT EXISTS(SELECT 1 FROM messages WHERE account_id=a.id)")?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(json!({"accounts": db::accounts(&conn)?, "settings": settings, "version": env!("CARGO_PKG_VERSION"), "sync": sync, "empty": empty}))
    })()
    .map_err(err)
}

#[tauri::command(async)]
pub fn set_setting(state: St<'_>, key: String, value: String) -> R<()> {
    if !SETTING_KEYS.iter().any(|(k, _)| *k == key) {
        return Err("Unknown setting".into());
    }
    db::set_setting(&state.db(), &key, &value).map_err(err)
}

// ---------- accounts ----------

#[derive(Deserialize)]
pub struct NewAccount {
    name: String,
    email: String,
    provider: String,
    imap_host: String,
    imap_port: u16,
    smtp_host: String,
    smtp_port: u16,
    auth: String,
    #[serde(default)]
    password: String,
    #[serde(default)]
    client_id: String,
    #[serde(default)]
    client_secret: String,
}

#[tauri::command(async)]
pub fn add_account(state: St<'_>, account: NewAccount) -> R<Account> {
    (|| -> Result<Account> {
        let email = account.email.trim().to_ascii_lowercase();
        if !email.contains('@') || email.contains(char::is_whitespace) {
            bail!("Enter a full email address");
        }
        let imap_host = account.imap_host.trim().to_ascii_lowercase();
        let smtp_host = account.smtp_host.trim().to_ascii_lowercase();
        if imap_host.is_empty() || smtp_host.is_empty() {
            bail!("Enter the incoming and outgoing mail servers");
        }
        if db::accounts(&state.db())?.iter().any(|a| a.email == email) {
            bail!("{email} has already been added");
        }
        let is_oauth = account.auth == "oauth";
        let client_id = account.client_id.trim().to_string();
        let client_secret = account.client_secret.trim().to_string();
        let mut refresh = String::new();
        let mut expires = 0;
        let secret = if is_oauth {
            if client_id.is_empty() {
                bail!("Browser sign-in needs a client ID. See the setup steps shown for this provider");
            }
            let t = oauth::authorize(&account.provider, &client_id, &client_secret, &email)?;
            refresh = t.refresh.unwrap_or_default();
            expires = t.expires_in;
            t.access
        } else {
            let p = if account.provider == "gmail" { account.password.replace(' ', "") } else { account.password.clone() };
            if p.is_empty() {
                bail!("Enter the password or app password");
            }
            p
        };
        imap_sync::test_login(&imap_host, account.imap_port, &email, &secret, is_oauth)?;

        let mut acct = Account { id: 0, email, name: account.name.trim().to_string(), provider: account.provider.clone(), imap_host, imap_port: account.imap_port, smtp_host, smtp_port: account.smtp_port, auth: if is_oauth { "oauth".into() } else { "password".into() }, oauth_client_id: client_id };
        acct.id = db::insert_account(&state.db(), &acct)?;
        let stored = if is_oauth {
            secrets::set(acct.id, "refresh", &refresh).and_then(|_| if client_secret.is_empty() { Ok(()) } else { secrets::set(acct.id, "client_secret", &client_secret) })
        } else {
            secrets::set(acct.id, "password", &secret)
        };
        if let Err(e) = stored {
            db::delete_account(&state.db(), acct.id)?;
            return Err(e);
        }
        if is_oauth {
            state.tokens.lock().unwrap().insert(acct.id, (secret, Instant::now() + Duration::from_secs(expires)));
        }
        let tx = imap_sync::spawn(state.inner().clone(), acct.id);
        let _ = tx.send(Job::SyncAll);
        state.workers.lock().unwrap().insert(acct.id, tx);
        Ok(acct)
    })()
    .map_err(err)
}

#[tauri::command(async)]
pub fn add_demo_account(state: St<'_>) -> R<i64> {
    demo::seed(&state.db()).map_err(err)
}

#[tauri::command(async)]
pub fn remove_account(state: St<'_>, account: i64) -> R<()> {
    if let Some(tx) = state.workers.lock().unwrap().remove(&account) {
        let _ = tx.send(Job::Stop);
    }
    state.tokens.lock().unwrap().remove(&account);
    secrets::delete_all(account);
    db::delete_account(&state.db(), account).map_err(err)
}

// ---------- folders ----------

#[tauri::command(async)]
pub fn list_folders(state: St<'_>, account: i64) -> R<Vec<Folder>> {
    db::folders(&state.db(), account).map_err(err)
}

#[tauri::command(async)]
pub fn create_folder(state: St<'_>, account: i64, name: String) -> R<Folder> {
    (|| -> Result<Folder> {
        let name = name.trim().to_string();
        if name.is_empty() || name.len() > 60 || name.chars().any(|c| c.is_control() || matches!(c, '/' | '\\' | '.' | '"' | '*' | '%' | '&')) || !name.is_ascii() {
            bail!("Use a short folder name with plain letters, numbers, spaces or dashes");
        }
        let conn = state.db();
        let acct = db::account(&conn, account)?;
        let existing = db::folders(&conn, account)?;
        if existing.iter().any(|f| f.name.eq_ignore_ascii_case(&name)) {
            bail!("A folder called {name} already exists");
        }
        // Some servers keep personal folders under "INBOX." or "INBOX/".
        let prefix = ["INBOX.", "INBOX/"].into_iter().find(|p| existing.iter().any(|f| f.path.starts_with(p))).unwrap_or("");
        let path = format!("{prefix}{name}");
        let id = db::upsert_folder(&conn, account, &path, &name, "custom")?;
        if !is_demo(&acct) {
            state.job(account, Job::CreateFolder(path));
        }
        db::folder(&conn, id)
    })()
    .map_err(err)
}

#[tauri::command(async)]
pub fn delete_folder(state: St<'_>, folder: i64) -> R<()> {
    (|| -> Result<()> {
        let conn = state.db();
        let f = db::folder(&conn, folder)?;
        if f.role != "custom" {
            bail!("Built-in folders cannot be deleted");
        }
        let acct = db::account(&conn, f.account_id)?;
        conn.execute("DELETE FROM folders WHERE id=?1", [folder])?;
        // Filing rules go by folder name, so they stay if another account still has a folder of that name.
        conn.execute("DELETE FROM rules WHERE kind='file' AND folder=?1 AND NOT EXISTS(SELECT 1 FROM folders WHERE path=?1)", [&f.path])?;
        if !is_demo(&acct) {
            state.job(acct.id, Job::DeleteFolder(f.path));
        }
        Ok(())
    })()
    .map_err(err)
}

// ---------- message lists ----------

#[tauri::command(async)]
pub fn list_messages(state: St<'_>, account: i64, folder: Option<i64>, pinned: bool, pooled: bool, level: String, query: String, limit: Option<usize>) -> R<Value> {
    (|| -> Result<Value> {
        let conn = state.db();
        let view = View::load(&conn, account)?;
        let q = query.trim();
        // The pooled view covers every account: 0 switches the account filter off.
        let account = if pooled { 0 } else { account };
        let msgs = if !q.is_empty() {
            let like = format!("%{}%", q.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
            const LIKES: &str = "m.subject LIKE ?2 ESCAPE '\\' OR m.from_name LIKE ?2 ESCAPE '\\' OR m.from_addr LIKE ?2 ESCAPE '\\' OR m.snippet LIKE ?2 ESCAPE '\\' OR m.to_addrs LIKE ?2 ESCAPE '\\'";
            // Whole message bodies are searched through the full-text index; the plain matches keep
            // partial addresses such as "@shop" working.
            let full = db::fts_query(q).and_then(|fq| {
                db::msgs_where(
                    &conn,
                    &format!("(?1=0 OR m.account_id=?1) AND (m.id IN (SELECT rowid FROM msg_fts WHERE msg_fts MATCH ?3) OR {LIKES}) ORDER BY m.date DESC LIMIT 1500"),
                    &[&account, &like, &fq],
                )
                .ok()
            });
            match full {
                Some(rows) => rows,
                None => db::msgs_where(&conn, &format!("(?1=0 OR m.account_id=?1) AND ({LIKES}) ORDER BY m.date DESC LIMIT 1500"), &[&account, &like])?,
            }
        } else if pinned {
            db::msgs_where(&conn, "m.account_id=?1 AND m.message_id<>'' AND m.message_id IN (SELECT message_id FROM pins) AND f.role<>'trash' ORDER BY m.date DESC", &[&account])?
        } else if pooled {
            db::msgs_where(&conn, "f.role='inbox' ORDER BY m.date DESC LIMIT 5000", &[])?
        } else if let Some(fid) = folder {
            db::msgs_where(&conn, "m.folder_id=?1 ORDER BY m.date DESC LIMIT 5000", &[&fid])?
        } else {
            vec![]
        };
        let mut counts: BTreeMap<&str, usize> = ["all", "unread", "flagged", "trusted", "known", "unknown", "suspicious", "blocked"].into_iter().map(|k| (k, 0)).collect();
        let mut rows = Vec::new();
        let cap = limit.unwrap_or(600).clamp(100, 5000);
        let mut kept = 0usize;
        for m in &msgs {
            let trust = view.trust(m);
            *counts.get_mut("all").unwrap() += 1;
            if !m.seen {
                *counts.get_mut("unread").unwrap() += 1;
            }
            if m.flagged {
                *counts.get_mut("flagged").unwrap() += 1;
            }
            *counts.entry(trust.level).or_insert(0) += 1;
            let keep = match level.as_str() {
                "" | "all" => true,
                "unread" => !m.seen,
                "flagged" => m.flagged,
                l => trust.level == l,
            };
            // Only the rows that will be shown are built in full.
            if keep {
                kept += 1;
                if rows.len() < cap {
                    rows.push(view.out_with(m, trust));
                }
            }
        }
        let f = folder.and_then(|id| view.folders.get(&id));
        let more = q.is_empty() && !pinned && !pooled && f.map(|f| f.total > msgs.len() as i64).unwrap_or(false);
        Ok(json!({"rows": rows, "counts": counts, "more": more, "more_local": kept > rows.len()}))
    })()
    .map_err(err)
}

/// The two ways a List-Unsubscribe header can offer: a web page and/or an address to email.
fn unsubscribe(header: &str) -> Value {
    let links: Vec<&str> = header.split('<').skip(1).filter_map(|p| p.split('>').next()).map(str::trim).collect();
    let url = links.iter().find(|u| u.starts_with("https://")).copied().unwrap_or("");
    let (mut to, mut subject) = (String::new(), String::new());
    if let Some(m) = links.iter().find(|u| u.get(..7).map(|s| s.eq_ignore_ascii_case("mailto:")).unwrap_or(false)) {
        if let Ok(u) = url::Url::parse(m) {
            let addr = u.path().split(',').next().unwrap_or("").trim().to_ascii_lowercase();
            let ok = addr.len() <= 254 && addr.split('@').count() == 2 && !addr.starts_with('@') && !addr.ends_with('@') && addr.chars().all(|c| c.is_ascii_alphanumeric() || "@._+-=".contains(c));
            if ok {
                to = addr;
                subject = u.query_pairs().find(|(k, _)| k.eq_ignore_ascii_case("subject")).map(|(_, v)| v.chars().filter(|c| !c.is_control()).take(200).collect()).unwrap_or_default();
            }
        }
    }
    if url.is_empty() && to.is_empty() {
        return Value::Null;
    }
    json!({"url": url, "mailto": to, "subject": subject})
}

#[tauri::command(async)]
pub fn get_message(state: St<'_>, id: i64) -> R<Value> {
    (|| -> Result<Value> {
        let (m, acct, folder, mut raw) = {
            let conn = state.db();
            let m = db::msg(&conn, id)?;
            (m.clone(), db::account(&conn, m.account_id)?, db::folder(&conn, m.folder_id)?, db::msg_raw(&conn, id)?)
        };
        if raw.is_none() {
            // Large message: the body is downloaded the first time it is opened.
            let (tx, rx) = mpsc::channel();
            state.job(acct.id, Job::FetchBody { path: folder.path.clone(), uid: m.uid as u32, reply: tx });
            let bytes = rx.recv_timeout(Duration::from_secs(180)).map_err(|_| anyhow!("Downloading this message took too long. Check your connection and try again"))?.map_err(|e| anyhow!(e))?;
            let p = mailparse::parse(&bytes, &acct.provider, m.date);
            db::set_msg_raw(&state.db(), id, &bytes, &p)?;
            raw = Some(bytes);
        }
        let rendered = mailparse::render(raw.as_deref().unwrap_or_default());
        let conn = state.db();
        if !m.seen {
            conn.execute("UPDATE messages SET seen=1 WHERE id=?1", [id])?;
            conn.execute("UPDATE folders SET unread=MAX(unread-1,0) WHERE id=?1", [m.folder_id])?;
            if !is_demo(&acct) {
                state.job(acct.id, Job::Flags { path: folder.path.clone(), uids: vec![m.uid as u32], flag: "\\Seen", add: true });
            }
        }
        let m = db::msg(&conn, id)?;
        let view = View::load(&conn, m.account_id)?;
        let meta = view.metas.get(&m.from_addr).cloned().unwrap_or_default();
        let block_images = db::setting(&conn, "block_images", "1") == "1";
        // Senders you marked as known, or have written to, get their pictures without asking, but only on mail
        // your provider verified as really theirs. An address is easy to forge; a forged or unverified copy,
        // including one that claims to be from you, stays blocked.
        let tr = view.trust(&m);
        let images_known = db::setting(&conn, "images_known", "1") == "1" && tr.level == "known" && m.auth == 1;
        // Verified businesses: the address belongs to a known or trusted business and every check passed
        // (SPF, a DKIM signature from the sender's own domain, and DMARC). An unknown sender passing all
        // three does not count: anyone can set those up for a domain they own.
        let images_verified = db::setting(&conn, "images_verified", "1") == "1"
            && tr.level == "trusted" && m.auth == 1 && m.spf == "pass" && m.dkim == "pass" && m.dmarc == "pass";
        let images_sender = meta.load_images && m.auth != -1 && tr.level != "suspicious" && tr.level != "blocked";
        Ok(json!({
            "msg": view.out(&m),
            "cc": m.cc, "reply_to": m.reply_to, "message_id": m.message_id, "refs": m.refs,
            "html": rendered.html, "is_html": rendered.is_html, "text": rendered.text,
            "remote_images": rendered.remote_images, "attachments": rendered.attachments,
            "spf": m.spf, "dkim": m.dkim, "dmarc": m.dmarc, "auth": m.auth,
            "unsubscribe": unsubscribe(&m.list_unsub),
            "load_images": !block_images || images_sender || images_known || images_verified,
            "file_rule": db::file_rule_for(&db::rules(&conn)?, &m.from_addr).map(|r| r.1),
        }))
    })()
    .map_err(err)
}

// ---------- message actions ----------

fn move_to(state: &AppState, ids: &[i64], target: &Folder) -> Result<usize> {
    let conn = state.db();
    let acct = db::account(&conn, target.account_id)?;
    let mut groups: HashMap<i64, Vec<Msg>> = HashMap::new();
    for id in ids {
        if let Ok(m) = db::msg(&conn, *id) {
            if m.folder_id != target.id && m.account_id == target.account_id {
                groups.entry(m.folder_id).or_default().push(m);
            }
        }
    }
    let mut moved = 0;
    for (fid, msgs) in groups {
        let from = db::folder(&conn, fid)?;
        moved += msgs.len();
        if is_demo(&acct) {
            for m in &msgs {
                let uid = db::next_uid(&conn, target.id)?;
                conn.execute("UPDATE messages SET folder_id=?2, uid=?3 WHERE id=?1", params![m.id, target.id, uid])?;
            }
            db::recount_folder(&conn, fid)?;
            db::recount_folder(&conn, target.id)?;
        } else {
            let unseen = msgs.iter().filter(|m| !m.seen).count() as i64;
            for m in &msgs {
                conn.execute("DELETE FROM messages WHERE id=?1", [m.id])?;
            }
            conn.execute("UPDATE folders SET total=MAX(total-?2,0), unread=MAX(unread-?3,0) WHERE id=?1", params![fid, msgs.len() as i64, unseen])?;
            state.job(acct.id, Job::Move { from: from.path, uids: msgs.iter().map(|m| m.uid as u32).collect(), to: target.path.clone() });
        }
    }
    Ok(moved)
}

/// Splits a selection by account, since a pooled-inbox selection can span several.
fn by_account(state: &AppState, ids: &[i64]) -> Result<Vec<(i64, Vec<i64>)>> {
    let conn = state.db();
    let mut groups: Vec<(i64, Vec<i64>)> = Vec::new();
    for id in ids {
        if let Ok(m) = db::msg(&conn, *id) {
            match groups.iter_mut().find(|g| g.0 == m.account_id) {
                Some(g) => g.1.push(*id),
                None => groups.push((m.account_id, vec![*id])),
            }
        }
    }
    if groups.is_empty() {
        bail!("No message selected");
    }
    Ok(groups)
}

#[tauri::command(async)]
pub fn move_messages(state: St<'_>, ids: Vec<i64>, folder: i64) -> R<usize> {
    (|| -> Result<usize> {
        let target = db::folder(&state.db(), folder)?;
        move_to(&state, &ids, &target)
    })()
    .map_err(err)
}

#[tauri::command(async)]
pub fn trash_messages(state: St<'_>, ids: Vec<i64>) -> R<()> {
    (|| -> Result<()> {
        for (account, ids) in by_account(&state, &ids)? {
            trash_in(&state, account, ids)?;
        }
        Ok(())
    })()
    .map_err(err)
}

fn trash_in(state: &AppState, account: i64, ids: Vec<i64>) -> Result<()> {
    {
        {
        let (acct, trash) = {
            let conn = state.db();
            (db::account(&conn, account)?, db::folder_by_role(&conn, account, "trash")?.ok_or_else(|| anyhow!("This account has no Trash folder"))?)
        };
        // Messages already in Trash are removed for good.
        let mut gone: Vec<Msg> = Vec::new();
        {
            let conn = state.db();
            for id in &ids {
                if let Ok(m) = db::msg(&conn, *id) {
                    if m.folder_id == trash.id {
                        conn.execute("DELETE FROM messages WHERE id=?1", [m.id])?;
                        gone.push(m);
                    }
                }
            }
            if !gone.is_empty() {
                if is_demo(&acct) {
                    db::recount_folder(&conn, trash.id)?;
                } else {
                    conn.execute("UPDATE folders SET total=MAX(total-?2,0) WHERE id=?1", params![trash.id, gone.len() as i64])?;
                }
            }
        }
        if !gone.is_empty() && !is_demo(&acct) {
            state.job(acct.id, Job::Delete { path: trash.path.clone(), uids: gone.iter().map(|m| m.uid as u32).collect() });
        }
        move_to(state, &ids, &trash)?;
        }
        Ok(())
    }
}

#[tauri::command(async)]
pub fn mark_spam(state: St<'_>, ids: Vec<i64>, block: bool) -> R<()> {
    (|| -> Result<()> {
        for (account, ids) in by_account(&state, &ids)? {
        let junk = {
            let conn = state.db();
            let junk = db::folder_by_role(&conn, account, "junk")?.ok_or_else(|| anyhow!("This account has no Spam folder"))?;
            let ctx = db::load_ctx(&conn)?;
            for id in &ids {
                let m = db::msg(&conn, *id)?;
                if block && !m.from_addr.is_empty() && !ctx.own.contains(&m.from_addr) {
                    db::set_rule(&conn, "block", &m.from_addr, "")?;
                }
            }
            db::bump(&conn, "spam_reported", ids.len() as i64)?;
            junk
        };
        move_to(&state, &ids, &junk)?;
        }
        Ok(())
    })()
    .map_err(err)
}

#[tauri::command(async)]
pub fn not_spam(state: St<'_>, ids: Vec<i64>) -> R<()> {
    (|| -> Result<()> {
        for (account, ids) in by_account(&state, &ids)? {
        let inbox = {
            let conn = state.db();
            for id in &ids {
                let m = db::msg(&conn, *id)?;
                let d = classify::domain_of(&m.from_addr);
                conn.execute("DELETE FROM rules WHERE kind='block' AND value IN (?1,?2,?3)", params![m.from_addr, format!("@{d}"), format!("@{}", classify::org_domain(&d))])?;
                // Caught by a blocked ending (".top"): the ending stays blocked, this one sender is let through.
                let ending: i64 = conn.query_row("SELECT COUNT(*) FROM rules WHERE kind='block' AND value=?1", [format!(".{}", classify::ending_of(&d))], |r| r.get(0))?;
                if ending > 0 && !m.from_addr.is_empty() {
                    db::set_rule(&conn, "allow", &m.from_addr, "")?;
                }
            }
            db::folder_by_role(&conn, account, "inbox")?.ok_or_else(|| anyhow!("This account has no Inbox"))?
        };
        move_to(&state, &ids, &inbox)?;
        }
        Ok(())
    })()
    .map_err(err)
}

#[tauri::command(async)]
pub fn set_flag(state: St<'_>, ids: Vec<i64>, flag: String, value: bool) -> R<()> {
    (|| -> Result<()> {
        let (col, imap_flag) = match flag.as_str() {
            "seen" => ("seen", "\\Seen"),
            "flagged" => ("flagged", "\\Flagged"),
            _ => bail!("Unknown flag"),
        };
        let conn = state.db();
        let mut groups: HashMap<i64, Vec<u32>> = HashMap::new();
        for id in &ids {
            // A message that a sync has just removed is skipped, so the rest still reach the server.
            let Ok(m) = db::msg(&conn, *id) else { continue };
            conn.execute(&format!("UPDATE messages SET {col}=?2 WHERE id=?1"), params![id, value])?;
            if col == "seen" && m.seen != value {
                conn.execute("UPDATE folders SET unread=MAX(unread+?2,0) WHERE id=?1", params![m.folder_id, if value { -1 } else { 1 }])?;
            }
            groups.entry(m.folder_id).or_default().push(m.uid as u32);
        }
        for (fid, uids) in groups {
            let f = db::folder(&conn, fid)?;
            state.job(f.account_id, Job::Flags { path: f.path, uids, flag: imap_flag, add: value });
        }
        Ok(())
    })()
    .map_err(err)
}

#[tauri::command(async)]
pub fn set_pinned(state: St<'_>, id: i64, value: bool) -> R<()> {
    (|| -> Result<()> {
        let conn = state.db();
        let m = db::msg(&conn, id)?;
        if m.message_id.is_empty() {
            bail!("This message has no ID, so it cannot be pinned");
        }
        if value {
            conn.execute("INSERT OR IGNORE INTO pins(message_id) VALUES(?1)", [&m.message_id])?;
        } else {
            conn.execute("DELETE FROM pins WHERE message_id=?1", [&m.message_id])?;
        }
        Ok(())
    })()
    .map_err(err)
}

#[tauri::command(async)]
pub fn sync_now(state: St<'_>, account: i64) -> R<()> {
    state.job(account, Job::SyncAll);
    Ok(())
}

#[tauri::command(async)]
pub fn load_older(state: St<'_>, folder: i64) -> R<()> {
    let f = db::folder(&state.db(), folder).map_err(err)?;
    state.job(f.account_id, Job::LoadOlder(folder));
    Ok(())
}

// ---------- compose ----------

#[tauri::command(async)]
pub fn pick_files(state: St<'_>) -> R<Vec<Value>> {
    let files = rfd::FileDialog::new().set_title("Attach files").pick_files().unwrap_or_default();
    let mut out = Vec::new();
    for p in files {
        let size = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
        out.push(json!({"path": p.to_string_lossy(), "name": p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(), "size": size}));
        state.picked_files.lock().unwrap().push(p);
    }
    Ok(out)
}

#[tauri::command(async)]
pub fn send_mail(state: St<'_>, account: i64, mail: smtp::Outgoing, reply_to_id: Option<i64>) -> R<()> {
    (|| -> Result<()> {
        // Only files the user chose in the attach dialog may be sent.
        {
            let picked = state.picked_files.lock().unwrap();
            if mail.attachments.iter().any(|a| !picked.contains(&PathBuf::from(a))) {
                bail!("An attachment was not chosen through the attach dialog");
            }
        }
        let (acct, sent) = {
            let conn = state.db();
            (db::account(&conn, account)?, db::folder_by_role(&conn, account, "sent")?)
        };
        let (msg, recipients) = smtp::build(&acct, &mail)?;
        let raw = msg.formatted();
        if is_demo(&acct) {
            let conn = state.db();
            if let Some(f) = &sent {
                let p = mailparse::parse(&raw, "demo", db::now());
                db::insert_msg(&conn, acct.id, f.id, db::next_uid(&conn, f.id)?, &p, true, false, false, raw.len() as i64, Some(&raw))?;
                db::recount_folder(&conn, f.id)?;
            }
        } else {
            let (secret, is_oauth) = imap_sync::credentials(&state, &acct)?;
            smtp::send(&acct, &secret, is_oauth, &msg)?;
            if let Some(f) = &sent {
                // Gmail and Outlook file sent mail themselves; other servers need a copy uploaded.
                if matches!(acct.provider.as_str(), "gmail" | "outlook") {
                    state.job(acct.id, Job::SyncFolder(f.id));
                } else {
                    state.job(acct.id, Job::Append { path: f.path.clone(), raw });
                }
            }
        }
        let conn = state.db();
        db::add_sent_to(&conn, &recipients)?;
        if let Some(orig) = reply_to_id {
            if let Ok(m) = db::msg(&conn, orig) {
                conn.execute("UPDATE messages SET answered=1 WHERE id=?1", [orig])?;
                let f = db::folder(&conn, m.folder_id)?;
                // The mark goes to the account that holds the original, which may not be the one replying.
                if db::account(&conn, m.account_id).map(|a| !is_demo(&a)).unwrap_or(false) {
                    state.job(m.account_id, Job::Flags { path: f.path, uids: vec![m.uid as u32], flag: "\\Answered", add: true });
                }
            }
        }
        Ok(())
    })()
    .map_err(err)
}

// ---------- attachments and links ----------

#[tauri::command(async)]
pub fn save_attachment(state: St<'_>, id: i64, index: usize) -> R<Value> {
    (|| -> Result<Value> {
        let raw = db::msg_raw(&state.db(), id)?.ok_or_else(|| anyhow!("Open the message first so it can be downloaded"))?;
        let (name, bytes) = mailparse::attachment(&raw, index).ok_or_else(|| anyhow!("That attachment is no longer in the message"))?;
        let dir = dirs::download_dir().ok_or_else(|| anyhow!("Could not find your Downloads folder"))?;
        let (stem, ext) = match name.rsplit_once('.') {
            Some((s, e)) => (s.to_string(), format!(".{e}")),
            None => (name.clone(), String::new()),
        };
        let mut path = dir.join(&name);
        let mut n = 1;
        while path.exists() {
            path = dir.join(format!("{stem} ({n}){ext}"));
            n += 1;
        }
        std::fs::write(&path, bytes)?;
        let marked = mark_downloaded(&path);
        state.saved_files.lock().unwrap().push(path.clone());
        Ok(json!({"path": path.to_string_lossy(), "name": path.file_name().map(|n| n.to_string_lossy().to_string()), "marked": marked}))
    })()
    .map_err(err)
}

/// Tags a saved file as coming from the internet, so the system treats it with care when it is opened:
/// on Windows the Mark of the Web (Windows, Office and SmartScreen then warn and use Protected View), on
/// macOS the quarantine flag (Gatekeeper then checks it and asks before opening).
#[cfg(windows)]
fn mark_downloaded(path: &std::path::Path) -> bool {
    std::fs::write(format!("{}:Zone.Identifier", path.display()), "[ZoneTransfer]\r\nZoneId=3\r\n").is_ok()
}

#[cfg(target_os = "macos")]
fn mark_downloaded(path: &std::path::Path) -> bool {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    extern "C" {
        fn setxattr(path: *const std::os::raw::c_char, name: *const std::os::raw::c_char, value: *const std::ffi::c_void, size: usize, position: u32, options: i32) -> i32;
    }
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    // Flags 0081: downloaded, and not yet approved by the user.
    let value = format!("0081;{secs:08x};Kestrel Mail;");
    let (Ok(p), Ok(name)) = (CString::new(path.as_os_str().as_bytes()), CString::new("com.apple.quarantine")) else { return false };
    unsafe { setxattr(p.as_ptr(), name.as_ptr(), value.as_ptr().cast(), value.len(), 0, 0) == 0 }
}

#[cfg(not(any(windows, target_os = "macos")))]
fn mark_downloaded(_path: &std::path::Path) -> bool {
    false
}

/// Opens the system print dialog for the window. Windows prints from the page itself (window.print);
/// the macOS web view needs the app to ask.
#[tauri::command]
pub fn print_view(window: tauri::WebviewWindow) -> R<()> {
    window.print().map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn reveal_file(state: St<'_>, path: String) -> R<()> {
    let p = PathBuf::from(&path);
    if !state.saved_files.lock().unwrap().contains(&p) {
        return Err("Only files saved in this session can be shown".into());
    }
    #[cfg(windows)]
    std::process::Command::new("explorer").arg(format!("/select,{}", p.display())).spawn().map_err(|e| e.to_string())?;
    #[cfg(target_os = "macos")]
    std::process::Command::new("open").arg("-R").arg(&p).spawn().map_err(|e| e.to_string())?;
    #[cfg(not(any(windows, target_os = "macos")))]
    open::that_detached(p.parent().unwrap_or(&p)).map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command(async)]
pub fn open_link(url: String) -> R<()> {
    let parsed = url::Url::parse(url.trim()).map_err(|_| "That link is not a valid address".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https" | "mailto") {
        return Err(format!("Links of type \"{}\" are not opened", parsed.scheme()));
    }
    open::that(parsed.as_str()).map_err(|e| e.to_string())
}

// ---------- senders ----------

struct Agg {
    name: String,
    count: i64,
    unread: i64,
    first: i64,
    last: i64,
    auth: i32,
    pass: i64,
    fail: i64,
    spam: i64,
    trackers: i64,
}

fn aggregate(view: &View, msgs: &[Msg]) -> Vec<(String, Agg)> {
    let mut map: HashMap<String, Agg> = HashMap::new();
    let mut order = Vec::new();
    for m in msgs {
        if m.from_addr.is_empty() || view.ctx.own.contains(&m.from_addr) {
            continue;
        }
        let a = map.entry(m.from_addr.clone()).or_insert_with(|| {
            order.push(m.from_addr.clone());
            Agg { name: m.from_name.clone(), count: 0, unread: 0, first: m.date, last: m.date, auth: m.auth, pass: 0, fail: 0, spam: 0, trackers: 0 }
        });
        a.count += 1;
        a.unread += !m.seen as i64;
        a.first = a.first.min(m.date);
        a.pass += (m.auth == 1) as i64;
        a.fail += (m.auth == -1) as i64;
        a.trackers += m.trackers;
        a.spam += view.folders.get(&m.folder_id).map(|f| f.role == "junk").unwrap_or(false) as i64;
    }
    order.into_iter().filter_map(|k| map.remove(&k).map(|a| (k, a))).collect()
}

const RECEIVED: &str = "m.account_id=?1 AND f.role NOT IN ('sent','drafts','trash') ORDER BY m.date DESC";

#[tauri::command(async)]
pub fn list_senders(state: St<'_>, account: i64) -> R<Vec<Value>> {
    (|| -> Result<Vec<Value>> {
        let conn = state.db();
        let view = View::load(&conn, account)?;
        let msgs = db::msgs_where(&conn, RECEIVED, &[&account])?;
        let rules = db::rules(&conn)?;
        Ok(aggregate(&view, &msgs)
            .into_iter()
            .map(|(addr, a)| {
                let trust = classify::classify_cached(&view.ctx, &a.name, &addr, a.auth);
                let meta = view.metas.get(&addr);
                json!({
                    "addr": addr, "name": a.name, "domain": classify::domain_of(&addr), "count": a.count, "unread": a.unread,
                    "first": a.first, "last": a.last, "spam": a.spam, "trackers": a.trackers,
                    "avatar": avatar(meta, &trust, &a.name, &addr), "trust": trust,
                    "note": meta.map(|m| m.note.clone()).unwrap_or_default(),
                    "file_folder": db::file_rule_for(&rules, &addr).map(|r| r.1),
                })
            })
            .collect())
    })()
    .map_err(err)
}

#[tauri::command(async)]
pub fn get_sender(state: St<'_>, account: i64, addr: String) -> R<Value> {
    (|| -> Result<Value> {
        let addr = addr.to_ascii_lowercase();
        let conn = state.db();
        let view = View::load(&conn, account)?;
        let msgs = db::msgs_where(&conn, "m.account_id=?1 AND m.from_addr=?2 AND f.role NOT IN ('sent','drafts','trash') ORDER BY m.date DESC", &[&account, &addr])?;
        let agg = aggregate(&view, &msgs).into_iter().next().map(|x| x.1);
        let name = agg.as_ref().map(|a| a.name.clone()).unwrap_or_default();
        let auth = agg.as_ref().map(|a| a.auth).unwrap_or(0);
        let trust = classify::classify(&view.ctx, &name, &addr, auth);
        let meta = view.metas.get(&addr).cloned().unwrap_or_default();
        let domain = classify::domain_of(&addr);
        let org = classify::org_domain(&domain);
        let rules = db::rules(&conn)?;
        let status = rules
            .iter()
            .find(|r| matches!(r.kind.as_str(), "block" | "allow" | "trust") && (r.value == addr || r.value == format!("@{domain}") || r.value == format!("@{org}")))
            .map(|r| json!({"kind": r.kind, "value": r.value}));
        let written: i64 = conn.query_row("SELECT COALESCE((SELECT n FROM sent_to WHERE addr=?1),0)", [&addr], |r| r.get(0))?;
        let rdap: Value = serde_json::from_str(&db::setting(&conn, &format!("rdap:{org}"), "null")).unwrap_or(Value::Null);
        Ok(json!({
            "addr": addr, "name": name, "domain": domain, "org_domain": org,
            "shared_domain": classify::MAILBOX_DOMAINS.contains(&org.as_str()),
            "ending": classify::ending_of(&domain),
            "ending_common": classify::COMMON_ENDINGS.contains(&classify::ending_of(&domain).as_str()),
            "ending_blocked": rules.iter().any(|r| r.kind == "block" && r.value == format!(".{}", classify::ending_of(&domain))),
            "trust": trust, "avatar": avatar(Some(&meta), &trust, &name, &addr), "meta": meta,
            "count": agg.as_ref().map(|a| a.count).unwrap_or(0), "first": agg.as_ref().map(|a| a.first), "last": agg.as_ref().map(|a| a.last),
            "auth_pass": agg.as_ref().map(|a| a.pass).unwrap_or(0), "auth_fail": agg.as_ref().map(|a| a.fail).unwrap_or(0),
            "history": view.hist.get(&addr).map(|h| json!({"total": h.total, "pass_n": h.pass_n, "fail_n": h.fail_n, "reply_dom": h.reply_dom})),
            "spam": agg.as_ref().map(|a| a.spam).unwrap_or(0), "trackers": agg.as_ref().map(|a| a.trackers).unwrap_or(0),
            "written": written, "status": status,
            "file_folder": db::file_rule_for(&rules, &addr).map(|r| r.1),
            "recent": msgs.iter().take(8).map(|m| view.out(m)).collect::<Vec<_>>(),
            "rdap": rdap,
        }))
    })()
    .map_err(err)
}

#[tauri::command(async)]
pub fn save_sender(state: St<'_>, addr: String, meta: SenderMetaIn) -> R<()> {
    if meta.image.len() > 400_000 || (!meta.image.is_empty() && !meta.image.starts_with("data:image/")) {
        return Err("That picture is too large or not an image".into());
    }
    let m = SenderMeta { icon: meta.icon, color: meta.color, image: meta.image, note: meta.note, load_images: meta.load_images };
    db::save_sender_meta(&state.db(), &addr, &m).map_err(err)
}

#[derive(Deserialize)]
pub struct SenderMetaIn {
    #[serde(default)]
    icon: String,
    #[serde(default)]
    color: String,
    #[serde(default)]
    image: String,
    #[serde(default)]
    note: String,
    #[serde(default)]
    load_images: bool,
}

/// Inbox message ids from one address, or from its whole domain.
fn inbox_ids_from(conn: &rusqlite::Connection, account: i64, value: &str) -> Result<Vec<i64>> {
    let msgs = db::msgs_where(conn, "m.account_id=?1 AND f.role='inbox'", &[&account])?;
    Ok(msgs
        .iter()
        .filter(|m| match value.strip_prefix('@') {
            Some(d) => classify::org_domain(&classify::domain_of(&m.from_addr)) == d || classify::domain_of(&m.from_addr) == d,
            None => m.from_addr == value,
        })
        .map(|m| m.id)
        .collect())
}

fn rule_value(addr: &str, whole_domain: bool) -> Result<String> {
    let addr = addr.trim().to_ascii_lowercase();
    if !whole_domain {
        return Ok(addr);
    }
    let org = classify::org_domain(&classify::domain_of(&addr));
    if classify::MAILBOX_DOMAINS.contains(&org.as_str()) {
        bail!("{org} is a shared mail provider used by millions of people. Choose the single address instead");
    }
    Ok(format!("@{org}"))
}

/// ".top" for an address or domain at that ending. Refuses endings that most real mail uses.
fn ending_value(text: &str) -> Result<String> {
    let t = text.trim().to_ascii_lowercase();
    let e = if t.contains('@') { classify::ending_of(&classify::domain_of(&t)) } else { t.trim_start_matches('.').to_string() };
    if e.is_empty() || e.len() > 63 || !e.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        bail!("That is not a domain ending. Use something like .top");
    }
    if classify::COMMON_ENDINGS.contains(&e.as_str()) {
        bail!(".{e} is used by most legitimate senders. Block the address or the domain instead");
    }
    Ok(format!(".{e}"))
}

#[tauri::command(async)]
pub fn set_sender_status(state: St<'_>, account: i64, addr: String, status: String, whole_domain: bool, scope: Option<String>) -> R<usize> {
    (|| -> Result<usize> {
        let addr = addr.trim().to_ascii_lowercase();
        let by_ending = status == "blocked" && scope.as_deref() == Some("ending");
        let value = if by_ending { ending_value(&addr)? } else { rule_value(&addr, whole_domain || scope.as_deref() == Some("domain") || status == "trusted")? };
        let (ids, junk) = {
            let conn = state.db();
            if db::load_ctx(&conn)?.own.contains(&addr) {
                bail!("That is your own address");
            }
            match status.as_str() {
                "known" => db::set_rule(&conn, "allow", &value, "")?,
                "trusted" => db::set_rule(&conn, "trust", &value, "")?,
                "blocked" => db::set_rule(&conn, "block", &value, "")?,
                "none" => {
                    let d = classify::domain_of(&addr);
                    for v in [addr.clone(), format!("@{d}"), format!("@{}", classify::org_domain(&d))] {
                        db::clear_status_rules(&conn, &v)?;
                    }
                }
                _ => bail!("Unknown status"),
            }
            if by_ending {
                // Only mail the new rule really blocks: known senders and verified businesses at that ending stay.
                let ctx = db::load_ctx(&conn)?;
                let e = value.trim_start_matches('.');
                let ids = db::msgs_where(&conn, "m.account_id=?1 AND f.role='inbox'", &[&account])?
                    .iter()
                    .filter(|m| classify::ending_of(&classify::domain_of(&m.from_addr)) == e && classify::classify(&ctx, &m.from_name, &m.from_addr, m.auth).level == "blocked")
                    .map(|m| m.id)
                    .collect();
                (ids, db::folder_by_role(&conn, account, "junk")?)
            } else if status == "blocked" {
                (inbox_ids_from(&conn, account, &value)?, db::folder_by_role(&conn, account, "junk")?)
            } else {
                (vec![], None)
            }
        };
        match junk {
            Some(j) if !ids.is_empty() => move_to(&state, &ids, &j),
            _ => Ok(0),
        }
    })()
    .map_err(err)
}

/// Moves every message received from these senders to Spam or Trash. Moving mail to Spam is also how a
/// mail provider is told "this is spam": Gmail, Outlook and AOL learn from what lands in that folder.
#[tauri::command(async)]
pub fn sender_mail(state: St<'_>, account: i64, addrs: Vec<String>, to: String) -> R<usize> {
    (|| -> Result<usize> {
        let role = match to.as_str() {
            "junk" => "junk",
            "trash" => "trash",
            _ => bail!("Unknown destination"),
        };
        let (ids, target) = {
            let conn = state.db();
            let own = db::load_ctx(&conn)?.own;
            let want: Vec<String> = addrs.iter().map(|a| a.trim().to_ascii_lowercase()).filter(|a| !a.is_empty() && !own.contains(a)).collect();
            let target = db::folder_by_role(&conn, account, role)?.ok_or_else(|| anyhow!("This account has no {} folder", if role == "junk" { "Spam" } else { "Trash" }))?;
            // Deleting also clears what already sits in Spam; only Sent, Drafts and Trash itself are left alone.
            let scope = if role == "junk" { "m.account_id=?1 AND f.role NOT IN ('sent','drafts','trash','junk')" } else { "m.account_id=?1 AND f.role NOT IN ('sent','drafts','trash')" };
            let ids: Vec<i64> = db::msgs_where(&conn, scope, &[&account])?
                .iter()
                .filter(|m| want.contains(&m.from_addr))
                .map(|m| m.id)
                .collect();
            if role == "junk" && !ids.is_empty() {
                db::bump(&conn, "spam_reported", ids.len() as i64)?;
            }
            (ids, target)
        };
        if ids.is_empty() {
            return Ok(0);
        }
        move_to(&state, &ids, &target)
    })()
    .map_err(err)
}

#[tauri::command(async)]
pub fn set_file_rule(state: St<'_>, account: i64, addr: String, folder: Option<i64>, whole_domain: bool) -> R<usize> {
    (|| -> Result<usize> {
        let value = rule_value(&addr, whole_domain)?;
        let (ids, target) = {
            let conn = state.db();
            match folder {
                None => {
                    let a = addr.trim().to_ascii_lowercase();
                    let d = classify::domain_of(&a);
                    conn.execute("DELETE FROM rules WHERE kind='file' AND value IN (?1,?2,?3)", params![a, format!("@{d}"), format!("@{}", classify::org_domain(&d))])?;
                    return Ok(0);
                }
                Some(fid) => {
                    let f = db::folder(&conn, fid)?;
                    db::set_rule(&conn, "file", &value, &f.path)?;
                    (inbox_ids_from(&conn, account, &value)?, f)
                }
            }
        };
        move_to(&state, &ids, &target)
    })()
    .map_err(err)
}

// ---------- rules ----------

#[tauri::command(async)]
pub fn list_rules(state: St<'_>) -> R<Vec<db::Rule>> {
    db::rules(&state.db()).map_err(err)
}

#[tauri::command(async)]
pub fn add_rule(state: St<'_>, kind: String, value: String) -> R<()> {
    (|| -> Result<()> {
        if !matches!(kind.as_str(), "block" | "allow" | "trust") {
            bail!("Unknown rule type");
        }
        let v = value.trim().trim_start_matches('@').to_ascii_lowercase();
        // ".top" blocks every address at that ending.
        if kind == "block" && v.starts_with('.') && !v[1..].contains('.') {
            return db::set_rule(&state.db(), &kind, &ending_value(&v)?, "");
        }
        let ok_chars = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'));
        let value = match v.split_once('@') {
            Some((local, domain)) if ok_chars(local) && ok_chars(domain) && domain.contains('.') && kind != "trust" => v.clone(),
            None if ok_chars(&v) && v.contains('.') => {
                if kind == "block" && classify::MAILBOX_DOMAINS.contains(&v.as_str()) {
                    bail!("{v} is a shared mail provider. Block single addresses there instead");
                }
                format!("@{v}")
            }
            _ if kind == "block" => bail!("Enter an email address (name@example.com), a domain (example.com) or an ending (.top)"),
            _ => bail!("Enter an email address (name@example.com) or a domain (example.com)"),
        };
        db::set_rule(&state.db(), &kind, &value, "")
    })()
    .map_err(err)
}

#[tauri::command(async)]
pub fn remove_rule(state: St<'_>, id: i64) -> R<()> {
    state.db().execute("DELETE FROM rules WHERE id=?1", [id]).map(|_| ()).map_err(|e| e.to_string())
}

// ---------- dashboard ----------

#[tauri::command(async)]
pub fn dashboard(state: St<'_>, account: i64) -> R<Value> {
    (|| -> Result<Value> {
        use chrono::{Duration as Dur, Local, TimeZone};
        let conn = state.db();
        let view = View::load(&conn, account)?;
        let msgs = db::msgs_where(&conn, RECEIVED, &[&account])?;
        const LEVELS: [&str; 5] = ["trusted", "known", "unknown", "suspicious", "blocked"];
        let today = Local::now().date_naive();
        let mut days: Vec<(chrono::NaiveDate, [i64; 5])> = (0..14).rev().map(|i| (today - Dur::days(i), [0; 5])).collect();
        let mut msg_counts = [0i64; 5];
        let mut sender_sets: [std::collections::HashSet<&str>; 5] = Default::default();
        let (mut trackers, mut remote, mut verified, mut failed, mut junk_total, mut unread, mut received) = (0i64, 0i64, 0i64, 0i64, 0i64, 0i64, 0i64);
        let mut review = Vec::new();
        let mut unknown: HashMap<&str, (String, i64, i64, i32)> = HashMap::new();
        for m in &msgs {
            if view.ctx.own.contains(&m.from_addr) {
                continue;
            }
            let in_junk = view.folders.get(&m.folder_id).map(|f| f.role == "junk").unwrap_or(false);
            if in_junk {
                junk_total += 1;
                continue;
            }
            let tr = view.trust(m);
            let li = LEVELS.iter().position(|l| *l == tr.level).unwrap_or(2);
            received += 1;
            msg_counts[li] += 1;
            sender_sets[li].insert(m.from_addr.as_str());
            trackers += m.trackers;
            remote += m.remote_images;
            verified += (m.auth == 1) as i64;
            failed += (m.auth == -1) as i64;
            unread += !m.seen as i64;
            if let Some(dt) = Local.timestamp_opt(m.date, 0).single() {
                if let Some(d) = days.iter_mut().find(|d| d.0 == dt.date_naive()) {
                    d.1[li] += 1;
                }
            }
            if tr.level == "suspicious" && review.len() < 6 {
                review.push(view.out(m));
            }
            if tr.level == "unknown" {
                let e = unknown.entry(m.from_addr.as_str()).or_insert((m.from_name.clone(), 0, m.date, m.auth));
                e.1 += 1;
            }
        }
        let mut top: Vec<_> = unknown.into_iter().collect();
        top.sort_by(|a, b| (b.1 .1, b.1 .2).cmp(&(a.1 .1, a.1 .2)));
        let top_unknown: Vec<Value> = top
            .into_iter()
            .take(6)
            .map(|(addr, (name, count, last, auth))| {
                let tr = classify::classify(&view.ctx, &name, addr, auth);
                json!({"addr": addr, "name": name, "count": count, "last": last, "avatar": avatar(view.metas.get(addr), &tr, &name, addr), "trust": tr})
            })
            .collect();
        let totals: BTreeMap<&str, Value> = LEVELS.iter().enumerate().map(|(i, l)| (*l, json!({"messages": msg_counts[i], "senders": sender_sets[i].len()}))).collect();
        let rules = db::rules(&conn)?;
        Ok(json!({
            "received": received, "unread": unread, "totals": totals,
            "senders": sender_sets.iter().map(|s| s.len()).sum::<usize>(),
            "days": days.iter().map(|(d, c)| json!({"day": d.format("%Y-%m-%d").to_string(), "label": d.format("%b %-d").to_string(), "weekday": d.format("%a").to_string(), "trusted": c[0], "known": c[1], "unknown": c[2], "suspicious": c[3]})).collect::<Vec<_>>(),
            "review": review, "top_unknown": top_unknown,
            "protection": {
                "trackers": trackers, "remote_images": remote, "verified": verified, "failed": failed,
                "spam_folder": junk_total, "spam_blocked": db::counter_total(&conn, "spam_blocked"),
                "spam_reported": db::counter_total(&conn, "spam_reported"), "auto_filed": db::counter_total(&conn, "auto_filed"),
                "blocked_rules": rules.iter().filter(|r| r.kind == "block").count(),
                "file_rules": rules.iter().filter(|r| r.kind == "file").count(),
            },
        }))
    })()
    .map_err(err)
}

// ---------- drafts ----------

#[tauri::command(async)]
pub fn save_draft(state: St<'_>, draft: db::Draft) -> R<i64> {
    db::save_draft(&state.db(), &draft).map_err(err)
}

#[tauri::command(async)]
pub fn list_drafts(state: St<'_>) -> R<Vec<db::Draft>> {
    db::drafts(&state.db()).map_err(err)
}

#[tauri::command(async)]
pub fn delete_draft(state: St<'_>, id: i64) -> R<()> {
    db::delete_draft(&state.db(), id).map_err(err)
}

/// How the mail kept on this PC is protected, for the Settings page.
#[tauri::command(async)]
pub fn storage_status(state: St<'_>) -> R<Value> {
    let (indexed, total): (i64, i64) = {
        let conn = state.db();
        (
            conn.query_row("SELECT COUNT(*) FROM msg_fts", [], |r| r.get(0)).unwrap_or(0),
            conn.query_row("SELECT COUNT(*) FROM messages", [], |r| r.get(0)).unwrap_or(0),
        )
    };
    let encrypted = matches!(crate::storage::kind(&state.db_path), Ok(crate::storage::Kind::Encrypted));
    let size = std::fs::metadata(&state.db_path).map(|m| m.len()).unwrap_or(0);
    Ok(json!({"encrypted": encrypted, "demo": state.demo, "size": size, "folder": state.db_path.parent().map(|p| p.to_string_lossy().to_string()), "indexed": indexed, "total": total}))
}

/// The recovery key for the mail database, as Settings shows it. Makes and saves one first if there is
/// none yet, so it can be written down before encrypting.
#[tauri::command(async)]
pub fn recovery_key() -> R<String> {
    let key = match crate::secrets::db_key().map_err(err)? {
        Some(k) => k,
        None => {
            let k = crate::storage::new_key();
            crate::secrets::set_db_key(&k).map_err(err)?;
            k
        }
    };
    Ok(crate::storage::show_key(&key))
}

/// Replaces the unencrypted mail database with an encrypted copy. `confirm` must be the word the user
/// typed, ENCRYPT.
#[tauri::command(async)]
pub fn encrypt_storage(state: St<'_>, confirm: String) -> R<String> {
    if confirm.trim() != "ENCRYPT" {
        return Err("Type ENCRYPT to confirm.".into());
    }
    if state.demo {
        return Err("The sample mailbox is not encrypted.".into());
    }
    let key = crate::secrets::db_key().map_err(err)?.ok_or("Open the recovery key first, so it is saved before encrypting.")?;
    let mut conn = state.db();
    crate::storage::encrypt(&mut conn, &state.db_path, &key, |c| db::init(c)).map_err(err)
}

// ---------- link safety ----------

/// Who a link goes to and whether it is encrypted, worked out locally without contacting the site.
#[tauri::command(async)]
pub fn inspect_link(state: St<'_>, url: String) -> R<Value> {
    links::inspect(&state.db(), &url).map_err(err)
}

// ---------- pooled inbox and mailing lists ----------

/// Unread and total counts across the inboxes of every account.
#[tauri::command(async)]
pub fn pooled_summary(state: St<'_>) -> R<Value> {
    (|| -> Result<Value> {
        let conn = state.db();
        let (unread, total): (i64, i64) = conn.query_row("SELECT COALESCE(SUM(unread),0), COALESCE(SUM(total),0) FROM folders WHERE role='inbox'", [], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(json!({"unread": unread, "total": total}))
    })()
    .map_err(err)
}

/// Senders whose mail carries an unsubscribe header, newest first, across every account.
#[tauri::command(async)]
pub fn list_subscriptions(state: St<'_>) -> R<Vec<Value>> {
    (|| -> Result<Vec<Value>> {
        let conn = state.db();
        let view = View::load(&conn, 0)?;
        let msgs = db::msgs_where(&conn, "m.list_unsub<>'' AND f.role NOT IN ('sent','drafts','trash','junk') ORDER BY m.date DESC LIMIT 20000", &[])?;
        let mut seen: HashMap<&str, usize> = HashMap::new();
        let mut out: Vec<(Value, i64)> = Vec::new();
        for m in &msgs {
            if m.from_addr.is_empty() {
                continue;
            }
            if let Some(i) = seen.get(m.from_addr.as_str()) {
                out[*i].1 += 1;
                continue;
            }
            let how = unsubscribe(&m.list_unsub);
            if how.is_null() {
                continue;
            }
            let trust = view.trust(m);
            seen.insert(m.from_addr.as_str(), out.len());
            out.push((
                json!({
                    "addr": m.from_addr, "name": m.from_name, "last": m.date, "account_id": m.account_id,
                    "account": view.accounts.get(&m.account_id).cloned().unwrap_or_default(),
                    "avatar": avatar(view.metas.get(&m.from_addr), &trust, &m.from_name, &m.from_addr), "trust": trust, "unsubscribe": how,
                }),
                1,
            ));
        }
        Ok(out
            .into_iter()
            .take(200)
            .map(|(mut v, n)| {
                v["count"] = json!(n);
                v
            })
            .collect())
    })()
    .map_err(err)
}

// ---------- domain research ----------

#[tauri::command(async)]
pub fn rdap_lookup(state: St<'_>, domain: String) -> R<Value> {
    (|| -> Result<Value> {
        // This is the only request the app can make to a third party, so it is off unless you allow it.
        if db::setting(&state.db(), "online_lookups", "0") != "1" {
            bail!("Online lookups are turned off in Settings");
        }
        let org = classify::org_domain(&domain);
        if org.is_empty() || !org.contains('.') || !org.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-') {
            bail!("That is not a domain that can be looked up");
        }
        let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(20)).user_agent("mail-client").build();
        let body: Value = match agent.get(&format!("https://rdap.org/domain/{org}")).call() {
            Ok(r) => r.into_json()?,
            Err(ureq::Error::Status(404, _)) => bail!("No public registration record for {org}. Some country domains do not publish one"),
            Err(ureq::Error::Status(code, _)) => bail!("The registry lookup service answered with error {code}"),
            Err(e) => bail!("Could not reach the registry lookup service: {e}"),
        };
        let event = |action: &str| body["events"].as_array().and_then(|ev| ev.iter().find(|e| e["eventAction"] == action)).and_then(|e| e["eventDate"].as_str()).map(|s| s.to_string());
        let registrar = body["entities"].as_array().and_then(|ents| {
            ents.iter().find(|e| e["roles"].as_array().map(|r| r.iter().any(|x| x == "registrar")).unwrap_or(false)).and_then(|e| {
                e["vcardArray"][1].as_array().and_then(|props| props.iter().find(|p| p[0] == "fn").and_then(|p| p[3].as_str().map(|s| s.to_string())))
            })
        });
        let registered = event("registration");
        let age_days = registered.as_deref().and_then(|r| chrono::DateTime::parse_from_rfc3339(r).ok()).map(|d| (chrono::Utc::now() - d.with_timezone(&chrono::Utc)).num_days());
        let out = json!({"domain": org, "registered": registered, "expires": event("expiration"), "updated": event("last changed"), "registrar": registrar, "age_days": age_days, "checked": db::now()});
        db::set_setting(&state.db(), &format!("rdap:{org}"), &out.to_string())?;
        Ok(out)
    })()
    .map_err(err)
}
