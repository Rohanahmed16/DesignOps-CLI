//! Chat REPL: key handling, slash commands, and the main event loop.

use std::io::{self, Write};

use crossterm::{
    cursor, event,
    event::{
        DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEvent, KeyEventKind,
        KeyModifiers,
    },
    queue,
    style::{Attribute, Print, SetAttribute, SetForegroundColor},
    terminal::{Clear, ClearType},
};

use crate::fs::Workspace;
use crate::sessions::{SessionKind, SessionManager};
use crate::ui::input::InputEditor;
use crate::ui::logo;
use crate::ui::reply;
use crate::ui::theme;
use crate::ui::{self, Ui};

pub fn run(out: &mut impl Write) -> io::Result<()> {
    logo::print_banner(out)?;
    queue!(out, EnableBracketedPaste)?;

    let workspace = Workspace::current().unwrap_or_else(|_| Workspace::new(".").expect("cwd"));
    let mut sessions = SessionManager::new();
    let mut ui = Ui::new();
    let mut input = InputEditor::new();
    ui.draw_box(out, &input)?;
    out.flush()?;

    let result = loop {
        match event::read() {
            Ok(Event::Key(key))
                if matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) =>
            {
                match handle_key(out, &mut ui, &mut input, &workspace, &mut sessions, key) {
                    Ok(true) => break Ok(()),
                    Ok(false) => {}
                    Err(e) => break Err(e),
                }
            }
            Ok(Event::Resize(_, _)) => {
                if let Err(e) = ui.redraw_after_resize(out, &input).and_then(|_| out.flush()) {
                    break Err(e);
                }
            }
            Ok(Event::Paste(text)) => {
                for ch in text.chars().filter(|c| !c.is_control()) {
                    input.insert(ch);
                }
                if let Err(e) = ui.redraw_box(out, &input).and_then(|_| out.flush()) {
                    break Err(e);
                }
            }
            Ok(_) => {}
            Err(e) => break Err(e),
        }
    };

    queue!(out, DisableBracketedPaste)?;
    out.flush()?;
    result
}

/// Returns `Ok(true)` when the CLI should quit.
fn handle_key(
    out: &mut impl Write,
    ui: &mut Ui,
    input: &mut InputEditor,
    workspace: &Workspace,
    sessions: &mut SessionManager,
    key: KeyEvent,
) -> io::Result<bool> {
    use KeyCode::{
        Backspace, Char, Delete, Down, End, Enter, Esc, Home, Left, Right, Tab, Up,
    };

    // Ctrl-combos.
    if key.modifiers.contains(KeyModifiers::CONTROL) && let Char(c) = key.code {
        return match c {
            'c' if !input.is_empty() => {
                input.clear();
                redraw(out, ui, input)
            }
            'c' | 'd' if input.is_empty() => Ok(true),
            'd' => {
                input.delete();
                redraw(out, ui, input)
            }
            'a' => {
                input.move_home();
                redraw(out, ui, input)
            }
            'e' => {
                input.move_end();
                redraw(out, ui, input)
            }
            'u' => {
                input.kill_to_start();
                redraw(out, ui, input)
            }
            'k' => {
                input.kill_to_end();
                redraw(out, ui, input)
            }
            'w' => {
                input.delete_word_back();
                redraw(out, ui, input)
            }
            'l' => {
                clear_screen(out, ui, input)?;
                Ok(false)
            }
            _ => Ok(false),
        };
    }

    match key.code {
        Enter => {
            if submit(out, ui, input, workspace, sessions)? {
                return Ok(true);
            }
        }
        Backspace => {
            input.backspace();
            redraw(out, ui, input)?;
        }
        Delete => {
            input.delete();
            redraw(out, ui, input)?;
        }
        Left => {
            input.move_left();
            redraw(out, ui, input)?;
        }
        Right => {
            input.move_right();
            redraw(out, ui, input)?;
        }
        Home => {
            input.move_home();
            redraw(out, ui, input)?;
        }
        End => {
            input.move_end();
            redraw(out, ui, input)?;
        }
        Up => {
            input.history_prev();
            redraw(out, ui, input)?;
        }
        Down => {
            input.history_next();
            redraw(out, ui, input)?;
        }
        Tab | Esc => {}
        Char(_) if key.modifiers.contains(KeyModifiers::ALT) => {}
        Char(c) => {
            input.insert(c);
            redraw(out, ui, input)?;
        }
        _ => {}
    }
    Ok(false)
}

