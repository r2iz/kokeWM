// SPDX-License-Identifier: GPL-3.0-or-later
//! CP-M6-4's second run (I4-1): a glass decoration blurs again once its output's scene is
//! replaced for a move alone (`TtyApp::lay_out_heads`: the output's frame changed, its mode,
//! scale and transform did not). A glass keeps its blurs under its element's id in Smithay's
//! effects cache, whose keys belong to the scene that made them; the new scene's backdrops do
//! not hold them, so the glass blurs anew (`EffectOps::holds`; J-4861's (c), which took the
//! place of I4-1's new element ids) instead of drawing the old scene's keys, which draw
//! nothing.

use std::sync::Arc;

use koke_geom::Point;
use koke_gpu::testing::{GpuTestEnv, SecondDevice};
use koke_render::GlassStats;
use koke_render::reference::Image8;
use smithay::backend::allocator::{Buffer as _, Fourcc};
use tracing::Level;
use wayland_client::protocol::wl_shm;

use super::Session;
use crate::app::effects::SceneGlasses as _;
use crate::app::effects::glass_tests::glass_decoration;
use crate::app::output_change::OutputChange;
use crate::app::policy::bridge::Effect;
use crate::app::profiles::OutputSettings;
use crate::input::OutputId;
use crate::testkit::client::{DecorationMode, ShmContents, TestClient};
use crate::testkit::log_capture::capture;
use crate::vk_smithay::testing::read_image;
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

/// The glass decoration's client: white, 64 x 48, its window's frame's corner at
/// [`GLASS_AT`]. Its decoration (kokeWM's own tree for the session, so that nothing else
/// replaces it) has a bar of [`BAR`] px at the top of the frame, a frame of 6 px around the
/// rest, all of it glass.
const GLASS_CLIENT: (i32, i32) = (64, 48);
const GLASS_AT: (f64, f64) = (60.0, 60.0);
const BAR: u32 = 24;
/// The pattern behind the glass (64 x 48, opaque, not decorated): its corner; the bar's left
/// part lies over it.
const PATTERN_AT: (f64, f64) = (40.0, 40.0);
/// Where the output goes: away from the origin, its mode, scale and transform kept.
const MOVED_TO: (i32, i32) = (100, 50);
/// The loop iterations run after the move's frame, nothing else changing, before the
/// screen is read.
const ITERATIONS_AFTER: usize = 20;

impl Session {
    /// A toplevel of `client` showing `contents`, decorated by kokeWM if `decorated`, mapped
    /// with its frame's corner at `at`; its id.
    fn glass_test_window(
        &mut self,
        client: &mut TestClient,
        contents: ShmContents,
        decorated: bool,
        at: (f64, f64),
    ) -> WindowId {
        let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
        if decorated {
            client
                .decorate(toplevel, Some(DecorationMode::Server))
                .expect("a decoration");
        }
        client.commit(toplevel).expect("the initial commit");
        self.until(client, "the toplevel is configured", |_, c| {
            c.is_configured(toplevel)
        });
        let mapped = self.app.runtime.state().windows().world().windows.len() + 1;
        client
            .ack_configure_and_attach_shm(toplevel, contents)
            .expect("the buffer commit");
        self.until(client, "the window is mapped", |s, _| {
            s.app.runtime.state().windows().world().windows.len() == mapped
        });
        let state = self.app.runtime.state_mut();
        let id = state
            .windows()
            .iter()
            .map(|(id, _)| id)
            .last()
            .expect("the window");
        let rect = state.windows().rect(id).expect("placed");
        let place = koke_geom::Rect::new(Point::new(at.0, at.1), rect.size()).expect("a frame");
        state.apply_effect(Effect::Wm(WmOp::Place(id, place)));
        id
    }

    /// The one head's output.
    fn the_output(&mut self) -> OutputId {
        self.head().id
    }

    /// The glasses' counts of the one head's current scene (those of the scenes it replaced
    /// are not among them).
    fn scene_glass(&mut self) -> GlassStats {
        self.head().output.scene_mut().glass_stats()
    }
}

/// The frame on the screen of `s`, as `second` reads it (not kept: a buffer the test holds
/// would outlive the exit).
fn on_screen(s: &mut Session, second: &SecondDevice) -> Image8 {
    let buffer = s.chain().on_screen().expect("a frame on the screen");
    assert_eq!(buffer.format().code, Fourcc::Xrgb8888, "an 8-bit frame");
    read_image(second, &buffer)
}

