// SPDX-License-Identifier: GPL-3.0-or-later
//! The window of the pattern tests: a test client's toplevel showing the 64x48
//! `ShmContents::Pattern` buffer (no two neighbouring pixels alike), and the picture it
//! must make on the screen.

use std::fmt;
use std::time::Duration;

use kokewm_core::testkit::client::{
    ClientToplevel, PATTERN_OFFSET, PATTERN_STRIDE, ShmContents, TestClient, pattern_byte,
};

use crate::deadline::poll;
use crate::image::{Rect, RgbImage};
use crate::kokewm::Kokewm;

/// The pattern buffer's size in pixels.
pub(crate) const BUFFER: (u32, u32) = (64, 48);
/// The corner [`PatternWindow::damage_corner`] rewrites (buffer pixels).
const CORNER: Rect = Rect {
    x: 0,
    y: 0,
    w: 8,
    h: 8,
};
/// kokeWM's clear colour: the screen outside every window.
pub(crate) const BACKGROUND: [u8; 3] = [0, 0, 0];
const TIMEOUT: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(10);

/// A mapped pattern window.
pub(crate) struct PatternWindow {
    client: TestClient,
    toplevel: ClientToplevel,
    /// [`Self::damage_corner`] calls since the pattern was last committed whole.
    rewrites: usize,
}

impl PatternWindow {
    /// Connects to `kokewm`, maps the pattern with `buffer_scale`, and waits for a frame
    /// callback after it (kokewm then presented it, or presents it next).
    ///
    /// # Panics
    /// If kokewm does not configure the window or answer the frame callback within 10 s.
    pub(crate) fn open(kokewm: &Kokewm, buffer_scale: i32) -> Self {
        Self::open_with(kokewm, |_| buffer_scale)
    }

    /// Like [`Self::open`], drawn at the scale kokewm's output advertises (`wl_output.scale`)
    /// as a real client draws; returns that scale too.
    ///
    /// # Panics
    /// Also if kokewm advertised no output scale.
    pub(crate) fn open_at_output_scale(kokewm: &Kokewm) -> (Self, i32) {
        let mut scale = 0;
        let window = Self::open_with(kokewm, |client| {
            scale = client
                .output_scale()
                .expect("kokewm advertises its output's scale");
            scale
        });
        (window, scale)
    }

    fn open_with(kokewm: &Kokewm, buffer_scale: impl FnOnce(&TestClient) -> i32) -> Self {
        let mut client = kokewm.connect();
        let toplevel = client.create_toplevel().expect("a toplevel");
        let mut window = Self {
            client,
            toplevel,
            rewrites: 0,
        };
        window.until("the pattern window is configured", |c, t| {
            c.is_configured(t)
        });
        let buffer_scale = buffer_scale(&window.client);
        window
            .client
            .set_buffer_scale(toplevel, buffer_scale)
            .expect("the buffer scale");
        window
            .client
            .ack_configure_and_attach_shm(toplevel, ShmContents::Pattern)
            .expect("the pattern commit");
        window.wait_for_frame();
        window
    }

    /// Requests a frame callback and waits until it is done.
    ///
    /// # Panics
    /// If it is not done within 10 s.
    pub(crate) fn wait_for_frame(&mut self) {
        let before = self.client.frames_done(self.toplevel);
        self.client
            .request_frame(self.toplevel)
            .expect("a frame request");
        self.until("a frame callback of the pattern window", |c, t| {
            c.frames_done(t) > before
        });
    }

    /// Commits new contents in an 8x8 corner, without a frame request: the client inverts
    /// its whole buffer but damages only the corner, so the corner alone changes on the
    /// screen (see [`Self::picture`]).
    pub(crate) fn damage_corner(&mut self) {
        let Rect { x, y, w, h } = CORNER;
        let rect = [x, y, w, h].map(|v| i32::try_from(v).expect("a small rect"));
        self.client
            .rewrite(self.toplevel, rect)
            .expect("the rewrite");
        self.client.roundtrip_blocking().expect("a round trip");
        self.rewrites += 1;
    }

    /// Commits the pattern again in a new buffer, all of it damaged, without a frame
    /// request: kokewm draws the window anew.
    pub(crate) fn commit_again(&mut self) {
        self.client
            .attach_shm(self.toplevel, ShmContents::Pattern)
            .expect("the new buffer");
        self.client.roundtrip_blocking().expect("a round trip");
        self.rewrites = 0;
    }

    /// The picture the window shows at buffer scale 1 once kokewm has drawn its last
    /// commit: the pattern ([`expected`]), its corner inverted after an odd number of
    /// [`Self::damage_corner`] calls.
    pub(crate) fn picture(&self) -> RgbImage {
        let pattern = expected();
        let inverted = self.rewrites % 2 == 1;
        RgbImage::from_fn(BUFFER.0, BUFFER.1, |x, y| {
            let pixel = pattern.pixel(x, y);
            let in_corner = (CORNER.x..CORNER.x + CORNER.w).contains(&x)
                && (CORNER.y..CORNER.y + CORNER.h).contains(&y);
            if inverted && in_corner {
                pixel.map(|c| !c)
            } else {
                pixel
            }
        })
    }

    fn until(&mut self, what: &str, done: impl Fn(&TestClient, ClientToplevel) -> bool) {
        let toplevel = self.toplevel;
        let client = &mut self.client;
        let reached = poll(TIMEOUT, POLL, || {
            client
                .roundtrip_blocking()
                .unwrap_or_else(|e| panic!("{what}: the connection to kokewm failed: {e:?}"));
            done(client, toplevel).then_some(())
        });
        assert!(reached.is_some(), "{what}: not within {TIMEOUT:?}");
    }
}

