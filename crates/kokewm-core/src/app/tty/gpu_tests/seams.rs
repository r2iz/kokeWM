// SPDX-License-Identifier: GPL-3.0-or-later
//! M2 B6 (m2-plan 2.1's 6, 6.3): L3 goldens of two heads side by side, DP-2 on the left and
//! DP-4 on the right, each a `FakeScanout` that the TTY mode draws into on the real GPU, read
//! back by an independent device and compared pixel for pixel.
//!
//! - The seam at each scale from 1.0 to 2.0, each once on the left head and once on the
//!   right, beside another scale: opaque white windows across the seam, ending at it and
//!   starting at it cover exactly the physical pixels of the golden tables, and nothing else
//!   shows. The tables are worked out by hand from ADR-012's rules: an output is as wide in
//!   the layout as its mode over its scale, rounded half away from zero, and the next output
//!   starts there; a window's surface origin snaps to the output's pixel grid (half away from
//!   zero), and its buffer covers its logical size times the scale from there. A window is
//!   cut at the output's edge: the left head shows it up to its last column, the right head
//!   from its first.
//! - A buffer drawn for the scale both heads share, across the seam: each head shows its
//!   texels one to one, the left head the columns before the seam and the right head the
//!   rest, so that together they show each column once.
//! - DP-2 at 3840x2160 and scale 1.5 beside DP-4: a 3840-wide buffer shown through its
//!   viewport at 2560x1440 fills DP-2 one texel per pixel, and nothing of it shows on DP-4.
//! - Last, the seam beside a head turned a quarter (transform 90), whose framebuffer holds its
//!   physical pixels turned as Smithay's renderers turn them (koke-geom's goldens).

mod ime_popup;

use std::collections::BTreeMap;
use std::path::Path;

use koke_geom::{Point, Rect};
use koke_gpu::testing::{GpuTestEnv, SecondDevice};
use koke_render::reference::{Image8, Tolerance, compare, diff_image, write_ppm};
use smithay::backend::allocator::Fourcc;

use super::{LIMITS, Session};
use crate::app::frame_counts::Attempt;
use crate::app::nested::HostAllocator;
use crate::app::policy::bridge::Effect;
use crate::app::redraw::DamageCause;
use crate::app::tty::outputs::HeadFacts;
use crate::backend::tty::output_choice::ConnectorFacts;
use crate::output::configure::HeadId;
use crate::testkit::client::{ShmContents, TestClient, pattern_byte};
use crate::testkit::fake_scanout::FakeScanout;
use crate::testkit::fake_tty::{dp2_connector, dp4_connector, mode_facts};
use crate::vk_smithay::testing::{image, image_from_bytes, read_image};
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

/// The left head: DP-2.
const LEFT: HeadId = HeadId(521);
/// The right head: DP-4.
const RIGHT: HeadId = HeadId(535);
/// The clear where no window is.
const BLACK: [u8; 4] = [0, 0, 0, 255];
/// An opaque white window.
const WHITE: [u8; 4] = [255; 4];

/// How `outputs.toml` drives a head: its one mode (as KMS scans it out), its scale and its
/// transform.
#[derive(Clone, Copy, Debug)]
struct Drive {
    mode: (u16, u16),
    scale: f64,
    transform: &'static str,
}

impl Drive {
    /// An untransformed head in `mode` at `scale`.
    const fn new(mode: (u16, u16), scale: f64) -> Self {
        Self {
            mode,
            scale,
            transform: "normal",
        }
    }

    /// The physical pixel that framebuffer pixel (x, y) shows: the inverse of the transform
    /// Smithay's renderers draw with (koke-geom's `golden_quarter_turn_rect`: a quarter turn
    /// takes framebuffer row y to physical column `height - 1 - y`, and column x to row x).
    fn physical(&self, x: u32, y: u32) -> (i32, i32) {
        let (x, y) = (x as i32, y as i32);
        match self.transform {
            "normal" => (x, y),
            "90" => (i32::from(self.mode.1) - 1 - y, x),
            other => panic!("no golden turns a head by {other}"),
        }
    }
}

