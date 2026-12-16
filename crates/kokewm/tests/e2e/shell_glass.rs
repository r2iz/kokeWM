// SPDX-License-Identifier: GPL-3.0-or-later
//! The glass and bending combinations of F1 (m6-plan F1's note of 2026-10-23): what each
//! rides on ([`Rides`]: an edge of `shell_edges`, a drag, kokewm's exit), the tests that take
//! it ([`GlassCombination::taken_by`]), and the windows of the nested sessions' scenes
//! (`nested_shell`, whose policy is `nested_shell/ShellEdges.cs`):
//!
//! - [`MaximizedWindow`]: a maximized window whose state requests go on through every edge and
//!   which stays maximized after each; with its insets watched ([`MaximizedWindow::glass`]), it
//!   is restored and maximized again while the session is locked (each state's insets kokeWM
//!   switches to by itself, with the host stopped too), and after each edge it shows the
//!   maximized frame of glass and is configured to the output inside it.
//! - [`GlassWindow`]: a window under a frame of glass, dragged with wobbly before the edges
//!   ([`GlassWindow::drag`]: it wobbles, and rests where it was dropped); after each edge it
//!   shows its frame, and after a loss its output blurs again on the new device.
//! - [`AwaitedRebuild`]: a window whose decoration the policy rebuilds from its title, retitled
//!   while the host is stopped (the new host answers kokeWM's notice), while the host is
//!   stopped before the GiveUp's kills (kokeWM asks the stopped host, which never answers;
//!   the first disconnect ends that notice, so none is in flight at the GiveUp itself; a
//!   GiveUp with a notice in flight is the drive's L2), and after the GiveUp (the window
//!   draws the lifetime stages' tree: the default stage's or the emergency frame, not the
//!   policy's; no notice asked, no answer).
//! - [`GlassWindow`]'s drag is told apart from the other glass: nothing blurs before it, and
//!   the host's screen shows its frame's band where it rests (I3-3).
//!
//! [`Scenes`] takes several scenes through the same edges.

use std::time::Duration;

use koke_ipc::reply::{self, UiInsets, UiWindow};
use koke_ipc::{Request, Response};
use kokewm_core::testkit::client::{
    ClientToplevel, DecorationMode, SeatEvent, ShmContents, TestClient,
};
use kokewm_core::testkit::input_codes::BTN_LEFT;

use crate::deadline::poll;
use crate::input_client::InputClient;
use crate::kokewm::Kokewm;
use crate::nested_policy::{FLAGGED_APP, REBUILD_ANSWERED, REBUILD_ASKED, WINDOW};
use crate::shell_edges::{Edge, EdgeScene, GAVE_UP};
use crate::shell_ipc::Ipc;
use crate::stats_log::{FrameLine, Outcome};
use crate::sway::HeadlessSway;

/// How long kokewm may take to configure, decorate or blur a window after an edge.
const TIMEOUT: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(20);

/// The insets of `nested_shell/ShellEdges.cs`'s decorations: the frame of glass, maximized
/// and not, and the title bar the policy rebuilds.
pub(crate) const GLASS: UiInsets = UiInsets {
    top: 32,
    right: 6,
    bottom: 6,
    left: 6,
};
pub(crate) const GLASS_MAXIMIZED: UiInsets = UiInsets {
    top: 30,
    right: 0,
    bottom: 0,
    left: 0,
};
pub(crate) const REBUILT: UiInsets = UiInsets {
    top: 24,
    right: 2,
    bottom: 2,
    left: 2,
};
/// The insets of what a window draws after the GiveUp, by the lifetime stages (m6-plan 4.3):
/// the default stage's tree (the copy's default package, the C# default decoration) or, with
/// no default stage, kokeWM's emergency frame; both have the same (C-49).
const AFTER_THE_GIVE_UP: UiInsets = UiInsets {
    top: 28,
    right: 3,
    bottom: 3,
    left: 3,
};

/// What `kokectl debug ui` says of a window that shows a decoration's revision, and of one
/// that shows kokeWM's emergency frame.
const DECORATED: &str = "decorated";
const EMERGENCY: &str = "emergency";

