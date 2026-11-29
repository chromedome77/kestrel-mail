//! A self-contained sample mailbox so the app can be explored without signing in anywhere.
//! Messages are built as real RFC 822 text and go through the same parser as live mail.

use crate::db::{self, Account};
use crate::mailparse;
use anyhow::Result;
use base64::Engine;
use rusqlite::Connection;

pub const DEMO_EMAIL: &str = "alex@example.com";

struct D {
    folder: &'static str,
    name: &'static str,
    addr: &'static str,
    subject: &'static str,
    hours: i64,
    auth: &'static str,
    seen: bool,
    text: &'static str,
    html: &'static str,
    attach: &'static str,
    pinned: bool,
    to: &'static str,
}

const fn d(folder: &'static str, name: &'static str, addr: &'static str, subject: &'static str, hours: i64, auth: &'static str, seen: bool, text: &'static str) -> D {
    D { folder, name, addr, subject, hours, auth, seen, text, html: "", attach: "", pinned: false, to: "" }
}

const AMAZON_HTML: &str = r#"<div style="font-family:Arial,sans-serif;max-width:560px;margin:auto;color:#111">
<img src="https://example.com/brand/logo.png" width="110" alt="Amazon">
<h2 style="font-weight:600">Your package is on the way</h2>
<p>Hello Alex, your order <b>#114-5521907-3360211</b> has shipped and should arrive <b>Friday, by 8pm</b>.</p>
<table style="width:100%;border-collapse:collapse;margin:16px 0"><tr style="background:#f3f4f6"><td style="padding:10px">USB-C dock, 7 ports</td><td style="padding:10px;text-align:right">$42.99</td></tr>
<tr><td style="padding:10px">Braided cable, 2 m (2-pack)</td><td style="padding:10px;text-align:right">$11.49</td></tr></table>
<p><a href="https://www.amazon.com/your-orders" style="background:#ffd814;color:#111;padding:10px 18px;border-radius:20px;text-decoration:none">Track package</a></p>
<p style="color:#6b7280;font-size:12px">This email was sent from a notification-only address.</p>
<img src="https://example.com/open?m=88213" width="1" height="1" alt=""></div>"#;

const NEWSLETTER_HTML: &str = r#"<div style="font-family:Georgia,serif;max-width:580px;margin:auto;color:#1f2937">
<h1 style="font-size:26px;border-bottom:3px solid #111;padding-bottom:8px">The Weekly Byte</h1>
<img src="https://example.com/img/hero-442.jpg" width="580" alt="This week's cover">
<h3>1. Why local-first software is having a moment</h3><p>Apps that keep your data on your own machine are back in fashion, and for good reasons.</p>
<h3>2. A field guide to email authentication</h3><p>SPF, DKIM and DMARC explained without the acronyms getting in the way. <a href="https://weeklybyte.news/issues/442">Read the issue</a></p>
<p style="font-size:12px;color:#6b7280">You get this because you signed up at weeklybyte.news. <a href="https://weeklybyte.news/unsubscribe?u=1">Unsubscribe</a></p>
<img src="https://example.com/track/pixel.gif?u=1&i=442" width="1" height="1" alt=""></div>"#;

const PHISH_HTML: &str = r#"<div style="font-family:Arial,sans-serif;max-width:520px;margin:auto">
<h2 style="color:#003087">Your account has been limited</h2>
<p>We noticed unusual activity. To restore full access, confirm your details within 24 hours.</p>
<p><a href="https://paypa1-secure.com/restore?id=7731" style="background:#0070ba;color:#fff;padding:10px 20px;border-radius:20px;text-decoration:none">https://www.paypal.com/restore</a></p>
<p style="font-size:12px;color:#666">PayPal Customer Protection</p></div>"#;

