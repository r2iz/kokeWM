// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: the switches of an output's group as the windows show them (m4-plan E8, 12 の 23):
//! the slide of Wayfire's vswitch, a window taken along, the grid's edge, the popups of the
//! hidden windows, an explicit none, and the frames a slide asks for without commits.

use std::time::Duration;

use koke_anim::Curve;
use koke_geom::{GlobalLogical, Point, Rect};
use koke_policy::contract::{
    self, AnimationSpec, Command, GridCell, GroupDecl, GroupId, PolicyOutputId, PolicyWindowId,
};
use koke_time::{Clock, MonoTime};

use crate::app::clock::MonotonicClock;
use crate::app::policy::bridge::Effect;
use crate::app::presentation::{FrameId, Redraw};
use crate::elements::scene::SceneSnapshot;
use crate::fx::{EffectKind, TransitionDefaults, TransitionSpec, Trigger};
use crate::input::OutputId;
use crate::testkit::client::{ClientToplevel, PopupParent, PopupSpec, ShmContents, TestClient};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::{KEY_LEFT, KEY_LEFTCTRL, KEY_LEFTMETA, KEY_RIGHT};
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

/// The fixture's output is 1280 logical pixels wide.
const WIDTH: f64 = 1280.0;

fn policy_window(id: WindowId) -> PolicyWindowId {
    let (index, generation) = id.parts();
    PolicyWindowId { index, generation }
}

fn after(t: MonoTime, ms: u64) -> MonoTime {
    t.checked_add(Duration::from_millis(ms)).expect("a time")
}

/// Group switches slide over `ms` linearly with Wayfire's gap; the rest is at once.
fn sliding(ms: u64) -> TransitionDefaults {
    let mut defaults = TransitionDefaults::AT_ONCE;
    defaults.set(
        Trigger::GroupSwitch,
        Some(TransitionSpec {
            effect: EffectKind::Slide,
            duration: Duration::from_millis(ms),
            curve: Curve::wf_linear(),
            params: None,
        }),
    );
    defaults
}

/// The fixture's output, with groups 1 and 2 on the grid's first row (cells (0, 0) and
/// (1, 0)), and two windows of a client: `a` in group 1 against the output's right edge,
/// `b` in group 2 against its left edge. The output shows group 1; group switches slide over
/// 300 ms.
struct Grouped {
    fixture: Fixture,
    client: TestClient,
    output: OutputId,
    a: WindowId,
    b: WindowId,
    a_toplevel: ClientToplevel,
}

impl Grouped {
    fn new() -> Self {
        Self::on(Fixture::new().expect("a fixture"), false)
    }

    /// Like [`Grouped::new`] on the fixture's two outputs side by side: groups 1 and 2 on
    /// the left one (which holds the windows), and group 3 on the right one, which shows it.
    fn two_outputs() -> Self {
        Self::on(Fixture::two_outputs().expect("a fixture"), true)
    }

    /// The groups and windows on `fixture`'s first output; with `apart`, each group on an
    /// output of its own, and group 3 on the second.
    fn on(mut fixture: Fixture, apart: bool) -> Self {
        let mut client = fixture.connect().expect("a client");
        let a_toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
        fixture.map_toplevel(&mut client).expect("a toplevel");
        let ids: Vec<WindowId> = fixture.state().windows().iter().map(|(id, _)| id).collect();
        let [a, b] = ids[..] else {
            panic!("two windows");
        };
        for (id, x) in [(a, None), (b, Some(0.0))] {
            let size = fixture.state().windows().rect(id).expect("placed").size();
            let x = x.unwrap_or(WIDTH - size.w());
            let rect = Rect::new(Point::new(x, 100.0), size).expect("a rect");
            fixture
                .state_mut()
                .apply_effect(Effect::Wm(WmOp::Place(id, rect)));
        }
        let output = fixture.output_id();
        let on = |connector: &str| {
            apart.then(|| contract::HeadIdentity {
                make: String::new(),
                model: String::new(),
                serial: String::new(),
                connector: connector.into(),
            })
        };
        let groups = (1..=2)
            .map(|n| GroupDecl {
                id: GroupId(n),
                name: format!("{n}"),
                output: on("fixture-1"),
                cell: Some(GridCell {
                    column: n - 1,
                    row: 0,
                }),
            })
            .chain(apart.then(|| GroupDecl {
                id: GroupId(3),
                name: "3".into(),
                output: on("fixture-2"),
                cell: None,
            }))
            .collect();
        fixture.state_mut().apply_commands(
            vec![
                Command::DeclareGroups(groups),
                Command::SetGroup {
                    id: policy_window(a),
                    group: Some(GroupId(1)),
                },
                Command::SetGroup {
                    id: policy_window(b),
                    group: Some(GroupId(2)),
                },
                Command::ActivateGroup {
                    output: PolicyOutputId(output.0),
                    group: GroupId(1),
                    transition: None,
                },
            ],
            2,
        );
        fixture.state_mut().set_transition_defaults(sliding(300));
        fixture.roundtrip(&mut client).expect("a roundtrip");
        Self {
            fixture,
            client,
            output,
            a,
            b,
            a_toplevel,
        }
    }

