//! IMAP: one worker thread per account owns the connection and runs jobs in order.

use crate::db::{self, Account, Folder};
use crate::{classify, mailparse, oauth, secrets, AppState};
use anyhow::{anyhow, bail, Context, Result};
use imap::types::{Flag, NameAttribute};
use rusqlite::params;
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

pub type Sess = imap::Session<native_tls::TlsStream<TcpStream>>;

const INITIAL_BATCH: usize = 200;
const OLDER_BATCH: usize = 100;
/// Messages larger than this are listed from headers only; the body is fetched when opened.
const EAGER_BODY_LIMIT: u32 = 1_500_000;

pub enum Job {
    SyncAll,
    SyncFolder(i64),
    LoadOlder(i64),
    Flags { path: String, uids: Vec<u32>, flag: &'static str, add: bool },
    Move { from: String, uids: Vec<u32>, to: String },
    Delete { path: String, uids: Vec<u32> },
    CreateFolder(String),
    DeleteFolder(String),
    Append { path: String, raw: Vec<u8> },
    FetchBody { path: String, uid: u32, reply: mpsc::Sender<Result<Vec<u8>, String>> },
    Stop,
}

struct XOAuth2 {
    user: String,
    token: String,
}

impl imap::Authenticator for XOAuth2 {
    type Response = String;
    fn process(&self, _challenge: &[u8]) -> String {
        format!("user={}\x01auth=Bearer {}\x01\x01", self.user, self.token)
    }
}

/// Returns (secret, is_oauth). OAuth access tokens are cached in memory and refreshed when stale.
pub fn credentials(state: &AppState, acct: &Account) -> Result<(String, bool)> {
    if acct.auth != "oauth" {
        return Ok((secrets::get(acct.id, "password")?, false));
    }
    if let Some((tok, exp)) = state.tokens.lock().unwrap().get(&acct.id) {
        if *exp > Instant::now() + Duration::from_secs(120) {
            return Ok((tok.clone(), true));
        }
    }
    let refresh = secrets::get(acct.id, "refresh")?;
    let client_secret = secrets::get(acct.id, "client_secret").unwrap_or_default();
    let t = oauth::refresh(&acct.provider, &acct.oauth_client_id, &client_secret, &refresh)?;
    if let Some(new_refresh) = &t.refresh {
        if *new_refresh != refresh {
            secrets::set(acct.id, "refresh", new_refresh)?;
        }
    }
    state.tokens.lock().unwrap().insert(acct.id, (t.access.clone(), Instant::now() + Duration::from_secs(t.expires_in)));
    Ok((t.access, true))
}

pub fn connect(host: &str, port: u16, user: &str, secret: &str, is_oauth: bool) -> Result<Sess> {
    Ok(connect_with(host, port, user, secret, is_oauth)?.0)
}

/// Also returns a handle to the underlying socket, so its timeouts can be set again later.
fn connect_with(host: &str, port: u16, user: &str, secret: &str, is_oauth: bool) -> Result<(Sess, TcpStream)> {
    let addr = (host, port).to_socket_addrs().with_context(|| format!("Could not find the mail server {host}"))?.next().ok_or_else(|| anyhow!("Could not find the mail server {host}"))?;
    let tcp = TcpStream::connect_timeout(&addr, Duration::from_secs(20)).with_context(|| format!("Could not connect to {host}:{port}"))?;
    tcp.set_read_timeout(Some(Duration::from_secs(90)))?;
    tcp.set_write_timeout(Some(Duration::from_secs(90)))?;
    let raw = tcp.try_clone()?;
    let tls = native_tls::TlsConnector::builder().min_protocol_version(Some(native_tls::Protocol::Tlsv12)).build()?;
    let stream = tls.connect(host, tcp).map_err(|e| anyhow!("Secure connection to {host} failed: {e}"))?;
    let mut client = imap::Client::new(stream);
    client.read_greeting().map_err(|e| anyhow!("{host} did not answer like a mail server: {e}"))?;
    let sess = if is_oauth {
        client.authenticate("XOAUTH2", &XOAuth2 { user: user.to_string(), token: secret.to_string() }).map_err(|(e, _)| anyhow!("The mail server rejected the sign-in: {e}"))?
    } else {
        client.login(user, secret).map_err(|(e, _)| anyhow!("The mail server rejected the sign-in: {e}"))?
    };
    Ok((sess, raw))
}

pub fn spawn(state: Arc<AppState>, account_id: i64) -> mpsc::Sender<Job> {
    let (tx, rx) = mpsc::channel();
    let (wstate, wtx) = (state.clone(), tx.clone());
    std::thread::spawn(move || worker(state, account_id, rx));
    std::thread::spawn(move || watcher(wstate, account_id, wtx));
    tx
}

/// Instant mail: a second connection sits in IMAP IDLE on the inbox and asks the worker to sync the
/// moment the server reports a change. It never touches the worker's own connection, so a failure
/// here only means mail arrives on the regular timer instead.
fn watcher(state: Arc<AppState>, id: i64, tx: mpsc::Sender<Job>) {
    let mut wait = Duration::from_secs(20);
    loop {
        // The first wait also lets the worker finish its opening sync, which creates the folder list.
        std::thread::sleep(wait);
        let started = Instant::now();
        // A malformed server reply can make the mail library panic; that must not end instant mail for good.
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| watch_inbox(&state, id, &tx)));
        match outcome {
            Ok(Ok(false)) => return, // the server has no IDLE, or the account is gone
            // A connection that held for a while was healthy, so the next attempt comes quickly.
            _ if started.elapsed() > Duration::from_secs(120) => wait = Duration::from_secs(20),
            _ => wait = (wait * 2).min(Duration::from_secs(900)),
        }
    }
}

