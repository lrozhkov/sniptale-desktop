//! Decodes the protected screenshot into a bounded thumbnail or an OS clipboard bitmap.

use crate::transfer::protected_read::ProtectedMediaReader;
use std::io::{BufReader, Read, Seek, SeekFrom};

struct PngSource {
    reader: ProtectedMediaReader,
    remaining: u64,
    position: u64,
}

impl Read for PngSource {
    fn read(&mut self, output: &mut [u8]) -> std::io::Result<usize> {
        if output.is_empty() || self.remaining == 0 {
            return Ok(0);
        }
        let length = output
            .len()
            .min(usize::try_from(self.remaining).unwrap_or(usize::MAX));
        let mut bytes = self
            .reader
            .read_next_plaintext(length)
            .map_err(|_| std::io::Error::other("protected screenshot read"))?
            .ok_or(std::io::ErrorKind::UnexpectedEof)?;
        output[..bytes.len()].copy_from_slice(&bytes);
        let count = bytes.len();
        bytes.fill(0);
        let count = u64::try_from(count).map_err(std::io::Error::other)?;
        self.remaining -= count;
        self.position += count;
        Ok(bytes.len())
    }
}

// This decoder path only consumes rows in order. Never rewind a protected stream.
impl Seek for PngSource {
    fn seek(&mut self, position: SeekFrom) -> std::io::Result<u64> {
        if position == SeekFrom::Current(0) || position == SeekFrom::Start(self.position) {
            Ok(self.position)
        } else {
            Err(std::io::ErrorKind::Unsupported.into())
        }
    }
}

struct Bitmap {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

pub(crate) fn screenshot_thumbnail(
    reader: ProtectedMediaReader,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, ()> {
    let bitmap = decode(reader, width, height, 640)?;
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, bitmap.width, bitmap.height);
    encoder.set_color(png::ColorType::Rgba);
    let mut writer = encoder.write_header().map_err(|_| ())?;
    writer.write_image_data(&bitmap.rgba).map_err(|_| ())?;
    writer.finish().map_err(|_| ())?;
    Ok(bytes)
}

pub(crate) fn screenshot_dib(
    reader: ProtectedMediaReader,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, ()> {
    let bitmap = decode(reader, width, height, width.max(height))?;
    let width = i32::try_from(bitmap.width).map_err(|_| ())?;
    let height = i32::try_from(bitmap.height).map_err(|_| ())?;
    let mut bytes = Vec::with_capacity(40 + bitmap.rgba.len());
    bytes.extend_from_slice(&40_u32.to_le_bytes());
    bytes.extend_from_slice(&width.to_le_bytes());
    bytes.extend_from_slice(&height.to_le_bytes());
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&32_u16.to_le_bytes());
    bytes.resize(40, 0);
    // Windows clipboard consumers require a positive height and bottom-up rows.
    let stride = usize::try_from(width).map_err(|_| ())? * 4;
    for row in bitmap.rgba.chunks_exact(stride).rev() {
        for pixel in row.as_chunks::<4>().0 {
            bytes.extend_from_slice(&[pixel[2], pixel[1], pixel[0], pixel[3]]);
        }
    }
    Ok(bytes)
}

fn decode(
    reader: ProtectedMediaReader,
    width: u32,
    height: u32,
    maximum: u32,
) -> Result<Bitmap, ()> {
    let budget = crate::protocol::SCREENSHOT_MAX_TOTAL_BYTES;
    let remaining = reader.total_bytes();
    if remaining > budget
        || width == 0
        || height == 0
        || u64::from(width)
            .saturating_mul(u64::from(height))
            .saturating_mul(4)
            > budget
    {
        return Err(());
    }
    let source = PngSource {
        reader,
        remaining,
        position: 0,
    };
    let mut decoder = png::Decoder::new_with_limits(
        BufReader::new(source),
        png::Limits {
            bytes: 8 * 1024 * 1024,
        },
    );
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|_| ())?;
    let info = reader.info();
    if (info.width, info.height) != (width, height) || info.interlaced {
        return Err(());
    }
    let (color, depth) = reader.output_color_type();
    if depth != png::BitDepth::Eight || color == png::ColorType::Indexed {
        return Err(());
    }
    let divisor = u64::from(width.max(height).max(maximum));
    let out_width = dimension(width, maximum, divisor)?;
    let out_height = dimension(height, maximum, divisor)?;
    let length =
        usize::try_from(u64::from(out_width) * u64::from(out_height) * 4).map_err(|_| ())?;
    let mut rgba = Vec::with_capacity(length);
    let mut next_row = 0;
    for y in 0..height {
        let row = reader.next_row().map_err(|_| ())?.ok_or(())?;
        if next_row == out_height
            || u64::from(next_row) * u64::from(height) / u64::from(out_height) != u64::from(y)
        {
            continue;
        }
        append_row(&mut rgba, row.data(), color, width, out_width)?;
        next_row += 1;
    }
    reader.finish().map_err(|_| ())?;
    if rgba.len() != length {
        return Err(());
    }
    Ok(Bitmap {
        width: out_width,
        height: out_height,
        rgba,
    })
}

