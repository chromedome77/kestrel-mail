//! Sender trust classification: verified businesses, known contacts, unknown and suspicious senders.

use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::Mutex;

pub struct Brand {
    pub name: &'static str,
    pub domains: &'static [&'static str],
    pub icon: &'static str,
    /// Lowercase phrases that, in a display name, claim to be this brand.
    pub names: &'static [&'static str],
}

macro_rules! brand {
    ($name:expr, $icon:expr, [$($d:expr),*], [$($n:expr),*]) => {
        Brand { name: $name, domains: &[$($d),*], icon: $icon, names: &[$($n),*] }
    };
}

pub static BRANDS: &[Brand] = &[
    brand!("Amazon", "shopping-cart", ["amazon.com", "amazon.co.uk", "amazon.ca", "amazon.de", "amazon.fr", "amazon.it", "amazon.es", "amazon.in", "amazon.com.au", "amazon.co.jp", "amazon.com.mx", "amazonaws.com", "amazonses.com", "audible.com", "primevideo.com"], ["amazon", "amazon prime", "prime video"]),
    brand!("Apple", "apple", ["apple.com", "icloud.com", "itunes.com", "me.com"], ["apple", "apple support", "apple id", "icloud", "app store", "itunes"]),
    brand!("Google", "search", ["google.com", "gmail.com", "googlemail.com", "youtube.com", "android.com"], ["google", "gmail team", "google account", "youtube"]),
    brand!("Microsoft", "layout-grid", ["microsoft.com", "outlook.com", "live.com", "hotmail.com", "office.com", "office365.com", "microsoftonline.com", "xbox.com", "skype.com", "msn.com"], ["microsoft", "microsoft account", "outlook team", "office 365", "microsoft 365", "onedrive", "xbox"]),
    brand!("PayPal", "wallet", ["paypal.com", "paypal.co.uk", "paypal.me"], ["paypal"]),
    brand!("Venmo", "wallet", ["venmo.com"], ["venmo"]),
    brand!("Cash App", "wallet", ["cash.app", "squareup.com", "square.com"], ["cash app"]),
    brand!("Zelle", "wallet", ["zellepay.com", "zelle.com"], ["zelle"]),
    brand!("Stripe", "credit-card", ["stripe.com"], []),
    brand!("eBay", "tag", ["ebay.com", "ebay.co.uk", "ebay.ca", "ebay.de"], ["ebay"]),
    brand!("Etsy", "tag", ["etsy.com"], ["etsy"]),
    brand!("Walmart", "store", ["walmart.com"], ["walmart"]),
    brand!("Target", "store", ["target.com"], []),
    brand!("Costco", "store", ["costco.com"], ["costco"]),
    brand!("Best Buy", "store", ["bestbuy.com"], ["best buy", "bestbuy", "geek squad"]),
    brand!("Home Depot", "hammer", ["homedepot.com"], ["home depot"]),
    brand!("Lowe's", "hammer", ["lowes.com"], []),
    brand!("IKEA", "store", ["ikea.com"], ["ikea"]),
    brand!("Shopify", "shopping-bag", ["shopify.com"], []),
    brand!("Netflix", "tv", ["netflix.com"], ["netflix"]),
    brand!("Spotify", "music", ["spotify.com"], ["spotify"]),
    brand!("Disney+", "tv", ["disneyplus.com", "disney.com"], ["disney+", "disney plus"]),
    brand!("Hulu", "tv", ["hulu.com"], ["hulu"]),
    brand!("Max", "tv", ["hbomax.com", "max.com"], ["hbo max"]),
    brand!("Steam", "gamepad-2", ["steampowered.com", "valvesoftware.com"], ["steam support"]),
    brand!("PlayStation", "gamepad-2", ["playstation.com", "sony.com"], ["playstation"]),
    brand!("Nintendo", "gamepad-2", ["nintendo.com", "nintendo.net"], ["nintendo"]),
    brand!("Chase", "landmark", ["chase.com", "jpmorgan.com", "jpmorganchase.com"], ["chase bank", "jpmorgan chase", "chase online", "chase fraud"]),
    brand!("Bank of America", "landmark", ["bankofamerica.com", "bofa.com"], ["bank of america"]),
    brand!("Wells Fargo", "landmark", ["wellsfargo.com", "wf.com"], ["wells fargo"]),
    brand!("Citi", "landmark", ["citi.com", "citibank.com", "citicards.com"], ["citibank", "citi cards"]),
    brand!("Capital One", "landmark", ["capitalone.com"], ["capital one"]),
    brand!("American Express", "credit-card", ["americanexpress.com", "aexp.com"], ["american express", "amex"]),
    brand!("Discover", "credit-card", ["discover.com"], ["discover card", "discover bank"]),
    brand!("US Bank", "landmark", ["usbank.com"], ["u.s. bank", "us bank"]),
    brand!("Fidelity", "landmark", ["fidelity.com"], ["fidelity investments"]),
    brand!("Charles Schwab", "landmark", ["schwab.com"], ["charles schwab"]),
    brand!("Vanguard", "landmark", ["vanguard.com"], []),
    brand!("Coinbase", "bitcoin", ["coinbase.com"], ["coinbase"]),
    brand!("Intuit", "calculator", ["intuit.com", "turbotax.com", "quickbooks.com", "mint.com"], ["intuit", "turbotax", "quickbooks"]),
    brand!("IRS", "landmark", ["irs.gov"], ["irs", "internal revenue service"]),
    brand!("Social Security", "landmark", ["ssa.gov"], ["social security administration"]),
    brand!("USPS", "package", ["usps.com", "usps.gov"], ["usps", "us postal service", "u.s. postal service"]),
    brand!("UPS", "package", ["ups.com"], ["ups"]),
    brand!("FedEx", "package", ["fedex.com"], ["fedex"]),
    brand!("DHL", "package", ["dhl.com", "dhl.de"], ["dhl"]),
    brand!("Uber", "car", ["uber.com"], ["uber", "uber eats"]),
    brand!("Lyft", "car", ["lyft.com", "lyftmail.com"], ["lyft"]),
    brand!("DoorDash", "utensils", ["doordash.com"], ["doordash"]),
    brand!("Instacart", "shopping-basket", ["instacart.com"], ["instacart"]),
    brand!("Airbnb", "bed-double", ["airbnb.com"], ["airbnb"]),
    brand!("Booking.com", "bed-double", ["booking.com"], ["booking.com"]),
    brand!("Expedia", "plane", ["expedia.com", "expediamail.com"], ["expedia"]),
    brand!("Delta", "plane", ["delta.com"], ["delta air lines", "delta airlines"]),
    brand!("United", "plane", ["united.com"], ["united airlines"]),
    brand!("American Airlines", "plane", ["aa.com"], ["american airlines"]),
    brand!("Southwest", "plane", ["southwest.com", "iluv.southwest.com"], ["southwest airlines"]),
    brand!("LinkedIn", "briefcase", ["linkedin.com"], ["linkedin"]),
    brand!("Facebook", "users", ["facebook.com", "facebookmail.com", "meta.com", "metamail.com"], ["facebook", "meta"]),
    brand!("Instagram", "camera", ["instagram.com"], ["instagram"]),
    brand!("WhatsApp", "message-circle", ["whatsapp.com"], ["whatsapp"]),
    brand!("X", "at-sign", ["x.com", "twitter.com"], ["twitter"]),
    brand!("Reddit", "message-square", ["reddit.com", "redditmail.com"], ["reddit"]),
    brand!("Discord", "message-circle", ["discord.com", "discordapp.com"], ["discord"]),
    brand!("GitHub", "code", ["github.com"], ["github"]),
    brand!("GitLab", "git-branch", ["gitlab.com"], ["gitlab"]),
    brand!("Dropbox", "cloud", ["dropbox.com", "dropboxmail.com"], ["dropbox"]),
    brand!("Adobe", "pen-tool", ["adobe.com"], ["adobe"]),
    brand!("Zoom", "video", ["zoom.us", "zoom.com"], ["zoom video"]),
    brand!("Slack", "hash", ["slack.com"], []),
    brand!("Notion", "notebook", ["notion.so", "makenotion.com"], []),
    brand!("Anthropic", "sparkles", ["anthropic.com", "claude.ai", "claude.com"], ["anthropic"]),
    brand!("OpenAI", "sparkles", ["openai.com"], ["openai", "chatgpt"]),
    brand!("DocuSign", "file-signature", ["docusign.com", "docusign.net"], ["docusign"]),
    brand!("Verizon", "smartphone", ["verizon.com", "verizonwireless.com"], ["verizon"]),
    brand!("AT&T", "smartphone", ["att.com", "att-mail.com"], ["at&t"]),
    brand!("T-Mobile", "smartphone", ["t-mobile.com"], ["t-mobile"]),
    brand!("Xfinity", "wifi", ["xfinity.com", "comcast.com", "comcast.net"], ["xfinity", "comcast"]),
    brand!("Yahoo", "mail", ["yahoo.com", "yahoo.co.uk", "yahooinc.com"], ["yahoo"]),
    brand!("AOL", "mail", ["aol.com"], ["aol"]),
    brand!("Norton", "shield", ["norton.com", "nortonlifelock.com"], ["norton", "norton lifelock"]),
    brand!("McAfee", "shield", ["mcafee.com"], ["mcafee"]),
];

