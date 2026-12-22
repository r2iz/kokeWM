// SPDX-License-Identifier: GPL-3.0-or-later
//! M1b T4, the brightness gate (plan 6.2's limits, frozen at P0; G6 runs it before S4): the
//! HDR scenes of S4's `s4-hdr` runs, drawn by the TTY mode on the real GPU into the 10-bit
//! buffers of a `FakeScanout` at DP-2's mode, with DP-2's HDR choice (its EDID's luminance,
//! SDR white at 203 cd/m²), and read back by an independent device. In every scene:
//! - at most 5 % of the screen reaches PQ(1000 cd/m²) on any channel (within the GPU's one
//!   code: a 1000 cd/m² patch counts),
//! - the mean luminance (BT.2020's luminance of the light the codes decode to) is at most
//!   250 cd/m²,
//! - SDR content (the clients, the cursor, the pattern's solids within SDR's range) is no
//!   brighter than PQ(203 cd/m²) + 1 code on any channel.
//!
//! A full-screen SDR white window stands in for the clients (vkcube in `hdr-pattern`): the
//! brightest SDR content there is, under the whole pattern. The built-in arrow
//! (`cursor::arrow`: white with a black outline) stands in for the cursor, over the window
//! where the pattern leaves it free (ADR-009 decision 4; M3-0 Z17), composited though the
//! chain has a cursor plane (decision 1; M5a's C1, m5b-plan H3). The comparison strip is
//! part of the pattern. The switch's black frame, still on the screen once KMS holds HDR10,
//! is read back as 8 bits and is black on every channel (an 8-bit frame scanned out as PQ
//! reaches 10000 cd/m²).

use std::time::Duration;

use koke_color::TransferFunction;
use koke_geom::Point;
use koke_gpu::testing::{GpuTestEnv, SecondDevice};
use koke_render::reference::Image10;
use smithay::backend::allocator::{Buffer as _, Fourcc};

use super::{LIMITS, Session, hdr};
use crate::backend::tty::color::ConnectorColor as _;
use crate::elements::scene::{SceneOverlay, SceneSnapshot};
use crate::input::InputEvent;
use crate::output::drm::ScanoutChain as _;
use crate::testkit::client::{ShmContents, TestClient};
use crate::testkit::fake_cursor::FakeCursorTheme;
use crate::testkit::fake_scanout::FakePlanes;
use crate::vk_smithay::formats::fourcc_to_gpu;
use crate::vk_smithay::testing::{read_back, read_image};

/// DP-2's mode (S3), at scale 1 as S4 runs it: the pattern's layout as S4 shows it.
const DP2_MODE: (i32, i32) = (3840, 2160);
/// The light that at most [`BRIGHT_SHARE`] of the screen may reach, in cd/m².
const BRIGHT: f64 = 1000.0;
/// The share of the screen that may reach [`BRIGHT`].
const BRIGHT_SHARE: f64 = 0.05;
/// The highest mean luminance of a frame, in cd/m².
const MEAN_LUMINANCE: f64 = 250.0;
/// SDR white on S4's HDR outputs, in cd/m² (the default).
const SDR_WHITE: f64 = 203.0;
/// The GPU's PQ encode is within one code of koke-color's (plan 6.2); the gate counts that
/// code against the scene.
const TOLERANCE: u16 = 1;
/// The luminance of BT.2020 linear light (ITU-R BT.2020, table 4).
const BT2020_LUMINANCE: [f64; 3] = [0.2627, 0.6780, 0.0593];
/// Where the cursor's tip goes: in the left third, which the pattern leaves to the white
/// window, far from the corners.
const CURSOR_AT: (usize, usize) = (640, 1080);
/// The cursor's size: the default, in logical pixels, physical ones at scale 1.
const CURSOR_SIZE: u32 = 24;

