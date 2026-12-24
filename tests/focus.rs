// New file added as part of the edamame-typewriter release preparation.
// Licensed under the Apache License, Version 2.0 (see LICENSE).

use edamame::{
    config::{sections::FocusMode, Theme},
    document::{Buffer, Selection},
    editor::{EditorState, Mode},
    ui::{
        raw_view::{RawView, RawViewState},
        rendered_view::{RenderedView, RenderedViewState},
    },
};
use ratatui::{buffer::Buffer as Screen, layout::Rect, style::Color, widgets::StatefulWidget};

fn state(src: &str, needle: &str, theme: &'static Theme, mode: Mode) -> EditorState {
    let mut state = EditorState::new(Buffer::from_str(src), theme);
    state.mode = mode;
    state.cursor.offset = src[..src.find(needle).unwrap()].chars().count();
    state.update_cursor_block();
    state.cursor_block_entered_at = None;
    state
}

fn draw(state: &EditorState, theme: &Theme, width: u16) -> Screen {
    let area = Rect::new(0, 0, width, 24);
    let mut screen = Screen::empty(area);
    screen.set_style(area, theme.normal);
    if state.mode == Mode::Raw {
        RawView {
            state,
            theme,
            visual_kind: None,
            cursor_style: theme.status_mode_raw,
        }
        .render(area, &mut screen, &mut RawViewState::default());
    } else {
        RenderedView {
            state,
            theme,
            show_table_buttons: false,
            drop_indicator: None,
            visual_kind: None,
            cursor_style: theme.status_mode_rendered,
        }
        .render(area, &mut screen, &mut RenderedViewState::default());
    }
    screen
}

fn check_cell(before: &Screen, after: &Screen, symbol: &str, dim: bool) {
    let (index, cell) = before
        .content
        .iter()
        .enumerate()
        .find(|(_, cell)| cell.symbol() == symbol)
        .unwrap_or_else(|| panic!("missing {symbol}"));
    let focused = &after.content[index];
    assert_eq!(focused.symbol(), cell.symbol());
    assert_eq!(focused.bg, cell.bg);
    if dim {
        assert_ne!(focused, cell, "{symbol} must be dimmed");
    } else {
        assert_eq!(focused, cell, "{symbol} must stay legible");
    }
}

fn cell<'a>(screen: &'a Screen, symbol: &str) -> (usize, &'a ratatui::buffer::Cell) {
    screen
        .content
        .iter()
        .enumerate()
        .find(|(_, cell)| cell.symbol() == symbol)
        .unwrap_or_else(|| panic!("missing {symbol}"))
}

fn assert_focus_fade(theme: &'static Theme, expected: Color) {
    use edamame::document::Selection;
    let src = "甲句。乙句。\n\n丙段。\n";
    for mode in [Mode::Rendered, Mode::Raw] {
        let mut state = state(src, "乙", theme, mode);
        state.set_viewport_width(40);
        state.sync_reflow_for_mode();
        state.cursor_block_entered_at = None;
        state.focus_mode = FocusMode::Off;
        let off = draw(&state, theme, 40);
        let off_甲 = cell(&off, "甲").1.clone();
        let off_乙 = cell(&off, "乙").1.clone();
        let off_丙 = cell(&off, "丙").1.clone();

        state.focus_mode = FocusMode::Sentence;
        let sentence = draw(&state, theme, 40);
        let outside = cell(&sentence, "甲").1;
        assert_eq!(outside.fg, expected, "{mode:?} sentence outside fg");
        assert_eq!(
            outside.bg, off_甲.bg,
            "{mode:?} sentence background changed"
        );
        assert_eq!(
            cell(&sentence, "乙").1,
            &off_乙,
            "{mode:?} focused text changed"
        );
        assert_eq!(cell(&sentence, "丙").1.fg, expected);

        state.focus_mode = FocusMode::Paragraph;
        let paragraph = draw(&state, theme, 40);
        assert_eq!(
            cell(&paragraph, "甲").1,
            &off_甲,
            "{mode:?} focused paragraph text changed"
        );
        assert_eq!(cell(&paragraph, "乙").1, &off_乙);
        let outside = cell(&paragraph, "丙").1;
        assert_eq!(outside.fg, expected, "{mode:?} paragraph outside fg");
        assert_eq!(
            outside.bg, off_丙.bg,
            "{mode:?} paragraph background changed"
        );

        state.focus_mode = FocusMode::Off;
        assert_eq!(
            draw(&state, theme, 40),
            off,
            "{mode:?} focus off changed rendering"
        );
        state.selection = Some(Selection {
            anchor: 0,
            active: 5,
        });
        let selected_off = draw(&state, theme, 40);
        state.focus_mode = FocusMode::Sentence;
        assert_eq!(
            draw(&state, theme, 40),
            selected_off,
            "{mode:?} selection must suspend focus dimming"
        );
        state.selection = None;
        state.focus_mode = FocusMode::Off;
    }
}

