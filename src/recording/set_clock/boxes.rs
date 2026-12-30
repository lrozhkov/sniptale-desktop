use std::io::{Read, Seek, SeekFrom};

const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024 * 1024;
const MAX_MOVIE_BYTES: u64 = 128 * 1024 * 1024;

pub(super) fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(
        data.get(at..)?.get(..4)?.try_into().ok()?,
    ))
}

pub(super) fn u64_at(data: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(
        data.get(at..)?.get(..8)?.try_into().ok()?,
    ))
}

/// Read only headers and the movie box. Never copy or interpret the media payload.
pub(super) fn movie(input: &mut (impl Read + Seek)) -> Option<Vec<u8>> {
    let limit = input.seek(SeekFrom::End(0)).ok()?;
    if limit > MAX_FILE_BYTES {
        return None;
    }
    let mut movie = None;
    let mut payload = false;
    let mut offset = 0;
    for _ in 0..32 {
        if offset == limit {
            break;
        }
        let mut bytes = [0; 8];
        input.seek(SeekFrom::Start(offset)).ok()?;
        input.read_exact(&mut bytes).ok()?;
        let kind: [u8; 4] = bytes[4..].try_into().ok()?;
        let (header, length) = match u32_at(&bytes, 0)? {
            1 => {
                input.read_exact(&mut bytes).ok()?;
                (16, u64::from_be_bytes(bytes))
            }
            n => (8, u64::from(n)),
        };
        let size = length.checked_sub(header)?;
        offset = offset.checked_add(length)?;
        if offset > limit {
            return None;
        }
        match &kind {
            b"moov" if movie.is_none() && length <= MAX_MOVIE_BYTES => {
                let mut data = Vec::new();
                let size = usize::try_from(size).ok()?;
                data.try_reserve_exact(size).ok()?;
                data.resize(size, 0);
                input.read_exact(&mut data).ok()?;
                movie = Some(data);
            }
            b"mdat" if !payload && size > 0 => payload = true,
            b"ftyp" | b"wide" | b"skip" | b"uuid" | b"free" => {}
            _ => return None,
        }
    }
    movie.filter(|_| payload && offset == limit)
}

/// Media Foundation uses 32-bit box lengths below moov.
pub(super) struct Fields<'a>(Vec<([u8; 4], &'a [u8])>);

impl<'a> Fields<'a> {
    pub(super) fn parse(mut data: &'a [u8], names: &[&[u8; 4]]) -> Option<Self> {
        let mut fields = Self(Vec::new());
        while !data.is_empty() {
            let size = usize::try_from(u32_at(data, 0)?).ok()?;
            let name: [u8; 4] = data.get(4..8)?.try_into().ok()?;
            if !names.contains(&&name)
                || (name != *b"trak" && fields.get(name).is_some())
                || fields.0.len() > names.len()
            {
                return None;
            }
            fields.0.push((name, data.get(8..size)?));
            data = data.get(size..)?;
        }
        Some(fields)
    }

    pub(super) fn get(&self, name: [u8; 4]) -> Option<&'a [u8]> {
        self.0.iter().find(|(key, _)| *key == name).map(|(_, v)| *v)
    }

    pub(super) fn tracks(&self) -> impl Iterator<Item = &'a [u8]> + '_ {
        self.0.iter().filter(|(k, _)| k == b"trak").map(|(_, v)| *v)
    }
}