/// Personal mailbox providers: an address there says nothing about a business.
pub const MAILBOX_DOMAINS: &[&str] = &[
    "gmail.com", "googlemail.com", "outlook.com", "hotmail.com", "live.com", "msn.com", "yahoo.com",
    "yahoo.co.uk", "aol.com", "icloud.com", "me.com", "comcast.net",
];

const SECOND_LEVEL: &[&str] = &["co", "com", "org", "net", "ac", "gov", "edu", "ne", "or"];

/// Approximate registrable domain ("mail.amazon.co.uk" -> "amazon.co.uk").
pub fn org_domain(domain: &str) -> String {
    let d = domain.trim().trim_end_matches('.').to_ascii_lowercase();
    let parts: Vec<&str> = d.split('.').collect();
    let n = parts.len();
    if n <= 2 {
        return d;
    }
    if parts[n - 1].len() == 2 && SECOND_LEVEL.contains(&parts[n - 2]) {
        return parts[n - 3..].join(".");
    }
    parts[n - 2..].join(".")
}

pub fn domain_of(addr: &str) -> String {
    addr.rsplit_once('@').map(|(_, d)| d.to_ascii_lowercase()).unwrap_or_default()
}

fn domain_matches(domain: &str, base: &str) -> bool {
    domain == base || domain.ends_with(&format!(".{base}"))
}