/// A window of a golden: where its frame goes, its size (its buffer's, at buffer scale 1),
/// and the physical pixels each head shows it on (left, top, right and bottom edges, after
/// the head's transform), if any.
struct Placed {
    at: (f64, f64),
    size: (i32, i32),
    left: Option<[i32; 4]>,
    right: Option<[i32; 4]>,
}

/// Two heads, where the right one starts in the layout (the left one's rounded logical
/// width), and three white windows: across the seam, ending at it, and starting at it.
struct Golden {
    name: &'static str,
    left: Drive,
    right: Drive,
    seam: i32,
    windows: [Placed; 3],
}

/// The seam goldens: every scale from 1.0 to 2.0 by 0.25, once on each side. The left heads
/// at 1.5 (333 1/3 logical pixels wide, laid out as 333) and 1.75 (342 6/7, laid out as 343)
/// have no whole logical width, and their windows' origins fall between pixels (457.5,
/// 439.5, 551.25 and 530.25 physical pixels).
const GOLDENS: [Golden; 5] = [
    Golden {
        name: "1.0-2.0",
        left: Drive::new((320, 300), 1.0),
        right: Drive::new((400, 300), 2.0),
        seam: 320,
        windows: [
            Placed {
                at: (292.0, 16.0),
                size: (56, 32),
                left: Some([292, 16, 320, 48]),
                right: Some([0, 32, 56, 96]),
            },
            Placed {
                at: (280.0, 64.0),
                size: (40, 32),
                left: Some([280, 64, 320, 96]),
                right: None,
            },
            Placed {
                at: (320.0, 112.0),
                size: (40, 32),
                left: None,
                right: Some([0, 224, 80, 288]),
            },
        ],
    },
    Golden {
        name: "1.25-1.75",
        left: Drive::new((500, 300), 1.25),
        right: Drive::new((420, 300), 1.75),
        seam: 400,
        windows: [
            Placed {
                at: (372.0, 16.0),
                size: (56, 32),
                left: Some([465, 20, 500, 60]),
                right: Some([0, 28, 49, 84]),
            },
            Placed {
                at: (360.0, 64.0),
                size: (40, 32),
                left: Some([450, 80, 500, 120]),
                right: None,
            },
            Placed {
                at: (400.0, 112.0),
                size: (40, 32),
                left: None,
                right: Some([0, 196, 70, 252]),
            },
        ],
    },
    Golden {
        name: "1.5-1.0",
        left: Drive::new((500, 300), 1.5),
        right: Drive::new((320, 300), 1.0),
        seam: 333,
        windows: [
            Placed {
                at: (305.0, 16.0),
                size: (56, 32),
                left: Some([458, 24, 500, 72]),
                right: Some([0, 16, 28, 48]),
            },
            Placed {
                at: (293.0, 64.0),
                size: (40, 32),
                left: Some([440, 96, 500, 144]),
                right: None,
            },
            Placed {
                at: (333.0, 112.0),
                size: (40, 32),
                left: None,
                right: Some([0, 112, 40, 144]),
            },
        ],
    },
    Golden {
        name: "1.75-1.25",
        left: Drive::new((600, 300), 1.75),
        right: Drive::new((400, 300), 1.25),
        seam: 343,
        windows: [
            Placed {
                at: (315.0, 16.0),
                size: (56, 32),
                left: Some([551, 28, 600, 84]),
                right: Some([0, 20, 35, 60]),
            },
            Placed {
                at: (303.0, 64.0),
                size: (40, 32),
                left: Some([530, 112, 600, 168]),
                right: None,
            },
            Placed {
                at: (343.0, 112.0),
                size: (40, 32),
                left: None,
                right: Some([0, 140, 50, 180]),
            },
        ],
    },
    Golden {
        name: "2.0-1.5",
        left: Drive::new((640, 300), 2.0),
        right: Drive::new((480, 300), 1.5),
        seam: 320,
        windows: [
            Placed {
                at: (292.0, 16.0),
                size: (56, 32),
                left: Some([584, 32, 640, 96]),
                right: Some([0, 24, 42, 72]),
            },
            Placed {
                at: (280.0, 64.0),
                size: (40, 32),
                left: Some([560, 128, 640, 192]),
                right: None,
            },
            Placed {
                at: (320.0, 112.0),
                size: (40, 32),
                left: None,
                right: Some([0, 168, 60, 216]),
            },
        ],
    },
];

