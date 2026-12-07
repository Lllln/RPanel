use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crossbeam_channel::Sender;
use gpui_kit::component::{Icon, StyledExt};
use gpui_kit::{
    App, Context, FocusHandle, Focusable, Image, ImageFormat, InteractiveElement, IntoElement,
    KeyBinding, ObjectFit, ParentElement, Render, StatefulInteractiveElement, Styled, StyledImage,
    Subscription, Window, actions, div, img, px, rgb, svg,
};
use input_hook::{DismissWatchGuard, ShelfEdge};
use tracing::warn;

use crate::autostart;
use crate::tray::{THRESHOLD_PRESETS_MS, TrayCommand};
use crate::ui::panel::palette;

const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
const APP_AUTHOR: &str = "ln";
const GITHUB_REPO_URL: &str = "https://github.com/Lllln/RPanel";

const APP_ICON_PNG: &[u8] = include_bytes!("../../../../assets/icon-128.png");

fn app_icon_image() -> Arc<Image> {
    static ICON: OnceLock<Arc<Image>> = OnceLock::new();
    Arc::clone(
        ICON.get_or_init(|| Arc::new(Image::from_bytes(ImageFormat::Png, APP_ICON_PNG.to_vec()))),
    )
}

fn platform_runtime_label() -> String {
    let os = match std::env::consts::OS {
        "macos" => "macOS",
        "windows" => "Windows",
        "linux" => "Linux",
        other => other,
    };
    format!("{os} · {}", std::env::consts::ARCH)
}

const CLIPBOARD_CODE_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect width="8" height="4" x="8" y="2" rx="1" ry="1"/><path d="M16 4h2a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2h2"/><path d="m10 12-2 2 2 2"/><path d="m14 12 2 2-2 2"/></svg>"#;

const SHELF_BOX_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M21 8a2 2 0 0 0-1-1.73l-7-4a2 2 0 0 0-2 0l-7 4A2 2 0 0 0 3 8v8a2 2 0 0 0 1 1.73l7 4a2 2 0 0 0 2 0l7-4A2 2 0 0 0 21 16Z"/><path d="m3.3 7 8.7 5 8.7-5"/><path d="M12 22V12"/></svg>"#;

const MOUSE_HOLD_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="5" y="2" width="14" height="20" rx="7"/><path d="M12 6v4"/></svg>"#;

const KEYBOARD_SHORTCUT_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M15 6v12a3 3 0 1 0 3-3H6a3 3 0 1 0 3 3V6a3 3 0 1 0-3 3h12a3 3 0 1 0-3-3"/></svg>"#;

const AUTOSTART_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M4.5 16.5c-1.5 1.26-2 5-2 5s3.74-.5 5-2c.71-.84.7-2.13-.09-2.91a2.18 2.18 0 0 0-2.91-.09z"/><path d="m12 15-3-3a22 22 0 0 1 2-3.95A12.88 12.88 0 0 1 22 2c0 2.72-.78 7.5-6 11a22.35 22.35 0 0 1-4 2z"/><path d="M9 12H4s.55-3.03 2-4c1.62-1.08 5 0 5 0"/><path d="M12 15v5s3.03-.55 4-2c1.08-1.62 0-5 0-5"/></svg>"#;

const INFO_CIRCLE_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"/><path d="M12 16v-4"/><path d="M12 8h.01"/></svg>"#;

const CHEVRON_RIGHT_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m9 18 6-6-6-6"/></svg>"#;

const CHEVRON_LEFT_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m15 18-6-6 6-6"/></svg>"#;

const EXTERNAL_LINK_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M15 3h6v6"/><path d="M10 14 21 3"/><path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6"/></svg>"#;

const POWER_QUIT_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 2v10"/><path d="M18.4 6.6a9 9 0 1 1-12.77.04"/></svg>"#;

actions!(rpanel_tray_menu, [DismissTrayMenu, ConfirmTrayMenu]);

pub fn register_tray_menu_keybindings(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("escape", DismissTrayMenu, Some("RPanelTrayMenu")),
        KeyBinding::new("enter", ConfirmTrayMenu, Some("RPanelTrayMenu")),
    ]);
}

