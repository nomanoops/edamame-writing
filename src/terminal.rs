// This file was modified as part of the edamame-typewriter release preparation.
// Licensed under the Apache License, Version 2.0 (see LICENSE).

pub mod capabilities;
pub mod panic_guard;
pub mod setup;
pub mod theme;

pub use capabilities::{
    active_locale, is_windows_terminal, Capabilities, ColorDepth, ImageProtocol,
};
pub use panic_guard::{panic_is_expected, ExpectedPanic};
pub use setup::{
    enable_mouse, re_enter, restore, set_pointer_shape, setup, PointerShape, TerminalSetup,
};
pub use theme::{is_ghostty, ThemeColors, ThemeSync};
