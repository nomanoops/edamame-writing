// New file added as part of the edamame-typewriter release preparation.
// Licensed under the Apache License, Version 2.0 (see LICENSE).

//! Writing focus changes foreground styling only. Source positions are independent of wrap,
//! so the same unit survives a resize, raw reveal, and typewriter viewport padding.

use std::{borrow::Cow, ops::Range};

use ratatui::{
    style::{Color, Modifier, Style},
    text::{Line, Span},
};

use crate::{
    config::{sections::FocusMode, themes::util::blend, Theme},
    document::row_map::{self, RawPos},
    editor::{EditorState, Mode},
    markdown::Block,
};

/// Absolute source (line, char column) in the live buffer. Lines survive deferred inline
/// reparsing; parse-time byte offsets do not.
type Position = (usize, usize);

pub(super) struct Focus {
    unit: Range<Position>,
}

impl Focus {
    pub(super) fn new(editor: &EditorState) -> Option<Self> {
        if editor.focus_mode == FocusMode::Off
            || !matches!(editor.mode, Mode::Rendered | Mode::Raw)
            || editor.readonly
            || editor.modal_open
            || editor.selection.is_some()
            || editor.visual_selection.is_some()
            || editor.drag_in_progress
            || editor.search.is_some()
            || editor.substitute_preview.is_some()
            || editor.active_yank_flash().is_some()
        {
            return None;
        }
        let rope = editor.buffer.rope();
        let parsed = &editor.parsed;
        // Ropey also treats some non-LF characters as line breaks. The Markdown row map
        // counts LF only. An ambiguous coordinate space must never dim the cursor's text.
        if rope.len_lines() != parsed.byte_to_line(parsed.source().len()) + 1 {
            return None;
        }
        // A freely scrolled (or otherwise off-screen) cursor has no visible writing unit to
        // frame; dimming everything outside it would fade the whole viewport.
        if editor.viewport_height > 0 {
            let width = editor.viewport_width.max(1);
            let cursor_row = editor.cursor_visual_row(width);
            let content_height = editor
                .viewport_height
                .saturating_sub(editor.typewriter_padding());
            if cursor_row < editor.scroll || cursor_row >= editor.scroll + content_height {
                return None;
            }
        }
        let cursor = editor.cursor.offset.min(rope.len_chars());
        let line = rope.char_to_line(cursor);
        let mut lines = line..line + 1;
        // Raw typing can leave a previously blank line absent from the AST until
        // the next parse. Treat that live line as prose while the parse catches up.
        let mut prose = editor.mode == Mode::Raw && editor.parsed_dirty;
        let mut content_col = 0;
        if let Some((block, first)) = parsed.real_block_at_line(line) {
            if let Some(leaf) = row_map::leaf_at(block, (line - first) as u32) {
                let span = leaf.span();
                lines = first + span.start as usize..first + span.end as usize;
                prose = matches!(leaf, Block::Paragraph { .. });
                if prose {
                    content_col = leaf.src().and_then(|src| src.col(0)).unwrap_or(0) as usize;
                    // An indented block can start beyond the beginning of its source line.
                    if span.start == 0 {
                        let start = parsed.line_start_byte(first);
                        let index = parsed.real_ranges.partition_point(|r| r.end <= start);
                        let prefix = parsed
                            .real_ranges
                            .get(index)
                            .filter(|r| parsed.byte_to_line(r.start) == first)
                            .and_then(|r| parsed.source().get(start..r.start));
                        content_col += prefix.map_or(0, |p| p.chars().count());
                    }
                }
            }
        }
        // A line may have become blank during a deferred inline edit.
        if prose && rope.line(line).chars().all(char::is_whitespace) {
            lines = line..line + 1;
            prose = false;
        }
        let start = rope.line_to_char(lines.start.min(rope.len_lines()));
        let end = rope.line_to_char(lines.end.min(rope.len_lines()));
        let range = if prose && editor.focus_mode == FocusMode::Sentence {
            let chars: Vec<char> = rope.slice(start..end).chars().collect();
            let sentence = sentence_at(&chars, cursor.saturating_sub(start), content_col);
            start + sentence.start..start + sentence.end
        } else {
            start..end
        };
        let position = |offset| {
            let line = rope.char_to_line(offset);
            (line, offset - rope.line_to_char(line))
        };
        Some(Self {
            unit: position(range.start)..position(range.end),
        })
    }

