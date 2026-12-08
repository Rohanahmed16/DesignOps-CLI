//! Colors for the DesignOps CLI interface.

use crossterm::style::Color;

/// Brand accent — violet.
pub const ACCENT: Color = Color::Rgb {
    r: 167,
    g: 139,
    b: 250,
};

/// Secondary, de-emphasized text.
pub const DIM: Color = Color::Rgb {
    r: 134,
    g: 134,
    b: 148,
};

/// Normal transcript text.
pub const TEXT: Color = Color::Rgb {
    r: 226,
    g: 226,
    b: 232,
};

/// Input box border.
pub const BORDER: Color = Color::Rgb {
    r: 92,
    g: 92,
    b: 108,
};