fn messages() -> Vec<D> {
    vec![
        D { html: AMAZON_HTML, ..d("INBOX", "Amazon.com", "shipment-tracking@amazon.com", "Shipped: USB-C dock and 1 more item", 2, "pass", false, "Your package is on the way and should arrive Friday by 8pm.") },
        D { pinned: true, ..d("INBOX", "Maya Chen", "maya@riverbend.studio", "Dinner on Saturday?", 3, "pass", false, "Hey Alex,\n\nAre you two still free on Saturday? I booked the place on Alder Street for 7:30, table for four.\n\nAlso, can you bring the board game you mentioned?\n\nMaya") },
        D { html: PHISH_HTML, attach: "Payment_Details.html", ..d("INBOX", "PayPal Support", "service@paypa1-secure.com", "Action required: your account has been limited", 5, "pass", false, "We noticed unusual activity. Confirm your details within 24 hours.") },
        d("INBOX", "Chase", "no-reply@chase.com", "Urgent: verify your recent transaction", 8, "fail", false, "A payment of $1,249.00 is pending. If you did not make this payment, verify your identity here: https://chase-secure-verify.example.net/login"),
        d("INBOX", "Jordan Reyes", "jordan@brightpath-recruiting.io", "Quick question about your portfolio", 20, "pass", false, "Hi Alex,\n\nI came across your portfolio and would like to talk about a senior role with one of our clients. Do you have 15 minutes this week?\n\nJordan Reyes\nBrightpath Recruiting"),
        d("INBOX", "GitHub", "noreply@github.com", "[alex/kestrel] Pull request #42 merged", 26, "pass", true, "Merged #42 into main.\n\nfix: handle folded Authentication-Results headers\n\nView it on GitHub: https://github.com/alex/kestrel/pull/42"),
        D { html: NEWSLETTER_HTML, ..d("INBOX", "The Weekly Byte", "hello@weeklybyte.news", "Issue 442: local-first software is back", 30, "pass", false, "Why local-first software is having a moment, and a field guide to email authentication.") },
        D { attach: "eTicket-receipt-DL2291.pdf", ..d("INBOX", "Delta Air Lines", "DeltaAirLines@t.delta.com", "Your trip receipt: Seattle to Austin", 50, "pass", true, "Thanks for flying with us. Your receipt for confirmation GH7K2P is attached.\n\nSEA to AUS, Nov 21, 8:05am\nTotal: $318.40") },
        D { pinned: true, ..d("INBOX", "Dad", "robert.morgan@morganfamily.example", "Photos from the lake", 54, "pass", true, "Alex,\n\nFinally got the photos off the camera. The one of you falling off the dock is my new favourite.\n\nCall your mother.\n\nDad") },
        d("INBOX", "USPS Informed Delivery", "USPSInformeddelivery@email.informeddelivery.usps.com", "Your Daily Digest: 3 mailpieces arriving", 74, "pass", true, "You have 3 mailpieces and 1 package arriving today."),
        d("INBOX", "Priya Nair", "priya@oakfieldpta.org", "Volunteer schedule for the book fair", 78, "pass", false, "Hello! You signed up to help at the book fair. Could you cover the Thursday 3-5pm slot?\n\nThanks,\nPriya"),
        d("INBOX", "Netflix", "info@account.netflix.com", "New sign-in to your account", 98, "pass", true, "A new device signed in to your account. If this was you, there is nothing to do."),
        d("INBOX", "Solar Savings Team", "sales@solarquote-deals.biz", "Lower your energy bill by 70%", 101, "none", false, "Homeowners in your area qualify for a no-cost solar programme. Reply YES to get your quote."),
        d("INBOX", "Sam Okafor", "sam@okafor.dev", "Re: Rust meetup talk", 122, "pass", true, "Slides look great. I would cut the lifetime section down to one example and spend more time on the demo.\n\nSee you Thursday.\nSam"),
        d("INBOX", "Apple", "no_reply@email.apple.com", "Your receipt from Apple", 146, "pass", true, "Receipt\n\niCloud+ 200GB, monthly: $2.99\nBilled to: Visa ending 4417"),
        d("INBOX", "Microsoft Account Team", "security@account-verify-ms.com", "Unusual sign-in activity", 150, "pass", false, "We detected something unusual about a recent sign-in. Review your recent activity now to keep your account safe."),
        d("INBOX", "LinkedIn", "messages-noreply@linkedin.com", "You appeared in 14 searches this week", 170, "pass", true, "See who is looking at your profile."),
        d("INBOX", "City Library", "notices@cityreads.org", "2 items are due soon", 218, "pass", true, "The following items are due on Nov 18: The Pragmatic Programmer; Designing Data-Intensive Applications."),
        d("INBOX", "Bank of America", "onlinebanking@ealerts.bankofamerica.com", "Your statement is ready", 240, "pass", true, "Your October statement for account ending 2204 is available in Online Banking."),
        d("INBOX", "Elena from Tidepool", "elena@tidepool.app", "Welcome to Tidepool", 262, "pass", true, "Thanks for trying Tidepool. Here are three things to do first."),
        d("INBOX", "Maya Chen", "maya@riverbend.studio", "Re: Studio open day", 270, "pass", true, "Perfect, see you at 11. Bring the prints!"),
        d("INBOX", "Uber Receipts", "noreply@uber.com", "Your Tuesday evening trip with Uber", 290, "pass", true, "Total $18.42. Thanks for riding, Alex."),
        d("INBOX", "Marco Bianchi", "marco.bianchi@studio-forma.it", "Print quote for the poster run", 300, "pass", true, "Ciao Alex, the quote for 200 A2 posters on 170gsm is 240 EUR including delivery."),
        d("INBOX", "Dad", "robert.morgan@morganfamily.example", "Thanksgiving plans", 312, "pass", true, "Are you driving up Wednesday or Thursday? Your aunt wants numbers."),
        d("Receipts", "Amazon.com", "auto-confirm@amazon.com", "Your Amazon.com order of \"USB-C dock\"", 28, "pass", true, "Order Confirmation. Order #114-5521907-3360211. Order total: $58.11"),
        d("Receipts", "Apple", "no_reply@email.apple.com", "Your receipt from Apple", 480, "pass", true, "Receipt\n\nFinal Cut Pro: $299.99"),
        d("Travel", "Airbnb", "automated@airbnb.com", "Reservation confirmed: Austin, Nov 21 to 24", 60, "pass", true, "Your stay at Bouldin Creek Bungalow is confirmed. Check-in after 3pm."),
        d("Spam", "International Prize Office", "claims@lucky-winner-intl.top", "You have WON 2,500,000 USD", 12, "fail", false, "Congratulations! Your email was selected. Send your full name and bank details to claim."),
        d("Spam", "Crypto Signals VIP", "vip@moonshot-signals.click", "This coin will 40x by Friday", 40, "none", false, "Join 12,000 members getting daily signals. Limited seats."),
        d("Spam", "Amazon Rewards", "rewards@amazon-gift-claims.com", "Your $500 gift card is waiting", 90, "pass", false, "Complete a short survey to claim your reward."),
        D { to: "Maya Chen <maya@riverbend.studio>", ..d("Sent", "Alex Morgan", DEMO_EMAIL, "Re: Studio open day", 272, "none", true, "Works for me. Is 11 OK?") },
        D { to: "Sam Okafor <sam@okafor.dev>", ..d("Sent", "Alex Morgan", DEMO_EMAIL, "Rust meetup talk", 130, "none", true, "Draft slides attached. Tear them apart.") },
        D { to: "Dad <robert.morgan@morganfamily.example>", ..d("Sent", "Alex Morgan", DEMO_EMAIL, "Re: Thanksgiving plans", 310, "none", true, "Wednesday night, should be there by nine.") },
        D { to: "Marco Bianchi <marco.bianchi@studio-forma.it>", ..d("Sent", "Alex Morgan", DEMO_EMAIL, "Re: Print quote for the poster run", 298, "none", true, "That works, please go ahead.") },
    ]
}

