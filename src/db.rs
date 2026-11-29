//! Local SQLite cache. Passwords and tokens are never stored here (see secrets.rs).

use crate::classify::{Ctx, Hist};
use crate::mailparse::Parsed;
use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::Serialize;
use std::collections::HashMap;

pub fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

pub fn init(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON;
        PRAGMA synchronous=NORMAL; PRAGMA temp_store=MEMORY; PRAGMA cache_size=-32000; PRAGMA mmap_size=268435456;
        CREATE TABLE IF NOT EXISTS accounts(
            id INTEGER PRIMARY KEY, email TEXT NOT NULL, name TEXT NOT NULL, provider TEXT NOT NULL,
            imap_host TEXT NOT NULL DEFAULT '', imap_port INTEGER NOT NULL DEFAULT 993,
            smtp_host TEXT NOT NULL DEFAULT '', smtp_port INTEGER NOT NULL DEFAULT 465,
            auth TEXT NOT NULL, oauth_client_id TEXT NOT NULL DEFAULT '');
        CREATE TABLE IF NOT EXISTS folders(
            id INTEGER PRIMARY KEY, account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
            path TEXT NOT NULL, name TEXT NOT NULL, role TEXT NOT NULL, uidvalidity INTEGER NOT NULL DEFAULT 0,
            unread INTEGER NOT NULL DEFAULT 0, total INTEGER NOT NULL DEFAULT 0, UNIQUE(account_id, path));
        CREATE TABLE IF NOT EXISTS messages(
            id INTEGER PRIMARY KEY, account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
            folder_id INTEGER NOT NULL REFERENCES folders(id) ON DELETE CASCADE, uid INTEGER NOT NULL,
            message_id TEXT NOT NULL DEFAULT '', from_name TEXT NOT NULL DEFAULT '', from_addr TEXT NOT NULL DEFAULT '',
            to_addrs TEXT NOT NULL DEFAULT '', cc_addrs TEXT NOT NULL DEFAULT '', reply_to TEXT NOT NULL DEFAULT '',
            subject TEXT NOT NULL DEFAULT '', snippet TEXT NOT NULL DEFAULT '', date INTEGER NOT NULL DEFAULT 0,
            seen INTEGER NOT NULL DEFAULT 0, flagged INTEGER NOT NULL DEFAULT 0, answered INTEGER NOT NULL DEFAULT 0,
            has_attach INTEGER NOT NULL DEFAULT 0, size INTEGER NOT NULL DEFAULT 0,
            spf TEXT NOT NULL DEFAULT 'none', dkim TEXT NOT NULL DEFAULT 'none', dmarc TEXT NOT NULL DEFAULT 'none',
            auth INTEGER NOT NULL DEFAULT 0, list_unsub TEXT NOT NULL DEFAULT '', remote_images INTEGER NOT NULL DEFAULT 0,
            trackers INTEGER NOT NULL DEFAULT 0, refs TEXT NOT NULL DEFAULT '', raw BLOB, UNIQUE(folder_id, uid));
        CREATE INDEX IF NOT EXISTS idx_msg_folder_date ON messages(folder_id, date DESC);
        CREATE INDEX IF NOT EXISTS idx_msg_from ON messages(account_id, from_addr);
        CREATE INDEX IF NOT EXISTS idx_msg_date ON messages(date DESC);
        CREATE TABLE IF NOT EXISTS senders(
            addr TEXT PRIMARY KEY, icon TEXT NOT NULL DEFAULT '', color TEXT NOT NULL DEFAULT '', image TEXT NOT NULL DEFAULT '',
            note TEXT NOT NULL DEFAULT '', load_images INTEGER NOT NULL DEFAULT 0);
        CREATE TABLE IF NOT EXISTS rules(
            id INTEGER PRIMARY KEY, kind TEXT NOT NULL, value TEXT NOT NULL, folder TEXT NOT NULL DEFAULT '',
            created INTEGER NOT NULL, hits INTEGER NOT NULL DEFAULT 0, UNIQUE(kind, value));
        CREATE TABLE IF NOT EXISTS sent_to(addr TEXT PRIMARY KEY, n INTEGER NOT NULL DEFAULT 0);
        CREATE TABLE IF NOT EXISTS pins(message_id TEXT PRIMARY KEY);
        CREATE TABLE IF NOT EXISTS settings(key TEXT PRIMARY KEY, value TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS counters(day TEXT NOT NULL, key TEXT NOT NULL, n INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(day, key));
        CREATE VIRTUAL TABLE IF NOT EXISTS msg_fts USING fts5(subject, sender, body, tokenize='unicode61 remove_diacritics 2');
        CREATE TRIGGER IF NOT EXISTS msg_fts_del AFTER DELETE ON messages BEGIN DELETE FROM msg_fts WHERE rowid=old.id; END;
        CREATE TABLE IF NOT EXISTS sender_history(
            addr TEXT PRIMARY KEY, first INTEGER NOT NULL, last INTEGER NOT NULL, pass_n INTEGER NOT NULL DEFAULT 0, fail_n INTEGER NOT NULL DEFAULT 0,
            total INTEGER NOT NULL DEFAULT 0, reply_dom TEXT NOT NULL DEFAULT '', reply_n INTEGER NOT NULL DEFAULT 0);
        CREATE TABLE IF NOT EXISTS sender_seen(addr TEXT NOT NULL, key TEXT NOT NULL, PRIMARY KEY(addr, key)) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS drafts(
            id INTEGER PRIMARY KEY, account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
            to_addrs TEXT NOT NULL DEFAULT '', cc TEXT NOT NULL DEFAULT '', bcc TEXT NOT NULL DEFAULT '', subject TEXT NOT NULL DEFAULT '',
            body TEXT NOT NULL DEFAULT '', in_reply_to TEXT NOT NULL DEFAULT '', refs TEXT NOT NULL DEFAULT '', reply_to_id INTEGER, updated INTEGER NOT NULL);",
    )?;
    // Sender history starts from the mail already on this PC the first time this version runs.
    // It is rebuilt once more for version 2, which counts each message once however many folders hold it.
    if setting(conn, "history_seeded", "0") != "2" {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch("DELETE FROM sender_history; DELETE FROM sender_seen;")?;
        let rows: Vec<(String, String, String, i64, i32, String)> = {
            let mut st = tx.prepare(
                "SELECT m.from_addr,m.message_id,m.subject,m.date,m.auth,m.reply_to FROM messages m JOIN folders f ON f.id=m.folder_id
                 WHERE m.from_addr<>'' AND f.role NOT IN ('sent','drafts') ORDER BY m.date",
            )?;
            let r = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
            r
        };
        for (addr, mid, subject, date, auth, reply_to) in &rows {
            note_sender(&tx, addr, mid, subject, *date, *auth, reply_to)?;
        }
        set_setting(&tx, "history_seeded", "2")?;
        tx.commit()?;
    }
    Ok(())
}

