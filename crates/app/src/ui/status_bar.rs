use gpui_kit::{
    App, ClickEvent, InteractiveElement, IntoElement, ParentElement, Pixels,
    StatefulInteractiveElement, Styled, Window, div, px, rgb,
};
use json_engine::ValidationStatus;

use crate::ui::localize_json_error_message;
use crate::ui::panel::palette;

/// Bottom real-time JSON validation status bar with clickable error location jump.
pub fn render_status_bar(
    status: &ValidationStatus,
    line_count: usize,
    char_count: usize,
    pinned: bool,
    bottom_corner_radius: Pixels,
    on_jump_error: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let (dot_color, text_color, label, is_error) = match status {
        ValidationStatus::Empty => (
            palette::STATUS_MUTED,
            palette::INK_SECONDARY,
            "空白 · 粘贴或输入内容".to_string(),
            false,
        ),
        ValidationStatus::Valid => (
            palette::STATUS_OK,
            palette::INK_SECONDARY,
            format!("JSON 有效 · {line_count} 行 · {char_count} 字符"),
            false,
        ),
        ValidationStatus::Invalid(err) => (
            palette::STATUS_ERR,
            palette::STATUS_ERR,
            format!(
                "第 {} 行，第 {} 列 · {}",
                err.line,
                err.column,
                localize_json_error_message(&err.message)
            ),
            true,
        ),
    };

    #[cfg(target_os = "macos")]
    let shortcut_hint = if pinned {
        "⌘+Enter 复制 · ⌘P 取消固定 · ⌘N 新开"
    } else {
        "⌘+Enter 复制 · ⌘P 固定 · Esc 关闭"
    };
    #[cfg(not(target_os = "macos"))]
    let shortcut_hint = if pinned {
        "Ctrl+Enter 复制 · Ctrl+P 取消固定 · Ctrl+N 新开"
    } else {
        "Ctrl+Enter 复制 · Ctrl+P 固定 · Esc 关闭"
    };

    let status_pill = div()
        .id("status-validation-pill")
        .flex()
        .items_center()
        .flex_1()
        .min_w_0()
        .gap(px(7.0))
        .overflow_hidden()
        .child(
            div()
                .flex_shrink_0()
                .size(px(7.0))
                .rounded_full()
                .bg(rgb(dot_color)),
        )
        .child(
            div()
                .min_w_0()
                .text_xs()
                .text_color(rgb(text_color))
                .truncate()
                .child(label),
        );

    let status_pill = if is_error {
        status_pill
            .px(px(6.0))
            .py(px(2.0))
            .rounded(px(5.0))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(palette::ERR_TINT)))
            .active(|s| s.bg(rgb(palette::ERR_BORDER)))
            .on_click(on_jump_error)
            .child(
                div()
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .px(px(5.0))
                    .py(px(1.0))
                    .rounded(px(4.0))
                    .bg(rgb(palette::ERR_TINT))
                    .border_1()
                    .border_color(rgb(palette::ERR_BORDER))
                    .text_xs()
                    .text_color(rgb(palette::ERR_TEXT))
                    .child("定位"),
            )
    } else {
        status_pill
    };

    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .h(px(32.0))
        .px(px(14.0))
        .bg(rgb(palette::HEADER_BG))
        .rounded_bl(bottom_corner_radius)
        .rounded_br(bottom_corner_radius)
        .border_t_1()
        .border_color(rgb(palette::BORDER_SUBTLE))
        .child(status_pill)
        .child(
            div()
                .flex_shrink_0()
                .whitespace_nowrap()
                .text_xs()
                .text_color(rgb(palette::INK_TERTIARY))
                .child(shortcut_hint),
        )
}
