//! A selection is local to one running application. No native handle enters a command.
use super::super::coordinates::PhysicalRect;
#[cfg(windows)]
use super::windows::source::selection::PinnedWindow;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum WindowPreset {
    Current,
    Maximized,
    Exact(u16, u16),
}

#[derive(Clone)]
pub(crate) struct WindowBinding {
    #[cfg(windows)]
    pub(super) identity: std::sync::Arc<PinnedWindow>,
    pub(super) token: [u8; 32],
    pub(super) preset: WindowPreset,
}

impl PartialEq for WindowBinding {
    fn eq(&self, other: &Self) -> bool {
        self.token == other.token && self.preset == other.preset
    }
}

impl Eq for WindowBinding {}

impl std::fmt::Debug for WindowBinding {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WindowBinding")
            .finish_non_exhaustive()
    }
}

impl WindowBinding {
    pub(crate) const fn key(&self) -> [u8; 32] {
        self.token
    }

    pub(crate) fn choose(&self, preset: WindowPreset) -> Option<Self> {
        let selection = Self {
            preset,
            ..self.clone()
        };
        Self::available(&selection).then_some(selection)
    }

    #[cfg(windows)]
    pub(crate) fn available(window: &Self) -> bool {
        window.identity.available(window.preset)
    }

    #[cfg(not(windows))]
    pub(crate) const fn available(_window: &Self) -> bool {
        false
    }
}

impl WindowPreset {
    pub(super) const fn supported(self, resizable: bool, maximizable: bool) -> bool {
        match self {
            Self::Current => true,
            Self::Maximized => maximizable,
            Self::Exact(w, h) => {
                resizable
                    && w > 0
                    && h > 0
                    && w <= 7680
                    && h <= 4320
                    && w.is_multiple_of(2)
                    && h.is_multiple_of(2)
            }
        }
    }

    pub(super) const fn matches(self, bounds: PhysicalRect, maximized: bool) -> bool {
        match self {
            Self::Current => true,
            Self::Maximized => maximized,
            Self::Exact(w, h) => w as u32 == bounds.width && h as u32 == bounds.height,
        }
    }
}

pub(super) fn display_label(title: &str) -> Option<String> {
    let text: String = title
        .chars()
        .filter(|ch| !ch.is_control() && (ch.is_ascii() || ch.escape_debug().count() == 1))
        .take(128)
        .collect();
    let label = text.trim();
    (!label.is_empty()).then(|| label.to_owned())
}

/// DWM excludes the hidden resize borders. User32 placement includes them.
pub(super) fn placement_for_frame(
    outer: PhysicalRect,
    visible: PhysicalRect,
    monitor: PhysicalRect,
    width: u16,
    height: u16,
) -> Option<PhysicalRect> {
    if !outer.contains_rect(visible) {
        return None;
    }
    let target = fit_frame(visible, monitor, width, height)?;
    let placement = PhysicalRect::new(
        target.x.checked_sub(visible.x.checked_sub(outer.x)?)?,
        target.y.checked_sub(visible.y.checked_sub(outer.y)?)?,
        target.width.checked_add(outer.width - visible.width)?,
        target.height.checked_add(outer.height - visible.height)?,
    )
    .ok()?;
    placement.right_exclusive().ok()?;
    placement.bottom_exclusive().ok()?;
    Some(placement)
}

pub(super) fn video_frame(visible: PhysicalRect) -> Option<PhysicalRect> {
    PhysicalRect::new(
        visible.x,
        visible.y,
        visible.width.checked_next_multiple_of(2)?,
        visible.height.checked_next_multiple_of(2)?,
    )
    .ok()
}

/// WGC can report the visible image or the entire window. Reject intermediate sizes.
pub(super) fn content_region(
    outer: PhysicalRect,
    visible: PhysicalRect,
    content: (u32, u32),
) -> Option<PhysicalRect> {
    if !outer.contains_rect(visible) {
        return None;
    }
    let (x, y) = if content == (visible.width, visible.height) {
        (0, 0)
    } else if content == (outer.width, outer.height) {
        (
            visible.x.checked_sub(outer.x)?,
            visible.y.checked_sub(outer.y)?,
        )
    } else {
        return None;
    };
    PhysicalRect::new(x, y, visible.width, visible.height).ok()
}

/// Copy only the defined image. Repeat the last pixel or row for odd H.264 dimensions.
pub(super) fn packed_window<'a>(
    texture: (u32, u32),
    pitch: u32,
    region: PhysicalRect,
    mut row: impl FnMut(std::ops::Range<usize>) -> Option<&'a [u8]>,
) -> Option<Vec<u8>> {
    let surface = PhysicalRect::new(0, 0, texture.0, texture.1).ok()?;
    if !surface.contains_rect(region) || pitch < texture.0.checked_mul(4)? {
        return None;
    }
    let frame = video_frame(region)?;
    let capacity = usize::try_from(frame.width.checked_mul(frame.height)?.checked_mul(4)?).ok()?;
    let mut result = Vec::with_capacity(capacity);
    let left = u32::try_from(region.x).ok()?.checked_mul(4)?;
    let top = u32::try_from(region.y).ok()?;
    let width = region.width.checked_mul(4)?;
    for y in 0..frame.height {
        let line = top.checked_add(y.min(region.height - 1))?;
        let first = line.checked_mul(pitch)?.checked_add(left)?;
        let bytes =
            row(usize::try_from(first).ok()?..usize::try_from(first.checked_add(width)?).ok()?)?;
        if bytes.len() != usize::try_from(width).ok()? {
            return None;
        }
        result.extend_from_slice(bytes);
        if frame.width != region.width {
            result.extend_from_slice(bytes.last_chunk::<4>()?);
        }
    }
    Some(result)
}

