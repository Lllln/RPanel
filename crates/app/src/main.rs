#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autostart;
mod placement;
mod state;
mod tray;
mod ui;

use std::backtrace::Backtrace;
use std::env;
use std::fs::OpenOptions;
use std::io::Write;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crossbeam_channel::{Sender, unbounded};
use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{
    ActivationPolicy, AnyWindowHandle, App, AppContext, Bounds, DisplayId, Entity, Global, Pixels,
    QuitMode, Render, Result, Styled, Window, WindowBackgroundAppearance, WindowBounds,
    WindowDecorations, WindowKind, WindowOptions, rgb, transparent_black,
};
use input_hook::{
    GlobalHotkeyEvent, GlobalHotkeyHandle, HookConfig, HookControl, HookError, HookEvent,
    HookHandle, ScreenPoint, ShelfEdge, SingleInstanceGuard,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use tracing::{error, info, warn};
use tracing_subscriber::EnvFilter;

use crate::placement::{
    ScreenRect, resolve_panel_placement, resolve_quick_menu_placement,
    resolve_shelf_hint_placement, resolve_shelf_placement, resolve_side_by_side_pair_placement,
    resolve_tray_menu_placement,
};
use crate::state::{AppSettings, PanelDraftSnapshot};
use crate::tray::{TrayCommand, TrayController, TrayIconClick};
use crate::ui::panel::{
    FloatingPanel, PanelInitContent, SharedDraftStore, register_keybindings,
};
use crate::ui::quick_menu::{
    OpenEditorRequest, QuickActionMenu, register_quick_menu_keybindings,
};
use crate::ui::shelf::{
    FileShelf, SharedShelfStore, ShelfDropHint, ShelfEditorRequest, ShelfSessionState,
    register_shelf_keybindings,
};
use crate::ui::tray_menu::{TrayMenu, TrayMenuState, register_tray_menu_keybindings};

#[derive(Clone)]
struct TrackedWindow {
    handle: AnyWindowHandle,
    opened_at: Instant,
    dismiss_on_outside_click: bool,
    pinned: Arc<AtomicBool>,
}

struct AppRuntime {
    settings: AppSettings,
    active_menu: Option<TrackedWindow>,
    active_tray_menu: Option<TrackedWindow>,
    active_shelf: Option<(AnyWindowHandle, Entity<FileShelf>)>,
    active_shelf_hint: Option<AnyWindowHandle>,
    tray_menu_dismissed_at: Arc<Mutex<Option<Instant>>>,
    suppress_next_tray_up: bool,
    active_panels: Vec<TrackedWindow>,
    draft_store: SharedDraftStore,
    shelf_store: SharedShelfStore,
    tray_cmd_tx: Sender<TrayCommand>,
    open_editor_tx: Sender<OpenEditorRequest>,
    new_panel_tx: Sender<()>,
    shelf_editor_tx: Sender<ShelfEditorRequest>,
    shelf_hint_drop_tx: Sender<Vec<std::path::PathBuf>>,
    tray: Option<TrayController>,
    hook_control: Option<Arc<HookControl>>,
    hotkey_handle: Option<GlobalHotkeyHandle>,
    _hook_handle: Option<HookHandle>,
    _single_instance: SingleInstanceGuard,
}

impl Global for AppRuntime {}

struct LaunchArgs {
    preview: bool,
    preview_menu: bool,
    preview_tray_menu: bool,
    preview_shelf: bool,
    preview_shelf_hint: bool,
    preview_text: Option<String>,
    hold_ms: u64,
}

fn parse_args() -> LaunchArgs {
    let mut preview = false;
    let mut preview_menu = false;
    let mut preview_tray_menu = false;
    let mut preview_shelf = false;
    let mut preview_shelf_hint = false;
    let mut preview_text = None;
    let mut hold_ms = 300u64;
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--preview" => preview = true,
            "--preview-menu" => preview_menu = true,
            "--preview-tray-menu" => preview_tray_menu = true,
            "--preview-shelf" => preview_shelf = true,
            "--preview-shelf-hint" => preview_shelf_hint = true,
            "--preview-text" => {
                preview_text = args.next();
            }
            "--hold-ms" => {
                if let Some(val) = args.next().and_then(|v| v.parse::<u64>().ok()) {
                    hold_ms = val.max(100);
                }
            }
            _ => {}
        }
    }
    LaunchArgs {
        preview,
        preview_menu,
        preview_tray_menu,
        preview_shelf,
        preview_shelf_hint,
        preview_text,
        hold_ms,
    }
}

fn install_panic_logger() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let backtrace = Backtrace::force_capture();
        let report = format!(
            "=== RPanel Panic (unix={ts}) ===\n{info}\n\nBacktrace:\n{backtrace}\n\n"
        );
        let log_path = env::temp_dir().join("rpanel-crash.log");
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&log_path) {
            let _ = file.write_all(report.as_bytes());
        }
        eprintln!("{report}");
        eprintln!("Crash log saved to: {}", log_path.display());
        default_hook(info);
    }));
}

