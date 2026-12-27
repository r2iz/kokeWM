// SPDX-License-Identifier: GPL-3.0-or-later
//! m4-plan 2.1 の 8 (CP-M4-R1 S3-5): a hundred device losses in the middle of each effect
//! state, in the headless mode on the real GPU: a closed window's ghost, a dragged window's
//! wobble (drawn from its layer), the open expo (its thumbnails), a group switch's slide,
//! grid's crossfade and the open cube; and a few in an open declared overview mode. Each
//! cycle starts the effect and sees it run (fx's, the overview's or the census's state),
//! loses the device, waits for the rebuild and a frame of the new device (one device left),
//! ends the effect (or sees that the loss ended it) and brings the session to rest; then the
//! census is back to its baseline, taken at rest after a first cycle, by the ledger's rule
//! (2.1 の 5: `testkit::ledger`).
//!
//! The effects run for 5 s, longer than any cycle: the loss always comes in their middle.
//! The losses come back to back: the recovery's window is cut to 1 ms.

use std::time::Duration;

use koke_anim::WobblyParams;
use koke_geom::{Point, Rect, Scale120, Size};
use koke_gpu::census_keys::{DEVICES, IMAGE_LAYER, IMAGE_SNAPSHOT};
use koke_gpu::testing::GpuTestEnv;
use koke_policy::contract::{
    Command, GridCell, GroupDecl, GroupId as PolicyGroupId, PolicyOutputId, PolicyWindowId,
};
use koke_resource::census::CensusKey;
use koke_resource::pool::TrimReason;
use koke_time::Clock as _;
use koke_timing::MAX_SIM_ADVANCE;

use super::ghosts::closing_fade;
use super::{Session, WINDOW};
use crate::app::clock::MonotonicClock;
use crate::app::ipc::IpcTarget as _;
use crate::app::overview::product_tests::{CUBE, EXPO};
use crate::app::policy::bridge::Effect;
use crate::app::recovery::{RealLoss, Recovery, RecoveryLimits, RecoveryPolicy};
use crate::app::shaders::source::ShaderKey;
use crate::app::transitions::{
    Animation, AnimationCurve, AnimationEffect, TransitionChoice, TransitionTarget,
};
use crate::fx::{EffectKind, SimulationChoice, TransitionDefaults, TransitionSpec, Trigger};
use crate::input::{InputEvent, KeySource, OutputId};
use crate::testkit::client::{ClientToplevel, DecorationMode, ShmContents, TestClient};
use crate::testkit::input_codes::{BTN_LEFT, KEY_LEFTALT, KEY_LEFTCTRL};
use crate::testkit::ledger::{Counts, Ledger, counts};
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

/// The losses of each effect state (m4-plan 2.1 の 8).
const LOSSES: usize = 100;
/// How long the effects run: longer than a cycle.
pub(super) const LONG: Duration = Duration::from_secs(5);

/// An effect state a loss comes in the middle of, as a cycle drives it.
pub(super) trait Midway {
    /// Starts the effect; returns once it runs, having seen it run.
    fn start(&mut self, s: &mut Session, client: &mut TestClient);
    /// Right after the loss, before anything is rebuilt: sees what it ended at once.
    fn lost(&mut self, _s: &mut Session) {}
    /// After the rebuild and a frame of the new device: ends the effect, or sees that the
    /// loss ended it.
    fn end(&mut self, s: &mut Session, client: &mut TestClient);
}

/// A session that takes losses back to back, with one client.
pub(super) fn session(env: &GpuTestEnv) -> (Session, TestClient) {
    let mut s = Session::start(env, &["--debug-allow-gpu-lost"]);
    s.app.recovery = Recovery::new(RecoveryPolicy {
        limits: RecoveryLimits {
            window: Duration::from_millis(1),
            ..RecoveryLimits::DEBUG
        },
        real_loss: RealLoss::Exit,
    });
    let mut client = s.connect();
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    (s, client)
}

/// The census count of `key`, after the idle maintenance gave back what it could.
pub(super) fn count(s: &mut Session, key: CensusKey) -> u64 {
    s.app.runtime.maintain_for_test().expect("maintain");
    s.app.runtime.state().census().snapshot().count(key)
}

/// Iterates until `done` holds, the condition looked at after each iteration.
pub(super) fn iterate_until(
    s: &mut Session,
    client: &mut TestClient,
    what: &str,
    mut done: impl FnMut(&mut Session) -> bool,
) {
    for _ in 0..super::MAX_ITERATIONS {
        s.iterate(Some(client));
        if done(s) {
            return;
        }
    }
    panic!("{what}: not within {} iterations", super::MAX_ITERATIONS);
}

/// How many times the census at rest is looked at for it to keep still (the baseline) or
/// come back to the baseline (after a cycle): what follows the frames of the moment (a
/// completion's sync file, an image given back as the last frame completed) settles within
/// a few looks; a leak stays.
const LOOKS: usize = 20;

/// The census at rest: the outputs have nothing to draw, the GPU has completed every
/// submission, and the pool has let go of what was given back (the reclaim of m4-plan 2.1
/// の 5 at once, as its 2 s would after every cycle).
fn at_rest(s: &mut Session, client: &mut TestClient) -> Counts {
    s.until(client, "the outputs settle", |s, _| s.settled());
    s.until(client, "the GPU completed its work", |s, _| {
        s.app
            .runtime
            .completed()
            .is_ok_and(|done| done >= s.app.runtime.last_submitted())
    });
    for _ in 0..2 {
        s.app.runtime.maintain_for_test().expect("maintain");
        s.app
            .runtime
            .renderer_mut()
            .trim_offscreen(TrimReason::MemoryPressure);
    }
    s.app.runtime.maintain_for_test().expect("maintain");
    counts(&s.app.runtime.state().census().snapshot())
}

/// The census at rest once two looks in a row ([`at_rest`], an iteration apart) agree.
pub(super) fn still_census(s: &mut Session, client: &mut TestClient) -> Counts {
    let mut last = at_rest(s, client);
    for _ in 0..LOOKS {
        s.iterate(Some(client));
        let now = at_rest(s, client);
        if now == last {
            return now;
        }
        last = now;
    }
    panic!("the census at rest does not keep still: {last:?}");
}

/// Checks that the census at rest comes back to `ledger`'s baseline after loss `n`, within
/// [`LOOKS`] looks an iteration apart.
pub(super) fn expect_back(s: &mut Session, client: &mut TestClient, ledger: &Ledger, n: usize) {
    let mut changes = Vec::new();
    for _ in 0..LOOKS {
        changes = ledger.changes(&at_rest(s, client));
        if changes.is_empty() {
            return;
        }
        s.iterate(Some(client));
    }
    let named: Vec<String> = changes.iter().map(ToString::to_string).collect();
    panic!(
        "after loss {n} the census is not back to its baseline:\n{}",
        named.join("\n")
    );
}

