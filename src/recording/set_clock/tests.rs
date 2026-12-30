use super::{FileClock, Span, read};
use std::io::{Cursor, Read, Seek, SeekFrom};

fn words(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|x| x.to_be_bytes()).collect()
}

fn tag(name: [u8; 4], bytes: &[u8]) -> Vec<u8> {
    let size = u32::try_from(8 + bytes.len()).unwrap_or_default();
    assert_eq!(size as usize, 8 + bytes.len());
    [words(&[size]), name.to_vec(), bytes.to_vec()].concat()
}

fn fixture(samples: u32, decode: &[u32], ctts: &[u32], ticks: u32, scale: u32) -> Vec<u8> {
    let header = words(&[0, 0, 0, scale, ticks]);
    let offset = if ctts.is_empty() {
        Vec::new()
    } else {
        tag(*b"ctts", &words(ctts))
    };
    let entries = [words(&[0, 1]), tag(*b"avc1", &words(&[0, 1]))].concat();
    let tables = [
        tag(*b"stsd", &entries),
        tag(*b"stsz", &words(&[0, 100, samples])),
        tag(*b"stts", &words(decode)),
        offset,
    ]
    .concat();
    let media = [
        tag(*b"mdhd", &header),
        tag(*b"hdlr", b"01234567vide"),
        tag(*b"minf", &tag(*b"stbl", &tables)),
    ]
    .concat();
    let track = [
        tag(*b"tkhd", &words(&[0, 0, 0, 0, 0, ticks])),
        tag(*b"mdia", &media),
    ]
    .concat();
    let movie = [tag(*b"mvhd", &header), tag(*b"trak", &track)].concat();
    [tag(*b"mdat", &[0; 301]), tag(*b"moov", &movie)].concat()
}

fn parse(data: Vec<u8>) -> Option<FileClock> {
    read(&mut Cursor::new(data), false)
}

#[test]
fn presentation_order_and_holes_survive_signed_and_unsigned_offsets() -> Result<(), &'static str> {
    for version in [0, 1 << 24] {
        let span = fixture(
            4,
            &[0, 1, 4, 1000],
            &[version, 4, 1, 1000, 1, 2000, 1, 0, 1, 3000],
            3999,
            30000,
        );
        let clock = parse(span).ok_or("unsigned or signed grid")?;
        assert_eq!(clock.duration_us, 233_333);
        assert_eq!(
            clock.video,
            [
                Span {
                    start: 33333,
                    end: 133_333
                },
                Span {
                    start: 200_000,
                    end: 233_333
                }
            ]
        );
    }
    let signed = fixture(2, &[0, 1, 2, 1], &[1 << 24, 2, 1, 1, 1, u32::MAX], 2, 10);
    assert_eq!(
        parse(signed).ok_or("signed grid")?.video,
        [Span {
            start: 0,
            end: 200_000
        }]
    );
    Ok(())
}

#[test]
fn bounded_compact_tables_reject_bad_counts_lengths_and_overflow() {
    let full = 60 * 43_200;
    assert_eq!(
        parse(fixture(full, &[0, 1, full, 1], &[], full, 60)).map(|clock| clock.duration_us),
        Some(super::MAX_US)
    );
    for value in [
        fixture(full + 2, &[0, 1, full + 2, 1], &[], full + 2, 120),
        fixture(full, &[0, 1, full, u32::MAX], &[], 1, 1),
        fixture(1, &[0, 1, 1, 100], &[], 98, 60),
        fixture(1, &[0, 1, 1, 100], &[], 100, 0),
        fixture(2, &[0, 1, 2, 1], &[0, 1, 1, 0], 2, 10),
        fixture(2, &[0, 1, 2, 1], &[0, 2, 2, 0, 1, 0], 2, 10),
        fixture(2, &[0, 1, 2, 1], &[1 << 24, 1, 2, u32::MAX], 2, 10),
        fixture(2, &[0, 1, 0, 1], &[], 1, 10),
        fixture(2, &[0, 1, 2, 0], &[], 1, 10),
        fixture(2, &[0, 2, 2, 1], &[], 2, 10),
        fixture(2, &[0, 1, 1, 1], &[], 1, 10),
    ] {
        assert!(parse(value).is_none());
    }
}

#[test]
fn no_partial_clocks_for_duplicates_truncation_or_many_intervals() {
    let mut offsets = vec![0, 257];
    offsets.extend((0..257).flat_map(|n| [1, n]));
    assert!(parse(fixture(257, &[0, 1, 257, 1], &offsets, 257, 60)).is_none());
    let file = fixture(3, &[0, 1, 3, 1000], &[], 3000, 30000);
    for end in 0..file.len() {
        assert!(parse(file[..end].to_vec()).is_none());
    }
    for extra in [
        file[309..].to_vec(),
        tag(*b"mdat", b"xx"),
        tag(*b"moof", &[]),
        [words(&[1]), b"moov".to_vec(), vec![255; 8]].concat(),
    ] {
        assert!(parse([file.clone(), extra].concat()).is_none());
    }
}

struct Protected(Cursor<Vec<u8>>);

impl Read for Protected {
    fn read(&mut self, data: &mut [u8]) -> std::io::Result<usize> {
        let pos = self.0.position();
        assert!(pos >= 309 || pos + data.len() as u64 <= 8);
        self.0.read(data)
    }
}

impl Seek for Protected {
    fn seek(&mut self, seek: SeekFrom) -> std::io::Result<u64> {
        self.0.seek(seek)
    }
}

#[test]
fn reads_headers_without_reading_movie_payload() {
    let file = fixture(3, &[0, 2, 1, 800, 2, 900], &[], 2600, 30000);
    let mut source = Protected(Cursor::new(file));
    assert_eq!(
        read(&mut source, false).map(|clock| clock.duration_us),
        Some(86_666)
    );
}