fn main() {
    install_panic_logger();
    input_hook::install_native_crash_handler();

    // Disable DirectComposition automatically inside Windows RDP/VDI sessions unless overridden.
    if input_hook::is_remote_desktop_session()
        && env::var_os("GPUI_DISABLE_DIRECT_COMPOSITION").is_none()
    {
        // SAFETY: Called on the main thread before spawning any background threads or GPUI runtime.
        unsafe {
            env::set_var("GPUI_DISABLE_DIRECT_COMPOSITION", "1");
        }
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    // Enforce single instance per user session so duplicate global right-click hooks
    // can never race with each other and break right-click across the OS.
    let Some(single_instance) = input_hook::acquire_single_instance("com.rpanel.app.single-instance")
    else {
        warn!("Another RPanel instance is already running; exiting duplicate launch");
        return;
    };

    let args = parse_args();
    let _ = std::thread::Builder::new()
        .name("rpanel-shelf-cleanup".into())
        .spawn(|| {
            let removed = file_shelf::cleanup_stale_archives();
            if removed > 0 {
                info!(removed, "cleaned up stale temporary shelf archives");
            }
        });
    let initial_config = HookConfig {
        hold_duration: Duration::from_millis(args.hold_ms),
        ..HookConfig::default()
    };

    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            gpui_kit::init(cx);
            cx.set_activation_policy(ActivationPolicy::Accessory);
            Theme::change(ThemeMode::Light, None, cx);
            crate::ui::apply_rpanel_theme(cx);
            register_keybindings(cx);
            register_quick_menu_keybindings(cx);
            register_shelf_keybindings(cx);
            register_tray_menu_keybindings(cx);

            let (tray_click_tx, tray_click_rx) = unbounded::<TrayIconClick>();
            let (tray_tx, tray_rx) = unbounded::<TrayCommand>();
            let (open_editor_tx, open_editor_rx) = unbounded::<OpenEditorRequest>();
            let (new_panel_tx, new_panel_rx) = unbounded::<()>();
            let (shelf_editor_tx, shelf_editor_rx) = unbounded::<ShelfEditorRequest>();
            let (shelf_hint_drop_tx, shelf_hint_drop_rx) = unbounded::<Vec<std::path::PathBuf>>();

            let (hotkey_handle, hotkey_rx) = match input_hook::start_global_hotkey() {
                Ok(handle) => {
                    let rx = handle.events.clone();
                    (Some(handle), Some(rx))
                }
                Err(err) => {
                    warn!("Global hotkey Ctrl+Alt+Space unavailable: {err}");
                    (None, None)
                }
            };
            let hotkey_active = hotkey_handle.is_some();

            let tray = match TrayController::init(tray_click_tx) {
                Ok(controller) => Some(controller),
                Err(err) => {
                    warn!("System tray unavailable: {err}");
                    None
                }
            };

            let (hook_handle, hook_control, hook_rx) = match input_hook::start_hook(initial_config)
            {
                Ok(handle) => {
                    info!(
                        hold_ms = args.hold_ms,
                        "Global right-click long-press hook started (tray resident)"
                    );
                    let control = Arc::clone(&handle.control);
                    let rx = handle.events.clone();
                    (Some(handle), Some(control), Some(rx))
                }
                Err(HookError::AccessibilityPermissionRequired) => {
                    warn!(
                        "macOS Accessibility permission required; open System Settings -> Privacy & Security -> Accessibility"
                    );
                    #[cfg(target_os = "macos")]
                    input_hook::platform::macos::permission::open_accessibility_settings();
                    (None, None, None)
                }
                Err(err) => {
                    error!("Failed to start global input hook: {err}");
                    (None, None, None)
                }
            };

            cx.set_global(AppRuntime {
                settings: AppSettings {
                    hook_enabled: true,
                    hotkey_enabled: hotkey_active,
                    auto_start: autostart::is_enabled(),
                    hold_duration: initial_config.hold_duration,
                    shelf_enabled: true,
                    shelf_edge: ShelfEdge::Right,
                },
                active_menu: None,
                active_tray_menu: None,
                active_shelf: None,
                active_shelf_hint: None,
                tray_menu_dismissed_at: Arc::new(Mutex::new(None)),
                suppress_next_tray_up: false,
                active_panels: Vec::new(),
                draft_store: Arc::new(Mutex::new(None)),
                shelf_store: Arc::new(Mutex::new(ShelfSessionState::default())),
                tray_cmd_tx: tray_tx,
                open_editor_tx,
                new_panel_tx,
                shelf_editor_tx,
                shelf_hint_drop_tx,
                tray,
                hook_control,
                hotkey_handle,
                _hook_handle: hook_handle,
                _single_instance: single_instance,
            });

            if args.preview_tray_menu {
                open_tray_menu(None, cx);
            } else if args.preview_shelf_hint {
                let edge = cx.global::<AppRuntime>().settings.shelf_edge;
                open_shelf_hint(None, edge, cx);
            } else if args.preview_shelf {
                let edge = cx.global::<AppRuntime>().settings.shelf_edge;
                open_file_shelf(Vec::new(), None, edge, true, false, cx);
            } else if args.preview_menu {
                let text = args
                    .preview_text
                    .unwrap_or_else(|| r#"{"app":"RPanel","mode":"quick-menu"}"#.to_string());
                open_quick_menu(None, Some(text), true, cx);
            } else if args.preview {
                let sample = args.preview_text.unwrap_or_else(|| {
                    r#"{
  "app": "RPanel",
  "engine": "GPUI + gpui-component",
  "features": ["Right-Click Hold", "Smart JSONify", "Smart Insight Cards", "Pin Floating Panel"],
  "ready": true
}"#
                    .to_string()
                });
                open_floating_panel(
                    PanelInitContent::Raw(Some(sample)),
                    None,
                    false,
                    true,
                    None,
                    cx,
                );
            }

            // Periodically prune stale (>24h) temporary shelf archives while keeping any active packed ZIP.
            cx.spawn(async move |cx| {
                let interval = Duration::from_secs(60 * 60);
                let max_age = Duration::from_secs(24 * 60 * 60);
                loop {
                    cx.background_executor().timer(interval).await;
                    let keep_path = cx.update(|cx| {
                        cx.global::<AppRuntime>()
                            .shelf_store
                            .lock()
                            .ok()
                            .and_then(|s| s.last_packed.as_ref().map(|p| p.archive_path.clone()))
                    });
                    let removed = cx
                        .background_executor()
                        .spawn(async move {
                            file_shelf::ShelfTempStore::default()
                                .cleanup_stale_except(max_age, keep_path.as_deref())
                        })
                        .await;
                    if removed > 0 {
                        info!(removed, "periodically cleaned up stale temporary shelf archives");
                    }
                }
            })
            .detach();

            // Poll tray, quick-menu, hotkey, and input-hook channels on a lightweight 16ms cadence.
            cx.spawn(async move |cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(16))
                        .await;

                    let mut pending_tray_clicks = Vec::new();
                    while let Ok(click) = tray_click_rx.try_recv() {
                        pending_tray_clicks.push(click);
                    }

                    let mut pending_tray = Vec::new();
                    while let Ok(cmd) = tray_rx.try_recv() {
                        pending_tray.push(cmd);
                    }

                    let mut pending_hooks = Vec::new();
                    if let Some(rx) = &hook_rx {
                        while let Ok(ev) = rx.try_recv() {
                            pending_hooks.push(ev);
                        }
                    }

                    let mut pending_hotkeys = Vec::new();
                    if let Some(rx) = &hotkey_rx {
                        while let Ok(ev) = rx.try_recv() {
                            pending_hotkeys.push(ev);
                        }
                    }

                    let mut pending_opens = Vec::new();
                    while let Ok(req) = open_editor_rx.try_recv() {
                        pending_opens.push(req);
                    }

                    let mut pending_new_panels = 0usize;
                    while new_panel_rx.try_recv().is_ok() {
                        pending_new_panels += 1;
                    }

                    let mut pending_shelf_editors = Vec::new();
                    while let Ok(req) = shelf_editor_rx.try_recv() {
                        pending_shelf_editors.push(req);
                    }

                    let mut pending_hint_drops = Vec::new();
                    while let Ok(paths) = shelf_hint_drop_rx.try_recv() {
                        pending_hint_drops.push(paths);
                    }

                    if pending_tray_clicks.is_empty()
                        && pending_tray.is_empty()
                        && pending_hooks.is_empty()
                        && pending_hotkeys.is_empty()
                        && pending_opens.is_empty()
                        && pending_new_panels == 0
                        && pending_shelf_editors.is_empty()
                        && pending_hint_drops.is_empty()
                    {
                        continue;
                    }

                    let should_break = cx.update(|cx| {
                        for cmd in pending_tray {
                            if handle_tray_command(cmd, cx) {
                                return true;
                            }
                        }
                        for click in pending_tray_clicks {
                            handle_tray_icon_click(click, cx);
                        }
                        for ev in pending_hooks {
                            handle_hook_event(ev, cx);
                        }
                        for ev in pending_hotkeys {
                            handle_global_hotkey(ev, cx);
                        }
                        for req in pending_opens {
                            let content = resolve_open_editor_content(
                                req.captured_text,
                                req.is_explicit_selection,
                                cx,
                            );
                            open_floating_panel(content, req.cursor, true, true, None, cx);
                        }
                        for _ in 0..pending_new_panels {
                            open_comparison_panel_from_clipboard(cx);
                        }
                        for req in pending_shelf_editors {
                            handle_shelf_editor_request(req, cx);
                        }
                        for paths in pending_hint_drops {
                            let edge = cx.global::<AppRuntime>().settings.shelf_edge;
                            cx.global_mut::<AppRuntime>().active_shelf_hint = None;
                            open_file_shelf(paths, None, edge, true, false, cx);
                        }
                        false
                    });

                    if should_break {
                        break;
                    }
                }
            })
            .detach();
        });
}