/// The seam beside a quarter-turned head: DP-4's 300x400 framebuffer shows 400x300 physical
/// pixels, 320x240 logical ones at 1.25.
const TURNED: Golden = Golden {
    name: "1.5-1.25-turned",
    left: Drive::new((600, 300), 1.5),
    right: Drive {
        mode: (300, 400),
        scale: 1.25,
        transform: "90",
    },
    seam: 400,
    windows: [
        Placed {
            at: (372.0, 16.0),
            size: (56, 32),
            left: Some([558, 24, 600, 72]),
            right: Some([0, 20, 35, 60]),
        },
        Placed {
            at: (360.0, 64.0),
            size: (40, 32),
            left: Some([540, 96, 600, 144]),
            right: None,
        },
        Placed {
            at: (400.0, 112.0),
            size: (40, 32),
            left: None,
            right: Some([0, 140, 50, 180]),
        },
    ],
};

/// `connector` with one mode, `width`x`height` at 60 Hz, and no EDID.
fn head(connector: ConnectorFacts, (width, height): (u16, u16)) -> HeadFacts {
    let connector = ConnectorFacts {
        modes: vec![mode_facts(width, height, 60_000, true)],
        ..connector
    };
    HeadFacts::read(connector, None)
}

/// `outputs.toml` driving DP-2 as `left` at the origin and DP-4 as `right` at `seam`.
fn outputs_toml(left: Drive, right: Drive, seam: i32) -> String {
    let entry = |connector: &str, d: Drive, x: i32| {
        format!(
            "[[output]]\nmatch = {{ connector = \"{connector}\" }}\nscale = {:?}\n\
             transform = \"{}\"\nposition = [{x}, 0]\n\n",
            d.scale, d.transform
        )
    };
    entry("DP-2", left, 0) + &entry("DP-4", right, seam)
}

/// A session driving DP-2 as `left` and DP-4 as `right` from `outputs.toml` in `dir`; the
/// right head starts at `seam`.
fn two_heads(dir: &Path, left: Drive, right: Drive, seam: i32) -> Session {
    std::fs::write(dir.join("outputs.toml"), outputs_toml(left, right, seam)).expect("written");
    let dir = dir.to_str().expect("a UTF-8 path");
    let heads = vec![
        head(dp2_connector(), left.mode),
        head(dp4_connector(), right.mode),
    ];
    let s = Session::start_heads(&["--config-dir", dir], LIMITS, heads);
    let driven = s.driven();
    assert_eq!(
        driven.keys().copied().collect::<Vec<_>>(),
        [LEFT, RIGHT],
        "both heads are driven"
    );
    let (x, y, ..) = s.layout(driven[&LEFT].0);
    assert_eq!((x, y), (0, 0), "the left head at the origin");
    let (x, y, ..) = s.layout(driven[&RIGHT].0);
    assert_eq!((x, y), (seam, 0), "the right head at the seam");
    s
}

/// The pixels of a [`ShmContents::SizedPattern`] buffer of `width` x `height`.
fn sized_pattern(width: u32, height: u32) -> Image8 {
    let stride = width * 4;
    let bytes = (0..(stride * height) as usize).map(pattern_byte).collect();
    image_from_bytes(width, height, stride, Fourcc::Argb8888, bytes)
}

/// The texel (x, y) of `texels` drawn over the black clear: its color channels (the buffer is
/// premultiplied).
fn over_black(texels: &Image8, x: u32, y: u32) -> [u8; 4] {
    let [r, g, b, _] = texels.rgba(x, y);
    [r, g, b, 255]
}

/// Compares what a head shows with what it should within `tol`; on a difference, leaves the
/// expected and actual images and their difference in `env`'s artifact directory.
fn assert_shows(env: &GpuTestEnv, what: &str, expected: &Image8, actual: &Image8, tol: Tolerance) {
    let Err(diff) = compare(expected, actual, tol) else {
        return;
    };
    let dir = env.artifact_dir();
    let diff_pixels = diff_image(expected, actual);
    for (name, img) in [
        ("expected", expected),
        ("actual", actual),
        ("diff", &diff_pixels),
    ] {
        let path = dir.join(format!("{what}-{name}.ppm"));
        if let Err(e) = write_ppm(&path, img) {
            eprintln!("{}: {e}", path.display());
        }
    }
    panic!(
        "{what}: the head shows other pixels: {diff:?}; see {}",
        dir.display()
    );
}

