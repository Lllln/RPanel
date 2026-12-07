use gpui_kit::{App, Bounds, DisplayId, Pixels, Point, Size, px, size};
use input_hook::{ScreenPoint, ShelfEdge};

pub const PANEL_WIDTH: i32 = 680;
pub const PANEL_HEIGHT: i32 = 660;
pub const QUICK_MENU_WIDTH: i32 = 152;
pub const QUICK_MENU_HEIGHT: i32 = 48;
pub const QUICK_MENU_INSIGHT_WIDTH: i32 = 348;
pub const QUICK_MENU_INSIGHT_HEIGHT: i32 = 112;
pub const TRAY_MENU_WIDTH: i32 = 284;
pub const TRAY_MENU_HEIGHT: i32 = 444;
pub const SHELF_WIDTH: i32 = 316;
pub const SHELF_HEIGHT: i32 = 424;
pub const SHELF_HINT_WIDTH: i32 = 188;
pub const SHELF_HINT_HEIGHT: i32 = 92;
pub const EDGE_MARGIN: i32 = 16;
pub const SHELF_EDGE_INSET: i32 = 12;
pub const SHELF_HINT_EDGE_INSET: i32 = 18;
pub const SHELF_HINT_BOTTOM_INSET: i32 = 72;
pub const TRAY_EDGE_MARGIN: i32 = 8;
pub const TRAY_ANCHOR_GAP: i32 = 6;

/// Logical rectangle representing a monitor work area or floating panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

const CASCADE_STEP_PX: i32 = 28;
const CASCADE_WRAP: usize = 6;
pub const SIDE_BY_SIDE_GAP: i32 = 16;
const MIN_SIDE_BY_SIDE_PANEL_WIDTH: i32 = 540;

/// Resolve left and right centered bounds for two side-by-side comparison panels on `preferred_display_id`
/// (falling back to the primary display). Returns `None` if the target display is too narrow.
pub fn resolve_side_by_side_pair_placement(
    preferred_display_id: Option<DisplayId>,
    cx: &App,
) -> Option<(Option<DisplayId>, Bounds<Pixels>, Bounds<Pixels>)> {
    let target_display = preferred_display_id
        .and_then(|id| cx.displays().into_iter().find(|d| d.id() == id))
        .or_else(|| cx.primary_display())?;

    let b = target_display.bounds();
    let work_area = ScreenRect {
        x: f32::from(b.origin.x).round() as i32,
        y: f32::from(b.origin.y).round() as i32,
        width: f32::from(b.size.width).round() as i32,
        height: f32::from(b.size.height).round() as i32,
    };
    let (left_rect, right_rect) = place_side_by_side_pair(work_area)?;
    let to_bounds = |r: ScreenRect| {
        Bounds::new(
            Point::new(px(r.x as f32), px(r.y as f32)),
            size(px(r.width as f32), px(r.height as f32)),
        )
    };
    Some((
        Some(target_display.id()),
        to_bounds(left_rect),
        to_bounds(right_rect),
    ))
}

/// Compute left and right logical screen rectangles for two side-by-side comparison panels within
/// `work_area`. Returns `None` when the work area cannot comfortably fit two panels side-by-side.
pub fn place_side_by_side_pair(work_area: ScreenRect) -> Option<(ScreenRect, ScreenRect)> {
    let available_width = work_area.width - 2 * EDGE_MARGIN - SIDE_BY_SIDE_GAP;
    if available_width < 2 * MIN_SIDE_BY_SIDE_PANEL_WIDTH {
        return None;
    }

    let panel_width = (available_width / 2).min(PANEL_WIDTH);
    let panel_height = PANEL_HEIGHT.min((work_area.height - 2 * EDGE_MARGIN).max(320));
    let total_width = panel_width * 2 + SIDE_BY_SIDE_GAP;
    let left_x = work_area.x + (work_area.width - total_width) / 2;
    let right_x = left_x + panel_width + SIDE_BY_SIDE_GAP;
    let y = work_area.y + (work_area.height - panel_height) / 2;

    Some((
        ScreenRect {
            x: left_x,
            y,
            width: panel_width,
            height: panel_height,
        },
        ScreenRect {
            x: right_x,
            y,
            width: panel_width,
            height: panel_height,
        },
    ))
}