fn matching_draft_snapshot(
    draft_store: &SharedDraftStore,
    current_clipboard_seq: Option<u64>,
) -> Option<PanelDraftSnapshot> {
    let seq = current_clipboard_seq?;
    let guard = draft_store.lock().ok()?;
    let snapshot = guard.as_ref()?;
    if snapshot.clipboard_seq == Some(seq) && !snapshot.text.trim().is_empty() {
        Some(snapshot.clone())
    } else {
        None
    }
}

fn resolve_open_editor_content(
    captured_text: Option<String>,
    is_explicit_selection: bool,
    cx: &App,
) -> PanelInitContent {
    let draft_store = Arc::clone(&cx.global::<AppRuntime>().draft_store);
    let current_seq = input_hook::clipboard_sequence_number();
    resolve_open_editor_content_inner(captured_text, is_explicit_selection, &draft_store, current_seq)
}

fn resolve_open_editor_content_inner(
    captured_text: Option<String>,
    is_explicit_selection: bool,
    draft_store: &SharedDraftStore,
    current_clipboard_seq: Option<u64>,
) -> PanelInitContent {
    let non_empty = captured_text.filter(|s| !s.trim().is_empty());
    if is_explicit_selection && non_empty.is_some() {
        return PanelInitContent::Raw(non_empty);
    }
    if let Some(draft) = matching_draft_snapshot(draft_store, current_clipboard_seq) {
        return PanelInitContent::RestoredDraft {
            text: draft.text,
            source_format: draft.source_format,
        };
    }
    PanelInitContent::Raw(non_empty)
}

const TRAY_TOGGLE_DEBOUNCE: Duration = Duration::from_millis(250);

fn handle_tray_icon_click(click: TrayIconClick, cx: &mut App) {
    match click {
        TrayIconClick::Down { .. } => {
            let existing = cx.global_mut::<AppRuntime>().active_tray_menu.take();
            if let Some(tracked) = existing {
                let was_alive = tracked
                    .handle
                    .update(cx, |_, window, _| {
                        window.remove_window();
                    })
                    .is_ok();
                if was_alive {
                    let runtime = cx.global_mut::<AppRuntime>();
                    runtime.suppress_next_tray_up = true;
                    if let Ok(mut guard) = runtime.tray_menu_dismissed_at.lock() {
                        *guard = Some(Instant::now());
                    }
                    if let Some(tray) = &runtime.tray {
                        tray.set_highlighted(false);
                    }
                    return;
                }
            }

            let recently_dismissed = {
                let runtime = cx.global::<AppRuntime>();
                runtime
                    .tray_menu_dismissed_at
                    .lock()
                    .ok()
                    .and_then(|g| *g)
                    .is_some_and(|t| t.elapsed() < TRAY_TOGGLE_DEBOUNCE)
            };
            cx.global_mut::<AppRuntime>().suppress_next_tray_up = recently_dismissed;
        }
        TrayIconClick::Up { anchor } => {
            let suppressed = {
                let runtime = cx.global_mut::<AppRuntime>();
                std::mem::replace(&mut runtime.suppress_next_tray_up, false)
            };
            if suppressed {
                if let Some(tray) = &cx.global::<AppRuntime>().tray {
                    tray.set_highlighted(false);
                }
                return;
            }

            let existing = cx.global_mut::<AppRuntime>().active_tray_menu.take();
            if let Some(tracked) = existing {
                let was_alive = tracked
                    .handle
                    .update(cx, |_, window, _| {
                        window.remove_window();
                    })
                    .is_ok();
                if was_alive {
                    if let Some(tray) = &cx.global::<AppRuntime>().tray {
                        tray.set_highlighted(false);
                    }
                    return;
                }
            }

            let logical_anchor = cx
                .global::<AppRuntime>()
                .tray
                .as_ref()
                .and_then(|tray| tray.logical_anchor_rect(anchor));
            open_tray_menu(logical_anchor, cx);
        }
    }
}