/// A second, smaller account so the pooled "All inboxes" view has something to combine.
pub const DEMO_WORK_EMAIL: &str = "alex.morgan@northwind-design.example";

fn work_messages() -> Vec<D> {
    vec![
        d("WORK", "Priya Raman", "priya.raman@northwind-design.example", "Client review moved to Thursday", 2, "pass", false, "The Halvorsen review is now Thursday at 2. Can you bring the revised boards?"),
        d("WORK", "Microsoft Teams", "noreply@email.teams.microsoft.com", "You have 3 new messages in Design Crit", 7, "pass", false, "Open Teams to catch up on the conversation."),
        d("WORK", "The Garden Letter", "digest@gardenletter.example", "November: what to plant before the frost", 20, "pass", true, "Garlic, broad beans and a note on mulching."),
        d("WORK", "IT Helpdesk", "helpdesk@northwind-desing.example", "Password expires today - confirm now", 26, "fail", false, "Your mailbox password expires in 2 hours. Confirm your sign-in at https://login-northwind.web.app/verify to keep access."),
        d("WORK", "Jonas Weber", "jonas@weber-print.example", "Proofs are ready to collect", 51, "pass", true, "The proofs came out well. We are open until six."),
        // A sender with a clean record whose newest message arrives with no verification at all.
        d("WORK", "Halvorsen Accounts", "accounts@halvorsen-group.example", "Remittance advice for October", 700, "pass", true, "Payment of invoice 2291 was sent today."),
        d("WORK", "Halvorsen Accounts", "accounts@halvorsen-group.example", "Remittance advice for September", 1400, "pass", true, "Payment of invoice 2240 was sent today."),
        d("WORK", "Halvorsen Accounts", "accounts@halvorsen-group.example", "Remittance advice for August", 2100, "pass", true, "Payment of invoice 2198 was sent today."),
        d("WORK", "Halvorsen Accounts", "accounts@halvorsen-group.example", "Our bank details have changed", 4, "none", false, "Please use the new account below for all future invoices. The quarterly figures are in the attached summary of receivables."),
    ]
}