/// Keep an already usable position. A full-size capture can extend under the taskbar.
pub(super) fn fit_frame(
    original: PhysicalRect,
    monitor: PhysicalRect,
    width: u16,
    height: u16,
) -> Option<PhysicalRect> {
    let x = monitor
        .right_exclusive()
        .ok()?
        .checked_sub(i32::from(width))?;
    let y = monitor
        .bottom_exclusive()
        .ok()?
        .checked_sub(i32::from(height))?;
    if x < monitor.x || y < monitor.y {
        return None;
    }
    PhysicalRect::new(
        original.x.clamp(monitor.x, x),
        original.y.clamp(monitor.y, y),
        width.into(),
        height.into(),
    )
    .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_window_keeps_the_selected_monitor() -> Result<(), &'static str> {
        let left = PhysicalRect::new(-1920, -50, 1920, 1080).map_err(|_| "monitor")?;
        let original = PhysicalRect::new(-1800, 30, 800, 600).map_err(|_| "bounds")?;
        assert_eq!(fit_frame(original, left, 1920, 1080), Some(left));
        let hd = fit_frame(original, left, 1280, 720).ok_or("HD")?;
        assert_eq!((hd.x, hd.y), (original.x, original.y));
        assert!(fit_frame(original, left, 1922, 1080).is_none());
        assert!(WindowPreset::Exact(1920, 1080).matches(left, false));
        assert!(!WindowPreset::Exact(1920, 1080).matches(hd, true));
        assert!(WindowPreset::Current.matches(hd, false));
        assert!(!WindowPreset::Maximized.matches(left, false));
        assert!(WindowPreset::Maximized.matches(hd, true));
        Ok(())
    }

    #[test]
    fn visible_window_uses_measured_borders_and_only_known_frame_sizes() -> Result<(), &'static str>
    {
        let monitor = PhysicalRect::new(-1920, 0, 1920, 1080).map_err(|_| "monitor")?;
        let outer = PhysicalRect::new(-1510, 80, 800, 600).map_err(|_| "window")?;
        let visible = PhysicalRect::new(-1503, 80, 786, 593).map_err(|_| "visible")?;
        let placed = placement_for_frame(outer, visible, monitor, 1920, 1080).ok_or("placement")?;
        assert_eq!(
            (placed.x, placed.y, placed.width, placed.height),
            (-1927, 0, 1934, 1087)
        );
        assert!(placement_for_frame(visible, outer, monitor, 800, 600).is_none());
        assert!(placement_for_frame(outer, visible, monitor, 1922, 1080).is_none());
        assert_eq!(
            content_region(placed, monitor, (1920, 1080))
                .ok_or("visible")?
                .x,
            0
        );
        assert_eq!(
            content_region(placed, monitor, (1934, 1087))
                .ok_or("full")?
                .x,
            7
        );
        assert!(content_region(placed, monitor, (1920, 1079)).is_none());
        assert_eq!(video_frame(monitor), Some(monitor));
        Ok(())
    }

    #[test]
    fn odd_dimensions_repeat_only_visible_pixels_and_skip_pitch_padding() -> Result<(), &'static str>
    {
        let region = PhysicalRect::new(1, 1, 3, 1).map_err(|_| "region")?;
        let mut bytes = [0xee; 48];
        bytes[28..40].copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
        let output = packed_window((5, 2), 24, region, |range| bytes.get(range)).ok_or("output")?;
        assert_eq!(
            output,
            [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 9, 10, 11, 12].repeat(2)
        );
        assert!(packed_window((3, 2), 24, region, |_| None).is_none());
        assert!(packed_window((5, 2), 16, region, |_| None).is_none());
        assert!(packed_window((5, 2), 24, region, |range| bytes[..39].get(range)).is_none());
        Ok(())
    }

    #[test]
    fn an_explicit_resize_requires_support_and_an_exact_even_frame() {
        assert!(WindowPreset::Current.supported(false, false));
        assert!(!WindowPreset::Maximized.supported(true, false));
        assert!(!WindowPreset::Exact(1280, 720).supported(false, true));
        assert!(WindowPreset::Exact(1280, 720).supported(true, false));
        for (w, h) in [(0, 2), (1280, 0), (101, 100), (7682, 4320), (7680, 4322)] {
            assert!(!WindowPreset::Exact(w, h).supported(true, true));
        }
    }
    #[test]
    fn labels_strip_hidden_direction_changes_and_do_not_supply_identity() {
        assert_eq!(
            display_label(" \u{202e}Документ\n 1 "),
            Some("Документ 1".into())
        );
        assert!(display_label("\t\u{2069}").is_none());
        assert_eq!(
            display_label(&"x".repeat(300)).as_deref().map(str::len),
            Some(128)
        );
    }
}