/// What a capture shows, as a screen oracle judges it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Shown {
    /// What the oracle waits for: for the pattern oracles, the picture pixel for pixel,
    /// and nothing else ([`shows_exactly`]).
    Exact,
    /// Something is drawn, but not what the oracle waits for.
    Partial,
    /// Nothing is drawn: the screen is all background.
    Black,
}

impl Shown {
    /// How `screen` shows `expected` at the origin.
    pub(crate) fn of(screen: &RgbImage, expected: &RgbImage) -> Self {
        Self::judged(screen, shows_exactly(screen, expected, (0, 0)))
    }

    /// `screen` as judged by an oracle that `accepted` it or not.
    pub(crate) fn judged(screen: &RgbImage, accepted: bool) -> Self {
        if accepted {
            Self::Exact
        } else if screen.bounding_box(BACKGROUND).is_none() {
            Self::Black
        } else {
            Self::Partial
        }
    }
}

impl fmt::Display for Shown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Exact => "exact",
            Self::Partial => "partial",
            Self::Black => "black",
        })
    }
}

/// True if `screen` shows `expected` at `at`, pixel for pixel, and draws nothing beyond
/// what `expected` draws (its pixels that are not [`BACKGROUND`]).
pub(crate) fn shows_exactly(screen: &RgbImage, expected: &RgbImage, at: (u32, u32)) -> bool {
    let drawn = expected.bounding_box(BACKGROUND).map(|r| Rect {
        x: r.x + at.0,
        y: r.y + at.1,
        ..r
    });
    screen.diff_at(expected, at).is_exact() && screen.bounding_box(BACKGROUND) == drawn
}

/// The pattern as the screen shows it pixel for pixel: the colour bytes of its ARGB8888
/// pixels, drawn premultiplied over kokeWM's opaque black clear colour, which keeps them.
pub(crate) fn expected() -> RgbImage {
    RgbImage::from_fn(BUFFER.0, BUFFER.1, |x, y| {
        let at = (PATTERN_OFFSET + y as i32 * PATTERN_STRIDE + x as i32 * 4) as usize;
        let byte = |i: usize| pattern_byte(at + i);
        [byte(2), byte(1), byte(0)]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 160x120 screen of background with `picture` at `at`.
    fn screen_with(picture: &RgbImage, at: (u32, u32)) -> RgbImage {
        RgbImage::from_fn(160, 120, |x, y| {
            let inside = (at.0..at.0 + picture.width()).contains(&x)
                && (at.1..at.1 + picture.height()).contains(&y);
            if inside {
                picture.pixel(x - at.0, y - at.1)
            } else {
                BACKGROUND
            }
        })
    }

    #[test]
    fn a_capture_shows_the_pattern_exactly_partly_or_nothing() {
        let expected = expected();
        let exact = screen_with(&expected, (0, 0));
        assert_eq!(Shown::of(&exact, &expected), Shown::Exact);
        assert!(shows_exactly(&exact, &expected, (0, 0)));

        let shifted = screen_with(&expected, (1, 0));
        assert_eq!(Shown::of(&shifted, &expected), Shown::Partial);
        let stray = RgbImage::from_fn(160, 120, |x, y| {
            if (x, y) == (100, 100) {
                [1, 1, 1]
            } else {
                exact.pixel(x, y)
            }
        });
        assert_eq!(
            Shown::of(&stray, &expected),
            Shown::Partial,
            "a pixel drawn outside the window"
        );
        let blank = RgbImage::from_fn(160, 120, |_, _| BACKGROUND);
        assert_eq!(Shown::of(&blank, &expected), Shown::Black);
        assert_eq!(
            [Shown::Exact, Shown::Partial, Shown::Black].map(|s| s.to_string()),
            ["exact", "partial", "black"]
        );
    }

    /// A picture whose own background shows around what it draws (the debug invert's
    /// picture, say) is shown exactly where the screen draws what it draws, and nothing else.
    #[test]
    fn a_picture_with_background_margins_is_shown_with_its_margins() {
        let picture = RgbImage::from_fn(10, 6, |x, y| {
            if (2..8).contains(&x) && (1..5).contains(&y) {
                [x as u8 + 1, y as u8 + 1, 7]
            } else {
                BACKGROUND
            }
        });
        let exact = screen_with(&picture, (3, 2));
        assert!(shows_exactly(&exact, &picture, (3, 2)));
        assert!(!shows_exactly(&exact, &picture, (4, 2)));

        let with = |at: (u32, u32)| {
            RgbImage::from_fn(160, 120, |x, y| {
                if (x, y) == at {
                    [1, 1, 1]
                } else {
                    exact.pixel(x, y)
                }
            })
        };
        assert!(
            !shows_exactly(&with((3, 2)), &picture, (3, 2)),
            "a pixel drawn in the picture's margin"
        );
        assert!(
            !shows_exactly(&with((100, 100)), &picture, (3, 2)),
            "a pixel drawn outside the picture"
        );
    }

    #[test]
    fn any_oracle_judges_a_capture_by_whether_it_accepts_it() {
        let drawn = screen_with(&expected(), (1, 0));
        let blank = RgbImage::from_fn(160, 120, |_, _| BACKGROUND);
        assert_eq!(Shown::judged(&drawn, true), Shown::Exact);
        assert_eq!(
            Shown::judged(&blank, true),
            Shown::Exact,
            "an oracle that waits for a cleared screen"
        );
        assert_eq!(Shown::judged(&drawn, false), Shown::Partial);
        assert_eq!(Shown::judged(&blank, false), Shown::Black);
    }
}