    fn rest(&self, id: WindowId) -> Rect<f64, GlobalLogical> {
        self.fixture.state().windows().rect(id).expect("placed")
    }

    /// The output switches to `group` by the policy's command (with `transition`), and
    /// the windows of `along` go into it in the same batch. Returns when its slide started.
    fn switch(
        &mut self,
        group: u32,
        along: &[WindowId],
        transition: Option<AnimationSpec>,
    ) -> Option<MonoTime> {
        let mut commands: Vec<Command> = along
            .iter()
            .map(|&id| Command::SetGroup {
                id: policy_window(id),
                group: Some(GroupId(group)),
            })
            .collect();
        commands.push(Command::ActivateGroup {
            output: PolicyOutputId(self.output.0),
            group: GroupId(group),
            transition,
        });
        self.fixture.state_mut().apply_commands(commands, 2);
        self.fixture
            .roundtrip(&mut self.client)
            .expect("a roundtrip");
        self.fixture.state_mut().fx_mut().slide_started(self.output)
    }

    /// Draws a frame of the output for `target`, which it submits (a slide changes what
    /// the output shows): its scene, and whether it asks for another.
    fn frame(&mut self, target: MonoTime) -> (SceneSnapshot, bool) {
        self.frame_of(self.output, target)
    }

    /// [`Grouped::frame`] of output `output`.
    fn frame_of(&mut self, output: OutputId, target: MonoTime) -> (SceneSnapshot, bool) {
        let state = self.fixture.state_mut();
        let scene = state.scene_at(output, target);
        state.take_redraw();
        let frame = FrameId(target.since_origin().as_nanos() as u64);
        state.output_redrawn(output, Redraw::Submitted(frame));
        let asks = state.take_redraw().animating.contains(&output);
        (scene, asks)
    }

    /// Where the frame for `target` draws window `id`: `None` if it does not draw it.
    fn drawn(&mut self, id: WindowId, target: MonoTime) -> Option<Rect<f64, GlobalLogical>> {
        self.drawn_on(self.output, id, target)
    }

    /// [`Grouped::drawn`] on output `output`'s frame.
    fn drawn_on(
        &mut self,
        output: OutputId,
        id: WindowId,
        target: MonoTime,
    ) -> Option<Rect<f64, GlobalLogical>> {
        let rest = self.rest(id);
        let (scene, _) = self.frame_of(output, target);
        let window = self.fixture.state().windows().get(id)?.window().clone();
        scene
            .windows
            .iter()
            .find(|w| w.window == window)
            .map(|w| w.visual.as_ref().map_or(rest, |v| v.drawn))
    }
}

/// m4-plan E8: the output's switch to the group a cell right slides: the window of the group
/// shown before goes out to the left ahead of the one of the group shown now, Wayfire's
/// 20 pixels between them, frame after frame without a commit; at the end the hidden window
/// is no longer drawn, the shown one is as it is, and no frame is asked for.
#[test]
fn a_switch_slides_the_hidden_windows_out_ahead_of_the_shown_ones() {
    let mut g = Grouped::new();
    let (a, b) = (g.a, g.b);
    let start = g.switch(2, &[], None).expect("a slide");
    assert!(g.fixture.state().windows().is_shown(b));
    assert!(!g.fixture.state().windows().is_shown(a), "hidden at once");

    let mut frames = 0;
    let mut target = start;
    loop {
        let (old, new) = (g.drawn(a, target), g.drawn(b, target));
        let (_, asks) = g.frame(target);
        let Some(old) = old else {
            break;
        };
        let new = new.expect("the shown window is drawn");
        assert!(
            (new.left() - old.right() - 20.0).abs() < 1e-9,
            "{old:?} {new:?}"
        );
        assert!(asks, "a frame of the slide asks for the next");
        frames += 1;
        target = after(target, 16);
    }
    assert!((18..=20).contains(&frames), "{frames} frames of 300 ms");
    let end = after(start, 300);
    assert_eq!(g.drawn(a, end), None);
    let (scene, asks) = g.frame(end);
    assert!(
        scene.windows.iter().all(|w| w.visual.is_none()),
        "as they are"
    );
    assert!(!asks, "the last frame asks for none");
}

/// m4-plan E8: a window taken along (`SetGroup` and `ActivateGroup` in one batch) stays
/// where it is while the others slide.
#[test]
fn a_window_taken_along_stays_where_it_is() {
    let mut g = Grouped::new();
    let (a, b) = (g.a, g.b);
    let start = g.switch(2, &[a], None).expect("a slide");
    let mid = after(start, 150);
    assert_eq!(g.drawn(a, mid), Some(g.rest(a)), "it stays");
    let shown = g.drawn(b, mid).expect("drawn");
    assert_eq!(shown.left(), g.rest(b).left() + (WIDTH + 20.0) / 2.0);
}

/// A window taken along by a switch made during a slide stays where it is: the slide under
/// way drew it on the wall of the group it leaves, and it does not slide out with that group.
#[test]
fn a_window_taken_along_during_a_slide_stays_where_it_is() {
    let mut g = Grouped::new();
    let b = g.b;
    g.switch(2, &[], None).expect("a slide");
    let back = g.switch(1, &[b], None).expect("a slide back");
    for ms in [0, 150, 300] {
        assert_eq!(g.drawn(b, after(back, ms)), Some(g.rest(b)), "{ms} ms");
    }
}