fn redraw(out: &mut impl Write, ui: &mut Ui, input: &InputEditor) -> io::Result<bool> {
    ui.redraw_box(out, input)?;
    out.flush()?;
    Ok(false)
}

/// Send the current input. Returns `Ok(true)` when the CLI should quit.
fn submit(
    out: &mut impl Write,
    ui: &mut Ui,
    input: &mut InputEditor,
    workspace: &Workspace,
    sessions: &mut SessionManager,
) -> io::Result<bool> {
    ui.erase_box(out)?;
    let text = input.submit();

    if text.trim().is_empty() {
        ui.draw_box(out, input)?;
        out.flush()?;
        return Ok(false);
    }

    ui::print_user(out, &text)?;

    let trimmed = text.trim();
    if let Some(rest) = trimmed.strip_prefix('/') {
        let name = rest.split_whitespace().next().unwrap_or("");
        let args = rest[name.len()..].trim();
        match name {
            "help" => print_help(out)?,
            "status" => print_status(out, workspace, sessions)?,
            "clear" | "cls" => {
                clear_screen(out, ui, input)?;
                return Ok(false);
            }
            "exit" | "quit" => return Ok(true),

            // --- file operations (workspace-bounded) ---
            "read" | "cat" => file_read(out, workspace, args)?,
            "create" | "touch" => file_create(out, workspace, args)?,
            "edit" => file_edit(out, workspace, args)?,
            "rm" | "delete" => file_delete(out, workspace, args)?,

            // --- fix & debug sessions ---
            "fix" => session_start(out, sessions, SessionKind::Fix, args)?,
            "debug" => session_start(out, sessions, SessionKind::Debug, args)?,
            "note" => session_note(out, sessions, args)?,
            "resolve" => session_resolve(out, sessions, args)?,
            "sessions" => print_sessions(out, sessions)?,

            _ => ui::print_dim(
                out,
                &format!("Unknown command: {trimmed} — try /help"),
            )?,
        }
    } else {
        ui::stream_assistant(out, &reply::generate(trimmed))?;
    }

    ui.draw_box(out, input)?;
    out.flush()?;
    Ok(false)
}

fn clear_screen(out: &mut impl Write, ui: &mut Ui, input: &InputEditor) -> io::Result<()> {
    ui.erase_box(out)?;
    queue!(out, Clear(ClearType::All), cursor::MoveTo(0, 0))?;
    logo::print_banner(out)?;
    ui.draw_box(out, input)?;
    out.flush()
}

fn print_help(out: &mut impl Write) -> io::Result<()> {
    heading(out, "Commands")?;
    for (cmd, desc) in [
        ("/help", "Show this help"),
        ("/status", "Show session info"),
        ("/clear", "Clear the screen"),
        ("/exit", "Quit the CLI"),
    ] {
        queue!(
            out,
            SetForegroundColor(theme::ACCENT),
            Print(format!("  {cmd:<9}")),
            SetForegroundColor(theme::TEXT),
            Print(desc),
            SetAttribute(Attribute::Reset),
            Print("\r\n"),
        )?;
    }
    queue!(out, Print("\r\n"))?;

    heading(out, "Files (workspace-bounded)")?;
    for (cmd, desc) in [
        ("/read <path>", "Print a file"),
        ("/create <path>", "Create a file"),
        ("/edit <path> <n> <text>", "Replace line n only"),
        ("/rm <path>", "Delete a file"),
    ] {
        queue!(
            out,
            SetForegroundColor(theme::ACCENT),
            Print(format!("  {cmd:<22}")),
            SetForegroundColor(theme::TEXT),
            Print(desc),
            SetAttribute(Attribute::Reset),
            Print("\r\n"),
        )?;
    }
    queue!(out, Print("\r\n"))?;

    heading(out, "Sessions")?;
    for (cmd, desc) in [
        ("/fix <title>", "Start a fix session"),
        ("/debug <title>", "Start a debug session"),
        ("/note <text>", "Record on the active session"),
        ("/resolve <outcome>", "Resolve the active session"),
        ("/sessions", "List all sessions"),
    ] {
        queue!(
            out,
            SetForegroundColor(theme::ACCENT),
            Print(format!("  {cmd:<20}")),
            SetForegroundColor(theme::TEXT),
            Print(desc),
            SetAttribute(Attribute::Reset),
            Print("\r\n"),
        )?;
    }
    queue!(out, Print("\r\n"))?;

    heading(out, "Keys")?;
    for (key, desc) in [
        ("enter", "Send message"),
        ("up / down", "Command history"),
        ("ctrl+l", "Clear screen"),
        ("ctrl+c", "Clear input, or quit when empty"),
        ("ctrl+d", "Quit when input is empty"),
    ] {
        queue!(
            out,
            SetForegroundColor(theme::ACCENT),
            Print(format!("  {key:<10}")),
            SetForegroundColor(theme::TEXT),
            Print(desc),
            SetAttribute(Attribute::Reset),
            Print("\r\n"),
        )?;
    }
    queue!(out, Print("\r\n"))?;
    out.flush()
}