const TRAY_BLUR_GRACE: Duration = Duration::from_millis(260);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TrayMenuPage {
    Main,
    About,
}

/// Initial settings snapshot passed into [`TrayMenu`].
#[derive(Debug, Clone, Copy)]
pub struct TrayMenuState {
    pub hook_enabled: bool,
    pub hotkey_available: bool,
    pub hotkey_enabled: bool,
    pub auto_start_available: bool,
    pub auto_start_enabled: bool,
    pub hold_ms: u64,
    pub shelf_enabled: bool,
    pub shelf_edge: ShelfEdge,
}

/// Custom Apple-inspired floating system-tray popover menu matching RPanel's light surface style.
pub struct TrayMenu {
    focus_handle: FocusHandle,
    page: TrayMenuPage,
    state: TrayMenuState,
    command_tx: Sender<TrayCommand>,
    dismissed_at: Arc<Mutex<Option<Instant>>>,
    rounded: bool,
    opened_at: Instant,
    ever_activated: bool,
    _dismiss_watch: Option<DismissWatchGuard>,
    _subscriptions: Vec<Subscription>,
}

impl TrayMenu {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        state: TrayMenuState,
        command_tx: Sender<TrayCommand>,
        dismissed_at: Arc<Mutex<Option<Instant>>>,
        rounded: bool,
        dismiss_watch: Option<DismissWatchGuard>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);

        let ever_activated = window.is_window_active();
        let activation_sub = cx.observe_window_activation(window, |this, window, _cx| {
            if window.is_window_active() {
                this.ever_activated = true;
            } else if this.ever_activated || this.opened_at.elapsed() >= TRAY_BLUR_GRACE {
                window.remove_window();
            }
        });

        Self {
            focus_handle,
            page: TrayMenuPage::Main,
            state,
            command_tx,
            dismissed_at,
            rounded,
            opened_at: Instant::now(),
            ever_activated,
            _dismiss_watch: dismiss_watch,
            _subscriptions: vec![activation_sub],
        }
    }

    fn open_from_clipboard(&mut self, window: &mut Window) {
        let _ = self.command_tx.send(TrayCommand::OpenFromClipboard);
        window.remove_window();
    }

    fn open_file_shelf(&mut self, window: &mut Window) {
        let _ = self.command_tx.send(TrayCommand::OpenFileShelf);
        window.remove_window();
    }

    fn toggle_shelf_enabled(&mut self, cx: &mut Context<Self>) {
        self.state.shelf_enabled = !self.state.shelf_enabled;
        let _ = self.command_tx.send(TrayCommand::ToggleShelf);
        cx.notify();
    }

    fn toggle_shelf_edge(&mut self, cx: &mut Context<Self>) {
        let next = match self.state.shelf_edge {
            ShelfEdge::Right => ShelfEdge::Left,
            ShelfEdge::Left => ShelfEdge::Right,
        };
        self.state.shelf_edge = next;
        let _ = self.command_tx.send(TrayCommand::SetShelfEdge(next));
        cx.notify();
    }

    fn toggle_hook_enabled(&mut self, cx: &mut Context<Self>) {
        self.state.hook_enabled = !self.state.hook_enabled;
        let _ = self.command_tx.send(TrayCommand::ToggleEnabled);
        cx.notify();
    }

    fn toggle_hotkey_enabled(&mut self, cx: &mut Context<Self>) {
        if !self.state.hotkey_available {
            return;
        }
        self.state.hotkey_enabled = !self.state.hotkey_enabled;
        let _ = self.command_tx.send(TrayCommand::ToggleHotkey);
        cx.notify();
    }

    fn toggle_auto_start(&mut self, cx: &mut Context<Self>) {
        if !self.state.auto_start_available {
            return;
        }
        let next = !self.state.auto_start_enabled;
        match autostart::set_enabled(next) {
            Ok(()) => {
                self.state.auto_start_enabled = next;
                let _ = self.command_tx.send(TrayCommand::SyncAutoStart(next));
            }
            Err(err) => {
                warn!(enabled = next, "failed to update launch-at-login: {err}");
                let actual = autostart::is_enabled();
                self.state.auto_start_enabled = actual;
                let _ = self.command_tx.send(TrayCommand::SyncAutoStart(actual));
            }
        }
        cx.notify();
    }

    fn select_hold_ms(&mut self, ms: u64, cx: &mut Context<Self>) {
        if self.state.hold_ms == ms {
            return;
        }
        self.state.hold_ms = ms;
        let _ = self.command_tx.send(TrayCommand::SetHoldMs(ms));
        cx.notify();
    }

    fn show_about(&mut self, cx: &mut Context<Self>) {
        self.page = TrayMenuPage::About;
        cx.notify();
    }

    fn show_main(&mut self, cx: &mut Context<Self>) {
        self.page = TrayMenuPage::Main;
        cx.notify();
    }

    fn quit_app(&mut self, window: &mut Window) {
        let _ = self.command_tx.send(TrayCommand::Quit);
        window.remove_window();
    }
}