pub fn brand_for_domain(domain: &str) -> Option<&'static Brand> {
    BRANDS.iter().find(|b| b.domains.iter().any(|d| domain_matches(domain, d)))
}

#[derive(Default, Clone, Debug)]
pub struct AuthInfo {
    pub spf: String,
    pub dkim: String,
    pub dmarc: String,
    /// 1 = sender domain verified, -1 = failed, 0 = not reported
    pub verdict: i32,
    /// Your mail provider's own report was found. Without it nothing can be said either way.
    pub checked: bool,
    /// The provider checked and found nothing in the sender's favour: no SPF pass, no DKIM
    /// signature that verified, no DMARC pass.
    pub bare: bool,
}

fn prop<'a>(clause: &'a str, key: &str) -> Option<&'a str> {
    let lower = clause.to_ascii_lowercase();
    let i = lower.find(key)?;
    let rest = &clause[i + key.len()..];
    let end = rest.find(|c: char| c.is_whitespace() || c == ';' || c == ')').unwrap_or(rest.len());
    Some(rest[..end].trim_matches(|c| c == '"' || c == '<' || c == '>'))
}

/// Read the receiving server's Authentication-Results. Only the topmost header is used, because
/// headers below it may have been written by the sender.
pub fn parse_auth(headers: &[String], from_domain: &str, provider: &str) -> AuthInfo {
    let mut info = AuthInfo { spf: "none".into(), dkim: "none".into(), dmarc: "none".into(), verdict: 0, checked: false, bare: false };
    let Some(first) = headers.first() else { return info };
    let flat = first.replace(['\r', '\n', '\t'], " ");
    let serv = flat.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    let trusted_server = match provider {
        "gmail" => serv.starts_with("mx.google.com"),
        "yahoo" | "aol" => serv.contains("yahoo.com") || serv.contains("aol.com"),
        _ => true,
    };
    if !trusted_server {
        return info;
    }
    info.checked = true;
    let from_org = org_domain(from_domain);
    let mut dkim_aligned = false;
    let mut dkim_any_pass = false;
    let mut dkim_seen: Option<String> = None;
    let mut spf_aligned = false;
    for clause in flat.split(';') {
        let c = clause.trim();
        let lower = c.to_ascii_lowercase();
        let result = |m: &str| -> Option<String> {
            lower.strip_prefix(m).map(|r| r.chars().take_while(|ch| ch.is_ascii_alphabetic()).collect())
        };
        if let Some(r) = result("dmarc=") {
            info.dmarc = r;
        } else if let Some(r) = result("dkim=") {
            if r == "pass" {
                dkim_any_pass = true;
                let d = prop(c, "header.d=")
                    .map(|s| s.to_string())
                    .or_else(|| prop(c, "header.i=").map(|s| s.rsplit('@').next().unwrap_or("").to_string()))
                    .unwrap_or_default();
                if !d.is_empty() && org_domain(&d) == from_org {
                    dkim_aligned = true;
                }
            }
            dkim_seen.get_or_insert(r);
        } else if let Some(r) = result("spf=") {
            if r == "pass" {
                if let Some(mf) = prop(c, "smtp.mailfrom=") {
                    let d = mf.rsplit('@').next().unwrap_or("");
                    spf_aligned = !d.is_empty() && org_domain(d) == from_org;
                }
            }
            info.spf = r;
        }
    }
    info.dkim = if dkim_aligned {
        "pass".into()
    } else if dkim_any_pass {
        "unaligned".into()
    } else {
        dkim_seen.unwrap_or_else(|| "none".into())
    };
    info.verdict = match info.dmarc.as_str() {
        "pass" => 1,
        "fail" => -1,
        _ => {
            if dkim_aligned || spf_aligned {
                1
            } else if info.dkim == "fail" && matches!(info.spf.as_str(), "fail" | "softfail") {
                -1
            } else {
                0
            }
        }
    };
    info.bare = info.verdict == 0 && info.spf != "pass" && !dkim_any_pass && info.dmarc != "pass";
    info
}

