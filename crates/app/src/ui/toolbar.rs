use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonRounded, ButtonVariants};
use gpui_kit::component::{Icon, Placement, StyledExt};
use gpui_kit::{
    App, ClickEvent, InteractiveElement, IntoElement, ParentElement, Pixels, Styled, Window,
    WindowControlArea, div, px, rgb,
};
use json_engine::SourceFormat;

use crate::ui::panel::palette;

const TOOLTIP_DELAY: Duration = Duration::from_millis(260);

const BRACES_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.25" stroke-linecap="round" stroke-linejoin="round"><path d="M8 3H7a2 2 0 0 0-2 2v5a2 2 0 0 1-2 2 2 2 0 0 1 2 2v5c0 1.1.9 2 2 2h1"/><path d="M16 21h1a2 2 0 0 0 2-2v-5c0-1.1.9-2 2-2a2 2 0 0 1-2-2V5a2 2 0 0 0-2-2h-1"/></svg>"#;

const FORMAT_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.25" stroke-linecap="round" stroke-linejoin="round"><path d="M3.5 6h17"/><path d="M8.5 10h12"/><path d="M8.5 14h9"/><path d="M3.5 18h14"/></svg>"#;

const MINIFY_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.25" stroke-linecap="round" stroke-linejoin="round"><path d="M2.5 12H9"/><path d="m6 8.5 3.5 3.5L6 15.5"/><path d="M21.5 12H15"/><path d="m18 8.5-3.5 3.5L18 15.5"/><path d="M12 4.5v15"/></svg>"#;

const ESCAPE_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.35" stroke-linecap="round" stroke-linejoin="round"><path d="M4.5 4.5 10.5 19.5"/><path d="M15 5.5v5"/><path d="M19.5 5.5v5"/></svg>"#;

const UNESCAPE_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.35" stroke-linecap="round" stroke-linejoin="round"><path d="M4.5 5.5v5"/><path d="M9 5.5v5"/><path d="M10.5 14.5H20"/><path d="m16 10.5 4 4-4 4"/></svg>"#;

const CLIPBOARD_PASTE_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.15" stroke-linecap="round" stroke-linejoin="round"><path d="M11 14h10"/><path d="M16 4h2a2 2 0 0 1 2 2v1.344"/><path d="m17 18 4-4-4-4"/><path d="M8 4H6a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h12a2 2 0 0 0 1.793-1.113"/><rect x="8" y="2" width="8" height="4" rx="1"/></svg>"#;

const FOLD_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.25" stroke-linecap="round" stroke-linejoin="round"><path d="m6.5 20 5.5-5.5L17.5 20"/><path d="m6.5 4 5.5 5.5L17.5 4"/></svg>"#;

const UNFOLD_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.25" stroke-linecap="round" stroke-linejoin="round"><path d="m6.5 14.5 5.5 5.5 5.5-5.5"/><path d="m6.5 9.5 5.5-5.5 5.5 5.5"/></svg>"#;

pub(crate) const COPY_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><rect width="14" height="14" x="8" y="8" rx="2" ry="2"/><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"/></svg>"#;

pub(crate) const CHECK_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"><path d="M20 6 9 17l-5-5"/></svg>"#;

const PIN_OUTLINE_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.15" stroke-linecap="round" stroke-linejoin="round"><g transform="rotate(35 12 12)"><path d="M12 17v5"/><path d="M9 10.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V7a1 1 0 0 1 1-1 2 2 0 0 0 0-4H8a2 2 0 0 0 0 4 1 1 0 0 1 1 1z"/></g></svg>"#;

const PIN_FILLED_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.15" stroke-linecap="round" stroke-linejoin="round"><path d="M12 17v5"/><path fill="currentColor" d="M9 10.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V7a1 1 0 0 1 1-1 2 2 0 0 0 0-4H8a2 2 0 0 0 0 4 1 1 0 0 1 1 1z"/></svg>"#;

pub(crate) const CLOSE_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.3" stroke-linecap="round" stroke-linejoin="round"><path d="M17.5 6.5 6.5 17.5"/><path d="m6.5 6.5 11 11"/></svg>"#;

const ICON_INK: u32 = 0x3D3D43;
const ICON_INK_MUTED: u32 = 0x5A5A62;

pub type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

pub struct ToolbarCallbacks {
    pub on_pretty: ClickHandler,
    pub on_minify: ClickHandler,
    pub on_escape: ClickHandler,
    pub on_unescape: ClickHandler,
    pub on_reload: ClickHandler,
    pub on_toggle_fold: ClickHandler,
    pub on_copy_hide: ClickHandler,
    pub on_toggle_pin: ClickHandler,
    pub on_close: ClickHandler,
}