#[test]
fn screenshot_calibration_fades_nonfocus_text_by_eighty_percent_to_background() {
    use edamame::config::themes::{
        github_dark, github_light,
        util::{blend, contrast_ratio},
    };
    let mut palette = github_light::palette();
    palette.bg = Color::Rgb(247, 247, 247);
    palette.text = Color::Rgb(0, 0, 0);
    palette.text_muted = Color::Rgb(198, 196, 194);
    let light = Box::leak(Box::new(Theme::from_palette(&palette)));
    let expected = blend(Color::Rgb(0, 0, 0), Color::Rgb(247, 247, 247), 0.80);
    assert_eq!(expected, Color::Rgb(198, 198, 198));
    let ratio = contrast_ratio(expected, Color::Rgb(247, 247, 247)).unwrap();
    assert!(
        (1.4..1.7).contains(&ratio),
        "screenshot-like contrast {ratio}"
    );
    assert_focus_fade(light, expected);

    let mut palette = github_dark::palette();
    palette.bg = Color::Rgb(30, 30, 30);
    palette.text = Color::Rgb(240, 240, 240);
    let dark = Box::leak(Box::new(Theme::from_palette(&palette)));
    let expected = blend(Color::Rgb(240, 240, 240), Color::Rgb(30, 30, 30), 0.80);
    assert_eq!(expected, Color::Rgb(72, 72, 72));
    assert_focus_fade(dark, expected);
}

#[test]
fn builtin_light_and_dark_rgb_and_indexed_themes_use_the_same_strong_fade() {
    use edamame::config::themes::util::{blend, contrast_ratio};
    for name in ["GitHub Light", "GitHub Dark", "Edamame"] {
        let theme = Box::leak(Box::new(Theme::builtin(name).unwrap()));
        let fg = theme.normal.fg.unwrap();
        let bg = theme.normal.bg.unwrap();
        let expected = blend(fg, bg, 0.80);
        let ratio = contrast_ratio(expected, bg).unwrap();
        assert!((1.3..2.0).contains(&ratio), "{name} fade contrast {ratio}");
        assert_focus_fade(theme, expected);
    }
    for (name, expected) in [
        ("256 Light", Color::Indexed(250)),
        ("256 Dark", Color::Indexed(237)),
    ] {
        let theme = Box::leak(Box::new(Theme::builtin(name).unwrap()));
        assert_focus_fade(theme, expected);
    }
}

#[test]
fn chinese_sentence_and_paragraph_focus_across_source_and_visual_wraps() {
    let src = "甲句。『乙句跨越\n源行，继续书写！』丙句。\n\n丁段。\n";
    for mode in [Mode::Rendered, Mode::Raw] {
        for width in [12, 32] {
            let theme = Box::leak(Box::new(Theme::default()));
            let mut state = state(src, "继续", theme, mode);
            state.set_viewport_width(width as usize);
            state.sync_reflow_for_mode();
            state.cursor_block_entered_at = None;
            let off = draw(&state, theme, width);
            state.focus_mode = FocusMode::Sentence;
            let sentence = draw(&state, theme, width);
            for ch in ["乙", "源", "写", "！", "』"] {
                check_cell(&off, &sentence, ch, false);
            }
            for ch in ["甲", "丙", "丁"] {
                check_cell(&off, &sentence, ch, true);
            }
            state.focus_mode = FocusMode::Paragraph;
            let paragraph = draw(&state, theme, width);
            for ch in ["甲", "乙", "源", "丙"] {
                check_cell(&off, &paragraph, ch, false);
            }
            check_cell(&off, &paragraph, "丁", true);
            state.focus_mode = FocusMode::Off;
            assert_eq!(off, draw(&state, theme, width));
            assert_eq!(state.buffer.contents(), src);
        }
    }
}