#[derive(Default)]
pub struct Ctx {
    pub block: HashSet<String>,
    pub allow: HashSet<String>,
    pub trust: HashSet<String>,
    pub sent_to: HashSet<String>,
    pub own: HashSet<String>,
    /// Fingerprint of the lists above, set by `seal`. Remembered verdicts are only reused while it matches.
    pub fp: u64,
}

impl Ctx {
    /// Computes the fingerprint once the lists are loaded. Any change to a list gives a new value.
    pub fn seal(&mut self) {
        let mut fp = 0u64;
        for (tag, set) in [(1u8, &self.block), (2, &self.allow), (3, &self.trust), (4, &self.sent_to), (5, &self.own)] {
            for v in set {
                let mut h = std::collections::hash_map::DefaultHasher::new();
                (tag, v).hash(&mut h);
                // Order-independent, so the same lists always give the same fingerprint.
                fp = fp.wrapping_add(h.finish() | 1);
            }
        }
        self.fp = fp | 1;
    }

    fn hit(set: &HashSet<String>, addr: &str, domain: &str) -> bool {
        set.contains(addr) || set.contains(&format!("@{domain}")) || set.contains(&format!("@{}", org_domain(domain)))
    }
}

#[derive(Serialize, Clone, Debug)]
pub struct Trust {
    /// trusted | known | unknown | suspicious | blocked
    pub level: &'static str,
    pub label: String,
    pub reason: String,
    pub brand: Option<String>,
    pub icon: Option<String>,
}

fn t(level: &'static str, label: impl Into<String>, reason: impl Into<String>) -> Trust {
    Trust { level, label: label.into(), reason: reason.into(), brand: None, icon: None }
}

fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i];
        for j in 1..=b.len() {
            let cost = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            cur.push((prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost));
        }
        prev = cur;
    }
    prev[b.len()]
}

fn unhomoglyph(s: &str) -> String {
    s.replace("rn", "m").replace("vv", "w").replace('0', "o").replace('1', "l").replace('5', "s").replace('3', "e")
}

fn words(s: &str) -> String {
    let mut out = String::new();
    for ch in s.to_lowercase().chars() {
        // Invisible characters are dropped, so "Pay<zero-width space>Pal" still reads as one word.
        if matches!(ch, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{34f}' | '\u{feff}' | '\u{ad}') {
            continue;
        }
        if ch.is_alphanumeric() || matches!(ch, '+' | '&' | '.') {
            out.push(ch);
        } else if !out.ends_with(' ') {
            out.push(' ');
        }
    }
    format!(" {} ", out.trim())
}

/// Signs that a sender is pretending to be a well-known business.
pub fn impersonation(name: &str, domain: &str) -> Option<String> {
    if domain.split('.').any(|l| l.starts_with("xn--")) {
        return Some(format!("The domain {domain} uses look-alike international characters"));
    }
    let org = org_domain(domain);
    let label = org.split('.').next().unwrap_or("").to_string();
    let sub_labels: Vec<&str> = domain.strip_suffix(&org).unwrap_or("").split('.').filter(|s| !s.is_empty()).collect();
    for b in BRANDS {
        for bd in b.domains {
            let bl = bd.split('.').next().unwrap_or("");
            if bl.len() < 4 || label == bl {
                continue;
            }
            if unhomoglyph(&label) == bl || (bl.len() >= 5 && levenshtein(&label, bl) == 1) {
                return Some(format!("{org} looks like {bd} ({}) but is a different domain", b.name));
            }
            if label.split('-').any(|tok| tok == bl) || sub_labels.iter().any(|s| *s == bl || s.split('-').any(|tok| tok == bl)) {
                return Some(format!("The address uses the name \"{bl}\" but {org} is not a {} domain", b.name));
            }
        }
    }
    if !name.is_empty() {
        let w = words(name);
        for b in BRANDS {
            if b.names.iter().any(|n| w.contains(&format!(" {n} "))) {
                return Some(format!("The display name mentions {}, but the address is at {org}", b.name));
            }
        }
    }
    None
}