fn dimension(value: u32, maximum: u32, divisor: u64) -> Result<u32, ()> {
    u32::try_from((u64::from(value) * u64::from(maximum) / divisor).max(1)).map_err(|_| ())
}

fn append_row(
    output: &mut Vec<u8>,
    row: &[u8],
    color: png::ColorType,
    width: u32,
    out_width: u32,
) -> Result<(), ()> {
    let channels = color.samples();
    for x in 0..out_width {
        let start = usize::try_from(u64::from(x) * u64::from(width) / u64::from(out_width))
            .map_err(|_| ())?
            * channels;
        let pixel = match row.get(start..start + channels).ok_or(())? {
            [gray] => [*gray, *gray, *gray, 255],
            [gray, alpha] => [*gray, *gray, *gray, *alpha],
            [red, green, blue] => [*red, *green, *blue, 255],
            [red, green, blue, alpha] => [*red, *green, *blue, *alpha],
            _ => return Err(()),
        };
        output.extend_from_slice(&pixel);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::coordinates::PhysicalRect;
    use crate::capture::transfer_record::FinalizedScreenshotTransfer;
    use crate::capture::{ScreenshotReview, ScreenshotTransferStore};
    use crate::protocol::{DeliveryRoute, OperationAuthority, ScreenshotMode};

    #[test]
    fn protected_review_can_copy_and_preview_without_publishing() -> Result<(), String> {
        let directory = tempfile::tempdir().map_err(|error| error.to_string())?;
        let store =
            ScreenshotTransferStore::open_with_default_config(directory.path()).map_err(debug)?;
        let mut png = Vec::new();
        let mut encoder = png::Encoder::new(&mut png, 1, 2);
        encoder.set_color(png::ColorType::Rgb);
        let mut writer = encoder.write_header().map_err(debug)?;
        writer
            .write_image_data(&[3, 5, 7, 11, 13, 17])
            .map_err(debug)?;
        writer.finish().map_err(debug)?;
        let path = store
            .screenshot_media_path("capture-result")
            .map_err(debug)?;
        std::fs::write(path, png).map_err(debug)?;
        let (total_bytes, sha256, media_protection) = store
            .protect_screenshot_media("capture-result")
            .map_err(debug)?;
        store
            .write_finalized_capture_at(
                FinalizedScreenshotTransfer {
                    capture_id: "capture-result".to_owned(),
                    mode: ScreenshotMode::Screen,
                    filename: "capture-result.png".to_owned(),
                    bounds: PhysicalRect {
                        x: 0,
                        y: 0,
                        width: 1,
                        height: 2,
                    },
                    authority: OperationAuthority::Manual {
                        profile_revision: "profile".to_owned(),
                    },
                    delivery_route: DeliveryRoute::DesktopDelivery {
                        asset_job_id: "job".to_owned(),
                        target_id: None,
                        ask_after_capture: true,
                    },
                    total_bytes,
                    sha256,
                    media_protection: Some(media_protection),
                    open_editor: false,
                },
                1_000,
            )
            .map_err(debug)?;

        let thumbnail = screenshot_thumbnail(
            store
                .manual_asset_reader("capture-result", "job")
                .map_err(debug)?,
            1,
            2,
        )
        .map_err(debug)?;
        assert!(thumbnail.starts_with(b"\x89PNG\r\n\x1a\n"));
        let bitmap = screenshot_dib(
            store
                .manual_asset_reader("capture-result", "job")
                .map_err(debug)?,
            1,
            2,
        )
        .map_err(debug)?;
        assert_eq!(&bitmap[8..12], &2_i32.to_le_bytes());
        assert_eq!(&bitmap[40..], &[17, 13, 11, 255, 7, 5, 3, 255]);
        let reopened =
            ScreenshotTransferStore::open_with_default_config(directory.path()).map_err(debug)?;
        assert_eq!(
            reopened
                .pending_screenshots_for_reconnect_at(2_000)
                .map_err(debug)?[0]
                .review,
            Some(ScreenshotReview::Awaiting)
        );
        reopened
            .choose_screenshot_local("capture-result")
            .map_err(debug)?;
        store
            .choose_screenshot_local("capture-result")
            .map_err(debug)?;
        assert_eq!(
            store
                .pending_screenshots_for_reconnect_at(2_000)
                .map_err(debug)?[0]
                .review,
            Some(ScreenshotReview::SaveLocal)
        );
        store.discard_screenshot("capture-result").map_err(debug)?;
        assert!(reopened.choose_screenshot_local("capture-result").is_err());
        Ok(())
    }

    fn debug(value: impl std::fmt::Debug) -> String {
        format!("{value:?}")
    }
}
