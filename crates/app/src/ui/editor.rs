use gpui_kit::base::input::{Diagnostic, DiagnosticSeverity};
use gpui_kit::component::input::{Editor, EditorState, GutterStyle, Position, RopeExt, TabSize};
use gpui_kit::{App, AppContext, Context, Entity, IntoElement, Styled, Window, px, relative, rgb};
use json_engine::ValidationStatus;

use crate::ui::json_highlight::json_highlighter_factory;
use crate::ui::localize_json_error_message;
use crate::ui::panel::palette;

/// Create a JSON-highlighted code editor state with line numbers, folding, and 2-space indent.
pub fn create_json_editor_state(
    initial_text: &str,
    window: &mut Window,
    cx: &mut App,
) -> Entity<EditorState> {
    let initial = initial_text.to_string();
    cx.new(|cx| {
        let mut state = EditorState::new(window, cx)
            .language("json")
            .line_number(true)
            .folding(true)
            .soft_wrap(false)
            .tab_size(TabSize {
                tab_size: 2,
                hard_tabs: false,
            })
            .placeholder("粘贴或输入 JSON、JSON5、CSV/TSV、HTTP 请求头或 URL 查询参数...");
        state.set_highlighter_factory(json_highlighter_factory(), cx);
        state.set_value(initial, window, cx);
        state
    })
}

/// Maximum number of characters highlighted by a single inline JSON diagnostic span.
const MAX_DIAGNOSTIC_SPAN_CHARS: usize = 24;

/// Update inline error diagnostics inside the code editor based on real-time JSON validation.
pub fn sync_validation_diagnostics(
    state: &mut EditorState,
    status: &ValidationStatus,
    cx: &mut Context<EditorState>,
) {
    let text = state.text().clone();
    if let Some(diagnostics) = state.diagnostics_mut() {
        diagnostics.reset(&text);
        if let ValidationStatus::Invalid(err) = status {
            let total_lines = text.lines_len();
            if let Some((start, end)) =
                compute_diagnostic_range(total_lines, err.line, err.column, |idx| {
                    text.slice_line(idx).to_string()
                })
            {
                diagnostics.push(
                    Diagnostic::new(start..end, localize_json_error_message(&err.message))
                        .with_severity(DiagnosticSeverity::Error)
                        .with_source("json"),
                );
            }
        }
    }
    cx.notify();
}

/// Compute a visible token-level `(start, end)` diagnostic range for a 1-based JSON syntax error.
///
/// Expands from the exact error column across the offending token (quoted string, identifier,
/// or number) up to [`MAX_DIAGNOSTIC_SPAN_CHARS`]. If the error falls on an empty line (such as
/// an unclosed object/array at trailing EOF), walks back to mark the end of the nearest non-empty
/// preceding line so the error remains clearly visible in the editor.
fn compute_diagnostic_range(
    total_lines: usize,
    err_line: usize,
    err_column: usize,
    mut line_text: impl FnMut(usize) -> String,
) -> Option<(Position, Position)> {
    if total_lines == 0 {
        return None;
    }

    let mut line_idx = err_line.saturating_sub(1).min(total_lines - 1);
    let mut chars = visible_line_chars(&line_text(line_idx));
    let mut fell_back = false;

    if chars.is_empty() {
        fell_back = true;
        while line_idx > 0 {
            line_idx -= 1;
            let candidate = visible_line_chars(&line_text(line_idx));
            if !candidate.is_empty() {
                chars = candidate;
                break;
            }
        }
    }

    if chars.is_empty() {
        return None;
    }

    let raw_col = if fell_back {
        chars.len() - 1
    } else {
        err_column.saturating_sub(1)
    };
    let (start_col, end_col) = expand_token_span(&chars, raw_col);
    if start_col >= end_col {
        return None;
    }

    Some((
        Position::new(line_idx as u32, start_col as u32),
        Position::new(line_idx as u32, end_col as u32),
    ))
}

