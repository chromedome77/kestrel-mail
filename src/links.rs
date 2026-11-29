//! Link inspection: who a link really goes to and whether the connection is encrypted.
//! Nothing here contacts the destination. Everything is worked out from the address itself and a
//! local table of known domains, so looking at a link never tells the sender anything.

use crate::classify;
use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

const DATA: &str = include_str!("link_domains.tsv");
/// Bump when link_domains.tsv changes so existing installs reload it.
const VERSION: &str = "2";

/// Loads the built-in domain table into the database the first time, and again whenever it changes.
pub fn seed(conn: &Connection) -> Result<()> {
    conn.execute_batch("CREATE TABLE IF NOT EXISTS link_domains(domain TEXT PRIMARY KEY, owner TEXT NOT NULL, kind TEXT NOT NULL);")?;
    let have: Option<String> = conn.query_row("SELECT value FROM settings WHERE key='link_db_version'", [], |r| r.get(0)).optional()?;
    if have.as_deref() == Some(VERSION) {
        return Ok(());
    }
    conn.execute_batch("BEGIN; DELETE FROM link_domains;")?;
    {
        let mut st = conn.prepare("INSERT OR REPLACE INTO link_domains(domain,owner,kind) VALUES(?1,?2,?3)")?;
        for line in DATA.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let mut f = line.split('\t');
            if let (Some(d), Some(o), Some(k)) = (f.next(), f.next(), f.next()) {
                st.execute(params![d.trim().to_ascii_lowercase(), o.trim(), k.trim()])?;
            }
        }
    }
    conn.execute("INSERT INTO settings(key,value) VALUES('link_db_version',?1) ON CONFLICT(key) DO UPDATE SET value=?1", [VERSION])?;
    conn.execute_batch("COMMIT;")?;
    Ok(())
}