/// One cycle: `effect` started and seen running, the device lost and rebuilt with a frame
/// of the new device, one device left, the effect ended.
fn cycle(s: &mut Session, client: &mut TestClient, effect: &mut impl Midway, n: usize) {
    effect.start(s, client);
    let rebuilds = s.app.recovery.rebuilds();
    s.app.inject_gpu_lost();
    effect.lost(s);
    s.until(client, "the device is rebuilt", |s, _| {
        s.app.recovery.rebuilds() > rebuilds || s.app.stop.is_stopping()
    });
    assert!(
        !s.app.stop.is_stopping(),
        "loss {n}: {:?}",
        s.app.stop.reason()
    );
    s.until(client, "a frame of the new device flips", |s, _| {
        s.app.recovery.deadline().is_none()
    });
    assert_eq!(count(s, DEVICES), 1, "loss {n}: one device");
    effect.end(s, client);
}

/// A warm-up cycle, the census at rest then as the baseline, and [`LOSSES`] cycles, each
/// leaving the census back to it; then the session ends cleanly.
fn hundred_losses(env: GpuTestEnv, s: Session, client: TestClient, effect: &mut impl Midway) {
    losses(env, s, client, effect, LOSSES);
}

/// As [`hundred_losses`], with `count` cycles after the warm-up.
pub(super) fn losses(
    env: GpuTestEnv,
    mut s: Session,
    mut client: TestClient,
    effect: &mut impl Midway,
    count: usize,
) {
    cycle(&mut s, &mut client, effect, 0);
    let ledger = Ledger::new(still_census(&mut s, &mut client));
    for n in 1..=count {
        cycle(&mut s, &mut client, effect, n);
        expect_back(&mut s, &mut client, &ledger, n);
    }
    drop(client);
    s.end();
    env.finish();
}

fn policy_window(id: WindowId) -> PolicyWindowId {
    let (index, generation) = id.parts();
    PolicyWindowId { index, generation }
}

/// Whether every user's shader the session holds has its pipeline built.
pub(super) fn all_built(s: &Session) -> bool {
    let rows = s.app.runtime.state().shader_rows();
    rows.iter()
        .all(|row| row.pipeline == Some(crate::app::ipc::shaders::Pipeline::Built))
}

/// The first output (`HEADLESS-1`, 320x240 at scale 1).
pub(super) fn first_output(s: &Session) -> OutputId {
    s.app.heads[0].id
}

/// Groups 1–4 on a row of the grid (cells (0, 0) to (3, 0)), `windows` each given its
/// group, the first output showing group 1.
pub(super) fn groups_on_a_row(s: &mut Session, windows: &[(WindowId, u32)]) {
    let output = PolicyOutputId(first_output(s).0);
    let mut commands = vec![Command::DeclareGroups(
        (1..=4)
            .map(|n| GroupDecl {
                id: PolicyGroupId(n),
                name: format!("{n}"),
                output: None,
                cell: Some(GridCell {
                    column: n - 1,
                    row: 0,
                }),
            })
            .collect(),
    )];
    commands.extend(windows.iter().map(|&(id, group)| Command::SetGroup {
        id: policy_window(id),
        group: Some(PolicyGroupId(group)),
    }));
    commands.push(Command::ActivateGroup {
        output,
        group: PolicyGroupId(1),
        transition: None,
    });
    s.app.runtime.state_mut().apply_commands(commands, 2);
}

/// The ids of the session's windows, in the order they mapped.
pub(super) fn window_ids(s: &Session) -> Vec<WindowId> {
    s.app
        .runtime
        .state()
        .windows()
        .iter()
        .map(|(id, _)| id)
        .collect()
}

/// Maps the session's one window, `contents` in a server-side decoration, and waits until
/// the outputs settle with it shown. Its buffer commit is applied first (a round trip after
/// it): once the outputs' screens are known, the commits of a window not shown yet ask no
/// output for a frame (judgment-log 146.5), so the outputs may have settled before the
/// client's commit is even read.
fn map_decorated(
    s: &mut Session,
    client: &mut TestClient,
    contents: ShmContents,
) -> (ClientToplevel, WindowId) {
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client
        .decorate(toplevel, Some(DecorationMode::Server))
        .expect("a decoration");
    client.commit(toplevel).expect("the initial commit");
    s.until(client, "the toplevel is configured", |_, c| {
        c.is_configured(toplevel)
    });
    client
        .ack_configure_and_attach_shm(toplevel, contents)
        .expect("the buffer commit");
    let applied = client.sync();
    s.until(client, "the buffer commit is applied", |_, c| {
        c.is_synced(applied)
    });
    // The session has no policy: the window shows the emergency frame, which goes to the draw
    // path again once its texts' own measures come (the fonts load on the text worker's
    // thread), over whatever decoration a test put there before.
    s.until(
        client,
        "the emergency frame's texts are measured",
        |s, _| s.app.runtime.state().ui_paint.texts_measured(),
    );
    s.until(client, "the outputs settle", |s, _| s.settled());
    (toplevel, window_ids(s)[0])
}

/// Hands `event` to the session as its input would come, and carries out what it asks.
pub(super) fn input(s: &mut Session, event: InputEvent) {
    crate::app::input::handle(s.app.runtime.state_mut(), event);
    s.app.after_input();
}

/// The key of evdev code `key` pressed or released.
fn key(s: &mut Session, key: u32, pressed: bool, time_us: u64) {
    input(
        s,
        InputEvent::Key {
            code: smithay::input::keyboard::Keycode::new(key + 8),
            pressed,
            time_us,
            source: KeySource::Physical,
        },
    );
}

/// A closed window's ghost: each cycle maps a white window and destroys it, which fades out
/// for 5 s from its snapshot; the loss ends the ghost.
struct Ghost;

impl Midway for Ghost {
    fn start(&mut self, s: &mut Session, client: &mut TestClient) {
        let toplevel = s.map_white_window(client);
        client.destroy_toplevel(toplevel).expect("the window goes");
        iterate_until(s, client, "the ghost's snapshot", |s| {
            count(s, IMAGE_SNAPSHOT) == 1
        });
        assert_eq!(s.app.runtime.state().fx_under_way().ghosts, 1, "a ghost");
        assert_eq!(
            s.app.runtime.state().fx().declared_under_way().ghosts,
            1,
            "the default package's close effect draws it, not the built-in fade"
        );
    }

    fn end(&mut self, s: &mut Session, _client: &mut TestClient) {
        assert_eq!(s.app.runtime.state().fx_under_way().ghosts, 0, "it ended");
        assert_eq!(count(s, IMAGE_SNAPSHOT), 0, "its snapshot went");
    }
}