fn print_status(
    out: &mut impl Write,
    workspace: &Workspace,
    sessions: &SessionManager,
) -> io::Result<()> {
    heading(out, "Status")?;
    let (cols, rows) = ui::terminal_size();
    let active = sessions
        .active()
        .map(|s| format!("#{} {} {}", s.id, s.kind, s.title))
        .unwrap_or_else(|| "none".to_string());
    for (label, value) in [
        ("version", logo::VERSION.to_string()),
        ("model", "not connected".to_string()),
        ("mode", "UI preview (chat window + logo)".to_string()),
        ("terminal", format!("{cols}x{rows}")),
        ("workspace", workspace.root().display().to_string()),
        ("session", active),
    ] {
        queue!(
            out,
            SetForegroundColor(theme::DIM),
            Print(format!("  {label:<10}")),
            SetForegroundColor(theme::TEXT),
            Print(value),
            SetAttribute(Attribute::Reset),
            Print("\r\n"),
        )?;
    }
    queue!(out, Print("\r\n"))?;
    out.flush()
}

// ---------------------------------------------------------------------------
// File commands
// ---------------------------------------------------------------------------

/// Print an error from the fs/session layers in dim red-free text.
fn print_err(out: &mut impl Write, err: impl std::fmt::Display) -> io::Result<()> {
    ui::print_dim(out, &format!("✗ {err}"))
}

fn file_read(out: &mut impl Write, ws: &Workspace, args: &str) -> io::Result<()> {
    if args.is_empty() {
        return print_err(out, "usage: /read <path>");
    }
    match ws.read_file(args) {
        Ok(text) => {
            heading(out, &format!("{args} · {} lines", text.lines().count()))?;
            for (i, line) in text.lines().enumerate() {
                queue!(
                    out,
                    SetForegroundColor(theme::DIM),
                    Print(format!("{:>4} │ ", i + 1)),
                    SetForegroundColor(theme::TEXT),
                    Print(line),
                    SetAttribute(Attribute::Reset),
                    Print("\r\n"),
                )?;
            }
            queue!(out, Print("\r\n"))?;
            out.flush()
        }
        Err(e) => print_err(out, e),
    }
}

fn file_create(out: &mut impl Write, ws: &Workspace, args: &str) -> io::Result<()> {
    if args.is_empty() {
        return print_err(out, "usage: /create <path>");
    }
    match ws.create_file(args, "") {
        Ok(path) => ui::print_dim(out, &format!("created {}", path.display())),
        Err(e) => print_err(out, e),
    }
}

fn file_edit(out: &mut impl Write, ws: &Workspace, args: &str) -> io::Result<()> {
    // /edit <path> <line> <text…>
    let t = args.trim();
    let mut it = t.split_whitespace();
    let (Some(path), Some(line)) = (it.next(), it.next()) else {
        return print_err(out, "usage: /edit <path> <line> <text>");
    };
    // Everything after the path and line tokens is the new line text.
    let path_end = t.find(path).map_or(t.len(), |i| i + path.len());
    let line_end = t[path_end..]
        .find(line)
        .map_or(t.len(), |i| path_end + i + line.len());
    let rest = t[line_end..].trim_start();
    let Ok(n) = line.parse::<usize>() else {
        return print_err(out, format!("line number must be a positive integer, got {line:?}"));
    };
    if rest.is_empty() {
        return print_err(out, "usage: /edit <path> <line> <text>");
    }
    match ws.edit_line(path, n, rest) {
        Ok(old) => {
            heading(out, "Edited")?;
            for (label, line, color) in [
                ("-", old.as_str(), theme::DIM),
                ("+", rest, theme::ACCENT),
            ] {
                queue!(
                    out,
                    SetForegroundColor(theme::DIM),
                    Print(format!("  {label} ")),
                    SetForegroundColor(color),
                    Print(line),
                    SetAttribute(Attribute::Reset),
                    Print("\r\n"),
                )?;
            }
            queue!(
                out,
                SetForegroundColor(theme::DIM),
                Print(format!("  {}:{n}", path)),
                SetAttribute(Attribute::Reset),
                Print("\r\n\r\n"),
            )?;
            out.flush()
        }
        Err(e) => print_err(out, e),
    }
}