impl Session {
    /// The mapped windows' ids.
    fn mapped(&self) -> Vec<WindowId> {
        let world = self.app.runtime.state().windows().world();
        world.windows.iter().map(|w| w.id).collect()
    }

    /// Maps a window of `client` showing `contents` (through a viewport when `viewport` gives
    /// the buffer's source rectangle and the surface size), and moves its frame to `at`.
    fn place_window(
        &mut self,
        client: &mut TestClient,
        contents: ShmContents,
        viewport: Option<([f64; 4], (i32, i32))>,
        at: (f64, f64),
    ) -> WindowId {
        let known = self.mapped();
        let toplevel = client.create_toplevel().expect("a toplevel");
        self.until(client, "the toplevel is configured", |_, c| {
            c.is_configured(toplevel)
        });
        if let Some((source, size)) = viewport {
            client
                .set_viewport(toplevel, Some(source), Some(size))
                .expect("the viewport");
        }
        client
            .ack_configure_and_attach_shm(toplevel, contents)
            .expect("the buffer commit");
        self.until(client, "the window is mapped", |s, _| {
            s.mapped().len() > known.len()
        });
        let id = self
            .mapped()
            .into_iter()
            .find(|id| !known.contains(id))
            .expect("the new window");
        self.move_window(id, at);
        id
    }

    /// Moves window `id`'s frame to `at`, at its size, as a policy's place command does.
    fn move_window(&mut self, id: WindowId, at: (f64, f64)) {
        let state = self.app.runtime.state_mut();
        let world = state.windows().world();
        let view = world
            .windows
            .iter()
            .find(|w| w.id == id)
            .expect("the window");
        let rect = Rect::new(Point::new(at.0, at.1), view.rect.size()).expect("a frame");
        state.apply_effect(Effect::Wm(WmOp::Place(id, rect)));
    }

    /// The fake scanout chain of `head`.
    fn scanout(&mut self, head: HeadId) -> &mut FakeScanout<HostAllocator> {
        self.app
            .heads
            .get_mut(head)
            .expect("the head")
            .output
            .presenter_mut()
            .chain_mut()
            .inner_mut()
    }

    /// How many frames each head queued so far.
    fn queued_by_head(&mut self) -> BTreeMap<HeadId, usize> {
        self.app
            .heads
            .ids()
            .into_iter()
            .map(|head| (head, self.scanout(head).queued().len()))
            .collect()
    }

    /// Iterates until `changed`, the heads whose screens change, show a frame drawn after now:
    /// each of them queued another frame, and no head has a flip pending or anything left to
    /// draw.
    fn until_shown(&mut self, client: &mut TestClient, changed: &[HeadId]) {
        let before = self.queued_by_head();
        self.until_shown_since(client, changed, &before);
    }

    /// [`Self::until_shown`] for the frames queued since `before` (a [`Self::queued_by_head`]
    /// taken earlier): a frame queued in between counts.
    fn until_shown_since(
        &mut self,
        client: &mut TestClient,
        changed: &[HeadId],
        before: &BTreeMap<HeadId, usize>,
    ) {
        self.until(
            client,
            "the changed heads show a frame drawn since",
            |s, _| {
                let queued = s.queued_by_head();
                let drawn = changed.iter().all(|head| queued[head] > before[head]);
                drawn
                    && s.app.heads.ids().into_iter().all(|head| {
                        let h = s.app.heads.get_mut(head).expect("the head");
                        !h.output.presenter_mut().flip_pending() && !h.clock.has_work()
                    })
            },
        );
    }

    /// The frame on `head`'s screen, as `second` reads it.
    fn screen(&mut self, head: HeadId, second: &SecondDevice) -> Image8 {
        // Not kept: a buffer the test holds would outlive the exit.
        let buffer = self
            .scanout(head)
            .on_screen()
            .expect("a frame on the screen");
        read_image(second, &buffer)
    }
}