#[test]
fn a_hundred_losses_in_the_middle_of_a_ghost() {
    let env = GpuTestEnv::new("a_hundred_losses_in_the_middle_of_a_ghost");
    let (mut s, client) = session(&env);
    closing_fade(&mut s, LONG.as_millis() as u64);
    hundred_losses(env, s, client, &mut Ghost);
}

/// The ghost of a glass window a policy's own close effect bends over 5 s: each cycle maps the
/// window, gives it its glass decoration and closes it; the ghost runs with its image and the
/// mask of its glass, both layers, as the loss comes, and the loss ends it. The effect's shader
/// draws them if it has one: its glass's mask in an image of the output's scene, a layer too.
pub(super) struct BentGhost {
    pub(super) shader: Option<ShaderKey>,
}

impl Midway for BentGhost {
    fn start(&mut self, s: &mut Session, client: &mut TestClient) {
        use crate::app::ui::paint::decorations::UiShows;
        let (width, height) = WINDOW;
        let white = ShmContents::White { width, height };
        let (toplevel, id) = map_decorated(s, client, white);
        let size = (width as u32, height as u32);
        let glass = crate::app::effects::glass_tests::glass_decoration(size, 6.0, None, None);
        let before = glass_blurs(s);
        let state = s.app.runtime.state_mut();
        state
            .ui_paint
            .published(id, Some(UiShows::Decoration(glass)));
        state.redraw_moved();
        // The ghost is dressed as the latest frame drew the window.
        iterate_until(s, client, "the glass is drawn", |s| glass_blurs(s) > before);
        // An effect starts with its shader once the generation has its pipeline.
        iterate_until(s, client, "every pipeline is built", |s| all_built(s));
        let drawn = |s: &Session| {
            let uses = &s.app.runtime.state().effect_uses;
            self.shader.map(|key| uses.times_drawn(&key.0))
        };
        let (blurs, draws) = (glass_blurs(s), drawn(s));
        client.destroy_toplevel(toplevel).expect("the window goes");
        let layers = if self.shader.is_some() { 3 } else { 2 };
        iterate_until(s, client, "the ghost's image and its glass's masks", |s| {
            count(s, IMAGE_LAYER) == layers
        });
        iterate_until(s, client, "its glass blurs, by its shader if any", |s| {
            glass_blurs(s) > blurs && (draws.is_none() || drawn(s) > draws)
        });
        let state = s.app.runtime.state();
        assert_eq!(state.fx_under_way().ghosts, 1, "a ghost");
        assert_eq!(state.fx().declared_under_way().ghosts, 1, "by its effect");
    }

    fn end(&mut self, s: &mut Session, _client: &mut TestClient) {
        assert_eq!(s.app.runtime.state().fx_under_way().ghosts, 0, "it ended");
        assert_eq!(count(s, IMAGE_SNAPSHOT), 0, "its snapshot went");
        assert_eq!(count(s, IMAGE_LAYER), 0, "its image and its masks went");
    }
}

/// Losses in the middle of a close that bends its ghost (the user's decision of 2026-12-26):
/// each ends the ghost, its image and its glass's mask with it, and the next close bends again
/// on the new device.
#[test]
fn losses_in_the_middle_of_a_close_that_bends_a_glass_window() {
    let env = GpuTestEnv::new("losses_in_the_middle_of_a_close_that_bends_a_glass_window");
    let (mut s, client) = session(&env);
    crate::app::windows::closing::testing::close_bent(s.app.runtime.state_mut(), None);
    losses(env, s, client, &mut BentGhost { shader: None }, 3);
}

/// A dragged window's wobble: a window of two surfaces, so that the mesh bends its layer,
/// held and dragged 20 px each cycle (to and fro); after the rebuild it still wobbles, drawn
/// from a layer of the new device, until it is let go and comes to rest.
struct Wobble {
    id: WindowId,
    /// What the window wobbles on: the default package's declared Wobbly (the product path),
    /// or the built-in reference.
    choice: SimulationChoice,
    to_and_fro: bool,
    /// How long the loop stalls before each loss, once the wobble drew its layer.
    stall: Duration,
    /// The rebuilds after which the held mesh rested (the simulation jumped over the gap),
    /// so that the drag went on.
    rested: usize,
}

impl Wobble {
    fn rect(&self, moved: bool) -> Rect<f64, koke_geom::GlobalLogical> {
        let x = if moved { 20.0 } else { 0.0 };
        let size = Size::new(f64::from(WINDOW.0), f64::from(WINDOW.1)).expect("a size");
        Rect::new(Point::new(x, 0.0), size).expect("a rect")
    }

    fn wobbles(s: &Session) -> bool {
        s.app.runtime.state().fx_under_way().wobbling == 1
    }

    /// Whether the window wobbles on `choice`'s path: a declared simulation's mesh, or the
    /// built-in's.
    fn wobbles_on(s: &Session, choice: &SimulationChoice) -> bool {
        let declared = s.app.runtime.state().fx().declared_under_way().wobbling;
        Self::wobbles(s) && declared == usize::from(matches!(choice, SimulationChoice::Declared(_)))
    }

    /// The drag goes on, back where it came from: the held mesh springs after it.
    fn drag_back(&mut self, s: &mut Session) {
        let back = self.rect(!self.to_and_fro);
        self.to_and_fro = !self.to_and_fro;
        let now = MonotonicClock.now();
        let state = s.app.runtime.state_mut();
        state.apply_effect(Effect::Wm(WmOp::Place(self.id, back)));
        state.fx_mut().drag_to(self.id, back, Scale120::ONE, now);
        state.redraw_moved();
    }
}

impl Midway for Wobble {
    fn start(&mut self, s: &mut Session, client: &mut TestClient) {
        let (from, to) = (self.rect(self.to_and_fro), self.rect(!self.to_and_fro));
        self.to_and_fro = !self.to_and_fro;
        let now = MonotonicClock.now();
        let state = s.app.runtime.state_mut();
        state.apply_effect(Effect::Wm(WmOp::Place(self.id, to)));
        let fx = state.fx_mut();
        fx.grab(
            self.id,
            &self.choice,
            from,
            Scale120::ONE,
            Point::new(from.left() + 5.0, from.top() + 5.0),
            now,
        );
        fx.drag_to(self.id, to, Scale120::ONE, now);
        state.redraw_moved();
        iterate_until(s, client, "the wobble draws its layer", |s| {
            count(s, IMAGE_LAYER) >= 1
        });
        assert!(Self::wobbles_on(s, &self.choice), "it wobbles on its path");
        std::thread::sleep(self.stall);
    }