fn handle_tray_command(cmd: TrayCommand, cx: &mut App) -> bool {
    match cmd {
        TrayCommand::OpenFromClipboard => {
            let clipboard = input_hook::clipboard::read_clipboard_text().ok();
            let content = resolve_open_editor_content(clipboard, false, cx);
            open_floating_panel(content, None, true, true, None, cx);
            false
        }
        TrayCommand::OpenFileShelf => {
            let edge = cx.global::<AppRuntime>().settings.shelf_edge;
            close_shelf_hint(cx);
            open_file_shelf(Vec::new(), None, edge, true, false, cx);
            false
        }
        TrayCommand::ToggleEnabled => {
            let next = {
                let runtime = cx.global_mut::<AppRuntime>();
                runtime.settings.hook_enabled = !runtime.settings.hook_enabled;
                if let Some(ctrl) = &runtime.hook_control {
                    ctrl.set_enabled(runtime.settings.hook_enabled);
                }
                runtime.settings.hook_enabled
            };
            info!(enabled = next, "toggled global right-click hook");
            false
        }
        TrayCommand::ToggleHotkey => {
            let next = {
                let runtime = cx.global_mut::<AppRuntime>();
                if let Some(hotkey) = &runtime.hotkey_handle {
                    runtime.settings.hotkey_enabled = !runtime.settings.hotkey_enabled;
                    hotkey.set_enabled(runtime.settings.hotkey_enabled);
                }
                runtime.settings.hotkey_enabled
            };
            info!(enabled = next, "toggled global Ctrl+Alt+Space hotkey");
            false
        }
        TrayCommand::ToggleShelf => {
            let next = {
                let runtime = cx.global_mut::<AppRuntime>();
                runtime.settings.shelf_enabled = !runtime.settings.shelf_enabled;
                if let Some(ctrl) = &runtime.hook_control {
                    ctrl.set_shelf_enabled(runtime.settings.shelf_enabled);
                }
                runtime.settings.shelf_enabled
            };
            info!(enabled = next, "toggled edge-drag file shelf");
            false
        }
        TrayCommand::SetShelfEdge(edge) => {
            {
                let runtime = cx.global_mut::<AppRuntime>();
                runtime.settings.shelf_edge = edge;
                if let Some(ctrl) = &runtime.hook_control {
                    ctrl.set_shelf_edge(edge);
                }
            }
            info!(?edge, "updated file shelf dock edge");
            false
        }
        TrayCommand::SyncAutoStart(enabled) => {
            cx.global_mut::<AppRuntime>().settings.auto_start = enabled;
            info!(enabled, "updated launch-at-login setting");
            false
        }
        TrayCommand::SetHoldMs(ms) => {
            let duration = Duration::from_millis(ms);
            {
                let runtime = cx.global_mut::<AppRuntime>();
                runtime.settings.hold_duration = duration;
                if let Some(ctrl) = &runtime.hook_control {
                    ctrl.set_hold_duration(duration);
                }
            }
            info!(hold_ms = ms, "updated long-press threshold");
            false
        }
        TrayCommand::MenuClosed => {
            let active_handle = cx
                .global::<AppRuntime>()
                .active_tray_menu
                .as_ref()
                .map(|tracked| tracked.handle);
            let still_alive = active_handle
                .is_some_and(|handle| handle.update(cx, |_, _, _| ()).is_ok());
            if !still_alive {
                let runtime = cx.global_mut::<AppRuntime>();
                runtime.active_tray_menu = None;
                if let Some(tray) = &runtime.tray {
                    tray.set_highlighted(false);
                }
            }
            false
        }
        TrayCommand::Quit => {
            info!("quitting RPanel from tray menu");
            // Explicitly unhook global hooks and hotkey before terminating the UI event loop.
            let runtime = cx.global_mut::<AppRuntime>();
            runtime.hotkey_handle.take();
            runtime._hook_handle.take();
            runtime.tray.take();
            cx.quit();
            true
        }
    }
}

fn resolve_quick_menu_payload(
    explicit_selection: Option<String>,
    cx: &App,
) -> (Option<String>, bool) {
    let draft_store = Arc::clone(&cx.global::<AppRuntime>().draft_store);
    let current_seq = input_hook::clipboard_sequence_number();
    resolve_quick_menu_payload_inner(
        explicit_selection,
        &draft_store,
        current_seq,
        || input_hook::clipboard::read_clipboard_text().ok(),
    )
}

fn resolve_quick_menu_payload_inner(
    explicit_selection: Option<String>,
    draft_store: &SharedDraftStore,
    current_clipboard_seq: Option<u64>,
    read_clipboard: impl FnOnce() -> Option<String>,
) -> (Option<String>, bool) {
    if let Some(sel) = explicit_selection.filter(|s| !s.trim().is_empty()) {
        return (Some(sel), true);
    }
    if let Some(draft) = matching_draft_snapshot(draft_store, current_clipboard_seq) {
        return (Some(draft.text), false);
    }
    let clip = read_clipboard().filter(|s| !s.trim().is_empty());
    (clip, false)
}

fn handle_global_hotkey(event: GlobalHotkeyEvent, cx: &mut App) {
    // Toggle behavior: if the compact quick menu is already open, dismiss it immediately.
    let existing_menu = cx.global_mut::<AppRuntime>().active_menu.take();
    if let Some(tracked) = existing_menu {
        let was_alive = tracked
            .handle
            .update(cx, |_, window, _| {
                window.remove_window();
            })
            .is_ok();
        if was_alive {
            info!("global hotkey dismissed active quick menu");
            return;
        }
    }

    // Prefer silent non-intrusive selection (macOS AX), then matching saved draft, then clipboard.
    let (text, is_explicit) =
        resolve_quick_menu_payload(input_hook::try_capture_selection_non_intrusive(), cx);

    info!(
        has_text = text.is_some(),
        is_explicit,
        "global hotkey summoned quick menu"
    );
    open_quick_menu(event.position, text, is_explicit, cx);
}

fn handle_hook_event(event: HookEvent, cx: &mut App) {
    match event {
        HookEvent::LongPressTriggered { position, captured } => {
            // Prefer newly selected text; when right-clicking blank space with no selection,
            // fall back consistently to unchanged saved draft -> latest clipboard text.
            let (text, is_explicit) = resolve_quick_menu_payload(captured.text, cx);
            info!(
                source = ?captured.source,
                is_explicit,
                payload_chars = text.as_ref().map(|s| s.chars().count()).unwrap_or(0),
                "long-press triggered"
            );
            open_quick_menu(Some(position), text, is_explicit, cx);
        }
        HookEvent::GlobalMouseDown { position, at } => {
            handle_global_mouse_down(position, at, cx);
        }
        HookEvent::ShelfDragHintShow { position, edge } => {
            if cx.global::<AppRuntime>().settings.shelf_enabled {
                info!(?position, ?edge, "file drag detected; showing translucent drop hint");
                open_shelf_hint(Some(position), edge, cx);
            }
        }
        HookEvent::ShelfEdgeTriggered { position, edge } => {
            if cx.global::<AppRuntime>().settings.shelf_enabled {
                info!(?position, ?edge, "edge-drag summoned file shelf");
                close_shelf_hint(cx);
                open_file_shelf(Vec::new(), Some(position), edge, false, true, cx);
            }
        }
        HookEvent::ShelfDragEnded { .. } => {
            schedule_shelf_drag_end_cleanup(cx);
        }
        HookEvent::PermissionRequired => {
            warn!("Accessibility permission required to intercept mouse events");
        }
    }
}