fn watch_inbox(state: &AppState, id: i64, tx: &mpsc::Sender<Job>) -> Result<bool> {
    let acct = match db::account(&state.db(), id) {
        Ok(a) => a,
        Err(_) => return Ok(false),
    };
    let Some(inbox) = db::folder_by_role(&state.db(), id, "inbox")? else {
        bail!("no inbox yet");
    };
    let (secret, is_oauth) = credentials(state, &acct)?;
    let (mut s, raw) = connect_with(&acct.imap_host, acct.imap_port, &acct.email, &secret, is_oauth)?;
    if !s.capabilities()?.has_str("IDLE") {
        let _ = s.logout();
        return Ok(false);
    }
    s.select(&inbox.path)?;
    // Anything that arrived while this connection was down is picked up now.
    if tx.send(Job::SyncFolder(inbox.id)).is_err() {
        let _ = s.logout();
        return Ok(false);
    }
    loop {
        // Servers drop idle connections after about half an hour, so the wait is renewed well before that.
        let outcome = s.idle()?.wait_with_timeout(Duration::from_secs(9 * 60))?;
        // The wait leaves the socket without a time limit; put it back so a silent server cannot hang this thread.
        let _ = raw.set_read_timeout(Some(Duration::from_secs(90)));
        if db::account(&state.db(), id).is_err() {
            let _ = s.logout();
            return Ok(false);
        }
        if matches!(outcome, imap::extensions::idle::WaitOutcome::MailboxChanged) && tx.send(Job::SyncFolder(inbox.id)).is_err() {
            let _ = s.logout();
            return Ok(false);
        }
    }
}

fn worker(state: Arc<AppState>, id: i64, rx: mpsc::Receiver<Job>) {
    let mut sess: Option<Sess> = None;
    loop {
        let minutes: u64 = db::setting(&state.db(), "sync_minutes", "3").parse().unwrap_or(3).clamp(1, 120);
        let job = match rx.recv_timeout(Duration::from_secs(minutes * 60)) {
            Ok(Job::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Ok(j) => j,
            Err(mpsc::RecvTimeoutError::Timeout) => Job::SyncAll,
        };
        let is_sync = matches!(job, Job::SyncAll | Job::SyncFolder(_) | Job::LoadOlder(_));
        if is_sync {
            state.emit("sync-state", json!({"account": id, "state": "syncing"}));
        }
        let had_session = sess.is_some();
        let mut result = run_guarded(&state, id, &mut sess, &job);
        if result.is_err() && had_session {
            // The connection had probably gone stale; reconnect and try once more.
            sess = None;
            result = run_guarded(&state, id, &mut sess, &job);
        }
        match result {
            Ok(()) => {
                state.emit("mail-updated", json!({"account": id}));
                state.emit("sync-state", json!({"account": id, "state": "idle", "at": db::now()}));
            }
            Err(e) => {
                sess = None;
                let msg = format!("{e:#}");
                if let Job::FetchBody { reply, .. } = &job {
                    let _ = reply.send(Err(msg.clone()));
                }
                state.emit("mail-updated", json!({"account": id}));
                state.emit("sync-state", json!({"account": id, "state": "error", "message": msg}));
            }
        }
    }
    if let Some(mut s) = sess {
        let _ = s.logout();
    }
}

fn uid_set(uids: &[u32]) -> String {
    uids.iter().map(|u| u.to_string()).collect::<Vec<_>>().join(",")
}

/// Runs a job so that a panic inside the mail library (a malformed server reply) fails that one job
/// instead of ending the account's worker for the rest of the session.
fn run_guarded(state: &AppState, id: i64, sess: &mut Option<Sess>, job: &Job) -> Result<()> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(state, id, sess, job))) {
        Ok(r) => r,
        Err(_) => {
            *sess = None;
            Err(anyhow!("The mail server sent a reply this app could not read"))
        }
    }
}