/// m4-plan E8 (Wayfire's `wraparound = false`): Ctrl+Mod+Left at the grid's first column
/// switches nothing; Ctrl+Mod+Right slides to the next.
#[test]
fn the_grids_edge_does_not_wrap() {
    let mut g = Grouped::new();
    g.fixture.pointer_at(600.0, 400.0);
    g.fixture.key_combo(&[KEY_LEFTCTRL, KEY_LEFTMETA, KEY_LEFT]);
    g.fixture.roundtrip(&mut g.client).expect("a roundtrip");
    let shown = g.fixture.state().windows().shown_group(g.output);
    assert_eq!(shown, Some(crate::wm::groups::GroupId(1)));
    assert_eq!(g.fixture.state_mut().fx_mut().slide_started(g.output), None);

    g.fixture
        .key_combo(&[KEY_LEFTCTRL, KEY_LEFTMETA, KEY_RIGHT]);
    g.fixture.roundtrip(&mut g.client).expect("a roundtrip");
    let shown = g.fixture.state().windows().shown_group(g.output);
    assert_eq!(shown, Some(crate::wm::groups::GroupId(2)));
    assert!(
        g.fixture
            .state_mut()
            .fx_mut()
            .slide_started(g.output)
            .is_some()
    );
}

/// m4-plan 12 の 23: the popups of a window that a switch of its group hides are dismissed
/// (`popup_done`).
#[test]
fn the_popups_of_the_windows_a_switch_hides_are_dismissed() {
    let mut g = Grouped::new();
    let popup = g
        .client
        .create_popup(
            PopupParent::Toplevel(g.a_toplevel),
            PopupSpec::at((10, 10), (30, 20)),
        )
        .expect("a popup");
    g.client.commit_popup(popup).expect("the initial commit");
    g.fixture.roundtrip(&mut g.client).expect("a roundtrip");
    g.client
        .ack_popup_and_attach(
            popup,
            ShmContents::SizedPattern {
                width: 30,
                height: 20,
            },
        )
        .expect("mapped");
    g.fixture.roundtrip(&mut g.client).expect("a roundtrip");
    assert!(g.client.popups_done().is_empty());

    g.switch(2, &[], None);
    assert_eq!(g.client.popups_done(), [popup]);
}

/// The policy's explicit none switches at once, whatever the configuration says.
#[test]
fn an_explicit_none_switches_at_once() {
    let mut g = Grouped::new();
    let none = AnimationSpec {
        effect: contract::Effect::None,
        duration_ms: 0,
        curve: None,
        params: None,
        user_effect: None,
    };
    assert_eq!(g.switch(2, &[], Some(none)), None);
    let now = Clock::now(&MonotonicClock);
    let (a, b) = (g.a, g.b);
    assert_eq!(g.drawn(b, now), Some(g.rest(b)));
    assert_eq!(g.drawn(a, now), None);
    let (_, asks) = g.frame(now);
    assert!(!asks);
}

/// A configured fade of group switches (config.toml's `[animations]` may say so; the
/// contract gives a policy's switch a slide or none) fades the hidden windows out and the
/// shown ones in, where they are.
#[test]
fn a_faded_switch_fades_the_windows_where_they_are() {
    let mut g = Grouped::new();
    let mut defaults = TransitionDefaults::AT_ONCE;
    defaults.set(
        Trigger::GroupSwitch,
        Some(TransitionSpec {
            effect: EffectKind::Fade,
            duration: Duration::from_millis(200),
            curve: Curve::wf_linear(),
            params: None,
        }),
    );
    g.fixture.state_mut().set_transition_defaults(defaults);
    assert_eq!(g.switch(2, &[], None), None, "no slide");
    let target = after(Clock::now(&MonotonicClock), 50);
    let (scene, asks) = g.frame(target);
    assert!(asks);
    let looks: Vec<(f64, bool)> = scene
        .windows
        .iter()
        .map(|w| {
            let v = w.visual.as_ref().expect("fading");
            (v.alpha, v.drawn == v.rest)
        })
        .collect();
    assert_eq!(looks.len(), 2, "both drawn: {looks:?}");
    assert!(
        looks
            .iter()
            .all(|&(alpha, still)| alpha > 0.0 && alpha < 1.0 && still),
        "{looks:?}"
    );
}

/// A transition chosen for an output's switch goes with the batch that chose it: a batch that
/// shows the group already shown (with an explicit none) leaves nothing for the next switch,
/// kokeWM's own (an activation's, which chooses none), which slides as the configuration
/// says.
#[test]
fn a_transition_for_no_switch_is_dropped_with_its_batch() {
    let mut g = Grouped::new();
    let none = AnimationSpec {
        effect: contract::Effect::None,
        duration_ms: 0,
        curve: None,
        params: None,
        user_effect: None,
    };
    assert_eq!(g.switch(1, &[], Some(none)), None, "no switch");
    let shows = WmOp::ShowGroup(g.output, Some(crate::wm::groups::GroupId(2)));
    g.fixture.state_mut().apply_batch(vec![Effect::Wm(shows)]);
    assert!(
        g.fixture
            .state_mut()
            .fx_mut()
            .slide_started(g.output)
            .is_some(),
        "the configuration's slide"
    );
}