/// The 10-bit code of PQ for `nits` cd/m².
fn pq_code(nits: f64) -> u16 {
    let code = TransferFunction::Pq.encode(nits / TransferFunction::PQ_PEAK.get()) * 1023.0;
    code.round() as u16
}

/// A frame read back: the red, green and blue codes of each pixel, rows top-down.
struct Shown {
    width: usize,
    height: usize,
    codes: Vec<[u16; 3]>,
}

impl Shown {
    /// The frame on the screen of `s`, as `second` reads it: a 10-bit frame.
    fn on_screen(s: &mut Session, second: &SecondDevice) -> Self {
        // Not kept: a buffer the test holds would outlive the exit.
        let buffer = s.chain().on_screen().expect("a frame on the screen");
        let code = buffer.format().code;
        assert!(
            matches!(code, Fourcc::Xrgb2101010 | Fourcc::Argb2101010),
            "a 10-bit frame: {code}"
        );
        let size = buffer.size();
        let width = u32::try_from(size.w).expect("a positive width");
        let height = u32::try_from(size.h).expect("a positive height");
        let image = Image10 {
            width,
            height,
            stride: width * 4,
            format: fourcc_to_gpu(code),
            bytes: read_back(second, &buffer),
        };
        let codes = (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .map(|(x, y)| {
                let [r, g, b, _] = image.rgba(x, y);
                [r, g, b]
            })
            .collect();
        Self {
            width: width as usize,
            height: height as usize,
            codes,
        }
    }

    /// The codes of pixel (x, y).
    fn at(&self, x: usize, y: usize) -> [u16; 3] {
        self.codes[y * self.width + x]
    }

    /// The four corner pixels.
    fn corners(&self) -> [(usize, usize); 4] {
        let (right, bottom) = (self.width - 1, self.height - 1);
        [(0, 0), (right, 0), (0, bottom), (right, bottom)]
    }

    /// The share of the pixels that reach [`BRIGHT`] on any channel (within the GPU's
    /// tolerance).
    fn bright_share(&self) -> f64 {
        let bright = pq_code(BRIGHT) - TOLERANCE;
        let n = self
            .codes
            .iter()
            .filter(|c| c.iter().any(|&v| v >= bright))
            .count();
        n as f64 / self.codes.len() as f64
    }

    /// The mean luminance of the frame in cd/m²: each code decoded by PQ to BT.2020 linear
    /// light, weighted by BT.2020's luminance coefficients.
    fn mean_luminance(&self) -> f64 {
        self.mean(|light| (0..3).map(|i| BT2020_LUMINANCE[i] * light[i]).sum())
    }

    /// The frame-average light level of CTA-861.3 (what MaxFALL bounds): the mean of each
    /// pixel's brightest channel, in cd/m². Recorded, not limited.
    fn mean_brightest_channel(&self) -> f64 {
        self.mean(|light| light.into_iter().fold(0.0, f64::max))
    }

    /// The mean of `of` over the pixels' light (BT.2020 linear, cd/m²).
    fn mean(&self, of: impl Fn([f64; 3]) -> f64) -> f64 {
        let nits: Vec<f64> = (0..=1023)
            .map(|c| {
                TransferFunction::Pq.decode(f64::from(c) / 1023.0) * TransferFunction::PQ_PEAK.get()
            })
            .collect();
        let sum: f64 = self
            .codes
            .iter()
            .map(|c| of(c.map(|code| nits[usize::from(code)])))
            .sum();
        sum / self.codes.len() as f64
    }

    /// The highest code of any channel of the pixels that `keep` keeps.
    fn max_code(&self, keep: impl Fn(usize) -> bool) -> u16 {
        self.codes
            .iter()
            .enumerate()
            .filter(|(i, _)| keep(*i))
            .flat_map(|(_, c)| *c)
            .max()
            .expect("a pixel")
    }

    /// The limits that hold everywhere: the share at or above [`BRIGHT`], the mean
    /// luminance, and SDR content (the pixels `sdr` keeps) at most PQ(SDR white) + 1.
    fn assert_limits(&self, scene: &str, sdr: &[bool]) {
        let (share, mean) = (self.bright_share(), self.mean_luminance());
        // What a scene measures (seen with `--no-capture`).
        eprintln!(
            "{scene}: {:.3} % at or above {BRIGHT} cd/m², mean luminance {mean:.1} cd/m² \
             (frame-average light level {:.1} cd/m²)",
            share * 100.0,
            self.mean_brightest_channel()
        );
        assert!(
            share <= BRIGHT_SHARE,
            "{scene}: {:.3} % of the screen at or above {BRIGHT} cd/m²",
            share * 100.0
        );
        assert!(
            mean <= MEAN_LUMINANCE,
            "{scene}: a mean luminance of {mean:.1} cd/m²"
        );
        let highest = self.max_code(|i| sdr[i]);
        assert!(
            highest <= pq_code(SDR_WHITE) + 1,
            "{scene}: SDR content up to code {highest}, above PQ({SDR_WHITE}) + 1 = {}",
            pq_code(SDR_WHITE) + 1
        );
    }
}

/// Which pixels show SDR content only: those that no solid of the session's debug scene
/// with a color outside SDR's range (blend space 0 to 1) reaches, with a pixel's margin
/// around each.
fn sdr_pixels(s: &mut Session, width: usize, height: usize) -> Vec<bool> {
    let id = s.head().id;
    let frame = s
        .app
        .runtime
        .state()
        .output_frame(id)
        .expect("the output's frame");
    let mut snapshot = SceneSnapshot::default();
    s.app.debug.add_to(&mut snapshot, &frame, Duration::ZERO);
    let mut sdr = vec![true; width * height];
    for overlay in &snapshot.overlays {
        let SceneOverlay::Solid(solid) = overlay else {
            continue;
        };
        if solid
            .color
            .components()
            .iter()
            .all(|c| (0.0..=1.0).contains(c))
        {
            continue;
        }
        // The output is at the origin at scale 1: logical pixels are physical ones.
        let r = solid.rect;
        let span = |from: f64, to: f64, n: usize| {
            let from = (from.floor() - 1.0).max(0.0) as usize;
            let to = ((to.ceil() + 1.0).max(0.0) as usize).min(n);
            from..to
        };
        for y in span(r.top(), r.bottom(), height) {
            for x in span(r.left(), r.right(), width) {
                sdr[y * width + x] = false;
            }
        }
    }
    sdr
}

/// Whether the 8-bit frame on the screen of `s`, as `second` reads it, is black on every
/// color channel.
fn black_8bit_frame_on_screen(s: &mut Session, second: &SecondDevice) -> bool {
    // Not kept: a buffer the test holds would outlive the exit.
    let buffer = s.chain().on_screen().expect("a frame on the screen");
    assert_eq!(buffer.format().code, Fourcc::Xrgb8888, "an 8-bit frame");
    let image = read_image(second, &buffer);
    (0..image.height).all(|y| (0..image.width).all(|x| image.rgba(x, y)[..3] == [0, 0, 0]))
}

/// Maps a window of `client` that shows opaque white over the whole output, and waits until
/// a frame drawn after it is on the screen.
fn show_white_window(s: &mut Session, client: &mut TestClient) {
    let toplevel = client.create_toplevel().expect("a toplevel");
    s.until(client, "the toplevel is configured", |_, c| {
        c.is_configured(toplevel)
    });
    let queued = s.queued();
    let (width, height) = DP2_MODE;
    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::White { width, height })
        .expect("the buffer commit");
    // The frames drawn after the commit show the window: the last of them is on the screen
    // once it has flipped (nothing else asks for frames).
    s.until(
        client,
        "a frame with the window is on the screen",
        |s, _| s.queued() > queued && !s.flip_pending(),
    );
}