/// A combination of F1's with the glass and the bending.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum GlassCombination {
    /// A window with glass under it, dragged with wobbly.
    GlassWindowDuringAWobblyDrag,
    /// A device loss while the blur's guard has fallen back to the tint.
    LossWhileTheBlurFallsBack,
    /// The host gone, and given up on, while a rebuild's answer is awaited.
    HostGoneWhileARebuildWaits,
    /// kokewm ending while it writes the copy of the last good declarations.
    ExitWhileTheCopyIsWritten,
    /// Maximize and restore, their insets' cases, under the lock.
    MaximizeAndInsetsUnderLock,
}

/// What a combination rides on.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Rides {
    /// The edges of a run, in order.
    Edges(&'static [Edge]),
    /// A window's drag through the host's pointer (a nested session).
    Drag,
    /// kokewm's exit (SIGTERM).
    Exit,
}

impl GlassCombination {
    /// Every combination of the note.
    pub(crate) const ALL: [Self; 5] = [
        Self::GlassWindowDuringAWobblyDrag,
        Self::LossWhileTheBlurFallsBack,
        Self::HostGoneWhileARebuildWaits,
        Self::ExitWhileTheCopyIsWritten,
        Self::MaximizeAndInsetsUnderLock,
    ];

    /// What it rides on.
    pub(crate) fn rides_on(self) -> Rides {
        match self {
            Self::GlassWindowDuringAWobblyDrag => Rides::Drag,
            Self::LossWhileTheBlurFallsBack => Rides::Edges(&[Edge::DeviceLoss]),
            Self::HostGoneWhileARebuildWaits => Rides::Edges(&[Edge::PolicyHang, Edge::GiveUp]),
            Self::ExitWhileTheCopyIsWritten => Rides::Exit,
            Self::MaximizeAndInsetsUnderLock => Rides::Edges(&[Edge::Lock]),
        }
    }

    /// The tests that take it: each one's file (from the repository's root) and name. A loss
    /// while the blur falls back is the effects' L2 (no e2e session can make its blur fall
    /// back: the budget is fixed, and nothing injects an allocation failure); the e2e takes the
    /// glass through losses while it blurs.
    pub(crate) fn taken_by(self) -> &'static [(&'static str, &'static str)] {
        const NESTED_SHELL: &str = "crates/kokewm/tests/e2e/nested_shell.rs";
        match self {
            Self::GlassWindowDuringAWobblyDrag | Self::HostGoneWhileARebuildWaits => {
                &[(NESTED_SHELL, "nested_shell_edges")]
            }
            Self::LossWhileTheBlurFallsBack => &[
                (NESTED_SHELL, "nested_shell_device_lost"),
                (
                    "crates/kokewm-core/src/app/effects/tests.rs",
                    "a_loss_while_the_blur_falls_back_keeps_the_tint_to_the_end_of_its_cooling",
                ),
            ],
            Self::ExitWhileTheCopyIsWritten => &[(
                "crates/kokewm/tests/e2e/nested_ui_last_good.rs",
                "nested_ui_last_good_restart",
            )],
            Self::MaximizeAndInsetsUnderLock => &[
                (NESTED_SHELL, "nested_shell_edges"),
                (
                    "crates/kokewm/tests/e2e/headless_shell_edges.rs",
                    "headless_shell_edges_frame",
                ),
            ],
        }
    }
}

/// The scenes of a run, each through the same edges in the order given.
pub(crate) struct Scenes<'s>(pub(crate) Vec<&'s mut dyn EdgeScene>);

impl EdgeScene for Scenes<'_> {
    fn during(&mut self, edge: Edge) {
        for scene in &mut self.0 {
            scene.during(edge);
        }
    }

    fn before_give_up(&mut self) {
        for scene in &mut self.0 {
            scene.before_give_up();
        }
    }

    fn after(&mut self, edge: Edge) {
        for scene in &mut self.0 {
            scene.after(edge);
        }
    }
}

/// A server-side decorated window of a scene, told apart in `kokectl debug ui` by its app id.
pub(crate) struct SceneWindow {
    client: InputClient,
    window: ClientToplevel,
    app_id: &'static str,
}

impl SceneWindow {
    /// Maps a white window of `app_id`, titled `title`, that asks for server-side
    /// decorations.
    pub(crate) fn map(kokewm: &Kokewm, app_id: &'static str, title: &str) -> Self {
        let mut client = InputClient::connect(kokewm);
        let window = client.map_with(WINDOW, |c, t| {
            c.set_app_id(t, app_id).expect("an app id");
            c.set_title(t, title).expect("a title");
            c.decorate(t, Some(DecorationMode::Server))
                .expect("kokewm offers xdg-decoration");
        });
        Self {
            client,
            window,
            app_id,
        }
    }