    /// Keep a half-open char-column interval of the raw text actually being painted.
    pub(super) fn raw<'a>(
        &self,
        text: &'a Line<'static>,
        line: usize,
        source_col: usize,
        theme: &Theme,
    ) -> Cow<'a, Line<'static>> {
        let len = char_count(text);
        let start = (line, source_col);
        let end = (line, source_col + len);
        let keep = if self.unit.end <= start || self.unit.start >= end {
            0..0
        } else {
            let lo = if self.unit.start.0 == line {
                self.unit.start.1.saturating_sub(source_col)
            } else {
                0
            };
            let hi = if self.unit.end.0 == line {
                self.unit.end.1.saturating_sub(source_col).min(len)
            } else {
                len
            };
            lo..hi
        };
        shade(text, keep, len, theme)
    }

    /// Use the renderer's own row provenance and exact column map. If a row partially
    /// intersects the unit but cannot be mapped exactly, keep it legible.
    pub(super) fn rendered<'a>(
        &self,
        editor: &'a EditorState,
        index: usize,
        theme: &Theme,
    ) -> Option<Cow<'a, Line<'static>>> {
        let parsed = &editor.parsed;
        let text = parsed.lines.get(index)?;
        let block = parsed.source_map.block_for_rendered_line(index)?;
        let bytes = parsed.source_map.original_range_for_block(block)?;
        let first = parsed.byte_to_line(bytes.start);
        let row = index - parsed.source_map.rendered_lines_for_block(block).start;
        let lines = row_map::lines_of_row(parsed, block, row).unwrap_or_else(|| {
            let line = row_map::line_for_row(parsed, block, row) as u32;
            line..line + 1
        });
        let len = char_count(text);
        let start = (first + lines.start as usize, 0);
        let end = (first + lines.end as usize, 0);
        if self.unit.end <= start || self.unit.start >= end {
            return Some(shade(text, 0..0, len, theme));
        }
        // During a typing burst the live boundaries can differ from this parsed row.
        // The raw reveal below uses live text; a stale rendered row stays fully legible.
        if editor.parsed_dirty {
            return Some(Cow::Borrowed(text));
        }
        let map = |pos: Position| {
            let line = pos.0 - first;
            let prefix = if line == 0 {
                parsed.source()[parsed.line_start_byte(first)..bytes.start]
                    .chars()
                    .count()
            } else {
                0
            };
            row_map::raw_to_rendered_col(
                parsed,
                block,
                row,
                RawPos {
                    line,
                    col: pos.1.saturating_sub(prefix),
                },
            )
        };
        let lo = if self.unit.start <= start {
            Some(0)
        } else {
            map(self.unit.start)
        };
        let hi = if self.unit.end >= end {
            Some(len)
        } else {
            map(self.unit.end)
        };
        Some(match lo.zip(hi) {
            Some((lo, hi)) if lo < hi => shade(text, lo..hi, len, theme),
            _ => Cow::Borrowed(text),
        })
    }
}

fn char_count(line: &Line<'_>) -> usize {
    line.spans
        .iter()
        .map(|span| span.content.chars().count())
        .sum()
}

/// The cursor is an insertion point: whitespace after a terminator belongs to the
/// preceding sentence until the cursor reaches the next sentence's first character.
fn sentence_at(chars: &[char], cursor: usize, content_col: usize) -> Range<usize> {
    let mut start = 0;
    let mut i = content_col.min(chars.len());
    while i < chars.len() {
        if !matches!(chars[i], '。' | '！' | '？' | '!' | '?' | '.')
            || (chars[i] == '.' && !period_ends_sentence(chars, i))
        {
            i += 1;
            continue;
        }
        i += 1;
        while i < chars.len()
            && matches!(
                chars[i],
                '。' | '！'
                    | '？'
                    | '!'
                    | '?'
                    | '.'
                    | '”'
                    | '’'
                    | '」'
                    | '』'
                    | '》'
                    | '〉'
                    | '）'
                    | '】'
                    | '〕'
                    | '"'
                    | '\''
                    | ')'
                    | ']'
                    | '}'
                    | '*'
                    | '_'
                    | '`'
            )
        {
            i += 1;
        }
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        if cursor < i || i == chars.len() {
            return start..i;
        }
        start = i;
    }
    start..chars.len()
}