/// What a head driven as `drive` shows of white windows over its physical pixels `covered`:
/// its framebuffer, white where it holds a covered pixel and black elsewhere.
fn white_over_black(drive: Drive, covered: &[[i32; 4]]) -> Image8 {
    let (width, height) = (u32::from(drive.mode.0), u32::from(drive.mode.1));
    image(width, height, Fourcc::Xrgb8888, |x, y| {
        let (px, py) = drive.physical(x, y);
        let inside = |&[l, t, r, b]: &[i32; 4]| (l..r).contains(&px) && (t..b).contains(&py);
        if covered.iter().any(inside) {
            WHITE
        } else {
            BLACK
        }
    })
}

/// Compares the screens of the two heads of `s`, driven as `left` and `right`, with white
/// windows over the physical pixels `on_left` and `on_right`.
fn assert_white_windows(
    env: &GpuTestEnv,
    second: &SecondDevice,
    s: &mut Session,
    what: &str,
    (left, on_left): (Drive, &[[i32; 4]]),
    (right, on_right): (Drive, &[[i32; 4]]),
) {
    for (head, side, drive, covered) in [
        (LEFT, "left", left, on_left),
        (RIGHT, "right", right, on_right),
    ] {
        let expected = white_over_black(drive, covered);
        let actual = s.screen(head, second);
        assert_shows(
            env,
            &format!("{what}-{side}"),
            &expected,
            &actual,
            Tolerance::Exact,
        );
    }
}

/// Shows the windows of `golden` on its two heads, and compares each head's screen with the
/// golden: white over the windows' pixels, black elsewhere.
fn check_golden(env: &GpuTestEnv, second: &SecondDevice, golden: &Golden) {
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = two_heads(dir.path(), golden.left, golden.right, golden.seam);
    let mut client = s.connect();
    for w in &golden.windows {
        let (width, height) = w.size;
        s.place_window(
            &mut client,
            ShmContents::White { width, height },
            None,
            w.at,
        );
    }
    s.until_shown(&mut client, &[LEFT, RIGHT]);

    let on_left: Vec<[i32; 4]> = golden.windows.iter().filter_map(|w| w.left).collect();
    let on_right: Vec<[i32; 4]> = golden.windows.iter().filter_map(|w| w.right).collect();
    assert_white_windows(
        env,
        second,
        &mut s,
        golden.name,
        (golden.left, &on_left),
        (golden.right, &on_right),
    );
    s.end();
}

/// m2-plan B6: at each scale from 1.0 to 2.0, beside another scale, the windows at the seam
/// cover exactly the pixels of the goldens on both heads: no gap and no overlap at the seam,
/// the window across it cut at each head's edge.
#[test]
fn windows_at_the_seam_cover_the_golden_pixels_at_each_scale() {
    let env = GpuTestEnv::new("windows_at_the_seam_cover_the_golden_pixels_at_each_scale");
    let second = env.second_device();
    for golden in &GOLDENS {
        check_golden(&env, &second, golden);
    }
    drop(second);
    env.finish();
}

/// m2-plan B6: a buffer drawn for the scale both heads share (a fractional-scale client's
/// buffer, shown through its viewport at its logical size) across the seam is drawn one
/// texel per pixel on each head, cut between two texel columns: the left head shows the
/// columns before the seam, the right head the rest.
#[test]
fn a_buffer_across_the_seam_is_drawn_one_to_one_on_both_heads() {
    let env = GpuTestEnv::new("a_buffer_across_the_seam_is_drawn_one_to_one_on_both_heads");
    let second = env.second_device();
    // The window: 80x32 logical pixels at (360, 16), across the seam at 400.
    let (corner, size, seam) = ((360, 16), (80, 32), 400);
    for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
        let px = |logical: i32| (f64::from(logical) * scale) as u32;
        let left = Drive::new((px(seam) as u16, 300), scale);
        let right = Drive::new((320, 300), scale);
        let dir = tempfile::tempdir().expect("a directory");
        let mut s = two_heads(dir.path(), left, right, seam);
        let mut client = s.connect();
        let (width, height) = (px(size.0), px(size.1));
        let texels = sized_pattern(width, height);
        let contents = ShmContents::SizedPattern {
            width: width as i32,
            height: height as i32,
        };
        let source = [0.0, 0.0, f64::from(width), f64::from(height)];
        let at = (f64::from(corner.0), f64::from(corner.1));
        s.place_window(&mut client, contents, Some((source, size)), at);
        s.until_shown(&mut client, &[LEFT, RIGHT]);

        // The window's columns on the left head, and its rows on both.
        let (x0, y0) = (px(corner.0), px(corner.1));
        let shown_left = px(seam) - x0;
        let rows = y0..y0 + height;
        for (head, side, drive, columns, first_texel) in [
            (LEFT, "left", left, x0..px(seam), 0),
            (RIGHT, "right", right, 0..width - shown_left, shown_left),
        ] {
            let (w, h) = (u32::from(drive.mode.0), u32::from(drive.mode.1));
            let expected = image(w, h, Fourcc::Xrgb8888, |x, y| {
                if columns.contains(&x) && rows.contains(&y) {
                    over_black(&texels, x - columns.start + first_texel, y - y0)
                } else {
                    BLACK
                }
            });
            let actual = s.screen(head, &second);
            let what = format!("{scale}-{side}");
            assert_shows(&env, &what, &expected, &actual, Tolerance::BLENDED);
        }
        s.end();
    }
    drop(second);
    env.finish();
}