fn run(state: &AppState, id: i64, sess: &mut Option<Sess>, job: &Job) -> Result<()> {
    let acct = db::account(&state.db(), id)?;
    if sess.is_none() {
        let (secret, is_oauth) = credentials(state, &acct)?;
        *sess = Some(connect(&acct.imap_host, acct.imap_port, &acct.email, &secret, is_oauth)?);
    }
    let s = sess.as_mut().unwrap();
    match job {
        Job::SyncAll => {
            let folders = refresh_folders(state, s, &acct)?;
            state.emit("mail-updated", json!({"account": id}));
            let mut prog = Progress::start(state, s, &acct, &folders);
            for f in &folders {
                // One folder the server refuses (a shared folder, say) must not stop the rest. A dead
                // connection still ends the run, so the worker reconnects.
                if let Err(e) = sync_folder(state, s, &acct, f, false, Some(&mut prog)) {
                    if f.role == "inbox" || s.noop().is_err() {
                        return Err(e);
                    }
                }
                state.emit("mail-updated", json!({"account": id}));
            }
        }
        Job::SyncFolder(fid) => {
            let f = db::folder(&state.db(), *fid)?;
            let extra = sync_folder(state, s, &acct, &f, false, None)?;
            sync_paths(state, s, &acct, &extra)?;
        }
        Job::LoadOlder(fid) => {
            let f = db::folder(&state.db(), *fid)?;
            sync_folder(state, s, &acct, &f, true, None)?;
        }
        Job::Flags { path, uids, flag, add } => {
            s.select(path)?;
            s.uid_store(uid_set(uids), format!("{}FLAGS.SILENT ({flag})", if *add { "+" } else { "-" }))?;
        }
        Job::Move { from, uids, to } => {
            s.select(from)?;
            move_uids(s, uids, to)?;
            sync_paths(state, s, &acct, &[to.clone(), from.clone()])?;
        }
        Job::Delete { path, uids } => {
            s.select(path)?;
            let set = uid_set(uids);
            s.uid_store(&set, "+FLAGS.SILENT (\\Deleted)")?;
            if s.uid_expunge(&set).is_err() {
                s.expunge()?;
            }
        }
        Job::CreateFolder(path) => {
            s.create(path)?;
            let _ = s.subscribe(path);
            refresh_folders(state, s, &acct)?;
        }
        Job::DeleteFolder(path) => {
            s.select("INBOX")?;
            s.delete(path)?;
            refresh_folders(state, s, &acct)?;
        }
        Job::Append { path, raw } => {
            s.append_with_flags(path, raw, &[Flag::Seen])?;
            // A failure here must not repeat the upload, which would leave two copies in Sent.
            let _ = sync_paths(state, s, &acct, &[path.clone()]);
        }
        Job::FetchBody { path, uid, reply } => {
            s.select(path)?;
            let fetched = s.uid_fetch(uid.to_string(), "BODY.PEEK[]")?;
            let body = fetched.iter().find_map(|f| f.body()).ok_or_else(|| anyhow!("The server no longer has this message"))?;
            let _ = reply.send(Ok(body.to_vec()));
        }
        Job::Stop => {}
    }
    Ok(())
}