/// A switch back with the policy's explicit none during a slide ends the slide: the window
/// shown again is drawn where it is, the one hidden again is not drawn, before and after
/// the end the slide would have had, and the frame after it asks for none.
#[test]
fn an_explicit_none_during_a_slide_ends_it() {
    let mut g = Grouped::new();
    let (a, b) = (g.a, g.b);
    let start = g.switch(2, &[], None).expect("a slide");
    let turn = after(start, 100);
    assert!(g.drawn(b, turn).is_some(), "the slide under way");
    let none = AnimationSpec {
        effect: contract::Effect::None,
        duration_ms: 0,
        curve: None,
        params: None,
        user_effect: None,
    };
    let slid = g.switch(1, &[], Some(none));
    for ms in [100, 250, 350] {
        let target = after(start, ms);
        assert_eq!(g.drawn(a, target), Some(g.rest(a)), "{ms} ms");
        assert_eq!(g.drawn(b, target), None, "{ms} ms");
    }
    assert_eq!(slid, None, "no slide");
    let (_, asks) = g.frame(after(start, 350));
    assert!(!asks, "the frame after the end asks for none");
}

/// A configured fade of a switch back during a slide ends the slide: the windows fade where
/// they are.
#[test]
fn a_fade_during_a_slide_ends_the_slide() {
    let mut g = Grouped::new();
    let (a, b) = (g.a, g.b);
    let start = g.switch(2, &[], None).expect("a slide");
    let turn = after(start, 100);
    assert!(g.drawn(b, turn).is_some(), "the slide under way");
    let mut defaults = TransitionDefaults::AT_ONCE;
    defaults.set(
        Trigger::GroupSwitch,
        Some(TransitionSpec {
            effect: EffectKind::Fade,
            duration: Duration::from_millis(200),
            curve: Curve::wf_linear(),
            params: None,
        }),
    );
    g.fixture.state_mut().set_transition_defaults(defaults);
    let slid = g.switch(1, &[], None);
    for ms in [100, 150, 250] {
        let target = after(start, ms);
        assert_eq!(g.drawn(a, target), Some(g.rest(a)), "{ms} ms");
    }
    assert_eq!(slid, None, "no slide");
    let (scene, _) = g.frame(after(start, 150));
    let window = g
        .fixture
        .state()
        .windows()
        .get(b)
        .expect("b")
        .window()
        .clone();
    let faded = scene
        .windows
        .iter()
        .find(|w| w.window == window)
        .and_then(|w| w.visual.as_ref())
        .expect("b fades out");
    assert_eq!(faded.drawn, faded.rest, "where it is");
    assert!(faded.alpha > 0.0 && faded.alpha < 1.0, "{faded:?}");
}

/// A window the policy moves to another output during a slide (Q2-3) is drawn where it is
/// there, and a switch back on the output it left does not move it.
#[test]
fn a_window_moved_to_another_output_during_a_slide_rests_there() {
    let mut g = Grouped::two_outputs();
    let b = g.b;
    let [_, right] = g.fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    let start = g.switch(2, &[], None).expect("a slide");
    let size = g.rest(b).size();
    g.fixture.state_mut().apply_commands(
        vec![
            Command::SetGroup {
                id: policy_window(b),
                group: Some(GroupId(3)),
            },
            Command::Place {
                id: policy_window(b),
                rect: contract::Rect {
                    x: WIDTH + 100.0,
                    y: 100.0,
                    width: size.w(),
                    height: size.h(),
                },
                transition: None,
            },
        ],
        2,
    );
    g.fixture.roundtrip(&mut g.client).expect("a roundtrip");
    let there = g.rest(b);
    assert_eq!(there.left(), WIDTH + 100.0, "placed on the right output");
    assert_eq!(g.fixture.state().windows().output_of(b), Some(right));
    for ms in [100, 150] {
        assert_eq!(
            g.drawn_on(right, b, after(start, ms)),
            Some(there),
            "{ms} ms"
        );
    }
    let back = g.switch(1, &[], None).expect("a slide back");
    for ms in [0, 150, 300] {
        assert_eq!(
            g.drawn_on(right, b, after(back, ms)),
            Some(there),
            "{ms} ms"
        );
    }
}

/// Version 4's rules of trigger GROUP_SWITCH come after the command's transition and before
/// the configuration (m7-stage4-freeze 1.6): with none commanded, a rule's explicit none
/// switches at once though the configuration slides; a rule for some windows chooses no
/// switch (it moves a whole group: J-6132); a command's slide comes before the rule.
#[test]
fn the_rules_of_group_switch_come_after_the_commands_transition() {
    let mut g = Grouped::new();
    let spec = |effect| AnimationSpec {
        effect,
        duration_ms: 300,
        curve: None,
        params: None,
        user_effect: None,
    };
    let rule = |window_match, effect| contract::AnimationRule {
        trigger: contract::AnimationTrigger::GroupSwitch,
        window_match,
        spec: spec(effect),
    };
    let declare = |g: &mut Grouped, rules| g.fixture.state_mut().declare_animation_rules(rules);

    declare(&mut g, vec![rule(None, contract::Effect::None)]);
    assert_eq!(g.switch(2, &[], None), None, "the rule's none");

    let some_windows = contract::WindowMatch {
        app_id: "some-app".into(),
        roles: Vec::new(),
    };
    declare(
        &mut g,
        vec![rule(Some(some_windows), contract::Effect::None)],
    );
    assert!(g.switch(1, &[], None).is_some(), "the configured slide");

    declare(&mut g, vec![rule(None, contract::Effect::None)]);
    assert!(
        g.switch(2, &[], Some(spec(contract::Effect::Slide)))
            .is_some(),
        "the command's slide"
    );
}