/// Shows the built-in arrow (the session's cursor theme has no cursor) with its tip at
/// [`CURSOR_AT`] on the output, over what is there, and waits until a frame drawn with it is
/// on the screen. The chain has a cursor plane, as DP-2's on the A770 does (M5a's C1): on
/// the HDR output the arrow is composited all the same (ADR-009 decision 1, the plane
/// policy's `HdrOutput`; m5b-plan H3), so the gate reads the arrow the tile drew.
fn show_the_arrow(s: &mut Session, client: &mut TestClient) {
    s.chain().set_planes(FakePlanes {
        cursor: true,
        ..FakePlanes::default()
    });
    s.app
        .runtime
        .state_mut()
        .use_cursor_images(Box::new(FakeCursorTheme::with(&[])), CURSOR_SIZE);
    let output = s.head().id;
    let queued = s.queued();
    let (x, y) = CURSOR_AT;
    s.app.on_input(InputEvent::PointerMotionAbsolute {
        output,
        at: Point::new(x as f64, y as f64),
        time_us: 1_000,
    });
    s.until(
        client,
        "a frame with the cursor is on the screen",
        |s, _| s.queued() > queued && !s.flip_pending(),
    );
}

/// ADR-009 decision 1 on the HDR output (m5b-plan H3): the frame on the screen has no cursor
/// on the cursor plane, though the chain has one; the arrow read back is the composited one.
fn assert_the_cursor_is_composited(s: &mut Session, scene: &str) {
    assert!(
        s.chain().cursor_plane().is_some(),
        "{scene}: a cursor plane"
    );
    assert_eq!(
        s.chain().on_screen_cursor(),
        None,
        "{scene}: the cursor is composited on HDR"
    );
}