/// Resolve the target display and clamped bounds for the floating JSON editor panel.
/// When `cursor` is `None` and `cascade_index > 0`, shifts the centered window gently so multiple
/// comparison panels do not stack directly on top of one another.
pub fn resolve_panel_placement(
    cursor: Option<ScreenPoint>,
    cascade_index: usize,
    cx: &App,
) -> (Option<DisplayId>, Bounds<Pixels>) {
    let (display_id, mut bounds) = resolve_window_placement(cursor, PANEL_WIDTH, PANEL_HEIGHT, 14, cx);
    if cascade_index > 0 {
        let step = ((cascade_index % CASCADE_WRAP) as i32) * CASCADE_STEP_PX;
        let target_display = display_id
            .and_then(|id| cx.displays().into_iter().find(|d| d.id() == id))
            .or_else(|| cx.primary_display());
        if let Some(display) = target_display {
            let b = display.bounds();
            let min_x = f32::from(b.origin.x).round() as i32 + EDGE_MARGIN;
            let min_y = f32::from(b.origin.y).round() as i32 + EDGE_MARGIN;
            let max_x = (f32::from(b.origin.x + b.size.width).round() as i32
                - PANEL_WIDTH
                - EDGE_MARGIN)
                .max(min_x);
            let max_y = (f32::from(b.origin.y + b.size.height).round() as i32
                - PANEL_HEIGHT
                - EDGE_MARGIN)
                .max(min_y);
            let nx = (f32::from(bounds.origin.x).round() as i32 + step).clamp(min_x, max_x);
            let ny = (f32::from(bounds.origin.y).round() as i32 + step).clamp(min_y, max_y);
            bounds.origin = Point::new(px(nx as f32), px(ny as f32));
        } else {
            bounds.origin = Point::new(
                bounds.origin.x + px(step as f32),
                bounds.origin.y + px(step as f32),
            );
        }
    }
    (display_id, bounds)
}

/// Resolve the target display and clamped bounds for the compact right-click quick menu.
pub fn resolve_quick_menu_placement(
    cursor: Option<ScreenPoint>,
    has_insight: bool,
    cx: &App,
) -> (Option<DisplayId>, Bounds<Pixels>) {
    let (width, height) = if has_insight {
        (QUICK_MENU_INSIGHT_WIDTH, QUICK_MENU_INSIGHT_HEIGHT)
    } else {
        (QUICK_MENU_WIDTH, QUICK_MENU_HEIGHT)
    };
    resolve_window_placement(cursor, width, height, 10, cx)
}

/// Resolve the target display and clamped bounds for the custom styled system-tray popover menu.
/// Anchors below the icon when the tray sits in the upper half of the display (macOS menu bar /
/// top-docked taskbar) and above the icon when the tray sits in the lower half (Windows taskbar).
pub fn resolve_tray_menu_placement(
    anchor: Option<ScreenRect>,
    cx: &App,
) -> (Option<DisplayId>, Bounds<Pixels>) {
    let win_size: Size<Pixels> = size(px(TRAY_MENU_WIDTH as f32), px(TRAY_MENU_HEIGHT as f32));

    let Some(anchor) = anchor else {
        let primary = cx.primary_display();
        let display_id = primary.as_ref().map(|d| d.id());
        let bounds = Bounds::centered(display_id, win_size, cx);
        return (display_id, bounds);
    };

    let center_x = anchor.x + anchor.width / 2;
    let center_y = anchor.y + anchor.height / 2;

    let target_display = cx
        .displays()
        .into_iter()
        .find(|display| {
            let b = display.bounds();
            let left = f32::from(b.origin.x).round() as i32;
            let top = f32::from(b.origin.y).round() as i32;
            let w = f32::from(b.size.width).round() as i32;
            let h = f32::from(b.size.height).round() as i32;
            center_x >= left && center_x < left + w && center_y >= top && center_y < top + h
        })
        .or_else(|| cx.primary_display());

    if let Some(display) = target_display {
        let b = display.bounds();
        let work_area = ScreenRect {
            x: f32::from(b.origin.x).round() as i32,
            y: f32::from(b.origin.y).round() as i32,
            width: f32::from(b.size.width).round() as i32,
            height: f32::from(b.size.height).round() as i32,
        };
        let (x, y) = place_near_tray_anchor(
            anchor,
            TRAY_MENU_WIDTH,
            TRAY_MENU_HEIGHT,
            work_area,
            TRAY_EDGE_MARGIN,
            TRAY_ANCHOR_GAP,
        );
        let bounds = Bounds::new(Point::new(px(x as f32), px(y as f32)), win_size);
        return (Some(display.id()), bounds);
    }

    (None, Bounds::centered(None, win_size, cx))
}