/// m2-plan B6: DP-2 in its 3840x2160 mode at scale 1.5 (2560x1440 logical pixels) beside
/// DP-4: a window filling DP-2 whose client draws for 1.5 (a 3840x2160 buffer shown through
/// its viewport at 2560x1440) is drawn one texel per pixel over the whole of DP-2, and
/// nothing of it shows on DP-4.
#[test]
fn a_3840_wide_buffer_fills_dp2_at_scale_1_5_one_to_one() {
    let env = GpuTestEnv::new("a_3840_wide_buffer_fills_dp2_at_scale_1_5_one_to_one");
    let second = env.second_device();
    let left = Drive::new((3840, 2160), 1.5);
    let right = Drive::new((320, 240), 1.0);
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = two_heads(dir.path(), left, right, 2560);
    let mut client = s.connect();
    let texels = sized_pattern(3840, 2160);
    let contents = ShmContents::SizedPattern {
        width: 3840,
        height: 2160,
    };
    let viewport = ([0.0, 0.0, 3840.0, 2160.0], (2560, 1440));
    s.place_window(&mut client, contents, Some(viewport), (0.0, 0.0));
    s.until_shown(&mut client, &[LEFT]);

    let expected = image(3840, 2160, Fourcc::Xrgb8888, |x, y| {
        over_black(&texels, x, y)
    });
    let actual = s.screen(LEFT, &second);
    assert_shows(&env, "dp2", &expected, &actual, Tolerance::BLENDED);
    let expected = image(320, 240, Fourcc::Xrgb8888, |_, _| BLACK);
    let actual = s.screen(RIGHT, &second);
    assert_shows(&env, "dp4", &expected, &actual, Tolerance::Exact);
    s.end();
    drop(second);
    env.finish();
}

/// m2-plan B6: a window moved across the seam, onto the right head alone, onto the left head
/// alone and back across, twice, leaves nothing behind: after each move both heads show it
/// where the golden says and nothing where it was, whichever buffer of its swapchain each
/// head draws into (the heads at 1.5 and 1.0 of the "1.5-1.0" golden).
#[test]
fn a_window_moved_across_the_seam_and_back_leaves_nothing_behind() {
    let env = GpuTestEnv::new("a_window_moved_across_the_seam_and_back_leaves_nothing_behind");
    let second = env.second_device();
    let golden = &GOLDENS[2];
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = two_heads(dir.path(), golden.left, golden.right, golden.seam);
    let mut client = s.connect();
    // The 56x32 window: across the seam, on the right head alone, on the left head alone.
    let moves = [
        Placed {
            at: (305.0, 16.0),
            size: (56, 32),
            left: Some([458, 24, 500, 72]),
            right: Some([0, 16, 28, 48]),
        },
        Placed {
            at: (400.0, 16.0),
            size: (56, 32),
            left: None,
            right: Some([67, 16, 123, 48]),
        },
        Placed {
            at: (200.0, 16.0),
            size: (56, 32),
            left: Some([300, 24, 384, 72]),
            right: None,
        },
    ];
    let (width, height) = moves[0].size;
    let white = ShmContents::White { width, height };
    let id = s.place_window(&mut client, white, None, moves[0].at);
    for (n, w) in moves.iter().cycle().take(7).enumerate() {
        if n > 0 {
            s.move_window(id, w.at);
        }
        s.until_shown(&mut client, &[LEFT, RIGHT]);
        let what = format!("move{n}");
        assert_white_windows(
            &env,
            &second,
            &mut s,
            &what,
            (golden.left, w.left.as_slice()),
            (golden.right, w.right.as_slice()),
        );
    }
    s.end();
    drop(second);
    env.finish();
}