/// The pixels of `image` within the glass decoration's bar, where it lies over the pattern
/// (output-local physical pixels; the output is at scale 1).
fn under_the_bar(image: &Image8) -> Vec<[u8; 4]> {
    let left = GLASS_AT.0 as u32;
    let top = GLASS_AT.1 as u32;
    let right = PATTERN_AT.0 as u32 + 64;
    (top..top + BAR)
        .flat_map(|y| (left..right).map(move |x| (x, y)))
        .map(|(x, y)| image.rgba(x, y))
        .collect()
}

/// The glass's warning when it draws a key of another scene.
fn another_scene_warnings(log: &crate::testkit::log_capture::CapturedLog) -> usize {
    log.at_or_above(Level::WARN)
        .iter()
        .filter(|e| e.message.contains("another scene draws nothing"))
        .count()
}

/// I4-1 (L3): a move of the output alone replaces its scene; the glass decoration over a
/// pattern blurs again on the new scene (the new scene's counts, as `kokectl effects status`
/// tells them), and the screen under its bar is what it was before the move (the window
/// moved with its output). Nothing draws a key of the replaced scene.
#[test]
fn a_glass_decoration_blurs_again_after_its_output_moves() {
    let env = GpuTestEnv::new("a_glass_decoration_blurs_again_after_its_output_moves");
    let second = env.second_device();
    let mut s = Session::start(&[]);
    s.first_frame();
    let (width, height) = GLASS_CLIENT;
    let glass_tree = glass_decoration((width as u32, height as u32), 6.0, None, None);
    let tree = Arc::new(glass_tree.tree().clone());
    s.app.runtime.state_mut().set_own_decoration(Some(tree));
    let mut client = s.connect();
    s.glass_test_window(
        &mut client,
        ShmContents::PatternIn(wl_shm::Format::Xrgb8888),
        false,
        PATTERN_AT,
    );
    let glass = s.glass_test_window(
        &mut client,
        ShmContents::White { width, height },
        true,
        GLASS_AT,
    );
    let state = s.app.runtime.state();
    assert!(
        state.decoration_is_ui(glass) && !state.shows_emergency_frame(glass),
        "the glass decoration is the window's own"
    );
    s.until(&mut client, "the glass blurs", |s, _| {
        s.scene_glass().runs > 0
    });
    s.settle(&mut client);
    let before = under_the_bar(&on_screen(&mut s, &second));
    let output = s.the_output();
    let was = s.app.runtime.state().output_frame(output).expect("a frame");

    let ((), log) = capture(|| {
        s.app
            .change_output(&OutputChange {
                output: "DP-2".into(),
                settings: OutputSettings {
                    position: Some(Point::new(MOVED_TO.0, MOVED_TO.1)),
                    ..OutputSettings::default()
                },
                save: false,
            })
            .expect("DP-2 moves");
        let queued = s.queued();
        s.until(&mut client, "the move's frame is queued", |s, _| {
            s.queued() > queued
        });
        for _ in 0..ITERATIONS_AFTER {
            s.iterate(Some(&mut client));
        }
        s.settle(&mut client);
    });

    let moved = s.app.runtime.state().output_frame(output).expect("a frame");
    assert_eq!(
        (moved.origin().x(), moved.origin().y()),
        MOVED_TO,
        "the output moved"
    );
    assert_eq!(
        (moved.mode_size(), moved.scale(), moved.transform()),
        (was.mode_size(), was.scale(), was.transform()),
        "the output moved alone"
    );
    let stats = s.scene_glass();
    assert!(
        stats.runs > 0,
        "the glass blurs on the new scene: {stats:?}"
    );
    let told = s
        .app
        .runtime
        .state()
        .blur_status()
        .into_iter()
        .find(|(id, _)| *id == output)
        .map(|(_, status)| status.glass);
    assert_eq!(
        told,
        Some(stats),
        "effects status tells the new scene's counts"
    );
    assert_eq!(
        another_scene_warnings(&log),
        0,
        "no key of another scene is drawn"
    );
    let after = under_the_bar(&on_screen(&mut s, &second));
    assert!(
        before == after,
        "the screen under the glass's bar is what it was before the move ({} of {} pixels \
         differ)",
        before.iter().zip(&after).filter(|(a, b)| a != b).count(),
        before.len()
    );
    drop(client);
    s.end();
    drop(second);
    env.finish();
}