fn handle_global_mouse_down(position: ScreenPoint, at: Instant, cx: &mut App) {
    let (menu, tray_menu, panels) = {
        let runtime = cx.global::<AppRuntime>();
        (
            runtime.active_menu.clone(),
            runtime.active_tray_menu.clone(),
            runtime.active_panels.clone(),
        )
    };

    if let Some(tracked) = menu
        && should_clear_after_outside_click(&tracked, position, at, cx)
    {
        let runtime = cx.global_mut::<AppRuntime>();
        if runtime
            .active_menu
            .as_ref()
            .is_some_and(|current| current.handle == tracked.handle)
        {
            runtime.active_menu = None;
        }
    }

    if let Some(tracked) = tray_menu
        && should_clear_after_outside_click(&tracked, position, at, cx)
    {
        let runtime = cx.global_mut::<AppRuntime>();
        if runtime
            .active_tray_menu
            .as_ref()
            .is_some_and(|current| current.handle == tracked.handle)
        {
            runtime.active_tray_menu = None;
            if let Ok(mut guard) = runtime.tray_menu_dismissed_at.lock() {
                *guard = Some(Instant::now());
            }
            if let Some(tray) = &runtime.tray {
                tray.set_highlighted(false);
            }
        }
    }

    let mut to_remove = Vec::new();
    for tracked in &panels {
        if should_clear_after_outside_click(tracked, position, at, cx) {
            to_remove.push(tracked.handle);
        }
    }
    if !to_remove.is_empty() {
        let runtime = cx.global_mut::<AppRuntime>();
        runtime
            .active_panels
            .retain(|current| !to_remove.contains(&current.handle));
    }
}

/// Inspect `tracked` against a global mouse-down at `position`.
/// Closes the window if the click occurred after it opened and lies outside its OS bounds.
/// Returns `true` when the tracked slot should be cleared (dismissed or already closed).
fn should_clear_after_outside_click(
    tracked: &TrackedWindow,
    position: ScreenPoint,
    at: Instant,
    cx: &mut App,
) -> bool {
    if !tracked.dismiss_on_outside_click
        || tracked.pinned.load(Ordering::Acquire)
        || at <= tracked.opened_at
    {
        return false;
    }

    tracked
        .handle
        .update(cx, |_, window, _| {
            let Some(raw_handle) = native_window_handle(window) else {
                return false;
            };
            if input_hook::window_contains_screen_point(raw_handle, position) == Some(false) {
                window.remove_window();
                true
            } else {
                false
            }
        })
        .unwrap_or(true)
}

fn native_window_handle(window: &Window) -> Option<isize> {
    let handle = HasWindowHandle::window_handle(window).ok()?;
    match handle.as_raw() {
        #[cfg(target_os = "macos")]
        RawWindowHandle::AppKit(appkit) => Some(appkit.ns_view.as_ptr() as isize),
        #[cfg(windows)]
        RawWindowHandle::Win32(win32) => Some(win32.hwnd.get()),
        _ => None,
    }
}

fn open_tray_menu(anchor: Option<ScreenRect>, cx: &mut App) {
    let (prev_menu, prev_tray_menu, state, command_tx, dismissed_at, dismiss_watch) = {
        let runtime = cx.global_mut::<AppRuntime>();
        let prev_menu = runtime.active_menu.take();
        let prev_tray = runtime.active_tray_menu.take();
        runtime.settings.auto_start = autostart::is_enabled();
        let state = TrayMenuState {
            hook_enabled: runtime.settings.hook_enabled,
            hotkey_available: runtime.hotkey_handle.is_some(),
            hotkey_enabled: runtime.settings.hotkey_enabled,
            auto_start_available: autostart::is_supported(),
            auto_start_enabled: runtime.settings.auto_start,
            hold_ms: runtime.settings.hold_duration.as_millis() as u64,
            shelf_enabled: runtime.settings.shelf_enabled,
            shelf_edge: runtime.settings.shelf_edge,
        };
        let tx = runtime.tray_cmd_tx.clone();
        let dismissed_at = Arc::clone(&runtime.tray_menu_dismissed_at);
        let watch = runtime
            .hook_control
            .as_ref()
            .map(|ctrl| ctrl.acquire_dismiss_watch());
        (prev_menu, prev_tray, state, tx, dismissed_at, watch)
    };
    dismiss_window(prev_menu, cx);
    dismiss_window(prev_tray_menu, cx);

    let (display_id, bounds) = resolve_tray_menu_placement(anchor, cx);

    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        display_id,
        kind: WindowKind::PopUp,
        titlebar: None,
        window_decorations: Some(WindowDecorations::Client),
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        focus: true,
        show: true,
        ..Default::default()
    };

    match open_floating_window(
        options,
        crate::ui::panel::palette::CARD_BG,
        cx,
        |rounded, window, cx| {
            cx.new(|cx| {
                TrayMenu::new(
                    state,
                    command_tx,
                    dismissed_at,
                    rounded,
                    dismiss_watch,
                    window,
                    cx,
                )
            })
        },
    ) {
        Ok((handle, _menu)) => {
            let runtime = cx.global_mut::<AppRuntime>();
            runtime.active_tray_menu = Some(TrackedWindow {
                handle,
                opened_at: Instant::now(),
                dismiss_on_outside_click: true,
                pinned: Arc::new(AtomicBool::new(false)),
            });
            if let Some(tray) = &runtime.tray {
                tray.set_highlighted(true);
            }
            cx.activate(true);
        }
        Err(err) => {
            if let Some(tray) = &cx.global::<AppRuntime>().tray {
                tray.set_highlighted(false);
            }
            error!("Failed to open custom tray menu: {err:?}");
        }
    }
}

