// SPDX-License-Identifier: GPL-3.0-or-later
//! The limits of a screenshot (m6-plan 3 の 56; CP-M6-0's J-3557; inferred): the picture's
//! size, checked before anything is allocated ([`PictureSize::of`], at the largest scale
//! that fits: [`PictureSize::fit`]), and the bytes the shots
//! under way hold while their outputs are read back and their pictures composed
//! ([`InFlight`]). A shot past either is refused: the caller's D-Bus error.
//!
//! A window shot of `kokectl screenshot window` (judgment-log 149.7, plan D9) has limits of
//! its own: its picture is at most half a screenshot's pixels ([`WINDOW_MAX_PIXELS`]:
//! [`PictureSize::of_window`], and at the request the estimate of its frame:
//! [`PictureSize::of_window_frame`]), and the window shots under way hold their bytes in the
//! shots' [`InFlight`] and in one of their own capped at [`WINDOW_IN_FLIGHT`]
//! ([`InFlight::capped`]), so that the other shots always keep half of theirs.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use koke_geom::{GlobalLogical, Rect};

/// The longest side of a picture, in pixels.
pub(crate) const MAX_SIDE: u64 = 16_384;
/// The most pixels of a picture (256 MiB in RGBA8).
pub(crate) const MAX_PIXELS: u64 = 64 * 1024 * 1024;
/// The most bytes the shots under way hold at once: their outputs' read back pixels and
/// their pictures.
pub(crate) const MAX_IN_FLIGHT: u64 = 512 * 1024 * 1024;
/// The most pixels of a window shot's picture: half a screenshot's (8192 by 4096; judgment-log
/// 149.7, plan D9, inferred).
pub(crate) const WINDOW_MAX_PIXELS: u64 = MAX_PIXELS / 2;
/// The most bytes the window shots under way hold at once (their read back pixels and their
/// pictures), within [`MAX_IN_FLIGHT`]: half of it, so that the other shots keep the other half
/// (judgment-log 149.7, plan D9, inferred).
pub(crate) const WINDOW_IN_FLIGHT: u64 = 256 * 1024 * 1024;
/// The bytes of one RGBA8 pixel (a picture's, and an output's read back).
const PIXEL_BYTES: u64 = 4;

/// A shot past one of the limits.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub(crate) enum LimitError {
    /// A side of the picture is past [`MAX_SIDE`] (or not a number of pixels at all).
    #[error("the picture would be {width}x{height} pixels: a side is over {MAX_SIDE}")]
    Side { width: f64, height: f64 },
    /// The picture has more than `most` pixels ([`MAX_PIXELS`]; a window shot's
    /// [`WINDOW_MAX_PIXELS`]).
    #[error("the picture would be {pixels} pixels: over {most}")]
    Pixels { pixels: u64, most: u64 },
    /// The shot would take the bytes the shots under way hold past `most` ([`MAX_IN_FLIGHT`];
    /// the window shots' [`WINDOW_IN_FLIGHT`]).
    #[error("the screenshots under way would hold {bytes} bytes: over {most}")]
    InFlight { bytes: u64, most: u64 },
}

/// The size of a picture within the limits, in pixels.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct PictureSize {
    pub(crate) width: u32,
    pub(crate) height: u32,
}

impl PictureSize {
    /// The size of `area` at `scale` pixels per logical pixel: on each side, the pixels whose
    /// centres lie in the area (the side at the scale, a half rounded down: a whole output
    /// whose logical extent was rounded up is its physical pixels), at least 1; past a limit,
    /// the error.
    pub(crate) fn of(area: Rect<i32, GlobalLogical>, scale: f64) -> Result<Self, LimitError> {
        let side = |logical: i32| (f64::from(logical) * scale - 0.5).ceil().max(1.0);
        let (width, height) = (side(area.width()), side(area.height()));
        let fits = |v: f64| v.is_finite() && v <= MAX_SIDE as f64;
        if !fits(width) || !fits(height) {
            return Err(LimitError::Side { width, height });
        }
        let size = Self {
            width: width as u32,
            height: height as u32,
        };
        let pixels = size.pixels();
        if pixels > MAX_PIXELS {
            return Err(LimitError::Pixels {
                pixels,
                most: MAX_PIXELS,
            });
        }
        Ok(size)
    }

