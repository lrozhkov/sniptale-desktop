//! Bounded presentation geometry. Toolbar coordinates stay independent of overlay space.

use super::model::DesktopError;
use serde::{Deserialize, Serialize};

const MARGIN: f64 = 12.0;
const MAX_OVERLAY_HEIGHT: f64 = 496.0;
const OVERLAY_ROOM: f64 = MAX_OVERLAY_HEIGHT + MARGIN;

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct PanelFrameRequest {
    pub(crate) first: bool,
    pub(crate) pixel_ratio: f64,
    pub(crate) width: f64,
    pub(crate) height: f64,
    pub(crate) feedback_height: f64,
    pub(crate) feedback_above: bool,
    pub(crate) overlay_height: f64,
    pub(crate) modal: bool,
    pub(crate) left: f64,
    pub(crate) top: f64,
}

/// Pointer offset within the toolbar, in the same logical units as the frame.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PanelGrip {
    x: f64,
    y: f64,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct FrameBounds {
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) width: f64,
    pub(crate) height: f64,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PanelInsets {
    pub(crate) left: f64,
    pub(crate) top: f64,
    pub(crate) above_room: f64,
    pub(crate) below_room: f64,
    pub(crate) feedback_above: bool,
    pub(crate) overlay_above: bool,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct PanelPlacement {
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) width: f64,
    pub(crate) height: f64,
    pub(crate) clip_top: f64,
    pub(crate) clip_bottom: f64,
    pub(crate) insets: PanelInsets,
}

impl PanelFrameRequest {
    pub(crate) fn drag_origin(
        self,
        grip: PanelGrip,
        cursor: (f64, f64),
    ) -> Result<(f64, f64), DesktopError> {
        self.validate()?;
        if self.first
            || self.modal
            || !(0.0..=self.width).contains(&grip.x)
            || !(0.0..=self.height).contains(&grip.y)
            || !cursor.0.is_finite()
            || !cursor.1.is_finite()
        {
            return Err(DesktopError::InvalidLayout);
        }
        Ok((
            cursor.0 - (self.left + grip.x) * self.pixel_ratio,
            cursor.1 - (self.top + grip.y) * self.pixel_ratio,
        ))
    }

    pub(crate) fn initial_origin(self, position: (f64, f64), size: (f64, f64)) -> (f64, f64) {
        let scale = self.pixel_ratio;
        if !self.first {
            return position;
        }
        (
            position.0 + (size.0 - self.width * scale) / 2.0 - self.left * scale,
            position.1 + (size.1 - self.height * scale) / 2.0 - self.top * scale,
        )
    }

    pub(crate) fn validate(self) -> Result<(), DesktopError> {
        let bounded =
            |value: f64, min: f64, max: f64| value.is_finite() && (min..=max).contains(&value);
        if !bounded(self.pixel_ratio, 0.5, 8.0)
            || !bounded(self.width, 1.0, 1024.0)
            || !bounded(self.height, 1.0, 256.0)
            || !bounded(self.feedback_height, 0.0, 240.0)
            || !bounded(self.overlay_height, 0.0, MAX_OVERLAY_HEIGHT)
            || !bounded(self.left, 0.0, 768.0)
            || !bounded(self.top, 0.0, 1040.0)
        {
            return Err(DesktopError::InvalidLayout);
        }
        Ok(())
    }

