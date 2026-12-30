use egui::RichText;
use egui::Ui;

use crate::ui::theme;

/// Render an HTML email body into the egui UI as rich text, so mail reads
/// like a letter on paper.
///
/// This is a small, hand-rolled, fault-tolerant tokenizer — no new deps. It
/// covers the cases real mail actually uses: paragraphs, line breaks, bold /
/// italic, links, lists, headings, blockquotes and preformatted text. Unknown
/// tags are ignored and text content is always preserved, so malformed HTML
/// never panics.
pub fn render(ui: &mut Ui, html: &str, palette: &theme::Palette) {
    let tokens = tokenize(html);
    let mut state = RenderState {
        palette: Some(*palette),
        ..Default::default()
    };
    state.run(ui, &tokens);
}

// ---------------------------------------------------------------------------
// Tokenizer
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Text(String),
    /// An opening tag. `href` is `Some` only for `<a>` links.
    Open(Tag, Option<String>),
    Close(Tag),
    /// A void / self-closing tag such as `<br>` or `<img />`.
    Void(Tag),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tag {
    P,
    Br,
    Bold,
    Italic,
    Link,
    Ul,
    Ol,
    Li,
    H(u8),
    Blockquote,
    Pre,
    Code,
    Div,
    Span,
    Other,
}

impl Tag {
    fn from_name(name: &str) -> Tag {
        match name {
            "p" => Tag::P,
            "br" => Tag::Br,
            "b" | "strong" => Tag::Bold,
            "i" | "em" => Tag::Italic,
            "a" => Tag::Link,
            "ul" => Tag::Ul,
            "ol" => Tag::Ol,
            "li" => Tag::Li,
            "h1" => Tag::H(1),
            "h2" => Tag::H(2),
            "h3" => Tag::H(3),
            "h4" => Tag::H(4),
            "h5" => Tag::H(5),
            "h6" => Tag::H(6),
            "blockquote" => Tag::Blockquote,
            "pre" => Tag::Pre,
            "code" => Tag::Code,
            "div" => Tag::Div,
            "span" => Tag::Span,
            _ => Tag::Other,
        }
    }

    fn is_void(&self) -> bool {
        matches!(self, Tag::Br)
    }
}

/// Tokenize the whole document. Never panics: a stray `<` or unterminated tag
/// degrades to literal text.
fn tokenize(html: &str) -> Vec<Token> {
    let filtered = strip_nonprose(html);
    let html = filtered.as_str();
    let mut tokens = Vec::new();
    let bytes = html.as_bytes();
    let mut i = 0usize;
    let mut text_start = 0usize;

    while i < bytes.len() {
        if bytes[i] == b'<' {
            flush_text(&mut tokens, html, text_start, i);
            match html[i..].find('>') {
                None => {
                    // Unterminated tag: treat the rest as literal text.
                    flush_text(&mut tokens, html, text_start, html.len());
                    return tokens;
                }
                Some(offset) => {
                    let tag_src = &html[i..i + offset + 1];
                    if let Some(tok) = parse_tag(tag_src) {
                        tokens.push(tok);
                    }
                    i += offset + 1;
                    text_start = i;
                    continue;
                }
            }
        }
        i += 1;
    }

    flush_text(&mut tokens, html, text_start, html.len());
    tokens
}

fn strip_nonprose(html: &str) -> String {
    let mut output = String::with_capacity(html.len());
    let mut cursor = 0usize;
    let mut skipping: Option<String> = None;

    while cursor < html.len() {
        if let Some(tag) = skipping.take() {
            let closing = format!("</{tag}");
            let lowercase = html[cursor..].to_ascii_lowercase();
            let Some(relative) = lowercase.find(&closing) else {
                break;
            };
            let close_start = cursor + relative;
            let Some(close_end) = html[close_start..].find('>') else {
                break;
            };
            cursor = close_start + close_end + 1;
            continue;
        }

        let Some(relative) = html[cursor..].find('<') else {
            output.push_str(&html[cursor..]);
            break;
        };
        let tag_start = cursor + relative;
        output.push_str(&html[cursor..tag_start]);
        let Some(tag_end_relative) = html[tag_start..].find('>') else {
            output.push_str(&html[tag_start..]);
            break;
        };
        let tag_end = tag_start + tag_end_relative + 1;
        let source = &html[tag_start..tag_end];
        if let Some((name, closing, self_closing)) = raw_tag_info(source) {
            if !closing && !self_closing && matches!(name.as_str(), "script" | "style") {
                skipping = Some(name);
            } else {
                output.push_str(source);
            }
        } else {
            output.push_str(source);
        }
        cursor = tag_end;
    }
    output
}

