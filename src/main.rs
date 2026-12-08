//! DesignOps CLI — a Claude Code style chat REPL.
//!
//! Milestone 1: the chat window and the startup logo. No model is connected
//! yet; replies are canned placeholders.

mod fs;
mod sessions;
mod ui;

use std::io::{self, IsTerminal, Write};

use crossterm::{cursor, execute, terminal};

fn main() -> anyhow::Result<()> {
    let mut out = io::stdout();

    if !io::stdin().is_terminal() || !out.is_terminal() {
        // Piped usage: show the logo, then bail out politely.
        ui::logo::print_banner(&mut out)?;
        writeln!(out, "DesignOps CLI needs an interactive terminal (TTY).")?;
        out.flush()?;
        return Ok(());
    }

    // Restore the terminal even if we panic.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = terminal::disable_raw_mode();
        let _ = execute!(io::stdout(), cursor::Show);
        default_hook(info);
    }));

    terminal::enable_raw_mode()?;
    let result = ui::app::run(&mut out);
    let _ = terminal::disable_raw_mode();
    let _ = execute!(out, cursor::Show);
    // Leave the shell prompt on its own line, below the input box.
    let _ = writeln!(out);

    result?;
    Ok(())
}
