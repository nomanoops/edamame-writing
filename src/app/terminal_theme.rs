// New file added as part of the edamame-typewriter release preparation.
// Licensed under the Apache License, Version 2.0 (see LICENSE).

//! Push the active theme into Ghostty's default foreground/background (OSC 10/11).
//!
//! Ghostty's IME preedit draws with terminal defaults rather than the cells underneath, so
//! syncing the defaults to the theme keeps composition text on the document surface.  The
//! terminal-side mechanics and the Ghostty-only gating live in [`crate::terminal::theme`].

use super::App;

impl App {
    /// Re-sync Ghostty's OSC 10/11 defaults with `self.theme`.  Idempotent; a no-op when the
    /// terminal is not Ghostty or the TUI is suspended.
    pub(super) fn sync_terminal_theme(&mut self) {
        self.theme_sync.apply(self.theme);
    }
}