fn raw_tag_info(source: &str) -> Option<(String, bool, bool)> {
    let inner = source.strip_prefix('<')?.strip_suffix('>')?.trim();
    let closing = inner.starts_with('/');
    let inner = inner.strip_prefix('/').unwrap_or(inner).trim();
    let self_closing = inner.ends_with('/');
    let name = inner
        .chars()
        .take_while(|ch| ch.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase();
    (!name.is_empty()).then_some((name, closing, self_closing))
}

fn flush_text(tokens: &mut Vec<Token>, html: &str, start: usize, end: usize) {
    if start < end {
        let raw = &html[start..end];
        let unescaped = unescape_html(raw);
        if !unescaped.is_empty() {
            tokens.push(Token::Text(unescaped));
        }
    }
}

/// Parse a single `<...>` source slice into a token, or `None` if it is not a
/// well-formed tag (e.g. a stray `<` in text, a comment, or a doctype).
fn parse_tag(src: &str) -> Option<Token> {
    let inner = src.strip_prefix('<')?.strip_suffix('>')?;
    let inner = inner.trim();
    if inner.is_empty() {
        return None;
    }

    // Closing tag: </name>
    if let Some(rest) = inner.strip_prefix('/') {
        let name = rest.trim();
        let name = name.split_whitespace().next().unwrap_or("");
        return Some(Token::Close(Tag::from_name(name)));
    }

    // Opening tag, possibly self-closing: <name ...> or <name ... />
    let name = inner
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if name.is_empty() {
        return None;
    }
    // Skip comments / doctype / processing instructions.
    if name.starts_with('!') || name.starts_with('?') {
        return None;
    }

    let tag = Tag::from_name(&name);
    let self_closing = inner.ends_with('/');

    // Extract href for links.
    let href = if tag == Tag::Link {
        extract_href(inner)
    } else {
        None
    };

    if self_closing || tag.is_void() {
        Some(Token::Void(tag))
    } else {
        Some(Token::Open(tag, href))
    }
}

/// Pull the `href="..."` / `href='...'` value out of an `<a ...>` tag body.
fn extract_href(tag_inner: &str) -> Option<String> {
    let lower = tag_inner.to_ascii_lowercase();
    let idx = lower.find("href")?;
    let after = &tag_inner[idx + 4..];
    let after = after.trim_start();
    if !after.starts_with('=') {
        return None;
    }
    let after = after[1..].trim_start();
    let mut chars = after.chars();
    let quote = chars.next()?;
    if quote != '"' && quote != '\'' {
        // Unquoted href: read until whitespace or '>'.
        let mut val = String::new();
        for c in chars {
            if c.is_whitespace() || c == '>' {
                break;
            }
            val.push(c);
        }
        return if val.is_empty() { None } else { Some(val) };
    }
    let mut val = String::new();
    for c in chars {
        if c == quote {
            break;
        }
        val.push(c);
    }
    if val.is_empty() {
        None
    } else {
        Some(val)
    }
}

// ---------------------------------------------------------------------------
// Renderer
// ---------------------------------------------------------------------------

/// One inline run of text with a fixed style, used to build a paragraph that
/// flows and wraps like prose while keeping bold / italic / link spans.
#[derive(Clone, Debug)]
struct Span {
    text: String,
    bold: bool,
    italic: bool,
    mono: bool,
    link: Option<String>,
    size: Option<f32>,
    muted: bool,
}

impl Span {
    fn style_key(&self) -> (bool, bool, bool, Option<f32>, bool) {
        (self.bold, self.italic, self.mono, self.size, self.muted)
    }
}

#[derive(Default)]
struct RenderState {
    palette: Option<theme::Palette>,
    // inline spans accumulated for the current paragraph / block
    spans: Vec<Span>,
    // current inline style
    bold: bool,
    italic: bool,
    mono: bool,
    link: Option<String>,
    // block state
    in_pre: bool,
    quote_depth: u32,
    list_stack: Vec<bool>, // true = ordered
    list_counters: Vec<u32>,
    paragraph_open: bool,
    heading_size: Option<f32>,
}

impl RenderState {
    fn run(&mut self, ui: &mut Ui, tokens: &[Token]) {
        for tok in tokens {
            match tok {
                Token::Text(t) => self.push_text(t),
                Token::Open(tag, href) => self.open_tag(ui, *tag, href.clone()),
                Token::Close(tag) => self.close_tag(ui, *tag),
                Token::Void(tag) => {
                    if tag.is_void() {
                        self.flush(ui);
                        ui.add_space(4.0);
                    }
                }
            }
        }
        self.flush(ui);
        if self.paragraph_open {
            ui.add_space(6.0);
        }
    }

    /// Append text to the current paragraph, merging into the previous span
    /// when the style matches so a run of same-styled text stays one widget.
    fn push_text(&mut self, t: &str) {
        let collapsed = if self.in_pre {
            t.to_string()
        } else {
            collapse_whitespace(t)
        };
        if collapsed.is_empty() {
            return;
        }

        let span = Span {
            text: collapsed,
            bold: self.bold,
            italic: self.italic,
            mono: self.mono || self.quote_depth > 0,
            link: self.link.clone(),
            size: self.heading_size,
            muted: self.quote_depth > 0,
        };

        // Merge with the previous span when the visual style is identical and
        // neither side is a link (links must stay separate clickable units).
        let merge = self
            .spans
            .last()
            .map(|last| {
                last.style_key() == span.style_key() && last.link.is_none() && span.link.is_none()
            })
            .unwrap_or(false);
        if merge {
            if let Some(last) = self.spans.last_mut() {
                last.text.push_str(&span.text);
            }
        } else {
            self.spans.push(span);
        }
    }

    fn open_tag(&mut self, ui: &mut Ui, tag: Tag, href: Option<String>) {
        match tag {
            Tag::P | Tag::Div => {
                self.flush(ui);
                if self.paragraph_open {
                    ui.add_space(10.0);
                }
                self.paragraph_open = true;
            }
            Tag::Br => {
                self.flush(ui);
                ui.add_space(4.0);
            }
            Tag::Bold => {
                self.bold = true;
            }
            Tag::Italic => {
                self.italic = true;
            }
            Tag::Code => {
                self.mono = true;
            }
            Tag::Pre => {
                self.in_pre = true;
                self.mono = true;
            }
            Tag::Link => {
                self.link = href;
            }
            Tag::Ul => {
                self.flush(ui);
                self.list_stack.push(false);
                self.list_counters.push(0);
                self.paragraph_open = false;
            }
            Tag::Ol => {
                self.flush(ui);
                self.list_stack.push(true);
                self.list_counters.push(0);
                self.paragraph_open = false;
            }
            Tag::Li => {
                self.flush(ui);
                if let Some(&ordered) = self.list_stack.last() {
                    if let Some(c) = self.list_counters.last_mut() {
                        *c += 1;
                    }
                    let n = self.list_counters.last().copied().unwrap_or(1);
                    if ordered {
                        self.push_prefix(&format!("{n}. "));
                    } else {
                        self.push_prefix("• ");
                    }
                } else {
                    self.push_prefix("• ");
                }
            }
            Tag::H(n) => {
                self.flush(ui);
                if self.paragraph_open {
                    ui.add_space(6.0);
                }
                self.heading_size = Some(heading_px(n));
                self.bold = true;
            }
            Tag::Blockquote => {
                self.flush(ui);
                self.quote_depth += 1;
                self.paragraph_open = false;
            }
            Tag::Span => {
                // inline container: no visual change of its own
            }
            Tag::Other => {
                // ignore unknown tags, keep text
            }
        }
    }

    fn close_tag(&mut self, ui: &mut Ui, tag: Tag) {
        match tag {
            Tag::P | Tag::Div => {
                self.flush(ui);
                self.paragraph_open = false;
            }
            Tag::Bold => {
                self.bold = false;
            }
            Tag::Italic => {
                self.italic = false;
            }
            Tag::Code => {
                self.mono = false;
            }
            Tag::Pre => {
                self.in_pre = false;
                self.mono = false;
            }
            Tag::Link => {
                self.link = None;
            }
            Tag::Ul | Tag::Ol => {
                self.flush(ui);
                self.list_stack.pop();
                self.list_counters.pop();
                if self.list_stack.is_empty() {
                    ui.add_space(6.0);
                }
            }
            Tag::Li => {
                self.flush(ui);
                ui.add_space(2.0);
            }
            Tag::H(_) => {
                self.flush(ui);
                self.heading_size = None;
                self.bold = false;
                ui.add_space(6.0);
            }
            Tag::Blockquote => {
                self.flush(ui);
                self.quote_depth = self.quote_depth.saturating_sub(1);
            }
            Tag::Br | Tag::Span | Tag::Other => {}
        }
    }

    /// Prepend a prefix (list bullet / number) to the current paragraph as a
    /// plain, unstyled span so bullets do not inherit heading / link styles.
    fn push_prefix(&mut self, prefix: &str) {
        self.spans.push(Span {
            text: prefix.to_string(),
            bold: false,
            italic: false,
            mono: false,
            link: None,
            size: None,
            muted: false,
        });
    }

    /// Emit the accumulated spans as one wrapped, zero-spacing horizontal run
    /// so a paragraph reads like a line of prose, then clear them.
    fn flush(&mut self, ui: &mut Ui) {
        if self.spans.is_empty() {
            return;
        }
        let spans = std::mem::take(&mut self.spans);
        let palette = self
            .palette
            .unwrap_or_else(|| theme::Palette::for_theme(theme::Theme::Light));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for span in spans {
                let mut rt = RichText::new(span.text).color(if span.muted {
                    palette.muted
                } else {
                    palette.text
                });
                if span.bold {
                    rt = rt.strong();
                }
                if span.italic {
                    rt = rt.italics();
                }
                if span.mono {
                    rt = rt.monospace();
                }
                if let Some(sz) = span.size {
                    rt = rt.size(sz);
                }
                match span.link {
                    Some(href) => {
                        rt = rt.color(palette.accent).underline();
                        let resp = ui.add(egui::Label::new(rt).sense(egui::Sense::click()));
                        if resp.clicked() {
                            open_link(&href);
                        }
                    }
                    None => {
                        ui.label(rt);
                    }
                }
            }
        });
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn heading_px(level: u8) -> f32 {
    match level {
        1 => 22.0,
        2 => 19.0,
        3 => 17.0,
        4 => 15.5,
        5 => 14.0,
        _ => 13.0,
    }
}

/// Collapse runs of whitespace to a single space, preserving a leading space
/// when the input starts with whitespace and a trailing space when it ends
/// with one. This keeps word boundaries intact across inline tag boundaries
/// (`<b>bold</b> normal` must not become `boldnormal`).
fn collapse_whitespace(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 2);
    let mut pending_space = false;
    let mut started = false;
    for c in input.chars() {
        if c.is_whitespace() {
            pending_space = true;
        } else {
            if pending_space {
                out.push(' ');
            }
            pending_space = false;
            started = true;
            out.push(c);
        }
    }
    if pending_space && started {
        out.push(' ');
    }
    // Preserve a leading space if the slice began with whitespace.
    if input.starts_with(char::is_whitespace) && !out.is_empty() && !out.starts_with(' ') {
        out.insert(0, ' ');
    }
    out
}

