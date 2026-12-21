use mail_parser::{MessageParser, MimeHeaders};

use crate::error::{MailError, Result};
use crate::types::Attachment;

/// The result of parsing a raw RFC 2822 / MIME message.
#[derive(Debug, Clone, Default)]
pub struct ParsedMail {
    pub from_name: String,
    pub from_email: String,
    pub to: String,
    pub cc: String,
    pub subject: String,
    pub date: String,
    pub message_id: String,
    pub in_reply_to: String,
    pub references: Vec<String>,
    pub body_text: String,
    pub body_html: String,
    pub attachments: Vec<Attachment>,
    /// A stable thread id derived from References / In-Reply-To / subject.
    pub thread_id: String,
    /// True if any part looks like an attachment.
    pub has_attachment: bool,
}

/// Parse a raw message (as fetched from IMAP) into structured fields.
/// Uses `mail-parser` for the MIME walk, `ammonia` to sanitize HTML.
pub fn parse(raw: &[u8]) -> Result<ParsedMail> {
    // The default parser dispatches known IANA headers with the right
    // sub-parser (addresses, dates, message-ids, content-types) and parses
    // everything else as raw text.
    let msg = MessageParser::default()
        .parse(raw)
        .ok_or_else(|| MailError::Parse("could not parse message".into()))?;

    // --- From: name + email of the first address ---
    let mut from_name = String::new();
    let mut from_email = String::new();
    if let Some(addr) = msg.from().and_then(first_addr) {
        from_name = addr.name.as_deref().unwrap_or("").trim().to_string();
        from_email = addr.address.as_deref().unwrap_or("").to_string();
    }

    // --- Recipients / headers ---
    let to = msg.to().map(render_address_list).unwrap_or_default();
    let cc = msg.cc().map(render_address_list).unwrap_or_default();
    let subject = msg.subject().unwrap_or("").to_string();
    let date = msg.date().map(|d| d.to_rfc822()).unwrap_or_default();
    let message_id = msg.message_id().unwrap_or("").to_string();
    let in_reply_to = msg.in_reply_to().as_text().unwrap_or("").to_string();

    // References: the parser already splits the header into individual ids
    // (angle brackets stripped). as_text_list() handles both the single and
    // multi-id cases.
    let references: Vec<String> = msg
        .references()
        .as_text_list()
        .map(|list| {
            list.into_iter()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();

    // --- Bodies ---
    // mail-parser auto-converts between text/plain and text/html when one is
    // missing, so body_text(0) is populated even for HTML-only messages.
    let body_text = msg.body_text(0).map(|c| c.into_owned()).unwrap_or_default();
    let body_html = msg
        .body_html(0)
        .map(|html| ammonia::clean(&html))
        .unwrap_or_default();

    // --- Attachments ---
    // The parser classifies binary / named / application parts into the
    // attachments list. We record metadata only; `data` stays None and is
    // populated lazily when the message is opened.
    let mut attachments: Vec<Attachment> = Vec::new();
    for pos in 0..msg.attachment_count() {
        let Some(part) = msg.attachment(pos) else {
            continue;
        };
        let filename = part.attachment_name().unwrap_or("").to_string();
        let mime = part
            .content_type()
            .map(|ct| match &ct.c_subtype {
                Some(sub) => format!("{}/{}", ct.c_type, sub),
                None => ct.c_type.to_string(),
            })
            .unwrap_or_else(|| "application/octet-stream".to_string());
        let size = part.body.len() as u64;
        attachments.push(Attachment {
            part_id: pos.to_string(),
            filename,
            mime,
            size,
            data: None,
        });
    }
    let has_attachment = !attachments.is_empty();

    // --- Thread id: first reference, else In-Reply-To, else Message-ID,
    // else a normalized subject. Deterministic and stable. ---
    let thread_id = compute_thread_id(&references, &in_reply_to, &message_id, &subject);

    Ok(ParsedMail {
        from_name,
        from_email,
        to,
        cc,
        subject,
        date,
        message_id,
        in_reply_to,
        references,
        body_text,
        body_html,
        attachments,
        thread_id,
        has_attachment,
    })
}

/// Strip HTML to readable text (fallback when no text/plain part exists).
///
/// A small state machine: drops tags, skips `<script>`/`<style>` contents,
/// turns block boundaries and `<br>` into newlines, decodes the common named
/// and numeric character references, and collapses runs of blank lines.
pub fn html_to_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut chars = html.chars().peekable();

    let mut in_tag = false;
    let mut in_skip = false; // inside <script> or <style>
    let mut tag = String::new();

    while let Some(c) = chars.next() {
        if c == '<' {
            in_tag = true;
            tag.clear();
            continue;
        }
        if in_tag {
            if c == '>' {
                in_tag = false;
                handle_tag(&mut out, &tag, &mut in_skip);
                tag.clear();
            } else {
                tag.push(c);
            }
            continue;
        }
        if in_skip {
            // Content of script/style is discarded entirely.
            continue;
        }
        if c == '&' {
            out.push_str(&read_entity(&mut chars));
            continue;
        }
        out.push(c);
    }

    collapse_blank_lines(&out)
}

/// Process a completed tag (contents of `tag`, without the surrounding
/// `<` `>`). Adds newlines for block boundaries and toggles script/style
/// content skipping.
fn handle_tag(out: &mut String, tag: &str, in_skip: &mut bool) {
    let trimmed = tag.trim();
    let is_end = trimmed.starts_with('/');
    let name_src = if is_end { &trimmed[1..] } else { trimmed };
    let name: String = name_src
        .chars()
        .take_while(|ch| ch.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase();

    match name.as_str() {
        "script" | "style" => *in_skip = !is_end,
        "br" | "img" | "hr" => out.push('\n'),
        "p" | "div" | "li" | "ul" | "ol" | "dl" | "dt" | "dd" | "table" | "thead"
        | "tbody" | "tr" | "td" | "th" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
        | "blockquote" | "pre" | "section" | "article" | "header" | "footer"
        | "nav" | "aside" | "main" | "form" | "fieldset" => {
            if is_end {
                out.push('\n');
            }
        }
        _ => {}
    }
}

/// Consume a character reference starting at `&` (already consumed) and
/// return its decoded replacement. Unknown/malformed references are kept
/// verbatim so no text is lost.
fn read_entity(chars: &mut std::iter::Peekable<std::str::Chars>) -> String {
    let mut buf = String::from("&");
    let mut terminated = false;
    while let Some(ec) = chars.next() {
        buf.push(ec);
        if ec == ';' {
            terminated = true;
            break;
        }
        // Bail out on anything that cannot be an entity (e.g. a space or a
        // second '&'), leaving the raw text intact.
        if buf.len() > 12 || ec == '&' || ec == ' ' || ec == '\n' {
            break;
        }
    }

    let body = buf.trim_end_matches(';');
    let decoded: Option<String> = match body {
        "&amp" => Some("&".into()),
        "&lt" => Some("<".into()),
        "&gt" => Some(">".into()),
        "&quot" => Some("\"".into()),
        "&apos" => Some("'".into()),
        "&nbsp" => Some(" ".into()),
        "&ndash" => Some("\u{2013}".into()),
        "&mdash" => Some("\u{2014}".into()),
        "&lsquo" => Some("\u{2018}".into()),
        "&rsquo" => Some("\u{2019}".into()),
        "&ldquo" => Some("\u{201C}".into()),
        "&rdquo" => Some("\u{201D}".into()),
        "&hellip" => Some("\u{2026}".into()),
        "&copy" => Some("\u{a9}".into()),
        "&reg" => Some("\u{ae}".into()),
        "&trade" => Some("\u{2122}".into()),
        _ => decode_numeric(body),
    };

    match decoded {
        Some(s) if terminated => s,
        _ => buf,
    }
}

/// Decode `&#123;` (decimal) and `&#x1F600;` (hex) numeric references.
fn decode_numeric(body: &str) -> Option<String> {
    let rest = body.strip_prefix("&#")?;
    let (radix, digits) = if rest.starts_with('x') || rest.starts_with('X') {
        (16, &rest[1..])
    } else {
        (10, rest)
    };
    let code = u32::from_str_radix(digits, radix).ok()?;
    char::from_u32(code).map(|c| c.to_string())
}

/// Collapse runs of 3+ newlines down to 2 and trim the edges.
fn collapse_blank_lines(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut run = 0u32;
    for c in text.chars() {
        if c == '\n' {
            run += 1;
            if run <= 2 {
                out.push('\n');
            }
        } else {
            run = 0;
            out.push(c);
        }
    }
    out.trim().to_string()
}

/// First address of a parsed address list (unwrapping groups).
fn first_addr<'a, 'x>(addr: &'a mail_parser::Address<'x>) -> Option<&'a mail_parser::Addr<'x>> {
    match addr {
        mail_parser::Address::List(addrs) => addrs.first(),
        mail_parser::Address::Group(groups) => groups.first().and_then(|g| g.addresses.first()),
    }
}

/// Render a single address as `Name <email>` or just `email`.
fn addr_display(a: &mail_parser::Addr) -> String {
    let email = a.address.as_deref().unwrap_or("");
    match a.name.as_deref() {
        Some(name) if !name.trim().is_empty() => format!("{} <{}>", name.trim(), email),
        _ => email.to_string(),
    }
}

/// Render a whole address list (expanding groups) as a comma-separated string.
fn render_address_list(addr: &mail_parser::Address) -> String {
    let mut parts: Vec<String> = Vec::new();
    match addr {
        mail_parser::Address::List(addrs) => {
            for a in addrs {
                parts.push(addr_display(a));
            }
        }
        mail_parser::Address::Group(groups) => {
            for g in groups {
                for a in &g.addresses {
                    parts.push(addr_display(a));
                }
            }
        }
    }
    parts.join(", ")
}

/// Pick a stable thread id: first reference, else In-Reply-To, else
/// Message-ID, else a normalized subject.
fn compute_thread_id(
    references: &[String],
    in_reply_to: &str,
    message_id: &str,
    subject: &str,
) -> String {
    if let Some(first) = references.first() {
        if !first.is_empty() {
            return first.clone();
        }
    }
    if !in_reply_to.is_empty() {
        return in_reply_to.to_string();
    }
    if !message_id.is_empty() {
        return message_id.to_string();
    }
    normalize_subject(subject)
}

/// Strip common reply/forward prefixes ("Re:", "Fwd:", ...) and whitespace so
/// two messages about the same topic normalize to the same thread id.
fn normalize_subject(subject: &str) -> String {
    const PREFIXES: [&str; 7] = ["re:", "fwd:", "fw:", "aw:", "sv:", "vs:", "tr:"];
    let mut s = subject.trim();
    loop {
        let lower = s.to_ascii_lowercase();
        let mut stripped = false;
        for prefix in PREFIXES {
            if lower.starts_with(prefix) {
                s = s[prefix.len()..].trim_start();
                stripped = true;
                break;
            }
        }
        if !stripped {
            break;
        }
    }
    s.to_string()
}
