//! Recursive semantic text chunker (Chonkie-style boundary hierarchy) and
//! lightweight document text extraction + query snippet generation.

const DEFAULT_MAX_CHUNK_CHARS: usize = 1_600;
const DEFAULT_OVERLAP_CHARS: usize = 200;
pub(crate) const MAX_CHUNKS_PER_DOC: usize = 24;

/// Splits text into overlapping, Unicode-safe semantic chunks using a
/// Chonkie-style boundary hierarchy: paragraphs → lines → sentences → words.
pub(crate) fn chunk_text(text: &str, max_chars: usize, overlap_chars: usize) -> Vec<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let max_chars = max_chars.max(200);
    let overlap_chars = overlap_chars.min(max_chars / 2);

    let mut chunks = Vec::new();
    let total_bytes = trimmed.len();
    let mut start = 0usize;

    while start < total_bytes && chunks.len() < MAX_CHUNKS_PER_DOC {
        let remaining = &trimmed[start..];
        if remaining.chars().count() <= max_chars {
            let piece = remaining.trim();
            if !piece.is_empty() {
                chunks.push(piece.to_owned());
            }
            break;
        }

        let hard_end_rel = char_byte_index(remaining, max_chars);
        let window = &remaining[..hard_end_rel];
        let min_break = hard_end_rel / 2;

        let break_rel = find_best_boundary(window, min_break).unwrap_or(hard_end_rel);
        let piece = remaining[..break_rel].trim();
        if !piece.is_empty() {
            chunks.push(piece.to_owned());
        }

        let next_start = start + break_rel;
        if next_start >= total_bytes {
            break;
        }
        // Step back by `overlap_chars` along a clean UTF-8 boundary.
        let back_chars = overlap_chars;
        let rewind_start = rewind_by_chars(&trimmed[..next_start], back_chars);
        start = if rewind_start <= start {
            next_start
        } else {
            rewind_start
        };
        while start < total_bytes && trimmed[start..].starts_with(char::is_whitespace) {
            let ch = trimmed[start..].chars().next().unwrap();
            start += ch.len_utf8();
        }
    }

    chunks
}

pub(crate) fn chunk_document(text: &str) -> Vec<String> {
    chunk_text(text, DEFAULT_MAX_CHUNK_CHARS, DEFAULT_OVERLAP_CHARS)
}

/// Extracts searchable UTF-8 text from plain text, Markdown, code, CSV, JSON,
/// HTML/XML, or uncompressed PDF text streams. Returns `None` for opaque binary
/// files (which may still be embedded directly with multimodal Gemini Embedding 2).
pub(crate) fn extract_document_text(
    bytes: &[u8],
    content_type: &str,
    filename: &str,
) -> Option<String> {
    let ct = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let ext = filename
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();

    if ct == "application/pdf" || ext == "pdf" {
        return extract_pdf_literal_text(bytes);
    }

    let is_text = ct.starts_with("text/")
        || matches!(
            ct.as_str(),
            "application/json"
                | "application/xml"
                | "application/javascript"
                | "application/typescript"
                | "application/x-yaml"
                | "application/yaml"
                | "application/toml"
                | "application/sql"
        )
        || matches!(
            ext.as_str(),
            "txt"
                | "md"
                | "markdown"
                | "csv"
                | "tsv"
                | "json"
                | "jsonl"
                | "yaml"
                | "yml"
                | "toml"
                | "xml"
                | "html"
                | "htm"
                | "rs"
                | "ts"
                | "tsx"
                | "js"
                | "jsx"
                | "py"
                | "go"
                | "swift"
                | "kt"
                | "java"
                | "c"
                | "cpp"
                | "h"
                | "sh"
                | "sql"
                | "css"
                | "log"
                | "ini"
                | "env"
        );

    if !is_text {
        return None;
    }

    // Reject files containing NUL bytes so mislabeled binaries aren't indexed as garbage.
    if bytes.iter().take(4096).any(|&b| b == 0) {
        return None;
    }

    let raw = String::from_utf8_lossy(bytes);
    let cleaned = if ct == "text/html" || ext == "html" || ext == "htm" {
        strip_html_tags(&raw)
    } else {
        raw.into_owned()
    };
    let normalized = collapse_whitespace(&cleaned);
    (!normalized.is_empty()).then_some(normalized)
}

/// Builds a concise, human-readable snippet centered around the first matching
/// query term (plain text — clients highlight terms safely without raw HTML).
pub(crate) fn build_snippet(text: &str, query: &str, max_chars: usize) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let max_chars = max_chars.max(40);
    if trimmed.chars().count() <= max_chars {
        return Some(trimmed.to_owned());
    }

    let lower_text = trimmed.to_ascii_lowercase();
    let terms: Vec<String> = query
        .split_whitespace()
        .map(|w| w.trim_matches('"').to_ascii_lowercase())
        .filter(|w| w.len() >= 2)
        .collect();

    let hit_byte = terms
        .iter()
        .filter_map(|t| lower_text.find(t.as_str()))
        .min()
        .unwrap_or(0);

    // Map byte offset safely back to the original string.
    let anchor_byte = floor_char_boundary(trimmed, hit_byte.min(trimmed.len()));
    let lead_chars = max_chars / 3;
    let start = rewind_by_chars(&trimmed[..anchor_byte], lead_chars);
    let slice = &trimmed[start..];
    let end_rel = char_byte_index(slice, max_chars);
    let mut snippet = slice[..end_rel].trim().to_owned();
    if start > 0 {
        snippet.insert(0, '…');
    }
    if start + end_rel < trimmed.len() {
        snippet.push('…');
    }
    Some(snippet)
}

