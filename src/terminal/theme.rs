// New file added as part of the edamame-typewriter release preparation.
// Licensed under the Apache License, Version 2.0 (see LICENSE).

//! Ghostty-only OSC 10/11 theme sync.
//!
//! Ghostty 1.4 draws IME preedit text with the terminal's *default* foreground and background
//! instead of the cell styles underneath it, and leaves those cells unrepainted while composition
//! is active.  When the terminal defaults differ from the active edamame theme, the preedit
//! exposes the terminal's own background.  While edamame runs directly in Ghostty we therefore
//! set OSC 10/11 to the active theme's normal foreground/background, update them on runtime theme
//! changes, and reset them with OSC 110/111 on suspend/exit.
//!
//! Narrowness is deliberate: other terminals either need no workaround or may persist dynamic
//! color overrides differently, and a multiplexer sits between us and the outer terminal, so
//! [`is_ghostty`] requires a direct Ghostty environment.  The writes go straight to stdout, like
//! the existing OSC 22 pointer and OSC 52 clipboard escapes; there is no reply to read.

use std::sync::atomic::{AtomicBool, Ordering};

use crate::config::Theme;
use crate::ui::dim::color_to_rgb;

/// OSC 110 (reset foreground) + OSC 111 (reset background).  Ghostty's documented reset form is
/// `OSC n ST` with no trailing semicolon; ST is `ESC \`.
pub const RESET_SEQUENCE: &str = "\x1b]110\x1b\\\x1b]111\x1b\\";

/// Default fg/bg resolved from a theme.  `None` means `Color::Reset`/unresolvable: that half is
/// restored with its OSC reset sequence rather than inventing a concrete color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemeColors {
    pub fg: Option<[u8; 3]>,
    pub bg: Option<[u8; 3]>,
}

impl ThemeColors {
    /// Resolve the theme's normal foreground/background.  These are what the document area paints
    /// and therefore what preedit glyphs must match.  A theme whose `normal` is `Color::Reset`
    /// (monochrome) yields no colors and resets the terminal overrides instead.
    pub fn from_theme(theme: &Theme) -> Self {
        let fg = theme.normal.fg.unwrap_or(theme.palette.text);
        let bg = theme.normal.bg.unwrap_or(theme.palette.bg);
        Self {
            fg: color_to_rgb(fg),
            bg: color_to_rgb(bg),
        }
    }

    /// True when neither half asks for a concrete color.
    pub fn is_noop(self) -> bool {
        self.fg.is_none() && self.bg.is_none()
    }

    /// The OSC 10 + OSC 11 sequence that applies these colors (resetting any missing half).
    pub fn sequence(self) -> String {
        let mut out = String::with_capacity(48);
        match self.fg {
            Some([r, g, b]) => {
                out.push_str(&format!("\x1b]10;rgb:{r:02x}/{g:02x}/{b:02x}\x1b\\"));
            }
            None => out.push_str("\x1b]110\x1b\\"),
        }
        match self.bg {
            Some([r, g, b]) => {
                out.push_str(&format!("\x1b]11;rgb:{r:02x}/{g:02x}/{b:02x}\x1b\\"));
            }
            None => out.push_str("\x1b]111\x1b\\"),
        }
        out
    }
}

/// True when this process is talking directly to Ghostty, not to another terminal or through a
/// multiplexer (where a stale inherited `TERM_PROGRAM` could misidentify the live terminal).
pub fn is_ghostty() -> bool {
    if std::env::var_os("TMUX").is_some() || std::env::var_os("STY").is_some() {
        return false;
    }
    match std::env::var("TERM_PROGRAM") {
        Ok(program) if !program.is_empty() => program.eq_ignore_ascii_case("ghostty"),
        _ => std::env::var("TERM").is_ok_and(|term| term == "xterm-ghostty"),
    }
}