impl Drop for TrayMenu {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.dismissed_at.lock() {
            *guard = Some(Instant::now());
        }
        let _ = self.command_tx.send(TrayCommand::MenuClosed);
    }
}

impl Focusable for TrayMenu {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

fn render_toggle_switch(enabled: bool) -> impl IntoElement {
    let track = div()
        .flex_shrink_0()
        .w(px(30.0))
        .h(px(18.0))
        .p(px(2.0))
        .rounded_full()
        .flex()
        .items_center();

    let track = if enabled {
        track.justify_end().bg(rgb(palette::ACCENT))
    } else {
        track.justify_start().bg(rgb(palette::BORDER_OUTER))
    };

    track.child(div().size(px(14.0)).rounded_full().bg(rgb(0xFFFFFF)))
}

fn render_info_row(label: &'static str, value: String, emphasized: bool) -> impl IntoElement {
    let value_el = div().text_xs().text_color(rgb(palette::INK_PRIMARY));
    let value_el = if emphasized {
        value_el.font_semibold()
    } else {
        value_el.font_medium()
    };

    div()
        .flex()
        .items_center()
        .justify_between()
        .h(px(26.0))
        .child(
            div()
                .text_xs()
                .text_color(rgb(palette::INK_SECONDARY))
                .child(label),
        )
        .child(value_el.child(value))
}

impl TrayMenu {
    fn render_main_page(
        &mut self,
        top_radius: gpui_kit::Pixels,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (status_bg, status_dot, status_fg, status_text) = if self.state.hook_enabled {
            (
                palette::TS_TINT,
                palette::STATUS_OK,
                palette::TS_ACCENT,
                "运行中",
            )
        } else {
            (
                palette::PILL_BG,
                palette::STATUS_MUTED,
                palette::INK_SECONDARY,
                "已暂停",
            )
        };

        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(40.0))
            .px(px(12.0))
            .bg(rgb(palette::HEADER_BG))
            .rounded_tl(top_radius)
            .rounded_tr(top_radius)
            .border_b_1()
            .border_color(rgb(palette::BORDER_SUBTLE))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(7.0))
                    .child(
                        img(app_icon_image())
                            .size(px(22.0))
                            .flex_shrink_0()
                            .object_fit(ObjectFit::Contain),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .text_color(rgb(palette::INK_PRIMARY))
                            .child("RPanel"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .px(px(7.0))
                    .py(px(2.0))
                    .rounded_full()
                    .bg(rgb(status_bg))
                    .child(div().size(px(6.0)).rounded_full().bg(rgb(status_dot)))
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .text_color(rgb(status_fg))
                            .child(status_text),
                    ),
            );