/// Whether the cursor's black outline is on the screen: code 0 on every channel somewhere
/// in the arrow's square from its tip (a pixel's margin around it).
fn cursor_outline_shown(shown: &Shown) -> bool {
    let (x, y) = CURSOR_AT;
    let edge = CURSOR_SIZE as usize;
    (y - 1..y + edge + 1).any(|y| (x - 1..x + edge + 1).any(|x| shown.at(x, y) == [0, 0, 0]))
}

/// The pixels at `points` show the white window: PQ(SDR white) on every channel.
fn assert_white_at(shown: &Shown, scene: &str, points: &[(usize, usize)]) {
    let white = pq_code(SDR_WHITE);
    for &(x, y) in points {
        let codes = shown.at(x, y);
        assert!(
            codes.iter().all(|&c| c.abs_diff(white) <= TOLERANCE),
            "{scene}: ({x}, {y}) shows {codes:?}, not the white window's PQ({SDR_WHITE}) = {white}"
        );
    }
}

/// `hdr-pattern`: HDR10 from the start, the pattern (PQ steps, the primaries, the grays and
/// the comparison strip) and the cursor over a full-screen SDR white window. Its brightest
/// step holds the highest PQ code; the cursor is SDR content.
#[test]
fn the_pattern_and_the_cursor_over_a_white_window_keep_the_brightness_limits() {
    let env = GpuTestEnv::new("the_pattern_and_the_cursor_over_a_white_window");
    let second = env.second_device();
    let mut s = Session::start_on(
        &["--tty-hdr", "on", "--debug-hdr-pattern"],
        LIMITS,
        DP2_MODE,
    );
    s.first_frame();
    let mut client = s.connect();
    show_white_window(&mut s, &mut client);
    show_the_arrow(&mut s, &mut client);

    let shown = Shown::on_screen(&mut s, &second);
    let sdr = sdr_pixels(&mut s, shown.width, shown.height);

    assert_eq!(*s.app.kms.written(), hdr());
    let (x, y) = CURSOR_AT;
    assert!(
        sdr[y * shown.width + x],
        "the cursor is among the SDR content"
    );
    shown.assert_limits("hdr-pattern", &sdr);
    assert!(shown.bright_share() > 0.0, "the pattern's bright parts");
    assert_eq!(
        shown.max_code(|_| true),
        1023,
        "the 10000 cd/m² step holds the highest code"
    );
    assert!(cursor_outline_shown(&shown), "the cursor's black outline");
    assert_the_cursor_is_composited(&mut s, "hdr-pattern");
    // Neither the pattern (over the right two thirds) nor the cursor reaches the bottom-left
    // corner.
    let [_, _, bottom_left, _] = shown.corners();
    assert_white_at(&shown, "hdr-pattern", &[bottom_left]);
    s.end();
    drop(second);
    env.finish();
}