/// Judgment-log 146.5: after both heads flipped once, a commit of a window on the left head
/// alone asks and attempts the left head alone (its commits rise by one, it attempts), and
/// the right head neither counts it nor attempts; a window across the seam is the positive
/// control (both count its commit and attempt). Each round waits for the heads whose
/// pictures its window changes (146.6, PC-02a): the first window maps on the left head (the
/// floating policy's cascade on the pointer's output) and moves within it, so the right
/// head's picture never changes and its attempt skips; the second crosses the seam. The
/// measured commit's wait counts the frames queued from before it was sent (PC-02b).
#[test]
fn a_commit_on_one_head_asks_that_head_alone() {
    let env = GpuTestEnv::new("a_commit_on_one_head_asks_that_head_alone");
    let golden = &GOLDENS[2];
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = two_heads(dir.path(), golden.left, golden.right, golden.seam);
    let mut client = s.connect();
    let white = ShmContents::White {
        width: 56,
        height: 32,
    };
    for (at, asked, changed) in [
        ((200.0, 16.0), [1, 0], &[LEFT][..]),
        ((305.0, 16.0), [1, 1], &[LEFT, RIGHT][..]),
    ] {
        let known = s.mapped();
        let toplevel = client.create_toplevel().expect("a toplevel");
        s.until(&mut client, "the toplevel is configured", |_, c| {
            c.is_configured(toplevel)
        });
        client
            .ack_configure_and_attach_shm(toplevel, white)
            .expect("the buffer commit");
        s.until(&mut client, "the window is mapped", |s, _| {
            s.mapped().len() > known.len()
        });
        let id = s
            .mapped()
            .into_iter()
            .find(|id| !known.contains(id))
            .expect("the new window");
        s.move_window(id, at);
        s.until_shown(&mut client, changed);
        let counts = |s: &Session| {
            [LEFT, RIGHT].map(|head| s.app.heads.get(head).expect("the head").counts.clone())
        };
        let before = counts(&s);
        let queued = s.queued_by_head();

        client.attach_shm(toplevel, white).expect("a buffer commit");
        s.until(&mut client, "the commit is handed out", |s, _| {
            counts(s)[0].damaged_by(DamageCause::Commit) > before[0].damaged_by(DamageCause::Commit)
        });
        s.until_shown_since(&mut client, &[LEFT], &queued);
        let after = counts(&s);
        let rose = |n: usize| {
            after[n].damaged_by(DamageCause::Commit) - before[n].damaged_by(DamageCause::Commit)
        };
        let attempted = |n: usize| -> u64 {
            Attempt::ALL
                .into_iter()
                .map(|a| after[n].attempts(a) - before[n].attempts(a))
                .sum()
        };
        assert_eq!([rose(0), rose(1)], asked, "by a commit, at {at:?}");
        assert!(attempted(0) >= 1, "the left head attempts, at {at:?}");
        if asked[1] == 0 {
            assert_eq!(attempted(1), 0, "the right head attempts nothing");
        } else {
            assert!(attempted(1) >= 1, "the right head attempts, at {at:?}");
        }
    }
    s.end();
    env.finish();
}

/// m2-plan B6, last: beside a head turned a quarter (transform 90), the windows at the seam
/// cover exactly the pixels of the golden, which the turned head's framebuffer holds turned.
#[test]
fn windows_at_the_seam_of_a_quarter_turned_head_cover_the_golden_pixels() {
    let env =
        GpuTestEnv::new("windows_at_the_seam_of_a_quarter_turned_head_cover_the_golden_pixels");
    let second = env.second_device();
    check_golden(&env, &second, &TURNED);
    drop(second);
    env.finish();
}