fn open_quick_menu(
    cursor: Option<ScreenPoint>,
    captured_text: Option<String>,
    is_explicit_selection: bool,
    cx: &mut App,
) {
    let (prev_menu, prev_tray_menu, open_editor_tx, dismiss_watch) = {
        let runtime = cx.global_mut::<AppRuntime>();
        let prev = runtime.active_menu.take();
        let prev_tray = runtime.active_tray_menu.take();
        if let Some(tray) = &runtime.tray {
            tray.set_highlighted(false);
        }
        let tx = runtime.open_editor_tx.clone();
        let watch = runtime
            .hook_control
            .as_ref()
            .map(|ctrl| ctrl.acquire_dismiss_watch());
        (prev, prev_tray, tx, watch)
    };
    dismiss_window(prev_menu, cx);
    dismiss_window(prev_tray_menu, cx);

    let smart_insight = captured_text
        .as_deref()
        .and_then(json_engine::detect_smart_insight);
    let (display_id, bounds) =
        resolve_quick_menu_placement(cursor, smart_insight.is_some(), cx);

    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        display_id,
        kind: WindowKind::PopUp,
        titlebar: None,
        window_decorations: Some(WindowDecorations::Client),
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        focus: true,
        show: true,
        ..Default::default()
    };

    match open_floating_window(
        options,
        crate::ui::panel::palette::CARD_BG,
        cx,
        |rounded, window, cx| {
            cx.new(|cx| {
                QuickActionMenu::new(
                    cursor,
                    captured_text,
                    is_explicit_selection,
                    smart_insight,
                    open_editor_tx,
                    rounded,
                    dismiss_watch,
                    window,
                    cx,
                )
            })
        },
    ) {
        Ok((handle, _menu)) => {
            cx.global_mut::<AppRuntime>().active_menu = Some(TrackedWindow {
                handle,
                opened_at: Instant::now(),
                dismiss_on_outside_click: true,
                pinned: Arc::new(AtomicBool::new(false)),
            });
            cx.activate(true);
        }
        Err(err) => {
            error!("Failed to open quick action menu: {err:?}");
        }
    }
}

fn open_comparison_panel_from_clipboard(cx: &mut App) {
    let clipboard = input_hook::clipboard::read_clipboard_text().ok();
    let existing_panels = cx.global::<AppRuntime>().active_panels.clone();
    let live_panels: Vec<_> = existing_panels
        .into_iter()
        .filter(|tracked| tracked.handle.update(cx, |_, _, _| ()).is_ok())
        .collect();

    let placement_override = if live_panels.len() == 1 {
        let preferred_display = live_panels[0]
            .handle
            .update(cx, |_, window, cx| window.display(cx).map(|d| d.id()))
            .ok()
            .flatten();
        if let Some((display_id, left_bounds, right_bounds)) =
            resolve_side_by_side_pair_placement(preferred_display, cx)
        {
            reposition_window(&live_panels[0].handle, left_bounds, cx);
            Some((display_id, right_bounds))
        } else {
            None
        }
    } else {
        None
    };

    open_floating_panel(
        PanelInitContent::Raw(clipboard),
        None,
        false,
        false,
        placement_override,
        cx,
    );
}

fn reposition_window(handle: &AnyWindowHandle, bounds: Bounds<Pixels>, cx: &mut App) {
    let _ = handle.update(cx, |_, window, _| {
        let Some(raw_handle) = native_window_handle(window) else {
            return;
        };
        let x = f32::from(bounds.origin.x).round() as i32;
        let y = f32::from(bounds.origin.y).round() as i32;
        let width = f32::from(bounds.size.width).round() as i32;
        let height = f32::from(bounds.size.height).round() as i32;
        input_hook::set_window_bounds(raw_handle, x, y, width, height);
    });
}

fn open_floating_panel(
    init_content: PanelInitContent,
    cursor: Option<ScreenPoint>,
    auto_hide_on_blur: bool,
    dismiss_existing_unpinned: bool,
    placement_override: Option<(Option<DisplayId>, Bounds<Pixels>)>,
    cx: &mut App,
) {
    let initial_pinned = !auto_hide_on_blur;
    let pinned = Arc::new(AtomicBool::new(initial_pinned));

    let (
        prev_menu,
        prev_tray_menu,
        existing_panels,
        hook_control,
        dismiss_watch,
        draft_store,
        new_panel_tx,
    ) = {
        let runtime = cx.global_mut::<AppRuntime>();
        let prev_menu = runtime.active_menu.take();
        let prev_tray_menu = runtime.active_tray_menu.take();
        if let Some(tray) = &runtime.tray {
            tray.set_highlighted(false);
        }
        let existing_panels = std::mem::take(&mut runtime.active_panels);
        let hook_control = runtime.hook_control.clone();
        let watch = if !initial_pinned {
            hook_control.as_ref().map(|ctrl| ctrl.acquire_dismiss_watch())
        } else {
            None
        };
        let draft_store = Arc::clone(&runtime.draft_store);
        let new_panel_tx = runtime.new_panel_tx.clone();
        (
            prev_menu,
            prev_tray_menu,
            existing_panels,
            hook_control,
            watch,
            draft_store,
            new_panel_tx,
        )
    };
    dismiss_window(prev_menu, cx);
    dismiss_window(prev_tray_menu, cx);

    // Keep all live pinned panels open for side-by-side comparison; dismiss unpinned panels
    // when opening via standard triggers so temporary windows never pile up.
    let mut kept_panels = Vec::with_capacity(existing_panels.len());
    for tracked in existing_panels {
        let is_live = tracked.handle.update(cx, |_, _, _| ()).is_ok();
        if !is_live {
            continue;
        }
        if dismiss_existing_unpinned && !tracked.pinned.load(Ordering::Acquire) {
            dismiss_window(Some(tracked), cx);
        } else {
            kept_panels.push(tracked);
        }
    }

    let (display_id, bounds) = match placement_override {
        Some(explicit) => explicit,
        None => {
            let cascade_index = if cursor.is_none() {
                kept_panels.len()
            } else {
                0
            };
            resolve_panel_placement(cursor, cascade_index, cx)
        }
    };
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        display_id,
        kind: WindowKind::Floating,
        titlebar: None,
        window_decorations: Some(WindowDecorations::Client),
        is_movable: true,
        is_resizable: true,
        is_minimizable: false,
        focus: true,
        show: true,
        ..Default::default()
    };

    let panel_pinned = Arc::clone(&pinned);
    let opened = open_floating_window(
        options,
        crate::ui::panel::palette::SURFACE_BG,
        cx,
        |rounded, window, cx| {
            cx.new(|cx| {
                FloatingPanel::new(
                    init_content,
                    panel_pinned,
                    rounded,
                    hook_control,
                    dismiss_watch,
                    draft_store,
                    new_panel_tx,
                    window,
                    cx,
                )
            })
        },
    );

    match opened {
        Ok((handle, _panel)) => {
            kept_panels.push(TrackedWindow {
                handle,
                opened_at: Instant::now(),
                dismiss_on_outside_click: true,
                pinned,
            });
            cx.global_mut::<AppRuntime>().active_panels = kept_panels;
            cx.activate(true);
        }
        Err(err) => {
            cx.global_mut::<AppRuntime>().active_panels = kept_panels;
            error!("Failed to open floating JSON panel: {err:?}");
        }
    }
}

