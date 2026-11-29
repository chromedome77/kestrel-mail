//! Turning raw RFC 822 messages into list rows and into safe HTML for display.

use crate::classify;
use base64::Engine;
use mail_parser::{Address, MessageParser, MimeHeaders, PartType};
use serde::Serialize;
use std::borrow::Cow;

#[derive(Default, Debug)]
pub struct Parsed {
    pub message_id: String,
    pub from_name: String,
    pub from_addr: String,
    pub to: String,
    pub cc: String,
    pub reply_to: String,
    pub subject: String,
    pub snippet: String,
    pub date: i64,
    pub has_attach: bool,
    pub spf: String,
    pub dkim: String,
    pub dmarc: String,
    pub auth: i32,
    /// The provider checked this message and nothing verified. See `AuthInfo::bare`.
    pub bare: bool,
    pub list_unsub: String,
    pub remote_images: i64,
    pub trackers: i64,
    pub recipients: Vec<String>,
    pub references: String,
    /// Plain text of the body, for the search index.
    pub text: String,
}

fn addrs(a: Option<&Address>) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut push = |x: &mail_parser::Addr| {
        let addr = x.address.as_deref().unwrap_or("").trim().to_ascii_lowercase();
        if !addr.is_empty() {
            out.push((tidy(x.name.as_deref().unwrap_or(""), 200), addr));
        }
    };
    match a {
        Some(Address::List(l)) => l.iter().for_each(&mut push),
        Some(Address::Group(g)) => g.iter().flat_map(|g| g.addresses.iter()).for_each(&mut push),
        None => {}
    }
    out
}

fn show(list: &[(String, String)]) -> String {
    list.iter()
        .map(|(n, a)| if n.is_empty() { a.clone() } else { format!("{n} <{a}>") })
        .collect::<Vec<_>>()
        .join(", ")
}

fn tidy(s: &str, max: usize) -> String {
    let mut out = String::new();
    let mut space = false;
    let mut len = 0;
    for ch in s.chars() {
        if matches!(ch, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{34f}' | '\u{feff}' | '\u{ad}') || ch.is_control() && !ch.is_whitespace() {
            continue;
        }
        if ch.is_whitespace() || ch == '\u{a0}' {
            space = !out.is_empty();
        } else {
            if space {
                out.push(' ');
                space = false;
                len += 1;
            }
            out.push(ch);
            len += 1;
        }
        if len >= max {
            break;
        }
    }
    out
}

/// Count remote images and likely tracking pixels in an HTML body.
fn scan_images(html: &str) -> (i64, i64) {
    let lower = html.to_ascii_lowercase();
    let (mut remote, mut trackers) = (0, 0);
    let mut pos = 0;
    while let Some(i) = lower[pos..].find("<img") {
        let start = pos + i;
        let end = lower[start..].find('>').map(|e| start + e).unwrap_or(lower.len());
        let tag = &lower[start..end];
        pos = end;
        let Some(s) = tag.find("src=") else { continue };
        let src = tag[s + 4..].trim_start_matches(['"', '\'']);
        if !(src.starts_with("http://") || src.starts_with("https://") || src.starts_with("//")) {
            continue;
        }
        remote += 1;
        let compact: String = tag.chars().filter(|c| !c.is_whitespace()).collect();
        let tiny = ["width=\"1\"", "width='1'", "width=1", "height=\"1\"", "height='1'", "height=1", "width=\"0\"", "height=\"0\"", "width:1px", "height:1px", "width:0", "height:0", "display:none"]
            .iter()
            .any(|p| compact.contains(p));
        let url_end = src.find(['"', '\'', ' ']).unwrap_or(src.len());
        let url = &src[..url_end];
        let named = ["/open", "track", "pixel", "beacon", "/wf/open", "/o/", "impression"].iter().any(|p| url.contains(p));
        if tiny || named {
            trackers += 1;
        }
    }
    (remote, trackers)
}

/// How much of a body is indexed for search.
const TEXT_LIMIT: usize = 100_000;

/// Plain text of a stored message, used to index mail that was downloaded before search existed.
pub fn body_text(raw: &[u8]) -> String {
    MessageParser::default().parse(raw).and_then(|m| m.body_text(0).map(|t| t.chars().take(TEXT_LIMIT).collect())).unwrap_or_default()
}