    fn end(&mut self, s: &mut Session, client: &mut TestClient) {
        assert!(
            Self::wobbles_on(s, &self.choice),
            "a loss does not end a wobble"
        );
        // A rebuild whose first frame comes more than the simulation's longest step after
        // the last frame (`MAX_SIM_ADVANCE`: a slow rebuild, on a GPU that other tests share)
        // is a gap the simulation jumps: the held mesh rests, drawn without its layer
        // (ADR-006 decision 5). The drag goes on, and the wobble draws again.
        if !s.app.runtime.state().output_animating(first_output(s)) {
            self.rested += 1;
            self.drag_back(s);
        }
        iterate_until(
            s,
            client,
            "the wobble draws a layer of the new device",
            |s| count(s, IMAGE_LAYER) >= 1,
        );
        let now = MonotonicClock.now();
        let state = s.app.runtime.state_mut();
        state.fx_mut().release(self.id, now);
        state.redraw_moved();
        iterate_until(s, client, "the window comes to rest", |s| {
            s.app.runtime.state().fx_under_way().wobbling == 0
        });
    }
}

#[test]
fn a_hundred_losses_in_the_middle_of_a_wobble() {
    let env = GpuTestEnv::new("a_hundred_losses_in_the_middle_of_a_wobble");
    let (s, client, id) = wobbly_session(&env);
    let mut wobble = Wobble {
        id,
        choice: declared_wobbly(),
        to_and_fro: false,
        stall: Duration::ZERO,
        rested: 0,
    };
    hundred_losses(env, s, client, &mut wobble);
    eprintln!(
        "{} of {} rebuilds came after the simulation jumped",
        wobble.rested,
        LOSSES + 1
    );
}

/// Losses whose rebuild comes later than the simulation's longest step after the last frame
/// (`MAX_SIM_ADVANCE`; a loaded machine's rebuild, as a stall of the loop before each loss):
/// the simulation jumps over the gap and the held mesh rests (ADR-006 decision 5), drawn
/// without its layer; the drag goes on and the wobble draws a layer of the new device.
#[test]
fn losses_whose_rebuild_outlasts_the_simulations_step_in_the_middle_of_a_wobble() {
    let env = GpuTestEnv::new(
        "losses_whose_rebuild_outlasts_the_simulations_step_in_the_middle_of_a_wobble",
    );
    let (s, client, id) = wobbly_session(&env);
    let mut wobble = Wobble {
        id,
        choice: declared_wobbly(),
        to_and_fro: false,
        stall: MAX_SIM_ADVANCE + Duration::from_millis(100),
        rested: 0,
    };
    losses(env, s, client, &mut wobble, 3);
    assert_eq!(wobble.rested, 4, "each rebuild came after a jump");
}

/// The reference run on the built-in wobbly (J-6472: the tests' reference, which the product
/// path no longer takes): three losses in the middle of its wobble.
#[test]
fn losses_in_the_middle_of_a_built_in_wobble() {
    let env = GpuTestEnv::new("losses_in_the_middle_of_a_built_in_wobble");
    let (s, client, id) = wobbly_session(&env);
    let mut wobble = Wobble {
        id,
        choice: SimulationChoice::BuiltIn(WobblyParams::WAYFIRE),
        to_and_fro: false,
        stall: Duration::ZERO,
        rested: 0,
    };
    losses(env, s, client, &mut wobble, 3);
}

/// What a drag wobbles on in the session: the default package's declared Wobbly (kokeWM's
/// revision 1, which the session holds), as its rule picks it in a session that animates as
/// configured (the crate's tests pick no rule unless they ask for the configuration's
/// animations, which these do not).
fn declared_wobbly() -> SimulationChoice {
    SimulationChoice::Declared(crate::app::effects::simulations::default_wobbly::fx_wobbly(
        1,
    ))
}

/// A CPU clock that does not move: the declared effects' and simulations' CPU watch, which is
/// not what these tests look at, never stops an effect or rests a wobble of a debug build on a
/// GPU that other tests share (the bent decorations' tests do the same: J-6507).
#[derive(Debug)]
pub(super) struct Untimed;

impl crate::fx::CpuMeter for Untimed {
    fn taken(&self) -> Duration {
        Duration::ZERO
    }
}

/// A session with one window of two surfaces (so that the mesh bends its layer) and
/// Wayfire's springs on: the session, its client and the window.
fn wobbly_session(env: &GpuTestEnv) -> (Session, TestClient, WindowId) {
    let (mut s, mut client) = session(env);
    s.app
        .runtime
        .state_mut()
        .fx_mut()
        .set_cpu_meter(std::rc::Rc::new(Untimed));
    let toplevel = s.map_white_window(&mut client);
    let sub = client
        .create_subsurface(toplevel, (8, 8))
        .expect("a subsurface");
    client
        .attach_subsurface_shm(
            sub,
            ShmContents::White {
                width: 16,
                height: 16,
            },
        )
        .expect("its buffer");
    client.commit(toplevel).expect("the parent's commit");
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    let id = window_ids(&s)[0];
    (s, client, id)
}

/// A dragged window's wobble with its UI decoration bent with it (m6-plan U9): a white
/// window of one surface in its framed UI decoration, held and dragged 20 px each cycle (to
/// and fro), bent as its bent layer (the only layer: one surface has no raw layer to bend);
/// after the rebuild it still wobbles, drawn from a bent layer of the new device, until it is
/// let go and rests, its decoration drawn where it lies again and the bent layer gone.
struct DecoratedWobble {
    id: WindowId,
    choice: SimulationChoice,
    to_and_fro: bool,
    /// The frame's size; a glass decoration's: its mask is drawn with the bent layer.
    size: Size<f64, koke_geom::GlobalLogical>,
    glass: bool,
}

impl DecoratedWobble {
    /// The wobble of window `id` in its framed decoration (the bent layers' rig).
    fn framed(id: WindowId) -> Self {
        use crate::app::window_layers::bent::testing::INSETS;
        let size = Size::new(
            f64::from(WINDOW.0 + INSETS.left as i32 + INSETS.right as i32),
            f64::from(WINDOW.1 + INSETS.top as i32 + INSETS.bottom as i32),
        )
        .expect("a size");
        Self {
            id,
            choice: declared_wobbly(),
            to_and_fro: false,
            size,
            glass: false,
        }
    }

    fn rect(&self, moved: bool) -> Rect<f64, koke_geom::GlobalLogical> {
        let x = if moved { 20.0 } else { 0.0 };
        Rect::new(Point::new(x, 0.0), self.size).expect("a rect")
    }
}