/// Longest listed domain that `host` is, or is a subdomain of.
fn lookup(conn: &Connection, host: &str) -> Result<Option<(String, String, String)>> {
    let labels: Vec<&str> = host.split('.').collect();
    let mut st = conn.prepare_cached("SELECT domain,owner,kind FROM link_domains WHERE domain=?1")?;
    for i in 0..labels.len().saturating_sub(1) {
        let cand = labels[i..].join(".");
        if let Some(hit) = st.query_row([&cand], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()? {
            return Ok(Some(hit));
        }
    }
    Ok(None)
}

/// Describes a link before it is opened. `level` is one of official | unknown | caution | danger.
pub fn inspect(conn: &Connection, link: &str) -> Result<Value> {
    let u = url::Url::parse(link.trim()).map_err(|_| anyhow::anyhow!("That link is not a valid web address"))?;
    if !matches!(u.scheme(), "http" | "https") {
        anyhow::bail!("Links of type \"{}:\" are not opened", u.scheme());
    }
    let encrypted = u.scheme() == "https";
    let raw_host = u.host_str().unwrap_or("").trim_end_matches('.').to_ascii_lowercase();
    let host = raw_host.strip_prefix("www.").unwrap_or(&raw_host).to_string();
    let is_ip = matches!(u.host(), Some(url::Host::Ipv4(_)) | Some(url::Host::Ipv6(_)));

    let mut danger: Vec<String> = Vec::new();
    let mut caution: Vec<String> = Vec::new();
    let mut owner = Value::Null;
    let mut kind = "unknown".to_string();

    if !u.username().is_empty() || u.password().is_some() {
        danger.push(format!("The address has a name in front of an @ sign to look like another site. It really goes to {host}"));
    }
    if is_ip {
        danger.push("This link goes to a bare number address instead of a named site. Real companies almost never send those".into());
    } else if let Some((domain, name, k)) = lookup(conn, &host)? {
        owner = json!({"name": name, "domain": domain});
        kind = k;
    } else if let Some(b) = classify::brand_for_domain(&host) {
        owner = json!({"name": b.name, "domain": classify::org_domain(&host)});
        kind = "official".into();
    } else if let Some(reason) = classify::impersonation("", &host) {
        danger.push(reason);
    }

    match kind.as_str() {
        "hosted" => caution.push(format!("{} hosts pages and files made by its users. The service is real, but this page can be from anyone", owner["name"].as_str().unwrap_or("This service"))),
        "shortener" => caution.push("This is a short link. It hides where you will actually end up".into()),
        "redirect" => caution.push(format!("This link passes through {} and then forwards you to another site that is not shown here", owner["name"].as_str().unwrap_or("a tracking service"))),
        _ => {}
    }
    if !encrypted {
        caution.push("The connection is not encrypted (http). Do not type passwords or card numbers on this page".into());
    }
    if let Some(p) = u.port() {
        caution.push(format!("It uses an unusual port number ({p})"));
    }

    let level = if !danger.is_empty() {
        "danger"
    } else if !caution.is_empty() {
        "caution"
    } else if kind == "official" {
        "official"
    } else {
        "unknown"
    };
    Ok(json!({
        "url": u.as_str(), "scheme": u.scheme(), "encrypted": encrypted, "host": host, "full_host": raw_host,
        "owner": owner, "kind": kind, "level": level, "danger": danger, "caution": caution,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE settings(key TEXT PRIMARY KEY, value TEXT NOT NULL);").unwrap();
        seed(&c).unwrap();
        seed(&c).unwrap();
        c
    }

    fn look(c: &Connection, link: &str) -> (String, String, String) {
        let v = inspect(c, link).unwrap();
        (v["level"].as_str().unwrap().to_string(), v["kind"].as_str().unwrap().to_string(), v["owner"]["name"].as_str().unwrap_or("").to_string())
    }

    #[test]
    fn table_loads_and_every_row_is_valid() {
        let c = db();
        let n: i64 = c.query_row("SELECT COUNT(*) FROM link_domains", [], |r| r.get(0)).unwrap();
        assert!(n > 200, "only {n} rows");
        let bad: i64 = c.query_row("SELECT COUNT(*) FROM link_domains WHERE kind NOT IN ('official','hosted','shortener','redirect') OR owner='' OR domain NOT LIKE '%.%'", [], |r| r.get(0)).unwrap();
        assert_eq!(bad, 0);
    }

    #[test]
    fn owners_and_hosted_pages() {
        let c = db();
        assert_eq!(look(&c, "https://accounts.google.com/signin"), ("official".into(), "official".into(), "Google".into()));
        assert_eq!(look(&c, "https://www.microsoft.com/en-us"), ("official".into(), "official".into(), "Microsoft".into()));
        // Hosted on Google or Microsoft is not the same as from Google or Microsoft.
        assert_eq!(look(&c, "https://docs.google.com/forms/d/abc"), ("caution".into(), "hosted".into(), "Google Docs".into()));
        assert_eq!(look(&c, "https://contoso.sharepoint.com/x"), ("caution".into(), "hosted".into(), "Microsoft SharePoint".into()));
        assert_eq!(look(&c, "https://login-update.web.app/"), ("caution".into(), "hosted".into(), "Google Firebase".into()));
        assert_eq!(look(&c, "https://bit.ly/3abc").1, "shortener");
        assert_eq!(look(&c, "https://example-bakery.com/").0, "unknown");
    }

    #[test]
    fn encryption_and_tricks() {
        let c = db();
        let v = inspect(&c, "http://www.google.com/").unwrap();
        assert_eq!((v["encrypted"].as_bool(), v["level"].as_str()), (Some(false), Some("caution")));
        // The part before @ is a decoy; the real site comes after it.
        let v = inspect(&c, "https://google.com@evil-site.example/login").unwrap();
        assert_eq!((v["host"].as_str(), v["level"].as_str()), (Some("evil-site.example"), Some("danger")));
        assert_eq!(look(&c, "https://192.168.4.20/pay").0, "danger");
        assert_eq!(look(&c, "https://paypa1.com/signin").0, "danger");
        assert_eq!(look(&c, "https://google.com.account-check.net/").0, "danger");
        assert_eq!(look(&c, "https://xn--pple-43d.com/").0, "danger");
        assert!(inspect(&c, "javascript:alert(1)").is_err());
        assert!(inspect(&c, "file:///C:/Windows/system32/calc.exe").is_err());
    }
}
