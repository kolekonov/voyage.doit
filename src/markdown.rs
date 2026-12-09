use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

/// Renders markdown text into styled `ratatui` lines for terminal display.
pub fn render_markdown(input: &str) -> Vec<Line<'static>> {
    let raw_lines: Vec<&str> = input.lines().collect();
    let mut out = Vec::new();
    let mut in_code_block = false;
    let mut i = 0;

    while i < raw_lines.len() {
        let raw_line = raw_lines[i];
        let trimmed = raw_line.trim_start();

        if trimmed.starts_with("```") {
            in_code_block = !in_code_block;
            i += 1;
            continue;
        }

        if in_code_block {
            out.push(Line::from(vec![
                Span::styled("  │ ", Style::default().fg(Color::DarkGray)),
                Span::styled(raw_line.to_string(), Style::default().fg(Color::Cyan)),
            ]));
            i += 1;
            continue;
        }

        // Setext headings: underline with === (H1) or --- (H2)
        if let Some(next_line) = raw_lines.get(i + 1) {
            if let Some(level) = setext_heading_level(raw_line, next_line) {
                let color = if level == 1 {
                    Color::Yellow
                } else {
                    Color::Cyan
                };
                let style = Style::default().fg(color).add_modifier(Modifier::BOLD);
                out.push(Line::from(parse_inline(raw_line.trim(), style)));
                i += 2;
                continue;
            }
        }

        out.push(render_block_line(raw_line));
        i += 1;
    }

    out
}

fn setext_heading_level(line: &str, underline: &str) -> Option<usize> {
    let t = line.trim();
    if t.is_empty()
        || t.starts_with('#')
        || t.starts_with('>')
        || t.starts_with('|')
        || is_horizontal_rule(t)
    {
        return None;
    }
    let u = underline.trim();
    if u.len() >= 2 && u.chars().all(|c| c == '=') {
        return Some(1);
    }
    if u.len() >= 2 && u.chars().all(|c| c == '-') {
        return Some(2);
    }
    None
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

    if let Some(line) = try_render_table_row(trimmed) {
        return line;
    }

    if let Some(rest) = trimmed.strip_prefix("> ") {
        return render_blockquote(rest);
    }
    if trimmed == ">" {
        return Line::from(Span::styled("│", Style::default().fg(Color::DarkGray)));
    }

    if let Some(line) = try_render_list_item(raw_line) {
        return line;
    }

    Line::from(parse_inline(raw_line, Style::default()))
}

fn render_blockquote(rest: &str) -> Line<'static> {
    for (tag, color) in [
        ("[!NOTE]", Color::Blue),
        ("[!TIP]", Color::Green),
        ("[!IMPORTANT]", Color::Magenta),
        ("[!WARNING]", Color::Yellow),
        ("[!CAUTION]", Color::Red),
    ] {
        if let Some(after) = rest.strip_prefix(tag) {
            let mut spans = vec![
                Span::styled("│ ", Style::default().fg(color)),
                Span::styled(
                    tag.to_string(),
                    Style::default().fg(color).add_modifier(Modifier::BOLD),
                ),
            ];
            let body = after.trim_start();
            if !body.is_empty() {
                spans.push(Span::raw(" "));
                spans.extend(parse_inline(body, Style::default().fg(Color::Gray)));
            }
            return Line::from(spans);
        }
    }

    let mut spans = vec![Span::styled("│ ", Style::default().fg(Color::DarkGray))];
    let quote_style = Style::default()
        .fg(Color::Gray)
        .add_modifier(Modifier::ITALIC);
    spans.extend(parse_inline(rest, quote_style));
    Line::from(spans)
}