/// `hdr-toggle` as it switches to HDR: the black frame on the screen when KMS takes HDR10,
/// then the pattern alone, drawn by the switch's first frame.
#[test]
fn the_pattern_after_a_switch_to_hdr_keeps_the_brightness_limits() {
    let env = GpuTestEnv::new("the_pattern_after_a_switch_to_hdr");
    let second = env.second_device();
    let mut s = Session::start_on(
        &["--debug-hdr-pattern", "--tty-hdr-toggle", "100ms"],
        LIMITS,
        DP2_MODE,
    );
    s.first_frame();
    assert!(
        !black_8bit_frame_on_screen(&mut s, &second),
        "the SDR pattern before the switch"
    );
    s.until_app("KMS holds HDR10", |s| *s.app.kms.written() == hdr());
    assert_eq!(
        s.screen_format(),
        Fourcc::Xrgb8888,
        "the switch's black frame, flipped before the Apply"
    );
    assert!(
        black_8bit_frame_on_screen(&mut s, &second),
        "the frame on the screen as KMS takes PQ is black"
    );
    s.until_app("the switch to HDR is done and its frame flipped", |s| {
        !s.head().hdr.held()
            && *s.app.kms.written() == hdr()
            && !s.flip_pending()
            && matches!(s.screen_format(), Fourcc::Xrgb2101010 | Fourcc::Argb2101010)
    });

    let shown = Shown::on_screen(&mut s, &second);
    let sdr = sdr_pixels(&mut s, shown.width, shown.height);

    shown.assert_limits("hdr-toggle", &sdr);
    assert!(shown.bright_share() > 0.0, "the pattern's bright parts");
    assert_eq!(shown.max_code(|_| true), 1023);
    s.end();
    drop(second);
    env.finish();
}

/// ADR-009 decision 4. `hdr-roundtrip` and `leftover-make` with a client, and
/// `hdr-pattern`'s client and cursor alone: a full-screen SDR white window under the cursor
/// is SDR content everywhere, at SDR white, and the cursor's black outline is on the screen
/// (the window covers the four corners, so the whole screen: its only black pixels are the
/// cursor's).
#[test]
fn a_white_window_and_the_cursor_stay_at_sdr_white() {
    let env = GpuTestEnv::new("a_white_window_and_the_cursor_stay_at_sdr_white");
    let second = env.second_device();
    let mut s = Session::start_on(&["--tty-hdr", "on"], LIMITS, DP2_MODE);
    s.first_frame();
    let mut client = s.connect();
    show_white_window(&mut s, &mut client);
    show_the_arrow(&mut s, &mut client);

    let shown = Shown::on_screen(&mut s, &second);

    let everywhere = vec![true; shown.codes.len()];
    shown.assert_limits("the clients and the cursor", &everywhere);
    assert_eq!(shown.bright_share(), 0.0);
    assert_white_at(&shown, "the clients and the cursor", &shown.corners());
    let darkest = shown
        .codes
        .iter()
        .map(|c| c.iter().copied().max().expect("three channels"))
        .min()
        .expect("a pixel");
    assert_eq!(darkest, 0, "the cursor's black outline");
    assert!(cursor_outline_shown(&shown), "the black is the cursor's");
    assert_the_cursor_is_composited(&mut s, "the clients and the cursor");
    s.end();
    drop(second);
    env.finish();
}
