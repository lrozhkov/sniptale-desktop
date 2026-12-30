use super::boxes::{Fields, u32_at};
use super::{MAX_US, Span};

struct Runs<'a> {
    rows: std::slice::Iter<'a, [u8; 8]>,
    remaining: u32,
    value: i64,
    signed: bool,
}

impl<'a> Runs<'a> {
    fn new(data: &'a [u8], allow_signed: bool, samples: u32) -> Option<Self> {
        let version = u32_at(data, 0)?;
        if version != 0 && !(allow_signed && version == 1 << 24) {
            return None;
        }
        let count = u32_at(data, 4)?;
        let (rows, rest) = data.get(8..)?.as_chunks::<8>();
        if count == 0 || count > samples || count as usize != rows.len() || !rest.is_empty() {
            return None;
        }
        Some(Self {
            rows: rows.iter(),
            remaining: 0,
            value: 0,
            signed: version != 0,
        })
    }

    fn load(&mut self) -> Option<()> {
        if self.remaining == 0 {
            let row = self.rows.next()?;
            self.remaining = u32_at(row, 0)?;
            let value = u32_at(row, 4)?;
            self.value = if self.signed {
                i64::from(value.cast_signed())
            } else {
                i64::from(value)
            };
        }
        (self.remaining != 0).then_some(())
    }

    fn complete(&self) -> bool {
        self.remaining == 0 && self.rows.len() == 0
    }
}

fn us(ticks: i64, rate: u32) -> Option<u64> {
    let value = u64::try_from(
        i128::from(ticks)
            .checked_mul(1_000_000)?
            .div_euclid(rate.into()),
    )
    .ok()?;
    (value <= MAX_US).then_some(value)
}

fn samples(tables: &Fields<'_>, video: bool) -> Option<u32> {
    let sizes = tables.get(*b"stsz")?;
    let count = u32_at(sizes, 8)?;
    let limit = if video {
        60 * 43_200 + 1
    } else {
        100 * 43_200 + 2
    };
    if count == 0 || count > limit || u32_at(sizes, 0)? != 0 {
        return None;
    }
    let bytes = if u32_at(sizes, 4)? == 0 {
        count as usize * 4
    } else {
        0
    };
    (sizes.len() == 12 + bytes).then_some(count)
}

/// Each intersection contains adjacent packets with a fixed duration and offset.
/// This keeps a constant-rate track with no reordering in one span.
pub(super) fn coverage(
    tables: &Fields<'_>,
    video: bool,
    rate: u32,
    duration: u64,
    with_audio: bool,
) -> Option<Vec<Span>> {
    let total = samples(tables, video)?;
    let mut left = total;
    let mut decode = Runs::new(tables.get(*b"stts")?, false, left)?;
    let mut offsets = match tables.get(*b"ctts") {
        Some(table) => Runs::new(table, true, left)?,
        None => Runs {
            rows: [].iter(),
            remaining: left,
            value: 0,
            signed: false,
        },
    };
    let mut spans = Vec::new();
    let mut dts = 0i64;
    let mut step = None;
    let mut base = i64::MAX;
    while left > 0 {
        decode.load()?;
        offsets.load()?;
        let n = decode.remaining.min(offsets.remaining);
        let first = *step.get_or_insert(decode.value);
        if first != decode.value {
            step = Some(0);
        }
        base = base.min(offsets.value);
        if decode.value <= 0 || n > left {
            return None;
        }
        let start = us(dts.checked_add(offsets.value)?, rate)?;
        dts = dts.checked_add(decode.value.checked_mul(n.into())?)?;
        let end = us(dts.checked_add(offsets.value)?, rate)?;
        if start >= end {
            return None;
        }
        spans.try_reserve(1).ok()?;
        spans.push(Span { start, end });
        decode.remaining -= n;
        offsets.remaining -= n;
        left -= n;
    }
    if !decode.complete() || !offsets.complete() {
        return None;
    }
    let sum = u64::try_from(dts).ok()?;
    if sum.abs_diff(duration) > 1 {
        if !video || !with_audio || base <= 0 || step? <= 0 {
            return None;
        }
        let end = sum.checked_add(u64::try_from(base).ok()?)?;
        if end != duration && end - 1 != duration {
            return None;
        }
        exact_presentation(tables.get(*b"ctts")?, total, step?, base)?;
    }
    spans.sort_unstable_by_key(|s| s.start);
    let mut merged: Vec<Span> = Vec::new();
    for span in spans {
        if let Some(last) = merged.last_mut()
            && span.start <= last.end
        {
            last.end = last.end.max(span.end);
        } else {
            if merged.len() == 256 {
                return None;
            }
            merged.push(span);
        }
    }
    Some(merged)
}

/// Earlier AAC can make an unedited video header include the first composition
/// offset. Prove a bijection of presentation slots before any rounding or merging.
fn exact_presentation(data: &[u8], count: u32, step: i64, base: i64) -> Option<()> {
    let mut offsets = Runs::new(data, false, count)?;
    let mut slots = Vec::new();
    slots.try_reserve_exact(count as usize).ok()?;
    slots.resize(count as usize, false);
    for i in 0..count {
        offsets.load()?;
        // Both readers can represent every v0 displacement in this range.
        i32::try_from(offsets.value).ok()?;
        let distance = offsets.value.checked_sub(base)?;
        if distance < 0 || distance % step != 0 {
            return None;
        }
        let index = i64::from(i).checked_add(distance / step)?.checked_sub(1)?;
        let slot = slots.get_mut(usize::try_from(index).ok()?)?;
        if *slot {
            return None;
        }
        *slot = true;
        offsets.remaining -= 1;
    }
    offsets.complete().then_some(())
}