/// Whether this process currently has an OSC 10/11 override applied, so
/// [`crate::terminal::restore`] can undo it even from the panic hook where no [`ThemeSync`]
/// instance is reachable.
static OVERRIDE_ACTIVE: AtomicBool = AtomicBool::new(false);

fn write_stdout(sequence: &str, override_active: bool) -> bool {
    use std::io::Write;
    let mut stdout = std::io::stdout();
    if stdout.write_all(sequence.as_bytes()).is_err() || stdout.flush().is_err() {
        return false;
    }
    OVERRIDE_ACTIVE.store(override_active, Ordering::Release);
    true
}

/// Restore Ghostty's configured default foreground/background if theme sync applied an override.
/// Safe to call from every [`super::restore`] path (normal exit, suspend, panic hook): a no-op
/// when nothing was applied or we are not on Ghostty.
pub fn restore_applied_colors() {
    if !OVERRIDE_ACTIVE.swap(false, Ordering::AcqRel) {
        return;
    }
    use std::io::Write;
    let mut stdout = std::io::stdout();
    let _ = stdout.write_all(RESET_SEQUENCE.as_bytes());
    let _ = stdout.flush();
}

/// Tracks whether Ghostty theme syncing is enabled for this session, whether the TUI currently
/// owns the terminal, and the last colors written so unchanged themes do not emit escapes.
#[derive(Debug, Default)]
pub struct ThemeSync {
    enabled: bool,
    active: bool,
    last: Option<ThemeColors>,
}