impl Midway for DecoratedWobble {
    fn start(&mut self, s: &mut Session, client: &mut TestClient) {
        let (from, to) = (self.rect(self.to_and_fro), self.rect(!self.to_and_fro));
        self.to_and_fro = !self.to_and_fro;
        let now = MonotonicClock.now();
        let state = s.app.runtime.state_mut();
        state.apply_effect(Effect::Wm(WmOp::Place(self.id, to)));
        let fx = state.fx_mut();
        fx.grab(
            self.id,
            &self.choice,
            from,
            Scale120::ONE,
            Point::new(from.left() + 5.0, from.top() + 5.0),
            now,
        );
        fx.drag_to(self.id, to, Scale120::ONE, now);
        state.redraw_moved();
        // A glass decoration's mask is a layer too.
        let layers = if self.glass { 2 } else { 1 };
        iterate_until(s, client, "the wobble draws its bent layer", |s| {
            count(s, IMAGE_LAYER) >= layers
        });
        assert!(
            Wobble::wobbles_on(s, &self.choice),
            "it wobbles on its path"
        );
    }

    fn end(&mut self, s: &mut Session, client: &mut TestClient) {
        assert!(
            Wobble::wobbles_on(s, &self.choice),
            "a loss does not end a wobble"
        );
        if !s.app.runtime.state().output_animating(first_output(s)) {
            // The rebuild outlasted the simulation's step: the held mesh rested; the drag
            // goes on.
            let back = self.rect(!self.to_and_fro);
            self.to_and_fro = !self.to_and_fro;
            let now = MonotonicClock.now();
            let state = s.app.runtime.state_mut();
            state.apply_effect(Effect::Wm(WmOp::Place(self.id, back)));
            state.fx_mut().drag_to(self.id, back, Scale120::ONE, now);
            state.redraw_moved();
        }
        iterate_until(
            s,
            client,
            "the wobble draws a bent layer of the new device",
            |s| count(s, IMAGE_LAYER) >= 1,
        );
        let now = MonotonicClock.now();
        let state = s.app.runtime.state_mut();
        state.fx_mut().release(self.id, now);
        state.redraw_moved();
        iterate_until(s, client, "the window comes to rest", |s| {
            s.app.runtime.state().fx_under_way().wobbling == 0
        });
        iterate_until(s, client, "the direct path: the bent layer goes", |s| {
            count(s, IMAGE_LAYER) == 0
        });
    }
}

/// m6-plan U9's L2 of a loss mid-bend: losses in the middle of a wobble that bends a window's
/// UI decoration with it; each rebuild draws the bent layer again on the new device (one
/// device left, the census back to its baseline after each).
#[test]
fn losses_in_the_middle_of_a_wobble_that_bends_a_ui_decoration() {
    use crate::app::ui::paint::decorations::UiShows;
    use crate::app::window_layers::bent::testing::framed;
    let env = GpuTestEnv::new("losses_in_the_middle_of_a_wobble_that_bends_a_ui_decoration");
    let (mut s, mut client) = session(&env);
    s.app
        .runtime
        .state_mut()
        .fx_mut()
        .set_cpu_meter(std::rc::Rc::new(Untimed));
    let (width, height) = WINDOW;
    let (_, id) = map_decorated(&mut s, &mut client, ShmContents::White { width, height });
    let revision = framed(
        (width as u32, height as u32),
        koke_ui::Color(0xFF00_00FF),
        None,
    );
    let state = s.app.runtime.state_mut();
    state
        .ui_paint
        .published(id, Some(UiShows::Decoration(revision)));
    state.redraw_moved();
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    let mut wobble = DecoratedWobble::framed(id);
    losses(env, s, client, &mut wobble, 3);
}

/// The same with a glass decoration over a translucent window (the user's request of
/// 2026-11-16: the blur stays while a window is dragged): the glass's mask is drawn with the
/// bent layer, and each rebuild draws both again on the new device (one device left, the
/// census back to its baseline after each).
#[test]
fn losses_in_the_middle_of_a_wobble_that_bends_a_glass_decoration() {
    use crate::app::ui::paint::decorations::UiShows;
    let env = GpuTestEnv::new("losses_in_the_middle_of_a_wobble_that_bends_a_glass_decoration");
    let (mut s, mut client) = session(&env);
    s.app
        .runtime
        .state_mut()
        .fx_mut()
        .set_cpu_meter(std::rc::Rc::new(Untimed));
    let (width, height) = WINDOW;
    let sparse = ShmContents::Sparse {
        width,
        height,
        stride: width * 4,
    };
    let (_, id) = map_decorated(&mut s, &mut client, sparse);
    let revision = crate::app::effects::glass_tests::glass_decoration(
        (width as u32, height as u32),
        6.0,
        None,
        None,
    );
    let state = s.app.runtime.state_mut();
    state
        .ui_paint
        .published(id, Some(UiShows::Decoration(revision)));
    state.redraw_moved();
    let size = state.windows().rect(id).expect("a frame").size();
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    let mut wobble = DecoratedWobble {
        size,
        glass: true,
        ..DecoratedWobble::framed(id)
    };
    losses(env, s, client, &mut wobble, 3);
}

/// The open expo (the default package's, on the product path: the session's backend retired
/// today's Rust modes): each cycle opens it on the first output by its config action (groups
/// 1–4 on a row, the window in group 1) and sees it draw its thumbnails; the loss ends it.
struct Expo;

impl Midway for Expo {
    fn start(&mut self, s: &mut Session, client: &mut TestClient) {
        let state = s.app.runtime.state_mut();
        let opening = crate::app::overview::open::Opening::default();
        assert!(state.open_declared_by_action("expo", opening), "named");
        let output = first_output(s);
        assert_eq!(
            s.app.runtime.state().overview_shown(),
            Some((EXPO, output)),
            "the default package's expo opens"
        );
        iterate_until(s, client, "the expo draws its thumbnails", |s| {
            count(s, IMAGE_LAYER) >= 1
        });
        assert!(
            (s.app.runtime.state())
                .declared_overview_hits(output)
                .is_some(),
            "drawn as a declared mode"
        );
    }

    fn end(&mut self, s: &mut Session, _client: &mut TestClient) {
        assert_eq!(s.app.runtime.state().overview_shown(), None, "it ended");
    }
}

#[test]
fn a_hundred_losses_while_the_expo_is_open() {
    let env = GpuTestEnv::new("a_hundred_losses_while_the_expo_is_open");
    let (mut s, mut client) = session(&env);
    s.map_white_window(&mut client);
    let id = window_ids(&s)[0];
    groups_on_a_row(&mut s, &[(id, 1)]);
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    hundred_losses(env, s, client, &mut Expo);
}

/// An open declared mode (KO's sample's mode 1, a group grid drawn from thumbnails, as a host
/// of the fourth stage declares it): each cycle opens it on the first output and sees it draw
/// its thumbnails; the loss ends it (`End::Rebuilt`), what was drawn of it goes, and the
/// census comes back to its baseline (ADR-021: no holder of it outlives the device).
struct Declared;