fn sync_paths(state: &AppState, s: &mut Sess, acct: &Account, paths: &[String]) -> Result<()> {
    for p in paths {
        let f = db::folder_by_path(&state.db(), acct.id, p)?;
        if let Some(f) = f {
            sync_folder(state, s, acct, &f, false, None)?;
        }
    }
    Ok(())
}

fn move_uids(s: &mut Sess, uids: &[u32], to: &str) -> Result<()> {
    if uids.is_empty() {
        return Ok(());
    }
    let set = uid_set(uids);
    let has_move = s.capabilities().map(|c| c.has_str("MOVE")).unwrap_or(false);
    if has_move {
        s.uid_mv(&set, to)?;
    } else {
        s.uid_copy(&set, to)?;
        s.uid_store(&set, "+FLAGS.SILENT (\\Deleted)")?;
        if s.uid_expunge(&set).is_err() {
            s.expunge()?;
        }
    }
    Ok(())
}

fn role_for(path: &str, attrs: &[String], delim: &str) -> &'static str {
    for a in attrs {
        match a.as_str() {
            "\\sent" => return "sent",
            "\\drafts" => return "drafts",
            "\\trash" => return "trash",
            "\\junk" => return "junk",
            "\\archive" => return "archive",
            "\\all" | "\\flagged" | "\\important" => return "skip",
            _ => {}
        }
    }
    if path.eq_ignore_ascii_case("INBOX") {
        return "inbox";
    }
    let last = path.rsplit(delim).next().unwrap_or(path).to_ascii_lowercase();
    match last.as_str() {
        "sent" | "sent items" | "sent mail" | "sent messages" => "sent",
        "drafts" | "draft" => "drafts",
        "trash" | "deleted items" | "deleted messages" | "deleted" | "bin" => "trash",
        "junk" | "spam" | "junk email" | "junk e-mail" | "bulk mail" | "bulk" => "junk",
        "archive" | "archives" => "archive",
        _ => "custom",
    }
}