/// The last part of a domain: "top" for "mail.lucky-winner.top".
pub fn ending_of(domain: &str) -> String {
    match domain.rsplit_once('.') {
        Some((_, last)) if !last.is_empty() => last.to_ascii_lowercase(),
        _ => String::new(),
    }
}

/// Endings shared by most legitimate mail. Blocking one of these would empty the inbox.
pub const COMMON_ENDINGS: &[&str] = &["com", "net", "org", "edu", "gov", "mil", "int"];

pub fn classify(ctx: &Ctx, name: &str, addr: &str, auth: i32) -> Trust {
    let addr = addr.to_ascii_lowercase();
    let domain = domain_of(&addr);
    if addr.is_empty() || domain.is_empty() {
        return t("suspicious", "No valid sender", "This message has no usable From address");
    }
    if ctx.own.contains(&addr) {
        // Spam often puts your own address in From. Only mail that did not fail verification counts as yours.
        if auth == -1 {
            return t("suspicious", "Forged as you", "This message uses your own address but failed verification. Someone else sent it");
        }
        return t("known", "You", "Sent from your own address");
    }
    if Ctx::hit(&ctx.block, &addr, &domain) {
        return t("blocked", "Blocked", "You blocked this sender");
    }
    let known_rule = Ctx::hit(&ctx.allow, &addr, &domain);
    let known_sent = ctx.sent_to.contains(&addr);
    let is_mailbox = MAILBOX_DOMAINS.contains(&domain.as_str());
    let brand = if is_mailbox { None } else { brand_for_domain(&domain) };
    let user_trusted = ctx.trust.contains(&format!("@{domain}")) || ctx.trust.contains(&format!("@{}", org_domain(&domain)));
    // A blocked ending (".top") is a broad net, so it gives way to anything more specific you have said:
    // a sender you marked as known, someone you have written to, or a business whose mail verified.
    let ending = ending_of(&domain);
    if !ending.is_empty() && ctx.block.contains(&format!(".{ending}")) && !known_rule && !known_sent && !((brand.is_some() || user_trusted) && auth == 1) {
        return t("blocked", format!("Blocked · .{ending}"), format!("You blocked every address ending in .{ending}. Mark this sender as known to let them through"));
    }

    if brand.is_some() || user_trusted {
        let (bname, icon) = match brand {
            Some(b) => (b.name.to_string(), b.icon.to_string()),
            None => (org_domain(&domain), "building-2".to_string()),
        };
        let mut tr = match auth {
            1 => t("trusted", format!("Verified · {bname}"), format!("Sent from {domain} and passed your mail provider's authentication checks")),
            -1 => t("suspicious", "Failed verification", format!("Claims to be from {domain} ({bname}) but failed authentication. It may be forged")),
            _ => t("unknown", format!("{bname} (unverified)"), format!("Uses a {bname} domain, but your mail provider reported no authentication result")),
        };
        if tr.level == "trusted" {
            tr.icon = Some(icon);
        }
        tr.brand = Some(bname);
        return tr;
    }
    if auth == -1 {
        return t("suspicious", "Failed verification", format!("Mail claiming to be from {domain} failed authentication. The address may be forged"));
    }
    if known_rule {
        return t("known", "Known sender", "You marked this sender as known");
    }
    if known_sent {
        return t("known", "Known contact", "You have written to this address before");
    }
    if let Some(reason) = impersonation(name, &domain) {
        return t("suspicious", "Possible impersonation", reason);
    }
    t("unknown", "Unknown sender", "No earlier contact with this address")
}

/// What has been seen from one sender so far.
#[derive(Default, Clone, Debug)]
pub struct Hist {
    pub pass_n: i64,
    pub fail_n: i64,
    pub total: i64,
    /// Where replies to this sender normally go (main domain), and how firmly that is established.
    pub reply_dom: String,
    pub reply_n: i64,
}

