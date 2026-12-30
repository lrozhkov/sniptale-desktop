//! Complete a missing colour description on this profile's own finalized MP4.

use std::ops::Range;

use super::{LIMIT, OfflineError, container::next};

type Result<T> = std::result::Result<T, OfflineError>;

// nclx: BT.709 primaries (1), sRGB transfer (13), BT.709 matrix (1), limited range (0).
const COLOR: &[u8; 19] = b"\0\0\0\x13colrnclx\0\x01\0\x0d\0\x01\0";
const VIDEO_PATH: [&[u8]; 7] = [
    b"moov", b"trak", b"mdia", b"minf", b"stbl", b"stsd", b"avc1",
];

pub(super) fn label(bytes: &mut Vec<u8>) -> Result<()> {
    // The Windows 10 MP4 sink can omit the colour attributes on the negotiated media type.
    // Only the final moov may grow. All media and chunk offsets must remain unchanged.
    let (headers, children) = locate(bytes)?;
    let mut remaining = &bytes[children.clone()];
    let (kind, _) = next(&mut remaining)?;
    if kind != b"avcC" {
        return Err(OfflineError::Unsupported);
    }
    if remaining == COLOR {
        return Ok(());
    }
    if !remaining.is_empty() {
        return Err(OfflineError::Unsupported);
    }
    let old_len = bytes.len();
    let new_len = old_len
        .checked_add(COLOR.len())
        .filter(|n| *n <= LIMIT)
        .ok_or(OfflineError::Quota)?;
    bytes
        .try_reserve_exact(COLOR.len())
        .map_err(|_| OfflineError::Quota)?;
    bytes.resize(new_len, 0);
    let at = children.end;
    bytes.copy_within(at..old_len, at + COLOR.len());
    bytes[at..at + COLOR.len()].copy_from_slice(COLOR);
    for (offset, size) in headers {
        bytes[offset..offset + 4].copy_from_slice(&size.to_be_bytes());
    }
    Ok(())
}

type Headers = [(usize, u32); VIDEO_PATH.len()];

fn locate(bytes: &[u8]) -> Result<(Headers, Range<usize>)> {
    let mut headers = Headers::default();
    let mut children = 0..bytes.len();
    let payload = atom(bytes, children.clone(), b"mdat")?;
    for (slot, kind) in headers.iter_mut().zip(VIDEO_PATH) {
        let span = atom(bytes, children, kind)?;
        if kind == b"moov" && (span.end != bytes.len() || span.start < payload.end) {
            return Err(OfflineError::Unsupported);
        }
        let length = u32::try_from(span.len() + COLOR.len()).map_err(|_| OfflineError::Quota)?;
        *slot = (span.start, length);
        let start = span.start + 8;
        let skip = match kind {
            b"stsd" => {
                // A version-zero full box with exactly one sample description.
                if bytes.get(start..start + 8) != Some(&[0, 0, 0, 0, 0, 0, 0, 1]) {
                    return Err(OfflineError::Unsupported);
                }
                8
            }
            b"avc1" => 78, // VisualSampleEntry fields before the codec-specific boxes.
            _ => 0,
        };
        if start + skip > span.end {
            return Err(OfflineError::Integrity);
        }
        children = start + skip..span.end;
    }
    Ok((headers, children))
}

fn atom(bytes: &[u8], region: Range<usize>, tag: &[u8]) -> Result<Range<usize>> {
    let end = region.end;
    let mut rest = bytes.get(region).ok_or(OfflineError::Integrity)?;
    let mut result = None;
    while !rest.is_empty() {
        let start = end - rest.len();
        let (kind, _) = next(&mut rest)?;
        if kind == tag {
            // The owned sink registers video first. Its sample description must be AVC.
            if tag == b"trak" {
                return Ok(start..end - rest.len());
            }
            if result.replace(start..end - rest.len()).is_some() {
                return Err(OfflineError::Integrity);
            }
        }
    }
    result.ok_or(OfflineError::Integrity)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boxed(tag: &[u8], data: &[u8]) -> Result<Vec<u8>> {
        let size = u32::try_from(data.len() + 8).map_err(|_| OfflineError::Quota)?;
        Ok([&size.to_be_bytes()[..], tag, data].concat())
    }

    fn movie() -> Result<Vec<u8>> {
        let mut body = boxed(b"avcC", &[1, 2, 3])?;
        for kind in VIDEO_PATH.into_iter().rev() {
            if kind == b"avc1" {
                body = [&[0; 78][..], &body].concat();
            } else if kind == b"stsd" {
                body = [&[0, 0, 0, 0, 0, 0, 0, 1][..], &body].concat();
            } else if kind == b"stbl" {
                body.extend(boxed(b"stco", &[0; 16])?);
            }
            body = boxed(kind, &body)?;
        }
        Ok(body)
    }

    #[test]
    fn color_box_preserves_payload_offsets_and_is_idempotent() -> Result<()> {
        let payload = boxed(b"mdat", &[5; 33])?;
        let mut bytes = [payload.clone(), movie()?].concat();
        let original = bytes.len();
        label(&mut bytes)?;
        assert_eq!(bytes.len(), original + COLOR.len());
        assert_eq!(bytes[..payload.len()], payload);
        let (_, children) = locate(&bytes)?;
        assert!(bytes[children.clone()].ends_with(COLOR));
        assert!(bytes.ends_with(&boxed(b"stco", &[0; 16])?));
        let labeled = bytes.clone();
        label(&mut bytes)?;
        assert_eq!(bytes, labeled);
        bytes[children.end - 1] = 128;
        assert!(label(&mut bytes).is_err());
        Ok(())
    }

    #[test]
    fn refuses_unsupported_layout_and_truncation_before_change() -> Result<()> {
        let payload = boxed(b"mdat", &[1])?;
        let mut wrong_order = [movie()?, payload.clone()].concat();
        assert!(label(&mut wrong_order).is_err());
        let bytes = [payload, movie()?].concat();
        for n in 0..bytes.len() {
            let mut short = bytes[..n].to_vec();
            assert!(label(&mut short).is_err());
            assert_eq!(short, bytes[..n]);
        }
        Ok(())
    }
}