/// A declared group switch (kind GROUP_SWITCH): one value from 0 to 1 over the trigger's
/// timing, the window drawn at its rest moved by the step Rust's wall gives
/// (`SWITCH_DX`, `SWITCH_DY`) times `SHOWING − progress`: a shown window comes in from a step
/// away, a hidden one goes out a step the other way.
fn declared_switch(id: u32) -> contract::DeclareEffect {
    switch_effect(id, 0, None)
}

/// [`declared_switch`] whose frame program also runs a chain of `links` sines of large
/// arguments (P0-4's slow chain) that moves nothing, with `fallback`.
fn switch_effect(id: u32, links: usize, fallback: Option<u32>) -> contract::DeclareEffect {
    use contract::{
        EffectBody, EffectCase, EffectChannel, EffectId, EffectInput, EffectKind, EffectMotion,
        EffectOutput, EffectPrecision, EffectSymbol as S, EffectValue, IrProgram, IrSymbol,
        ui::UiAnimation,
    };

    use crate::fx::declared::kir::Kir;

    let mut start = Kir::new(9, 7);
    let (zero, one) = (start.constant(0.0), start.constant(1.0));
    let inputs: Vec<u16> = (0..7).map(|i| start.input(i)).collect();
    for (slot, register) in [zero, one].into_iter().chain(inputs).enumerate() {
        start.store(slot as u16, register);
    }
    let mut frame = Kir::new(4, 8);
    let p = frame.input(0);
    let [l, t, r, b, dx, dy, showing] = [1, 2, 3, 4, 5, 6, 7].map(|i| frame.input(i));
    let k = frame.sub(showing, p);
    let (kx, ky) = (frame.mul(dx, k), frame.mul(dy, k));
    let mut chain = p;
    let large = frame.constant(1.0e6);
    for _ in 0..links {
        let argument = frame.mul(chain, large);
        chain = frame.sin(argument);
    }
    let nothing = frame.constant(0.0);
    let none = frame.mul(chain, nothing);
    let (kx, ky) = (frame.add(kx, none), frame.add(ky, none));
    let edges = [
        frame.add(l, kx),
        frame.add(t, ky),
        frame.add(r, kx),
        frame.add(b, ky),
    ];
    for (slot, register) in edges.into_iter().enumerate() {
        frame.store(slot as u16, register);
    }
    contract::DeclareEffect {
        id: EffectId(id),
        body: Some(EffectBody {
            kinds: vec![EffectKind::GroupSwitch],
            atoms: Vec::new(),
            cases: vec![EffectCase {
                mask: 0,
                start: IrProgram {
                    code: start.bytes("start"),
                    inputs: [
                        S::RestLeft,
                        S::RestTop,
                        S::RestRight,
                        S::RestBottom,
                        S::SwitchDx,
                        S::SwitchDy,
                        S::Showing,
                    ]
                    .map(IrSymbol::Start)
                    .to_vec(),
                },
                values: vec![EffectValue {
                    channel: EffectChannel::User(1),
                    from: 0,
                    to: 1,
                    velocity: None,
                    motion: EffectMotion::FromTrigger(UiAnimation::Timed(AnimationSpec {
                        effect: contract::Effect::Unspecified,
                        duration_ms: 1000,
                        curve: None,
                        params: None,
                        user_effect: None,
                    })),
                    precision: EffectPrecision::Fraction,
                }],
                frame: IrProgram {
                    code: frame.bytes("frame"),
                    inputs: std::iter::once(IrSymbol::Driven(0))
                        .chain((2..=8).map(IrSymbol::StartOutput))
                        .collect(),
                },
                outputs: vec![
                    EffectOutput::DrawnLeft,
                    EffectOutput::DrawnTop,
                    EffectOutput::DrawnRight,
                    EffectOutput::DrawnBottom,
                ],
            }],
            input: EffectInput::Window,
            reach: 0.0,
            fallback: fallback.map(EffectId),
            shader: None,
            bindings: Vec::new(),
        }),
        default_package: false,
        stands_for: None,
    }
}