/// Resolve the display and docked edge bounds for the floating file shelf drawer.
/// Anchors to the lower-middle zone of the configured edge (right or left) while staying cleanly
/// clear of menu bars, docks, and taskbars.
pub fn resolve_shelf_placement(
    cursor: Option<ScreenPoint>,
    edge: ShelfEdge,
    cx: &App,
) -> (Option<DisplayId>, Bounds<Pixels>) {
    let win_size: Size<Pixels> = size(px(SHELF_WIDTH as f32), px(SHELF_HEIGHT as f32));
    let logical_cursor = cursor.map(input_hook::to_logical_point);

    let target_display = logical_cursor
        .and_then(|pt| {
            cx.displays().into_iter().find(|display| {
                let b = display.bounds();
                let left = f32::from(b.origin.x).round() as i32;
                let top = f32::from(b.origin.y).round() as i32;
                let w = f32::from(b.size.width).round() as i32;
                let h = f32::from(b.size.height).round() as i32;
                pt.x >= left && pt.x < left + w && pt.y >= top && pt.y < top + h
            })
        })
        .or_else(|| cx.primary_display());

    if let Some(display) = target_display {
        let b = display.bounds();
        let left = f32::from(b.origin.x).round() as i32;
        let top = f32::from(b.origin.y).round() as i32;
        let width = f32::from(b.size.width).round() as i32;
        let height = f32::from(b.size.height).round() as i32;

        let x = match edge {
            ShelfEdge::Right => (left + width - SHELF_WIDTH - SHELF_EDGE_INSET).max(left),
            ShelfEdge::Left => left + SHELF_EDGE_INSET,
        };

        let min_y = top + 48;
        let max_y = (top + height - SHELF_HEIGHT - 64).max(min_y);
        let desired_y = match logical_cursor {
            Some(pt) => pt.y - SHELF_HEIGHT / 2,
            None => top + (height * 58 / 100) - SHELF_HEIGHT / 2,
        };
        let y = desired_y.clamp(min_y, max_y);

        let bounds = Bounds::new(Point::new(px(x as f32), px(y as f32)), win_size);
        return (Some(display.id()), bounds);
    }

    (None, Bounds::centered(None, win_size, cx))
}

/// Resolve the display and lower-corner bounds for the translucent file drag drop-hint zone.
/// Sits in the lower-right (or lower-left) corner while staying clear of docks and taskbars.
pub fn resolve_shelf_hint_placement(
    cursor: Option<ScreenPoint>,
    edge: ShelfEdge,
    cx: &App,
) -> (Option<DisplayId>, Bounds<Pixels>) {
    let win_size: Size<Pixels> = size(px(SHELF_HINT_WIDTH as f32), px(SHELF_HINT_HEIGHT as f32));
    let logical_cursor = cursor.map(input_hook::to_logical_point);

    let target_display = logical_cursor
        .and_then(|pt| {
            cx.displays().into_iter().find(|display| {
                let b = display.bounds();
                let left = f32::from(b.origin.x).round() as i32;
                let top = f32::from(b.origin.y).round() as i32;
                let w = f32::from(b.size.width).round() as i32;
                let h = f32::from(b.size.height).round() as i32;
                pt.x >= left && pt.x < left + w && pt.y >= top && pt.y < top + h
            })
        })
        .or_else(|| cx.primary_display());

    if let Some(display) = target_display {
        let b = display.bounds();
        let left = f32::from(b.origin.x).round() as i32;
        let top = f32::from(b.origin.y).round() as i32;
        let width = f32::from(b.size.width).round() as i32;
        let height = f32::from(b.size.height).round() as i32;

        let x = match edge {
            ShelfEdge::Right => (left + width - SHELF_HINT_WIDTH - SHELF_HINT_EDGE_INSET).max(left),
            ShelfEdge::Left => left + SHELF_HINT_EDGE_INSET,
        };
        let min_y = top + 48;
        let y = (top + height - SHELF_HINT_HEIGHT - SHELF_HINT_BOTTOM_INSET).max(min_y);

        let bounds = Bounds::new(Point::new(px(x as f32), px(y as f32)), win_size);
        return (Some(display.id()), bounds);
    }

    (None, Bounds::centered(None, win_size, cx))
}