pub fn parse(raw: &[u8], provider: &str, fallback_date: i64) -> Parsed {
    let mut p = Parsed { date: fallback_date, spf: "none".into(), dkim: "none".into(), dmarc: "none".into(), ..Default::default() };
    let Some(msg) = MessageParser::default().parse(raw) else { return p };
    let from = addrs(msg.from());
    if let Some((n, a)) = from.first() {
        p.from_name = n.clone();
        p.from_addr = a.clone();
    }
    let to = addrs(msg.to());
    let cc = addrs(msg.cc());
    p.to = show(&to);
    p.cc = show(&cc);
    p.reply_to = addrs(msg.reply_to()).first().map(|x| x.1.clone()).unwrap_or_default();
    p.recipients = to.iter().chain(cc.iter()).chain(addrs(msg.bcc()).iter()).map(|x| x.1.clone()).collect();
    p.subject = tidy(msg.subject().unwrap_or(""), 300);
    p.message_id = msg.message_id().unwrap_or("").to_string();
    if let Some(d) = msg.date() {
        let ts = d.to_timestamp();
        if ts > 0 {
            p.date = ts;
        }
    }
    p.text = msg.body_text(0).map(|t| t.chars().take(TEXT_LIMIT).collect()).unwrap_or_default();
    p.snippet = msg.body_preview(400).map(|s| tidy(&s, 180)).unwrap_or_default();
    p.has_attach = msg.attachments().any(|a| a.content_id().is_none() || a.attachment_name().is_some() && !a.is_text());
    let mut auth_headers = Vec::new();
    let mut refs = String::new();
    for (name, value) in msg.headers_raw() {
        if name.eq_ignore_ascii_case("Authentication-Results") {
            auth_headers.push(value.trim().to_string());
        } else if name.eq_ignore_ascii_case("List-Unsubscribe") {
            p.list_unsub = tidy(value, 600);
        } else if name.eq_ignore_ascii_case("References") {
            refs = tidy(value, 2000);
        }
    }
    p.references = refs;
    let auth = classify::parse_auth(&auth_headers, &classify::domain_of(&p.from_addr), provider);
    p.spf = auth.spf;
    p.dkim = auth.dkim;
    p.dmarc = auth.dmarc;
    p.auth = auth.verdict;
    p.bare = auth.bare;
    if let Some(part) = msg.html_part(0) {
        if let PartType::Html(h) = &part.body {
            let (r, t) = scan_images(h);
            p.remote_images = r;
            p.trackers = t;
        }
    }
    p
}

#[derive(Serialize, Debug)]
pub struct AttachmentInfo {
    pub index: usize,
    pub name: String,
    pub mime: String,
    pub size: usize,
    pub risky: bool,
}

#[derive(Serialize, Debug, Default)]
pub struct Rendered {
    pub html: String,
    pub is_html: bool,
    pub remote_images: usize,
    pub attachments: Vec<AttachmentInfo>,
    pub text: String,
}

const RISKY_EXT: &[&str] = &[
    "exe", "scr", "bat", "cmd", "com", "pif", "js", "jse", "vbs", "vbe", "wsf", "wsh", "ps1", "msi", "msp", "jar", "lnk", "hta", "cpl", "reg", "dll", "iso", "img", "vhd", "vhdx", "docm", "xlsm", "pptm", "html", "htm", "svg", "one", "chm", "url", "appx", "msix",
];

pub fn is_risky(name: &str) -> bool {
    name.rsplit_once('.').map(|(_, e)| RISKY_EXT.contains(&e.to_ascii_lowercase().as_str())).unwrap_or(false)
}

pub fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn linkify(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    loop {
        let next = match (rest.find("https://"), rest.find("http://")) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        let Some(i) = next else { break };
        out.push_str(&esc(&rest[..i]));
        let tail = &rest[i..];
        let end = tail.find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"')).unwrap_or(tail.len());
        let url = tail[..end].trim_end_matches(['.', ',', ')', ';', ':', '!', '?', '\'']);
        out.push_str(&format!("<a href=\"{0}\">{0}</a>", esc(url)));
        rest = &tail[url.len()..];
    }
    out.push_str(&esc(rest));
    out
}

/// Strip everything active from an HTML email. Scripts, forms, frames, event handlers and
/// unknown URL schemes are removed; styling is kept so mail still looks right.
pub fn sanitize(html: &str) -> String {
    let mut b = ammonia::Builder::default();
    b.add_tags(["style", "center", "font", "u", "s", "big", "main", "section", "article", "header", "footer", "nav", "figure", "figcaption", "address"]);
    b.rm_clean_content_tags(["style"]);
    b.add_generic_attributes(["style", "class", "id", "align", "valign", "bgcolor", "width", "height", "dir", "lang", "title", "color", "border"]);
    b.add_tag_attributes("table", ["cellpadding", "cellspacing", "background", "role"]);
    b.add_tag_attributes("td", ["background", "nowrap"]);
    b.add_tag_attributes("th", ["background", "nowrap"]);
    b.add_tag_attributes("font", ["face", "size"]);
    b.add_tag_attributes("img", ["alt", "src", "hspace", "vspace"]);
    b.add_url_schemes(["cid", "data", "tel"]);
    b.link_rel(Some("noopener noreferrer"));
    b.attribute_filter(|_el, attr, value| {
        let v = value.trim_start().to_ascii_lowercase();
        if v.starts_with("data:") && !(attr == "src" && v.starts_with("data:image/")) {
            return None;
        }
        Some(Cow::Borrowed(value))
    });
    b.clean(html).to_string()
}