impl Midway for Declared {
    fn start(&mut self, s: &mut Session, client: &mut TestClient) {
        use koke_policy::contract::OverviewModeId;

        use crate::app::overview::open::Opening;

        let output = first_output(s);
        assert!(
            s.app.runtime.state_mut().open_declared_mode(
                OverviewModeId(1),
                output,
                Opening::default()
            ),
            "the declared mode opens"
        );
        iterate_until(s, client, "the declared mode draws its thumbnails", |s| {
            count(s, IMAGE_LAYER) >= 1
        });
        assert!(
            (s.app.runtime.state())
                .declared_overview_hits(output)
                .is_some()
        );
    }

    fn end(&mut self, s: &mut Session, _client: &mut TestClient) {
        let state = s.app.runtime.state();
        assert_eq!(state.overview_shown(), None, "it ended");
        assert!(state.declared_overview_hits(first_output(s)).is_none());
    }
}

#[test]
fn losses_while_a_declared_mode_is_open() {
    let env = GpuTestEnv::new("losses_while_a_declared_mode_is_open");
    let (mut s, mut client) = session(&env);
    s.map_white_window(&mut client);
    let id = window_ids(&s)[0];
    groups_on_a_row(&mut s, &[(id, 1)]);
    let mut batch = vec![Command::ResetDeclarations];
    batch.extend(
        (crate::app::overview::modes::sample::modes().into_iter())
            .map(|m| Command::DeclareOverview(Box::new(m))),
    );
    s.app.runtime.state_mut().apply_commands(batch, 4);
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    losses(env, s, client, &mut Declared, 3);
}

/// A group switch's slide: each cycle switches the first output from group 1 to group 2,
/// sliding for 5 s, and sees it slide; after the rebuild the switch back at once ends it.
///
/// A gap of the loop longer than the simulation's longest step (`MAX_SIM_ADVANCE`: a slow
/// rebuild, or a stall, on a machine that other tests share) is jumped by the simulation, and
/// a jump puts every slide at its end (ADR-006 decision 5): a slide that a jump ended is told
/// from one that the loss ended by the simulation's jumps.
struct Slide {
    /// How long the loop stalls before each loss, once the slide drew a frame.
    stall: Duration,
    /// The rebuilds after which the slide was at its end (the simulation jumped over the
    /// gap).
    jumped: usize,
    /// The simulation's jumps once the cycle's slide drew its frame.
    jumps: u64,
}

/// How many switches a cycle makes at most for a slide that draws a frame before the
/// simulation jumps.
const SWITCHES: usize = 10;

impl Slide {
    fn new(stall: Duration) -> Self {
        Self {
            stall,
            jumped: 0,
            jumps: 0,
        }
    }

    fn switch(s: &mut Session, group: u32) {
        let output = PolicyOutputId(first_output(s).0);
        s.app.runtime.state_mut().apply_commands(
            vec![Command::ActivateGroup {
                output,
                group: PolicyGroupId(group),
                transition: None,
            }],
            2,
        );
    }

    /// Whether the output slides: the built-in wall, or the default package's slide (the
    /// session's: E4) on the switch's windows.
    fn slides(s: &mut Session) -> bool {
        let output = first_output(s);
        let fx = s.app.runtime.state_mut().fx_mut();
        fx.slide_started(output).is_some() || fx.declared_switch_under_way()
    }

    /// How many times the simulation jumped.
    fn jumps(s: &mut Session) -> u64 {
        s.app.runtime.state_mut().fx_mut().sim_jumps()
    }

    /// Switches back to group 1 at once, which ends a slide.
    fn back_at_once(s: &mut Session) {
        s.app
            .runtime
            .state_mut()
            .set_transition_defaults(Self::defaults(false));
        Self::switch(s, 1);
        assert!(!Self::slides(s), "the switch back at once ended it");
    }

    fn defaults(sliding: bool) -> TransitionDefaults {
        let mut defaults = TransitionDefaults::AT_ONCE;
        if sliding {
            defaults.set(
                Trigger::GroupSwitch,
                Some(TransitionSpec {
                    effect: EffectKind::Slide,
                    duration: LONG,
                    curve: koke_anim::Curve::wf_linear(),
                    params: None,
                }),
            );
        }
        defaults
    }
}

impl Midway for Slide {
    fn start(&mut self, s: &mut Session, client: &mut TestClient) {
        for _ in 0..SWITCHES {
            s.app
                .runtime
                .state_mut()
                .set_transition_defaults(Self::defaults(true));
            Self::switch(s, 2);
            assert!(Self::slides(s), "the switch slides");
            let jumps = Self::jumps(s);
            let before = s.app.stop.frames();
            iterate_until(s, client, "a frame of the slide", |s| {
                s.app.stop.frames() > before
            });
            if Self::slides(s) {
                let output = first_output(s);
                let fx = s.app.runtime.state_mut().fx_mut();
                assert!(
                    fx.declared_switch_under_way() && fx.slide_started(output).is_none(),
                    "the default package's slide, not the built-in wall"
                );
                self.jumps = Self::jumps(s);
                std::thread::sleep(self.stall);
                return;
            }
            assert!(
                Self::jumps(s) > jumps,
                "it slides on, unless the simulation jumped"
            );
            Self::back_at_once(s);
        }
        panic!("in {SWITCHES} switches the simulation jumped before each slide's frame");
    }

    fn end(&mut self, s: &mut Session, _client: &mut TestClient) {
        if !Self::slides(s) {
            assert!(
                Self::jumps(s) > self.jumps,
                "a loss does not end a slide (the simulation did not jump)"
            );
            self.jumped += 1;
        }
        Self::back_at_once(s);
    }
}

/// A session with a window in each of two groups on a row, whose switch slides however long a
/// loaded machine takes over it ([`Untimed`]).
fn sliding_session(env: &GpuTestEnv) -> (Session, TestClient) {
    let (mut s, mut client) = session(env);
    s.app
        .runtime
        .state_mut()
        .fx_mut()
        .set_cpu_meter(std::rc::Rc::new(Untimed));
    s.map_white_window(&mut client);
    s.map_white_window(&mut client);
    let ids = window_ids(&s);
    groups_on_a_row(&mut s, &[(ids[0], 1), (ids[1], 2)]);
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    (s, client)
}

#[test]
fn a_hundred_losses_in_the_middle_of_a_slide() {
    let env = GpuTestEnv::new("a_hundred_losses_in_the_middle_of_a_slide");
    let (s, client) = sliding_session(&env);
    let mut slide = Slide::new(Duration::ZERO);
    hundred_losses(env, s, client, &mut slide);
    eprintln!(
        "{} of {} rebuilds came after the simulation jumped",
        slide.jumped,
        LOSSES + 1
    );
    assert!(
        slide.jumped <= LOSSES,
        "at least one loss came without a jump, and did not end its slide"
    );
}