        let open_editor_section = div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .p(px(6.0))
            .child(
                div()
                    .id("tray-menu-open-clipboard")
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .w_full()
                    .h(px(34.0))
                    .px(px(8.0))
                    .rounded(px(7.0))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(palette::SURFACE_BG)))
                    .active(|s| s.bg(rgb(palette::ACTIVE_BG)))
                    .on_click(cx.listener(|this, _, window, _| {
                        this.open_from_clipboard(window);
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                Icon::empty()
                                    .data(CLIPBOARD_CODE_SVG)
                                    .size(px(15.0))
                                    .text_color(rgb(palette::ACCENT)),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .font_medium()
                                    .text_color(rgb(palette::INK_PRIMARY))
                                    .child("打开 JSON 编辑器"),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded(px(5.0))
                            .bg(rgb(palette::PILL_BG))
                            .text_xs()
                            .text_color(rgb(palette::INK_SECONDARY))
                            .child("剪贴板"),
                    ),
            )
            .child(
                div()
                    .id("tray-menu-open-shelf")
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .w_full()
                    .h(px(34.0))
                    .px(px(8.0))
                    .rounded(px(7.0))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(palette::SURFACE_BG)))
                    .active(|s| s.bg(rgb(palette::ACTIVE_BG)))
                    .on_click(cx.listener(|this, _, window, _| {
                        this.open_file_shelf(window);
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                Icon::empty()
                                    .data(SHELF_BOX_SVG)
                                    .size(px(15.0))
                                    .text_color(rgb(palette::TS_ACCENT)),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .font_medium()
                                    .text_color(rgb(palette::INK_PRIMARY))
                                    .child("打开文件暂存区"),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded(px(5.0))
                            .bg(rgb(palette::TS_TINT))
                            .text_xs()
                            .text_color(rgb(palette::TS_ACCENT))
                            .child("ZIP / 拖放"),
                    ),
            );

        let hook_row = div()
            .id("tray-menu-toggle-hook")
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .w_full()
            .h(px(34.0))
            .px(px(8.0))
            .rounded(px(7.0))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(palette::SURFACE_BG)))
            .active(|s| s.bg(rgb(palette::ACTIVE_BG)))
            .on_click(cx.listener(|this, _, _, cx| {
                this.toggle_hook_enabled(cx);
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        Icon::empty()
                            .data(MOUSE_HOLD_SVG)
                            .size(px(15.0))
                            .text_color(rgb(if self.state.hook_enabled {
                                palette::INK_PRIMARY
                            } else {
                                palette::INK_TERTIARY
                            })),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_medium()
                            .text_color(rgb(palette::INK_PRIMARY))
                            .child("右键长按唤出"),
                    ),
            )
            .child(render_toggle_switch(self.state.hook_enabled));

        #[cfg(target_os = "macos")]
        let hotkey_badge_label = "⌃⌥Space";
        #[cfg(not(target_os = "macos"))]
        let hotkey_badge_label = "Ctrl+Alt+Space";

        let hotkey_available = self.state.hotkey_available;
        let hotkey_row = div()
            .id("tray-menu-toggle-hotkey")
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .w_full()
            .h(px(34.0))
            .px(px(8.0))
            .rounded(px(7.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(7.0))
                    .min_w_0()
                    .child(
                        Icon::empty()
                            .data(KEYBOARD_SHORTCUT_SVG)
                            .size(px(15.0))
                            .text_color(rgb(if hotkey_available && self.state.hotkey_enabled {
                                palette::INK_PRIMARY
                            } else {
                                palette::INK_TERTIARY
                            })),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_medium()
                            .text_color(rgb(if hotkey_available {
                                palette::INK_PRIMARY
                            } else {
                                palette::INK_TERTIARY
                            }))
                            .whitespace_nowrap()
                            .child("全局快捷键"),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .px(px(5.0))
                            .py(px(1.0))
                            .rounded(px(5.0))
                            .bg(rgb(palette::PILL_BG))
                            .text_xs()
                            .text_color(rgb(if hotkey_available {
                                palette::INK_SECONDARY
                            } else {
                                palette::INK_TERTIARY
                            }))
                            .child(hotkey_badge_label),
                    ),
            );

        let hotkey_row = if hotkey_available {
            hotkey_row
                .cursor_pointer()
                .hover(|s| s.bg(rgb(palette::SURFACE_BG)))
                .active(|s| s.bg(rgb(palette::ACTIVE_BG)))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.toggle_hotkey_enabled(cx);
                }))
                .child(render_toggle_switch(self.state.hotkey_enabled))
        } else {
            hotkey_row.child(
                div()
                    .flex_shrink_0()
                    .px(px(6.0))
                    .py(px(2.0))
                    .rounded(px(5.0))
                    .bg(rgb(palette::PILL_BG))
                    .text_xs()
                    .text_color(rgb(palette::INK_TERTIARY))
                    .child("不可用"),
            )
        };

        let auto_start_available = self.state.auto_start_available;
        let autostart_row = div()
            .id("tray-menu-toggle-autostart")
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .w_full()
            .h(px(34.0))
            .px(px(8.0))
            .rounded(px(7.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        Icon::empty()
                            .data(AUTOSTART_SVG)
                            .size(px(15.0))
                            .text_color(rgb(
                                if auto_start_available && self.state.auto_start_enabled {
                                    palette::INK_PRIMARY
                                } else {
                                    palette::INK_TERTIARY
                                },
                            )),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_medium()
                            .text_color(rgb(if auto_start_available {
                                palette::INK_PRIMARY
                            } else {
                                palette::INK_TERTIARY
                            }))
                            .child("开机自启动"),
                    ),
            );

        let autostart_row = if auto_start_available {
            autostart_row
                .cursor_pointer()
                .hover(|s| s.bg(rgb(palette::SURFACE_BG)))
                .active(|s| s.bg(rgb(palette::ACTIVE_BG)))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.toggle_auto_start(cx);
                }))
                .child(render_toggle_switch(self.state.auto_start_enabled))
        } else {
            autostart_row.child(
                div()
                    .flex_shrink_0()
                    .px(px(6.0))
                    .py(px(2.0))
                    .rounded(px(5.0))
                    .bg(rgb(palette::PILL_BG))
                    .text_xs()
                    .text_color(rgb(palette::INK_TERTIARY))
                    .child("不可用"),
            )
        };

        let edge_label = match self.state.shelf_edge {
            ShelfEdge::Right => "右侧边",
            ShelfEdge::Left => "左侧边",
        };
        let shelf_row = div()
            .id("tray-menu-toggle-shelf")
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .w_full()
            .h(px(34.0))
            .px(px(8.0))
            .rounded(px(7.0))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(palette::SURFACE_BG)))
            .active(|s| s.bg(rgb(palette::ACTIVE_BG)))
            .on_click(cx.listener(|this, _, _, cx| {
                this.toggle_shelf_enabled(cx);
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(7.0))
                    .min_w_0()
                    .child(
                        Icon::empty()
                            .data(SHELF_BOX_SVG)
                            .size(px(15.0))
                            .text_color(rgb(if self.state.shelf_enabled {
                                palette::INK_PRIMARY
                            } else {
                                palette::INK_TERTIARY
                            })),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_medium()
                            .text_color(rgb(palette::INK_PRIMARY))
                            .whitespace_nowrap()
                            .child("贴边文件暂存"),
                    )
                    .child(
                        div()
                            .id("tray-menu-shelf-edge")
                            .flex_shrink_0()
                            .px(px(5.0))
                            .py(px(1.0))
                            .rounded(px(5.0))
                            .bg(rgb(palette::PILL_BG))
                            .text_xs()
                            .text_color(rgb(palette::INK_SECONDARY))
                            .hover(|s| {
                                s.bg(rgb(palette::ACCENT_TINT))
                                    .text_color(rgb(palette::ACCENT))
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.toggle_shelf_edge(cx);
                            }))
                            .child(edge_label),
                    ),
            )
            .child(render_toggle_switch(self.state.shelf_enabled));

        let toggles_section = div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .p(px(6.0))
            .child(hook_row)
            .child(shelf_row)
            .child(hotkey_row)
            .child(autostart_row);

        let active_ms = self.state.hold_ms;
        let threshold_caption = if active_ms == 300 {
            "300 ms · 默认".to_string()
        } else {
            format!("{active_ms} ms")
        };

        let segmented_control = div()
            .flex()
            .items_center()
            .gap(px(2.0))
            .w_full()
            .h(px(30.0))
            .p(px(2.0))
            .rounded(px(8.0))
            .bg(rgb(palette::SURFACE_BG))
            .border_1()
            .border_color(rgb(palette::BORDER_SUBTLE))
            .children(THRESHOLD_PRESETS_MS.into_iter().map(|ms| {
                let is_active = ms == active_ms;
                let item = div()
                    .id(("tray-hold-ms", ms as usize))
                    .flex_1()
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.0))
                    .cursor_pointer()
                    .text_xs()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select_hold_ms(ms, cx);
                    }));

                let item = if is_active {
                    item.bg(rgb(palette::CARD_BG))
                        .border_1()
                        .border_color(rgb(palette::BORDER_OUTER))
                        .font_semibold()
                        .text_color(rgb(if self.state.hook_enabled {
                            palette::ACCENT
                        } else {
                            palette::INK_PRIMARY
                        }))
                } else {
                    item.font_medium()
                        .text_color(rgb(palette::INK_SECONDARY))
                        .hover(|s| {
                            s.bg(rgb(palette::HOVER_BG))
                                .text_color(rgb(palette::INK_PRIMARY))
                        })
                        .active(|s| s.bg(rgb(palette::ACTIVE_BG)))
                };

                item.child(format!("{ms}ms"))
            }));

        let threshold_section = div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .px(px(14.0))
            .pt(px(2.0))
            .pb(px(10.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .text_color(rgb(palette::INK_SECONDARY))
                            .child("长按时长阈值"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(palette::INK_TERTIARY))
                            .child(threshold_caption),
                    ),
            )
            .child(segmented_control);

        let about_row = div()
            .id("tray-menu-about")
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .w_full()
            .h(px(34.0))
            .px(px(8.0))
            .rounded(px(7.0))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(palette::SURFACE_BG)))
            .active(|s| s.bg(rgb(palette::ACTIVE_BG)))
            .on_click(cx.listener(|this, _, _, cx| {
                this.show_about(cx);
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        Icon::empty()
                            .data(INFO_CIRCLE_SVG)
                            .size(px(15.0))
                            .text_color(rgb(palette::INK_SECONDARY)),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_medium()
                            .text_color(rgb(palette::INK_PRIMARY))
                            .child("关于 RPanel"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(3.0))
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(palette::INK_TERTIARY))
                            .child(format!("v{APP_VERSION}")),
                    )
                    .child(
                        Icon::empty()
                            .data(CHEVRON_RIGHT_SVG)
                            .size(px(13.0))
                            .text_color(rgb(palette::INK_TERTIARY)),
                    ),
            );

        let quit_row = div()
            .id("tray-menu-quit")
            .group("tray-quit")
            .flex()
            .items_center()
            .gap(px(8.0))
            .w_full()
            .h(px(34.0))
            .px(px(8.0))
            .rounded(px(7.0))
            .cursor_pointer()
            .text_color(rgb(palette::INK_SECONDARY))
            .hover(|s| {
                s.bg(rgb(palette::ERR_TINT))
                    .text_color(rgb(palette::ERR_TEXT))
            })
            .active(|s| s.bg(rgb(palette::ERR_BORDER)))
            .on_click(cx.listener(|this, _, window, _| {
                this.quit_app(window);
            }))
            .child(
                svg()
                    .data(POWER_QUIT_SVG)
                    .size(px(15.0))
                    .flex_shrink_0()
                    .text_color(rgb(palette::INK_SECONDARY))
                    .group_hover("tray-quit", |s| s.text_color(rgb(palette::ERR_TEXT))),
            )
            .child(div().text_sm().font_medium().child("退出 RPanel"));

        let footer_section = div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .p(px(6.0))
            .child(about_row)
            .child(quit_row);

        div()
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .child(open_editor_section)
            .child(
                div()
                    .h(px(1.0))
                    .mx(px(10.0))
                    .bg(rgb(palette::BORDER_SUBTLE)),
            )
            .child(toggles_section)
            .child(threshold_section)
            .child(
                div()
                    .h(px(1.0))
                    .mx(px(10.0))
                    .bg(rgb(palette::BORDER_SUBTLE)),
            )
            .child(footer_section)
    }

    fn render_about_page(
        &mut self,
        top_radius: gpui_kit::Pixels,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(40.0))
            .px(px(8.0))
            .bg(rgb(palette::HEADER_BG))
            .rounded_tl(top_radius)
            .rounded_tr(top_radius)
            .border_b_1()
            .border_color(rgb(palette::BORDER_SUBTLE))
            .child(
                div()
                    .id("tray-about-back")
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .px(px(6.0))
                    .py(px(4.0))
                    .rounded(px(6.0))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(palette::HOVER_BG)))
                    .active(|s| s.bg(rgb(palette::ACTIVE_BG)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.show_main(cx);
                    }))
                    .child(
                        Icon::empty()
                            .data(CHEVRON_LEFT_SVG)
                            .size(px(14.0))
                            .text_color(rgb(palette::ACCENT)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .text_color(rgb(palette::ACCENT))
                            .child("返回"),
                    ),
            )
            .child(
                div()
                    .text_sm()
                    .font_semibold()
                    .text_color(rgb(palette::INK_PRIMARY))
                    .child("关于 RPanel"),
            )
            .child(
                div()
                    .px(px(6.0))
                    .py(px(2.0))
                    .rounded(px(5.0))
                    .bg(rgb(palette::PILL_BG))
                    .text_xs()
                    .text_color(rgb(palette::INK_SECONDARY))
                    .child(format!("v{APP_VERSION}")),
            );

        let hero = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(4.0))
            .child(
                img(app_icon_image())
                    .size(px(52.0))
                    .flex_shrink_0()
                    .object_fit(ObjectFit::Contain),
            )
            .child(
                div()
                    .text_base()
                    .font_semibold()
                    .text_color(rgb(palette::INK_PRIMARY))
                    .child("RPanel"),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(palette::INK_SECONDARY))
                    .child("轻量级桌面悬浮 JSON 与极客效率工具"),
            );

        let info_card = div()
            .flex()
            .flex_col()
            .w_full()
            .px(px(11.0))
            .py(px(4.0))
            .rounded(px(9.0))
            .bg(rgb(palette::SURFACE_BG))
            .border_1()
            .border_color(rgb(palette::BORDER_SUBTLE))
            .child(render_info_row("作者", APP_AUTHOR.to_string(), true))
            .child(div().h(px(1.0)).bg(rgb(palette::BORDER_SUBTLE)))
            .child(render_info_row("运行环境", platform_runtime_label(), false))
            .child(div().h(px(1.0)).bg(rgb(palette::BORDER_SUBTLE)))
            .child(render_info_row("技术栈", "Rust · GPUI".to_string(), false));

        let github_button = div()
            .id("tray-about-github")
            .flex()
            .items_center()
            .justify_between()
            .w_full()
            .h(px(32.0))
            .px(px(10.0))
            .rounded(px(8.0))
            .bg(rgb(palette::ACCENT_TINT))
            .border_1()
            .border_color(rgb(palette::ACCENT_BORDER))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(palette::ACCENT_BORDER)))
            .on_click(cx.listener(|_, _, window, cx| {
                cx.open_url(GITHUB_REPO_URL);
                window.remove_window();
            }))
            .child(
                div()
                    .text_xs()
                    .font_medium()
                    .text_color(rgb(palette::ACCENT))
                    .child("GitHub · Lllln/RPanel"),
            )
            .child(
                Icon::empty()
                    .data(EXTERNAL_LINK_SVG)
                    .size(px(13.0))
                    .text_color(rgb(palette::ACCENT)),
            );

        div()
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .justify_between()
                    .px(px(14.0))
                    .py(px(12.0))
                    .child(hero)
                    .child(info_card)
                    .child(github_button),
            )
    }
}

impl Render for TrayMenu {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shell = div()
            .key_context("RPanelTrayMenu")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &DismissTrayMenu, window, cx| {
                if this.page == TrayMenuPage::About {
                    this.show_main(cx);
                } else {
                    window.remove_window();
                }
            }))
            .on_action(cx.listener(|this, _: &ConfirmTrayMenu, window, _| {
                if this.page == TrayMenuPage::Main {
                    this.open_from_clipboard(window);
                }
            }))
            .size_full()
            .bg(rgb(palette::CARD_BG))
            .border_1()
            .border_color(rgb(palette::BORDER_OUTER))
            .flex()
            .flex_col()
            .overflow_hidden();

        let (shell, top_radius) = if self.rounded {
            (shell.rounded(px(12.0)), px(11.0))
        } else {
            (shell, px(0.0))
        };

        match self.page {
            TrayMenuPage::Main => shell.child(self.render_main_page(top_radius, cx)),
            TrayMenuPage::About => shell.child(self.render_about_page(top_radius, cx)),
        }
    }
}