/// m7-plan 4.4's slide (J-5379; E4): a switch whose GROUP_SWITCH rule names a declared effect
/// runs it on each window the switch hid or showed, from the step Rust's wall gives (a cell
/// right: the output's width and the gap, 20 px as the rule says none) over the rule's
/// 300 ms: the hidden window goes out to the left as the shown one comes in, the gap between
/// them, as the built-in slide has them; the wall's own slide does not run.
#[test]
fn a_declared_group_switch_moves_the_windows_by_the_walls_step() {
    use koke_policy::contract::{AnimationRule, AnimationTrigger, EffectId};

    use crate::app::policy::declarations::effects::EffectSet;

    let mut g = Grouped::new();
    let (a, b) = (g.a, g.b);
    let state = g.fixture.state_mut();
    state
        .policy
        .declarations_mut()
        .declare_effects(EffectSet::of([declared_switch(5)]));
    state.follow_declared_effects();
    state.declare_animation_rules(vec![AnimationRule {
        trigger: AnimationTrigger::GroupSwitch,
        window_match: None,
        spec: AnimationSpec {
            effect: contract::Effect::Slide,
            duration_ms: 300,
            curve: None,
            params: None,
            user_effect: Some(EffectId(5)),
        },
    }]);
    let (rest_a, rest_b) = (g.rest(a), g.rest(b));
    // The effects start as the batch applies, between these two readings of the clock: a
    // later start leaves both windows that much further right, by up to `late` pixels.
    let start = MonotonicClock.now();
    assert_eq!(
        g.switch(2, &[], None),
        None,
        "the wall's slide does not run"
    );
    let step = WIDTH + 20.0;
    let applied = MonotonicClock.now();
    let late = step
        * applied
            .checked_duration_since(start)
            .expect("the clock goes on")
            .as_secs_f64()
        / 0.3;
    let within = |drawn: f64, expected: f64| (-5.0..late + 5.0).contains(&(drawn - expected));
    for (ms, k) in [(75, 0.25), (150, 0.5), (225, 0.75)] {
        let target = after(start, ms);
        let old = g.drawn(a, target).expect("the hidden window is drawn on");
        let new = g.drawn(b, target).expect("the shown window");
        assert!(
            within(old.left(), rest_a.left() - step * k),
            "{ms}: {old:?}, up to {late} px late"
        );
        assert!(
            within(new.left(), rest_b.left() + step * (1.0 - k)),
            "{ms}: {new:?}, up to {late} px late"
        );
        assert!(
            (new.left() - old.right() - 20.0).abs() < 1.0,
            "{ms}: the gap: {old:?} {new:?}"
        );
    }
    let end = after(start, 400);
    assert_eq!(g.drawn(a, end), None, "hidden at its end");
    assert_eq!(g.drawn(b, end), Some(rest_b));
}

/// E4's PARITY, its verification (J-6305): with the default package's slide (the built-ins
/// retired), a second switch during a slide takes along the window the first hid, which stays
/// a cell behind the window the second hides, as on the built-in wall (Ctrl+Super+Right
/// twice in quick succession).
#[test]
fn a_second_default_slide_takes_along_the_window_the_first_hid() {
    use crate::app::declared_copy::source::BuiltIns;

    let mut g = Grouped::new();
    let (a, b) = (g.a, g.b);
    let output = g.output;
    let state = g.fixture.state_mut();
    state.set_built_ins(BuiltIns::Retired);
    state.hold_the_default_package();
    let groups = (1..=3)
        .map(|n| GroupDecl {
            id: GroupId(n),
            name: format!("{n}"),
            output: None,
            cell: Some(GridCell {
                column: n - 1,
                row: 0,
            }),
        })
        .collect();
    state.apply_commands(
        vec![
            Command::DeclareGroups(groups),
            Command::SetGroup {
                id: policy_window(a),
                group: Some(GroupId(1)),
            },
            Command::SetGroup {
                id: policy_window(b),
                group: Some(GroupId(2)),
            },
            Command::ActivateGroup {
                output: PolicyOutputId(output.0),
                group: GroupId(1),
                transition: None,
            },
        ],
        2,
    );
    g.fixture.roundtrip(&mut g.client).expect("a roundtrip");
    let apart = g.rest(b).left() - g.rest(a).left() + WIDTH + 20.0;
    g.switch(2, &[], None);
    std::thread::sleep(Duration::from_millis(100));
    g.switch(3, &[], None);
    let second = MonotonicClock.now();
    // While both are on the output (the first leaves it about 130 ms on).
    for ms in [20, 50, 80] {
        let target = after(second, ms);
        let old = g
            .drawn(a, target)
            .expect("the first switch's hidden window is drawn on");
        let new = g
            .drawn(b, target)
            .expect("the second switch's hidden window");
        assert!(
            ((new.left() - old.left()) - apart).abs() < 1.0,
            "{ms}: a cell apart on the wall: {old:?} {new:?}"
        );
    }
}

/// CP-M7-2's FX verification: with the default package's slide (the built-ins retired), a
/// configured fade of a switch back during a slide ends the slide as the built-in's does
/// (`a_fade_during_a_slide_ends_the_slide`): the window the slide was taking out fades in
/// where it is, not slid on to the wall.
#[test]
fn a_fade_during_a_default_slide_ends_the_slide() {
    use crate::app::declared_copy::source::BuiltIns;

    let mut g = Grouped::new();
    let (a, b) = (g.a, g.b);
    let state = g.fixture.state_mut();
    state.set_built_ins(BuiltIns::Retired);
    state.hold_the_default_package();
    g.switch(2, &[], None);
    let start = MonotonicClock.now();
    assert!(
        g.drawn(b, after(start, 100)).is_some(),
        "the slide under way"
    );
    let mut defaults = TransitionDefaults::AT_ONCE;
    defaults.set(
        Trigger::GroupSwitch,
        Some(TransitionSpec {
            effect: EffectKind::Fade,
            duration: Duration::from_millis(200),
            curve: Curve::wf_linear(),
            params: None,
        }),
    );
    g.fixture.state_mut().set_transition_defaults(defaults);
    g.switch(1, &[], None);
    // Frames for targets after the frame drawn above (the switch takes effect at the
    // simulation's time: ADR-006 decision 8).
    for ms in [100, 150, 250] {
        let target = after(start, ms);
        assert_eq!(g.drawn(a, target), Some(g.rest(a)), "{ms} ms");
    }
}

