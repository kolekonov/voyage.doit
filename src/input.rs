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
        self.text
            .char_indices()
            .nth(char_idx)
            .map(|(idx, _)| idx)
            .unwrap_or(self.text.len())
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
}
