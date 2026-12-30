//! Presentation intervals of unedited, finalized Media Foundation files.
//! The caller owns the file and must separately verify its identity and payload.

use boxes::{Fields, u32_at, u64_at};
use std::io::{Read, Seek};

mod boxes;
mod tables;
#[cfg(test)]
mod tests;

const MAX_US: u64 = 12 * 60 * 60 * 1_000_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Span {
    pub start: u64,
    pub end: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FileClock {
    pub video: Vec<Span>,
    pub audio: Vec<Span>,
    pub duration_us: u64,
}

fn duration(data: &[u8], narrow: usize, wide: usize) -> Option<u64> {
    let ticks = match data.first()? {
        0 => u64::from(u32_at(data, narrow)?),
        1 => u64_at(data, wide)?,
        _ => return None,
    };
    (ticks > 0).then_some(ticks)
}

fn header(data: &[u8]) -> Option<(u32, u64)> {
    let ticks = duration(data, 16, 24)?;
    let rate = u32_at(data, if data[0] == 0 { 12 } else { 20 })?;
    (rate != 0).then_some((rate, ticks))
}

fn track(raw: &[u8], movie_rate: u32, with_audio: bool) -> Option<(bool, Vec<Span>, u64)> {
    let parts = Fields::parse(raw, &[b"tkhd", b"mdia"])?;
    let ticks = duration(parts.get(*b"tkhd")?, 20, 28)?;
    let mdia = Fields::parse(parts.get(*b"mdia")?, &[b"mdhd", b"hdlr", b"minf"])?;
    let video = match mdia.get(*b"hdlr")?.get(8..12)? {
        b"vide" => true,
        b"soun" => false,
        _ => return None,
    };
    let (rate, media_ticks) = header(mdia.get(*b"mdhd")?)?;
    // The movie duration can differ by one movie tick after timescale conversion.
    let left = u128::from(ticks) * u128::from(rate);
    let right = u128::from(media_ticks) * u128::from(movie_rate);
    if left.abs_diff(right) > u128::from(rate) {
        return None;
    }
    let info = Fields::parse(mdia.get(*b"minf")?, &[b"vmhd", b"smhd", b"dinf", b"stbl"])?;
    let tables = Fields::parse(
        info.get(*b"stbl")?,
        &[
            b"stsd", b"stts", b"ctts", b"stsc", b"stsz", b"stco", b"co64", b"stss", b"sgpd",
            b"sbgp",
        ],
    )?;
    let description = tables.get(*b"stsd")?;
    let codec = if video { b"avc1" } else { b"mp4a" };
    if u32_at(description, 4)? != 1 {
        return None;
    }
    let entry = Fields::parse(description.get(8..)?, &[codec])?.get(*codec)?;
    if entry.get(6..8)? != [0, 1] {
        return None;
    }
    Some((
        video,
        tables::coverage(&tables, video, rate, media_ticks, with_audio)?,
        ticks,
    ))
}

pub(super) fn read(input: &mut (impl Read + Seek), with_audio: bool) -> Option<FileClock> {
    let data = boxes::movie(input)?;
    let movie = Fields::parse(&data, &[b"mvhd", b"trak", b"udta", b"free"])?;
    let (rate, ticks) = header(movie.get(*b"mvhd")?)?;
    let mut video = None;
    let mut audio = None;
    let mut longest = 0;
    for raw in movie.tracks() {
        let (is_video, spans, end) = track(raw, rate, with_audio)?;
        let slot = if is_video { &mut video } else { &mut audio };
        if slot.replace(spans).is_some() {
            return None;
        }
        longest = longest.max(end);
    }
    if ticks != longest || audio.is_some() != with_audio {
        return None;
    }
    let video = video?;
    let audio = audio.unwrap_or_default();
    let duration_us = video
        .last()?
        .end
        .max(audio.last().map_or(0, |span| span.end));
    Some(FileClock {
        video,
        audio,
        duration_us,
    })
}

impl FileClock {
    pub(super) fn valid(&self, sound: bool) -> bool {
        let intervals = |runs: &[Span]| {
            runs.len() <= 256
                && runs
                    .iter()
                    .all(|span| span.start < span.end && span.end <= MAX_US)
                && runs.windows(2).all(|pair| pair[0].end < pair[1].start)
        };
        !self.video.is_empty()
            && intervals(&self.video)
            && intervals(&self.audio)
            && self.audio.is_empty() != sound
            && self.duration_us
                == self
                    .video
                    .last()
                    .map_or(0, |span| span.end)
                    .max(self.audio.last().map_or(0, |span| span.end))
    }
}