fn period_ends_sentence(chars: &[char], i: usize) -> bool {
    // Internal decimal, abbreviation, domain and version dots ordinarily have no
    // following space. Permit adjacent CJK text and closing punctuation.
    if chars
        .get(i + 1)
        .is_some_and(|c| c.is_ascii_alphanumeric() || *c == '/')
    {
        return false;
    }
    if matches!(chars.get(i + 1), Some('０'..='９'))
        && matches!(
            i.checked_sub(1).and_then(|prev| chars.get(prev)),
            Some('0'..='9' | '０'..='９')
        )
    {
        return false;
    }
    let start = chars[..i]
        .iter()
        .rposition(|c| !c.is_ascii_alphabetic() && *c != '.')
        .map_or(0, |p| p + 1);
    let word: String = chars[start..i].iter().collect();
    if !word.is_empty()
        && word
            .split('.')
            .all(|part| part.len() == 1 && part.as_bytes()[0].is_ascii_alphabetic())
    {
        return false;
    }
    !matches!(
        word.to_ascii_lowercase().as_str(),
        "mr" | "mrs" | "ms" | "dr" | "prof" | "sr" | "jr" | "st" | "vs" | "etc" | "fig" | "no"
    )
}

/// How far non-focus foreground ink fades toward the surface it sits on. 80% leaves roughly
/// one fifth of the original color, intentionally landing near 1.5:1 contrast so surrounding
/// text drops back without changing the background or the focused text.
const FOCUS_FADE: f32 = 0.80;

/// Preserve all background and text attributes. Only the outside foreground changes, fading
/// toward that span's own surface so highlighted rows keep their background. Indexed themes
/// stay indexed by snapping the blended ink to the nearest xterm cube slot; monochrome and
/// terminal-owned colors without a resolvable surface use terminal DIM.
fn muted(style: Style, theme: &Theme) -> Style {
    let fg = style.fg.or(theme.normal.fg).unwrap_or(theme.palette.text);
    let bg = style.bg.or(theme.normal.bg).unwrap_or(theme.palette.bg);
    let (Some(fg_rgb), Some(bg_rgb)) = (super::dim::color_to_rgb(fg), super::dim::color_to_rgb(bg))
    else {
        return style.add_modifier(Modifier::DIM);
    };
    let rgb = |[r, g, b]: [u8; 3]| Color::Rgb(r, g, b);
    let target = blend(rgb(fg_rgb), rgb(bg_rgb), FOCUS_FADE);
    let faded = match fg {
        Color::Rgb(..) => target,
        Color::Indexed(_) => nearest_indexed(target).unwrap_or(target),
        _ => return style.add_modifier(Modifier::DIM),
    };
    style.fg(faded)
}

/// Nearest xterm-256 slot (excluding the terminal-remappable 0–15 colors) to an RGB target, so
/// an indexed theme's focus fade keeps emitting indexed SGR codes.
fn nearest_indexed(target: Color) -> Option<Color> {
    let [tr, tg, tb] = super::dim::color_to_rgb(target)?;
    (16..=255)
        .filter_map(|i| {
            let [r, g, b] = super::dim::color_to_rgb(Color::Indexed(i as u8))?;
            let distance = (r as i32 - tr as i32).pow(2)
                + (g as i32 - tg as i32).pow(2)
                + (b as i32 - tb as i32).pow(2);
            Some((distance, i))
        })
        .min_by_key(|&(distance, index)| (distance, index))
        .map(|(_, index)| Color::Indexed(index as u8))
}

