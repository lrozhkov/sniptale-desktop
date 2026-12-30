//! Decode one embedded Iris strip and its timer atlas at the selected shell resolution.

use std::io::Cursor;

use super::motion::{Badge, Frame};

struct Assets {
    size: usize,
    strip: &'static [u8],
    atlas: &'static [u8],
    #[cfg(test)]
    examples: [&'static [u8]; 2],
}

macro_rules! assets {
    ($($px:literal),+) => {
        &[$(Assets {
            size: $px,
            strip: include_bytes!(concat!("../../../resources/windows/tray/strips/", $px, ".png")),
            atlas: include_bytes!(concat!("../../../resources/windows/tray/timer/", $px, ".png")),
            #[cfg(test)]
            examples: [
                include_bytes!(concat!("../../../resources/windows/tray/timer/examples/", $px, "/recording.png")),
                include_bytes!(concat!("../../../resources/windows/tray/timer/examples/", $px, "/paused.png")),
            ],
        }),+]
    };
}

const ASSETS: &[Assets] = assets!(
    16, 20, 24, 28, 30, 32, 36, 40, 44, 48, 56, 60, 64, 72, 80, 96, 128, 256
);
const FRAMES: usize = 17;
const GLYPHS: usize = 10;
const ROWS: usize = 8;

#[derive(Debug)]
pub(crate) struct Sheet {
    size: usize,
    strip: Vec<u8>,
    atlas: Vec<u8>,
}

impl Sheet {
    pub(crate) fn load(requested: usize) -> Option<Self> {
        let assets = ASSETS.iter().min_by_key(|a| a.size.abs_diff(requested))?;
        let size = assets.size;
        Some(Self {
            size,
            strip: decode(assets.strip, size * FRAMES, size)?,
            atlas: decode(assets.atlas, size * GLYPHS, size / 2 * ROWS)?,
        })
    }

    pub(crate) fn size(&self) -> usize {
        self.size
    }

    pub(crate) fn render(&self, frame: Frame) -> Option<Vec<u8>> {
        if frame.tile >= FRAMES {
            return None;
        }
        let stride = self.size * 4;
        let mut pixels = Vec::with_capacity(stride * self.size);
        let x = stride * frame.tile;
        for row in self.strip.chunks_exact(stride * FRAMES) {
            pixels.extend_from_slice(&row[x..x + stride]);
        }
        if let Some(badge) = frame.badge {
            self.paint_timer(&mut pixels[stride * (self.size / 2)..], badge)?;
        }
        Some(pixels)
    }