pub fn render(raw: &[u8]) -> Rendered {
    let mut r = Rendered::default();
    let Some(msg) = MessageParser::default().parse(raw) else {
        r.html = "<p>This message could not be read.</p>".into();
        return r;
    };
    r.text = msg.body_text(0).map(|t| t.to_string()).unwrap_or_default();
    let html_src = msg.html_part(0).and_then(|p| match &p.body {
        PartType::Html(h) => Some(h.to_string()),
        _ => None,
    });
    let mut html = match &html_src {
        Some(h) => {
            r.is_html = true;
            sanitize(h)
        }
        None => sanitize(&format!("<div class=\"plain\">{}</div>", linkify(&r.text))),
    };
    // Inline images that travel inside the message (cid:) are embedded directly.
    let mut used_cids = Vec::new();
    if html.contains("cid:") {
        for part in msg.parts.iter() {
            let Some(cid) = part.content_id() else { continue };
            let cid = cid.trim_matches(['<', '>']);
            let needle = format!("\"cid:{cid}\"");
            if cid.is_empty() || !html.contains(&needle) {
                continue;
            }
            let bytes = part.contents();
            let mime = part.content_type().map(|c| format!("{}/{}", c.ctype(), c.subtype().unwrap_or("png"))).unwrap_or_default().to_ascii_lowercase();
            // The type is pasted into HTML that was already cleaned, so only a plain image type is accepted.
            let plain = mime.strip_prefix("image/").map(|t| !t.is_empty() && t.len() <= 20 && t.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '+' | '-'))).unwrap_or(false);
            if bytes.len() > 4_000_000 || !plain || mime == "image/svg+xml" {
                continue;
            }
            let data = format!("\"data:{mime};base64,{}\"", base64::engine::general_purpose::STANDARD.encode(bytes));
            html = html.replace(&needle, &data);
            used_cids.push(cid.to_string());
        }
    }
    let lower = html.to_ascii_lowercase();
    r.remote_images = lower.matches("src=\"http").count() + lower.matches("background=\"http").count() + lower.matches("url(http").count() + lower.matches("url('http").count() + lower.matches("url(&quot;http").count();
    r.html = html;
    for (index, part) in msg.attachments().enumerate() {
        if let Some(cid) = part.content_id() {
            if used_cids.iter().any(|c| c == cid.trim_matches(['<', '>'])) {
                continue;
            }
        }
        let name = part.attachment_name().map(|s| s.to_string()).unwrap_or_else(|| {
            if part.is_message() { format!("message-{}.eml", index + 1) } else { format!("attachment-{}", index + 1) }
        });
        let mime = part.content_type().map(|c| format!("{}/{}", c.ctype(), c.subtype().unwrap_or("octet-stream"))).unwrap_or_else(|| "application/octet-stream".into());
        // Shown and judged by the name the file will really be saved under.
        let name = safe_file_name(&name);
        r.attachments.push(AttachmentInfo { index, risky: is_risky(&name), name, mime, size: part.len() });
    }
    r
}

/// Returns (file name, bytes) for the attachment at `index`.
pub fn attachment(raw: &[u8], index: usize) -> Option<(String, Vec<u8>)> {
    let msg = MessageParser::default().parse(raw)?;
    let part = msg.attachment(index)?;
    let name = part.attachment_name().map(|s| s.to_string()).unwrap_or_else(|| format!("attachment-{}", index + 1));
    Some((safe_file_name(&name), part.contents().to_vec()))
}

