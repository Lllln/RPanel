use std::time::{Duration, Instant};

use crate::ScreenPoint;

/// Screen edge where the file shelf drawer docks and listens for edge-drag triggers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ShelfEdge {
    #[default]
    Right,
    Left,
}

impl ShelfEdge {
    pub const fn to_u8(self) -> u8 {
        match self {
            Self::Right => 0,
            Self::Left => 1,
        }
    }

    pub const fn from_u8(value: u8) -> Self {
        match value {
            1 => Self::Left,
            _ => Self::Right,
        }
    }
}

/// Platform global rectangle describing a monitor's usable work area.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonitorRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl MonitorRect {
    pub const fn right(self) -> i32 {
        self.x + self.width
    }

    pub const fn bottom(self) -> i32 {
        self.y + self.height
    }
}

/// Configuration for the edge-drag shelf trigger state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EdgeDragConfig {
    /// Width of the trigger strip along the screen edge in pixels.
    pub edge_strip_px: i32,
    /// Minimum drag distance from initial left-mouse-down before edge trigger can fire.
    pub min_drag_distance_px: i32,
    /// Top margin excluded from the trigger strip (avoids menu bar / window close corners).
    pub top_margin_px: i32,
    /// Bottom margin excluded from the trigger strip (avoids taskbar show-desktop / hot corners).
    pub bottom_margin_px: i32,
    /// Dwell time pointer must stay inside the edge strip before popping up the shelf.
    pub dwell_duration: Duration,
}

impl Default for EdgeDragConfig {
    fn default() -> Self {
        Self {
            edge_strip_px: 14,
            min_drag_distance_px: 36,
            top_margin_px: 64,
            bottom_margin_px: 56,
            dwell_duration: Duration::from_millis(140),
        }
    }
}

/// Outcome returned by [`EdgeDragDetector`] transitions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EdgeDragAction {
    None,
    ArmDwell {
        generation: u64,
        deadline: Instant,
    },
    CancelDwell,
    TriggerShelf {
        position: ScreenPoint,
        edge: ShelfEdge,
    },
    DragEndedAfterTrigger {
        position: ScreenPoint,
    },
}

/// Pure, platform-agnostic state machine detecting when a user drags a file toward the screen
/// edge and briefly dwells there.
#[derive(Debug)]
pub struct EdgeDragDetector {
    config: EdgeDragConfig,
    down_at: Option<ScreenPoint>,
    dwell_since: Option<(u64, Instant, ScreenPoint, ShelfEdge)>,
    triggered_in_drag: bool,
    next_generation: u64,
}

impl EdgeDragDetector {
    pub fn new(config: EdgeDragConfig) -> Self {
        Self {
            config,
            down_at: None,
            dwell_since: None,
            triggered_in_drag: false,
            next_generation: 0,
        }
    }

    pub fn on_left_down(&mut self, pos: ScreenPoint) {
        self.down_at = Some(pos);
        self.dwell_since = None;
        self.triggered_in_drag = false;
    }

    pub fn on_left_move(
        &mut self,
        pos: ScreenPoint,
        work_area: MonitorRect,
        edge: ShelfEdge,
        now: Instant,
    ) -> EdgeDragAction {
        let Some(down_at) = self.down_at else {
            return EdgeDragAction::None;
        };
        if self.triggered_in_drag {
            return EdgeDragAction::None;
        }

        let min_dist_sq =
            i64::from(self.config.min_drag_distance_px) * i64::from(self.config.min_drag_distance_px);
        if down_at.distance_squared(pos) < min_dist_sq {
            return self.clear_dwell();
        }

        if !self.is_in_edge_strip(pos, work_area, edge) {
            return self.clear_dwell();
        }

        match self.dwell_since {
            Some((_, entered_at, _, active_edge)) if active_edge == edge => {
                if now.saturating_duration_since(entered_at) >= self.config.dwell_duration {
                    self.dwell_since = None;
                    self.triggered_in_drag = true;
                    EdgeDragAction::TriggerShelf {
                        position: pos,
                        edge,
                    }
                } else {
                    self.dwell_since = Some((self.next_generation, entered_at, pos, edge));
                    EdgeDragAction::None
                }
            }
            _ => {
                self.next_generation = self.next_generation.wrapping_add(1);
                let generation = self.next_generation;
                self.dwell_since = Some((generation, now, pos, edge));
                EdgeDragAction::ArmDwell {
                    generation,
                    deadline: now + self.config.dwell_duration,
                }
            }
        }
    }

    pub fn on_dwell_timer(&mut self, expected_generation: u64, now: Instant) -> EdgeDragAction {
        if self.triggered_in_drag {
            return EdgeDragAction::None;
        }
        let Some((generation, entered_at, pos, edge)) = self.dwell_since else {
            return EdgeDragAction::None;
        };
        if generation != expected_generation {
            return EdgeDragAction::None;
        }
        if now.saturating_duration_since(entered_at) >= self.config.dwell_duration {
            self.dwell_since = None;
            self.triggered_in_drag = true;
            EdgeDragAction::TriggerShelf {
                position: pos,
                edge,
            }
        } else {
            EdgeDragAction::None
        }
    }

