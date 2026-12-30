//! Short recording markers at the visible corners of one captured window.

use crate::capture::coordinates::PhysicalRect;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Corner {
    pub(super) x: i32,
    pub(super) y: i32,
    pub(super) side: i32,
    right: bool,
    bottom: bool,
}

impl Corner {
    pub(super) fn around(rect: PhysicalRect, dpi: u32) -> Option<[Self; 4]> {
        if dpi == 0 {
            return None;
        }
        // Keep the center of the stroke on the window edge. The two-pixel
        // inset remains visible when the window reaches a monitor boundary.
        let side = i32::try_from((dpi.clamp(96, 384) + 2) / 4).ok()?;
        let pad = (side + 4) / 8;
        if rect.width.min(rect.height) < u32::try_from(2 * side).ok()? {
            return None;
        }
        let left = rect.x.checked_sub(pad)?;
        let top = rect.y.checked_sub(pad)?;
        let end = rect
            .right_exclusive()
            .ok()?
            .checked_add(pad)?
            .checked_sub(side)?;
        let lower = rect
            .bottom_exclusive()
            .ok()?
            .checked_add(pad)?
            .checked_sub(side)?;
        Some(
            [(false, false), (true, false), (false, true), (true, true)].map(|(right, bottom)| {
                Self {
                    x: if right { end } else { left },
                    y: if bottom { lower } else { top },
                    side,
                    right,
                    bottom,
                }
            }),
        )
    }

    pub(super) fn pixels(self) -> Vec<[u8; 4]> {
        (0..self.side)
            .flat_map(|row| {
                (0..self.side).map(move |col| {
                    let x = if self.right { self.side - 1 - col } else { col };
                    let y = if self.bottom {
                        self.side - 1 - row
                    } else {
                        row
                    };
                    pixel(x, y, self.side)
                })
            })
            .collect()
    }
}

// Opaque BGRA with a black transparent key. Never key the dark outline.
// A 4 by 4 sample grid smooths the curved elbow and the rounded ends once,
// when the indicator appears. Nothing is rasterized on the video frame path.
fn pixel(x: i32, y: i32, side: i32) -> [u8; 4] {
    let mut color = [0_u16; 4];
    for u in [1, 3, 5, 7] {
        for v in [1, 3, 5, 7] {
            let a = (x * 8 + u) * 24;
            let b = (y * 8 + v) * 24;
            let center = 11 * 8 * side;
            let cap = 21 * 8 * side;
            let dx = a.clamp(center, cap) - a;
            let dy = b.clamp(center, cap) - b;
            let d2 = dx * dx + dy * dy;
            let unit = 8 * side;
            let within = |stroke: i32| {
                let low = (8 - stroke) * unit;
                let high = (8 + stroke) * unit;
                if a.max(b) > cap {
                    let across = a.min(b) - 3 * unit;
                    let along = a.max(b) - cap;
                    across * across + along * along <= (stroke * unit).pow(2)
                } else {
                    (low * low..=high * high).contains(&d2)
                }
            };
            let sample: [u16; 4] = if within(1) {
                [255, 193, 188, 255]
            } else if within(2) {
                [39, 28, 27, 255]
            } else {
                continue;
            };
            for (sum, component) in color.iter_mut().zip(sample) {
                *sum += component;
            }
        }
    }
    let samples = color[3] / 255;
    if samples < 8 {
        [0; 4]
    } else {
        color.map(|sum| u8::try_from((sum + samples / 2) / samples).unwrap_or(u8::MAX))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corners_are_symmetric_and_leave_the_middle_clear() -> Result<(), &'static str> {
        for dpi in [96, 120, 144, 192, 384] {
            let frame = PhysicalRect {
                x: -360,
                y: 40,
                width: 480,
                height: 280,
            };
            let [tl, tr, bl, br] = Corner::around(frame, dpi).ok_or("geometry")?;
            assert_eq!(tl.x, bl.x);
            assert_eq!(tr.x, br.x);
            assert_eq!(tl.y, tr.y);
            assert_eq!(bl.y, br.y);
            assert_eq!(tl.x + tr.x + tl.side, -240);
            assert_eq!(tl.y + bl.y + tl.side, 360);
            assert!(tl.x + tl.side < tr.x && tl.y + tl.side < bl.y);
            let pixels = tl.pixels();
            let side = usize::try_from(tl.side).map_err(|_| "side")?;
            let right = tr.pixels();
            let bottom = bl.pixels();
            let opposite = br.pixels();
            assert_eq!(pixels.len(), side * side);
            assert_eq!(pixels[0], [0; 4]);
            assert_eq!(pixels[pixels.len() - 1], [0; 4]);
            assert!(pixels.iter().any(|p| p[3] == 255));
            for (index, px) in pixels.iter().enumerate() {
                let x = index % side;
                let y = index / side;
                assert_eq!(*px, right[(y + 1) * side - x - 1]);
                assert_eq!(*px, bottom[(side - 1 - y) * side + x]);
                assert_eq!(*px, opposite[pixels.len() - 1 - index]);
                assert!(px[..3].iter().all(|c| *c <= px[3]));
            }
        }
        Ok(())
    }

    #[test]
    fn small_or_unverified_windows_do_not_get_a_frame() {
        let area = PhysicalRect {
            x: 0,
            y: 0,
            width: 300,
            height: 200,
        };
        assert!(Corner::around(area, 0).is_none());
        for rect in [
            PhysicalRect { width: 24, ..area },
            PhysicalRect { height: 8, ..area },
            PhysicalRect {
                x: i32::MIN,
                ..area
            },
            PhysicalRect {
                y: i32::MAX,
                ..area
            },
            PhysicalRect {
                x: i32::MAX - 300,
                ..area
            },
        ] {
            assert!(Corner::around(rect, 96).is_none());
        }
    }
}