/// Flags a message that breaks a sender's own pattern: someone who has always passed verification
/// suddenly does not, or replies are suddenly sent somewhere new. Both are signs of a forged or
/// taken-over account that a fixed list of businesses cannot catch.
pub fn alarm(h: &Hist, auth: i32, from_addr: &str, reply_to: &str) -> Option<Trust> {
    let unverified = h.total - h.pass_n - h.fail_n;
    // The message being judged is already counted, and a forger may send more than one, so a few odd
    // messages against a long clean record still raise the alarm.
    let few = (h.pass_n / 5).max(1);
    if h.pass_n >= 3 && auth == -1 && h.fail_n <= few {
        return Some(t("suspicious", "Sudden verification failure", format!("This sender passed verification {} times before, but this message failed. It may be forged", h.pass_n)));
    }
    if h.pass_n >= 3 && auth == 0 && h.fail_n <= few && unverified <= few {
        return Some(t("suspicious", "Unverified, unlike earlier mail", format!("This sender's mail was verified {} times before, but this message carries no verification at all", h.pass_n)));
    }
    if !reply_to.is_empty() && h.total >= 3 && h.reply_n >= 1 && !h.reply_dom.is_empty() {
        let rd = org_domain(&domain_of(&reply_to.to_ascii_lowercase()));
        let fd = org_domain(&domain_of(&from_addr.to_ascii_lowercase()));
        if !rd.is_empty() && rd != fd && rd != h.reply_dom {
            return Some(t("suspicious", "Replies go somewhere new", format!("Replies to this sender normally go to {}, but this message sends them to {rd}. That is a common sign of a taken-over account", h.reply_dom)));
        }
    }
    None
}

type Memo = (u64, HashMap<(String, String, i32), Trust>);
static MEMO: Mutex<Option<Memo>> = Mutex::new(None);