fn dismiss_window(tracked: Option<TrackedWindow>, cx: &mut App) {
    if let Some(tracked) = tracked {
        let _ = tracked.handle.update(cx, |_, window, _| {
            window.remove_window();
        });
    }
}

fn close_shelf_hint(cx: &mut App) {
    if let Some(handle) = cx.global_mut::<AppRuntime>().active_shelf_hint.take() {
        let _ = handle.update(cx, |_, window, _| {
            window.remove_window();
        });
    }
}

fn open_shelf_hint(cursor: Option<ScreenPoint>, edge: ShelfEdge, cx: &mut App) {
    // When the full shelf drawer is already open and alive, no extra drop hint is needed.
    let existing_shelf = cx
        .global::<AppRuntime>()
        .active_shelf
        .as_ref()
        .map(|(handle, _)| *handle);
    if existing_shelf.is_some_and(|handle| handle.update(cx, |_, _, _| ()).is_ok()) {
        return;
    }

    let existing_hint = cx.global::<AppRuntime>().active_shelf_hint;
    if existing_hint.is_some_and(|handle| handle.update(cx, |_, _, _| ()).is_ok()) {
        return;
    }

    let drop_tx = cx.global::<AppRuntime>().shelf_hint_drop_tx.clone();
    let (display_id, bounds) = resolve_shelf_hint_placement(cursor, edge, cx);

    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        display_id,
        kind: WindowKind::PopUp,
        titlebar: None,
        window_decorations: Some(WindowDecorations::Client),
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        focus: false,
        show: true,
        ..Default::default()
    };

    match open_floating_window(
        options,
        crate::ui::panel::palette::SURFACE_BG,
        cx,
        |rounded, _window, cx| cx.new(|_| ShelfDropHint::new(rounded, drop_tx)),
    ) {
        Ok((handle, _hint)) => {
            cx.global_mut::<AppRuntime>().active_shelf_hint = Some(handle);
        }
        Err(err) => {
            error!("Failed to open translucent shelf drop hint: {err:?}");
        }
    }
}

fn open_file_shelf(
    initial_paths: Vec<std::path::PathBuf>,
    cursor: Option<ScreenPoint>,
    edge: ShelfEdge,
    activate: bool,
    opened_by_edge_drag: bool,
    cx: &mut App,
) {
    // Reuse an existing live shelf window instead of spawning duplicates.
    let existing = cx.global::<AppRuntime>().active_shelf.clone();
    if let Some((handle, entity)) = existing {
        let alive = handle
            .update(cx, |_, window, cx| {
                if !initial_paths.is_empty() {
                    entity.update(cx, |shelf, cx| {
                        shelf.add_paths(&initial_paths, cx);
                    });
                }
                if activate {
                    window.activate_window();
                    cx.activate(true);
                }
            })
            .is_ok();
        if alive {
            return;
        }
        cx.global_mut::<AppRuntime>().active_shelf = None;
    }

    let editor_tx = cx.global::<AppRuntime>().shelf_editor_tx.clone();
    let shelf_store = Arc::clone(&cx.global::<AppRuntime>().shelf_store);
    let (display_id, bounds) = resolve_shelf_placement(cursor, edge, cx);

    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        display_id,
        kind: WindowKind::PopUp,
        titlebar: None,
        window_decorations: Some(WindowDecorations::Client),
        is_movable: true,
        is_resizable: false,
        is_minimizable: false,
        focus: activate,
        show: true,
        ..Default::default()
    };

    match open_floating_window(
        options,
        crate::ui::panel::palette::SURFACE_BG,
        cx,
        |rounded, _window, cx| {
            cx.new(|cx| {
                FileShelf::new(
                    initial_paths,
                    rounded,
                    opened_by_edge_drag,
                    editor_tx,
                    shelf_store,
                    cx,
                )
            })
        },
    ) {
        Ok((handle, entity)) => {
            cx.global_mut::<AppRuntime>().active_shelf = Some((handle, entity));
            if activate {
                cx.activate(true);
            }
        }
        Err(err) => {
            error!("Failed to open file shelf drawer: {err:?}");
        }
    }
}

/// Auto-dismiss the translucent drop hint shortly after the mouse button is released (giving
/// GPUI's `on_drop` handler time to run first), and also close an empty edge-summoned shelf.
fn schedule_shelf_drag_end_cleanup(cx: &mut App) {
    cx.spawn(async move |cx| {
        cx.background_executor()
            .timer(Duration::from_millis(180))
            .await;
        cx.update(close_shelf_hint);

        cx.background_executor()
            .timer(Duration::from_millis(120))
            .await;
        cx.update(|cx| {
            let Some((handle, entity)) = cx.global::<AppRuntime>().active_shelf.clone() else {
                return;
            };
            let should_close = {
                let shelf = entity.read(cx);
                shelf.opened_by_edge_drag() && shelf.is_empty()
            };
            if should_close {
                let _ = handle.update(cx, |_, window, _| {
                    window.remove_window();
                });
                cx.global_mut::<AppRuntime>().active_shelf = None;
            }
        });
    })
    .detach();
}

