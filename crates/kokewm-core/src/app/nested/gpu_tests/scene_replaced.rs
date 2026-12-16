// SPDX-License-Identifier: GPL-3.0-or-later
//! CP-M6-4's second run (I4-1), the nested mode: a host geometry whose logical size alone
//! changed (its buffer size and scale kept, as rounding at small scales or the size limit
//! allow) replaces the output's scene (`NestedApp::follow_host`), and a glass decoration
//! blurs again on the new scene: the new scene's backdrops do not hold the old scene's blurs,
//! so the glass blurs anew (`EffectOps::holds`; J-4861's (c), which took the place of the new
//! element ids of I4-1) instead of drawing the old scene's keys, which draw nothing. The glass
//! is published to the draw path directly (as `app::headless::gpu_tests::losses` does): as
//! kokeWM's own tree, the glass blurs again after the host's change without either (something
//! the change makes new is drawn, and Smithay captures it), so the test would not see them.

use koke_geom::{OutputLogical, Point, Rect, Size};
use koke_gpu::testing::GpuSlot;
use koke_render::GlassStats;
use tracing::Level;

use super::{MAX_ITERATIONS, Session};
use crate::app::effects::SceneGlasses as _;
use crate::app::effects::glass_tests::glass_decoration;
use crate::app::policy::bridge::Effect;
use crate::app::ui::paint::decorations::UiShows;
use crate::backend::nested::geometry::HostGeometry;
use crate::testkit::client::{DecorationMode, ShmContents, TestClient};
use crate::testkit::fake_wl_host::HostScript;
use crate::testkit::log_capture::{CapturedLog, capture};
use crate::wm::ops::WmOp;

/// The glass decoration's client: white, 64 x 48, its frame's corner at [`GLASS_AT`], away
/// from the output's edges.
const GLASS_CLIENT: (i32, i32) = (64, 48);
const GLASS_AT: (f64, f64) = (60.0, 60.0);
/// The loop iterations run after the new scene's glass blurred, nothing else changing.
const ITERATIONS_AFTER: usize = 20;
/// The loop iterations in a row without the output's work that make it idle.
const QUIET_ITERATIONS: usize = 10;

/// Answers the host's side of the frames, as a real host does: releases every buffer a newer
/// commit replaced (the first frame's too, drawn before the test answered) and completes the
/// frame callbacks.
#[derive(Default)]
struct HostFrames {
    /// The commits below this one were looked at.
    looked_at: usize,
}

impl HostFrames {
    fn answer(&mut self, s: &Session) {
        let commits = s.host.commits();
        if let Some(latest) = commits.iter().rposition(|c| c.buffer.is_some()) {
            let shown = commits[latest].buffer;
            for (nth, commit) in commits.iter().enumerate().take(latest).skip(self.looked_at) {
                if commit.buffer.is_some() && commit.buffer != shown {
                    s.host.script(HostScript::ReleaseCommitted(nth));
                }
            }
            self.looked_at = self.looked_at.max(latest);
        }
        s.host.script(HostScript::FrameDone);
    }

    /// Iterates, answering the host's side of the frames, until the output has had no work
    /// for [`QUIET_ITERATIONS`] iterations in a row.
    fn settle(&mut self, s: &mut Session, client: &mut TestClient) {
        let mut quiet = 0;
        self.until(s, client, "the output is idle", |s| {
            quiet = if s.app.driver.has_work() {
                0
            } else {
                quiet + 1
            };
            quiet > QUIET_ITERATIONS
        });
    }

    /// Iterates, answering the host's side of the frames, until `done` holds.
    fn until(
        &mut self,
        s: &mut Session,
        client: &mut TestClient,
        what: &str,
        mut done: impl FnMut(&mut Session) -> bool,
    ) {
        for _ in 0..MAX_ITERATIONS {
            if done(s) {
                return;
            }
            self.answer(s);
            s.iterate(Some(client));
        }
        panic!(
            "{what}: not within {MAX_ITERATIONS} iterations ({} frames, {} host commits)",
            s.app.stop.frames(),
            s.host.commits().len()
        );
    }
}

impl Session {
    /// The glasses' counts of the output's current scene (those of the scenes it replaced
    /// are not among them).
    fn scene_glass(&mut self) -> GlassStats {
        self.app
            .output
            .as_mut()
            .expect("the output")
            .scene_mut()
            .glass_stats()
    }
}

/// The glass's warning when it draws a key of another scene.
fn another_scene_warnings(log: &CapturedLog) -> usize {
    log.at_or_above(Level::WARN)
        .iter()
        .filter(|e| e.message.contains("another scene draws nothing"))
        .count()
}

/// I4-1 (L3): the host's logical size changes alone; the output's new scene blurs the glass
/// decoration again (the new scene's counts, as `kokectl effects status` tells them), and
/// nothing draws a key of the replaced scene.
#[test]
fn a_glass_decoration_blurs_again_after_the_host_geometry_changes_alone() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&["--nested-size", "320x200"]);
    s.host.script(HostScript::Enter(0));
    s.host.script(HostScript::Configure {
        width: 0,
        height: 0,
    });
    s.until_host("the first frame is submitted", |s| s.app.stop.frames() == 1);
    let mut client = s.connect();
    let mut host = HostFrames::default();
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client
        .decorate(toplevel, Some(DecorationMode::Server))
        .expect("a decoration");
    client.commit(toplevel).expect("the initial commit");
    s.until(&mut client, "the toplevel is configured", |_, c| {
        c.is_configured(toplevel)
    });
    let (width, height) = GLASS_CLIENT;
    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::White { width, height })
        .expect("the buffer commit");
    host.until(&mut s, &mut client, "the window is mapped", |s| {
        s.app.runtime.state().windows().iter().count() == 1
    });
    let glass = s
        .app
        .runtime
        .state()
        .windows()
        .iter()
        .map(|(id, _)| id)
        .last()
        .expect("the window");
    // The decorations' loop publishes the window's emergency frame first; the glass
    // replaces it once that is shown and the output is idle.
    host.until(&mut s, &mut client, "the emergency frame is shown", |s| {
        s.app.runtime.state().ui_paint.insets(glass).is_some()
    });
    host.settle(&mut s, &mut client);
    let state = s.app.runtime.state_mut();
    let rect = state.windows().rect(glass).expect("placed");
    let place = Rect::new(Point::new(GLASS_AT.0, GLASS_AT.1), rect.size()).expect("a frame");
    state.apply_effect(Effect::Wm(WmOp::Place(glass, place)));
    let revision = glass_decoration((width as u32, height as u32), 6.0, None, None);
    state
        .ui_paint
        .published(glass, Some(UiShows::Decoration(revision)));
    state.redraw_moved();
    host.until(&mut s, &mut client, "the glass blurs", |s| {
        s.scene_glass().runs > 0
    });

    let output = s.app.output_id;
    let was = s.app.output_state;
    let geometry = HostGeometry {
        host_logical: Size::<i32, OutputLogical>::new(was.mode_px.w() + 1, was.mode_px.h())
            .expect("a size"),
        host_scale: was.scale,
        buffer_px: was.mode_px,
    };
    let frames = s.app.stop.frames();
    let ((), log) = capture(|| {
        s.app.follow_host(&geometry);
        assert_eq!(s.app.output_state, was, "the output stays as it was");
        host.until(
            &mut s,
            &mut client,
            "the new scene's frame goes to the host",
            |s| s.app.stop.frames() > frames,
        );
        for _ in 0..ITERATIONS_AFTER {
            host.answer(&s);
            s.iterate(Some(&mut client));
        }
    });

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
    drop(client);
    s.end();
}