/// Losses whose rebuild comes later than the simulation's longest step after the last frame
/// (`MAX_SIM_ADVANCE`; a loaded machine's rebuild, as a stall of the loop before each loss):
/// the simulation jumps over the gap and the slide is at its end (ADR-006 decision 5), which
/// the cycle tells from a loss that ended it.
#[test]
fn losses_whose_rebuild_outlasts_the_simulations_step_in_the_middle_of_a_slide() {
    let env = GpuTestEnv::new(
        "losses_whose_rebuild_outlasts_the_simulations_step_in_the_middle_of_a_slide",
    );
    let (s, client) = sliding_session(&env);
    let mut slide = Slide::new(MAX_SIM_ADVANCE + Duration::from_millis(100));
    losses(env, s, client, &mut slide, 3);
    assert_eq!(slide.jumped, 4, "each rebuild came after a jump");
}

/// A minimize's squeeze (m7-plan 4.4's MINIMIZE): each cycle minimizes the window, which
/// squeezes for 5 s on the default package's effect standing for squeezimize, and sees it
/// run; after the rebuild the squeeze goes on or the loss ended it, and the window is restored
/// at once.
struct Squeeze {
    id: WindowId,
}

impl Squeeze {
    fn defaults(squeezing: bool) -> TransitionDefaults {
        let mut defaults = TransitionDefaults::AT_ONCE;
        if squeezing {
            defaults.set(
                Trigger::Minimize,
                Some(TransitionSpec {
                    effect: EffectKind::Squeezimize,
                    duration: LONG,
                    curve: koke_anim::Curve::wf_linear(),
                    params: None,
                }),
            );
        }
        defaults
    }

    fn minimize(s: &mut Session, id: WindowId, minimized: bool) {
        let state = s.app.runtime.state_mut();
        state.set_transition_defaults(Self::defaults(minimized));
        state.apply_effect(Effect::Wm(WmOp::SetMinimized(id, minimized)));
        state.redraw_moved();
    }
}

impl Midway for Squeeze {
    fn start(&mut self, s: &mut Session, client: &mut TestClient) {
        Self::minimize(s, self.id, true);
        assert_eq!(
            s.app.runtime.state().fx().declared_transitions(),
            1,
            "the default package's squeeze, not the built-in squeezimize"
        );
        let before = s.app.stop.frames();
        iterate_until(s, client, "a frame of the squeeze", |s| {
            s.app.stop.frames() > before + 1
        });
        assert_eq!(
            s.app.runtime.state().fx().declared_transitions(),
            1,
            "it squeezes on"
        );
    }

    fn end(&mut self, s: &mut Session, _client: &mut TestClient) {
        Self::minimize(s, self.id, false);
        assert_eq!(
            s.app.runtime.state().fx().declared_transitions(),
            0,
            "restored at once"
        );
    }
}

/// Losses in the middle of a minimize's squeeze on the default package's effect (the
/// declared path); the census back to its baseline after each.
#[test]
fn losses_in_the_middle_of_a_squeeze() {
    let env = GpuTestEnv::new("losses_in_the_middle_of_a_squeeze");
    let (mut s, mut client) = session(&env);
    s.map_white_window(&mut client);
    let id = window_ids(&s)[0];
    losses(env, s, client, &mut Squeeze { id }, 3);
}

/// grid's crossfade: each cycle places the window elsewhere (to and fro) with a 5 s
/// crossfade from a snapshot of its old contents; the loss ends it.
struct Crossfade {
    id: WindowId,
    to_and_fro: bool,
}

impl Midway for Crossfade {
    fn start(&mut self, s: &mut Session, client: &mut TestClient) {
        let to = if self.to_and_fro {
            (0.0, 0.0)
        } else {
            (160.0, 120.0)
        };
        self.to_and_fro = !self.to_and_fro;
        let size = Size::new(f64::from(WINDOW.0), f64::from(WINDOW.1)).expect("a size");
        let to = Rect::new(Point::new(to.0, to.1), size).expect("the new place");
        s.app.runtime.state_mut().apply_batch(vec![
            Effect::Transition(
                TransitionTarget::Resize(self.id),
                TransitionChoice::Declared(Animation {
                    effect: AnimationEffect::Crossfade,
                    duration: LONG,
                    curve: AnimationCurve::Linear,
                }),
            ),
            Effect::Wm(WmOp::Place(self.id, to)),
        ]);
        iterate_until(s, client, "the crossfade's snapshot", |s| {
            count(s, IMAGE_SNAPSHOT) == 1
        });
        assert_eq!(
            s.app.runtime.state().fx_under_way().crossfades,
            1,
            "a crossfade"
        );
        assert_eq!(
            s.app.runtime.state().fx().declared_under_way().crossfades,
            1,
            "the default package's state effect, not grid's built-in crossfade"
        );
    }

    fn end(&mut self, s: &mut Session, _client: &mut TestClient) {
        assert_eq!(
            s.app.runtime.state().fx_under_way().crossfades,
            0,
            "it ended"
        );
        assert_eq!(count(s, IMAGE_SNAPSHOT), 0, "its snapshot went");
    }
}

#[test]
fn a_hundred_losses_in_the_middle_of_a_crossfade() {
    let env = GpuTestEnv::new("a_hundred_losses_in_the_middle_of_a_crossfade");
    let (mut s, mut client) = session(&env);
    s.map_white_window(&mut client);
    let id = window_ids(&s)[0];
    hundred_losses(
        env,
        s,
        client,
        &mut Crossfade {
            id,
            to_and_fro: false,
        },
    );
}

/// The open cube (the default package's, on the product path): each cycle presses Alt, Ctrl
/// and the left button over the first output (groups 1–4 on a row) and sees the cube drawn;
/// the loss ends it, and the keys and the button are let go.
pub(super) struct Cube {
    pub(super) time_us: u64,
}

impl Cube {
    pub(super) fn next_time(&mut self) -> u64 {
        self.time_us += 1_000;
        self.time_us
    }
}

impl Midway for Cube {
    fn start(&mut self, s: &mut Session, client: &mut TestClient) {
        let output = first_output(s);
        let time_us = self.next_time();
        input(
            s,
            InputEvent::PointerMotionAbsolute {
                output,
                at: Point::new(160.0, 120.0),
                time_us,
            },
        );
        let t = self.next_time();
        key(s, KEY_LEFTALT, true, t);
        let t = self.next_time();
        key(s, KEY_LEFTCTRL, true, t);
        let time_us = self.next_time();
        input(
            s,
            InputEvent::PointerButton {
                button: BTN_LEFT,
                pressed: true,
                time_us,
            },
        );
        assert_eq!(
            s.app.runtime.state().overview_shown(),
            Some((CUBE, output)),
            "the default package's cube opens"
        );
        let before = s.app.stop.frames();
        iterate_until(s, client, "a frame of the cube", |s| {
            s.app.stop.frames() > before + 1
        });
        assert!(
            (s.app.runtime.state())
                .declared_overview_hits(output)
                .is_some(),
            "drawn as a declared mode"
        );
    }