    /// A window shot's picture of `width` by `height` pixels (the drawn extent of its layer:
    /// the exact check, before the layer is leased): within [`MAX_SIDE`] on a side and
    /// [`WINDOW_MAX_PIXELS`]; past them (or a side under one pixel), the error.
    pub(crate) fn of_window(width: i32, height: i32) -> Result<Self, LimitError> {
        let side = |v: i32| {
            u32::try_from(v)
                .ok()
                .filter(|&v| (1..=MAX_SIDE).contains(&u64::from(v)))
        };
        let (Some(w), Some(h)) = (side(width), side(height)) else {
            return Err(LimitError::Side {
                width: f64::from(width),
                height: f64::from(height),
            });
        };
        let size = Self {
            width: w,
            height: h,
        };
        let pixels = size.pixels();
        if pixels > WINDOW_MAX_PIXELS {
            return Err(LimitError::Pixels {
                pixels,
                most: WINDOW_MAX_PIXELS,
            });
        }
        Ok(size)
    }

    /// The request's estimate of a window shot's picture: its frame of `width` by `height`
    /// logical pixels (its geometry and its decoration's insets, which may be fractional:
    /// never its shadow's reach) at `scale`, each side rounded down once scaled (never more
    /// than the drawn extent, so the estimate refuses only a frame already past the window's
    /// limits: [`Self::of_window`]; what the shadow adds is the exact check's).
    pub(crate) fn of_window_frame(width: f64, height: f64, scale: f64) -> Result<Self, LimitError> {
        let side = |logical: f64| (logical * scale).floor().max(1.0);
        let (w, h) = (side(width), side(height));
        let fits = |v: f64| v.is_finite() && v <= MAX_SIDE as f64;
        if !fits(w) || !fits(h) {
            return Err(LimitError::Side {
                width: w,
                height: h,
            });
        }
        Self::of_window(w as i32, h as i32)
    }

    /// The largest of `scales` (the outputs' under `area`) whose picture of `area` is within
    /// the limits, and that picture's size (R-X32-3: a desktop of mixed scales too wide at
    /// its largest is taken at a smaller one); past them at every one (or without one), the
    /// largest's error.
    pub(crate) fn fit(
        area: Rect<i32, GlobalLogical>,
        scales: impl IntoIterator<Item = f64>,
    ) -> Result<(f64, Self), LimitError> {
        let mut scales: Vec<f64> = scales.into_iter().collect();
        scales.sort_by(|a, b| b.total_cmp(a));
        let mut largest = None;
        for scale in scales {
            match Self::of(area, scale) {
                Ok(size) => return Ok((scale, size)),
                Err(e) => {
                    largest.get_or_insert(e);
                }
            }
        }
        Err(largest.unwrap_or(LimitError::Side {
            width: f64::NAN,
            height: f64::NAN,
        }))
    }

    /// Its pixels.
    pub(crate) fn pixels(self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }

    /// Its bytes in RGBA8.
    pub(crate) fn bytes(self) -> u64 {
        self.pixels() * PIXEL_BYTES
    }
}

/// The bytes of an output's read back pixels of `width` by `height` (RGBA8 rows), saturated.
pub(crate) fn readback_bytes(width: i32, height: i32) -> u64 {
    let side = |v: i32| u64::try_from(v).unwrap_or(0);
    side(width)
        .saturating_mul(side(height))
        .saturating_mul(PIXEL_BYTES)
}

/// The bytes the shots under way hold, shared by the loop that starts them and the threads
/// that compose and write their pictures, within their most ([`MAX_IN_FLIGHT`] by default).
#[derive(Clone, Debug)]
pub(crate) struct InFlight {
    held: Arc<AtomicU64>,
    most: u64,
}

impl Default for InFlight {
    fn default() -> Self {
        Self::capped(MAX_IN_FLIGHT)
    }
}

impl InFlight {
    /// No bytes held, and at most `most` held at once (the window shots' own:
    /// [`WINDOW_IN_FLIGHT`]).
    pub(crate) fn capped(most: u64) -> Self {
        Self {
            held: Arc::default(),
            most,
        }
    }

    /// Holds `bytes` more for a shot, unless that takes them past its most.
    pub(crate) fn reserve(&self, bytes: u64) -> Result<Held, LimitError> {
        let mut now = self.held.load(Ordering::Acquire);
        loop {
            let total = now.saturating_add(bytes);
            if total > self.most {
                return Err(LimitError::InFlight {
                    bytes: total,
                    most: self.most,
                });
            }
            match self
                .held
                .compare_exchange_weak(now, total, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => {
                    return Ok(Held {
                        of: self.clone(),
                        bytes,
                    });
                }
                Err(seen) => now = seen,
            }
        }
    }

