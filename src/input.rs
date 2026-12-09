use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// Преобразует символ русской раскладки (ЙЦУКЕН) в соответствующую клавишу QWERTY.
/// Латиница, цифры и прочие символы возвращаются без изменений.
pub fn normalize_ru_char(c: char) -> char {
    match c {
        'й' => 'q',
        'ц' => 'w',
        'у' => 'e',
        'к' => 'r',
        'е' => 't',
        'н' => 'y',
        'г' => 'u',
        'ш' => 'i',
        'щ' => 'o',
        'з' => 'p',
        'ф' => 'a',
        'ы' => 's',
        'в' => 'd',
        'а' => 'f',
        'п' => 'g',
        'р' => 'h',
        'о' => 'j',
        'л' => 'k',
        'д' => 'l',
        'я' => 'z',
        'ч' => 'x',
        'с' => 'c',
        'м' => 'v',
        'и' => 'b',
        'т' => 'n',
        'ь' => 'm',
        'Й' => 'Q',
        'Ц' => 'W',
        'У' => 'E',
        'К' => 'R',
        'Е' => 'T',
        'Н' => 'Y',
        'Г' => 'U',
        'Ш' => 'I',
        'Щ' => 'O',
        'З' => 'P',
        'Ф' => 'A',
        'Ы' => 'S',
        'В' => 'D',
        'А' => 'F',
        'П' => 'G',
        'Р' => 'H',
        'О' => 'J',
        'Л' => 'K',
        'Д' => 'L',
        'Я' => 'Z',
        'Ч' => 'X',
        'С' => 'C',
        'М' => 'V',
        'И' => 'B',
        'Т' => 'N',
        'Ь' => 'M',
        'ю' => '.',
        '.' => '/',
        ',' => '?',
        other => other,
    }
}