fn visible_line_chars(line: &str) -> Vec<char> {
    line.trim_end_matches(['\r', '\n']).chars().collect()
}

fn expand_token_span(chars: &[char], raw_col: usize) -> (usize, usize) {
    let len = chars.len();
    if len == 0 {
        return (0, 0);
    }

    let start = raw_col.min(len - 1);
    let max_end = (start + MAX_DIAGNOSTIC_SPAN_CHARS).min(len);
    let first = chars[start];

    let end = if first == '"' || first == '\'' {
        let mut idx = start + 1;
        while idx < max_end {
            if chars[idx] == '\\' {
                idx = (idx + 2).min(max_end);
                continue;
            }
            let ch = chars[idx];
            idx += 1;
            if ch == first {
                break;
            }
        }
        idx
    } else if is_word_or_number_char(first) {
        let mut idx = start + 1;
        while idx < max_end && is_word_or_number_char(chars[idx]) {
            idx += 1;
        }
        idx
    } else {
        (start + 1).min(len)
    };

    (start, end.max((start + 1).min(len)))
}

fn is_word_or_number_char(ch: char) -> bool {
    ch.is_alphanumeric() || matches!(ch, '_' | '-' | '.' | '+' | '$')
}

/// Render the styled JSON code editor with airy line rhythm and quiet Apple-inspired gutter.
pub fn render_json_editor(state: &Entity<EditorState>) -> impl IntoElement {
    let gutter = GutterStyle::default()
        .with_gap(px(16.0))
        .with_line_number_font_size(px(11.5))
        .with_line_number_color(rgb(palette::LINE_NUMBER).into())
        .with_active_line_number_color(rgb(palette::INK_SECONDARY).into());

    Editor::new(state)
        .size_full()
        .h_full()
        .text_size(px(13.0))
        .line_height(relative(1.65))
        .appearance(false)
        .bordered(false)
        .gutter_style(gutter)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range_for(src: &str, err_line: usize, err_col: usize) -> Option<(Position, Position)> {
        let lines: Vec<&str> = src.split('\n').collect();
        compute_diagnostic_range(lines.len(), err_line, err_col, |idx| {
            lines[idx].to_string()
        })
    }

    #[test]
    fn expands_quoted_key_and_identifier_tokens() {
        let missing_comma = "{\n  \"a\": 1\n  \"next_key\": 2\n}";
        let (start, end) = range_for(missing_comma, 3, 3).expect("span for quoted key");
        assert_eq!(start, Position::new(2, 2));
        assert_eq!(end, Position::new(2, 12)); // `"next_key"`

        let unquoted_key = "{\n  userName: \"alice\"\n}";
        let (start, end) = range_for(unquoted_key, 2, 3).expect("span for identifier");
        assert_eq!(start, Position::new(1, 2));
        assert_eq!(end, Position::new(1, 10)); // `userName`
    }

    #[test]
    fn caps_long_string_span_and_keeps_punctuation_single_char() {
        let long_token = "{\"a\": 1 \"this_is_a_very_long_key_name_exceeding_cap\": 2}";
        let (start, end) = range_for(long_token, 1, 9).expect("capped span");
        assert_eq!(start, Position::new(0, 8));
        assert_eq!(end, Position::new(0, 8 + MAX_DIAGNOSTIC_SPAN_CHARS as u32));

        let trailing_comma = "{\n  \"a\": 1,\n}";
        let (start, end) = range_for(trailing_comma, 3, 1).expect("punctuation span");
        assert_eq!(start, Position::new(2, 0));
        assert_eq!(end, Position::new(2, 1));
    }

    #[test]
    fn falls_back_to_previous_non_empty_line_on_blank_eof_line() {
        let unclosed = "{\n  \"a\": 1\n";
        let (start, end) = range_for(unclosed, 3, 1).expect("fallback span");
        assert_eq!(start, Position::new(1, 7));
        assert_eq!(end, Position::new(1, 8));
    }
}