    fn paint_timer(&self, target: &mut [u8], badge: Badge) -> Option<()> {
        let (plate, digits) = badge.tiles();
        let stride = self.size * 4;
        let pitch = stride * GLYPHS;
        let height = self.size / 2;
        for (y, line) in target.chunks_exact_mut(stride).enumerate() {
            let row = |r: usize, c: usize| {
                let start = (r * height + y) * pitch + c * stride;
                &self.atlas[start..start + stride]
            };
            // Copy transparent pixels too. They form the separation above the plate.
            line.copy_from_slice(row(7, plate));
            for (r, digit) in digits.into_iter().flatten() {
                let column = usize::try_from(digit).ok().filter(|&v| v < GLYPHS)?;
                let glyph = row(r, column);
                let pixels = line.as_chunks_mut::<4>().0;
                for (dst, src) in pixels.iter_mut().zip(glyph.as_chunks::<4>().0) {
                    paint_digit(dst, src[3])?;
                }
            }
        }
        Some(())
    }
}

fn decode(input: &[u8], width: usize, height: usize) -> Option<Vec<u8>> {
    let decoder = png::Decoder::new_with_limits(
        Cursor::new(input),
        png::Limits {
            bytes: 8 * 1024 * 1024,
        },
    );
    let mut reader = decoder.read_info().ok()?;
    let info = reader.info();
    if usize::try_from(info.width).ok()? != width
        || usize::try_from(info.height).ok()? != height
        || info.animation_control.is_some()
        || reader.output_color_type() != (png::ColorType::Rgba, png::BitDepth::Eight)
    {
        return None;
    }
    let mut pixels = vec![0; width * height * 4];
    let frame = reader.next_frame(&mut pixels).ok()?;
    (frame.buffer_size() == pixels.len()).then_some(pixels)
}

// The reference renderer uses white digits. Only the coverage channel of a glyph
// is significant, including at the antialiased edge of the digit.
fn paint_digit(dst: &mut [u8; 4], coverage: u8) -> Option<()> {
    if coverage == 0 {
        return Some(());
    }
    if dst[3] != 255 {
        return None;
    }
    for value in &mut dst[..3] {
        let added = (u16::from(coverage) * u16::from(255 - *value) + 127) / 255;
        *value += u8::try_from(added).ok()?;
    }
    Some(())
}

/// A DWORD-aligned `RT_ICON` DIB. Each mask row is independently padded to a DWORD.
pub(crate) fn icon_dib(size: usize, rgba: &[u8]) -> Option<Vec<u32>> {
    if !(1..=256).contains(&size) || rgba.len() != size * size * 4 {
        return None;
    }
    let width = u32::try_from(size).ok()?;
    let mask_words = size.div_ceil(32);
    let mut image = vec![0_u32; 10 + size * (size + mask_words)];
    image[0] = 40;
    image[1] = width;
    image[2] = width * 2; // The stored height includes the AND mask.
    image[3] = 1 | (32 << 16);
    let (color, mask) = image[10..].split_at_mut(size * size);
    for (y, row) in rgba.chunks_exact(4 * size).rev().enumerate() {
        for (x, p) in row.as_chunks::<4>().0.iter().enumerate() {
            if p[3] == 0 {
                let bit = (x / 8 % 4) * 8 + (7 - x % 8);
                mask[y * mask_words + x / 32] |= 1 << bit;
            } else {
                color[y * size + x] = u32::from_le_bytes([p[2], p[1], p[0], p[3]]);
            }
        }
    }
    Some(image)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_iris_sizes_match_both_reference_plates() -> Result<(), &'static str> {
        for asset in ASSETS {
            let n = asset.size;
            let sheet = Sheet::load(n).ok_or("invalid Iris asset")?;
            assert_eq!(sheet.size(), n);
            for (tile, example) in [9, 13].into_iter().zip(asset.examples) {
                let rgba = sheet
                    .render(Frame {
                        tile,
                        badge: Some(Badge::Clock(83)),
                    })
                    .ok_or("invalid Iris asset")?;
                let expected = decode(example, n, n).ok_or("invalid Iris asset")?;
                let error = rgba
                    .iter()
                    .zip(&expected)
                    .map(|(&a, &b)| a.abs_diff(b))
                    .max();
                assert_eq!(error, Some(0), "{n}px, frame {tile}");
            }
            // Positions are independent. Exercise each reachable glyph on its own plate.
            for digit in 0..10 {
                for badge in [
                    Badge::Clock(digit * 60 + (digit % 6) * 10 + digit),
                    Badge::Minutes((1 + digit % 5) * 10 + digit),
                    Badge::Hours(((digit + 1) % 10) * 10 + digit),
                ] {
                    sheet
                        .render(Frame {
                            tile: 9,
                            badge: Some(badge),
                        })
                        .ok_or("invalid timer plate")?;
                }
            }
            for tile in 0..FRAMES {
                let image = sheet
                    .render(Frame { tile, badge: None })
                    .ok_or("invalid Iris asset")?;
                let dib = icon_dib(n, &image).ok_or("invalid Iris asset")?;
                assert_eq!(dib.len(), 10 + n * (n + n.div_ceil(32)));
            }
        }
        Ok(())
    }

    #[test]
    fn invalid_sheet_or_tile_has_no_image_and_mask_rows_are_padded() -> Result<(), &'static str> {
        assert!(decode(b"not png", 16, 16).is_none());
        assert!(decode(ASSETS[0].atlas, 4, 4).is_none());
        let sheet = Sheet::load(19).ok_or("invalid Iris asset")?;
        assert_eq!(sheet.size(), 20);
        assert!(
            sheet
                .render(Frame {
                    tile: 17,
                    badge: None
                })
                .is_none()
        );
        assert!(icon_dib(1, &[]).is_none());
        let dib = icon_dib(2, &[1, 2, 3, 255, 4, 5, 6, 0, 0, 0, 0, 0, 8, 9, 10, 128])
            .ok_or("invalid Iris asset")?;
        assert_eq!(&dib[..4], &[40, 2, 4, 0x0020_0001]);
        assert_eq!(&dib[10..], &[0, 0x8008_090A, 0xFF01_0203, 0, 0x80, 0x40]);
        assert_eq!(
            Badge::Minutes(59).tiles(),
            (1, [Some((3, 5)), Some((4, 9)), None])
        );
        assert_eq!(
            Badge::Hours(1).tiles(),
            (2, [Some((5, 0)), Some((6, 1)), None])
        );
        Ok(())
    }
}