fn char_to_byte_idx(s: &str, char_idx: usize) -> usize {
    s.char_indices()
        .nth(char_idx)
        .map(|(idx, _)| idx)
        .unwrap_or(s.len())
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextBuffer {
    text: String,
    cursor_chars: usize,
}

impl TextBuffer {
    pub fn new(initial: impl Into<String>) -> Self {
        let text = initial.into();
        let cursor_chars = text.chars().count();
        Self { text, cursor_chars }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    #[cfg(test)]
    pub fn cursor_chars(&self) -> usize {
        self.cursor_chars
    }

    fn byte_index_at(&self, char_idx: usize) -> usize {
        char_to_byte_idx(&self.text, char_idx)
    }

    pub fn insert_char(&mut self, c: char) {
        let byte_idx = self.byte_index_at(self.cursor_chars);
        self.text.insert(byte_idx, c);
        self.cursor_chars += 1;
    }

    pub fn backspace(&mut self) {
        if self.cursor_chars == 0 {
            return;
        }
        let target_char = self.cursor_chars - 1;
        let byte_idx = self.byte_index_at(target_char);
        self.text.remove(byte_idx);
        self.cursor_chars = target_char;
    }

    pub fn delete(&mut self) {
        let len_chars = self.text.chars().count();
        if self.cursor_chars >= len_chars {
            return;
        }
        let byte_idx = self.byte_index_at(self.cursor_chars);
        self.text.remove(byte_idx);
    }

    pub fn move_left(&mut self) {
        self.cursor_chars = self.cursor_chars.saturating_sub(1);
    }

    pub fn move_right(&mut self) {
        let len_chars = self.text.chars().count();
        if self.cursor_chars < len_chars {
            self.cursor_chars += 1;
        }
    }

    pub fn home(&mut self) {
        self.cursor_chars = 0;
    }

    pub fn end(&mut self) {
        self.cursor_chars = self.text.chars().count();
    }

    pub fn render_with_cursor(&self, cursor_marker: char) -> String {
        let byte_idx = self.byte_index_at(self.cursor_chars);
        let mut out = String::with_capacity(self.text.len() + cursor_marker.len_utf8());
        out.push_str(&self.text[..byte_idx]);
        out.push(cursor_marker);
        out.push_str(&self.text[byte_idx..]);
        out
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> bool {
        match key.code {
            KeyCode::Left => {
                self.move_left();
                true
            }
            KeyCode::Right => {
                self.move_right();
                true
            }
            KeyCode::Home => {
                self.home();
                true
            }
            KeyCode::End => {
                self.end();
                true
            }
            KeyCode::Backspace => {
                self.backspace();
                true
            }
            KeyCode::Delete => {
                self.delete();
                true
            }
            KeyCode::Char(c)
                if !key.modifiers.contains(KeyModifiers::CONTROL)
                    && !key.modifiers.contains(KeyModifiers::ALT) =>
            {
                self.insert_char(c);
                true
            }
            _ => false,
        }
    }
}

/// Multi-line UTF-8 text buffer for editing task markdown descriptions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MultiLineBuffer {
    lines: Vec<String>,
    cursor_row: usize,
    cursor_col: usize,
}

impl Default for MultiLineBuffer {
    fn default() -> Self {
        Self::new("")
    }
}

impl MultiLineBuffer {
    pub fn new(initial: &str) -> Self {
        let mut lines: Vec<String> = initial.split('\n').map(str::to_string).collect();
        if lines.is_empty() {
            lines.push(String::new());
        }
        let cursor_row = lines.len() - 1;
        let cursor_col = lines[cursor_row].chars().count();
        Self {
            lines,
            cursor_row,
            cursor_col,
        }
    }

    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    pub fn cursor(&self) -> (usize, usize) {
        (self.cursor_row, self.cursor_col)
    }

    pub fn text(&self) -> String {
        self.lines.join("\n")
    }

    fn current_line_len(&self) -> usize {
        self.lines[self.cursor_row].chars().count()
    }

    pub fn insert_char(&mut self, c: char) {
        let line = &mut self.lines[self.cursor_row];
        let byte_idx = char_to_byte_idx(line, self.cursor_col);
        line.insert(byte_idx, c);
        self.cursor_col += 1;
    }

    pub fn insert_newline(&mut self) {
        let byte_idx = char_to_byte_idx(&self.lines[self.cursor_row], self.cursor_col);
        let tail = self.lines[self.cursor_row].split_off(byte_idx);
        self.cursor_row += 1;
        self.lines.insert(self.cursor_row, tail);
        self.cursor_col = 0;
    }

    pub fn backspace(&mut self) {
        if self.cursor_col > 0 {
            let target_col = self.cursor_col - 1;
            let line = &mut self.lines[self.cursor_row];
            let byte_idx = char_to_byte_idx(line, target_col);
            line.remove(byte_idx);
            self.cursor_col = target_col;
        } else if self.cursor_row > 0 {
            let removed = self.lines.remove(self.cursor_row);
            self.cursor_row -= 1;
            let prev_len = self.lines[self.cursor_row].chars().count();
            self.lines[self.cursor_row].push_str(&removed);
            self.cursor_col = prev_len;
        }
    }

    pub fn delete(&mut self) {
        let len = self.current_line_len();
        if self.cursor_col < len {
            let line = &mut self.lines[self.cursor_row];
            let byte_idx = char_to_byte_idx(line, self.cursor_col);
            line.remove(byte_idx);
        } else if self.cursor_row + 1 < self.lines.len() {
            let next = self.lines.remove(self.cursor_row + 1);
            self.lines[self.cursor_row].push_str(&next);
        }
    }

    pub fn move_left(&mut self) {
        if self.cursor_col > 0 {
            self.cursor_col -= 1;
        } else if self.cursor_row > 0 {
            self.cursor_row -= 1;
            self.cursor_col = self.current_line_len();
        }
    }

    pub fn move_right(&mut self) {
        let len = self.current_line_len();
        if self.cursor_col < len {
            self.cursor_col += 1;
        } else if self.cursor_row + 1 < self.lines.len() {
            self.cursor_row += 1;
            self.cursor_col = 0;
        }
    }

    pub fn move_up(&mut self) {
        if self.cursor_row > 0 {
            self.cursor_row -= 1;
            self.cursor_col = self.cursor_col.min(self.current_line_len());
        }
    }

    pub fn move_down(&mut self) {
        if self.cursor_row + 1 < self.lines.len() {
            self.cursor_row += 1;
            self.cursor_col = self.cursor_col.min(self.current_line_len());
        }
    }

    pub fn home(&mut self) {
        self.cursor_col = 0;
    }

    pub fn end(&mut self) {
        self.cursor_col = self.current_line_len();
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> bool {
        match key.code {
            KeyCode::Left => self.move_left(),
            KeyCode::Right => self.move_right(),
            KeyCode::Up => self.move_up(),
            KeyCode::Down => self.move_down(),
            KeyCode::Home => self.home(),
            KeyCode::End => self.end(),
            KeyCode::Backspace => self.backspace(),
            KeyCode::Delete => self.delete(),
            KeyCode::Enter => self.insert_newline(),
            KeyCode::Tab => {
                self.insert_char(' ');
                self.insert_char(' ');
            }
            KeyCode::Char(c)
                if !key.modifiers.contains(KeyModifiers::CONTROL)
                    && !key.modifiers.contains(KeyModifiers::ALT) =>
            {
                self.insert_char(c);
            }
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_ru_char_maps_all_letters_and_punctuation() {
        let pairs = [
            ('й', 'q'),
            ('ц', 'w'),
            ('у', 'e'),
            ('к', 'r'),
            ('е', 't'),
            ('н', 'y'),
            ('г', 'u'),
            ('ш', 'i'),
            ('щ', 'o'),
            ('з', 'p'),
            ('ф', 'a'),
            ('ы', 's'),
            ('в', 'd'),
            ('а', 'f'),
            ('п', 'g'),
            ('р', 'h'),
            ('о', 'j'),
            ('л', 'k'),
            ('д', 'l'),
            ('я', 'z'),
            ('ч', 'x'),
            ('с', 'c'),
            ('м', 'v'),
            ('и', 'b'),
            ('т', 'n'),
            ('ь', 'm'),
            ('Й', 'Q'),
            ('Ц', 'W'),
            ('У', 'E'),
            ('К', 'R'),
            ('Е', 'T'),
            ('Н', 'Y'),
            ('Г', 'U'),
            ('Ш', 'I'),
            ('Щ', 'O'),
            ('З', 'P'),
            ('Ф', 'A'),
            ('Ы', 'S'),
            ('В', 'D'),
            ('А', 'F'),
            ('П', 'G'),
            ('Р', 'H'),
            ('О', 'J'),
            ('Л', 'K'),
            ('Д', 'L'),
            ('Я', 'Z'),
            ('Ч', 'X'),
            ('С', 'C'),
            ('М', 'V'),
            ('И', 'B'),
            ('Т', 'N'),
            ('Ь', 'M'),
            ('ю', '.'),
            ('.', '/'),
            (',', '?'),
        ];

        for (ru, en) in pairs {
            assert_eq!(normalize_ru_char(ru), en, "failed for {ru}");
        }

        for ch in ['a', 'Z', '0', '9', '/', '?', ' '] {
            assert_eq!(normalize_ru_char(ch), ch);
        }
    }

    #[test]
    fn text_buffer_handles_utf8_cyrillic_and_emoji() {
        let mut buf = TextBuffer::new("Привет");
        assert_eq!(buf.cursor_chars(), 6);

        buf.insert_char('🚀');
        assert_eq!(buf.text(), "Привет🚀");
        assert_eq!(buf.cursor_chars(), 7);

        buf.move_left();
        buf.insert_char(' ');
        assert_eq!(buf.text(), "Привет 🚀");
        assert_eq!(buf.render_with_cursor('▏'), "Привет ▏🚀");

        buf.home();
        assert_eq!(buf.cursor_chars(), 0);
        buf.delete();
        assert_eq!(buf.text(), "ривет 🚀");

        buf.end();
        buf.backspace();
        assert_eq!(buf.text(), "ривет ");

        buf.move_left();
        buf.move_right();
        assert_eq!(buf.cursor_chars(), 6);
    }

    #[test]
    fn text_buffer_handle_key_processes_editing_keys() {
        let mut buf = TextBuffer::new("");
        assert!(buf.handle_key(KeyEvent::new(KeyCode::Char('ф'), KeyModifiers::NONE)));
        assert!(buf.handle_key(KeyEvent::new(KeyCode::Char('1'), KeyModifiers::NONE)));
        assert_eq!(buf.text(), "ф1");
        assert!(buf.handle_key(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE)));
        assert!(buf.handle_key(KeyEvent::new(KeyCode::Delete, KeyModifiers::NONE)));
        assert_eq!(buf.text(), "ф");
    }

    #[test]
    fn multiline_buffer_editing_and_navigation() {
        let mut buf = MultiLineBuffer::new("Привет\nмир");
        assert_eq!(buf.lines(), &["Привет".to_string(), "мир".to_string()]);
        assert_eq!(buf.cursor(), (1, 3));

        buf.move_up();
        assert_eq!(buf.cursor(), (0, 3));
        buf.end();
        assert_eq!(buf.cursor(), (0, 6));
        buf.move_down();
        // Clamped to length of "мир" (3)
        assert_eq!(buf.cursor(), (1, 3));

        buf.home();
        buf.backspace();
        assert_eq!(buf.text(), "Приветмир");
        assert_eq!(buf.cursor(), (0, 6));

        buf.insert_newline();
        assert_eq!(buf.text(), "Привет\nмир");
        assert_eq!(buf.cursor(), (1, 0));

        buf.move_up();
        buf.end();
        buf.delete();
        assert_eq!(buf.text(), "Приветмир");

        assert!(buf.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)));
        assert!(buf.handle_key(KeyEvent::new(KeyCode::Char('!'), KeyModifiers::NONE)));
        assert_eq!(buf.text(), "Привет\n!мир");
    }
}
