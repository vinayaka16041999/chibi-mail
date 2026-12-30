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

pub fn attachment_bytes(body: &mail_parser::PartType<'_>) -> Vec<u8> {
    match body {
        mail_parser::PartType::Text(text) => text.as_bytes().to_vec(),
        mail_parser::PartType::Html(html) => html.as_bytes().to_vec(),
        mail_parser::PartType::Binary(bytes) | mail_parser::PartType::InlineBinary(bytes) => {
            bytes.to_vec()
        }
        _ => Vec::new(),
    }
}

/// Parse the date formats emitted by common mail servers into Unix seconds.
/// Invalid and missing dates return `None`; this function never substitutes the
/// current time.
pub fn parse_mail_date_ts(value: &str) -> Option<i64> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }

    if let Ok(date) = chrono::DateTime::parse_from_rfc2822(value) {
        return Some(date.timestamp());
    }
    if let Ok(date) = chrono::DateTime::parse_from_rfc3339(value) {
        return Some(date.timestamp());
    }

    for format in [
        "%a, %d %b %Y %H:%M:%S %z",
        "%d %b %Y %H:%M:%S %z",
        "%Y-%m-%d %H:%M:%S %z",
        "%Y-%m-%dT%H:%M:%S%.f%:z",
        "%Y-%m-%d %H:%M:%S%.f%:z",
    ] {
        if let Ok(date) = chrono::DateTime::parse_from_str(value, format) {
            return Some(date.timestamp());
        }
    }

    if let Some(date) = mail_parser::DateTime::parse_rfc822(value) {
        if date.is_valid() {
            return Some(date.to_timestamp());
        }
    }
    if let Some(date) = mail_parser::DateTime::parse_rfc3339(value) {
        if date.is_valid() {
            return Some(date.to_timestamp());
        }
    }

    for format in [
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%d %H:%M:%S",
    ] {
        if let Ok(date) = chrono::NaiveDateTime::parse_from_str(value, format) {
            return Some(date.and_utc().timestamp());
        }
    }
    None
}

/// Build a bounded, whitespace-normalized preview from a parsed message body.
pub fn snippet(body_text: &str, body_html: &str) -> String {
    snippet_with_limit(body_text, body_html, 240)
}

pub fn snippet_with_limit(body_text: &str, body_html: &str, limit: usize) -> String {
    let source = if body_text.trim().is_empty() {
        html_to_text(body_html)
    } else {
        body_text.to_string()
    };
    let normalized = source.split_whitespace().collect::<Vec<_>>().join(" ");
    if normalized.chars().count() <= limit {
        return normalized;
    }
    let mut preview = normalized
        .chars()
        .take(limit.saturating_sub(1))
        .collect::<String>();
    preview.push('…');
    preview
}

pub fn parsed_snippet(parsed: &ParsedMail) -> String {
    snippet(&parsed.body_text, &parsed.body_html)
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
        let data = attachment_bytes(&part.body);
        let size = data.len() as u64;
        attachments.push(Attachment {
            part_id: pos.to_string(),
            filename,
            mime,
            size,
            data: if data.is_empty() { None } else { Some(data) },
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
        "p" | "div" | "li" | "ul" | "ol" | "dl" | "dt" | "dd" | "table" | "thead" | "tbody"
        | "tr" | "td" | "th" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "blockquote" | "pre"
        | "section" | "article" | "header" | "footer" | "nav" | "aside" | "main" | "form"
        | "fieldset"
            if is_end =>
        {
            out.push('\n')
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
    for ec in chars.by_ref() {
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

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn parses_mime_body_and_attachment_bytes() {
        let raw = b"From: Alice <alice@example.test>\r\n\
To: Bob <bob@example.test>\r\n\
Subject: MIME flow\r\n\
Date: Sun, 27 Dec 2026 07:00:00 +0000\r\n\
Message-ID: <mime@example.test>\r\n\
MIME-Version: 1.0\r\n\
Content-Type: multipart/mixed; boundary=\"bound\"\r\n\r\n\
--bound\r\n\
Content-Type: text/plain; charset=utf-8\r\n\r\n\
Hello MIME\r\n\
--bound\r\n\
Content-Type: application/octet-stream\r\n\
Content-Disposition: attachment; filename=\"hello.bin\"\r\n\
Content-Transfer-Encoding: base64\r\n\r\n\
AAEC/w==\r\n\
--bound--\r\n";
        let parsed = parse(raw).unwrap();
        assert_eq!(parsed.subject, "MIME flow");
        assert!(parsed.body_text.contains("Hello MIME"));
        assert_eq!(parsed.attachments.len(), 1);
        assert_eq!(parsed.attachments[0].filename, "hello.bin");
        assert_eq!(
            parsed.attachments[0].data.as_deref(),
            Some(&[0, 1, 2, 255][..])
        );
    }

    #[test]
    fn sanitizes_html_and_extracts_text() {
        let raw = b"From: alice@example.test\r\n\
To: bob@example.test\r\n\
Subject: HTML\r\n\
Content-Type: text/html; charset=utf-8\r\n\r\n\
<script>alert(1)</script><b>Hello</b><style>body{}</style>";
        let parsed = parse(raw).unwrap();
        assert!(!parsed.body_html.contains("script"));
        assert!(parsed.body_html.contains("<b>Hello</b>"));
        assert!(super::html_to_text(&parsed.body_html).contains("Hello"));
    }
}
