//! Single-line input editor: cursor movement, editing keys, history.

use unicode_width::UnicodeWidthChar;

#[derive(Default)]
pub struct InputEditor {
    value: String,
    /// Byte index into `value`, always on a char boundary.
    cursor: usize,
    history: Vec<String>,
    /// Position in `history` while browsing with up/down.
    hist_pos: Option<usize>,
    /// Input being typed when history browsing started.
    draft: String,
}

impl InputEditor {
    pub fn new() -> Self {
        Self::default()
    }

    /// Current text (used by tests and future agent wiring).
    #[allow(dead_code)]
    pub fn value(&self) -> &str {
        &self.value
    }

    pub fn is_empty(&self) -> bool {
        self.value.is_empty()
    }

    pub fn insert(&mut self, ch: char) {
        self.value.insert(self.cursor, ch);
        self.cursor += ch.len_utf8();
    }

    pub fn backspace(&mut self) {
        if self.cursor == 0 {
            return;
        }
        let start = prev_boundary(&self.value, self.cursor);
        self.value.replace_range(start..self.cursor, "");
        self.cursor = start;
    }

    pub fn delete(&mut self) {
        if self.cursor >= self.value.len() {
            return;
        }
        let end = next_boundary(&self.value, self.cursor);
        self.value.replace_range(self.cursor..end, "");
    }

    pub fn move_left(&mut self) {
        self.cursor = prev_boundary(&self.value, self.cursor);
    }

    pub fn move_right(&mut self) {
        self.cursor = next_boundary(&self.value, self.cursor);
    }

    pub fn move_home(&mut self) {
        self.cursor = 0;
    }

    pub fn move_end(&mut self) {
        self.cursor = self.value.len();
    }

    /// Ctrl+W — delete the word before the cursor.
    pub fn delete_word_back(&mut self) {
        let mut end = self.cursor;
        // Skip trailing whitespace.
        while end > 0 {
            let start = prev_boundary(&self.value, end);
            if !self.value[start..end].starts_with(char::is_whitespace) {
                break;
            }
            end = start;
        }
        // Delete the word itself.
        while end > 0 {
            let start = prev_boundary(&self.value, end);
            if self.value[start..end].starts_with(char::is_whitespace) {
                break;
            }
            end = start;
        }
        self.value.replace_range(end..self.cursor, "");
        self.cursor = end;
    }

    /// Ctrl+U — delete from the start of the line to the cursor.
    pub fn kill_to_start(&mut self) {
        self.value.replace_range(..self.cursor, "");
        self.cursor = 0;
    }

    /// Ctrl+K — delete from the cursor to the end of the line.
    pub fn kill_to_end(&mut self) {
        self.value.truncate(self.cursor);
    }

    pub fn clear(&mut self) {
        self.value.clear();
        self.cursor = 0;
        self.hist_pos = None;
        self.draft.clear();
    }

    /// Commit the current input: returns it and resets the editor.
    pub fn submit(&mut self) -> String {
        let out = std::mem::take(&mut self.value);
        if !out.trim().is_empty() && self.history.last() != Some(&out) {
            self.history.push(out.clone());
        }
        self.cursor = 0;
        self.hist_pos = None;
        self.draft.clear();
        out
    }

    pub fn history_prev(&mut self) {
        if self.history.is_empty() {
            return;
        }
        let idx = match self.hist_pos {
            None => {
                self.draft = std::mem::take(&mut self.value);
                self.history.len() - 1
            }
            Some(0) => 0,
            Some(i) => i - 1,
        };
        self.hist_pos = Some(idx);
        self.value = self.history[idx].clone();
        self.cursor = self.value.len();
    }

    pub fn history_next(&mut self) {
        match self.hist_pos {
            None => {}
            Some(i) if i + 1 < self.history.len() => {
                let idx = i + 1;
                self.hist_pos = Some(idx);
                self.value = self.history[idx].clone();
                self.cursor = self.value.len();
            }
            Some(_) => {
                self.hist_pos = None;
                self.value = std::mem::take(&mut self.draft);
                self.cursor = self.value.len();
            }
        }
    }