fn file_delete(out: &mut impl Write, ws: &Workspace, args: &str) -> io::Result<()> {
    if args.is_empty() {
        return print_err(out, "usage: /rm <path>");
    }
    match ws.delete_file(args) {
        Ok(()) => ui::print_dim(out, &format!("deleted {args}")),
        Err(e) => print_err(out, e),
    }
}

// ---------------------------------------------------------------------------
// Session commands
// ---------------------------------------------------------------------------

fn session_start(
    out: &mut impl Write,
    sessions: &mut SessionManager,
    kind: SessionKind,
    args: &str,
) -> io::Result<()> {
    if args.is_empty() {
        return print_err(out, format!("usage: /{kind} <title>"));
    }
    let s = sessions.start(kind, args);
    heading(out, &format!("Session #{} · {kind}", s.id))?;
    queue!(
        out,
        SetForegroundColor(theme::TEXT),
        Print(&s.title),
        SetAttribute(Attribute::Reset),
        Print("\r\n"),
        SetForegroundColor(theme::DIM),
        Print("  record observations with /note <text>"),
        SetAttribute(Attribute::Reset),
        Print("\r\n\r\n"),
    )?;
    out.flush()
}

fn session_note(out: &mut impl Write, sessions: &mut SessionManager, args: &str) -> io::Result<()> {
    if args.is_empty() {
        return print_err(out, "usage: /note <text>");
    }
    match sessions.record(args) {
        Ok(s) => ui::print_dim(
            out,
            &format!("[#{} {}] {}", s.id, s.kind, s.entries.last().unwrap().text),
        ),
        Err(e) => print_err(out, e),
    }
}

fn session_resolve(
    out: &mut impl Write,
    sessions: &mut SessionManager,
    args: &str,
) -> io::Result<()> {
    if args.is_empty() {
        return print_err(out, "usage: /resolve <outcome>");
    }
    match sessions.resolve(args) {
        Ok(s) => ui::print_dim(out, &format!("[#{} {}] resolved — {args}", s.id, s.kind)),
        Err(e) => print_err(out, e),
    }
}

fn print_sessions(out: &mut impl Write, sessions: &SessionManager) -> io::Result<()> {
    heading(out, "Sessions")?;
    if sessions.list().is_empty() {
        queue!(
            out,
            SetForegroundColor(theme::DIM),
            Print("  none yet — /fix or /debug to start one"),
            SetAttribute(Attribute::Reset),
            Print("\r\n\r\n"),
        )?;
        return out.flush();
    }
    for s in sessions.list() {
        let marker = if sessions.active().map(|a| a.id) == Some(s.id) {
            "●"
        } else {
            " "
        };
        queue!(
            out,
            SetForegroundColor(theme::ACCENT),
            Print(format!("  {marker} #{} {:<5} ", s.id, s.kind)),
            SetForegroundColor(theme::TEXT),
            Print(&s.title),
            SetForegroundColor(theme::DIM),
            Print(format!("  · {}", s.status)),
            SetAttribute(Attribute::Reset),
            Print("\r\n"),
        )?;
    }
    queue!(out, Print("\r\n"))?;
    out.flush()
}

fn heading(out: &mut impl Write, text: &str) -> io::Result<()> {
    queue!(
        out,
        SetForegroundColor(theme::ACCENT),
        Print("✦ "),
        SetAttribute(Attribute::Bold),
        Print(text),
        SetAttribute(Attribute::Reset),
        Print("\r\n"),
    )
}
