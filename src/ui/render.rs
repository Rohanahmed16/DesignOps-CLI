//! Rendering: the Claude Code-style input box and transcript output.

use std::io::{self, Write};
use std::thread;
use std::time::Duration;

use crossterm::{
    cursor,
    queue,
    style::{Attribute, Print, SetAttribute, SetForegroundColor},
    terminal::{Clear, ClearType},
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::ui::input::InputEditor;
use crate::ui::theme;

/// Renders the bottom input box. The transcript itself lives in the terminal's
/// scrollback, so only the box is redrawn in place.
pub struct Ui {
    /// Rows between the top border of the box and the row the cursor sits on.
    cursor_row_from_top: u16,
}

impl Ui {
    pub fn new() -> Self {
        Self {
            cursor_row_from_top: 0,
        }
    }

    /// Wipe the input box, leaving the cursor at its top-left corner.
    /// Safe to call again afterwards (it forgets where the box was).
    pub fn erase_box(&mut self, out: &mut impl Write) -> io::Result<()> {
        if self.cursor_row_from_top > 0 {
            queue!(out, cursor::MoveUp(self.cursor_row_from_top))?;
        }
        queue!(
            out,
            cursor::MoveToColumn(0),
            Clear(ClearType::FromCursorDown)
        )?;
        self.cursor_row_from_top = 0;
        Ok(())
    }

    /// Draw the box at the current cursor position and place the cursor in it.
    pub fn draw_box(&mut self, out: &mut impl Write, input: &InputEditor) -> io::Result<()> {
        let (cols, _) = terminal_size();
        let cols = cols.max(8);

        if cols >= 16 {
            let body_width = (cols - 4) as usize;
            let prompt = "> ";
            let (view, cursor_col) = input.view(body_width.saturating_sub(prompt.len()));
            let body = format!("{prompt}{view}");
            let pad = body_width.saturating_sub(body.width());
            let rule = "─".repeat((cols - 2) as usize);

            queue!(
                out,
                SetForegroundColor(theme::BORDER),
                Print(format!("╭{rule}╮")),
                Print("\r\n"),
                Print(format!("│ {body}{} │", " ".repeat(pad))),
                Print("\r\n"),
                Print(format!("╰{rule}╯")),
                SetAttribute(Attribute::Reset),
                cursor::MoveUp(1),
                cursor::MoveToColumn(0),
            )?;
            // "│ " is two columns, then the "> " prompt.
            queue!(out, cursor::MoveToColumn((2 + prompt.len() + cursor_col) as u16))?;
            self.cursor_row_from_top = 1;
        } else {
            // Too narrow for borders — plain prompt line.
            let (view, cursor_col) = input.view(cols.saturating_sub(3) as usize);
            queue!(out, Print(format!("> {view}")), cursor::MoveToColumn(0))?;
            queue!(out, cursor::MoveToColumn(2 + cursor_col as u16))?;
            self.cursor_row_from_top = 0;
        }
        Ok(())
    }

    /// Erase the old box, then draw a fresh one (used while typing).
    pub fn redraw_box(&mut self, out: &mut impl Write, input: &InputEditor) -> io::Result<()> {
        self.erase_box(out)?;
        self.draw_box(out, input)
    }

    /// Reposition after a terminal resize (the box may have moved).
    pub fn redraw_after_resize(&mut self, out: &mut impl Write, input: &InputEditor) -> io::Result<()> {
        let (_, y) = cursor::position().unwrap_or((0, 0));
        let top = y.saturating_sub(self.cursor_row_from_top);
        queue!(
            out,
            cursor::MoveTo(0, top),
            Clear(ClearType::FromCursorDown)
        )?;
        self.draw_box(out, input)
    }
}

impl Default for Ui {
    fn default() -> Self {
        Self::new()
    }
}

// ---------------------------------------------------------------------------
// Transcript output
// ---------------------------------------------------------------------------

pub fn print_user(out: &mut impl Write, text: &str) -> io::Result<()> {
    for line in wrap(text, transcript_width()) {
        queue!(
            out,
            SetForegroundColor(theme::ACCENT),
            Print("❯ "),
            SetForegroundColor(theme::TEXT),
            Print(&line),
            SetAttribute(Attribute::Reset),
            Print("\r\n"),
        )?;
    }
    queue!(out, Print("\r\n"))?;
    out.flush()
}

pub fn print_dim(out: &mut impl Write, text: &str) -> io::Result<()> {
    for line in wrap(text, transcript_width()) {
        queue!(
            out,
            SetForegroundColor(theme::DIM),
            Print(&line),
            SetAttribute(Attribute::Reset),
            Print("\r\n"),
        )?;
    }
    queue!(out, Print("\r\n"))?;
    out.flush()
}

/// Fake a thinking pause, then stream the reply word by word like a model would.
pub fn stream_assistant(out: &mut impl Write, text: &str) -> io::Result<()> {
    queue!(
        out,
        SetForegroundColor(theme::ACCENT),
        Print("✻ "),
        SetForegroundColor(theme::DIM),
        Print("thinking…"),
        SetAttribute(Attribute::Reset),
    )?;
    out.flush()?;
    thread::sleep(Duration::from_millis(350));
    queue!(
        out,
        cursor::MoveToColumn(0),
        Clear(ClearType::FromCursorDown)
    )?;

    queue!(
        out,
        SetForegroundColor(theme::ACCENT),
        Print("✦ "),
        SetAttribute(Attribute::Bold),
        Print("DesignOps"),
        SetAttribute(Attribute::Reset),
        Print("\r\n"),
    )?;

    let body_width = transcript_width().saturating_sub(2).max(8);
    let mut col = 0usize; // width of the current line, 0 = fresh line

    let paragraphs: Vec<&str> = text.trim().split('\n').collect();
    for (i, para) in paragraphs.iter().enumerate() {
        if i > 0 {
            queue!(out, Print("\r\n"))?;
            col = 0;
        }
        for word in para.split_whitespace() {
            let w = UnicodeWidthStr::width(word);
            if col == 0 {
                queue!(out, Print("  "))?;
                col = 2;
            } else if col + 1 + w > body_width {
                queue!(out, Print("\r\n"), Print("  "))?;
                col = 2;
            } else {
                queue!(out, Print(" "))?;
                col += 1;
            }
            queue!(
                out,
                SetForegroundColor(theme::TEXT),
                Print(word),
                SetAttribute(Attribute::Reset),
            )?;
            col += w;
            out.flush()?;
            thread::sleep(Duration::from_millis(14));
        }
    }
    if col > 0 {
        queue!(out, Print("\r\n"))?;
    }
    queue!(out, Print("\r\n"))?;
    out.flush()
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

pub fn terminal_size() -> (u16, u16) {
    crossterm::terminal::size().unwrap_or((80, 24))
}

/// Usable width for transcript lines (one column of breathing room).
pub fn transcript_width() -> usize {
    terminal_size().0.saturating_sub(1).max(10) as usize
}

/// Word-wrap `text` to `width`, preserving explicit newlines and
/// hard-splitting words that are longer than the line.
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut out = Vec::new();
    for paragraph in text.split('\n') {
        let mut line = String::new();
        for word in paragraph.split_whitespace() {
            push_word(&mut out, &mut line, word, width);
        }
        out.push(line);
    }
    out
}

fn push_word(out: &mut Vec<String>, line: &mut String, word: &str, width: usize) {
    let w = UnicodeWidthStr::width(word);
    if w <= width {
        if line.is_empty() {
            line.push_str(word);
        } else if line.width() + 1 + w <= width {
            line.push(' ');
            line.push_str(word);
        } else {
            out.push(std::mem::take(line));
            line.push_str(word);
        }
        return;
    }

    // Longer than a whole line: flush, then chunk it up.
    if !line.is_empty() {
        out.push(std::mem::take(line));
    }
    let mut rest = word;
    while UnicodeWidthStr::width(rest) > width {
        let mut cut = rest.len();
        let mut acc = 0usize;
        for (idx, ch) in rest.char_indices() {
            let cw = UnicodeWidthChar::width(ch).unwrap_or(0);
            if acc + cw > width {
                cut = idx;
                break;
            }
            acc += cw;
        }
        if cut == 0 {
            cut = rest
                .chars()
                .next()
                .map(char::len_utf8)
                .unwrap_or(rest.len());
        }
        out.push(rest[..cut].to_string());
        rest = &rest[cut..];
    }
    line.push_str(rest);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_simple() {
        assert_eq!(wrap("hello world", 5), vec!["hello", "world"]);
        assert_eq!(wrap("hi", 5), vec!["hi"]);
        assert_eq!(wrap("aaa bbb", 5), vec!["aaa", "bbb"]);
    }

    #[test]
    fn wrap_keeps_newlines() {
        assert_eq!(wrap("one\ntwo", 10), vec!["one", "two"]);
        assert_eq!(wrap("a\n\nb", 10), vec!["a", "", "b"]);
    }

    #[test]
    fn wrap_hard_splits_long_words() {
        assert_eq!(wrap("abcdefgh", 3), vec!["abc", "def", "gh"]);
        // The remainder of a split word keeps filling its line.
        assert_eq!(wrap("aa bbbbbbb cc", 5), vec!["aa", "bbbbb", "bb cc"]);
    }
}