fn refresh_folders(state: &AppState, s: &mut Sess, acct: &Account) -> Result<Vec<Folder>> {
    let names = s.list(Some(""), Some("*"))?;
    let mut found: Vec<(String, String, &'static str)> = Vec::new();
    let mut taken: HashSet<&'static str> = HashSet::new();
    // Folders flagged by the server get first claim on a role.
    for pass in 0..2 {
        for n in names.iter() {
            let attrs: Vec<String> = n
                .attributes()
                .iter()
                .map(|a| match a {
                    NameAttribute::Custom(c) => c.to_ascii_lowercase(),
                    NameAttribute::NoSelect => "\\noselect".to_string(),
                    _ => String::new(),
                })
                .collect();
            if attrs.iter().any(|a| a == "\\noselect" || a == "\\nonexistent") {
                continue;
            }
            let flagged = attrs.iter().any(|a| matches!(a.as_str(), "\\sent" | "\\drafts" | "\\trash" | "\\junk" | "\\archive" | "\\all" | "\\flagged" | "\\important"));
            if (pass == 0) != (flagged || n.name().eq_ignore_ascii_case("INBOX")) {
                continue;
            }
            let delim = n.delimiter().unwrap_or("/");
            let mut role = role_for(n.name(), &attrs, delim);
            if role == "skip" {
                continue;
            }
            if role != "custom" && !taken.insert(role) {
                role = "custom";
            }
            let name = match role {
                "inbox" => "Inbox".to_string(),
                "sent" => "Sent".to_string(),
                "drafts" => "Drafts".to_string(),
                "trash" => "Trash".to_string(),
                "junk" => "Spam".to_string(),
                "archive" => "Archive".to_string(),
                _ => {
                    // The decoder panics on a malformed name (a raw "&"); such a name is shown as it is.
                    let raw_name = n.name().to_string();
                    let decoded = std::panic::catch_unwind(|| utf7_imap::decode_utf7_imap(raw_name.clone())).unwrap_or_else(|_| n.name().to_string());
                    let mut d = decoded.as_str();
                    for prefix in [format!("INBOX{delim}"), format!("[Gmail]{delim}"), format!("[Google Mail]{delim}")] {
                        if let Some(rest) = d.strip_prefix(prefix.as_str()) {
                            d = rest;
                        }
                    }
                    d.replace(delim, " / ")
                }
            };
            found.push((n.name().to_string(), name, role));
        }
    }
    let conn = state.db();
    for (path, name, role) in &found {
        db::upsert_folder(&conn, acct.id, path, name, role)?;
    }
    if !found.is_empty() {
        for f in db::folders(&conn, acct.id)? {
            if !found.iter().any(|(p, _, _)| *p == f.path) {
                conn.execute("DELETE FROM folders WHERE id=?1", [f.id])?;
            }
        }
    }
    db::folders(&conn, acct.id)
}

struct NewMsg {
    uid: u32,
    id: i64,
    name: String,
    addr: String,
    auth: i32,
    bare: bool,
}

fn ingest(state: &AppState, acct: &Account, f: &Folder, fe: &imap::types::Fetch, full: bool) -> Result<Option<NewMsg>> {
    let Some(uid) = fe.uid else { return Ok(None) };
    let Some(body) = (if full { fe.body() } else { fe.header() }) else { return Ok(None) };
    let internal = fe.internal_date().map(|d| d.timestamp()).unwrap_or_else(db::now);
    let p = mailparse::parse(body, &acct.provider, internal);
    let flags = fe.flags();
    let has = |want: &Flag| flags.iter().any(|x| x == want);
    let conn = state.db();
    let id = db::insert_msg(&conn, acct.id, f.id, uid as i64, &p, has(&Flag::Seen), has(&Flag::Flagged), has(&Flag::Answered), fe.size.unwrap_or(body.len() as u32) as i64, if full { Some(body) } else { None })?;
    if f.role == "sent" {
        db::add_sent_to(&conn, &p.recipients)?;
    }
    Ok(Some(NewMsg { uid, id, name: p.from_name, addr: p.from_addr, auth: p.auth, bare: p.bare }))
}

/// How far a full sync has got, for the progress bar on the start-up screen and in the sidebar.
struct Progress {
    account: i64,
    /// Nothing was stored for this account when the sync began: its first download.
    first: bool,
    done: usize,
    total: usize,
    /// Downloads expected per folder not opened yet, replaced by the exact count once it is.
    guess: HashMap<i64, usize>,
}

impl Progress {
    /// On a first download the server is asked up front how much each folder holds, so the bar covers
    /// the whole job from the start. Later syncs learn their size folder by folder, and usually have
    /// nothing to download, so they cost no extra round trips.
    fn start(state: &AppState, s: &mut Sess, acct: &Account, folders: &[Folder]) -> Progress {
        let first = !state.db().query_row("SELECT EXISTS(SELECT 1 FROM messages WHERE account_id=?1)", [acct.id], |r| r.get::<_, bool>(0)).unwrap_or(true);
        let mut p = Progress { account: acct.id, first, done: 0, total: 0, guess: HashMap::new() };
        if first {
            // The library hands STATUS answers to its side channel rather than returning them.
            while s.unsolicited_responses.try_recv().is_ok() {}
            for f in folders {
                if s.status(&f.path, "(MESSAGES)").is_err() {
                    continue;
                }
                while let Ok(r) = s.unsolicited_responses.try_recv() {
                    if let imap::types::UnsolicitedResponse::Status { attributes, .. } = r {
                        for a in attributes {
                            if let imap::types::StatusAttribute::Messages(n) = a {
                                let n = (n as usize).min(INITIAL_BATCH);
                                p.guess.insert(f.id, n);
                                p.total += n;
                            }
                        }
                    }
                }
            }
            p.report(state, None);
        }
        p
    }

    /// The folder is open and its exact number of new messages is known.
    fn plan(&mut self, state: &AppState, f: &Folder, count: usize) {
        let guess = self.guess.remove(&f.id).unwrap_or(0);
        self.total = self.total + count - guess.min(self.total);
        if count > 0 || guess > 0 {
            self.report(state, Some(f));
        }
    }

    fn step(&mut self, state: &AppState, f: &Folder, n: usize) {
        self.done = (self.done + n).min(self.total);
        self.report(state, Some(f));
    }

    fn report(&self, state: &AppState, f: Option<&Folder>) {
        if self.total == 0 && !self.first {
            return;
        }
        state.emit(
            "sync-progress",
            json!({"account": self.account, "first": self.first, "done": self.done, "total": self.total,
                   "folder": f.map(|f| f.name.as_str()).unwrap_or(""), "role": f.map(|f| f.role.as_str()).unwrap_or("")}),
        );
    }
}

/// Brings one folder up to date. Returns other folder paths that received mail through rules.
fn sync_folder(state: &AppState, s: &mut Sess, acct: &Account, f: &Folder, older: bool, mut prog: Option<&mut Progress>) -> Result<Vec<String>> {
    let mb = s.select(&f.path).with_context(|| format!("Could not open the folder {}", f.name))?;
    let validity = mb.uid_validity.unwrap_or(0) as i64;
    let known = {
        let conn = state.db();
        if f.uidvalidity != 0 && f.uidvalidity != validity {
            conn.execute("DELETE FROM messages WHERE folder_id=?1", [f.id])?;
        }
        conn.execute("UPDATE folders SET uidvalidity=?2 WHERE id=?1", params![f.id, validity])?;
        db::folder_uids(&conn, f.id)?
    };
    if mb.exists == 0 {
        let conn = state.db();
        conn.execute("DELETE FROM messages WHERE folder_id=?1", [f.id])?;
        conn.execute("UPDATE folders SET unread=0,total=0 WHERE id=?1", [f.id])?;
        drop(conn);
        if let Some(p) = prog.as_mut() {
            p.plan(state, f, 0);
        }
        return Ok(vec![]);
    }

    // What the server holds from the oldest known message onward: flags, and which messages exist.
    let mut live: HashMap<u32, (bool, bool, bool)> = HashMap::new();
    if let Some(&min) = known.keys().min() {
        let fetched = s.uid_fetch(format!("{min}:*"), "(UID FLAGS)")?;
        for fe in fetched.iter() {
            if let Some(uid) = fe.uid {
                let fl = fe.flags();
                live.insert(uid, (fl.contains(&Flag::Seen), fl.contains(&Flag::Flagged), fl.contains(&Flag::Answered)));
            }
        }
    }

    let mut new_uids: Vec<u32> = if known.is_empty() || older {
        let query = match known.keys().min() {
            Some(&min) if older => {
                if min <= 1 {
                    return Ok(vec![]);
                }
                format!("UID 1:{}", min - 1)
            }
            _ => "ALL".to_string(),
        };
        let mut all: Vec<u32> = s.uid_search(query)?.into_iter().filter(|u| !known.contains_key(u)).collect();
        all.sort_unstable();
        let keep = if older { OLDER_BATCH } else { INITIAL_BATCH };
        all.split_off(all.len().saturating_sub(keep))
    } else {
        // Everything on the server that is missing here, not just what is newer than the newest known
        // message. This also recovers mail skipped when an earlier sync was cut off, and messages whose
        // move or delete never reached the server.
        let min = *known.keys().min().unwrap();
        live.keys().copied().filter(|u| *u > min && !known.contains_key(u)).collect()
    };
    new_uids.sort_unstable();
    if let Some(p) = prog.as_mut() {
        p.plan(state, f, new_uids.len());
    }

    // Flag changes and deletions made elsewhere (phone, webmail).
    if !known.is_empty() {
        let conn = state.db();
        for (uid, (id, seen, flagged, answered)) in &known {
            match live.get(uid) {
                None => {
                    conn.execute("DELETE FROM messages WHERE id=?1", [id])?;
                }
                Some(&(s2, f2, a2)) if (s2, f2, a2) != (*seen, *flagged, *answered) => {
                    conn.execute("UPDATE messages SET seen=?2,flagged=?3,answered=?4 WHERE id=?1", params![id, s2, f2, a2])?;
                }
                _ => {}
            }
        }
    }

    let mut sizes: HashMap<u32, u32> = HashMap::new();
    for chunk in new_uids.chunks(100) {
        for fe in s.uid_fetch(uid_set(chunk), "(UID RFC822.SIZE)")?.iter() {
            if let Some(uid) = fe.uid {
                sizes.insert(uid, fe.size.unwrap_or(0));
            }
        }
    }
    new_uids.reverse(); // newest first, so the top of the list fills in first
    let (small, large): (Vec<u32>, Vec<u32>) = new_uids.iter().partition(|u| sizes.get(u).copied().unwrap_or(0) <= EAGER_BODY_LIMIT);
    let mut added: Vec<NewMsg> = Vec::new();
    for chunk in small.chunks(15) {
        let fetched = s.uid_fetch(uid_set(chunk), "(UID FLAGS RFC822.SIZE INTERNALDATE BODY.PEEK[])")?;
        for fe in fetched.iter() {
            if let Some(m) = ingest(state, acct, f, fe, true)? {
                added.push(m);
            }
        }
        state.emit("mail-updated", json!({"account": acct.id}));
        if let Some(p) = prog.as_mut() {
            p.step(state, f, chunk.len());
        }
    }
    for chunk in large.chunks(25) {
        let fetched = s.uid_fetch(uid_set(chunk), "(UID FLAGS RFC822.SIZE INTERNALDATE BODY.PEEK[HEADER])")?;
        for fe in fetched.iter() {
            if let Some(m) = ingest(state, acct, f, fe, false)? {
                added.push(m);
            }
        }
        if let Some(p) = prog.as_mut() {
            p.step(state, f, chunk.len());
        }
    }

    let mut touched = Vec::new();
    if f.role == "inbox" && !older && !added.is_empty() {
        touched = apply_rules(state, s, acct, &added)?;
    }
    let unseen = s.uid_search("UNSEEN").map(|u| u.len()).unwrap_or(0);
    let total = if touched.is_empty() { mb.exists as i64 } else { s.uid_search("ALL").map(|u| u.len() as i64).unwrap_or(mb.exists as i64) };
    state.db().execute("UPDATE folders SET unread=?2,total=?3 WHERE id=?1", params![f.id, unseen as i64, total])?;
    Ok(touched)
}

/// Blocked senders go to Spam; senders with a filing rule go to their folder.
fn apply_rules(state: &AppState, s: &mut Sess, acct: &Account, added: &[NewMsg]) -> Result<Vec<String>> {
    let mut moves: HashMap<String, Vec<(u32, i64)>> = HashMap::new();
    {
        let conn = state.db();
        let ctx = db::load_ctx(&conn)?;
        let rules = db::rules(&conn)?;
        let junk = db::folder_by_role(&conn, acct.id, "junk")?;
        let junk_suspicious = db::setting(&conn, "junk_suspicious", "0") == "1";
        // Optional: mail the provider checked and found no verification for at all, from a sender you do
        // not know. Known senders and anything with even one passing check are left alone.
        let junk_unverified = db::setting(&conn, "junk_unverified", "0") == "1";
        for m in added {
            let tr = classify::classify(&ctx, &m.name, &m.addr, m.auth);
            if tr.level == "blocked" || (junk_suspicious && tr.level == "suspicious") || (junk_unverified && m.bare && tr.level == "unknown") {
                if let Some(j) = &junk {
                    moves.entry(j.path.clone()).or_default().push((m.uid, m.id));
                    db::bump(&conn, "spam_blocked", 1)?;
                    let d = classify::domain_of(&m.addr);
                    conn.execute(
                        "UPDATE rules SET hits=hits+1 WHERE kind='block' AND value IN (?1,?2,?3)",
                        params![m.addr, format!("@{d}"), format!("@{}", classify::org_domain(&d))],
                    )?;
                }
            } else if let Some((rule_id, path)) = db::file_rule_for(&rules, &m.addr) {
                if db::folder_by_path(&conn, acct.id, &path)?.is_some() {
                    moves.entry(path).or_default().push((m.uid, m.id));
                    db::bump(&conn, "auto_filed", 1)?;
                    conn.execute("UPDATE rules SET hits=hits+1 WHERE id=?1", [rule_id])?;
                }
            }
        }
    }
    let mut touched = Vec::new();
    for (to, items) in moves {
        let uids: Vec<u32> = items.iter().map(|x| x.0).collect();
        move_uids(s, &uids, &to)?;
        let conn = state.db();
        for (_, id) in &items {
            conn.execute("DELETE FROM messages WHERE id=?1", [id])?;
        }
        touched.push(to);
    }
    Ok(touched)
}

/// Used when adding an account: proves the settings work before anything is saved.
pub fn test_login(host: &str, port: u16, user: &str, secret: &str, is_oauth: bool) -> Result<()> {
    let mut s = connect(host, port, user, secret, is_oauth)?;
    if s.select("INBOX").is_err() {
        bail!("Signed in, but the server has no INBOX for this account");
    }
    let _ = s.logout();
    Ok(())
}