    fn end(&mut self, s: &mut Session, _client: &mut TestClient) {
        assert_eq!(s.app.runtime.state().overview_shown(), None, "it ended");
        let time_us = self.next_time();
        input(
            s,
            InputEvent::PointerButton {
                button: BTN_LEFT,
                pressed: false,
                time_us,
            },
        );
        let t = self.next_time();
        key(s, KEY_LEFTCTRL, false, t);
        let t = self.next_time();
        key(s, KEY_LEFTALT, false, t);
    }
}

#[test]
fn a_hundred_losses_while_the_cube_is_open() {
    let env = GpuTestEnv::new("a_hundred_losses_while_the_cube_is_open");
    let (mut s, mut client) = session(&env);
    s.map_white_window(&mut client);
    s.map_white_window(&mut client);
    let ids = window_ids(&s);
    groups_on_a_row(&mut s, &[(ids[0], 1), (ids[1], 2)]);
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    hundred_losses(env, s, client, &mut Cube { time_us: 0 });
}

/// How many theme images the pointer's cursor keeps (`cursor.images`).
fn cursor_images(s: &Session) -> u64 {
    s.app
        .runtime
        .state()
        .census()
        .snapshot()
        .iter()
        .find(|(key, _)| key.name() == "cursor.images")
        .map_or(0, |(_, tally)| tally.count)
}

/// J-1891, J-2855 (`nested_effects_device_lost`'s census flake, `cursor.images` 1 → 2): the
/// theme images the cursor keeps are those its frames drew, whatever the loss. A grab's own
/// shape (the move cursor, `override_cursor`) that starts and ends between two frames is
/// never drawn, and the census keeps the default image alone; when the grab outlives a loss
/// (the e2e's IPC injection overtakes the host's release of the button), the rebuild's
/// redraw draws the move cursor, and its image stays, as the cache keeps every shape drawn
/// at a size in use. The e2e's baseline therefore holds the move cursor's image only if its
/// warm-up drew a frame while it dragged; its warm-up now waits for that frame.
#[test]
fn the_cursor_keeps_the_images_its_frames_drew_whatever_the_loss() {
    use smithay::input::pointer::CursorIcon;

    let env = GpuTestEnv::new("the_cursor_keeps_the_images_its_frames_drew_whatever_the_loss");
    let (mut s, mut client) = session(&env);
    let output = first_output(&s);
    let frames = s.app.stop.frames();
    input(
        &mut s,
        InputEvent::PointerMotionAbsolute {
            output,
            at: Point::new(100.0, 100.0),
            time_us: 1,
        },
    );
    s.until(&mut client, "a frame draws the cursor", |s, _| {
        s.app.stop.frames() > frames && s.settled()
    });
    let baseline = cursor_images(&s);
    assert_eq!(baseline, 2, "the default cursor, at each output's size");

    // A grab whose start and end come between two frames.
    let state = s.app.runtime.state_mut();
    state.override_cursor(Some(CursorIcon::Move));
    state.override_cursor(None);
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    assert_eq!(
        cursor_images(&s),
        baseline,
        "the move cursor was never drawn"
    );

    // A grab that outlives a loss: the rebuild's redraw draws its shape.
    s.app
        .runtime
        .state_mut()
        .override_cursor(Some(CursorIcon::Move));
    let rebuilds = s.app.recovery.rebuilds();
    s.app.inject_gpu_lost();
    s.until(&mut client, "the device is rebuilt", |s, _| {
        s.app.recovery.rebuilds() > rebuilds || s.app.stop.is_stopping()
    });
    assert!(!s.app.stop.is_stopping(), "{:?}", s.app.stop.reason());
    s.until(&mut client, "a frame of the new device flips", |s, _| {
        s.app.recovery.deadline().is_none()
    });
    s.app.runtime.state_mut().override_cursor(None);
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    // The default image and the move cursor's, at the size of each output (both outputs'
    // frames take the image of the shape shown).
    assert_eq!(
        cursor_images(&s),
        2 * baseline,
        "the move cursor the rebuild drew is kept after the grab"
    );
    drop(client);
    s.end();
    env.finish();
}

/// The glasses' blur, summed over the outputs, since the device was made (`kokectl effects
/// status`).
pub(super) fn glass_blurs(s: &Session) -> u64 {
    s.app
        .runtime
        .state()
        .blur_status()
        .iter()
        .map(|(_, status)| status.glass.runs)
        .sum()
}

/// The wave 4b audit (J-4861; C-21's "the glass blurs on the new device"): a window's glass
/// decoration blurs again on the device rebuilt after each loss. A glass's blurs are cached
/// under its element's id, and Smithay asks no capture of a frame whose elements did not
/// change: the new device's backdrops do not hold the lost device's blurs, so the glass blurs
/// anew (`EffectOps::holds`; J-4861's (c)), else they would draw nothing.
#[test]
fn a_glass_decoration_blurs_again_after_each_loss() {
    use crate::app::effects::glass_tests::glass_decoration;
    use crate::app::ui::paint::decorations::UiShows;
    let env = GpuTestEnv::new("a_glass_decoration_blurs_again_after_each_loss");
    let (mut s, mut client) = session(&env);
    let (width, height) = WINDOW;
    let (_, id) = map_decorated(&mut s, &mut client, ShmContents::White { width, height });
    let revision = glass_decoration((width as u32, height as u32), 6.0, None, None);
    let state = s.app.runtime.state_mut();
    state
        .ui_paint
        .published(id, Some(UiShows::Decoration(revision)));
    state.redraw_moved();
    iterate_until(&mut s, &mut client, "the glass blurs", |s| {
        glass_blurs(s) > 0
    });
    for n in 1..=3 {
        let rebuilds = s.app.recovery.rebuilds();
        s.app.inject_gpu_lost();
        s.until(&mut client, "the device is rebuilt", |s, _| {
            s.app.recovery.rebuilds() > rebuilds || s.app.stop.is_stopping()
        });
        assert!(
            !s.app.stop.is_stopping(),
            "loss {n}: {:?}",
            s.app.stop.reason()
        );
        iterate_until(
            &mut s,
            &mut client,
            &format!("loss {n}: the glass blurs on the new device"),
            |s| glass_blurs(s) > 0,
        );
        assert_eq!(count(&mut s, DEVICES), 1, "loss {n}: one device");
    }
    drop(client);
    s.end();
    env.finish();
}