/// AU-1 on the product path: once the CPU watch stopped the default slide (the built-ins
/// retired), a switch takes the built-in wall it stands for, not a switch at once.
#[test]
fn a_switch_whose_default_slide_the_cpu_watch_stopped_takes_the_built_in_wall() {
    use std::cell::Cell;
    use std::rc::Rc;

    use crate::app::declared_copy::source::BuiltIns;

    /// Each reading 900 µs past the one before: one start alone is over the loop's line.
    #[derive(Debug)]
    struct Heavy(Cell<Duration>);
    impl crate::fx::CpuMeter for Heavy {
        fn taken(&self) -> Duration {
            let now = self.0.get() + Duration::from_micros(900);
            self.0.set(now);
            now
        }
    }

    let mut g = Grouped::new();
    let state = g.fixture.state_mut();
    state.set_built_ins(BuiltIns::Retired);
    state.hold_the_default_package();
    state
        .fx_mut()
        .set_cpu_meter(Rc::new(Heavy(Cell::new(Duration::ZERO))));
    assert_eq!(
        g.switch(2, &[], None),
        None,
        "the default slide, not the wall"
    );
    let start = MonotonicClock.now();
    g.frame(after(start, 10));
    g.frame(after(start, 20));
    assert_eq!(
        g.fixture.state_mut().fx_mut().cpu_watch().stops().len(),
        1,
        "the default slide stopped"
    );
    assert!(g.switch(1, &[], None).is_some(), "the built-in wall");
}

/// Each reading `step` past the one before: every evaluation fx measures takes `step`.
#[derive(Debug)]
struct Ticking {
    now: std::cell::Cell<Duration>,
    step: Duration,
}

impl crate::fx::CpuMeter for Ticking {
    fn taken(&self) -> Duration {
        let now = self.now.get() + self.step;
        self.now.set(now);
        now
    }
}

fn ticking(us: u64) -> std::rc::Rc<Ticking> {
    std::rc::Rc::new(Ticking {
        now: std::cell::Cell::new(Duration::ZERO),
        step: Duration::from_micros(us),
    })
}

/// kokectl's answer to `request` (`effects status` or `effects reset`) for `fixture`'s state.
fn ask(fixture: &mut Fixture, request: koke_ipc::Request) -> koke_ipc::reply::Effects {
    use crate::app::deferred::AppData;
    use crate::app::ipc::{IpcTarget, answer};
    use crate::app::output_change::{OutputChange, OutputChangeError, PowerChange};
    use crate::app::services::RestartError;
    use crate::app::supervisor::{ServiceId, SupervisorError};
    use koke_ipc::{Response, reply};

    struct Asks<'a>(&'a mut crate::app::State);
    impl AppData for Asks<'_> {
        fn state_mut(&mut self) -> &mut crate::app::State {
            self.0
        }
    }
    impl IpcTarget for Asks<'_> {
        fn change_output(&mut self, _: &OutputChange) -> Result<(), OutputChangeError> {
            Err(OutputChangeError::Unsupported)
        }
        fn power_outputs(&mut self, _: &PowerChange) -> Result<(), OutputChangeError> {
            Err(OutputChangeError::Unsupported)
        }
        fn restart_service(&mut self, svc: ServiceId) -> Result<(), RestartError> {
            Err(SupervisorError::Unknown(svc).into())
        }
    }
    match answer(&mut Asks(fixture.state_mut()), request) {
        Response::Ok(value) => reply::decode(value).expect("the effects' reply"),
        other => panic!("{other:?}"),
    }
}

