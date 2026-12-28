#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TextEdit {
    pub cursor: usize,
    pub anchor: usize,
}

impl TextEdit {
    pub fn reset_to(&mut self, len: usize) {
        self.cursor = len;
        self.anchor = len;
    }

    pub fn clamp_to(&mut self, len: usize) {
        self.cursor = self.cursor.min(len);
        self.anchor = self.anchor.min(len);
    }

    pub fn selection(&self) -> Option<(usize, usize)> {
        if self.cursor == self.anchor {
            None
        } else if self.cursor < self.anchor {
            Some((self.cursor, self.anchor))
        } else {
            Some((self.anchor, self.cursor))
        }
    }

    pub fn select_all(&mut self, len: usize) {
        self.anchor = 0;
        self.cursor = len;
    }

    pub fn move_left(&mut self, extend: bool) {
        if !extend {
            if let Some((s, _)) = self.selection() {
                self.cursor = s;
                self.anchor = s;
                return;
            }
        }
        self.cursor = self.cursor.saturating_sub(1);
        if !extend {
            self.anchor = self.cursor;
        }
    }

    pub fn move_right(&mut self, len: usize, extend: bool) {
        if !extend {
            if let Some((_, e)) = self.selection() {
                self.cursor = e;
                self.anchor = e;
                return;
            }
        }
        self.cursor = (self.cursor + 1).min(len);
        if !extend {
            self.anchor = self.cursor;
        }
    }

    pub fn move_home(&mut self, extend: bool) {
        self.cursor = 0;
        if !extend {
            self.anchor = 0;
        }
    }

    pub fn move_end(&mut self, len: usize, extend: bool) {
        self.cursor = len;
        if !extend {
            self.anchor = len;
        }
    }

    fn char_to_byte(s: &str, char_idx: usize) -> usize {
        s.char_indices()
            .nth(char_idx)
            .map(|(b, _)| b)
            .unwrap_or(s.len())
    }

    pub fn selected_text<'a>(&self, s: &'a str) -> Option<&'a str> {
        let (start, end) = self.selection()?;
        let sb = Self::char_to_byte(s, start);
        let eb = Self::char_to_byte(s, end);
        Some(&s[sb..eb])
    }

    pub fn delete_selection(&mut self, s: &mut String) -> bool {
        let Some((start, end)) = self.selection() else {
            return false;
        };
        let sb = Self::char_to_byte(s, start);
        let eb = Self::char_to_byte(s, end);
        s.drain(sb..eb);
        self.cursor = start;
        self.anchor = start;
        true
    }

    pub fn insert_str(&mut self, s: &mut String, text: &str, max_chars: usize) -> bool {
        let before = s.clone();
        self.delete_selection(s);
        let cur_chars = s.chars().count();
        let room = max_chars.saturating_sub(cur_chars);
        if room > 0 && !text.is_empty() {
            let chunk: String = text.chars().take(room).collect();
            let inserted = chunk.chars().count();
            let byte_pos = Self::char_to_byte(s, self.cursor);
            s.insert_str(byte_pos, &chunk);
            self.cursor += inserted;
            self.anchor = self.cursor;
        }
        *s != before
    }

    pub fn backspace(&mut self, s: &mut String) -> bool {
        if self.delete_selection(s) {
            return true;
        }
        if self.cursor == 0 {
            return false;
        }
        let target = self.cursor - 1;
        let sb = Self::char_to_byte(s, target);
        let eb = Self::char_to_byte(s, self.cursor);
        s.drain(sb..eb);
        self.cursor = target;
        self.anchor = target;
        true
    }

    pub fn delete_forward(&mut self, s: &mut String) -> bool {
        if self.delete_selection(s) {
            return true;
        }
        let len = s.chars().count();
        if self.cursor >= len {
            return false;
        }
        let sb = Self::char_to_byte(s, self.cursor);
        let eb = Self::char_to_byte(s, self.cursor + 1);
        s.drain(sb..eb);
        true
    }

    pub fn delete_selection_u16(&mut self, buf: &mut Vec<u16>) -> bool {
        let Some((start, end)) = self.selection() else {
            return false;
        };
        let s = start.min(buf.len());
        let e = end.min(buf.len());
        buf.drain(s..e);
        self.cursor = s;
        self.anchor = s;
        true
    }

    pub fn insert_u16(&mut self, buf: &mut Vec<u16>, units: &[u16], max_len: usize) -> bool {
        let changed_sel = self.delete_selection_u16(buf);
        let room = max_len.saturating_sub(buf.len());
        let take = units.len().min(room);
        if take > 0 {
            let pos = self.cursor.min(buf.len());
            buf.splice(pos..pos, units[..take].iter().copied());
            self.cursor = pos + take;
            self.anchor = self.cursor;
            return true;
        }
        changed_sel
    }

    pub fn backspace_u16(&mut self, buf: &mut Vec<u16>) -> bool {
        if self.delete_selection_u16(buf) {
            return true;
        }
        if self.cursor == 0 || buf.is_empty() {
            return false;
        }
        let pos = self.cursor.min(buf.len());
        let mut start = pos - 1;
        if (0xDC00..=0xDFFF).contains(&buf[start])
            && start > 0
            && (0xD800..=0xDBFF).contains(&buf[start - 1])
        {
            start -= 1;
        }
        buf.drain(start..pos);
        self.cursor = start;
        self.anchor = start;
        true
    }

    pub fn delete_forward_u16(&mut self, buf: &mut Vec<u16>) -> bool {
        if self.delete_selection_u16(buf) {
            return true;
        }
        let pos = self.cursor.min(buf.len());
        if pos >= buf.len() {
            return false;
        }
        let mut end = pos + 1;
        if (0xD800..=0xDBFF).contains(&buf[pos])
            && end < buf.len()
            && (0xDC00..=0xDFFF).contains(&buf[end])
        {
            end += 1;
        }
        buf.drain(pos..end);
        true
    }
}