#[test]
fn focus_preserves_selection_and_typewriter_geometry_and_bytes() {
    let theme = Box::leak(Box::new(Theme::default()));
    let src = "前句。当前句。后句。\r\n\r\n末段。\r\n";
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("focus.md");
    std::fs::write(&path, src).unwrap();
    let mut state = EditorState::new(Buffer::load_file(&path).unwrap(), theme);
    state.mode = Mode::Rendered;
    state.set_typewriter_mode(true);
    state.set_viewport_width(14);
    state.cursor.offset = 4;
    state.update_cursor_block();
    state.cursor_block_entered_at = None;
    state.recenter_cursor(24, 14);
    let geometry = (
        state.scroll,
        state.typewriter_padding(),
        state.cursor_screen_row(14),
    );
    let off = draw(&state, theme, 14);
    state.focus_mode = FocusMode::Sentence;
    let on = draw(&state, theme, 14);
    check_cell(&off, &on, "前", true);
    check_cell(&off, &on, "当", false);
    assert_eq!(
        geometry,
        (
            state.scroll,
            state.typewriter_padding(),
            state.cursor_screen_row(14)
        )
    );
    state.selection = Some(Selection {
        anchor: 0,
        active: 5,
    });
    let selected = draw(&state, theme, 14);
    state.focus_mode = FocusMode::Off;
    assert_eq!(selected, draw(&state, theme, 14));
    state.buffer.save_file().unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), src.as_bytes());
}

#[test]
fn focus_moves_with_cursor_and_handles_markdown_units() {
    let theme = Box::leak(Box::new(Theme::default()));
    let src = "# 标题。完整\n\n1. 甲句。乙句！\n2. 丙项。\n\n```\nx = 3.14\ny = 5\n```\n\n丁段。";
    for mode in [Mode::Rendered, Mode::Raw] {
        let mut state = state(src, "乙", theme, mode);
        state.set_viewport_width(40);
        state.sync_reflow_for_mode();
        state.cursor_block_entered_at = None;
        let off = draw(&state, theme, 40);
        state.focus_mode = FocusMode::Sentence;
        let on = draw(&state, theme, 40);
        check_cell(&off, &on, "甲", true);
        check_cell(&off, &on, "句", true); // first occurrence, in 甲句
        check_cell(&off, &on, "乙", false);
        check_cell(&off, &on, "丙", true);
        state.focus_mode = FocusMode::Paragraph;
        check_cell(&off, &draw(&state, theme, 40), "甲", false);
        check_cell(&off, &draw(&state, theme, 40), "丙", true);
        for (needle, kept, outside) in
            [("标题", "完", "甲"), ("x =", "y", "丁"), ("丁", "段", "甲")]
        {
            state.cursor.offset = src[..src.find(needle).unwrap()].chars().count();
            state.update_cursor_block();
            state.cursor_block_entered_at = None;
            state.focus_mode = FocusMode::Off;
            let off = draw(&state, theme, 40);
            state.focus_mode = FocusMode::Sentence;
            let on = draw(&state, theme, 40);
            check_cell(&off, &on, kept, false);
            check_cell(&off, &on, outside, true);
        }
    }
}

fn draw_editor(state: &mut EditorState, theme: &Theme) -> Screen {
    use edamame::{
        terminal::Capabilities,
        ui::{
            bottom_region::{HintContent, HintSet},
            EditorView, EditorViewState,
        },
    };
    let area = Rect::new(0, 0, 40, 24);
    let mut screen = Screen::empty(area);
    EditorView {
        state,
        theme,
        filename: "focus.md",
        show_table_buttons: false,
        table_drop_indicator: None,
        capabilities: &Capabilities::default(),
        show_line_numbers: true,
        is_scrolling: false,
        hint: HintContent::Chords(HintSet::default()),
        vim_mode_label: None,
        visual_kind: None,
        editor_cursor_style: theme.cursor,
        max_width_enabled: false,
        max_width_cols: 0,
        scrollbar_active: false,
    }
    .render(area, &mut screen, &mut EditorViewState::new());
    screen
}

