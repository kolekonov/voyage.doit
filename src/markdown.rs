use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

/// Renders markdown text into styled `ratatui` lines for terminal display.
pub fn render_markdown(input: &str) -> Vec<Line<'static>> {
    let mut out = Vec::new();
    let mut in_code_block = false;

    for raw_line in input.lines() {
        let trimmed = raw_line.trim_start();
        if trimmed.starts_with("```") {
            in_code_block = !in_code_block;
            continue;
        }

        if in_code_block {
            out.push(Line::from(vec![
                Span::styled("  │ ", Style::default().fg(Color::DarkGray)),
                Span::styled(raw_line.to_string(), Style::default().fg(Color::Cyan)),
            ]));
            continue;
        }

        out.push(render_block_line(raw_line));
    }

    out
}

fn render_block_line(raw_line: &str) -> Line<'static> {
    let trimmed = raw_line.trim();
    if trimmed.is_empty() {
        return Line::from("");
    }

    if is_horizontal_rule(trimmed) {
        return Line::from(Span::styled(
            "────────────────────────",
            Style::default().fg(Color::DarkGray),
        ));
    }

    if let Some((level, rest)) = parse_heading(trimmed) {
        let color = match level {
            1 => Color::Yellow,
            2 => Color::Cyan,
            _ => Color::Blue,
        };
        let style = Style::default().fg(color).add_modifier(Modifier::BOLD);
        return Line::from(parse_inline(rest, style));
    }

    if let Some(rest) = trimmed.strip_prefix("> ") {
        let mut spans = vec![Span::styled("│ ", Style::default().fg(Color::DarkGray))];
        let quote_style = Style::default()
            .fg(Color::Gray)
            .add_modifier(Modifier::ITALIC);
        spans.extend(parse_inline(rest, quote_style));
        return Line::from(spans);
    }
    if trimmed == ">" {
        return Line::from(Span::styled("│", Style::default().fg(Color::DarkGray)));
    }

    if let Some(line) = try_render_list_item(raw_line) {
        return line;
    }

    Line::from(parse_inline(raw_line, Style::default()))
}

fn is_horizontal_rule(trimmed: &str) -> bool {
    if trimmed.len() < 3 {
        return false;
    }
    let first = trimmed.chars().next().unwrap_or(' ');
    matches!(first, '-' | '*' | '_') && trimmed.chars().all(|c| c == first || c == ' ')
}

fn parse_heading(trimmed: &str) -> Option<(usize, &str)> {
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if hashes == 0 || hashes > 6 {
        return None;
    }
    let rest = trimmed[hashes..].strip_prefix(' ')?;
    Some((hashes, rest))
}

fn try_render_list_item(raw_line: &str) -> Option<Line<'static>> {
    let indent_spaces = raw_line.bytes().take_while(|&b| b == b' ').count();
    let indent = " ".repeat((indent_spaces / 2) * 2 + 2);
    let trimmed = &raw_line[indent_spaces..];

    // Checkboxes: - [ ] / - [x] / * [ ] / * [x]
    for prefix in ["- [ ] ", "* [ ] "] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            let mut spans = vec![Span::styled(
                format!("{indent}☐ "),
                Style::default().fg(Color::Yellow),
            )];
            spans.extend(parse_inline(rest, Style::default()));
            return Some(Line::from(spans));
        }
    }
    for prefix in ["- [x] ", "- [X] ", "* [x] ", "* [X] "] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            let mut spans = vec![Span::styled(
                format!("{indent}☑ "),
                Style::default().fg(Color::Green),
            )];
            spans.extend(parse_inline(
                rest,
                Style::default()
                    .fg(Color::DarkGray)
                    .add_modifier(Modifier::CROSSED_OUT),
            ));
            return Some(Line::from(spans));
        }
    }

    // Bullet list
    for prefix in ["- ", "* ", "+ "] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            let mut spans = vec![Span::styled(
                format!("{indent}• "),
                Style::default().fg(Color::Cyan),
            )];
            spans.extend(parse_inline(rest, Style::default()));
            return Some(Line::from(spans));
        }
    }

    // Ordered list: digits followed by ". "
    let digits = trimmed.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits > 0 {
        if let Some(rest) = trimmed[digits..].strip_prefix(". ") {
            let number = &trimmed[..digits];
            let mut spans = vec![Span::styled(
                format!("{indent}{number}. "),
                Style::default().fg(Color::Cyan),
            )];
            spans.extend(parse_inline(rest, Style::default()));
            return Some(Line::from(spans));
        }
    }

    None
}