/// m7-plan 4.11's CPU watch L2 for the effects (J-5554, J-6255): twenty windows, ten in each
/// group, switched by the policy's slow declared group switch within the limits (a sine chain
/// as long as the effects' cost cap lets in; its slowness the meter's, 10 µs an evaluation,
/// past the 6.25 µs line: no sine chain runs on the real clock, B9). Within the watch's
/// window the effect is stopped, warned of once, and every window jumps to its end look (the
/// shown at rest, the hidden not drawn) though its second has not passed; `kokectl effects
/// status` tells the stop; the next switch runs its fallback; `kokectl effects reset`, and
/// again a reload of the configuration, bring it back.
#[test]
fn twenty_windows_of_a_slow_declared_switch_are_stopped_and_come_back() {
    use koke_ipc::Request;
    use koke_policy::contract::{AnimationRule, AnimationTrigger, EffectId};

    use crate::app::policy::declarations::effects::EffectSet;
    use crate::config::{CONFIG_FILE, ModContext};
    use crate::fx::Started;
    use crate::testkit::log_capture::capture;

    const STOPPED: &str = "the CPU watch stopped a declared effect for the session: its \
                           running effects end, new starts take its fallback, a default \
                           effect's built-in, or none (said once a stop)";

    let mut g = Grouped::new();
    let mut ones = vec![g.a];
    let mut twos = vec![g.b];
    for k in 0..18 {
        g.fixture.map_toplevel(&mut g.client).expect("a toplevel");
        let id = (g.fixture.state().windows().iter())
            .map(|(id, _)| id)
            .find(|id| !ones.contains(id) && !twos.contains(id))
            .expect("the new window");
        let group = if k % 2 == 0 { 1 } else { 2 };
        g.fixture.state_mut().apply_commands(
            vec![Command::SetGroup {
                id: policy_window(id),
                group: Some(GroupId(group)),
            }],
            2,
        );
        if group == 1 { &mut ones } else { &mut twos }.push(id);
    }
    g.fixture.roundtrip(&mut g.client).expect("a roundtrip");
    let state = g.fixture.state_mut();
    state
        .policy
        .declarations_mut()
        .declare_effects(EffectSet::of([
            switch_effect(5, 70, Some(6)),
            declared_switch(6),
        ]));
    state.follow_declared_effects();
    assert_eq!(
        state.fx().declared_revision(5),
        Some(1),
        "the chain is within the limits: kokeWM runs it"
    );
    state.declare_animation_rules(vec![AnimationRule {
        trigger: AnimationTrigger::GroupSwitch,
        window_match: None,
        spec: AnimationSpec {
            effect: contract::Effect::Slide,
            duration_ms: 1000,
            curve: None,
            params: None,
            user_effect: Some(EffectId(5)),
        },
    }]);
    state.fx_mut().set_cpu_meter(ticking(10));
    let rests: Vec<_> = twos.iter().map(|&id| (id, g.rest(id))).collect();

    g.switch(2, &[], None);
    let start = MonotonicClock.now();
    assert_eq!(
        g.fixture.state().fx().started(twos[0]),
        Started::Declared {
            effect: 5,
            revision: 1
        }
    );
    let mut stopped_at = None;
    let ((), log) = capture(|| {
        for i in 1..=40 {
            g.frame(after(start, i * 16));
            if stopped_at.is_none() && !g.fixture.state().fx().cpu_watch().stops().is_empty() {
                stopped_at = Some(i);
            }
        }
    });
    let stopped_at = stopped_at.expect("the watch stops the slow switch");
    assert!(stopped_at <= 30, "within the watch's window: {stopped_at}");
    assert_eq!(log.lines(STOPPED).len(), 1, "warned once: {log:?}");
    // 650 ms into the switch's second: every window at its end look.
    let target = after(start, 650);
    for &(id, rest) in &rests {
        assert_eq!(g.drawn(id, target), Some(rest), "a shown window rests");
    }
    for &id in &ones {
        assert_eq!(g.drawn(id, target), None, "a hidden window is not drawn");
    }
    let told = ask(&mut g.fixture, Request::EffectsStatus);
    let stop = (told.stopped.iter())
        .find(|s| s.kind == "effect")
        .expect("kokectl tells the stop");
    assert_eq!(
        (
            stop.id,
            stop.revision,
            stop.reason.as_str(),
            &stop.stands_for
        ),
        (5, 1, "cpu", &None)
    );

    // The next switch runs the fallback (cheap: the meter's evaluations take nothing).
    g.fixture.state_mut().fx_mut().set_cpu_meter(ticking(0));
    g.switch(1, &[], None);
    assert_eq!(
        g.fixture.state().fx().started(ones[0]),
        Started::Declared {
            effect: 6,
            revision: 1
        },
        "the fallback"
    );

    // `kokectl effects reset` brings it back.
    let reset = ask(&mut g.fixture, Request::EffectsReset { effect: None });
    assert!(reset.stopped.is_empty(), "{:?}", reset.stopped);
    g.switch(2, &[], None);
    assert_eq!(
        g.fixture.state().fx().started(twos[0]),
        Started::Declared {
            effect: 5,
            revision: 1
        },
        "back after the reset"
    );

    // Stopped again, a reload of the configuration brings it back too.
    g.fixture.state_mut().fx_mut().set_cpu_meter(ticking(10));
    let again = MonotonicClock.now();
    for i in 1..=40 {
        g.frame(after(again, i * 16));
    }
    assert_eq!(g.fixture.state().fx().cpu_watch().stops().len(), 1);
    let dir = tempfile::tempdir().expect("a directory");
    std::fs::write(dir.path().join(CONFIG_FILE), "").expect("written");
    let state = g.fixture.state_mut();
    state.start_config(Some(dir.path().to_owned()), ModContext::Tty);
    state.reload_config().expect("a good configuration");
    assert!(
        ask(&mut g.fixture, Request::EffectsStatus)
            .stopped
            .is_empty()
    );
    g.switch(1, &[], None);
    assert_eq!(
        g.fixture.state().fx().started(ones[0]),
        Started::Declared {
            effect: 5,
            revision: 1
        },
        "back after the reload"
    );
}