#[test]
fn focus_suspends_for_preview_diff_search_drag_and_modals() {
    use edamame::{config::Action, diff::DiffState, editor::edit_ops, search::SearchState};
    let theme = Box::leak(Box::new(Theme::default()));
    let src = "甲句。乙句。\n\n丙段。\n";
    let mut state = state(src, "乙", theme, Mode::Rendered);
    state.cursor_blink.apply_config(false, 530);
    state.set_viewport_width(40);
    let off = draw_editor(&mut state, theme);
    state.focus_mode = FocusMode::Paragraph;
    let on = draw_editor(&mut state, theme);
    check_cell(&off, &on, "丙", true);
    // Gutter and status/hint region are outside text styling.
    for y in 0..24 {
        assert_eq!(off[(0, y)], on[(0, y)]);
    }
    for y in 22..24 {
        for x in 0..40 {
            assert_eq!(off[(x, y)], on[(x, y)]);
        }
    }

    for mode in [Mode::Raw, Mode::Rendered] {
        state.mode = mode;
        state.sync_reflow_for_mode();
        state.enter_search(SearchState::new("丙".into(), None).unwrap());
        state.focus_mode = FocusMode::Sentence;
        let on = draw_editor(&mut state, theme);
        state.focus_mode = FocusMode::Off;
        assert_eq!(on, draw_editor(&mut state, theme));
        state.exit_search();
        for (drag, modal) in [(true, false), (false, true)] {
            state.drag_in_progress = drag;
            state.modal_open = modal;
            state.focus_mode = FocusMode::Sentence;
            let on = draw_editor(&mut state, theme);
            state.focus_mode = FocusMode::Off;
            assert_eq!(on, draw_editor(&mut state, theme));
        }
        state.drag_in_progress = false;
        state.modal_open = false;
    }
    edit_ops::apply(&mut state, Action::ExitToPreview, 22, 40);
    assert_eq!(state.mode, Mode::Preview);
    state.focus_mode = FocusMode::Sentence;
    let preview = draw_editor(&mut state, theme);
    state.focus_mode = FocusMode::Off;
    assert_eq!(preview, draw_editor(&mut state, theme));
    state.focus_mode = FocusMode::Sentence;
    edit_ops::apply(&mut state, Action::EnterEditMode, 22, 40);
    assert_eq!(state.focus_mode, FocusMode::Sentence);
    state.enter_diff_mode(DiffState::new(src, "变更。\n").unwrap());
    let diff = draw_editor(&mut state, theme);
    state.focus_mode = FocusMode::Off;
    assert_eq!(diff, draw_editor(&mut state, theme));
    state.focus_mode = FocusMode::Paragraph;
    state.exit_diff_mode();
    assert_eq!(state.mode, Mode::Rendered);
    assert_eq!(state.focus_mode, FocusMode::Paragraph);
}

#[test]
fn focus_survives_live_utf8_edits_empty_documents_and_mouse_motion() {
    use crossterm::event::KeyModifiers;
    use edamame::{
        config::Action,
        editor::{edit_ops, mouse_ops},
        input::mouse::MouseAction,
    };
    let theme = Box::leak(Box::new(Theme::default()));
    for mode in [Mode::Rendered, Mode::Raw] {
        let mut empty = state("", "", theme, mode);
        empty.focus_mode = FocusMode::Sentence;
        let on = draw(&empty, theme, 20);
        empty.focus_mode = FocusMode::Off;
        assert_eq!(on, draw(&empty, theme, 20));

        let src = "甲句。乙句。\n\n丙段。";
        let mut state = state(src, "乙", theme, mode);
        state.set_viewport_width(20);
        state.sync_reflow_for_mode();
        state.cursor_block_entered_at = None;
        state.focus_mode = FocusMode::Sentence;
        edit_ops::apply(&mut state, Action::InsertChar('新'), 24, 20);
        if mode == Mode::Raw {
            assert!(state.parsed_dirty);
        }
        let on = draw(&state, theme, 20);
        state.focus_mode = FocusMode::Off;
        let off = draw(&state, theme, 20);
        check_cell(&off, &on, "甲", true);
        check_cell(&off, &on, "新", false);
        let index = off.content.iter().position(|c| c.symbol() == "甲").unwrap();
        let mut drag = None;
        state.focus_mode = FocusMode::Sentence;
        mouse_ops::apply(
            &mut state,
            MouseAction::Click {
                col: (index % 20) as u16,
                row: (index / 20) as u16,
                modifiers: KeyModifiers::NONE,
            },
            &mut drag,
            &[],
            24,
            20,
        );
        mouse_ops::apply(&mut state, MouseAction::Release, &mut drag, &[], 24, 20);
        assert_eq!(state.cursor.offset, 0);
        assert_eq!(state.buffer.contents(), "甲句。新乙句。\n\n丙段。");
        state.cursor_block_entered_at = None;
        let on = draw(&state, theme, 20);
        state.focus_mode = FocusMode::Off;
        check_cell(&draw(&state, theme, 20), &on, "新", true);
    }
}

