use std::thread;

use crossbeam_channel::Sender;
use input_hook::ShelfEdge;
#[cfg(not(target_os = "macos"))]
use input_hook::ScreenPoint;
use tracing::warn;
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
};

use crate::placement::ScreenRect;

/// Preset right-click hold thresholds shown in the tray menu.
pub const THRESHOLD_PRESETS_MS: [u64; 4] = [250, 300, 450, 600];

/// Commands emitted from the custom GPUI tray menu into the main event loop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    OpenFromClipboard,
    OpenFileShelf,
    ToggleEnabled,
    ToggleHotkey,
    ToggleShelf,
    SetShelfEdge(ShelfEdge),
    SyncAutoStart(bool),
    SetHoldMs(u64),
    MenuClosed,
    Quit,
}

/// Raw anchor coordinates captured when the user clicks the OS system tray icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrayAnchor {
    pub raw_rect_x: i32,
    pub raw_rect_y: i32,
    pub raw_rect_w: i32,
    pub raw_rect_h: i32,
    pub raw_cursor_x: i32,
    pub raw_cursor_y: i32,
}

/// Click events emitted by the native system tray icon (left or right button).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayIconClick {
    Down { anchor: TrayAnchor },
    Up { anchor: TrayAnchor },
}

/// Owns the native system tray icon for the lifetime of the app and bridges clicks to GPUI.
pub struct TrayController {
    tray: TrayIcon,
}

impl TrayController {
    pub fn init(click_tx: Sender<TrayIconClick>) -> Result<Self, String> {
        let icon = build_tray_icon()?;
        let builder = TrayIconBuilder::new().with_tooltip("RPanel — 右键悬浮工具面板");
        #[cfg(target_os = "macos")]
        let builder = builder.with_icon_templated(icon);
        #[cfg(not(target_os = "macos"))]
        let builder = builder.with_icon(icon);
        let tray = builder
            .build()
            .map_err(|e| format!("failed to build tray icon: {e}"))?;

        let tray_id = tray.id().clone();

        thread::Builder::new()
            .name("rpanel-tray-events".into())
            .spawn(move || {
                let rx = TrayIconEvent::receiver();
                while let Ok(event) = rx.recv() {
                    if let TrayIconEvent::Click {
                        id,
                        position,
                        rect,
                        button,
                        button_state,
                    } = event
                    {
                        if id != tray_id
                            || !matches!(button, MouseButton::Left | MouseButton::Right)
                        {
                            continue;
                        }

                        let anchor = TrayAnchor {
                            raw_rect_x: rect.position.x.round() as i32,
                            raw_rect_y: rect.position.y.round() as i32,
                            raw_rect_w: rect.size.width as i32,
                            raw_rect_h: rect.size.height as i32,
                            raw_cursor_x: position.x.round() as i32,
                            raw_cursor_y: position.y.round() as i32,
                        };

                        let click = match button_state {
                            MouseButtonState::Down => TrayIconClick::Down { anchor },
                            MouseButtonState::Up => TrayIconClick::Up { anchor },
                        };

                        if click_tx.send(click).is_err() {
                            break;
                        }
                    }
                }
            })
            .map_err(|e| format!("failed to spawn tray event listener: {e}"))?;

        Ok(Self { tray })
    }

    /// Resolve the tray icon's anchor rectangle in logical display coordinates.
    pub fn logical_anchor_rect(&self, fallback: TrayAnchor) -> Option<ScreenRect> {
        #[cfg(target_os = "macos")]
        {
            if let Some(item) = self.tray.ns_status_item() {
                let ptr = std::ptr::from_ref(&*item) as isize;
                if let Some((x, y, width, height)) = input_hook::status_item_logical_rect(ptr) {
                    return Some(ScreenRect {
                        x,
                        y,
                        width,
                        height,
                    });
                }
            }
            if let Some(cursor) = input_hook::current_cursor_position() {
                return Some(ScreenRect {
                    x: cursor.x,
                    y: cursor.y,
                    width: 1,
                    height: 1,
                });
            }
            let _ = fallback;
            None
        }

        #[cfg(not(target_os = "macos"))]
        {
            let _ = &self.tray;
            if fallback.raw_rect_w > 0 && fallback.raw_rect_h > 0 {
                let tl = input_hook::to_logical_point(ScreenPoint::new(
                    fallback.raw_rect_x,
                    fallback.raw_rect_y,
                ));
                let br = input_hook::to_logical_point(ScreenPoint::new(
                    fallback.raw_rect_x + fallback.raw_rect_w,
                    fallback.raw_rect_y + fallback.raw_rect_h,
                ));
                return Some(ScreenRect {
                    x: tl.x,
                    y: tl.y,
                    width: (br.x - tl.x).max(1),
                    height: (br.y - tl.y).max(1),
                });
            }
            let cursor = input_hook::to_logical_point(ScreenPoint::new(
                fallback.raw_cursor_x,
                fallback.raw_cursor_y,
            ));
            Some(ScreenRect {
                x: cursor.x,
                y: cursor.y,
                width: 1,
                height: 1,
            })
        }
    }

    /// Sync the macOS menu bar status item button highlight with the open state of the custom menu.
    pub fn set_highlighted(&self, highlighted: bool) {
        #[cfg(target_os = "macos")]
        if let Some(item) = self.tray.ns_status_item() {
            let ptr = std::ptr::from_ref(&*item) as isize;
            input_hook::set_status_item_highlighted(ptr, highlighted);
        }

        #[cfg(not(target_os = "macos"))]
        {
            let _ = (&self.tray, highlighted);
        }
    }
}

/// Load the pre-rendered 32x32 RGBA RPanel B2 tray icon (monochrome template on macOS,
/// full-color silver-titanium + Apple blue badge on Windows).
fn build_tray_icon() -> Result<Icon, String> {
    const SIZE: u32 = 32;
    #[cfg(target_os = "macos")]
    const RAW_RGBA: &[u8] = include_bytes!("../../../assets/tray-macos-32.rgba");
    #[cfg(not(target_os = "macos"))]
    const RAW_RGBA: &[u8] = include_bytes!("../../../assets/tray-windows-32.rgba");

    Icon::from_rgba(RAW_RGBA.to_vec(), SIZE, SIZE).map_err(|e| {
        warn!("failed to construct RGBA tray icon: {e}");
        e.to_string()
    })
}