    /// The bytes held now.
    #[cfg(test)]
    pub(crate) fn bytes(&self) -> u64 {
        self.held.load(Ordering::Acquire)
    }
}

/// The bytes one shot holds of an [`InFlight`], given back when it is dropped (the shot
/// ended, or its picture was written).
#[derive(Debug)]
pub(crate) struct Held {
    of: InFlight,
    bytes: u64,
}

impl Drop for Held {
    fn drop(&mut self) {
        self.of.held.fetch_sub(self.bytes, Ordering::AcqRel);
    }
}

#[cfg(test)]
mod tests {
    use koke_geom::{Point, Size};

    use super::*;

    fn rect(w: i32, h: i32) -> Rect<i32, GlobalLogical> {
        Rect::new(Point::new(-3, 7), Size::new(w, h).unwrap()).unwrap()
    }

    /// The size is the area at the scale, each side rounded (a half down) and at least 1.
    #[test]
    fn the_size_is_the_area_at_the_scale() {
        let size = |w, h, scale| PictureSize::of(rect(w, h), scale).map(|s| (s.width, s.height));
        assert_eq!(size(100, 50, 1.0), Ok((100, 50)));
        assert_eq!(size(100, 50, 2.0), Ok((200, 100)));
        assert_eq!(size(3, 3, 1.5), Ok((4, 4)), "4.5: a half rounded down");
        assert_eq!(size(1, 1, 0.25), Ok((1, 1)));
        assert_eq!(size(101, 7, 1.5), Ok((151, 10)));
        assert_eq!(size(7, 3, 1.25), Ok((9, 4)), "8.75 and 3.75 rounded");
    }

    /// m6-plan 3 の 56 ("the outputs' physical pixels"): the picture's pixels are those whose
    /// centres lie in the area, so that a whole output whose logical extent was rounded up
    /// (2560 pixels at 1.5: 1707 logical, 2560.5 at 1.5) is as many pixels as it has, not one
    /// more past its edge (which no output shows: transparent).
    #[test]
    fn a_whole_output_at_a_fractional_scale_is_its_physical_pixels() {
        let size = |w, h| PictureSize::of(rect(w, h), 1.5).map(|s| (s.width, s.height));
        assert_eq!(size(1707, 960), Ok((2560, 1440)), "2560x1440 at 1.5");
        assert_eq!(size(1504, 1003), Ok((2256, 1504)), "2256x1504 at 1.5");
        assert_eq!(size(1280, 720), Ok((1920, 1080)));
    }

    /// m6-plan 3 の 56: a side of 16,384 pixels is the longest; 16,385 is refused, at any
    /// scale (here 16, the largest).
    #[test]
    fn the_longest_side_is_16384() {
        assert_eq!(
            PictureSize::of(rect(16_384, 1), 1.0),
            Ok(PictureSize {
                width: 16_384,
                height: 1
            })
        );
        assert_eq!(
            PictureSize::of(rect(1, 1024), 16.0).map(|s| s.height),
            Ok(16_384)
        );
        for (w, h, scale) in [(16_385, 1, 1.0), (1, 16_385, 1.0), (1025, 1, 16.0)] {
            assert!(
                matches!(
                    PictureSize::of(rect(w, h), scale),
                    Err(LimitError::Side { .. })
                ),
                "{w}x{h} at {scale}"
            );
        }
        assert!(matches!(
            PictureSize::of(rect(i32::MAX, 1), 16.0),
            Err(LimitError::Side { .. })
        ));
    }