/// Decode the small set of HTML entities that show up in real mail. Unknown
/// entities are left as-is (never panic).
fn unescape_html(input: &str) -> String {
    if !input.contains('&') {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '&' {
            let mut entity = String::new();
            let mut has_semicolon = false;
            while let Some(&nc) = chars.peek() {
                if nc == ';' {
                    chars.next();
                    has_semicolon = true;
                    break;
                }
                entity.push(nc);
                chars.next();
                // Bound the lookahead so a bare `&` in text does not swallow
                // the rest of the document.
                if entity.len() > 10 {
                    break;
                }
            }
            let decoded = match entity.to_ascii_lowercase().as_str() {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                "mdash" => Some('—'),
                "ndash" => Some('–'),
                "hellip" => Some('…'),
                "rsquo" => Some('\''),
                "lsquo" => Some('\u{2018}'),
                "rdquo" => Some('\u{201d}'),
                "ldquo" => Some('\u{201c}'),
                _ => None,
            };
            match decoded {
                Some(ch) => out.push(ch),
                None => {
                    out.push('&');
                    out.push_str(&entity);
                    if has_semicolon {
                        out.push(';');
                    }
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Open a link in the user's default browser. Best-effort: a failed open is
/// silently ignored so rendering never breaks.
fn open_link(href: &str) {
    let trimmed = href.trim();
    if trimmed.is_empty() {
        return;
    }
    // Only open http(s)/mailto; skip javascript: and other schemes.
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:")
    {
        let _ = open::that(trimmed);
    }
}

#[cfg(test)]
mod tests {
    use super::{tokenize, Token};

    #[test]
    fn scripts_and_styles_are_not_prose_and_links_survive() {
        let tokens = tokenize(
            "<p>before</p><script>alert('no')</script><style>hidden</style><p><a href=\"https://example.test\">after</a></p>",
        );
        let text = tokens
            .iter()
            .filter_map(|token| match token {
                Token::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect::<String>();
        assert!(text.contains("before"));
        assert!(text.contains("after"));
        assert!(!text.contains("alert"));
        assert!(!text.contains("hidden"));
        assert!(tokens.iter().any(|token| matches!(
            token,
            Token::Open(_, Some(href)) if href == "https://example.test"
        )));
    }
}
