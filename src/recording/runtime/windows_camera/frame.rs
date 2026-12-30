//! Validate every row before copying a locked, possibly bottom-up, RGB32 sample.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Layout {
    start: usize,
    step: usize,
    backwards: bool,
    rows: usize,
    width_bytes: usize,
}

impl Layout {
    pub(super) fn checked(
        width: u32,
        height: u32,
        first: usize,
        pitch: i32,
        accessible: usize,
    ) -> Option<Self> {
        if width == 0 || height == 0 || width > 7680 || height > 4320 {
            return None;
        }
        let width_bytes = usize::try_from(width).ok()?.checked_mul(4)?;
        let rows = usize::try_from(height).ok()?;
        let step = usize::try_from(pitch.unsigned_abs()).ok()?;
        if width_bytes > step || accessible > isize::MAX as usize {
            return None;
        }
        let distance = step.checked_mul(rows - 1)?;
        let last = if pitch < 0 {
            first.checked_sub(distance)?
        } else {
            first.checked_add(distance)?
        };
        (first.max(last).checked_add(width_bytes)? <= accessible).then_some(Self {
            start: first,
            step,
            backwards: pitch < 0,
            rows,
            width_bytes,
        })
    }

    pub(super) fn copy_with(&self, mut copy_row: impl FnMut(usize, &mut [u8])) -> Option<Vec<u8>> {
        let n = self.width_bytes.checked_mul(self.rows)?;
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(n).ok()?;
        pixels.resize(n, 0);
        for (index, row) in pixels.chunks_exact_mut(self.width_bytes).enumerate() {
            let at = if self.backwards {
                self.start - index * self.step
            } else {
                self.start + index * self.step
            };
            copy_row(at, row);
        }
        Some(pixels)
    }
}

#[cfg(test)]
mod tests {
    use super::Layout;
    #[test]
    fn signed_pitch_skips_padding_and_starts_at_the_top_visible_row() -> Result<(), &'static str> {
        let bytes = [1, 2, 3, 4, 0, 0, 0, 0, 5, 6, 7, 8];
        for (first, pitch, expected) in [
            (0, 8, [1, 2, 3, 4, 5, 6, 7, 8]),
            (8, -8, [5, 6, 7, 8, 1, 2, 3, 4]),
        ] {
            let layout = Layout::checked(1, 2, first, pitch, bytes.len()).ok_or("row layout")?;
            let got = layout
                .copy_with(|at, row| row.copy_from_slice(&bytes[at..at + 4]))
                .ok_or("copy")?;
            assert_eq!(got, expected);
        }
        Ok(())
    }

    #[test]
    fn invalid_rows_never_expose_memory() {
        for (w, h, first, step, len) in [
            (1, 0, 0, 4, 4),
            (0, 1, 0, 4, 4),
            (2, 2, 0, 7, 16),
            (2, 2, 0, 8, 15),
            (1, 2, 7, -8, 12),
            (1, 2, 8, -8, 11),
            (1, 2, usize::MAX, 8, 8),
            (1, 2, 0, i32::MIN, 8),
            (u32::MAX, 1, 0, 4, 4),
            (1, u32::MAX, 0, 4, 4),
        ] {
            assert!(Layout::checked(w, h, first, step, len).is_none());
        }
    }
}