fn early_audio(
    base: u32,
    duration: u32,
    sample: u32,
    order: [u32; 4],
) -> Result<Vec<u8>, &'static str> {
    let offsets: Vec<u32> = [0, 4]
        .into_iter()
        .chain(order.into_iter().flat_map(|x| [1, base + x]))
        .collect();
    let mut file = fixture(4, &[0, 1, 4, sample], &offsets, duration, 30_000);
    let mut a = fixture(3, &[0, 1, 3, 1024], &[], 3072, 30_000);
    for (before, after) in [(*b"vide", *b"soun"), (*b"avc1", *b"mp4a")] {
        let start = a
            .windows(4)
            .position(|k| k == before)
            .ok_or("fixture box")?;
        a[start..start + 4].copy_from_slice(&after);
    }
    let at = a
        .windows(4)
        .position(|x| x == b"trak")
        .ok_or("fixture track")?
        - 4;
    file.extend_from_slice(&a[at..]);
    let len = file.len() - 309;
    file[309..313].copy_from_slice(
        &u32::try_from(len)
            .map_err(|_| "fixture length")?
            .to_be_bytes(),
    );
    Ok(file)
}

#[test]
fn positive_reordered_avc_with_earlier_audio_counts_the_origin_once() -> Result<(), &'static str> {
    for d in [5756, 5757] {
        let file = early_audio(1757, d, 1000, [1000, 2000, 0, 1000])?;
        let result = read(&mut Cursor::new(file), true).ok_or("MF timing")?;
        assert_eq!(
            result.video,
            [Span {
                start: 91900,
                end: 225_233
            }]
        );
        assert_eq!(
            result.audio,
            [Span {
                start: 0,
                end: 102_400
            }]
        );
        assert_eq!(result.duration_us, 225_233);
    }
    Ok(())
}

#[test]
fn reject_torn_grids_duplicates_and_false_early_audio() -> Result<(), &'static str> {
    for (d, order) in [
        (5755, [1000, 2000, 0, 1000]),
        (5758, [1000, 2000, 0, 1000]),
        (5756, [1000, 2001, 0, 1000]),
        (5756, [1000, 1999, 0, 1000]),
        (5756, [1000, 1000, 0, 1000]),
        (5756, [1000, 3000, 0, 1000]),
    ] {
        let file = early_audio(1757, d, 1000, order)?;
        assert!(read(&mut Cursor::new(file), true).is_none());
    }
    let only_video = fixture(
        4,
        &[0, 1, 4, 1000],
        &[0, 4, 1, 2757, 1, 3757, 1, 1757, 1, 2757],
        5756,
        30_000,
    );
    assert!(parse(only_video).is_none());
    Ok(())
}

#[test]
fn positive_reordered_avc_never_needs_a_signed_or_high_bit_offset() -> Result<(), &'static str> {
    let shifted = |maximum: u32, version: u8| -> Result<Option<FileClock>, &'static str> {
        let base = maximum - 2000;
        let mut file = early_audio(base, base + 4000, 1000, [1000, 2000, 0, 1000])?;
        for kind in [*b"mvhd", *b"mdhd"] {
            let at = file
                .windows(4)
                .position(|k| k == kind)
                .ok_or("fixture offset")?
                + 16;
            file[at..at + 4].copy_from_slice(&60_000u32.to_be_bytes());
        }
        let audio = file
            .windows(4)
            .rposition(|k| k == b"mdhd")
            .ok_or("fixture offset")?
            + 16;
        file[audio..audio + 4].copy_from_slice(&60_000u32.to_be_bytes());
        let ct = file
            .windows(4)
            .position(|k| k == b"ctts")
            .ok_or("fixture offset")?
            + 4;
        file[ct] = version;
        Ok(read(&mut Cursor::new(file), true))
    };
    let max = i32::MAX.cast_unsigned();
    assert!(shifted(max, 0)?.is_some());
    assert!(shifted(max + 1, 0)?.is_none());
    assert!(shifted(3757, 1)?.is_none());
    Ok(())
}

#[test]
fn restored_clock_requires_the_original_streams_and_the_exact_latest_end() {
    let mut clock = FileClock {
        video: vec![
            Span {
                start: 1_000,
                end: 40_000,
            },
            Span {
                start: 50_000,
                end: 80_000,
            },
        ],
        audio: vec![Span {
            start: 0,
            end: 90_000,
        }],
        duration_us: 90_000,
    };
    assert!(clock.valid(true));
    assert!(!clock.valid(false));
    clock.duration_us = 80_000;
    assert!(!clock.valid(true));
    clock.audio.clear();
    assert!(clock.valid(false));
    assert!(!clock.valid(true));
    clock.video[1].start = 39_999;
    assert!(!clock.valid(false));
    clock.video[1].start = 80_000;
    assert!(!clock.valid(false));
    clock.video[1] = Span {
        start: 50_000,
        end: super::MAX_US,
    };
    clock.duration_us = super::MAX_US;
    assert!(clock.valid(false));
    clock.video[1].end += 1;
    clock.duration_us += 1;
    assert!(!clock.valid(false));
    clock.video.clear();
    assert!(!clock.valid(false));
}

#[test]
fn movie_header_rejects_unknown_versions_and_truncated_wide_time() {
    let wide = words(&[1 << 24, 0, 0, 0, 0, 30_000, 1, 77]);
    assert_eq!(super::header(&wide), Some((30_000, (1u64 << 32) + 77)));
    assert_eq!(super::header(&wide[..wide.len() - 1]), None);
    let unknown = words(&[2 << 24, 0, 0, 30_000, 1, 30_000, 1, 77]);
    assert_eq!(super::header(&unknown), None);
}