    /// R-X32-3 (CP-M6-4's second run): a desktop of mixed scales whose picture is past the
    /// limits at its largest scale (three 4K outputs at 1 beside one at 2: 26,880 pixels
    /// wide) is taken at the largest scale of its outputs' that it fits at (1: 13,440); the
    /// scales' order does not matter; past the limits at every one, the error is the
    /// largest's.
    #[test]
    fn a_picture_past_the_limits_at_its_largest_scale_is_taken_at_a_smaller_one() {
        let fit = |w, h, scales: &[f64]| {
            PictureSize::fit(rect(w, h), scales.iter().copied())
                .map(|(scale, s)| (scale, s.width, s.height))
        };
        assert_eq!(
            fit(3 * 3_840 + 1_920, 2_160, &[1.0, 2.0]),
            Ok((1.0, 13_440, 2_160))
        );
        assert_eq!(
            fit(3 * 3_840 + 1_920, 2_160, &[2.0, 1.0, 1.0]),
            Ok((1.0, 13_440, 2_160))
        );
        assert_eq!(fit(8_000, 1_000, &[1.0, 2.0]), Ok((2.0, 16_000, 2_000)));
        assert_eq!(
            fit(5_000, 4_000, &[1.0, 1.5, 2.0]),
            Ok((1.5, 7_500, 6_000)),
            "2 is past the pixels"
        );
        assert_eq!(
            fit(16_385, 1, &[1.0, 2.0]),
            Err(LimitError::Side {
                width: 32_770.0,
                height: 2.0
            })
        );
        assert!(
            matches!(fit(10, 10, &[]), Err(LimitError::Side { .. })),
            "no scale: no number of pixels"
        );
    }

    /// m6-plan 3 の 56: 64 Mi pixels (16,384 by 4,096) is the most; one row more is refused.
    #[test]
    fn the_most_pixels_are_64_mi() {
        let edge = PictureSize::of(rect(16_384, 4_096), 1.0).expect("at the limit");
        assert_eq!(edge.pixels(), MAX_PIXELS);
        assert_eq!(edge.bytes(), 256 * 1024 * 1024);
        assert_eq!(
            PictureSize::of(rect(16_384, 4_097), 1.0),
            Err(LimitError::Pixels {
                pixels: 16_384 * 4_097,
                most: MAX_PIXELS
            })
        );
        assert_eq!(
            PictureSize::of(rect(8_193, 8_192), 1.0),
            Err(LimitError::Pixels {
                pixels: 8_193 * 8_192,
                most: MAX_PIXELS
            })
        );
    }

    /// m6-plan 3 の 56: the shots under way hold at most 512 MiB; a shot past it is refused
    /// and holds nothing, and what a shot held is given back when it is dropped.
    #[test]
    fn the_shots_under_way_hold_at_most_512_mib() {
        let in_flight = InFlight::default();
        let first = in_flight.reserve(MAX_IN_FLIGHT - 10).expect("within");
        assert_eq!(
            in_flight.reserve(11).map(|_| ()),
            Err(LimitError::InFlight {
                bytes: MAX_IN_FLIGHT + 1,
                most: MAX_IN_FLIGHT
            })
        );
        assert_eq!(
            in_flight.bytes(),
            MAX_IN_FLIGHT - 10,
            "the refused holds nothing"
        );
        let second = in_flight.reserve(10).expect("to the limit");
        assert_eq!(in_flight.bytes(), MAX_IN_FLIGHT);
        drop(first);
        assert_eq!(in_flight.bytes(), 10);
        let shared = in_flight.clone();
        let third = std::thread::spawn(move || shared.reserve(MAX_IN_FLIGHT - 10).map(|_| ()))
            .join()
            .expect("the thread");
        assert_eq!(third, Ok(()), "held and given back on another thread");
        drop(second);
        assert_eq!(in_flight.bytes(), 0);
        assert!(matches!(
            in_flight.reserve(u64::MAX),
            Err(LimitError::InFlight { .. })
        ));
    }

    /// Judgment-log 149.7 (plan D9 [R22]): a window shot's picture is at most half a
    /// screenshot's pixels (32 Mi: 8192 by 4096, or 16,384 by 2048), and 16,384 on a side.
    #[test]
    fn a_window_picture_is_at_most_half_the_pixels_of_a_screenshot() {
        let size = |w, h| PictureSize::of_window(w, h).map(|s| (s.width, s.height));
        assert_eq!(size(8_192, 4_096), Ok((8_192, 4_096)), "at the limit");
        assert_eq!(WINDOW_MAX_PIXELS, 8_192 * 4_096);
        assert_eq!(size(16_384, 2_048), Ok((16_384, 2_048)));
        assert_eq!(size(1, 1), Ok((1, 1)));
        assert_eq!(
            size(8_192, 4_097),
            Err(LimitError::Pixels {
                pixels: 8_192 * 4_097,
                most: WINDOW_MAX_PIXELS
            })
        );
        assert_eq!(
            size(16_384, 2_049),
            Err(LimitError::Pixels {
                pixels: 16_384 * 2_049,
                most: WINDOW_MAX_PIXELS
            })
        );
        for (w, h) in [(16_385, 1), (1, 16_385), (0, 10), (10, -1)] {
            assert!(
                matches!(PictureSize::of_window(w, h), Err(LimitError::Side { .. })),
                "{w}x{h}"
            );
        }
    }