pub fn safe_file_name(name: &str) -> String {
    // Invisible and text-direction characters can make "exe.pdf" appear where the real ending is ".exe".
    let cleaned: String = name
        .chars()
        .filter(|c| !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{34f}' | '\u{feff}' | '\u{ad}'))
        .map(|c| if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { c })
        .collect();
    let edge = |c: char| c == '.' || c.is_whitespace();
    let cleaned = cleaned.trim_matches(edge);
    // The ending is kept whole when a long name is shortened.
    let (stem, ext) = match cleaned.rsplit_once('.') {
        Some((s, e)) if !s.trim_matches(edge).is_empty() && e.chars().count() <= 12 => (s, e.trim()),
        _ => (cleaned, ""),
    };
    let mut stem: String = stem.chars().take(100).collect::<String>().trim_matches(edge).to_string();
    if stem.is_empty() {
        stem = "attachment".into();
    }
    // Windows treats these names as devices, whatever the ending.
    let first = stem.split('.').next().unwrap_or("").trim().to_ascii_uppercase();
    let device = matches!(first.as_str(), "CON" | "PRN" | "AUX" | "NUL") || (first.len() == 4 && (first.starts_with("COM") || first.starts_with("LPT")) && first.ends_with(|c: char| c.is_ascii_digit()));
    if device {
        stem.insert(0, '_');
    }
    if ext.is_empty() { stem } else { format!("{stem}.{ext}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizer_removes_active_content() {
        let dirty = r#"<div onclick="x()" style="color:red">Hi<script>alert(1)</script>
            <a href="javascript:alert(1)">a</a><a href="data:text/html,<script>1</script>">b</a>
            <a href="https://example.com/x">c</a><iframe src="https://e.com"></iframe>
            <form action="https://e.com"><input name="pw"></form><img src="https://e.com/p.gif" onerror="x()">
            <img src="data:image/png;base64,AAAA"><img src="data:text/html;base64,AAAA">
            <object data="x"></object><meta http-equiv="refresh" content="0;url=https://e.com"><base href="https://e.com">
            <style>p{color:blue}</style></div>"#;
        let clean = sanitize(dirty);
        for bad in ["<script", "onclick", "onerror", "javascript:", "data:text/html", "<iframe", "<form", "<input", "<object", "<meta", "<base", "alert(1)"] {
            assert!(!clean.contains(bad), "{bad} survived: {clean}");
        }
        assert!(clean.contains("style=\"color:red\""));
        assert!(clean.contains("href=\"https://example.com/x\""));
        assert!(clean.contains("data:image/png"));
        assert!(clean.contains("p{color:blue}"));
    }

    #[test]
    fn parses_and_renders() {
        let raw = b"From: \"Amazon.com\" <ship-confirm@amazon.com>\r\nTo: Me <me@example.com>\r\nSubject: Your order has shipped\r\nMessage-ID: <abc@amazon.com>\r\nDate: Mon, 02 Nov 2026 10:00:00 +0000\r\nAuthentication-Results: mx.google.com; dkim=pass header.i=@amazon.com; spf=pass smtp.mailfrom=bounces.amazon.com; dmarc=pass header.from=amazon.com\r\nMIME-Version: 1.0\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<html><body><p>Arriving <b>Friday</b>.</p><img src=\"https://example.com/logo.png\" width=\"120\"><img src=\"https://example.com/open?id=9\" width=\"1\" height=\"1\"><script>x()</script></body></html>\r\n";
        let p = parse(raw, "gmail", 0);
        assert_eq!(p.from_addr, "ship-confirm@amazon.com");
        assert_eq!(p.from_name, "Amazon.com");
        assert_eq!(p.auth, 1);
        assert_eq!((p.remote_images, p.trackers), (2, 1));
        assert!(p.snippet.contains("Arriving"));
        assert!(p.date > 1_700_000_000);
        let r = render(raw);
        assert!(r.is_html && r.remote_images == 2 && !r.html.contains("script"));
    }

    #[test]
    fn plain_text_is_escaped_and_linked() {
        let raw = b"From: a@b.co\r\nSubject: hi\r\nContent-Type: text/plain\r\n\r\nSee https://example.com/a?b=1. <b>not bold</b>\r\n";
        let r = render(raw);
        assert!(!r.is_html);
        assert!(r.html.contains("<a href=\"https://example.com/a?b=1\""));
        assert!(r.html.contains("&lt;b&gt;not bold"));
    }

    #[test]
    fn file_names() {
        assert_eq!(safe_file_name("..\\..\\evil:name?.exe"), "_.._evil_name_.exe");
        assert!(is_risky("invoice.PDF.exe") && !is_risky("invoice.pdf"));
        // Endings Windows would strip, hidden characters and device names.
        assert_eq!(safe_file_name("invoice.exe. "), "invoice.exe");
        assert!(is_risky(&safe_file_name("invoice.js ")));
        assert_eq!(safe_file_name("photo\u{202e}gpj.exe"), "photogpj.exe");
        assert_eq!(safe_file_name("NUL"), "_NUL");
        assert_eq!(safe_file_name("com1.txt"), "_com1.txt");
        assert!(safe_file_name(&format!("{}.docm", "a".repeat(300))).ends_with(".docm"));
        assert_eq!(safe_file_name(" . "), "attachment");
    }
}