    fn client(&mut self) -> &mut TestClient {
        self.client.client()
    }

    /// Waits until kokewm holds a decoration of it that `done` takes, and gives it.
    ///
    /// # Panics
    /// If it does not within the timeout.
    pub(crate) fn until_shown(
        &self,
        ipc: &Ipc,
        what: &str,
        done: impl Fn(&UiWindow) -> bool,
    ) -> UiWindow {
        let mut last = None;
        let shown = poll(TIMEOUT, POLL, || {
            last = ipc.ui_of(self.app_id);
            last.clone().filter(|w| done(w))
        });
        shown.unwrap_or_else(|| panic!("{what}: {} shows {last:?}", self.app_id))
    }
}

/// A maximized window: see the module documentation.
pub(crate) struct MaximizedWindow<'a> {
    client: InputClient,
    window: ClientToplevel,
    insets: Option<MaximizedInsets<'a>>,
}

/// What [`MaximizedWindow::glass`] watches of its insets.
struct MaximizedInsets<'a> {
    ipc: &'a Ipc,
    app_id: &'static str,
    /// The output's logical size.
    output: (i32, i32),
    /// kokeWM gave up on the host: the window shows kokeWM's own decoration.
    given_up: bool,
}

impl MaximizedWindow<'static> {
    /// Maps a window on `kokewm` and maximizes it.
    ///
    /// # Panics
    /// If kokewm does not configure it maximized.
    pub(crate) fn map(kokewm: &Kokewm) -> Self {
        let mut client = InputClient::connect(kokewm);
        let window = client.map(WINDOW);
        MaximizedWindow {
            client,
            window,
            insets: None,
        }
        .maximized()
    }
}

impl<'a> MaximizedWindow<'a> {
    /// Maps a window of `app_id` under `nested_shell`'s frame of glass and maximizes it; its
    /// insets are watched over `ipc`.
    ///
    /// # Panics
    /// If kokewm does not configure it maximized inside the maximized frame.
    pub(crate) fn glass(kokewm: &Kokewm, ipc: &'a Ipc, app_id: &'static str) -> Self {
        let SceneWindow { client, window, .. } = SceneWindow::map(kokewm, app_id, "maximized");
        let output = first_output(ipc);
        let scene = MaximizedWindow {
            client,
            window,
            insets: Some(MaximizedInsets {
                ipc,
                app_id,
                output,
                given_up: false,
            }),
        }
        .maximized();
        let mut scene = scene;
        scene.expect_insets("maximized");
        scene
    }

    fn maximized(mut self) -> Self {
        self.client
            .client()
            .set_maximized(self.window)
            .expect("a maximize request");
        self.settle("maximized", true);
        self
    }

    /// Acknowledges the latest configure (with a buffer of its size) until the window was last
    /// configured `maximized` or not and has no configure left to acknowledge.
    fn settle(&mut self, what: &str, maximized: bool) {
        let window = self.window;
        let client = self.client.client();
        let done = poll(TIMEOUT, POLL, || {
            client.roundtrip_blocking().expect("a round trip");
            if client.is_configured(window) {
                acknowledge(client, window);
                return None;
            }
            client
                .last_configure(window)
                .is_some_and(|c| c.maximized == maximized)
                .then_some(())
        });
        assert!(
            done.is_some(),
            "{what}: the window's latest configure {:?}",
            client.last_configure(window)
        );
    }

    /// The maximized window shows the maximized frame of glass (kokeWM's own decoration once
    /// it gave up on the host) and is configured to the output inside it.
    fn expect_insets(&mut self, what: &str) {
        let Some(watched) = &self.insets else {
            return;
        };
        let shown = until_drawn(watched.ipc, watched.app_id, what, |w| {
            watched.given_up || w.insets == GLASS_MAXIMIZED
        });
        let (width, height) = watched.output;
        let inside = (
            width - (shown.insets.left + shown.insets.right) as i32,
            height - (shown.insets.top + shown.insets.bottom) as i32,
        );
        let output = watched.output;
        let configured = self
            .client
            .client()
            .last_configure(self.window)
            .map(|c| c.size);
        assert_eq!(
            configured,
            Some(inside),
            "{what}: the window inside its insets {:?} on the output {output:?}",
            shown.insets,
        );
    }
}

