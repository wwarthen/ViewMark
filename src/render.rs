//! Markdown to HTML conversion using comrak with GitHub Flavored Markdown settings.

use comrak::{Options, markdown_to_html};

/// Build comrak options that mirror github.com's markdown pipeline as closely as possible.
fn gfm_options() -> Options<'static> {
    let mut o = Options::default();

    // GFM extensions (the same set cmark-gfm enables on github.com).
    o.extension.strikethrough = true;
    o.extension.table = true;
    o.extension.autolink = true;
    o.extension.tasklist = true;
    o.extension.footnotes = true;

    // GitHub additions on top of cmark-gfm.
    o.extension.alerts = true; // > [!NOTE] etc.
    o.extension.math_dollars = true; // $inline$ and $$display$$
    o.extension.math_code = true; // $`inline`$ and ```math blocks
    o.extension.shortcodes = true; // :emoji: shortcodes
    o.extension.header_id_prefix = Some(String::new()); // heading anchors
    o.extension.front_matter_delimiter = Some("---".to_owned()); // YAML front matter is hidden

    // GitHub keeps (sanitized) raw HTML such as <details>, <kbd>, <img>, <picture>.
    o.render.r#unsafe = true;
    o.render.tasklist_classes = true;
    o.render.github_pre_lang = false; // emit <code class="language-x"> for the highlighter
    o.render.gfm_quirks = true;
    o
}

pub fn markdown(source: &str) -> String {
    tag_filter(&markdown_to_html(source, &gfm_options()))
}

/// Tags that are neutralised by escaping their opening `<`. This is the GFM "tagfilter"
/// list plus tags that could load active content or navigate the viewer. GitHub's own
/// sanitizer strips these too, so they never appear in rendered content on github.com.
const FILTERED_TAGS: &[&str] = &[
    "title", "textarea", "style", "xmp", "iframe", "noembed", "noframes", "script", "plaintext",
    "meta", "base", "link", "object", "embed", "frame", "frameset", "applet", "form",
];

/// Of the filtered tags, those whose content is removed along with the tag (like GitHub's
/// sanitizer, which drops scripts and styles entirely rather than showing their source).
const DROP_CONTENT: &[&str] =
    &["script", "style", "title", "iframe", "noembed", "noframes", "object", "applet", "frameset"];

/// Finds `needle` (ASCII, lowercase) in `hay` from `from`, ignoring ASCII case.
fn find_ci(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    (from..=hay.len().saturating_sub(needle.len()))
        .find(|&p| hay[p..p + needle.len()].eq_ignore_ascii_case(needle))
}

/// Removes the filtered tags from rendered HTML. Raw HTML reaches the output verbatim, while
/// text and code are already escaped, so any `<tag` here is real markup.
fn tag_filter(html: &str) -> String {
    let bytes = html.as_bytes();
    let mut out = String::with_capacity(html.len());
    let mut last = 0;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        let closing = bytes.get(i + 1) == Some(&b'/');
        let start = if closing { i + 2 } else { i + 1 };
        let name_end = bytes[start..]
            .iter()
            .position(|b| !b.is_ascii_alphanumeric())
            .map_or(bytes.len(), |p| start + p);
        let terminated = matches!(
            bytes.get(name_end),
            None | Some(b'>' | b'/' | b' ' | b'\t' | b'\n' | b'\r' | b'\x0c')
        );
        let name = html[start..name_end].to_ascii_lowercase();
        if name_end == start || !terminated || !FILTERED_TAGS.contains(&name.as_str()) {
            i += 1;
            continue;
        }
        out.push_str(&html[last..i]);
        let Some(tag_end) = bytes[name_end..].iter().position(|&b| b == b'>').map(|p| name_end + p + 1)
        else {
            // Unterminated tag: neutralise it and keep the rest as text.
            out.push_str("&lt;");
            last = i + 1;
            i += 1;
            continue;
        };
        let mut end = tag_end;
        let self_closing = bytes[tag_end - 2] == b'/';
        if !closing && !self_closing && DROP_CONTENT.contains(&name.as_str()) {
            let close = format!("</{name}");
            if let Some(p) = find_ci(bytes, close.as_bytes(), tag_end) {
                end = bytes[p..].iter().position(|&b| b == b'>').map_or(bytes.len(), |q| p + q + 1);
            }
        }
        last = end;
        i = end;
    }
    out.push_str(&html[last..]);
    out
}

/// Decode file bytes as text: UTF-8 (with or without BOM) or UTF-16 with BOM.
pub fn decode(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    let utf16 = |rest: &[u8], le: bool| {
        let units: Vec<u16> = rest
            .as_chunks::<2>().0.iter()
            .map(|c| if le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) })
            .collect();
        String::from_utf16_lossy(&units)
    };
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return utf16(rest, true);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return utf16(rest, false);
    }
    String::from_utf8_lossy(bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_gfm_features() {
        let html = markdown(
            "# Title\n\n- [x] done\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n~~gone~~ https://example.com :smile:\n\n> [!NOTE]\n> hi\n\n$x^2$\n\nText[^1]\n\n[^1]: note\n",
        );
        assert!(html.contains("id=\"title\""));
        assert!(html.contains("task-list-item"));
        assert!(html.contains("<table>"));
        assert!(html.contains("<del>gone</del>"));
        assert!(html.contains("href=\"https://example.com\""));
        assert!(html.contains("😄"));
        assert!(html.contains("markdown-alert-note"));
        assert!(html.contains("data-math-style=\"inline\""));
        assert!(html.contains("footnotes"));
    }

    #[test]
    fn filters_dangerous_tags() {
        let html = markdown(
            "<script>alert(1)</script>\n\n<details><summary>x</summary>y</details>\n\n\
             <STYLE>p{}</STYLE>\n\n<form action=x>kept</form>\n\n`<script>` in code\n",
        );
        assert!(!html.to_lowercase().contains("<script") && !html.contains("alert(1)"));
        assert!(!html.contains("p{}") && !html.to_lowercase().contains("<style"));
        assert!(!html.contains("<form") && html.contains("kept"));
        assert!(html.contains("<details>"));
        assert!(html.contains("<code>&lt;script&gt;</code>"));
    }

    #[test]
    fn decodes_boms() {
        assert_eq!(decode(b"\xEF\xBB\xBFhi"), "hi");
        assert_eq!(decode(b"\xFF\xFEh\0i\0"), "hi");
    }
}