impl ThemeSync {
    /// No-op state used before [`App::run`](crate::app::App::run) detects the live terminal, and in
    /// tests that never draw a real terminal.
    pub fn disabled() -> Self {
        Self::new(false)
    }

    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            active: false,
            last: None,
        }
    }

    /// Detect the terminal and return an enabled sync when running directly in Ghostty.
    pub fn detect() -> Self {
        Self::new(is_ghostty())
    }

    /// Begin owning the terminal (startup, or after re-entering from a suspension).
    pub fn start(&mut self) {
        self.active = true;
        self.last = None;
    }

    /// The terminal was restored for a suspension: forget what was applied (the restore already
    /// wrote the reset sequences) and stay inactive until [`Self::resume`].
    pub fn after_restore(&mut self) {
        self.active = false;
        self.last = None;
    }

    /// Re-enter after a suspension; the next [`Self::apply`] writes the theme again.
    pub fn resume(&mut self) {
        self.active = true;
        self.last = None;
    }

    /// Write the active theme's OSC 10/11 colors if this is Ghostty, the TUI is active, and the
    /// colors changed.  Returns whether anything was written.
    pub fn apply(&mut self, theme: &Theme) -> bool {
        self.apply_with(theme, write_stdout)
    }

    /// Testable core of [`Self::apply`]: `write` receives `(sequence, override_active)` and returns
    /// whether the write succeeded.
    fn apply_with<F>(&mut self, theme: &Theme, mut write: F) -> bool
    where
        F: FnMut(&str, bool) -> bool,
    {
        if !self.enabled || !self.active {
            return false;
        }
        let colors = ThemeColors::from_theme(theme);
        if self.last == Some(colors) {
            return false;
        }
        let had_override = self.last.is_some_and(|c| !c.is_noop());
        if colors.is_noop() && !had_override {
            // Monochrome on a terminal whose defaults were never overridden: nothing to emit.
            self.last = Some(colors);
            return false;
        }
        let sequence = if colors.is_noop() {
            RESET_SEQUENCE.to_owned()
        } else {
            colors.sequence()
        };
        if !write(&sequence, !colors.is_noop()) {
            return false;
        }
        self.last = Some(colors);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::style::Color;

    use crate::test_env::{env_lock, EnvGuard};

    fn clear_ghostty_env() -> Vec<EnvGuard> {
        vec![
            EnvGuard::unset("TERM_PROGRAM"),
            EnvGuard::unset("TERM"),
            EnvGuard::unset("TMUX"),
            EnvGuard::unset("STY"),
        ]
    }

    struct Recorder {
        writes: Vec<(String, bool)>,
    }

    impl Recorder {
        fn new() -> Self {
            Self { writes: Vec::new() }
        }

        fn apply(&mut self, sync: &mut ThemeSync, theme: &Theme) -> bool {
            let writes = &mut self.writes;
            sync.apply_with(theme, |s, flag| {
                writes.push((s.to_owned(), flag));
                true
            })
        }
    }

    #[test]
    fn ghostty_detection_requires_direct_ghostty() {
        let _lock = env_lock();
        let _clear = clear_ghostty_env();

        let _tp = EnvGuard::set("TERM_PROGRAM", "ghostty");
        assert!(is_ghostty(), "Ghostty's own TERM_PROGRAM");
        drop(_tp);
        let _tp = EnvGuard::set("TERM_PROGRAM", "Ghostty");
        assert!(is_ghostty(), "case-insensitive marker");
        drop(_tp);

        let _tp = EnvGuard::unset("TERM_PROGRAM");
        let _term = EnvGuard::set("TERM", "xterm-ghostty");
        assert!(is_ghostty(), "TERM fallback when TERM_PROGRAM is absent");
        drop(_term);

        let _tp = EnvGuard::set("TERM_PROGRAM", "iTerm.app");
        assert!(!is_ghostty(), "another terminal is never touched");
        drop(_tp);

        let _tp = EnvGuard::set("TERM_PROGRAM", "ghostty");
        for var in ["TMUX", "STY"] {
            let _mux = EnvGuard::set(var, "1");
            assert!(!is_ghostty(), "{var} must disable the outer-terminal write");
        }
    }

    #[test]
    fn theme_colors_follow_normal_style_and_builtin_palettes() {
        let edamame = Theme::builtin("Edamame").expect("Edamame builtin");
        assert_eq!(
            ThemeColors::from_theme(&edamame),
            ThemeColors {
                fg: Some([0xf0, 0xe7, 0xd7]),
                bg: Some([0x2e, 0x2c, 0x29]),
            }
        );

        let light = Theme::builtin("GitHub Light").expect("GitHub Light builtin");
        let light_colors = ThemeColors::from_theme(&light);
        assert_eq!(light_colors.fg, Some([0x24, 0x29, 0x2f]));
        assert_eq!(light_colors.bg, Some([0xff, 0xff, 0xff]));

        let mono = Theme::builtin("Monochrome Dark").expect("Monochrome Dark builtin");
        assert!(
            ThemeColors::from_theme(&mono).is_noop(),
            "a Reset theme must reset the terminal, not set black-on-black"
        );

        let indexed = Theme::builtin("256 Dark").expect("256 Dark builtin");
        let colors = ThemeColors::from_theme(&indexed);
        assert_eq!(colors.fg, color_to_rgb(Color::Indexed(253)));
        assert_eq!(colors.bg, color_to_rgb(Color::Indexed(233)));
    }

    #[test]
    fn sequence_uses_osc_10_and_11_and_resets_missing_halves() {
        let colors = ThemeColors {
            fg: Some([0x12, 0x34, 0x56]),
            bg: Some([0xab, 0xcd, 0xef]),
        };
        assert_eq!(
            colors.sequence(),
            "\x1b]10;rgb:12/34/56\x1b\\\x1b]11;rgb:ab/cd/ef\x1b\\"
        );
        assert_eq!(
            ThemeColors {
                fg: Some([0x01, 0x02, 0x03]),
                bg: None,
            }
            .sequence(),
            "\x1b]10;rgb:01/02/03\x1b\\\x1b]111\x1b\\"
        );
        assert_eq!(
            ThemeColors {
                fg: None,
                bg: Some([0x04, 0x05, 0x06]),
            }
            .sequence(),
            "\x1b]110\x1b\\\x1b]11;rgb:04/05/06\x1b\\"
        );
        assert_eq!(
            ThemeColors { fg: None, bg: None }.sequence(),
            RESET_SEQUENCE
        );
    }

    #[test]
    fn sync_is_disabled_inactive_and_idempotent() {
        let dark = Theme::builtin("Edamame").unwrap();
        let mut record = Recorder::new();

        let mut disabled = ThemeSync::new(false);
        disabled.start();
        assert!(!record.apply(&mut disabled, &dark));
        assert!(record.writes.is_empty(), "disabled sync must never emit");

        let mut inactive = ThemeSync::new(true);
        assert!(!record.apply(&mut inactive, &dark));
        assert!(record.writes.is_empty(), "inactive sync must never emit");

        let mut sync = ThemeSync::new(true);
        sync.start();
        assert!(record.apply(&mut sync, &dark));
        assert_eq!(record.writes.len(), 1);
        assert!(record.writes[0].1);
        assert_eq!(
            record.writes[0].0,
            ThemeColors::from_theme(&dark).sequence()
        );
        assert!(!record.apply(&mut sync, &dark), "same theme is cached");
        assert_eq!(record.writes.len(), 1);
    }

    #[test]
    fn sync_updates_runtime_themes_and_resets_monochrome() {
        let dark = Theme::builtin("Edamame").unwrap();
        let light = Theme::builtin("GitHub Light").unwrap();
        let mono = Theme::builtin("Monochrome Dark").unwrap();
        let mut record = Recorder::new();

        let mut sync = ThemeSync::new(true);
        sync.start();
        assert!(record.apply(&mut sync, &dark));
        assert!(record.apply(&mut sync, &light));
        assert_eq!(
            record.writes.last().unwrap().0,
            ThemeColors::from_theme(&light).sequence()
        );

        assert!(record.apply(&mut sync, &mono));
        assert_eq!(record.writes.last().unwrap().0, RESET_SEQUENCE);
        assert!(
            !record.writes.last().unwrap().1,
            "monochrome clears the override flag"
        );
        assert!(
            !record.apply(&mut sync, &mono),
            "no override remains to reset"
        );
        assert_eq!(record.writes.len(), 3);

        // Starting monochrome does not emit: the terminal already uses its own defaults.
        let mut mono_start = ThemeSync::new(true);
        mono_start.start();
        let mut no_writes = |_: &str, _: bool| {
            panic!("monochrome startup must not write");
        };
        assert!(!mono_start.apply_with(&mono, &mut no_writes));
        assert!(record.apply(&mut mono_start, &dark));
    }

    #[test]
    fn resume_reapplies_the_same_theme_after_a_suspend_reset() {
        let dark = Theme::builtin("Edamame").unwrap();
        let mut record = Recorder::new();

        let mut sync = ThemeSync::new(true);
        sync.start();
        assert!(record.apply(&mut sync, &dark));
        assert_eq!(record.writes.len(), 1);

        sync.after_restore();
        assert!(
            !record.apply(&mut sync, &dark),
            "suspended TUI emits nothing"
        );
        assert_eq!(record.writes.len(), 1);

        sync.resume();
        assert!(
            record.apply(&mut sync, &dark),
            "resume rewrites the cached theme"
        );
        assert_eq!(record.writes.len(), 2);
        assert_eq!(record.writes[0].0, record.writes[1].0);
    }

    #[test]
    fn failed_write_is_retried_on_the_next_apply() {
        let dark = Theme::builtin("Edamame").unwrap();
        let mut sync = ThemeSync::new(true);
        sync.start();
        let mut attempts = 0;
        assert!(!sync.apply_with(&dark, |_, _| {
            attempts += 1;
            false
        }));
        assert_eq!(attempts, 1);
        assert!(sync.apply_with(&dark, |_, _| {
            attempts += 1;
            true
        }));
        assert_eq!(attempts, 2);
    }
}
