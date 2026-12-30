//! Admit a self-contained, unfragmented MP4 with one local video and one local audio track.
//! Only the audio edit is needed here. Media Foundation owns demultiplexing and codec validation.

use super::{
    LIMIT, OfflineError,
    samples::{AAC, FPS, RATE, samples},
};

type Result<T> = std::result::Result<T, OfflineError>;

pub(super) fn validate(bytes: &[u8], frames: u32) -> Result<u32> {
    if bytes.len() > LIMIT {
        return Err(OfflineError::Quota);
    }
    if bytes.get(4..8) != Some(b"ftyp") {
        return Err(OfflineError::Invalid);
    }
    let movie = required(bytes, b"moov")?;
    required(bytes, b"mdat")?;
    if find(bytes, b"moof")?.is_some() || find(movie, b"mvex")?.is_some() {
        return Err(OfflineError::Unsupported);
    }
    let duration = movie_duration(required(movie, b"mvhd")?, frames)?;
    let mut tracks = movie;
    let (mut video, mut audio) = (false, None);
    while !tracks.is_empty() {
        let (kind, track) = next(&mut tracks)?;
        if kind != b"trak" {
            continue;
        }
        let media = required(track, b"mdia")?;
        let info = required(media, b"minf")?;
        let references = required(required(info, b"dinf")?, b"dref")?;
        // A single self-contained data entry. Refuse named external references before MF.
        if references != b"\0\0\0\0\0\0\0\x01\0\0\0\x0curl \0\0\0\x01" {
            return Err(OfflineError::Unsupported);
        }
        match required(media, b"hdlr")?.get(8..12) {
            Some(b"vide") if !video => video = true,
            Some(b"soun") if audio.is_none() => {
                audio = Some(audio_start(track, media, frames, duration)?);
            }
            _ => return Err(OfflineError::Unsupported),
        }
    }
    audio.filter(|_| video).ok_or(OfflineError::Invalid)
}

fn movie_duration(header: &[u8], frames: u32) -> Result<u32> {
    let scale = number(header, 12)?;
    let duration = number(header, 16)?;
    if header.first() != Some(&0) || scale < FPS {
        return Err(OfflineError::Unsupported);
    }
    // A movie timescale need not divide evenly by the frame rate. Only its two adjacent
    // integer ticks can represent the exact project boundary.
    let units = u64::from(frames) * u64::from(scale);
    let rate = u64::from(FPS);
    if !(units / rate..=units.div_ceil(rate)).contains(&u64::from(duration)) {
        return Err(OfflineError::Invalid);
    }
    Ok(duration)
}

fn audio_start(track: &[u8], media: &[u8], frames: u32, duration: u32) -> Result<u32> {
    let header = required(media, b"mdhd")?;
    if header.first() != Some(&0) || number(header, 12)? != RATE {
        return Err(OfflineError::Unsupported);
    }
    let mut start = 0;
    if let Some(edits) = find(track, b"edts")? {
        let list = required(edits, b"elst")?;
        if list.len() != 20
            || number(list, 0)? != 0
            || number(list, 4)? != 1
            || number(list, 8)? != duration
            || number(list, 16)? != 1 << 16
        {
            return Err(OfflineError::Unsupported);
        }
        start = number(list, 12)?;
        if !matches!(start, 0 | AAC) {
            return Err(OfflineError::Unsupported);
        }
    }
    // A final AAC-LC access unit can contain unused samples after the requested endpoint.
    let wanted = samples(frames);
    let last = wanted.div_ceil(AAC) * AAC;
    if !(wanted + start..=last + start).contains(&number(header, 16)?) {
        return Err(OfflineError::Invalid);
    }
    Ok(start)
}

fn number(bytes: &[u8], start: usize) -> Result<u32> {
    bytes
        .get(start..start + 4)
        .and_then(|b| b.try_into().ok())
        .map(u32::from_be_bytes)
        .ok_or(OfflineError::Invalid)
}

pub(super) fn next<'a>(rest: &mut &'a [u8]) -> Result<(&'a [u8], &'a [u8])> {
    let size = number(rest, 0)? as usize;
    if !(8..=rest.len()).contains(&size) {
        return Err(OfflineError::Invalid);
    }
    let (atom, tail) = rest.split_at(size);
    *rest = tail;
    Ok((&atom[4..8], &atom[8..]))
}

fn find<'a>(mut bytes: &'a [u8], tag: &[u8]) -> Result<Option<&'a [u8]>> {
    let mut found = None;
    while !bytes.is_empty() {
        let (kind, body) = next(&mut bytes)?;
        if kind == tag && found.replace(body).is_some() {
            return Err(OfflineError::Invalid);
        }
    }
    Ok(found)
}

fn required<'a>(bytes: &'a [u8], tag: &[u8]) -> Result<&'a [u8]> {
    find(bytes, tag)?.ok_or(OfflineError::Invalid)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn atom(tag: &[u8], body: &[u8]) -> Vec<u8> {
        let Ok(len) = u32::try_from(body.len() + 8) else {
            return Vec::new();
        };
        [&len.to_be_bytes()[..], tag, body].concat()
    }

    fn track(handler: &[u8], local: bool, start: u32) -> Vec<u8> {
        let mut mdhd = vec![0; 12];
        mdhd.extend(RATE.to_be_bytes());
        mdhd.extend((samples(360) + AAC).to_be_bytes());
        let mut entry = vec![0; 8];
        entry[7] = 1;
        entry.extend(atom(b"url ", &[0, 0, 0, u8::from(local)]));
        let minf = atom(b"minf", &atom(b"dinf", &atom(b"dref", &entry)));
        let name = atom(b"hdlr", &[&[0; 8][..], handler].concat());
        let mdia = atom(b"mdia", &[atom(b"mdhd", &mdhd), minf, name].concat());
        let mut edit = vec![0; 20];
        edit[7] = 1;
        edit[8..12].copy_from_slice(&12_000_u32.to_be_bytes());
        edit[12..16].copy_from_slice(&start.to_be_bytes());
        edit[17] = 1;
        atom(
            b"trak",
            &[mdia, atom(b"edts", &atom(b"elst", &edit))].concat(),
        )
    }

    #[test]
    fn rejects_external_tracks_duplicate_boxes_and_wrong_edit() -> Result<()> {
        let file = |local, start| {
            let mut header = vec![0; 12];
            header.extend(1000_u32.to_be_bytes());
            header.extend(12_000_u32.to_be_bytes());
            let movie = [
                atom(b"mvhd", &header),
                track(b"vide", true, 0),
                track(b"soun", local, start),
            ]
            .concat();
            [
                atom(b"ftyp", b"isom"),
                atom(b"mdat", &[0]),
                atom(b"moov", &movie),
            ]
            .concat()
        };
        let mut input = file(true, AAC);
        assert!(matches!(validate(&input, 360), Ok(AAC)));
        assert!(validate(&input, 359).is_err());
        assert!(validate(&file(false, AAC), 360).is_err());
        assert!(validate(&file(true, 1), 360).is_err());
        let mut shortened = input.clone();
        let Some(edit) = shortened.windows(4).rposition(|tag| tag == b"elst") else {
            return Err(OfflineError::Invalid);
        };
        shortened[edit + 12..edit + 16].copy_from_slice(&6000_u32.to_be_bytes());
        assert!(validate(&shortened, 360).is_err());
        for len in 0..input.len() {
            assert!(validate(&input[..len], 360).is_err());
        }
        input.extend(atom(b"moov", &[]));
        assert!(validate(&input, 360).is_err());
        Ok(())
    }
}