impl EdgeScene for MaximizedWindow<'_> {
    fn during(&mut self, edge: Edge) {
        let watched = self.insets.as_ref().is_some_and(|w| !w.given_up);
        if watched && edge == Edge::Lock {
            // Restored and maximized again under the lock: kokeWM switches the insets by
            // itself (the host need not answer), each with its state's configure.
            self.client
                .client()
                .unset_maximized(self.window)
                .expect("a restore request");
            self.settle("restored under the lock", false);
            if let Some(w) = &self.insets {
                until_drawn(w.ipc, w.app_id, "restored under the lock", |s| {
                    s.insets == GLASS
                });
            }
        }
        let client = self.client.client();
        client
            .set_maximized(self.window)
            .unwrap_or_else(|e| panic!("during {edge:?}: a maximize request: {e:?}"));
        client
            .roundtrip_blocking()
            .unwrap_or_else(|e| panic!("during {edge:?}: the window's client: {e:?}"));
    }

    fn after(&mut self, edge: Edge) {
        if let Some(w) = &mut self.insets {
            w.given_up |= edge == Edge::GiveUp;
        }
        self.settle(&format!("after {edge:?}"), true);
        self.expect_insets(&format!("after {edge:?}"));
    }
}

/// Acknowledges `window`'s latest configure with a white buffer of its size (the window's own
/// when it leaves the size to the client).
fn acknowledge(client: &mut TestClient, window: ClientToplevel) {
    let (width, height) = client
        .last_configure(window)
        .map(|c| c.size)
        .filter(|&(w, h)| w > 0 && h > 0)
        .unwrap_or(WINDOW);
    client
        .ack_configure_and_attach_shm(window, ShmContents::White { width, height })
        .expect("the configure acknowledged");
}

/// Waits until the one window of `app_id` shows a decoration's revision or kokeWM's emergency
/// frame that `done` takes.
fn until_drawn(ipc: &Ipc, app_id: &str, what: &str, done: impl Fn(&UiWindow) -> bool) -> UiWindow {
    let mut last = None;
    let shown = poll(TIMEOUT, POLL, || {
        last = ipc.ui_of(app_id);
        last.clone()
            .filter(|w| (w.shows == DECORATED || w.shows == EMERGENCY) && done(w))
    });
    shown.unwrap_or_else(|| panic!("{what}: {app_id} shows {last:?}"))
}

/// The first output's logical size.
fn first_output(ipc: &Ipc) -> (i32, i32) {
    let response = ipc.ask(&Request::Outputs);
    let Response::Ok(payload) = response else {
        panic!("the outputs were refused: {response:?}");
    };
    let outputs: reply::Outputs = reply::decode(payload).expect("the outputs");
    let output = outputs.outputs.first().expect("an output");
    (output.width, output.height)
}

/// A window under a frame of glass: see the module documentation.
pub(crate) struct GlassWindow<'a> {
    ipc: &'a Ipc,
    window: SceneWindow,
    given_up: bool,
}

/// Where a drag takes hold of the glass window (in the output; the policy opens every window
/// at (300, 200)), and how far it takes it.
const GRIP: (f64, f64) = (400.0, 300.0);
const DRAG: (f64, f64) = (500.0, 300.0);
/// The pointer's steps on the way.
const STEPS: u32 = 12;
/// The frames a wobble draws after the release, at the least (`nested_wobbly`'s).
const MIN_WOBBLE_FRAMES: usize = 30;

impl<'a> GlassWindow<'a> {
    /// Maps a window of `app_id` under `nested_shell`'s frame of glass.
    pub(crate) fn map(kokewm: &Kokewm, ipc: &'a Ipc, app_id: &'static str) -> Self {
        let window = SceneWindow::map(kokewm, app_id, "glass");
        window.until_shown(ipc, "the frame of glass", |w| {
            w.shows == DECORATED && w.insets == GLASS
        });
        Self {
            ipc,
            window,
            given_up: false,
        }
    }