fn source_format_label(format: SourceFormat) -> &'static str {
    match format {
        SourceFormat::Json => "JSON",
        SourceFormat::Json5 => "JSON5",
        SourceFormat::TableTsv => "TSV 表格",
        SourceFormat::TableCsv => "CSV 表格",
        SourceFormat::KeyValue => "键值对",
        SourceFormat::QueryString => "查询参数",
        SourceFormat::PlainText => "原文",
    }
}

fn toolbar_divider() -> impl IntoElement {
    div()
        .w(px(1.0))
        .h(px(15.0))
        .mx(px(4.0))
        .bg(rgb(palette::BORDER_SUBTLE))
}

fn icon_action_button(
    id: &'static str,
    svg_data: &'static [u8],
    variant: ButtonCustomVariant,
    label: &'static str,
    tooltip: &'static str,
    on_click: ClickHandler,
) -> Button {
    // Default `Size::Medium` renders the SVG icon at a crisp 16px inside a 28×28px toolbar button.
    Button::new(id)
        .custom(variant)
        .w(px(28.0))
        .h(px(28.0))
        .rounded(ButtonRounded::Size(px(7.0)))
        .icon(Icon::empty().data(svg_data))
        .accessibility_label(label)
        .tooltip(tooltip)
        .tooltip_placement(Placement::Bottom)
        .tooltip_show_delay(TOOLTIP_DELAY)
        .on_click(on_click)
}