fn resolve_window_placement(
    cursor: Option<ScreenPoint>,
    width: i32,
    height: i32,
    cursor_offset: i32,
    cx: &App,
) -> (Option<DisplayId>, Bounds<Pixels>) {
    let win_size: Size<Pixels> = size(px(width as f32), px(height as f32));

    let Some(raw_cursor) = cursor else {
        let primary = cx.primary_display();
        let display_id = primary.as_ref().map(|d| d.id());
        let bounds = Bounds::centered(display_id, win_size, cx);
        return (display_id, bounds);
    };

    let logical_cursor = input_hook::to_logical_point(raw_cursor);
    let displays = cx.displays();

    let target_display = displays
        .into_iter()
        .find(|display| {
            let b = display.bounds();
            let left = f32::from(b.origin.x).round() as i32;
            let top = f32::from(b.origin.y).round() as i32;
            let w = f32::from(b.size.width).round() as i32;
            let h = f32::from(b.size.height).round() as i32;
            logical_cursor.x >= left
                && logical_cursor.x < left + w
                && logical_cursor.y >= top
                && logical_cursor.y < top + h
        })
        .or_else(|| cx.primary_display());

    if let Some(display) = target_display {
        let b = display.bounds();
        let work_area = ScreenRect {
            x: f32::from(b.origin.x).round() as i32,
            y: f32::from(b.origin.y).round() as i32,
            width: f32::from(b.size.width).round() as i32,
            height: f32::from(b.size.height).round() as i32,
        };
        let (x, y) = place_near_cursor(
            logical_cursor.x,
            logical_cursor.y,
            width,
            height,
            work_area,
            EDGE_MARGIN,
            cursor_offset,
        );
        let bounds = Bounds::new(Point::new(px(x as f32), px(y as f32)), win_size);
        return (Some(display.id()), bounds);
    }

    (None, Bounds::centered(None, win_size, cx))
}

/// Compute an in-bounds top-left coordinate for a floating window anchored near the cursor.
pub fn place_near_cursor(
    cursor_x: i32,
    cursor_y: i32,
    panel_width: i32,
    panel_height: i32,
    work_area: ScreenRect,
    margin: i32,
    offset: i32,
) -> (i32, i32) {
    let max_x = (work_area.x + work_area.width - panel_width - margin).max(work_area.x + margin);
    let max_y = (work_area.y + work_area.height - panel_height - margin).max(work_area.y + margin);

    let preferred_x = if cursor_x + offset + panel_width <= work_area.x + work_area.width - margin {
        cursor_x + offset
    } else {
        cursor_x - offset - panel_width
    };

    let preferred_y = if cursor_y + offset + panel_height <= work_area.y + work_area.height - margin
    {
        cursor_y + offset
    } else {
        cursor_y - offset - panel_height
    };

    let x = preferred_x.clamp(work_area.x + margin, max_x);
    let y = preferred_y.clamp(work_area.y + margin, max_y);
    (x, y)
}