    /// Drags the window with the host's pointer of `sway` (it must be on top at the grip): it
    /// wobbles after the release (kokewm draws frames, which `stats` reads, without a commit of
    /// the window) and rests where it was dropped, still under its frame, and its glass blurs
    /// again. The blurs are this window's (I3-3): no glass blurred while the scene stood still
    /// before the press (the maximized window's lies at the bottom, with nothing below it to
    /// change, and the rebuilt window has none), and the host's screen shows the frame's band
    /// over the maximized window's white where the window rests.
    ///
    /// # Panics
    /// If the pointer does not land on it, it does not wobble, or does not rest where dropped.
    pub(crate) fn drag(&mut self, sway: &mut HeadlessSway, stats: impl Fn() -> Vec<FrameLine>) {
        let toplevel = self.window.window;
        let input = sway.input();
        input.pointer_at(GRIP.0, GRIP.1).expect("a motion");
        let c = &mut self.window.client;
        c.until("the pointer is on the glass window", |c| {
            c.pointer_position()
                .is_some_and(|(on, _)| on == Some(toplevel))
        });
        let (_, held) = c.client().pointer_position().expect("a pointer position");
        let before = still_blurs(self.ipc);
        input.button(BTN_LEFT, true).expect("the press");
        c.until("the client gets the press", |c| {
            c.seat_events()
                .iter()
                .any(|e| matches!(e, SeatEvent::Button { pressed: true, .. }))
        });
        c.client().request_move(toplevel).expect("the move request");
        c.client()
            .roundtrip_blocking()
            .expect("kokewm takes the move request");
        for step in 1..=STEPS {
            let along = f64::from(step) / f64::from(STEPS);
            input
                .pointer_at(GRIP.0 + DRAG.0 * along, GRIP.1 + DRAG.1 * along)
                .expect("a motion");
        }
        input.button(BTN_LEFT, false).expect("the release");
        let released = stats().len();
        let wobbled = poll(TIMEOUT, POLL, || {
            let frames = stats()[released..]
                .iter()
                .filter(|line| line.outcome == Outcome::Submitted)
                .count();
            (frames >= MIN_WOBBLE_FRAMES).then_some(())
        });
        assert!(
            wobbled.is_some(),
            "the release drew fewer than {MIN_WOBBLE_FRAMES} frames"
        );
        input
            .pointer_at(GRIP.0 + DRAG.0, GRIP.1 + DRAG.1 + 1.0)
            .expect("a motion");
        input
            .pointer_at(GRIP.0 + DRAG.0, GRIP.1 + DRAG.1)
            .expect("a motion");
        c.until("the window rests where it was dropped", |c| {
            c.pointer_position().is_some_and(|(on, at)| {
                on == Some(toplevel) && (at.0 - held.0).abs() <= 1.0 && (at.1 - held.1).abs() <= 1.0
            })
        });
        self.window
            .until_shown(self.ipc, "the frame of glass after the drag", |w| {
                w.shows == DECORATED && w.insets == GLASS
            });
        let again = poll(TIMEOUT, POLL, || (blurs(self.ipc) > before).then_some(()));
        assert!(again.is_some(), "the glass blurs no more after the drag");
        let client = (GRIP.0 + DRAG.0 - held.0, GRIP.1 + DRAG.1 - held.1);
        let shown =
            crate::screen::wait_until(sway, TIMEOUT, |screen| band_over_white(screen, client));
        if let Err(screen) = shown {
            panic!(
                "the frame's band is not where the window rests (client at {client:?}): {:?}",
                band_samples(&screen, client)
            );
        }
    }
}

/// The blurs once they stood still for a second (none computed in it).
fn still_blurs(ipc: &Ipc) -> u64 {
    let mut last = blurs(ipc);
    let still = poll(TIMEOUT, Duration::from_secs(1), || {
        let now = blurs(ipc);
        let was = std::mem::replace(&mut last, now);
        (now == was).then_some(now)
    });
    still.expect("the glasses blur on while the scene stands still")
}

/// Points of the host's screen, output px.
type ScreenPoints = [(u32, u32); 3];

/// Points of the host's screen in the lower half of the frame's band of a window whose client
/// area lies at `client` (output px, scale 1): past its title, clear of the gloss and the
/// border; and points of the client area right below.
fn band_points(client: (f64, f64)) -> (ScreenPoints, ScreenPoints) {
    let (x, y) = (client.0.round() as u32, client.1.round() as u32);
    let w = WINDOW.0 as u32;
    let xs = [x + w / 2 + 20, x + w * 3 / 4, x + w - 16];
    (xs.map(|x| (x, y - 6)), xs.map(|x| (x, y + 10)))
}