    pub fn on_left_up(&mut self, pos: ScreenPoint) -> EdgeDragAction {
        let was_triggered = self.triggered_in_drag;
        let had_dwell = self.dwell_since.is_some();
        self.down_at = None;
        self.dwell_since = None;
        self.triggered_in_drag = false;

        if was_triggered {
            EdgeDragAction::DragEndedAfterTrigger { position: pos }
        } else if had_dwell {
            EdgeDragAction::CancelDwell
        } else {
            EdgeDragAction::None
        }
    }

    fn clear_dwell(&mut self) -> EdgeDragAction {
        if self.dwell_since.take().is_some() {
            EdgeDragAction::CancelDwell
        } else {
            EdgeDragAction::None
        }
    }

    fn is_in_edge_strip(&self, pos: ScreenPoint, work_area: MonitorRect, edge: ShelfEdge) -> bool {
        if work_area.width <= 0 || work_area.height <= 0 {
            return false;
        }
        let min_y = work_area.y + self.config.top_margin_px.min(work_area.height / 3);
        let max_y = work_area.bottom() - self.config.bottom_margin_px.min(work_area.height / 3);
        if pos.y < min_y || pos.y > max_y {
            return false;
        }

        match edge {
            ShelfEdge::Right => {
                pos.x >= work_area.right() - self.config.edge_strip_px && pos.x <= work_area.right()
            }
            ShelfEdge::Left => {
                pos.x >= work_area.x && pos.x <= work_area.x + self.config.edge_strip_px
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MONITOR: MonitorRect = MonitorRect {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    };

    #[test]
    fn triggers_after_dragging_to_right_edge_and_dwelling() {
        let mut detector = EdgeDragDetector::new(EdgeDragConfig::default());
        let t0 = Instant::now();
        detector.on_left_down(ScreenPoint::new(800, 500));

        let arm = detector.on_left_move(
            ScreenPoint::new(1914, 700),
            MONITOR,
            ShelfEdge::Right,
            t0 + Duration::from_millis(20),
        );
        let generation = match arm {
            EdgeDragAction::ArmDwell { generation, .. } => generation,
            other => panic!("expected ArmDwell, got {other:?}"),
        };

        let triggered = detector.on_dwell_timer(generation, t0 + Duration::from_millis(180));
        assert_eq!(
            triggered,
            EdgeDragAction::TriggerShelf {
                position: ScreenPoint::new(1914, 700),
                edge: ShelfEdge::Right,
            }
        );

        let ended = detector.on_left_up(ScreenPoint::new(1800, 700));
        assert_eq!(
            ended,
            EdgeDragAction::DragEndedAfterTrigger {
                position: ScreenPoint::new(1800, 700),
            }
        );
    }

    #[test]
    fn ignores_short_clicks_near_edge_and_bottom_corner() {
        let mut detector = EdgeDragDetector::new(EdgeDragConfig::default());
        let t0 = Instant::now();

        // Click already near edge without meaningful drag distance
        detector.on_left_down(ScreenPoint::new(1910, 600));
        assert_eq!(
            detector.on_left_move(
                ScreenPoint::new(1918, 605),
                MONITOR,
                ShelfEdge::Right,
                t0 + Duration::from_millis(10),
            ),
            EdgeDragAction::None
        );

        // Drag into excluded bottom-right show-desktop / hot corner margin
        detector.on_left_down(ScreenPoint::new(800, 500));
        assert_eq!(
            detector.on_left_move(
                ScreenPoint::new(1918, 1065),
                MONITOR,
                ShelfEdge::Right,
                t0 + Duration::from_millis(20),
            ),
            EdgeDragAction::None
        );
    }

    #[test]
    fn cancels_dwell_if_pointer_leaves_edge_before_threshold() {
        let mut detector = EdgeDragDetector::new(EdgeDragConfig::default());
        let t0 = Instant::now();
        detector.on_left_down(ScreenPoint::new(500, 500));

        let arm = detector.on_left_move(
            ScreenPoint::new(1915, 600),
            MONITOR,
            ShelfEdge::Right,
            t0 + Duration::from_millis(10),
        );
        let generation = match arm {
            EdgeDragAction::ArmDwell { generation, .. } => generation,
            other => panic!("expected ArmDwell, got {other:?}"),
        };

        assert_eq!(
            detector.on_left_move(
                ScreenPoint::new(1700, 600),
                MONITOR,
                ShelfEdge::Right,
                t0 + Duration::from_millis(60),
            ),
            EdgeDragAction::CancelDwell
        );

        assert_eq!(
            detector.on_dwell_timer(generation, t0 + Duration::from_millis(300)),
            EdgeDragAction::None
        );
    }

    #[test]
    fn supports_left_edge_dock_mode() {
        let mut detector = EdgeDragDetector::new(EdgeDragConfig::default());
        let t0 = Instant::now();
        detector.on_left_down(ScreenPoint::new(500, 500));

        let arm = detector.on_left_move(
            ScreenPoint::new(4, 520),
            MONITOR,
            ShelfEdge::Left,
            t0 + Duration::from_millis(15),
        );
        assert!(matches!(arm, EdgeDragAction::ArmDwell { .. }));
    }
}