/// The opaque window over the glass decoration's bar (64 x 48, XRGB, not decorated): its
/// corner. It covers the bar's left part down to [`COVER_BOTTOM`] and across to
/// [`COVER_RIGHT`], so its edges run through the bar.
const COVER_AT: (f64, f64) = (30.0, 20.0);
const COVER_RIGHT: u32 = COVER_AT.0 as u32 + 64;
const COVER_BOTTOM: u32 = COVER_AT.1 as u32 + 48;

/// The pixels of `image` within the glass decoration's bar that the cover leaves (the
/// glass by its edges among them; output-local physical pixels at scale 1).
fn beside_the_cover(image: &Image8) -> Vec<[u8; 4]> {
    let left = GLASS_AT.0 as u32;
    let top = GLASS_AT.1 as u32;
    let right = left + GLASS_CLIENT.0 as u32 + 12;
    (top..top + BAR)
        .flat_map(|y| (left..right).map(move |x| (x, y)))
        .filter(|&(x, y)| x >= COVER_RIGHT || y >= COVER_BOTTOM)
        .map(|(x, y)| image.rgba(x, y))
        .collect()
}

/// CP-M6-R R3-1 (L3): an opaque window that does not move covers part of the glass
/// decoration's bar; a move of the output alone replaces its scene, and its first frame comes
/// at buffer age 0. The glass's commit carries the new scene's backdrops (J-4861's (b)), so
/// what lies under the cover is drawn before the glass blurs it again: the glass by the
/// cover's edges is what it was before the move (no unpainted pixels bleed into it).
#[test]
fn a_glass_by_a_still_cover_is_what_it_was_after_its_output_moves() {
    let env = GpuTestEnv::new("a_glass_by_a_still_cover_is_what_it_was_after_its_output_moves");
    let second = env.second_device();
    let mut s = Session::start(&[]);
    s.first_frame();
    let (width, height) = GLASS_CLIENT;
    let glass_tree = glass_decoration((width as u32, height as u32), 6.0, None, None);
    let tree = Arc::new(glass_tree.tree().clone());
    s.app.runtime.state_mut().set_own_decoration(Some(tree));
    let mut client = s.connect();
    s.glass_test_window(
        &mut client,
        ShmContents::PatternIn(wl_shm::Format::Xrgb8888),
        false,
        PATTERN_AT,
    );
    let glass = s.glass_test_window(
        &mut client,
        ShmContents::White { width, height },
        true,
        GLASS_AT,
    );
    s.glass_test_window(
        &mut client,
        ShmContents::PatternIn(wl_shm::Format::Xrgb8888),
        false,
        COVER_AT,
    );
    let state = s.app.runtime.state();
    assert!(
        state.decoration_is_ui(glass) && !state.shows_emergency_frame(glass),
        "the glass decoration is the window's own"
    );
    s.until(&mut client, "the glass blurs", |s, _| {
        s.scene_glass().runs > 0
    });
    s.settle(&mut client);
    let before = beside_the_cover(&on_screen(&mut s, &second));

    s.app
        .change_output(&OutputChange {
            output: "DP-2".into(),
            settings: OutputSettings {
                position: Some(Point::new(MOVED_TO.0, MOVED_TO.1)),
                ..OutputSettings::default()
            },
            save: false,
        })
        .expect("DP-2 moves");
    let queued = s.queued();
    s.until(&mut client, "the move's frame is queued", |s, _| {
        s.queued() > queued
    });
    for _ in 0..ITERATIONS_AFTER {
        s.iterate(Some(&mut client));
    }
    s.settle(&mut client);

    let stats = s.scene_glass();
    assert!(
        stats.runs > 0,
        "the glass blurs on the new scene: {stats:?}"
    );
    let after = beside_the_cover(&on_screen(&mut s, &second));
    assert!(
        before == after,
        "the glass by the cover's edges is what it was before the move ({} of {} pixels \
         differ)",
        before.iter().zip(&after).filter(|(a, b)| a != b).count(),
        before.len()
    );
    drop(client);
    s.end();
    drop(second);
    env.finish();
}