/// Whether `screen` shows the frame's band (its tint over white: not white) above the white
/// client area at `client`.
fn band_over_white(screen: &crate::image::RgbImage, client: (f64, f64)) -> bool {
    let (band, area) = band_points(client);
    let white = |p: [u8; 3]| p.iter().all(|&c| c >= 250);
    band.iter().all(|&(x, y)| !white(screen.pixel(x, y)))
        && area.iter().all(|&(x, y)| white(screen.pixel(x, y)))
}

/// The pixels [`band_over_white`] reads.
fn band_samples(screen: &crate::image::RgbImage, client: (f64, f64)) -> Vec<[u8; 3]> {
    let (band, area) = band_points(client);
    band.iter()
        .chain(&area)
        .map(|&(x, y)| screen.pixel(x, y))
        .collect()
}

/// The blurs the outputs computed since the GPU device was made.
fn blurs(ipc: &Ipc) -> u64 {
    ipc.effects().blur.iter().map(|b| b.blurs).sum()
}

impl EdgeScene for GlassWindow<'_> {
    fn during(&mut self, _edge: Edge) {}

    fn after(&mut self, edge: Edge) {
        self.given_up |= edge == Edge::GiveUp;
        let given_up = self.given_up;
        until_drawn(
            self.ipc,
            self.window.app_id,
            &format!("after {edge:?}"),
            |w| given_up || w.insets == GLASS,
        );
        if edge == Edge::DeviceLoss && !given_up {
            // The loss forgot the lost device's counts (`Effects::device_lost`): a count is
            // the new device's own blur.
            let blurred = poll(TIMEOUT, POLL, || (blurs(self.ipc) > 0).then_some(()));
            assert!(
                blurred.is_some(),
                "after {edge:?}: the new device blurs no glass"
            );
        }
    }
}

/// A window whose decoration the policy rebuilds from its title: see the module
/// documentation.
pub(crate) struct AwaitedRebuild<'a> {
    kokewm: &'a Kokewm,
    ipc: &'a Ipc,
    window: SceneWindow,
    titles: u32,
    /// Before the hang: the answers kokewm logged and the revision the window showed.
    before_hang: Option<(usize, u64)>,
    /// Before the GiveUp's kills: the answers kokewm logged.
    answered_before_give_up: Option<usize>,
    given_up: bool,
}

impl<'a> AwaitedRebuild<'a> {
    /// Maps a window of the policy's rebuilt decoration (its app id [`FLAGGED_APP`]), titled
    /// without the badge, once kokewm logged the answer to its first notice.
    pub(crate) fn map(kokewm: &'a Kokewm, ipc: &'a Ipc) -> Self {
        let answered = count(kokewm, REBUILD_ANSWERED);
        let window = SceneWindow::map(kokewm, FLAGGED_APP, "plain");
        let done = poll(TIMEOUT, POLL, || {
            (count(kokewm, REBUILD_ANSWERED) > answered).then_some(())
        });
        assert!(
            done.is_some(),
            "the first rebuild of the window is answered"
        );
        window.until_shown(ipc, "the rebuilt title bar", |w| {
            w.shows == DECORATED && w.insets == REBUILT
        });
        Self {
            kokewm,
            ipc,
            window,
            titles: 0,
            before_hang: None,
            answered_before_give_up: None,
            given_up: false,
        }
    }

    fn retitle(&mut self, why: &str) {
        self.titles += 1;
        let title = format!("[!] {why} {}", self.titles);
        let window = self.window.window;
        let client = self.window.client();
        client.set_title(window, &title).expect("a new title");
        client.commit(window).expect("a commit");
        client.roundtrip_blocking().expect("kokewm has the title");
    }
}