    pub(crate) fn place(
        self,
        origin: (f64, f64),
        work: FrameBounds,
    ) -> Result<PanelPlacement, DesktopError> {
        self.validate()?;
        let scale = self.pixel_ratio;
        if ![origin.0, origin.1, work.x, work.y]
            .iter()
            .all(|value| value.is_finite() && value.abs() <= 10_000_000.0)
            || !work.width.is_finite()
            || !work.height.is_finite()
            || !(64.0..=65536.0).contains(&work.width)
            || !(64.0..=65536.0).contains(&work.height)
        {
            return Err(DesktopError::InvalidLayout);
        }
        let available_width = work.width / scale - 2.0 * MARGIN;
        let available_height = work.height / scale - 2.0 * MARGIN;
        if available_width < 40.0 || available_height < 40.0 {
            return Err(DesktopError::InvalidLayout);
        }
        let bar_width = self.width.min(available_width);
        let bar_height = self.height.min(available_height);
        let anchor_x = (origin.0 + self.left * scale).clamp(
            work.x + MARGIN * scale,
            work.x + work.width - (bar_width + MARGIN) * scale,
        );
        // Snap inward at both edges. At fractional scale a half-pixel bound
        // must not change the local clip by one row during a reversal.
        let min_y = (work.y + MARGIN * scale).ceil();
        let max_y = (work.y + work.height - (bar_height + MARGIN) * scale).floor();
        let anchor_y = (origin.1 + self.top * scale)
            .round()
            .clamp(min_y, max_y.max(min_y));
        let above = ((anchor_y - work.y) / scale - MARGIN).max(0.0);
        let below = ((work.y + work.height - anchor_y) / scale - bar_height - MARGIN).max(0.0);
        let feedback = if self.feedback_height > 0.0 {
            self.feedback_height + MARGIN
        } else {
            0.0
        };
        // Move the notice a toolbar height before the edge. Leave another row of
        // clearance on the return trip so small pointer movements cannot flip it back.
        let clearance = if self.feedback_above { 2.0 } else { 1.0 } * bar_height;
        let feedback_above = feedback > 0.0 && below < feedback + clearance && above > below;
        let mut reserve_above = if feedback_above {
            feedback.min(above)
        } else {
            0.0
        };
        let mut reserve_below = if feedback_above {
            0.0
        } else {
            feedback.min(below)
        };
        let overlay_above = above > below;
        if self.overlay_height > 0.0 || self.modal {
            let space = if self.modal {
                OVERLAY_ROOM
            } else {
                self.overlay_height + MARGIN
            };
            // Use the same side when the user expands or collapses the profile.
            if overlay_above {
                reserve_above = reserve_above.max(space.min(above));
            } else {
                reserve_below = reserve_below.max(space.min(below));
            }
        }
        let content_width = if self.modal {
            bar_width.max(440.0_f64.min(available_width))
        } else {
            bar_width
        };
        let width = ((content_width + 2.0 * MARGIN) * scale)
            .ceil()
            .min(work.width);
        // Move the HWND with its existing pixels. Never slide the clip across a
        // stationary WebView while waiting for a later HTML layout or paint.
        // Only the region is visible or interactive. Bound it to the work area.
        let room = OVERLAY_ROOM.min(available_height - bar_height);
        let top = ((MARGIN + room) * scale).ceil();
        let height = 2.0 * top + (bar_height * scale).ceil();
        let x = (anchor_x - (MARGIN + (content_width - bar_width) / 2.0) * scale)
            .round()
            .clamp(work.x, work.x + work.width - width);
        let y = anchor_y - top;
        Ok(PanelPlacement {
            x,
            y,
            width,
            height,
            clip_top: (top - (MARGIN + reserve_above) * scale)
                .floor()
                .max(0.0)
                .max(work.y - y),
            clip_bottom: (top + (bar_height + MARGIN + reserve_below) * scale)
                .ceil()
                .min(height)
                .min(work.y + work.height - y),
            insets: PanelInsets {
                left: (anchor_x - x) / scale,
                top: top / scale,
                above_room: (above + MARGIN).min(MARGIN + OVERLAY_ROOM),
                below_room: (below + MARGIN).min(MARGIN + OVERLAY_ROOM),
                feedback_above,
                overlay_above,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn request() -> PanelFrameRequest {
        PanelFrameRequest {
            first: false,
            pixel_ratio: 1.0,
            width: 500.0,
            height: 50.0,
            feedback_height: 0.0,
            feedback_above: false,
            overlay_height: 0.0,
            modal: false,
            left: 12.0,
            top: 12.0,
        }
    }
    fn work() -> FrameBounds {
        FrameBounds {
            x: 0.0,
            y: 0.0,
            width: 1920.0,
            height: 1040.0,
        }
    }
    fn anchor(plan: PanelPlacement, scale: f64) -> (f64, f64) {
        (
            plan.x + plan.insets.left * scale,
            plan.y + plan.insets.top * scale,
        )
    }

    fn assert_visible(plan: PanelPlacement, work: FrameBounds) {
        assert!(plan.clip_top >= 0.0 && plan.clip_bottom <= plan.height);
        assert!(plan.y + plan.clip_top >= work.y);
        assert!(plan.y + plan.clip_bottom <= work.y + work.height);
        assert!(plan.x >= work.x && plan.x + plan.width <= work.x + work.width);
    }

    #[test]
    fn rapid_reversals_move_the_window_without_reframing_the_toolbar() -> Result<(), DesktopError> {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let mut frame = request();
            frame.pixel_ratio = scale;
            let origin = frame.place((100.0, 510.0), work())?;
            let grip = PanelGrip { x: 16.0, y: 22.0 };
            for y in [10.0, 1040.0, 360.0, 1020.0, 0.0, 519.0] {
                let plan = frame.place(frame.drag_origin(grip, (740.0, y))?, work())?;
                assert_visible(plan, work());
                assert_pair(
                    (plan.clip_top, plan.clip_bottom),
                    (origin.clip_top, origin.clip_bottom),
                );
                assert_pair(
                    (plan.insets.left, plan.insets.top),
                    (origin.insets.left, origin.insets.top),
                );
                frame.top = plan.insets.top;
                frame.left = plan.insets.left;
            }
        }
        Ok(())
    }
    fn assert_number(actual: f64, expected: f64) {
        // This permits arithmetic roundoff only, not a screen-position tolerance.
        let roundoff = f64::EPSILON * expected.abs().max(1.0) * 8.0;
        assert!(
            (actual - expected).abs() <= roundoff,
            "{actual} != {expected}"
        );
    }
    fn assert_pair(actual: (f64, f64), expected: (f64, f64)) {
        assert_number(actual.0, expected.0);
        assert_number(actual.1, expected.1);
    }
    #[test]
    fn first_frame_centers_the_actual_toolbar_inside_the_initial_window() -> Result<(), DesktopError>
    {
        let mut request = request();
        request.first = true;
        let origin = request.initial_origin((100.0, 200.0), (760.0, 160.0));
        let plan = request.place(origin, work())?;
        let anchor = anchor(plan, 1.0);
        assert_pair(
            (
                anchor.0 + request.width / 2.0,
                anchor.1 + request.height / 2.0,
            ),
            (480.0, 280.0),
        );
        Ok(())
    }
    #[test]
    fn closed_frame_has_no_unused_popup_space() -> Result<(), DesktopError> {
        let plan = request().place((200.0, 300.0), work())?;
        assert_pair(
            (plan.width, plan.clip_bottom - plan.clip_top),
            (524.0, 74.0),
        );
        assert_pair(anchor(plan, 1.0), (212.0, 312.0));
        Ok(())
    }
    #[test]
    fn drag_keeps_the_grip_and_notice_on_screen_at_each_edge() -> Result<(), DesktopError> {
        let work = FrameBounds {
            x: -1920.0,
            y: -120.0,
            width: 1920.0,
            height: 1020.0,
        };
        let mut frame = request();
        frame.pixel_ratio = 1.5;
        frame.feedback_height = 32.0;
        let grip = PanelGrip { x: 20.0, y: 25.0 };
        for (cursor, above) in [
            ((-1100.0, 400.0), false),
            ((-1.0, 925.0), true),
            ((-1919.0, 899.0), true),
            ((-1919.0, -119.0), false),
            ((-1.0, -119.0), false),
            ((-1100.0, 400.0), false),
        ] {
            let origin = frame.drag_origin(grip, cursor)?;
            let plan = frame.place(origin, work)?;
            assert_visible(plan, work);
            assert_eq!(plan.insets.feedback_above, above);
            let (x, y) = anchor(plan, frame.pixel_ratio);
            assert_pair(
                (x, y),
                (
                    (cursor.0 - 30.0).clamp(-1902.0, -768.0),
                    // Snap the native origin to physical pixels once per move.
                    (cursor.1 - 37.5).round().clamp(-102.0, 807.0),
                ),
            );
            frame.left = plan.insets.left;
            frame.top = plan.insets.top;
            frame.feedback_above = plan.insets.feedback_above;
        }
        Ok(())
    }

    #[test]
    fn notice_changes_side_early_without_oscillating_or_moving_the_grip() -> Result<(), DesktopError>
    {
        let mut frame = request();
        frame.feedback_height = 32.0;
        let grip = PanelGrip { x: 15.0, y: 20.0 };
        for (room, above) in [(100.0, false), (90.0, true), (100.0, true), (150.0, false)] {
            let cursor = (240.0, work().height - MARGIN - frame.height - room + grip.y);
            let plan = frame.place(frame.drag_origin(grip, cursor)?, work())?;
            assert_eq!(plan.insets.feedback_above, above);
            assert_pair(anchor(plan, 1.0), (cursor.0 - grip.x, cursor.1 - grip.y));
            frame.top = plan.insets.top;
            frame.feedback_above = plan.insets.feedback_above;
        }
        Ok(())
    }

    #[test]
    fn drag_rejects_bad_offsets_and_non_interactive_frames() {
        let mut frame = request();
        let cursor = (1.0, 200.0);
        let grip = PanelGrip { x: 10.0, y: 20.0 };
        for value in [f64::NAN, f64::INFINITY, -1.0, 501.0] {
            assert!(
                frame
                    .drag_origin(PanelGrip { x: value, ..grip }, cursor)
                    .is_err()
            );
            assert!(
                frame
                    .drag_origin(PanelGrip { y: value, ..grip }, cursor)
                    .is_err()
            );
        }
        assert!(frame.drag_origin(grip, (f64::NAN, 1.0)).is_err());
        frame.modal = true;
        assert!(frame.drag_origin(grip, cursor).is_err());
        frame.modal = false;
        frame.first = true;
        assert!(frame.drag_origin(grip, cursor).is_err());
    }

    #[test]
    fn grip_accepts_only_pointer_offsets() {
        use serde::de::value::{Error, MapDeserializer};

        let decode = |fields: &[(&str, f64)]| {
            PanelGrip::deserialize(MapDeserializer::<_, Error>::new(fields.iter().copied()))
        };
        assert!(decode(&[("x", 0.0), ("y", 1.0)]).is_ok());
        assert!(decode(&[("x", 0.0), ("y", 1.0), ("window", 2.0)]).is_err());
    }

    #[test]
    fn menu_reserves_only_its_height_and_keeps_its_side() -> Result<(), DesktopError> {
        let mut frame = request();
        for invalid in [f64::NAN, -1.0, MAX_OVERLAY_HEIGHT + 1.0] {
            frame.overlay_height = invalid;
            assert!(frame.validate().is_err());
        }
        frame.overlay_height = 100.0;
        let small = frame.place((100.0, 620.0), work())?;
        assert_number(
            small.clip_bottom - small.clip_top,
            frame.height + 3.0 * MARGIN + 100.0,
        );
        assert!(small.insets.overlay_above);
        frame.top = small.insets.top;
        frame.overlay_height = 420.0;
        let expanded = frame.place((small.x, small.y), work())?;
        assert_pair(anchor(small, 1.0), anchor(expanded, 1.0));
        assert_number(small.clip_top - expanded.clip_top, 320.0);
        assert_pair((small.y, small.height), (expanded.y, expanded.height));
        Ok(())
    }

    #[test]
    fn native_frame_stays_fixed_with_only_the_visible_rows_exposed() -> Result<(), DesktopError> {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            for y in [0.0, 175.0, 490.0, 804.0, 1039.0] {
                let mut frame = request();
                frame.pixel_ratio = scale;
                let original = frame.place((40.0, y), work())?;
                frame.top = original.insets.top;
                frame.left = original.insets.left;
                for menu in [110.0, 0.0, 249.0, 496.0, 249.0, 0.0] {
                    frame.overlay_height = menu;
                    let plan = frame.place((original.x, original.y), work())?;
                    assert_pair((plan.x, plan.y), (original.x, original.y));
                    assert_pair((plan.width, plan.height), (original.width, original.height));
                    assert_pair(anchor(original, scale), anchor(plan, scale));
                    assert_eq!(plan.insets.overlay_above, original.insets.overlay_above);
                    assert!(plan.clip_top >= 0.0 && plan.clip_bottom <= plan.height);
                    assert!(plan.clip_top <= original.clip_top);
                    assert!(plan.clip_bottom >= original.clip_bottom);
                    if menu == 0.0 {
                        assert_number(plan.clip_top, original.clip_top);
                        assert_number(plan.clip_bottom, original.clip_bottom);
                    }
                }
            }
        }
        Ok(())
    }

    #[test]
    fn overlays_and_feedback_preserve_anchor_at_both_vertical_edges() -> Result<(), DesktopError> {
        for y in [0.0, 970.0] {
            let mut request = request();
            let closed = request.place((100.0, y), work())?;
            request.overlay_height = 220.0;
            request.feedback_height = 48.0;
            let open = request.place((100.0, y), work())?;
            assert_pair(anchor(open, 1.0), anchor(closed, 1.0));
            assert_visible(open, work());
            assert_eq!(open.insets.feedback_above, y > 0.0);
            request.overlay_height = 0.0;
            request.feedback_height = 0.0;
            request.left = open.insets.left;
            request.top = open.insets.top;
            let restored = request.place((open.x, open.y), work())?;
            assert_pair(anchor(restored, 1.0), anchor(closed, 1.0));
            assert_number(restored.clip_bottom - restored.clip_top, 74.0);
            assert_pair((closed.y, closed.height), (open.y, open.height));
            assert_pair((open.y, open.height), (restored.y, restored.height));
        }
        Ok(())
    }
    #[test]
    fn negative_monitors_scaling_and_modal_width_keep_content_inside_work_area()
    -> Result<(), DesktopError> {
        let work = FrameBounds {
            x: -1920.0,
            y: -120.0,
            width: 1920.0,
            height: 1080.0,
        };
        let mut request = request();
        request.width = 300.0;
        request.pixel_ratio = 1.5;
        let closed = request.place((-1800.0, 100.0), work)?;
        request.modal = true;
        let modal = request.place((-1800.0, 100.0), work)?;
        assert_pair(anchor(modal, 1.5), anchor(closed, 1.5));
        assert_visible(modal, work);
        assert_number(modal.width, 696.0);
        Ok(())
    }
    #[test]
    fn invalid_geometry_is_rejected_before_window_operations() {
        for value in [f64::NAN, f64::INFINITY, -1.0, 2048.0] {
            let mut request = request();
            request.width = value;
            assert!(request.place((0.0, 0.0), work()).is_err());
        }
        assert!(
            PanelFrameRequest {
                pixel_ratio: 0.0,
                ..request()
            }
            .place((0.0, 0.0), work())
            .is_err()
        );
        assert!(request().place((f64::NAN, 0.0), work()).is_err());
    }
}