/// Split spans only at the two focus boundaries; text, line style and char geometry
/// are identical. The regular painter still owns wrapping and cursor composition.
fn shade<'a>(
    line: &'a Line<'static>,
    keep: Range<usize>,
    len: usize,
    theme: &Theme,
) -> Cow<'a, Line<'static>> {
    if keep.start == 0 && keep.end >= len {
        return Cow::Borrowed(line);
    }
    let mut result = Line {
        style: line.style,
        alignment: line.alignment,
        spans: Vec::with_capacity(line.spans.len() + 2),
    };
    let mut col = 0;
    for span in &line.spans {
        let count = span.content.chars().count();
        let lo = keep.start.saturating_sub(col).min(count);
        let hi = keep.end.saturating_sub(col).min(count);
        if lo == 0 && hi == count {
            result.spans.push(span.clone());
        } else {
            let dim = muted(line.style.patch(span.style), theme);
            let byte = |n| {
                span.content
                    .char_indices()
                    .nth(n)
                    .map_or(span.content.len(), |(i, _)| i)
            };
            for (range, style) in [(0..lo, dim), (lo..hi, span.style), (hi..count, dim)] {
                if !range.is_empty() {
                    result.spans.push(Span::styled(
                        span.content[byte(range.start)..byte(range.end)].to_owned(),
                        style,
                    ));
                }
            }
        }
        col += count;
    }
    Cow::Owned(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn current(text: &str, needle: &str) -> String {
        let chars: Vec<char> = text.chars().collect();
        let cursor = text[..text.find(needle).unwrap()].chars().count();
        chars[sentence_at(&chars, cursor, 0)].iter().collect()
    }

    #[test]
    fn sentences_include_closing_punctuation_and_source_breaks() {
        let text = "你好。『下一句跨\n行！』再下一句？";
        assert_eq!(current(text, "跨"), "『下一句跨\n行！』");
        assert_eq!(current(text, "再"), "再下一句？");
        assert_eq!(current("One! \"Two?\" Three.", "Two"), "\"Two?\" ");
    }

    #[test]
    fn common_periods_do_not_split_numbers_or_abbreviations() {
        let text = "Dr. Li measured 3.14, e.g. in v1.2. Next.";
        assert_eq!(
            current(text, "measured"),
            "Dr. Li measured 3.14, e.g. in v1.2. "
        );
        assert_eq!(current(text, "Next"), "Next.");
        assert_eq!(
            current("A. Smith writes. Next.", "Smith"),
            "A. Smith writes. "
        );
    }

    #[test]
    fn periods_between_fullwidth_decimal_digits_do_not_split_sentences() {
        let text = "値は３.１４です。次の文。";
        assert_eq!(current(text, "３"), "値は３.１４です。");
        assert_eq!(current(text, "１"), "値は３.１４です。");
        assert_eq!(current(text, "次"), "次の文。");
        assert_eq!(current("完了.２番目。", "２"), "２番目。");
    }

    #[test]
    fn theme_relative_dimming_strongly_fades_to_background() {
        use crate::config::themes::util::{blend, contrast_ratio};
        for name in [
            "Edamame",
            "GitHub Light",
            "GitHub Dark",
            "256 Dark",
            "256 Light",
        ] {
            let theme = Theme::builtin(name).unwrap();
            let style = theme.normal;
            let dim = muted(style, &theme);
            assert_eq!(dim.bg, style.bg);
            let rgb = |c| {
                let [r, g, b] = super::super::dim::color_to_rgb(c).unwrap();
                Color::Rgb(r, g, b)
            };
            let fg = style.fg.unwrap();
            let bg = style.bg.unwrap();
            match (fg, bg) {
                (Color::Rgb(..), Color::Rgb(..)) => {
                    assert_eq!(dim.fg, Some(blend(fg, bg, 0.80)), "{name}");
                }
                _ => {
                    let expected = if name == "256 Dark" {
                        Color::Indexed(237)
                    } else {
                        Color::Indexed(250)
                    };
                    assert_eq!(dim.fg, Some(expected), "{name}");
                }
            }
            let old = contrast_ratio(rgb(fg), rgb(bg)).unwrap();
            let new = contrast_ratio(rgb(dim.fg.unwrap()), rgb(bg)).unwrap();
            assert!(
                new > 1.0 && new < 2.0 && new < old,
                "{name}: {old} -> {new}"
            );
        }
    }

    #[test]
    fn focus_suspends_while_a_typewriter_free_scroll_moves_the_cursor_offscreen() {
        use crate::document::Buffer;
        let theme: &'static Theme = Box::leak(Box::new(Theme::default()));
        let src = (0..40)
            .map(|i| format!("line {i:02}\n"))
            .collect::<String>();
        for mode in [Mode::Rendered, Mode::Raw] {
            let mut state = EditorState::new(Buffer::from_str(&src), theme);
            state.mode = mode;
            state.set_viewport_width(20);
            state.set_typewriter_mode(true);
            state.focus_mode = FocusMode::Paragraph;
            state.cursor.offset = state.buffer.line_to_char(20);
            state.update_cursor_block();
            state.cursor_block_entered_at = None;
            state.recenter_cursor(10, 20);
            assert!(Focus::new(&state).is_some(), "{mode:?}: cursor visible");

            // Free-scroll the viewport far enough that the cursor leaves the viewport.
            state.typewriter_scroll_by(12, 10, 20);
            assert!(
                state.cursor_visual_row(20) < state.scroll,
                "{mode:?}: cursor must be offscreen"
            );
            assert!(
                Focus::new(&state).is_none(),
                "{mode:?}: offscreen cursor must suspend focus dimming"
            );
        }
    }
}