fn try_render_table_row(trimmed: &str) -> Option<Line<'static>> {
    if !trimmed.starts_with('|') || !trimmed.ends_with('|') || trimmed.len() < 2 {
        return None;
    }

    let inner = &trimmed[1..trimmed.len() - 1];
    let cells: Vec<&str> = inner.split('|').collect();
    let is_separator = cells.iter().all(|c| {
        let ct = c.trim();
        !ct.is_empty() && ct.chars().all(|ch| ch == '-' || ch == ':')
    });

    if is_separator {
        let rule = cells
            .iter()
            .map(|c| "─".repeat(c.trim().chars().count().max(3) + 2))
            .collect::<Vec<_>>()
            .join("┼");
        return Some(Line::from(Span::styled(
            format!("├{rule}┤"),
            Style::default().fg(Color::DarkGray),
        )));
    }

    let mut spans = vec![Span::styled("│", Style::default().fg(Color::DarkGray))];
    for cell in cells {
        spans.push(Span::raw(" "));
        spans.extend(parse_inline(cell.trim(), Style::default()));
        spans.push(Span::raw(" "));
        spans.push(Span::styled("│", Style::default().fg(Color::DarkGray)));
    }
    Some(Line::from(spans))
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

        // Backslash escape: \* \_ \= \~ \` \[ \] \\
        if let Some(after) = rest.strip_prefix('\\') {
            if let Some(escaped) = after.chars().next() {
                if escaped.is_ascii_punctuation() {
                    plain.push(escaped);
                    pos += 1 + escaped.len_utf8();
                    continue;
                }
            }
        }

        // Inline code: ``...`` or `...`
        if let Some(after) = rest.strip_prefix("``") {
            if let Some(end) = after.find("``") {
                if end > 0 {
                    flush_plain(&mut spans, &mut plain, base);
                    spans.push(Span::styled(
                        after[..end].trim().to_string(),
                        base.fg(Color::Cyan),
                    ));
                    pos += 2 + end + 2;
                    continue;
                }
            }
        }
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

        // Bold + Italic: ***...*** or ___...___
        if let Some((content, total_len)) =
            try_delimited(rest, "***").or_else(|| try_delimited(rest, "___"))
        {
            flush_plain(&mut spans, &mut plain, base);
            spans.extend(parse_inline(
                content,
                base.add_modifier(Modifier::BOLD | Modifier::ITALIC),
            ));
            pos += total_len;
            continue;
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

        // Highlight: ==...==
        if let Some((content, total_len)) = try_delimited(rest, "==") {
            flush_plain(&mut spans, &mut plain, base);
            spans.extend(parse_inline(
                content,
                base.fg(Color::Black).bg(Color::Yellow),
            ));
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

        // Italic: *...* or _..._ (avoid breaking snake_case_identifiers)
        let prev_is_alnum = plain.chars().last().is_some_and(char::is_alphanumeric);
        let italic_match = try_delimited(rest, "*").or_else(|| {
            if prev_is_alnum {
                None
            } else {
                try_delimited(rest, "_")
            }
        });
        if let Some((content, total_len)) = italic_match {
            flush_plain(&mut spans, &mut plain, base);
            spans.extend(parse_inline(content, base.add_modifier(Modifier::ITALIC)));
            pos += total_len;
            continue;
        }

        // Image: ![alt](url)
        if let Some(after_bang) = rest.strip_prefix('!') {
            if let Some((alt, url, link_len)) = try_link(after_bang) {
                flush_plain(&mut spans, &mut plain, base);
                let label = if alt.is_empty() {
                    "[img]".to_string()
                } else {
                    format!("[img: {alt}]")
                };
                spans.push(Span::styled(label, base.fg(Color::Magenta)));
                spans.push(Span::styled(
                    format!(" ({url})"),
                    Style::default().fg(Color::DarkGray),
                ));
                pos += 1 + link_len;
                continue;
            }
        }

        // Wikilink: [[page]]
        if let Some(after) = rest.strip_prefix("[[") {
            if let Some(end) = after.find("]]") {
                if end > 0 && !after[..end].contains('\n') {
                    flush_plain(&mut spans, &mut plain, base);
                    spans.push(Span::styled(
                        after[..end].to_string(),
                        base.fg(Color::Blue).add_modifier(Modifier::UNDERLINED),
                    ));
                    pos += 2 + end + 2;
                    continue;
                }
            }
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

        // Autolink: <https://...> or bare https://... / http://...
        if let Some((url, total_len)) = try_autolink(rest) {
            flush_plain(&mut spans, &mut plain, base);
            spans.push(Span::styled(
                url.to_string(),
                base.fg(Color::Blue).add_modifier(Modifier::UNDERLINED),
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

fn try_autolink(rest: &str) -> Option<(&str, usize)> {
    if let Some(after) = rest.strip_prefix('<') {
        if let Some(end) = after.find('>') {
            let candidate = &after[..end];
            if candidate.starts_with("https://") || candidate.starts_with("http://") {
                return Some((candidate, 1 + end + 1));
            }
        }
    }
    if rest.starts_with("https://") || rest.starts_with("http://") {
        let len = rest
            .find(|c: char| c.is_whitespace() || matches!(c, ')' | ']' | '>' | ','))
            .unwrap_or(rest.len());
        if len > "http://".len() {
            return Some((&rest[..len], len));
        }
    }
    None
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

        assert_eq!(lines[2].spans[0].style.fg, Some(Color::Blue));
        assert_eq!(line_text(&lines[2]), "Заголовок 3");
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

    #[test]
    fn renders_highlight_bold_italic_escapes_and_snake_case() {
        let lines = render_markdown("==выделено== ***важно*** \\*буквально\\* snake_case_name");
        assert_eq!(lines.len(), 1);
        let spans = &lines[0].spans;
        assert!(spans
            .iter()
            .any(|s| s.content == "выделено" && s.style.bg == Some(Color::Yellow)));
        assert!(spans.iter().any(|s| {
            s.content == "важно"
                && s.style
                    .add_modifier
                    .contains(Modifier::BOLD | Modifier::ITALIC)
        }));
        assert!(line_text(&lines[0]).contains("*буквально*"));
        assert!(line_text(&lines[0]).contains("snake_case_name"));
    }

    #[test]
    fn renders_setext_headings_tables_callouts_images_and_autolinks() {
        let md = "Заголовок\n===\n| Код | Имя |\n| --- | --- |\n| 1 | Тест |\n> [!NOTE] Пояснение\n![pic](https://a.b) https://example.com";
        let lines = render_markdown(md);
        assert_eq!(lines[0].spans[0].style.fg, Some(Color::Yellow));
        assert!(lines[0].spans[0]
            .style
            .add_modifier
            .contains(Modifier::BOLD));
        assert!(line_text(&lines[1]).contains("│ Код │ Имя │"));
        assert!(line_text(&lines[2]).contains("┼"));
        assert!(line_text(&lines[4]).contains("[!NOTE]"));
        assert!(line_text(&lines[5]).contains("[img: pic]"));
        assert!(lines[5]
            .spans
            .iter()
            .any(|s| s.content == "https://example.com"
                && s.style.add_modifier.contains(Modifier::UNDERLINED)));
    }
}
