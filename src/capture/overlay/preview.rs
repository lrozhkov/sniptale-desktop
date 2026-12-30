//! An immutable desktop and a separate, opaque presentation surface.

use std::ops::Range;

use super::super::{
    coordinates::PhysicalRect,
    screenshot::{
        CapturedScreenshotFrame, ScreenshotCaptureError as Error,
        composite::validate_frame_for_bounds,
    },
};

struct Cutout {
    x: Range<usize>,
    y: Range<usize>,
    stroke: usize,
}

impl Cutout {
    fn new(bounds: PhysicalRect, area: PhysicalRect, scale: usize) -> Result<Self, Error> {
        if area.width == 0 || area.height == 0 || !bounds.contains_rect(area) {
            return Err(Error::CaptureUnavailable);
        }
        let x = usize::try_from(i64::from(area.x) - i64::from(bounds.x))
            .map_err(|_| Error::CaptureUnavailable)?;
        let y = usize::try_from(i64::from(area.y) - i64::from(bounds.y))
            .map_err(|_| Error::CaptureUnavailable)?;
        Ok(Self {
            x: x..x + area.width as usize,
            y: y..y + area.height as usize,
            stroke: scale.min((area.width.min(area.height) as usize / 4).max(1)),
        })
    }

    fn row(&self, y: usize, inset: usize) -> Range<usize> {
        if (self.y.start + inset..self.y.end.saturating_sub(inset)).contains(&y) {
            self.x.start + inset..self.x.end.saturating_sub(inset)
        } else {
            0..0
        }
    }

    fn outline(&self, y: usize, row: &mut [u8]) {
        if !self.y.contains(&y) {
            return;
        }
        let offset = (y - self.y.start).min(self.y.end - 1 - y);
        let edge = &mut row[self.x.start * 4..self.x.end * 4];
        if offset < self.stroke {
            let width = self.x.len();
            for (x, pixel) in edge.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                pixel.copy_from_slice(&self.ink(x.min(width - 1 - x)));
            }
        } else {
            let ink = self.ink(offset);
            for x in 0..self.stroke {
                let right = edge.len() - (x + 1) * 4;
                edge[x * 4..x * 4 + 4].copy_from_slice(&ink);
                edge[right..right + 4].copy_from_slice(&ink);
            }
        }
    }

    // Solid corners anchor both ends. Dark gaps keep the edge legible on white.
    fn ink(&self, distance: usize) -> [u8; 4] {
        let step = distance / self.stroke;
        if step < 8 || step % 10 >= 4 {
            [255; 4]
        } else {
            [54, 43, 35, 255]
        }
    }
}

fn difference(span: Range<usize>, keep: Range<usize>, mut apply: impl FnMut(Range<usize>)) {
    if span.start < span.end.min(keep.start) {
        apply(span.start * 4..span.end.min(keep.start) * 4);
    }
    if span.start.max(keep.end) < span.end {
        apply(span.start.max(keep.end) * 4..span.end * 4);
    }
}

fn shade(source: &[u8], output: &mut [u8]) {
    for (pixel, dest) in source
        .as_chunks::<4>()
        .0
        .iter()
        .zip(output.as_chunks_mut::<4>().0)
    {
        // Mix with a deep, cool neutral at half strength. The GDI surface is opaque.
        dest.copy_from_slice(&[pixel[0] / 2 + 16, pixel[1] / 2 + 10, pixel[2] / 2 + 9, 255]);
    }
}

pub(super) struct Preview {
    frozen: CapturedScreenshotFrame,
    surface: Vec<u8>,
    last: Option<Cutout>,
    scale: usize,
}

impl Preview {
    pub(super) fn new(frozen: CapturedScreenshotFrame, dpi: u32) -> Result<Self, Error> {
        validate_frame_for_bounds(&frozen, frozen.bounds)?;
        let stride = frozen.width as usize * 4;
        let size = stride * frozen.height as usize;
        let mut surface = Vec::new();
        surface
            .try_reserve_exact(size)
            .map_err(|_| Error::RawFrameTooLarge)?;
        surface.resize(size, 0);
        for (src, dst) in frozen
            .bgra_pixels
            .chunks_exact(frozen.stride as usize)
            .zip(surface.chunks_exact_mut(stride))
        {
            shade(&src[..stride], dst);
        }
        Ok(Self {
            frozen,
            surface,
            last: None,
            scale: ((dpi.clamp(96, 384) + 48) / 96) as usize,
        })
    }

    pub(super) const fn bounds(&self) -> PhysicalRect {
        self.frozen.bounds
    }

    pub(super) fn into_frame(self) -> CapturedScreenshotFrame {
        self.frozen
    }