fn parse_inline(text: &str, base: Style) -> Vec<Span<'static>> {
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut plain = String::new();
    let mut pos = 0;

    while pos < text.len() {
        let rest = &text[pos..];

        // Inline code: `...`
        if let Some(after) = rest.strip_prefix('`') {
            if let Some(end) = after.find('`') {
                if end > 0 {
                    flush_plain(&mut spans, &mut plain, base);
                    spans.push(Span::styled(after[..end].to_string(), base.fg(Color::Cyan)));
                    pos += 1 + end + 1;
                    continue;
                }
            }
        }

        // Bold: **...** or __...__
        if let Some((content, total_len)) =
            try_delimited(rest, "**").or_else(|| try_delimited(rest, "__"))
        {
            flush_plain(&mut spans, &mut plain, base);
            spans.extend(parse_inline(content, base.add_modifier(Modifier::BOLD)));
            pos += total_len;
            continue;
        }

        // Strikethrough: ~~...~~
        if let Some((content, total_len)) = try_delimited(rest, "~~") {
            flush_plain(&mut spans, &mut plain, base);
            spans.extend(parse_inline(
                content,
                base.add_modifier(Modifier::CROSSED_OUT),
            ));
            pos += total_len;
            continue;
        }

        // Italic: *...* or _..._
        if let Some((content, total_len)) =
            try_delimited(rest, "*").or_else(|| try_delimited(rest, "_"))
        {
            flush_plain(&mut spans, &mut plain, base);
            spans.extend(parse_inline(content, base.add_modifier(Modifier::ITALIC)));
            pos += total_len;
            continue;
        }

        // Link: [label](url)
        if let Some((label, url, total_len)) = try_link(rest) {
            flush_plain(&mut spans, &mut plain, base);
            spans.push(Span::styled(
                label.to_string(),
                base.fg(Color::Blue).add_modifier(Modifier::UNDERLINED),
            ));
            spans.push(Span::styled(
                format!(" ({url})"),
                Style::default().fg(Color::DarkGray),
            ));
            pos += total_len;
            continue;
        }

        let ch = rest.chars().next().expect("non-empty rest");
        plain.push(ch);
        pos += ch.len_utf8();
    }

    flush_plain(&mut spans, &mut plain, base);
    if spans.is_empty() {
        spans.push(Span::styled(String::new(), base));
    }
    spans
}

fn flush_plain(spans: &mut Vec<Span<'static>>, plain: &mut String, style: Style) {
    if !plain.is_empty() {
        spans.push(Span::styled(std::mem::take(plain), style));
    }
}

fn try_delimited<'a>(rest: &'a str, delim: &str) -> Option<(&'a str, usize)> {
    let after = rest.strip_prefix(delim)?;
    if after.starts_with(char::is_whitespace) {
        return None;
    }
    let end = after.find(delim)?;
    if end == 0 {
        return None;
    }
    let content = &after[..end];
    if content.ends_with(char::is_whitespace) {
        return None;
    }
    Some((content, delim.len() + end + delim.len()))
}

fn try_link(rest: &str) -> Option<(&str, &str, usize)> {
    let after_open = rest.strip_prefix('[')?;
    let close_bracket = after_open.find(']')?;
    let label = &after_open[..close_bracket];
    let after_label = &after_open[close_bracket + 1..];
    let after_paren = after_label.strip_prefix('(')?;
    let close_paren = after_paren.find(')')?;
    let url = &after_paren[..close_paren];
    let total_len = 1 + close_bracket + 1 + 1 + close_paren + 1;
    Some((label, url, total_len))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line_text(line: &Line<'_>) -> String {
        line.spans.iter().map(|s| s.content.as_ref()).collect()
    }

    #[test]
    fn renders_headings_with_bold_and_accent_colors() {
        let lines = render_markdown("# Заголовок 1\n## Заголовок 2\n### Заголовок 3");
        assert_eq!(lines.len(), 3);
        assert_eq!(line_text(&lines[0]), "Заголовок 1");
        assert!(lines[0].spans[0]
            .style
            .add_modifier
            .contains(Modifier::BOLD));
        assert_eq!(lines[0].spans[0].style.fg, Some(Color::Yellow));

        assert_eq!(line_text(&lines[1]), "Заголовок 2");
        assert_eq!(lines[1].spans[0].style.fg, Some(Color::Cyan));

        assert_eq!(line_text(&lines[2]), "Заголовок 3");
        assert_eq!(lines[2].spans[0].style.fg, Some(Color::Blue));
    }

    #[test]
    fn renders_lists_and_checkboxes() {
        let lines = render_markdown("- пункт\n- [ ] сделать\n- [x] готово\n1. первый");
        assert_eq!(lines.len(), 4);
        assert_eq!(line_text(&lines[0]), "  • пункт");
        assert_eq!(line_text(&lines[1]), "  ☐ сделать");
        assert_eq!(line_text(&lines[2]), "  ☑ готово");
        assert_eq!(line_text(&lines[3]), "  1. первый");
    }

    #[test]
    fn code_blocks_do_not_parse_inline_markdown() {
        let lines = render_markdown("```rust\nlet x = \"**not bold**\";\n```");
        assert_eq!(lines.len(), 1);
        assert_eq!(line_text(&lines[0]), "  │ let x = \"**not bold**\";");
        assert_eq!(lines[0].spans[1].style.fg, Some(Color::Cyan));
    }

    #[test]
    fn inline_styles_and_unclosed_markers_cyrillic_safe() {
        let lines = render_markdown(
            "Привет **жирный** *курсив* `код` [ссылка](https://example.com) *незакрыт",
        );
        assert_eq!(lines.len(), 1);
        let spans = &lines[0].spans;
        assert!(spans
            .iter()
            .any(|s| s.content == "жирный" && s.style.add_modifier.contains(Modifier::BOLD)));
        assert!(spans
            .iter()
            .any(|s| s.content == "курсив" && s.style.add_modifier.contains(Modifier::ITALIC)));
        assert!(spans
            .iter()
            .any(|s| s.content == "код" && s.style.fg == Some(Color::Cyan)));
        assert!(spans
            .iter()
            .any(|s| s.content == "ссылка" && s.style.add_modifier.contains(Modifier::UNDERLINED)));
        assert!(line_text(&lines[0]).ends_with("*незакрыт"));
    }

    #[test]
    fn renders_blockquote_and_horizontal_rule() {
        let lines = render_markdown("> цитата **важная**\n---");
        assert_eq!(lines.len(), 2);
        assert!(line_text(&lines[0]).starts_with("│ "));
        assert!(line_text(&lines[1]).contains("────────"));
    }
}