/// Same answer as `classify`, but remembers the verdict for each (name, address, authentication result)
/// so repeat senders are not re-examined on every list refresh. The memory is thrown away the moment
/// any block/known/trusted list, contact or account changes, so a stale verdict can never be shown.
pub fn classify_cached(ctx: &Ctx, name: &str, addr: &str, auth: i32) -> Trust {
    if ctx.fp == 0 {
        return classify(ctx, name, addr, auth);
    }
    let key = (name.to_string(), addr.to_string(), auth);
    {
        let mut g = MEMO.lock().unwrap_or_else(|p| p.into_inner());
        match g.as_mut() {
            Some((fp, map)) if *fp == ctx.fp => {
                if let Some(t) = map.get(&key) {
                    return t.clone();
                }
            }
            _ => *g = Some((ctx.fp, HashMap::new())),
        }
    }
    let t = classify(ctx, name, addr, auth);
    let mut g = MEMO.lock().unwrap_or_else(|p| p.into_inner());
    if let Some((fp, map)) = g.as_mut() {
        if *fp == ctx.fp {
            if map.len() >= 50_000 {
                map.clear();
            }
            map.insert(key, t.clone());
        }
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sender_pattern_alarms() {
        let steady = Hist { pass_n: 12, fail_n: 0, total: 12, reply_dom: "riverbend.studio".into(), reply_n: 11 };
        assert!(alarm(&steady, 1, "maya@riverbend.studio", "").is_none());
        assert!(alarm(&steady, 1, "maya@riverbend.studio", "maya@riverbend.studio").is_none());
        // The failing message itself has already been counted when the alarm is evaluated.
        let after_fail = Hist { fail_n: 1, total: 13, ..steady.clone() };
        assert_eq!(alarm(&after_fail, -1, "maya@riverbend.studio", "").unwrap().label, "Sudden verification failure");
        let after_none = Hist { total: 13, ..steady.clone() };
        assert_eq!(alarm(&after_none, 0, "maya@riverbend.studio", "").unwrap().label, "Unverified, unlike earlier mail");
        // Replies redirected to a different organisation.
        assert_eq!(alarm(&steady, 1, "maya@riverbend.studio", "maya.riverbend@fastmail-drop.example").unwrap().label, "Replies go somewhere new");
        // A sender with too little history, or one that never verified, raises nothing.
        let thin = Hist { pass_n: 1, fail_n: 0, total: 1, reply_dom: "x.example".into(), reply_n: 1 };
        assert!(alarm(&thin, 0, "a@x.example", "b@y.example").is_none());
        let never = Hist { pass_n: 0, fail_n: 0, total: 30, reply_dom: String::new(), reply_n: 0 };
        assert!(alarm(&never, 0, "a@x.example", "").is_none());
    }

    #[test]
    fn remembered_verdicts_follow_list_changes() {
        let mut c = Ctx::default();
        c.own.insert("me@example.com".into());
        c.seal();
        assert_eq!(classify_cached(&c, "Sam", "sam@smallshop.example", 1).level, "unknown");
        assert_eq!(classify_cached(&c, "Sam", "sam@smallshop.example", 1).level, "unknown");
        // Blocking the sender changes the fingerprint, so the remembered verdict is not reused.
        let old = c.fp;
        c.block.insert("sam@smallshop.example".into());
        c.seal();
        assert_ne!(old, c.fp);
        assert_eq!(classify_cached(&c, "Sam", "sam@smallshop.example", 1).level, "blocked");
        // A verified business that later fails authentication is never served from memory as verified.
        assert_eq!(classify_cached(&c, "Amazon", "order@amazon.com", 1).level, "trusted");
        assert_eq!(classify_cached(&c, "Amazon", "order@amazon.com", -1).level, "suspicious");
    }

    #[test]
    fn blocked_endings() {
        let mut c = Ctx::default();
        c.block.insert(".top".into());
        c.allow.insert("friend@nice.top".into());
        c.sent_to.insert("pen.pal@letters.top".into());
        c.trust.insert("@mybank.top".into());
        assert_eq!(classify(&c, "Prize", "claims@lucky-winner.top", 1).level, "blocked");
        assert_eq!(classify(&c, "Prize", "x@mail.sub.other.top", 0).level, "blocked");
        // More specific choices win over the broad ending.
        assert_eq!(classify(&c, "Friend", "friend@nice.top", 1).level, "known");
        assert_eq!(classify(&c, "Pal", "pen.pal@letters.top", 1).level, "known");
        assert_eq!(classify(&c, "Bank", "alerts@mybank.top", 1).level, "trusted");
        assert_eq!(classify(&c, "Bank", "alerts@mybank.top", -1).level, "blocked");
        // Other endings are untouched, including ones that merely contain the letters.
        assert_eq!(classify(&c, "Tom", "tom@newplace.io", 1).level, "unknown");
        assert_eq!(classify(&c, "Tom", "tom@top.example", 1).level, "unknown");
        assert_eq!(classify(&c, "Tom", "tom@laptop", 1).level, "unknown");
        assert_eq!(ending_of("a.b.TOP"), "top");
        assert_eq!(ending_of("nodot"), "");
    }

    #[test]
    fn forged_and_disguised_senders() {
        let c = ctx();
        // Your own address on mail that failed verification is a forgery, not you.
        assert_eq!(classify(&c, "Me", "me@example.com", -1).level, "suspicious");
        assert_eq!(classify(&c, "Me", "me@example.com", 1).level, "known");
        // Invisible characters inside a brand name do not hide it.
        assert_eq!(classify(&c, "Pay\u{200b}Pal Support", "help@secure-billing.example", 1).level, "suspicious");
        assert_eq!(classify(&c, "Pay\u{ad}Pal", "help@secure-billing.example", 0).level, "suspicious");
        // Two forged messages against a long clean record still raise the alarm.
        let h = Hist { pass_n: 20, fail_n: 2, total: 22, reply_dom: String::new(), reply_n: 0 };
        assert!(alarm(&h, -1, "a@x.example", "").is_some());
    }

    fn ctx() -> Ctx {
        let mut c = Ctx::default();
        c.sent_to.insert("maya@riverbend.studio".into());
        c.own.insert("me@example.com".into());
        c
    }

    #[test]
    fn org_domains() {
        assert_eq!(org_domain("mail.amazon.co.uk"), "amazon.co.uk");
        assert_eq!(org_domain("e.paypal.com"), "paypal.com");
        assert_eq!(org_domain("example.org"), "example.org");
    }

    #[test]
    fn gmail_auth_header() {
        let h = vec!["mx.google.com;\r\n       dkim=pass header.i=@amazon.com header.s=abc header.b=Xy;\r\n       spf=pass (google.com: domain of bounce@bounces.amazon.com designates 1.2.3.4 as permitted sender) smtp.mailfrom=bounce@bounces.amazon.com;\r\n       dmarc=pass (p=QUARANTINE sp=QUARANTINE dis=NONE) header.from=amazon.com".to_string()];
        let a = parse_auth(&h, "amazon.com", "gmail");
        assert_eq!((a.spf.as_str(), a.dkim.as_str(), a.dmarc.as_str(), a.verdict), ("pass", "pass", "pass", 1));
        // A forged header from another server is ignored on Gmail accounts.
        let forged = vec!["evil.example; dmarc=pass header.from=amazon.com".to_string()];
        assert_eq!(parse_auth(&forged, "amazon.com", "gmail").verdict, 0);
        // "No verification at all" needs the provider's own report saying so; a missing report proves nothing.
        assert!(!a.bare && !parse_auth(&forged, "amazon.com", "gmail").bare && !parse_auth(&[], "x.example", "gmail").bare);
        let nothing = vec!["mx.google.com; spf=none (google.com: no-reply@x.example does not designate permitted sender hosts) smtp.mailfrom=no-reply@x.example; dmarc=none".to_string()];
        assert!(parse_auth(&nothing, "x.example", "gmail").bare);
        // A forwarded message: SPF broke, but a signature from another domain verified. Not bare.
        let fwd = vec!["mx.google.com; dkim=pass header.i=@lists.example; spf=softfail smtp.mailfrom=a@x.example".to_string()];
        assert!(!parse_auth(&fwd, "x.example", "gmail").bare);
        // A failure is its own, stronger case.
        let bad = vec!["mx.google.com; dkim=fail header.i=@x.example; spf=fail smtp.mailfrom=a@x.example; dmarc=fail".to_string()];
        let b = parse_auth(&bad, "x.example", "gmail");
        assert!(b.verdict == -1 && !b.bare);
    }

    #[test]
    fn outlook_and_yahoo_auth_headers() {
        let h = vec!["spf=pass (sender IP is 1.2.3.4) smtp.mailfrom=ups.com; dkim=pass (signature was verified) header.d=ups.com;dmarc=pass action=none header.from=ups.com;compauth=pass reason=100".to_string()];
        assert_eq!(parse_auth(&h, "ups.com", "outlook").verdict, 1);
        let y = vec!["atlas-production.v2-mail-prod1-gq1.omega.yahoo.com; dkim=fail header.i=@paypal.com; spf=softfail smtp.mailfrom=x.ru; dmarc=fail(p=REJECT) header.from=paypal.com;".to_string()];
        let a = parse_auth(&y, "paypal.com", "aol");
        assert_eq!((a.dmarc.as_str(), a.verdict), ("fail", -1));
        // DKIM passing for a different domain does not verify the From domain.
        let u = vec!["mx.google.com; dkim=pass header.i=@mailer.example.net; spf=pass smtp.mailfrom=b@mailer.example.net".to_string()];
        let a = parse_auth(&u, "paypal.com", "gmail");
        assert_eq!((a.dkim.as_str(), a.verdict), ("unaligned", 0));
    }

    #[test]
    fn levels() {
        let c = ctx();
        assert_eq!(classify(&c, "Amazon.com", "ship-confirm@amazon.com", 1).level, "trusted");
        assert_eq!(classify(&c, "Amazon.com", "ship-confirm@amazon.com", -1).level, "suspicious");
        assert_eq!(classify(&c, "Amazon.com", "ship-confirm@amazon.com", 0).level, "unknown");
        assert_eq!(classify(&c, "Maya", "maya@riverbend.studio", 1).level, "known");
        assert_eq!(classify(&c, "Maya", "maya@riverbend.studio", -1).level, "suspicious");
        assert_eq!(classify(&c, "Tom", "tom@newplace.io", 1).level, "unknown");
        assert_eq!(classify(&c, "Me", "me@example.com", 0).level, "known");
        // A person writing from a Gmail address is not "Google".
        assert_eq!(classify(&c, "Sam", "sam@gmail.com", 1).level, "unknown");
    }

    #[test]
    fn impersonation_checks() {
        let c = ctx();
        for (name, addr) in [
            ("PayPal Support", "service@secure-billing.biz"),
            ("Account Team", "alerts@arnazon.com"),
            ("Security", "no-reply@paypal-security.com"),
            ("Billing", "info@amazon.com.account-verify.ru"),
            ("Help", "help@paypa1.com"),
            ("Info", "a@xn--pypal-4ve.com"),
        ] {
            assert_eq!(classify(&c, name, addr, 1).level, "suspicious", "{name} <{addr}>");
        }
        for (name, addr) in [("Applebee's", "offers@applebees.com"), ("Chase Miller", "chase@millerfamily.org"), ("Delta Faucet", "news@deltafaucet.com")] {
            assert_eq!(classify(&c, name, addr, 1).level, "unknown", "{name} <{addr}>");
        }
    }

    #[test]
    fn rules() {
        let mut c = ctx();
        c.block.insert("@spammy.biz".into());
        c.allow.insert("tom@newplace.io".into());
        c.trust.insert("@mycreditunion.org".into());
        assert_eq!(classify(&c, "x", "deals@mail.spammy.biz", 1).level, "blocked");
        assert_eq!(classify(&c, "Tom", "tom@newplace.io", 0).level, "known");
        assert_eq!(classify(&c, "CU", "alerts@mycreditunion.org", 1).level, "trusted");
    }
}