/// Compute an in-bounds top-left coordinate for a tray menu anchored directly below (top menu bar)
/// or directly above (bottom taskbar) the tray icon rectangle.
pub fn place_near_tray_anchor(
    anchor: ScreenRect,
    menu_width: i32,
    menu_height: i32,
    work_area: ScreenRect,
    margin: i32,
    gap: i32,
) -> (i32, i32) {
    let max_x = (work_area.x + work_area.width - menu_width - margin).max(work_area.x + margin);
    let max_y = (work_area.y + work_area.height - menu_height - margin).max(work_area.y + margin);

    let preferred_x = anchor.x + (anchor.width - menu_width) / 2;
    let anchor_center_y = anchor.y + anchor.height / 2;
    let display_mid_y = work_area.y + work_area.height / 2;

    let preferred_y = if anchor_center_y <= display_mid_y {
        anchor.y + anchor.height + gap
    } else {
        anchor.y - menu_height - gap
    };

    let x = preferred_x.clamp(work_area.x + margin, max_x);
    let y = preferred_y.clamp(work_area.y + margin, max_y);
    (x, y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamps_panel_within_right_bottom_edge() {
        let work = ScreenRect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        };
        let (x, y) = place_near_cursor(1900, 1060, PANEL_WIDTH, PANEL_HEIGHT, work, 16, 14);
        assert!(x >= 16 && x + PANEL_WIDTH <= 1904);
        assert!(y >= 16 && y + PANEL_HEIGHT <= 1064);
    }

    #[test]
    fn supports_negative_secondary_display_coordinates() {
        let work = ScreenRect {
            x: -1920,
            y: 0,
            width: 1920,
            height: 1080,
        };
        let (x, y) = place_near_cursor(-1910, 50, PANEL_WIDTH, PANEL_HEIGHT, work, 16, 14);
        assert!(x >= -1904 && x + PANEL_WIDTH <= -16);
        assert!(y >= 16 && y + PANEL_HEIGHT <= 1064);
    }

    #[test]
    fn anchors_tray_menu_below_macos_menu_bar_icon() {
        let work = ScreenRect {
            x: 0,
            y: 0,
            width: 1440,
            height: 900,
        };
        let anchor = ScreenRect {
            x: 1280,
            y: 0,
            width: 28,
            height: 24,
        };
        let (x, y) = place_near_tray_anchor(anchor, TRAY_MENU_WIDTH, TRAY_MENU_HEIGHT, work, 8, 6);
        assert_eq!(y, 30);
        assert!(x >= 8 && x + TRAY_MENU_WIDTH <= 1432);
    }

    #[test]
    fn anchors_tray_menu_above_windows_bottom_taskbar_icon() {
        let work = ScreenRect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        };
        let anchor = ScreenRect {
            x: 1760,
            y: 1040,
            width: 24,
            height: 40,
        };
        let (x, y) = place_near_tray_anchor(anchor, TRAY_MENU_WIDTH, TRAY_MENU_HEIGHT, work, 8, 6);
        assert_eq!(y, 1040 - TRAY_MENU_HEIGHT - 6);
        assert!(x >= 8 && x + TRAY_MENU_WIDTH <= 1912);
    }

    #[test]
    fn clamps_tray_menu_near_far_right_edge() {
        let work = ScreenRect {
            x: 0,
            y: 0,
            width: 1440,
            height: 900,
        };
        let anchor = ScreenRect {
            x: 1412,
            y: 0,
            width: 24,
            height: 24,
        };
        let (x, y) = place_near_tray_anchor(anchor, TRAY_MENU_WIDTH, TRAY_MENU_HEIGHT, work, 8, 6);
        assert_eq!(x, 1440 - TRAY_MENU_WIDTH - 8);
        assert_eq!(y, 30);
    }

    #[test]
    fn places_side_by_side_pair_centered_on_1440_display() {
        let work = ScreenRect {
            x: 0,
            y: 0,
            width: 1440,
            height: 900,
        };
        let (left, right) = place_side_by_side_pair(work).expect("1440px display should fit pair");
        assert_eq!(left.width, PANEL_WIDTH);
        assert_eq!(right.width, PANEL_WIDTH);
        assert_eq!(left.height, PANEL_HEIGHT);
        assert_eq!(right.height, PANEL_HEIGHT);
        assert_eq!(right.x - (left.x + left.width), SIDE_BY_SIDE_GAP);
        assert!(left.x >= EDGE_MARGIN);
        assert!(right.x + right.width <= work.width - EDGE_MARGIN);
        assert_eq!(left.y, right.y);
    }

    #[test]
    fn scales_side_by_side_width_down_on_1280_display_and_skips_too_narrow() {
        let work_1280 = ScreenRect {
            x: 0,
            y: 0,
            width: 1280,
            height: 720,
        };
        let (left, right) =
            place_side_by_side_pair(work_1280).expect("1280px display should fit scaled pair");
        assert!(left.width < PANEL_WIDTH && left.width >= MIN_SIDE_BY_SIDE_PANEL_WIDTH);
        assert_eq!(left.width, right.width);
        assert!(left.x >= EDGE_MARGIN);
        assert!(right.x + right.width <= work_1280.width - EDGE_MARGIN);

        let narrow = ScreenRect {
            x: 0,
            y: 0,
            width: 1024,
            height: 768,
        };
        assert!(place_side_by_side_pair(narrow).is_none());
    }
}