    /// Horizontal window around the cursor for a fixed-width field.
    /// Returns `(visible_text, cursor_column_within_it)`.
    pub fn view(&self, max_width: usize) -> (String, usize) {
        if max_width == 0 || self.value.is_empty() {
            return (String::new(), 0);
        }

        let chars: Vec<(char, usize)> = self
            .value
            .chars()
            .map(|c| (c, UnicodeWidthChar::width(c).unwrap_or(0)))
            .collect();
        let cur = self.value[..self.cursor].chars().count();

        let width_before: usize = chars[..cur].iter().map(|(_, w)| *w).sum();
        let total: usize = chars.iter().map(|(_, w)| *w).sum();
        if total <= max_width {
            return (self.value.clone(), width_before);
        }

        // Expand left from the cursor, keeping one column for the cursor itself.
        let mut start = cur;
        let mut left = 0usize;
        let budget = max_width.saturating_sub(1);
        while start > 0 {
            let w = chars[start - 1].1;
            if left + w > budget {
                break;
            }
            start -= 1;
            left += w;
        }

        // Fill the remaining room to the right of the cursor.
        let mut end = cur;
        let mut shown = left;
        while end < chars.len() {
            let w = chars[end].1;
            if shown + w > max_width {
                break;
            }
            shown += w;
            end += 1;
        }

        let visible = chars[start..end].iter().map(|(c, _)| c).collect();
        (visible, left)
    }
}

fn prev_boundary(s: &str, i: usize) -> usize {
    if i == 0 {
        return 0;
    }
    let mut j = i - 1;
    while j > 0 && !s.is_char_boundary(j) {
        j -= 1;
    }
    j
}

fn next_boundary(s: &str, i: usize) -> usize {
    if i >= s.len() {
        return s.len();
    }
    let mut j = i + 1;
    while j < s.len() && !s.is_char_boundary(j) {
        j += 1;
    }
    j
}

#[cfg(test)]
mod tests {
    use super::*;

    fn type_str(input: &mut InputEditor, s: &str) {
        for c in s.chars() {
            input.insert(c);
        }
    }

    #[test]
    fn insert_and_backspace() {
        let mut input = InputEditor::new();
        type_str(&mut input, "hello");
        input.move_left();
        input.move_left();
        input.insert('X');
        assert_eq!(input.value(), "helXlo");
        input.backspace();
        assert_eq!(input.value(), "hello");
        input.move_home();
        input.backspace();
        assert_eq!(input.value(), "hello"); // nothing before the start
    }

    #[test]
    fn delete_at_cursor() {
        let mut input = InputEditor::new();
        type_str(&mut input, "abc");
        input.move_home();
        input.delete();
        assert_eq!(input.value(), "bc");
        input.move_end();
        input.delete();
        assert_eq!(input.value(), "bc");
    }

    #[test]
    fn unicode_is_safe() {
        let mut input = InputEditor::new();
        type_str(&mut input, "héllo→🎉");
        for _ in 0..3 {
            input.backspace();
        }
        // 🎉, → and o are gone.
        assert_eq!(input.value(), "héll");
        input.move_left();
        input.delete();
        assert_eq!(input.value(), "hél");
    }

    #[test]
    fn delete_word_back() {
        let mut input = InputEditor::new();
        type_str(&mut input, "figma to code");
        input.delete_word_back();
        assert_eq!(input.value(), "figma to ");
        input.delete_word_back();
        assert_eq!(input.value(), "figma ");
    }

    #[test]
    fn kill_keys() {
        let mut input = InputEditor::new();
        type_str(&mut input, "hello world");
        for _ in 0..5 {
            input.move_left();
        }
        input.kill_to_end();
        assert_eq!(input.value(), "hello ");
        input.kill_to_start();
        assert!(input.is_empty());
    }

    #[test]
    fn history_navigation() {
        let mut input = InputEditor::new();
        type_str(&mut input, "one");
        input.submit();
        type_str(&mut input, "two");
        input.submit();

        input.history_prev();
        assert_eq!(input.value(), "two");
        input.history_prev();
        assert_eq!(input.value(), "one");
        input.history_prev();
        assert_eq!(input.value(), "one"); // stays at the oldest
        input.history_next();
        assert_eq!(input.value(), "two");
        input.history_next();
        assert!(input.is_empty()); // back to the draft
    }

    #[test]
    fn view_scrolls_to_cursor() {
        let mut input = InputEditor::new();
        type_str(&mut input, "ghij");
        assert_eq!(input.view(5), ("ghij".to_string(), 4));

        let mut input = InputEditor::new();
        type_str(&mut input, "hello world");
        let (view, col) = input.view(6);
        // The window scrolls so the cursor stays visible at the right edge.
        assert_eq!(view, "world");
        assert_eq!(col, 5);
    }
}