fn find_best_boundary(window: &str, min_break: usize) -> Option<usize> {
    if let Some(pos) = window.rfind("\n\n")
        && pos >= min_break
    {
        return Some(pos + 2);
    }
    if let Some(pos) = window.rfind('\n')
        && pos >= min_break
    {
        return Some(pos + 1);
    }
    for sep in [". ", "! ", "? "] {
        if let Some(pos) = window.rfind(sep)
            && pos >= min_break
        {
            return Some(pos + sep.len());
        }
    }
    if let Some(pos) = window.rfind(char::is_whitespace)
        && pos >= min_break
    {
        return Some(pos + 1);
    }
    None
}

fn char_byte_index(s: &str, max_chars: usize) -> usize {
    s.char_indices()
        .nth(max_chars)
        .map(|(idx, _)| idx)
        .unwrap_or(s.len())
}

fn rewind_by_chars(prefix: &str, count: usize) -> usize {
    if count == 0 || prefix.is_empty() {
        return prefix.len();
    }
    prefix
        .char_indices()
        .rev()
        .nth(count.saturating_sub(1))
        .map(|(idx, _)| idx)
        .unwrap_or(0)
}

fn floor_char_boundary(s: &str, mut index: usize) -> usize {
    if index >= s.len() {
        return s.len();
    }
    while index > 0 && !s.is_char_boundary(index) {
        index -= 1;
    }
    index
}

fn strip_html_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => {
                in_tag = true;
                out.push(' ');
            }
            '>' => in_tag = false,
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    out
}

fn collapse_whitespace(input: &str) -> String {
    let mut out = String::with_capacity(input.len().min(65_536));
    let mut prev_newline = false;
    let mut prev_space = false;
    for ch in input.chars() {
        if ch == '\n' || ch == '\r' {
            if !prev_newline && !out.is_empty() {
                out.push('\n');
                prev_newline = true;
                prev_space = false;
            }
        } else if ch.is_whitespace() {
            if !prev_space && !prev_newline && !out.is_empty() {
                out.push(' ');
                prev_space = true;
            }
        } else if !ch.is_control() {
            out.push(ch);
            prev_newline = false;
            prev_space = false;
        }
    }
    out.trim().to_owned()
}

/// Lightweight best-effort extractor for uncompressed PDF literal strings inside
/// `BT ... ET` text blocks. Compressed/scanned PDFs still get embedded natively
/// via Gemini Embedding 2's multimodal PDF support.
fn extract_pdf_literal_text(bytes: &[u8]) -> Option<String> {
    if !bytes.starts_with(b"%PDF-") {
        return None;
    }
    let mut parts = Vec::new();
    let mut i = 0usize;
    let len = bytes.len();
    while i < len && parts.len() < 4_000 {
        if bytes[i] == b'(' {
            i += 1;
            let mut depth = 1usize;
            let mut buf = Vec::new();
            while i < len && depth > 0 {
                let b = bytes[i];
                if b == b'\\' && i + 1 < len {
                    i += 1;
                    match bytes[i] {
                        b'n' => buf.push(b'\n'),
                        b'r' => buf.push(b'\r'),
                        b't' => buf.push(b'\t'),
                        other => buf.push(other),
                    }
                } else if b == b'(' {
                    depth += 1;
                    buf.push(b);
                } else if b == b')' {
                    depth -= 1;
                    if depth > 0 {
                        buf.push(b);
                    }
                } else {
                    buf.push(b);
                }
                i += 1;
            }
            if let Ok(s) = std::str::from_utf8(&buf) {
                let clean: String = s
                    .chars()
                    .filter(|c| !c.is_control() || c.is_whitespace())
                    .collect();
                let trimmed = clean.trim();
                if trimmed.len() >= 2
                    && trimmed.chars().any(|c| c.is_alphanumeric())
                    && !trimmed.starts_with("D:20")
                {
                    parts.push(trimmed.to_owned());
                }
            }
        } else {
            i += 1;
        }
    }
    let joined = collapse_whitespace(&parts.join(" "));
    (joined.len() >= 8).then_some(joined)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunks_preserve_paragraphs_and_overlap() {
        let para = "This is a clear sentence about searching documents cleanly. ".repeat(12);
        let text = format!("{para}\n\n{para}\n\n{para}");
        let chunks = chunk_text(&text, 600, 100);
        assert!(chunks.len() >= 3);
        for chunk in &chunks {
            assert!(chunk.chars().count() <= 600);
        }
    }

    #[test]
    fn extracts_markdown_and_rejects_binary() {
        let md =
            extract_document_text(b"# Roadmap\n\nShip hybrid search.", "text/markdown", "a.md");
        assert_eq!(md.as_deref(), Some("# Roadmap\nShip hybrid search."));
        assert!(extract_document_text(b"\x00\x01\x02bin", "text/plain", "a.txt").is_none());
    }

    #[test]
    fn snippet_centers_around_matching_term() {
        let text = format!(
            "{} red car parked outside {}",
            "filler ".repeat(40),
            "trailing ".repeat(40)
        );
        let snippet = build_snippet(&text, "red car", 80).unwrap();
        assert!(snippet.contains("red car"));
        assert!(snippet.starts_with('…'));
        assert!(snippet.ends_with('…'));
    }
}