#[test]
fn unrevealed_reflow_maps_chinese_sentence_through_inline_markdown() {
    let theme = Box::leak(Box::new(Theme::default()));
    let src = "**甲句。** 乙句跨\n源行？丙句。\n";
    let mut state = state(src, "跨", theme, Mode::Rendered);
    state.set_viewport_width(20);
    state.sync_reflow_for_mode();
    state.cursor_block_entered_at = Some(std::time::Instant::now());
    state.cursor_reveal_latched = false;
    assert!(!state.cursor_block_revealed());
    let off = draw(&state, theme, 20);
    state.focus_mode = FocusMode::Sentence;
    let on = draw(&state, theme, 20);
    check_cell(&off, &on, "甲", true);
    check_cell(&off, &on, "源", false);
    check_cell(&off, &on, "？", false);
    check_cell(&off, &on, "丙", true);
}

#[test]
fn focus_with_typewriter_free_scrolling_and_resize() {
    use edamame::{
        config::Action,
        editor::{edit_ops, mouse_ops},
    };
    let theme = Box::leak(Box::new(Theme::default()));
    let src = "甲句。乙句跨越很长很长的中文段落以便测试换行。\n\n丙段。\n".repeat(20);
    for mode in [Mode::Rendered, Mode::Raw] {
        let mut state = state(&src, "乙", theme, mode);
        state.set_typewriter_mode(true);
        state.focus_mode = FocusMode::Sentence;
        state.set_viewport_width(16);
        state.recenter_cursor(24, 16);
        assert_eq!(state.cursor_screen_row(16), 12);
        mouse_ops::scroll_by_mouse(&mut state, 3, 16);
        assert!(state.typewriter_manual_scroll);
        let scrolled = state.typewriter_view_offset();
        let _ = draw(&state, theme, 16);
        state.focus_mode = FocusMode::Paragraph;
        state.typewriter_sync(24, 16);
        assert_eq!(state.typewriter_view_offset(), scrolled);
        assert!(state.typewriter_manual_scroll);
        state.set_viewport_width(22);
        state.typewriter_sync(24, 22);
        assert!(state.typewriter_manual_scroll);
        edit_ops::apply(&mut state, Action::MoveRight, 24, 22);
        assert!(!state.typewriter_manual_scroll);
        assert_eq!(state.cursor_screen_row(22), 12);
    }
}

#[test]
fn raw_focus_follows_sentences_typed_into_a_previously_blank_line() {
    use edamame::{config::Action, editor::edit_ops};
    let theme = Box::leak(Box::new(Theme::default()));
    let mut state = state("", "", theme, Mode::Raw);
    state.set_viewport_width(20);
    for ch in "甲句。乙句。".chars() {
        edit_ops::apply(&mut state, Action::InsertChar(ch), 24, 20);
    }
    assert!(state.parsed_dirty);
    let off = draw(&state, theme, 20);
    state.focus_mode = FocusMode::Sentence;
    let on = draw(&state, theme, 20);
    check_cell(&off, &on, "甲", true);
    check_cell(&off, &on, "乙", false);
}