/// Restrained Apple-style top toolbar with drag handle, format pill, and unified SVG icon actions.
pub fn render_toolbar(
    source_format: SourceFormat,
    info_feedback: Option<&str>,
    folded: bool,
    pinned: bool,
    top_corner_radius: Pixels,
    callbacks: ToolbarCallbacks,
    cx: &App,
) -> impl IntoElement {
    // Clean ghost icon button at rest (transparent fill) with soft pill highlight on hover.
    let ghost_icon = ButtonCustomVariant::new(cx)
        .foreground(rgb(ICON_INK).into())
        .hover(rgb(palette::HOVER_BG).into())
        .active(rgb(palette::ACTIVE_BG).into());

    // Toggled state (pinned / folded): `ButtonCustomVariant` blends `color` at 20% opacity at rest,
    // yielding a crisp soft Apple-blue pill with accented foreground icon.
    let active_icon = ButtonCustomVariant::new(cx)
        .color(rgb(palette::ACCENT).into())
        .foreground(rgb(palette::ACCENT).into())
        .hover(rgb(palette::ACCENT_BORDER).into())
        .active(rgb(palette::ACCENT_BORDER).into());

    let close_icon = ButtonCustomVariant::new(cx)
        .foreground(rgb(ICON_INK_MUTED).into())
        .hover(rgb(palette::HOVER_BG).into())
        .active(rgb(palette::ACTIVE_BG).into());

    let just_copied = info_feedback == Some("已复制");

    #[cfg(target_os = "macos")]
    let (tip_pretty, tip_minify, tip_fold, tip_copy, tip_pin, tip_close) = (
        "格式化 JSON (⌘E)",
        "压缩为单行 JSON (⌘M)",
        if folded {
            "全部展开 (⌘⌥])"
        } else {
            "折叠节点 (⌘⌥[)"
        },
        if pinned {
            "复制 JSON (⌘↵ · 面板已固定)"
        } else {
            "复制 JSON 并关闭面板 (⌘↵)"
        },
        if pinned {
            "已固定 · 点击取消 (⌘P)"
        } else {
            "固定面板，防止误触关闭并支持多开对比 (⌘P)"
        },
        "关闭面板 (Esc)",
    );
    #[cfg(not(target_os = "macos"))]
    let (tip_pretty, tip_minify, tip_fold, tip_copy, tip_pin, tip_close) = (
        "格式化 JSON (Ctrl+E)",
        "压缩为单行 JSON (Ctrl+M)",
        if folded {
            "全部展开 (Ctrl+Shift+])"
        } else {
            "折叠节点 (Ctrl+Shift+[)"
        },
        if pinned {
            "复制 JSON (Ctrl+Enter · 面板已固定)"
        } else {
            "复制 JSON 并关闭面板 (Ctrl+Enter)"
        },
        if pinned {
            "已固定 · 点击取消 (Ctrl+P)"
        } else {
            "固定面板，防止误触关闭并支持多开对比 (Ctrl+P)"
        },
        "关闭面板 (Esc)",
    );

    let pretty_button = icon_action_button(
        "btn-pretty",
        FORMAT_SVG,
        ghost_icon,
        "格式化 JSON",
        tip_pretty,
        callbacks.on_pretty,
    );

    let minify_button = icon_action_button(
        "btn-minify",
        MINIFY_SVG,
        ghost_icon,
        "压缩 JSON",
        tip_minify,
        callbacks.on_minify,
    );

    let escape_button = icon_action_button(
        "btn-escape",
        ESCAPE_SVG,
        ghost_icon,
        "转义 JSON 字符串",
        "转义为 JSON 字符串",
        callbacks.on_escape,
    );

    let unescape_button = icon_action_button(
        "btn-unescape",
        UNESCAPE_SVG,
        ghost_icon,
        "去转义 JSON 字符串",
        "反转义 JSON 字符串",
        callbacks.on_unescape,
    );

    let reload_button = icon_action_button(
        "btn-reload",
        CLIPBOARD_PASTE_SVG,
        ghost_icon,
        "从剪贴板重新读取",
        "从剪贴板重新读取并智能转换",
        callbacks.on_reload,
    );

    let fold_button = icon_action_button(
        "btn-fold",
        if folded { UNFOLD_SVG } else { FOLD_SVG },
        if folded { active_icon } else { ghost_icon },
        if folded { "全部展开" } else { "折叠节点" },
        tip_fold,
        callbacks.on_toggle_fold,
    );

    // Primary Copy action: solid Apple-blue icon button using theme primary tokens (100% opaque).
    let copy_button = Button::new("btn-copy-hide")
        .primary()
        .w(px(28.0))
        .h(px(28.0))
        .rounded(ButtonRounded::Size(px(7.0)))
        .icon(Icon::empty().data(if just_copied {
            CHECK_SVG
        } else {
            COPY_SVG
        }))
        .accessibility_label("复制 JSON")
        .tooltip(tip_copy)
        .tooltip_placement(Placement::Bottom)
        .tooltip_show_delay(TOOLTIP_DELAY)
        .on_click(callbacks.on_copy_hide);

    let pin_button = icon_action_button(
        "btn-pin",
        if pinned {
            PIN_FILLED_SVG
        } else {
            PIN_OUTLINE_SVG
        },
        if pinned { active_icon } else { ghost_icon },
        if pinned { "取消固定" } else { "固定面板" },
        tip_pin,
        callbacks.on_toggle_pin,
    );

    let close_button = icon_action_button(
        "btn-close",
        CLOSE_SVG,
        close_icon,
        "关闭面板",
        tip_close,
        callbacks.on_close,
    );

    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(10.0))
        .h(px(46.0))
        .px(px(14.0))
        .bg(rgb(palette::HEADER_BG))
        .rounded_tl(top_corner_radius)
        .rounded_tr(top_corner_radius)
        .border_b_1()
        .border_color(rgb(palette::BORDER_SUBTLE))
        .child(
            // Left identity + format pill doubles as a generous, smooth window drag region.
            div()
                .flex()
                .items_center()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .h_full()
                .gap(px(8.0))
                .window_control_area(WindowControlArea::Drag)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_shrink_0()
                        .size(px(24.0))
                        .rounded(px(6.0))
                        .bg(rgb(palette::ACCENT_TINT))
                        .child(
                            Icon::empty()
                                .data(BRACES_SVG)
                                .size(px(14.0))
                                .text_color(rgb(palette::ACCENT)),
                        ),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .whitespace_nowrap()
                        .text_sm()
                        .font_semibold()
                        .text_color(rgb(palette::INK_PRIMARY))
                        .child("RPanel"),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .whitespace_nowrap()
                        .px(px(7.0))
                        .py(px(2.0))
                        .rounded(px(6.0))
                        .bg(rgb(palette::CARD_BG))
                        .border_1()
                        .border_color(rgb(palette::BORDER_SUBTLE))
                        .text_xs()
                        .text_color(rgb(palette::INK_SECONDARY))
                        .child(source_format_label(source_format)),
                )
                .children(info_feedback.map(|msg| {
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .min_w_0()
                        .overflow_hidden()
                        .px(px(7.0))
                        .py(px(2.0))
                        .rounded(px(6.0))
                        .bg(rgb(palette::ACCENT_TINT))
                        .text_xs()
                        .text_color(rgb(palette::ACCENT))
                        .child(
                            Icon::empty()
                                .data(CHECK_SVG)
                                .size(px(11.0))
                                .text_color(rgb(palette::ACCENT)),
                        )
                        .child(div().min_w_0().truncate().child(msg.to_string()))
                })),
        )
        .child(
            // Right unified SVG icon toolbar grouped into 3 clear functional clusters.
            div()
                .flex()
                .items_center()
                .flex_shrink_0()
                .gap(px(3.0))
                .child(pretty_button)
                .child(minify_button)
                .child(escape_button)
                .child(unescape_button)
                .child(toolbar_divider())
                .child(reload_button)
                .child(fold_button)
                .child(toolbar_divider())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .child(copy_button)
                        .child(pin_button)
                        .child(close_button),
                ),
        )
}