impl EdgeScene for AwaitedRebuild<'_> {
    fn during(&mut self, edge: Edge) {
        if edge == Edge::PolicyHang {
            let shown = self
                .ipc
                .ui_of(FLAGGED_APP)
                .expect("the window's decoration");
            self.before_hang = Some((
                count(self.kokewm, REBUILD_ANSWERED),
                shown.revision.expect("a revision"),
            ));
            self.retitle("while the host hangs");
        }
    }

    fn before_give_up(&mut self) {
        // Starts from a notice of the new title to the stopped host, which never answers it
        // (I3-1). The first disconnect ends it (`host_gone`) and the hosts after are killed
        // before they declare, so none is in flight at the GiveUp itself: a GiveUp with a
        // notice in flight is the drive's L2
        // (`a_give_up_with_a_notice_in_flight_tells_no_more_and_draws_the_stage_after_it`).
        self.answered_before_give_up = Some(count(self.kokewm, REBUILD_ANSWERED));
        let asked = count(self.kokewm, REBUILD_ASKED);
        self.retitle("while the host is given up on");
        let in_flight = poll(TIMEOUT, POLL, || {
            (count(self.kokewm, REBUILD_ASKED) > asked).then_some(())
        });
        assert!(
            in_flight.is_some(),
            "before the GiveUp: kokewm asks the stopped host for the new title's rebuild"
        );
    }

    fn after(&mut self, edge: Edge) {
        let what = format!("after {edge:?}");
        match edge {
            Edge::PolicyHang => {
                let (answered, revision) = self.before_hang.take().expect("marked in the hang");
                let done = poll(TIMEOUT, POLL, || {
                    (count(self.kokewm, REBUILD_ANSWERED) > answered).then_some(())
                });
                assert!(
                    done.is_some(),
                    "{what}: the next host answers no notice of the new title"
                );
                until_drawn(self.ipc, FLAGGED_APP, &what, |w| {
                    w.shows == DECORATED
                        && w.insets == REBUILT
                        && w.revision.is_some_and(|r| r > revision)
                });
            }
            Edge::GiveUp => {
                self.given_up = true;
                let answered = self
                    .answered_before_give_up
                    .take()
                    .expect("marked before the kills");
                until_drawn(self.ipc, FLAGGED_APP, &what, |w| {
                    w.insets == AFTER_THE_GIVE_UP
                });
                // A title after the GiveUp: kokewm has it once the client's roundtrip is
                // answered, and has been through a loop iteration (its decorations' notices
                // among it) after the commit once a second one is.
                self.retitle("after the give-up");
                self.window
                    .client()
                    .roundtrip_blocking()
                    .expect("kokewm has been through a loop since");
                let log = self.kokewm.log();
                let asked_after = log
                    .lines()
                    .skip_while(|l| !l.contains(GAVE_UP))
                    .filter(|l| l.contains(REBUILD_ASKED))
                    .count();
                assert_eq!(asked_after, 0, "{what}: no host to ask for a rebuild");
                assert_eq!(
                    count(self.kokewm, REBUILD_ANSWERED),
                    answered,
                    "{what}: the notice to the stopped host is answered by no host"
                );
            }
            _ => {
                let given_up = self.given_up;
                until_drawn(self.ipc, FLAGGED_APP, &what, |w| {
                    given_up || (w.shows == DECORATED && w.insets == REBUILT)
                });
            }
        }
    }
}

/// How many lines of `kokewm`'s log so far hold `mark`.
fn count(kokewm: &Kokewm, mark: &str) -> usize {
    kokewm.log().lines().filter(|l| l.contains(mark)).count()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{GlassCombination, Rides};
    use crate::shell_edges::{Place, check_order};

    /// Each combination rides on edges an e2e run can take in that order, on a drag or on the
    /// exit.
    #[test]
    fn each_combination_rides_on_what_an_e2e_session_has() {
        for combination in GlassCombination::ALL {
            match combination.rides_on() {
                Rides::Edges(edges) => {
                    assert!(!edges.is_empty(), "{combination:?}");
                    assert!(edges.iter().all(|e| e.place() == Place::E2e));
                    assert_eq!(check_order(edges), Ok(()), "{combination:?}");
                }
                Rides::Drag | Rides::Exit => {}
            }
        }
    }

    /// Each combination names the tests that take it, and each is a test of its file.
    #[test]
    fn each_combination_is_taken_by_tests_that_are_there() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for combination in GlassCombination::ALL {
            let tests = combination.taken_by();
            assert!(!tests.is_empty(), "{combination:?}");
            for (file, test) in tests {
                let text = std::fs::read_to_string(root.join(file))
                    .unwrap_or_else(|e| panic!("{combination:?}: {file}: {e}"));
                assert!(
                    text.contains(&format!("fn {test}()")),
                    "{combination:?}: no test {test} in {file}"
                );
            }
        }
    }
}