#[derive(Serialize, Clone, Debug)]
pub struct Account {
    pub id: i64,
    pub email: String,
    pub name: String,
    pub provider: String,
    pub imap_host: String,
    pub imap_port: u16,
    pub smtp_host: String,
    pub smtp_port: u16,
    pub auth: String,
    pub oauth_client_id: String,
}

fn account_row(r: &Row) -> rusqlite::Result<Account> {
    Ok(Account {
        id: r.get(0)?,
        email: r.get(1)?,
        name: r.get(2)?,
        provider: r.get(3)?,
        imap_host: r.get(4)?,
        imap_port: r.get(5)?,
        smtp_host: r.get(6)?,
        smtp_port: r.get(7)?,
        auth: r.get(8)?,
        oauth_client_id: r.get(9)?,
    })
}

const ACCOUNT_COLS: &str = "id,email,name,provider,imap_host,imap_port,smtp_host,smtp_port,auth,oauth_client_id";

pub fn accounts(conn: &Connection) -> Result<Vec<Account>> {
    let mut st = conn.prepare(&format!("SELECT {ACCOUNT_COLS} FROM accounts ORDER BY id"))?;
    let rows = st.query_map([], account_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn account(conn: &Connection, id: i64) -> Result<Account> {
    Ok(conn.query_row(&format!("SELECT {ACCOUNT_COLS} FROM accounts WHERE id=?1"), [id], account_row)?)
}

pub fn insert_account(conn: &Connection, a: &Account) -> Result<i64> {
    conn.execute(
        "INSERT INTO accounts(email,name,provider,imap_host,imap_port,smtp_host,smtp_port,auth,oauth_client_id) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        params![a.email, a.name, a.provider, a.imap_host, a.imap_port, a.smtp_host, a.smtp_port, a.auth, a.oauth_client_id],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn delete_account(conn: &Connection, id: i64) -> Result<()> {
    conn.execute("DELETE FROM accounts WHERE id=?1", [id])?;
    Ok(())
}

#[derive(Serialize, Clone, Debug)]
pub struct Folder {
    pub id: i64,
    pub account_id: i64,
    pub path: String,
    pub name: String,
    pub role: String,
    pub uidvalidity: i64,
    pub unread: i64,
    pub total: i64,
}

fn folder_row(r: &Row) -> rusqlite::Result<Folder> {
    Ok(Folder { id: r.get(0)?, account_id: r.get(1)?, path: r.get(2)?, name: r.get(3)?, role: r.get(4)?, uidvalidity: r.get(5)?, unread: r.get(6)?, total: r.get(7)? })
}

const FOLDER_COLS: &str = "id,account_id,path,name,role,uidvalidity,unread,total";

pub fn folders(conn: &Connection, account_id: i64) -> Result<Vec<Folder>> {
    let mut st = conn.prepare(&format!(
        "SELECT {FOLDER_COLS} FROM folders WHERE account_id=?1 ORDER BY CASE role WHEN 'inbox' THEN 0 WHEN 'sent' THEN 1 WHEN 'drafts' THEN 2 WHEN 'archive' THEN 3 WHEN 'junk' THEN 4 WHEN 'trash' THEN 5 ELSE 6 END, name COLLATE NOCASE"
    ))?;
    let rows = st.query_map([account_id], folder_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn all_folders(conn: &Connection) -> Result<Vec<Folder>> {
    let mut st = conn.prepare_cached(&format!("SELECT {FOLDER_COLS} FROM folders"))?;
    let rows = st.query_map([], folder_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn folder(conn: &Connection, id: i64) -> Result<Folder> {
    Ok(conn.query_row(&format!("SELECT {FOLDER_COLS} FROM folders WHERE id=?1"), [id], folder_row)?)
}

pub fn folder_by_role(conn: &Connection, account_id: i64, role: &str) -> Result<Option<Folder>> {
    Ok(conn
        .query_row(&format!("SELECT {FOLDER_COLS} FROM folders WHERE account_id=?1 AND role=?2 ORDER BY id LIMIT 1"), params![account_id, role], folder_row)
        .optional()?)
}

pub fn folder_by_path(conn: &Connection, account_id: i64, path: &str) -> Result<Option<Folder>> {
    Ok(conn
        .query_row(&format!("SELECT {FOLDER_COLS} FROM folders WHERE account_id=?1 AND path=?2"), params![account_id, path], folder_row)
        .optional()?)
}

pub fn upsert_folder(conn: &Connection, account_id: i64, path: &str, name: &str, role: &str) -> Result<i64> {
    conn.execute(
        "INSERT INTO folders(account_id,path,name,role) VALUES(?1,?2,?3,?4) ON CONFLICT(account_id,path) DO UPDATE SET name=?3, role=?4",
        params![account_id, path, name, role],
    )?;
    Ok(conn.query_row("SELECT id FROM folders WHERE account_id=?1 AND path=?2", params![account_id, path], |r| r.get(0))?)
}

/// Recount a folder from the local cache (used for the demo account and after local changes).
pub fn recount_folder(conn: &Connection, folder_id: i64) -> Result<()> {
    conn.execute(
        "UPDATE folders SET unread=(SELECT COUNT(*) FROM messages WHERE folder_id=?1 AND seen=0), total=(SELECT COUNT(*) FROM messages WHERE folder_id=?1) WHERE id=?1",
        [folder_id],
    )?;
    Ok(())
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct Msg {
    pub id: i64,
    pub account_id: i64,
    pub folder_id: i64,
    pub uid: i64,
    pub message_id: String,
    pub from_name: String,
    pub from_addr: String,
    pub to: String,
    pub cc: String,
    pub reply_to: String,
    pub subject: String,
    pub snippet: String,
    pub date: i64,
    pub seen: bool,
    pub flagged: bool,
    pub answered: bool,
    pub has_attach: bool,
    pub size: i64,
    pub spf: String,
    pub dkim: String,
    pub dmarc: String,
    pub auth: i32,
    pub list_unsub: String,
    pub remote_images: i64,
    pub trackers: i64,
    pub refs: String,
    pub has_raw: bool,
    pub pinned: bool,
}

pub const MSG_COLS: &str = "m.id,m.account_id,m.folder_id,m.uid,m.message_id,m.from_name,m.from_addr,m.to_addrs,m.cc_addrs,m.reply_to,m.subject,m.snippet,m.date,m.seen,m.flagged,m.answered,m.has_attach,m.size,m.spf,m.dkim,m.dmarc,m.auth,m.list_unsub,m.remote_images,m.trackers,m.refs,m.raw IS NOT NULL,EXISTS(SELECT 1 FROM pins p WHERE p.message_id=m.message_id AND m.message_id<>'')";

pub fn msg_row(r: &Row) -> rusqlite::Result<Msg> {
    Ok(Msg {
        id: r.get(0)?,
        account_id: r.get(1)?,
        folder_id: r.get(2)?,
        uid: r.get(3)?,
        message_id: r.get(4)?,
        from_name: r.get(5)?,
        from_addr: r.get(6)?,
        to: r.get(7)?,
        cc: r.get(8)?,
        reply_to: r.get(9)?,
        subject: r.get(10)?,
        snippet: r.get(11)?,
        date: r.get(12)?,
        seen: r.get(13)?,
        flagged: r.get(14)?,
        answered: r.get(15)?,
        has_attach: r.get(16)?,
        size: r.get(17)?,
        spf: r.get(18)?,
        dkim: r.get(19)?,
        dmarc: r.get(20)?,
        auth: r.get(21)?,
        list_unsub: r.get(22)?,
        remote_images: r.get(23)?,
        trackers: r.get(24)?,
        refs: r.get(25)?,
        has_raw: r.get(26)?,
        pinned: r.get(27)?,
    })
}

pub fn msg(conn: &Connection, id: i64) -> Result<Msg> {
    Ok(conn.prepare_cached(&format!("SELECT {MSG_COLS} FROM messages m WHERE m.id=?1"))?.query_row([id], msg_row)?)
}

pub fn msgs_where(conn: &Connection, clause: &str, args: &[&dyn rusqlite::ToSql]) -> Result<Vec<Msg>> {
    let mut st = conn.prepare_cached(&format!("SELECT {MSG_COLS} FROM messages m JOIN folders f ON f.id=m.folder_id WHERE {clause}"))?;
    let rows = st.query_map(args, msg_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn msg_raw(conn: &Connection, id: i64) -> Result<Option<Vec<u8>>> {
    Ok(conn.query_row("SELECT raw FROM messages WHERE id=?1", [id], |r| r.get(0))?)
}

pub fn set_msg_raw(conn: &Connection, id: i64, raw: &[u8], p: &Parsed) -> Result<()> {
    conn.execute(
        "UPDATE messages SET raw=?2, snippet=?3, has_attach=?4, remote_images=?5, trackers=?6 WHERE id=?1",
        params![id, raw, p.snippet, p.has_attach, p.remote_images, p.trackers],
    )?;
    conn.execute("UPDATE msg_fts SET body=?2 WHERE rowid=?1", params![id, p.text])?;
    Ok(())
}

// ---------- search index ----------

pub fn index_msg(conn: &Connection, id: i64, subject: &str, from_name: &str, from_addr: &str, body: &str) -> Result<()> {
    conn.execute("DELETE FROM msg_fts WHERE rowid=?1", [id])?;
    conn.execute("INSERT INTO msg_fts(rowid,subject,sender,body) VALUES(?1,?2,?3,?4)", params![id, subject, format!("{from_name} {from_addr}"), body])?;
    Ok(())
}

/// Indexes up to `limit` messages after `after` that are not searchable yet. Returns how many rows it
/// looked at and the last id, so the caller can continue from there.
pub fn backfill_index(conn: &Connection, after: i64, limit: i64) -> Result<(usize, i64)> {
    let rows: Vec<(i64, String, String, String, Option<Vec<u8>>, bool)> = {
        let mut st = conn.prepare_cached(
            "SELECT m.id,m.subject,m.from_name,m.from_addr,CASE WHEN EXISTS(SELECT 1 FROM msg_fts WHERE rowid=m.id) THEN NULL ELSE m.raw END,EXISTS(SELECT 1 FROM msg_fts WHERE rowid=m.id) FROM messages m WHERE m.id>?1 ORDER BY m.id LIMIT ?2",
        )?;
        let r = st.query_map(params![after, limit], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
        r
    };
    let mut last = after;
    for (id, subject, name, addr, raw, indexed) in &rows {
        last = *id;
        if !indexed {
            let body = raw.as_deref().map(crate::mailparse::body_text).unwrap_or_default();
            index_msg(conn, *id, subject, name, addr, &body)?;
        }
    }
    Ok((rows.len(), last))
}

/// Turns what the user typed into a full-text query: every word must appear, and the last letters
/// of a word may still be missing ("invo" finds "invoice"). Returns None when there is nothing to search for.
pub fn fts_query(q: &str) -> Option<String> {
    let words: Vec<String> = q.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).take(12).map(|w| format!("\"{w}\"*")).collect();
    if words.is_empty() {
        None
    } else {
        Some(words.join(" "))
    }
}

// ---------- sender history ----------

/// Records one received message against its sender. A message is counted once, even when copies of it
/// sit in several folders or it is downloaded again after a move.
pub fn note_sender(conn: &Connection, addr: &str, message_id: &str, subject: &str, date: i64, auth: i32, reply_to: &str) -> Result<()> {
    if addr.is_empty() {
        return Ok(());
    }
    let addr = addr.to_ascii_lowercase();
    let key = if message_id.is_empty() { format!("{date}|{subject}") } else { message_id.to_string() };
    if conn.execute("INSERT OR IGNORE INTO sender_seen(addr,key) VALUES(?1,?2)", params![addr, key])? == 0 {
        return Ok(());
    }
    conn.execute(
        "INSERT INTO sender_history(addr,first,last,pass_n,fail_n,total) VALUES(?1,?2,?2,?3,?4,1)
         ON CONFLICT(addr) DO UPDATE SET first=MIN(first,?2), last=MAX(last,?2), pass_n=pass_n+?3, fail_n=fail_n+?4, total=total+1",
        params![addr, date, (auth == 1) as i64, (auth == -1) as i64],
    )?;
    // The usual reply destination is tracked as a running majority, so one odd message does not replace it.
    let target = if reply_to.is_empty() { addr.as_str() } else { reply_to };
    let dom = crate::classify::org_domain(&crate::classify::domain_of(&target.to_ascii_lowercase()));
    // Mail that failed verification has no say in where replies normally go.
    if dom.is_empty() || auth == -1 {
        return Ok(());
    }
    let (cur, n): (String, i64) = conn.query_row("SELECT reply_dom,reply_n FROM sender_history WHERE addr=?1", [&addr], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let (cur, n) = if cur == dom {
        (cur, n + 1)
    } else if n <= 0 {
        (dom, 1)
    } else {
        (cur, n - 1)
    };
    conn.execute("UPDATE sender_history SET reply_dom=?2, reply_n=?3 WHERE addr=?1", params![addr, cur, n])?;
    Ok(())
}

pub fn sender_history(conn: &Connection) -> Result<HashMap<String, Hist>> {
    let mut st = conn.prepare_cached("SELECT addr,pass_n,fail_n,total,reply_dom,reply_n FROM sender_history")?;
    let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, Hist { pass_n: r.get(1)?, fail_n: r.get(2)?, total: r.get(3)?, reply_dom: r.get(4)?, reply_n: r.get(5)? })))?;
    Ok(rows.collect::<rusqlite::Result<HashMap<_, _>>>()?)
}

// ---------- drafts kept on this PC ----------

#[derive(Serialize, serde::Deserialize, Clone, Debug, Default)]
pub struct Draft {
    #[serde(default)]
    pub id: i64,
    pub account_id: i64,
    #[serde(default)]
    pub to: String,
    #[serde(default)]
    pub cc: String,
    #[serde(default)]
    pub bcc: String,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub in_reply_to: String,
    #[serde(default)]
    pub references: String,
    #[serde(default)]
    pub reply_to_id: Option<i64>,
    #[serde(default)]
    pub updated: i64,
}

pub fn save_draft(conn: &Connection, d: &Draft) -> Result<i64> {
    if d.id > 0 {
        let n = conn.execute(
            "UPDATE drafts SET account_id=?2,to_addrs=?3,cc=?4,bcc=?5,subject=?6,body=?7,in_reply_to=?8,refs=?9,reply_to_id=?10,updated=?11 WHERE id=?1",
            params![d.id, d.account_id, d.to, d.cc, d.bcc, d.subject, d.body, d.in_reply_to, d.references, d.reply_to_id, now()],
        )?;
        if n > 0 {
            return Ok(d.id);
        }
    }
    conn.execute(
        "INSERT INTO drafts(account_id,to_addrs,cc,bcc,subject,body,in_reply_to,refs,reply_to_id,updated) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
        params![d.account_id, d.to, d.cc, d.bcc, d.subject, d.body, d.in_reply_to, d.references, d.reply_to_id, now()],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn drafts(conn: &Connection) -> Result<Vec<Draft>> {
    let mut st = conn.prepare_cached("SELECT id,account_id,to_addrs,cc,bcc,subject,body,in_reply_to,refs,reply_to_id,updated FROM drafts ORDER BY updated DESC")?;
    let rows = st
        .query_map([], |r| {
            Ok(Draft { id: r.get(0)?, account_id: r.get(1)?, to: r.get(2)?, cc: r.get(3)?, bcc: r.get(4)?, subject: r.get(5)?, body: r.get(6)?, in_reply_to: r.get(7)?, references: r.get(8)?, reply_to_id: r.get(9)?, updated: r.get(10)? })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn delete_draft(conn: &Connection, id: i64) -> Result<()> {
    conn.execute("DELETE FROM drafts WHERE id=?1", [id])?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub fn insert_msg(conn: &Connection, account_id: i64, folder_id: i64, uid: i64, p: &Parsed, seen: bool, flagged: bool, answered: bool, size: i64, raw: Option<&[u8]>) -> Result<i64> {
    let existed: bool = conn.query_row("SELECT EXISTS(SELECT 1 FROM messages WHERE folder_id=?1 AND uid=?2)", params![folder_id, uid], |r| r.get(0))?;
    conn.execute(
        "INSERT INTO messages(account_id,folder_id,uid,message_id,from_name,from_addr,to_addrs,cc_addrs,reply_to,subject,snippet,date,seen,flagged,answered,has_attach,size,spf,dkim,dmarc,auth,list_unsub,remote_images,trackers,refs,raw)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24,?25,?26)
         ON CONFLICT(folder_id,uid) DO UPDATE SET seen=?13, flagged=?14, answered=?15",
        params![account_id, folder_id, uid, p.message_id, p.from_name, p.from_addr, p.to, p.cc, p.reply_to, p.subject, p.snippet, p.date, seen, flagged, answered, p.has_attach, size, p.spf, p.dkim, p.dmarc, p.auth, p.list_unsub, p.remote_images, p.trackers, p.references, raw],
    )?;
    let id: i64 = conn.query_row("SELECT id FROM messages WHERE folder_id=?1 AND uid=?2", params![folder_id, uid], |r| r.get(0))?;
    if !existed {
        index_msg(conn, id, &p.subject, &p.from_name, &p.from_addr, &p.text)?;
        let role: String = conn.query_row("SELECT role FROM folders WHERE id=?1", [folder_id], |r| r.get(0)).unwrap_or_default();
        if !matches!(role.as_str(), "sent" | "drafts") {
            note_sender(conn, &p.from_addr, &p.message_id, &p.subject, p.date, p.auth, &p.reply_to)?;
        }
    }
    Ok(id)
}

pub fn next_uid(conn: &Connection, folder_id: i64) -> Result<i64> {
    Ok(conn.query_row("SELECT COALESCE(MAX(uid),0)+1 FROM messages WHERE folder_id=?1", [folder_id], |r| r.get(0))?)
}

pub fn folder_uids(conn: &Connection, folder_id: i64) -> Result<HashMap<u32, (i64, bool, bool, bool)>> {
    let mut st = conn.prepare("SELECT uid,id,seen,flagged,answered FROM messages WHERE folder_id=?1")?;
    let rows = st.query_map([folder_id], |r| Ok((r.get::<_, u32>(0)?, (r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))))?;
    Ok(rows.collect::<rusqlite::Result<HashMap<_, _>>>()?)
}

pub fn add_sent_to(conn: &Connection, addrs: &[String]) -> Result<()> {
    for a in addrs {
        conn.execute("INSERT INTO sent_to(addr,n) VALUES(?1,1) ON CONFLICT(addr) DO UPDATE SET n=n+1", [a.to_ascii_lowercase()])?;
    }
    Ok(())
}

pub fn bump(conn: &Connection, key: &str, n: i64) -> Result<()> {
    let day = chrono::Local::now().format("%Y-%m-%d").to_string();
    conn.execute("INSERT INTO counters(day,key,n) VALUES(?1,?2,?3) ON CONFLICT(day,key) DO UPDATE SET n=n+?3", params![day, key, n])?;
    Ok(())
}

pub fn counter_total(conn: &Connection, key: &str) -> i64 {
    conn.query_row("SELECT COALESCE(SUM(n),0) FROM counters WHERE key=?1", [key], |r| r.get(0)).unwrap_or(0)
}

pub fn setting(conn: &Connection, key: &str, default: &str) -> String {
    conn.query_row("SELECT value FROM settings WHERE key=?1", [key], |r| r.get(0)).unwrap_or_else(|_| default.to_string())
}

pub fn set_setting(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute("INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=?2", params![key, value])?;
    Ok(())
}

#[derive(Serialize, Clone, Debug)]
pub struct Rule {
    pub id: i64,
    pub kind: String,
    pub value: String,
    pub folder: String,
    pub created: i64,
    pub hits: i64,
}

pub fn rules(conn: &Connection) -> Result<Vec<Rule>> {
    let mut st = conn.prepare("SELECT id,kind,value,folder,created,hits FROM rules ORDER BY created DESC, id DESC")?;
    let rows = st
        .query_map([], |r| Ok(Rule { id: r.get(0)?, kind: r.get(1)?, value: r.get(2)?, folder: r.get(3)?, created: r.get(4)?, hits: r.get(5)? }))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Sender status rules are exclusive: marking a sender known removes a block for the same value, and so on.
pub fn set_rule(conn: &Connection, kind: &str, value: &str, folder: &str) -> Result<()> {
    let value = value.trim().to_ascii_lowercase();
    if matches!(kind, "block" | "allow" | "trust") {
        conn.execute("DELETE FROM rules WHERE value=?1 AND kind IN ('block','allow','trust')", [&value])?;
    } else {
        conn.execute("DELETE FROM rules WHERE value=?1 AND kind=?2", params![value, kind])?;
    }
    conn.execute("INSERT INTO rules(kind,value,folder,created) VALUES(?1,?2,?3,?4)", params![kind, value, folder, now()])?;
    Ok(())
}

pub fn clear_status_rules(conn: &Connection, value: &str) -> Result<()> {
    conn.execute("DELETE FROM rules WHERE value=?1 AND kind IN ('block','allow','trust')", [value.trim().to_ascii_lowercase()])?;
    Ok(())
}

/// Folder path that mail from `addr` should be filed into, if a rule says so.
pub fn file_rule_for(rules: &[Rule], addr: &str) -> Option<(i64, String)> {
    let domain = crate::classify::domain_of(addr);
    let org = crate::classify::org_domain(&domain);
    rules
        .iter()
        .find(|r| r.kind == "file" && (r.value == addr || r.value == format!("@{domain}") || r.value == format!("@{org}")))
        .map(|r| (r.id, r.folder.clone()))
}

pub fn load_ctx(conn: &Connection) -> Result<Ctx> {
    let mut ctx = Ctx::default();
    for r in rules(conn)? {
        match r.kind.as_str() {
            "block" => ctx.block.insert(r.value),
            "allow" => ctx.allow.insert(r.value),
            "trust" => ctx.trust.insert(r.value),
            _ => false,
        };
    }
    let mut st = conn.prepare("SELECT addr FROM sent_to")?;
    for a in st.query_map([], |r| r.get::<_, String>(0))? {
        ctx.sent_to.insert(a?);
    }
    for a in accounts(conn)? {
        ctx.own.insert(a.email.to_ascii_lowercase());
    }
    ctx.seal();
    Ok(ctx)
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct SenderMeta {
    pub icon: String,
    pub color: String,
    pub image: String,
    pub note: String,
    pub load_images: bool,
}

pub fn sender_metas(conn: &Connection) -> Result<HashMap<String, SenderMeta>> {
    let mut st = conn.prepare("SELECT addr,icon,color,image,note,load_images FROM senders")?;
    let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, SenderMeta { icon: r.get(1)?, color: r.get(2)?, image: r.get(3)?, note: r.get(4)?, load_images: r.get(5)? })))?;
    Ok(rows.collect::<rusqlite::Result<HashMap<_, _>>>()?)
}

pub fn save_sender_meta(conn: &Connection, addr: &str, m: &SenderMeta) -> Result<()> {
    conn.execute(
        "INSERT INTO senders(addr,icon,color,image,note,load_images) VALUES(?1,?2,?3,?4,?5,?6)
         ON CONFLICT(addr) DO UPDATE SET icon=?2,color=?3,image=?4,note=?5,load_images=?6",
        params![addr.to_ascii_lowercase(), m.icon, m.color, m.image, m.note, m.load_images],
    )?;
    Ok(())
}
