use gpui_kit::component::StyledExt;
use gpui_kit::{
    App, ClickEvent, InteractiveElement, IntoElement, ParentElement, Pixels,
    StatefulInteractiveElement, Styled, Window, div, px, rgb,
};
use json_engine::ValidationStatus;

use crate::ui::localize_json_error_message;
use crate::ui::panel::palette;

fn render_shortcut_item(key: &'static str, action: &'static str) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(px(4.0))
        .flex_shrink_0()
        .child(
            div()
                .px(px(4.5))
                .py(px(0.5))
                .rounded(px(4.0))
                .bg(rgb(palette::CARD_BG))
                .border_1()
                .border_color(rgb(palette::BORDER_SUBTLE))
                .text_size(px(10.5))
                .font_medium()
                .text_color(rgb(palette::INK_SECONDARY))
                .child(key),
        )
        .child(
            div()
                .text_size(px(11.0))
                .text_color(rgb(palette::INK_TERTIARY))
                .child(action),
        )
}

/// Bottom real-time JSON validation status bar with clickable error location jump
/// and quiet micro-keycap shortcut hints.
pub fn render_status_bar(
    status: &ValidationStatus,
    line_count: usize,
    char_count: usize,
    pinned: bool,
    bottom_corner_radius: Pixels,
    on_jump_error: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let (dot_color, text_color, label, meta, is_error) = match status {
        ValidationStatus::Empty => (
            palette::STATUS_MUTED,
            palette::INK_TERTIARY,
            "等待输入 JSON 内容".to_string(),
            None,
            false,
        ),
        ValidationStatus::Valid => (
            palette::STATUS_OK,
            palette::INK_SECONDARY,
            "JSON 有效".to_string(),
            Some(format!("{line_count} 行 · {char_count} 字符")),
            false,
        ),
        ValidationStatus::Invalid(err) => (
            palette::STATUS_ERR,
            palette::ERR_TEXT,
            format!(
                "第 {} 行，第 {} 列 · {}",
                err.line,
                err.column,
                localize_json_error_message(&err.message)
            ),
            None,
            true,
        ),
    };

    #[cfg(target_os = "macos")]
    let shortcuts: [(&'static str, &'static str); 3] = if pinned {
        [("⌘↵", "复制"), ("⌘P", "取消固定"), ("⌘N", "新开")]
    } else {
        [("⌘↵", "复制"), ("⌘P", "固定"), ("Esc", "关闭")]
    };
    #[cfg(not(target_os = "macos"))]
    let shortcuts: [(&'static str, &'static str); 3] = if pinned {
        [("Ctrl+↵", "复制"), ("Ctrl+P", "取消固定"), ("Ctrl+N", "新开")]
    } else {
        [("Ctrl+↵", "复制"), ("Ctrl+P", "固定"), ("Esc", "关闭")]
    };

    let status_pill = div()
        .id("status-validation-pill")
        .flex()
        .items_center()
        .flex_1()
        .min_w_0()
        .gap(px(6.0))
        .overflow_hidden()
        .child(
            div()
                .flex_shrink_0()
                .size(px(6.5))
                .rounded_full()
                .bg(rgb(dot_color)),
        )
        .child(
            div()
                .min_w_0()
                .text_size(px(11.5))
                .font_medium()
                .text_color(rgb(text_color))
                .truncate()
                .child(label),
        )
        .children(meta.map(|stats| {
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .flex_shrink_0()
                .child(
                    div()
                        .w(px(1.0))
                        .h(px(10.0))
                        .bg(rgb(palette::BORDER_SUBTLE)),
                )
                .child(
                    div()
                        .whitespace_nowrap()
                        .text_size(px(11.0))
                        .text_color(rgb(palette::INK_TERTIARY))
                        .child(stats),
                )
        }));

    let status_pill = if is_error {
        status_pill
            .px(px(6.0))
            .py(px(2.0))
            .rounded(px(6.0))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(palette::ERR_TINT)))
            .active(|s| s.bg(rgb(palette::ERR_BORDER)))
            .on_click(on_jump_error)
            .child(
                div()
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .px(px(6.0))
                    .py(px(1.0))
                    .rounded(px(4.0))
                    .bg(rgb(palette::ERR_TINT))
                    .border_1()
                    .border_color(rgb(palette::ERR_BORDER))
                    .text_size(px(10.5))
                    .font_medium()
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
        .h(px(34.0))
        .px(px(14.0))
        .bg(rgb(palette::HEADER_BG))
        .rounded_bl(bottom_corner_radius)
        .rounded_br(bottom_corner_radius)
        .border_t_1()
        .border_color(rgb(palette::BORDER_SUBTLE))
        .child(status_pill)
        .child(
            div()
                .flex()
                .items_center()
                .flex_shrink_0()
                .gap(px(10.0))
                .child(render_shortcut_item(shortcuts[0].0, shortcuts[0].1))
                .child(render_shortcut_item(shortcuts[1].0, shortcuts[1].1))
                .child(render_shortcut_item(shortcuts[2].0, shortcuts[2].1)),
        )
}