    pub(super) fn render(&mut self, area: Option<PhysicalRect>) -> Result<&[u8], Error> {
        let next = area
            .map(|rect| Cutout::new(self.bounds(), rect, self.scale))
            .transpose()?;
        let rows = self.last.iter().chain(&next);
        let first = rows.clone().map(|r| r.y.start).min().unwrap_or(0);
        let end = rows.map(|r| r.y.end).max().unwrap_or(0);
        let stride = self.frozen.stride as usize;
        let width = self.frozen.width as usize * 4;
        for y in first..end {
            let src = &self.frozen.bgra_pixels[y * stride..y * stride + width];
            let dst = &mut self.surface[y * width..(y + 1) * width];
            let old = self.last.as_ref().map_or(0..0, |rect| rect.row(y, 0));
            let new = next.as_ref().map_or(0..0, |rect| rect.row(y, 0));
            // Only restore the exposed strips and the previous outline. Never
            // darken an already shaded pixel or modify the capture itself.
            difference(old, new.clone(), |part| {
                shade(&src[part.clone()], &mut dst[part]);
            });
            let unchanged = self
                .last
                .as_ref()
                .map_or(0..0, |rect| rect.row(y, rect.stroke));
            difference(new, unchanged, |part| {
                dst[part.clone()].copy_from_slice(&src[part]);
            });
            if let Some(rect) = &next {
                rect.outline(y, dst);
            }
        }
        self.last = next;
        Ok(&self.surface)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desktop() -> CapturedScreenshotFrame {
        let bounds = PhysicalRect {
            x: -40,
            y: -8,
            width: 80,
            height: 48,
        };
        let stride = bounds.width * 4 + 8;
        let mut pixels = vec![255; (stride * bounds.height) as usize];
        for (i, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            pixel[0] = i.to_le_bytes()[0];
            pixel[1] = i.to_le_bytes()[1];
        }
        CapturedScreenshotFrame {
            bounds,
            width: bounds.width,
            height: bounds.height,
            stride,
            bgra_pixels: pixels,
        }
    }

    #[test]
    fn fast_reverse_drag_preserves_the_frozen_crop_and_restores_every_exposed_pixel()
    -> Result<(), Error> {
        let frame = desktop();
        let mut preview = Preview::new(frame.clone(), 96)?;
        let dimmed = preview.render(None)?.to_vec();
        let region = PhysicalRect {
            x: -30,
            y: 0,
            width: 60,
            height: 28,
        };
        let shown = preview.render(Some(region))?;
        let source = &frame.bgra_pixels;
        for y in 0..48 {
            for x in 0..80 {
                let pos = (y * 80 + x) * 4;
                let original = y * 328 + x * 4;
                let pixel = &shown[pos..pos + 4];
                if !(10..70).contains(&x) || !(8..36).contains(&y) {
                    assert_eq!(pixel, &dimmed[pos..pos + 4]);
                } else if (11..69).contains(&x) && (9..35).contains(&y) {
                    assert_eq!(pixel, &source[original..original + 4]);
                }
            }
        }
        let edge = (8 * 80 + 10) * 4;
        assert_eq!(&shown[edge..edge + 4], &[255; 4]);
        assert_eq!(&shown[edge + 40..edge + 44], &[54, 43, 35, 255]);
        for next in [
            PhysicalRect {
                x: -30,
                y: -7,
                width: 61,
                height: 32,
            },
            PhysicalRect {
                x: -32,
                y: 3,
                width: 12,
                height: 8,
            },
            PhysicalRect {
                x: 30,
                y: 29,
                width: 4,
                height: 4,
            },
            frame.bounds,
            region,
        ] {
            let mut reference = Preview::new(frame.clone(), 96)?;
            assert_eq!(preview.render(Some(next))?, reference.render(Some(next))?);
        }
        assert_eq!(preview.render(None)?, dimmed);
        assert_eq!(preview.bounds(), frame.bounds);
        assert_eq!(preview.into_frame(), frame);
        Ok(())
    }

    #[test]
    fn malformed_freeze_and_offscreen_updates_cannot_change_the_selection() -> Result<(), Error> {
        let mut frame = desktop();
        frame.bgra_pixels.pop();
        assert!(Preview::new(frame, 96).is_err());
        let mut preview = Preview::new(desktop(), 192)?;
        let bounds = preview.bounds();
        let original = preview.render(Some(bounds))?.to_vec();
        assert!(
            preview
                .render(Some(PhysicalRect { x: -41, ..bounds }))
                .is_err()
        );
        assert!(
            preview
                .render(Some(PhysicalRect { width: 0, ..bounds }))
                .is_err()
        );
        assert_eq!(preview.render(Some(bounds))?, original);
        let mut state = super::super::RegionOverlayState::new(4);
        assert_eq!(
            state.apply(super::super::OverlayEvent::Shutdown),
            super::super::OverlayOutcome::Cancelled(super::super::OverlayCancelReason::Shutdown)
        );
        Ok(())
    }
}