fn raw(m: &D, n: usize, now: i64) -> (Vec<u8>, String) {
    let date = chrono::DateTime::from_timestamp(now - m.hours * 3600 - (n as i64 * 97) % 3000, 0).unwrap().to_rfc2822();
    let domain = m.addr.rsplit('@').next().unwrap_or("example.com");
    let message_id = format!("demo-{n}@{domain}");
    let auth = match m.auth {
        "pass" => format!("Authentication-Results: mx.demo.example; dkim=pass header.i=@{domain}; spf=pass smtp.mailfrom=bounce@{domain}; dmarc=pass (p=REJECT) header.from={domain}\r\n"),
        "fail" => format!("Authentication-Results: mx.demo.example; dkim=fail header.i=@{domain}; spf=softfail smtp.mailfrom=bulk@mailer-9.example.net; dmarc=fail (p=REJECT) header.from={domain}\r\n"),
        _ => String::new(),
    };
    let to = if !m.to.is_empty() {
        m.to
    } else if m.folder == "WORK" {
        "Alex Morgan <alex.morgan@northwind-design.example>"
    } else {
        "Alex Morgan <alex@example.com>"
    };
    let unsub = if m.addr.contains("weeklybyte") {
        "List-Unsubscribe: <https://weeklybyte.news/unsubscribe?u=1>\r\n"
    } else if m.addr.contains("gardenletter") {
        "List-Unsubscribe: <mailto:leave@gardenletter.example?subject=unsubscribe>\r\n"
    } else {
        ""
    };
    let mut s = format!("{auth}From: \"{}\" <{}>\r\nTo: {to}\r\nSubject: {}\r\nDate: {date}\r\nMessage-ID: <{message_id}>\r\n{unsub}MIME-Version: 1.0\r\n", m.name, m.addr, m.subject);
    let text = m.text.replace('\n', "\r\n");
    let body = if m.html.is_empty() {
        format!("Content-Type: text/plain; charset=utf-8\r\n\r\n{text}\r\n")
    } else {
        format!("Content-Type: multipart/alternative; boundary=\"alt-{n}\"\r\n\r\n--alt-{n}\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{text}\r\n--alt-{n}\r\nContent-Type: text/html; charset=utf-8\r\n\r\n{}\r\n--alt-{n}--\r\n", m.html)
    };
    if m.attach.is_empty() {
        s.push_str(&body);
    } else {
        let content = format!("Sample attachment for the Kestrel Mail demo mailbox: {}\n", m.attach);
        let b64 = base64::engine::general_purpose::STANDARD.encode(content.repeat(40));
        s.push_str(&format!(
            "Content-Type: multipart/mixed; boundary=\"mix-{n}\"\r\n\r\n--mix-{n}\r\n{body}\r\n--mix-{n}\r\nContent-Type: application/octet-stream; name=\"{0}\"\r\nContent-Disposition: attachment; filename=\"{0}\"\r\nContent-Transfer-Encoding: base64\r\n\r\n{b64}\r\n--mix-{n}--\r\n",
            m.attach
        ));
    }
    (s.into_bytes(), message_id)
}

