//! Startup banner: the DesignOps wordmark and welcome lines.

use std::io::{self, Write};

use crossterm::{
    queue,
    style::{Attribute, Print, SetAttribute, SetForegroundColor},
};

use crate::ui::theme;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub fn print_banner(out: &mut impl Write) -> io::Result<()> {
    let (cols, _) = crate::ui::render::terminal_size();

    let art = figlet_rs::FIGlet::standard().ok().and_then(|font| {
        let fig = font.convert("DesignOps")?;
        Some(fig.as_str().trim_end().to_string())
    });

    match art {
        Some(art)
            if art
                .lines()
                .map(|l| l.len())
                .max()
                .unwrap_or(0)
                <= cols as usize =>
        {
            for line in art.lines() {
                queue!(
                    out,
                    SetForegroundColor(theme::ACCENT),
                    SetAttribute(Attribute::Bold),
                    Print(line.trim_end()),
                    SetAttribute(Attribute::Reset),
                    Print("\r\n"),
                )?;
            }
        }
        // Terminal too narrow for the wordmark — fall back to plain text.
        _ => queue!(
            out,
            SetForegroundColor(theme::ACCENT),
            SetAttribute(Attribute::Bold),
            Print("DesignOps CLI"),
            SetAttribute(Attribute::Reset),
            Print("\r\n"),
        )?,
    }

    queue!(
        out,
        Print("\r\n"),
        SetForegroundColor(theme::ACCENT),
        Print("✦ "),
        SetAttribute(Attribute::Bold),
        Print("Welcome to DesignOps CLI"),
        SetAttribute(Attribute::Reset),
        Print("\r\n"),
    )?;
    queue!(
        out,
        SetForegroundColor(theme::DIM),
        Print(format!("  v{VERSION} · the design-first coding agent")),
        SetAttribute(Attribute::Reset),
        Print("\r\n"),
        SetForegroundColor(theme::DIM),
        Print("  /help for commands · ctrl+c to exit"),
        SetAttribute(Attribute::Reset),
        Print("\r\n"),
        Print("\r\n"),
    )?;
    out.flush()
}