    /// Judgment-log 149.7 (plan D9 [R22]): at the request, a window shot is refused only for a
    /// frame already past the window's limits at its scale, each side rounded down (the drawn
    /// extent is never smaller): what its shadow reaches past it is the exact check's. 149.11:
    /// a fractional side is scaled before it is rounded.
    #[test]
    fn the_request_estimate_refuses_only_a_frame_already_past_them() {
        let estimate =
            |w, h, scale| PictureSize::of_window_frame(w, h, scale).map(|s| (s.width, s.height));
        assert_eq!(
            estimate(4_096.0, 2_048.0, 2.0),
            Ok((8_192, 4_096)),
            "at the limit"
        );
        assert!(matches!(
            estimate(4_096.0, 2_049.0, 2.0),
            Err(LimitError::Pixels { .. })
        ));
        assert_eq!(
            estimate(101.0, 7.0, 1.5),
            Ok((151, 10)),
            "151.5 and 10.5 rounded down"
        );
        assert_eq!(
            estimate(5_461.0, 2_731.0, 1.5),
            Ok((8_191, 4_096)),
            "8191.5 and 4096.5: within, though rounded up it would not be"
        );
        assert_eq!(
            estimate(100.2, 50.5, 2.0),
            Ok((200, 101)),
            "a frame of fractional insets: 200.4 and 101 rounded down once scaled \
             (never rounded up first: 202 would pass the drawn extent of 201)"
        );
        assert_eq!(estimate(8_192.0, 4_096.0, 1.0), Ok((8_192, 4_096)));
        assert!(
            matches!(
                PictureSize::of_window(8_192 + 2 * 40, 4_096 + 2 * 40),
                Err(LimitError::Pixels { .. })
            ),
            "the same frame with a shadow's reach of 40 is past them once drawn"
        );
        assert_eq!(estimate(0.0, 0.0, 1.0), Ok((1, 1)), "at least one pixel");
        for (w, h, scale) in [(16_385.0, 1.0, 1.0), (1.0, 8_193.0, 2.0)] {
            assert!(
                matches!(
                    PictureSize::of_window_frame(w, h, scale),
                    Err(LimitError::Side { .. })
                ),
                "{w}x{h} at {scale}"
            );
        }
    }

    /// Judgment-log 149.7 (plan D9 [R22]): the window shots under way hold their bytes in the
    /// shots' counter and in their own, capped at 256 MiB: a window shot that would take
    /// their own past it is refused (and holds nothing), while an output shot's 300 MiB
    /// still fits in the shots' 512 MiB beside them.
    #[test]
    fn window_shots_hold_at_most_their_share_of_the_bytes_in_flight() {
        const MIB: u64 = 1024 * 1024;
        let shots = InFlight::default();
        let windows = InFlight::capped(WINDOW_IN_FLIGHT);
        let window = (
            windows
                .reserve(200 * MIB)
                .expect("within the window shots' share"),
            shots.reserve(200 * MIB).expect("within the shots'"),
        );
        assert_eq!(
            windows.reserve(100 * MIB).map(|_| ()),
            Err(LimitError::InFlight {
                bytes: 300 * MIB,
                most: WINDOW_IN_FLIGHT
            })
        );
        assert_eq!(windows.bytes(), 200 * MIB, "the refused holds nothing");
        let output = shots.reserve(300 * MIB).expect("an output shot still fits");
        assert_eq!(shots.bytes(), 500 * MIB);
        drop(window);
        assert_eq!((windows.bytes(), shots.bytes()), (0, 300 * MIB));
        let to_the_cap = windows.reserve(WINDOW_IN_FLIGHT).expect("to its cap");
        drop((output, to_the_cap));
        assert_eq!((windows.bytes(), shots.bytes()), (0, 0));
    }

    #[test]
    fn readback_bytes_are_rgba8_rows() {
        assert_eq!(readback_bytes(1920, 1080), 1920 * 1080 * 4);
        assert_eq!(readback_bytes(-1, 5), 0);
    }
}