pub fn seed(conn: &Connection) -> Result<i64> {
    if let Some(a) = db::accounts(conn)?.into_iter().find(|a| a.auth == "demo") {
        return Ok(a.id);
    }
    let id = db::insert_account(
        conn,
        &Account { id: 0, email: DEMO_EMAIL.into(), name: "Alex Morgan".into(), provider: "demo".into(), imap_host: String::new(), imap_port: 993, smtp_host: String::new(), smtp_port: 465, auth: "demo".into(), oauth_client_id: String::new() },
    )?;
    for (path, name, role) in [("INBOX", "Inbox", "inbox"), ("Sent", "Sent", "sent"), ("Drafts", "Drafts", "drafts"), ("Archive", "Archive", "archive"), ("Spam", "Spam", "junk"), ("Trash", "Trash", "trash"), ("Receipts", "Receipts", "custom"), ("Travel", "Travel", "custom"), ("Family", "Family", "custom")] {
        db::upsert_folder(conn, id, path, name, role)?;
    }
    let now = db::now();
    for (n, m) in messages().iter().enumerate() {
        let f = db::folder_by_path(conn, id, m.folder)?.expect("demo folder");
        let (bytes, message_id) = raw(m, n, now);
        let p = mailparse::parse(&bytes, "demo", now);
        db::insert_msg(conn, id, f.id, db::next_uid(conn, f.id)?, &p, m.seen, false, false, bytes.len() as i64, Some(&bytes))?;
        if f.role == "sent" {
            db::add_sent_to(conn, &p.recipients)?;
        }
        if m.pinned {
            conn.execute("INSERT OR IGNORE INTO pins(message_id) VALUES(?1)", [message_id])?;
        }
    }
    db::set_rule(conn, "block", "@lucky-winner-intl.top", "")?;
    db::set_rule(conn, "block", "vip@moonshot-signals.click", "")?;
    for f in db::folders(conn, id)? {
        db::recount_folder(conn, f.id)?;
    }

    let work = db::insert_account(
        conn,
        &Account { id: 0, email: DEMO_WORK_EMAIL.into(), name: "Alex Morgan (work)".into(), provider: "demo".into(), imap_host: String::new(), imap_port: 993, smtp_host: String::new(), smtp_port: 465, auth: "demo".into(), oauth_client_id: String::new() },
    )?;
    for (path, name, role) in [("INBOX", "Inbox", "inbox"), ("Sent", "Sent", "sent"), ("Drafts", "Drafts", "drafts"), ("Spam", "Spam", "junk"), ("Trash", "Trash", "trash"), ("Clients", "Clients", "custom")] {
        db::upsert_folder(conn, work, path, name, role)?;
    }
    let inbox = db::folder_by_path(conn, work, "INBOX")?.expect("demo folder");
    for (n, m) in work_messages().iter().enumerate() {
        let (bytes, _) = raw(m, 500 + n, now);
        let p = mailparse::parse(&bytes, "demo", now);
        db::insert_msg(conn, work, inbox.id, db::next_uid(conn, inbox.id)?, &p, m.seen, false, false, bytes.len() as i64, Some(&bytes))?;
    }
    db::recount_folder(conn, inbox.id)?;
    Ok(id)
}