fn handle_shelf_editor_request(req: ShelfEditorRequest, cx: &mut App) {
    match req {
        ShelfEditorRequest::OpenSingle(path) => match std::fs::read_to_string(&path) {
            Ok(text) => {
                open_floating_panel(PanelInitContent::Raw(Some(text)), None, false, true, None, cx);
            }
            Err(err) => {
                warn!(path = %path.display(), "failed to read shelf text file: {err}");
            }
        },
        ShelfEditorRequest::ComparePair(first, second) => {
            let text_a = match std::fs::read_to_string(&first) {
                Ok(text) => Some(text),
                Err(err) => {
                    warn!(path = %first.display(), "failed to read shelf compare file: {err}");
                    None
                }
            };
            let text_b = match std::fs::read_to_string(&second) {
                Ok(text) => Some(text),
                Err(err) => {
                    warn!(path = %second.display(), "failed to read shelf compare file: {err}");
                    None
                }
            };
            match (text_a, text_b) {
                (Some(a), Some(b)) => {
                    let (left_override, right_override) =
                        match resolve_side_by_side_pair_placement(None, cx) {
                            Some((display_id, left, right)) => {
                                (Some((display_id, left)), Some((display_id, right)))
                            }
                            None => (None, None),
                        };
                    open_floating_panel(
                        PanelInitContent::Raw(Some(a)),
                        None,
                        false,
                        true,
                        left_override,
                        cx,
                    );
                    open_floating_panel(
                        PanelInitContent::Raw(Some(b)),
                        None,
                        false,
                        false,
                        right_override,
                        cx,
                    );
                }
                (Some(single), None) | (None, Some(single)) => {
                    open_floating_panel(
                        PanelInitContent::Raw(Some(single)),
                        None,
                        false,
                        true,
                        None,
                        cx,
                    );
                }
                (None, None) => {}
            }
        }
    }
}

fn supports_transparent_surface() -> bool {
    !cfg!(windows)
        || !env::var("GPUI_DISABLE_DIRECT_COMPOSITION")
            .is_ok_and(|value| value == "true" || value == "1")
}

/// Open a frameless floating GPUI window:
/// - On macOS and Windows desktop (DirectComposition enabled), uses a transparent surface and
///   disables Windows DWM non-client frame rendering so all 4 rounded corners are cleanly cut.
/// - On Windows RDP/VDI (`GPUI_DISABLE_DIRECT_COMPOSITION=1`), falls back to an opaque square
///   surface because `DXGI_ALPHA_MODE_IGNORE` cannot render transparent corners.
fn open_floating_window<V: Render>(
    mut options: WindowOptions,
    opaque_root_bg: u32,
    cx: &mut App,
    build: impl FnOnce(bool, &mut Window, &mut App) -> Entity<V>,
) -> Result<(AnyWindowHandle, Entity<V>)> {
    let transparent = supports_transparent_surface();
    options.window_background = if transparent {
        WindowBackgroundAppearance::Transparent
    } else {
        WindowBackgroundAppearance::Opaque
    };

    let mut built = None;
    let window = cx.open_window(options, |window, cx| {
        if transparent && let Some(hwnd) = native_window_handle(window) {
            input_hook::disable_dwm_window_frame(hwnd);
        }
        let view = build(transparent, window, cx);
        built = Some(view.clone());
        cx.new(|cx| {
            let root = gpui_kit::base::Root::new(view, window, cx);
            if transparent {
                root.bg(transparent_black())
            } else {
                root.bg(rgb(opaque_root_bg))
            }
        })
    })?;
    Ok((
        window.into(),
        built.expect("open_floating_window ran its build closure"),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use json_engine::SourceFormat;

    #[test]
    fn restores_draft_when_clipboard_sequence_is_unchanged() {
        let store: SharedDraftStore = Arc::new(Mutex::new(Some(PanelDraftSnapshot {
            text: r#"{"edited": true}"#.to_string(),
            source_format: SourceFormat::Json5,
            clipboard_seq: Some(42),
        })));

        match resolve_open_editor_content_inner(
            Some(r#"{"original": 1}"#.to_string()),
            false,
            &store,
            Some(42),
        ) {
            PanelInitContent::RestoredDraft {
                text,
                source_format,
            } => {
                assert_eq!(text, r#"{"edited": true}"#);
                assert_eq!(source_format, SourceFormat::Json5);
            }
            other => panic!("expected RestoredDraft, got {other:?}"),
        }
    }

    #[test]
    fn loads_new_clipboard_when_sequence_changes() {
        let store: SharedDraftStore = Arc::new(Mutex::new(Some(PanelDraftSnapshot {
            text: r#"{"edited": true}"#.to_string(),
            source_format: SourceFormat::Json,
            clipboard_seq: Some(42),
        })));

        match resolve_open_editor_content_inner(
            Some(r#"{"fresh": 2}"#.to_string()),
            false,
            &store,
            Some(43),
        ) {
            PanelInitContent::Raw(Some(text)) => assert_eq!(text, r#"{"fresh": 2}"#),
            other => panic!("expected Raw(Some), got {other:?}"),
        }
    }

    #[test]
    fn explicit_selection_takes_priority_over_saved_draft() {
        let store: SharedDraftStore = Arc::new(Mutex::new(Some(PanelDraftSnapshot {
            text: r#"{"edited": true}"#.to_string(),
            source_format: SourceFormat::Json,
            clipboard_seq: Some(42),
        })));

        match resolve_open_editor_content_inner(
            Some(r#"{"selected": 99}"#.to_string()),
            true,
            &store,
            Some(42),
        ) {
            PanelInitContent::Raw(Some(text)) => assert_eq!(text, r#"{"selected": 99}"#),
            other => panic!("expected Raw(Some), got {other:?}"),
        }
    }

    #[test]
    fn quick_menu_payload_falls_back_from_selection_to_draft_then_clipboard() {
        let store: SharedDraftStore = Arc::new(Mutex::new(Some(PanelDraftSnapshot {
            text: r#"{"draft": 1}"#.to_string(),
            source_format: SourceFormat::Json,
            clipboard_seq: Some(10),
        })));

        // Explicit selection wins over draft and clipboard.
        let (text, is_explicit) = resolve_quick_menu_payload_inner(
            Some("1700000000".to_string()),
            &store,
            Some(10),
            || Some("clipboard".to_string()),
        );
        assert_eq!(text.as_deref(), Some("1700000000"));
        assert!(is_explicit);

        // No selection + unchanged clipboard restores matching draft.
        let (text, is_explicit) =
            resolve_quick_menu_payload_inner(None, &store, Some(10), || {
                Some("clipboard".to_string())
            });
        assert_eq!(text.as_deref(), Some(r#"{"draft": 1}"#));
        assert!(!is_explicit);

        // No selection + changed clipboard falls back to latest clipboard text.
        let (text, is_explicit) =
            resolve_quick_menu_payload_inner(None, &store, Some(11), || {
                Some("1700000000".to_string())
            });
        assert_eq!(text.as_deref(), Some("1700000000"));
        assert!(!is_explicit);
    }
}
