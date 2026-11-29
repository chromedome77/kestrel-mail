//! Sending mail over SMTP with TLS always required.

use crate::db::Account;
use anyhow::{anyhow, bail, Result};
use lettre::message::header::ContentType;
use lettre::message::{Attachment, Mailbox, MultiPart, SinglePart};
use lettre::transport::smtp::authentication::{Credentials, Mechanism};
use lettre::{Message, SmtpTransport, Transport};
use serde::Deserialize;
use std::time::Duration;

#[derive(Deserialize, Debug, Default)]
pub struct Outgoing {
    pub to: String,
    #[serde(default)]
    pub cc: String,
    #[serde(default)]
    pub bcc: String,
    pub subject: String,
    pub body: String,
    #[serde(default)]
    pub in_reply_to: String,
    #[serde(default)]
    pub references: String,
    #[serde(default)]
    pub attachments: Vec<String>,
}

pub fn parse_recipients(list: &str) -> Result<Vec<Mailbox>> {
    let mut out = Vec::new();
    for piece in list.split([',', ';', '\n']) {
        let piece = piece.trim();
        if piece.is_empty() {
            continue;
        }
        out.push(piece.parse::<Mailbox>().map_err(|_| anyhow!("\"{piece}\" is not a valid email address"))?);
    }
    Ok(out)
}

pub fn build(acct: &Account, out: &Outgoing) -> Result<(Message, Vec<String>)> {
    let to = parse_recipients(&out.to)?;
    let cc = parse_recipients(&out.cc)?;
    let bcc = parse_recipients(&out.bcc)?;
    if to.is_empty() && cc.is_empty() && bcc.is_empty() {
        bail!("Add at least one recipient");
    }
    let from = Mailbox::new(if acct.name.is_empty() { None } else { Some(acct.name.clone()) }, acct.email.parse().map_err(|_| anyhow!("The account address is not valid"))?);
    let mut b = Message::builder().from(from).subject(out.subject.clone());
    let mut all = Vec::new();
    for m in &to {
        b = b.to(m.clone());
        all.push(m.email.to_string().to_ascii_lowercase());
    }
    for m in &cc {
        b = b.cc(m.clone());
        all.push(m.email.to_string().to_ascii_lowercase());
    }
    for m in &bcc {
        b = b.bcc(m.clone());
        all.push(m.email.to_string().to_ascii_lowercase());
    }
    if !out.in_reply_to.is_empty() {
        b = b.in_reply_to(format!("<{}>", out.in_reply_to.trim_matches(['<', '>'])));
        let refs = format!("{} <{}>", out.references, out.in_reply_to.trim_matches(['<', '>']));
        b = b.references(refs.trim().to_string());
    }
    let body = out.body.replace("\r\n", "\n").replace('\n', "\r\n");
    let msg = if out.attachments.is_empty() {
        b.header(ContentType::TEXT_PLAIN).body(body)?
    } else {
        let mut mp = MultiPart::mixed().singlepart(SinglePart::plain(body));
        let mut total = 0usize;
        for path in &out.attachments {
            let p = std::path::Path::new(path);
            let bytes = std::fs::read(p).map_err(|e| anyhow!("Could not read {}: {e}", p.display()))?;
            total += bytes.len();
            if total > 24_000_000 {
                bail!("Attachments are over 24 MB in total, which most mail servers refuse");
            }
            let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "attachment".into());
            mp = mp.singlepart(Attachment::new(name).body(bytes, ContentType::parse("application/octet-stream").unwrap()));
        }
        b.multipart(mp)?
    };
    Ok((msg, all))
}

pub fn send(acct: &Account, secret: &str, is_oauth: bool, msg: &Message) -> Result<()> {
    let builder = if acct.smtp_port == 465 { SmtpTransport::relay(&acct.smtp_host) } else { SmtpTransport::starttls_relay(&acct.smtp_host) }
        .map_err(|e| anyhow!("Could not set up a secure connection to {}: {e}", acct.smtp_host))?;
    let mechanisms = if is_oauth { vec![Mechanism::Xoauth2] } else { vec![Mechanism::Plain, Mechanism::Login] };
    let transport = builder
        .port(acct.smtp_port)
        .credentials(Credentials::new(acct.email.clone(), secret.to_string()))
        .authentication(mechanisms)
        .timeout(Some(Duration::from_secs(60)))
        .build();
    transport.send(msg).map_err(|e| anyhow!("The mail server did not accept the message: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_reply_without_leaking_bcc() {
        let acct = Account { id: 1, email: "me@example.com".into(), name: "Me".into(), provider: "other".into(), imap_host: String::new(), imap_port: 993, smtp_host: "smtp.example.com".into(), smtp_port: 465, auth: "password".into(), oauth_client_id: String::new() };
        let out = Outgoing { to: "Maya <maya@riverbend.studio>; tom@newplace.io".into(), bcc: "hidden@example.org".into(), subject: "Re: Plans".into(), body: "Hello\nthere".into(), in_reply_to: "abc@x".into(), ..Default::default() };
        let (msg, all) = build(&acct, &out).unwrap();
        let text = String::from_utf8(msg.formatted()).unwrap();
        assert_eq!(all.len(), 3);
        assert!(text.contains("In-Reply-To: <abc@x>"));
        assert!(!text.to_lowercase().contains("hidden@example.org"));
        assert_eq!(msg.envelope().to().len(), 3);
        assert!(build(&acct, &Outgoing { to: "not an address".into(), ..Default::default() }).is_err());
    }
}
