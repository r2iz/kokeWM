// SPDX-License-Identifier: GPL-3.0-or-later
//! The VRR policy (m5a-plan V3). L0: every row of the table of asks and of the modes
//! (m5a-tables 4.1, 4.2), and a time line of forbids and flashes through the debounce
//! (m5a-plan 4.6). L2: the headless fixture's state read for an output (fullscreen windows,
//! a window that covers one for a moment, the lock, an overview, a game's content type, the
//! rules) and the value wanted of it over time, as the backend steps it.

use std::time::Duration;

use koke_time::MonoTime;

use super::{
    FocusedWindow, OutputVrrPolicy, VrrFacts, VrrPolicyStep, VrrReason, content_ask, mode_ask,
};
use crate::app::overview::Mode as OverviewMode;
use crate::config::{Config, NamePattern, RuleVrr, VrrConfig, VrrRule};
use crate::input::OutputId;
use crate::output::vrr::{VrrAsk, VrrMode};
use crate::testkit::client::{ClientLockSurface, ClientToplevel, ContentKind, TestClient};
use crate::testkit::fixture::Fixture;

fn at(ms: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_millis(ms))
}

/// Facts where every row of the table holds, but the forbids before `from` (by their
/// reasons, rows 1–5 in order).
fn everything() -> VrrFacts {
    VrrFacts {
        stopped: true,
        inactive: true,
        locked: true,
        color_switch: true,
        overview: true,
        front_fullscreen: true,
        focused: Some(FocusedWindow {
            rule: Some(RuleVrr::Off),
            game: true,
            fills: true,
        }),
    }
}

/// m5a-tables 4.2 (L0): each row holds alone, and wins over every row after it.
#[test]
fn the_first_row_of_the_table_that_holds_wins() {
    use VrrAsk::{Enter, Forbidden, Leave};
    use VrrReason::*;

    let mut facts = everything();
    assert_eq!(content_ask(&facts), (Forbidden, Stopped));
    facts.stopped = false;
    assert_eq!(content_ask(&facts), (Forbidden, Inactive));
    facts.inactive = false;
    assert_eq!(content_ask(&facts), (Forbidden, Locked));
    facts.locked = false;
    assert_eq!(content_ask(&facts), (Forbidden, ColorSwitch));
    facts.color_switch = false;
    assert_eq!(content_ask(&facts), (Forbidden, Overview));
    facts.overview = false;
    assert_eq!(
        content_ask(&facts),
        (Leave, RuleOff),
        "a rule off wins over fullscreen"
    );
    let focused = |rule, game, fills| Some(FocusedWindow { rule, game, fills });
    facts.focused = focused(Some(RuleVrr::On), true, true);
    assert_eq!(content_ask(&facts), (Enter, Fullscreen));
    facts.front_fullscreen = false;
    assert_eq!(content_ask(&facts), (Enter, RuleOn));
    facts.focused = focused(None, true, true);
    assert_eq!(content_ask(&facts), (Enter, Game));
    facts.focused = focused(None, true, false);
    assert_eq!(
        content_ask(&facts),
        (Leave, NoTrigger),
        "a game must fill the output"
    );
    facts.focused = focused(None, false, true);
    assert_eq!(
        content_ask(&facts),
        (Leave, NoTrigger),
        "a maximized window alone"
    );
    facts.focused = None;
    assert_eq!(content_ask(&facts), (Leave, NoTrigger));
    assert_eq!(content_ask(&VrrFacts::default()), (Leave, NoTrigger));

    let alone = [
        (
            VrrFacts {
                stopped: true,
                ..VrrFacts::default()
            },
            (Forbidden, Stopped),
        ),
        (
            VrrFacts {
                inactive: true,
                ..VrrFacts::default()
            },
            (Forbidden, Inactive),
        ),
        (
            VrrFacts {
                locked: true,
                ..VrrFacts::default()
            },
            (Forbidden, Locked),
        ),
        (
            VrrFacts {
                color_switch: true,
                ..VrrFacts::default()
            },
            (Forbidden, ColorSwitch),
        ),
        (
            VrrFacts {
                overview: true,
                ..VrrFacts::default()
            },
            (Forbidden, Overview),
        ),
        (
            VrrFacts {
                front_fullscreen: true,
                ..VrrFacts::default()
            },
            (Enter, Fullscreen),
        ),
        (
            VrrFacts {
                focused: focused(Some(RuleVrr::Off), false, false),
                ..VrrFacts::default()
            },
            (Leave, RuleOff),
        ),
        (
            VrrFacts {
                focused: focused(Some(RuleVrr::On), false, false),
                ..VrrFacts::default()
            },
            (Enter, RuleOn),
        ),
    ];
    for (facts, ask) in alone {
        assert_eq!(content_ask(&facts), ask, "{facts:?}");
    }
}

/// m5a-tables 4.1 (L0): off forbids, always enters but under the forbids, on-demand follows
/// the table, and a head that needs a modeset to switch is always on but off.
#[test]
fn the_modes_ask_as_their_table_says() {
    use VrrAsk::{Enter, Forbidden, Leave};
    use VrrReason::*;

    let idle = VrrFacts::default();
    let fullscreen = VrrFacts {
        front_fullscreen: true,
        ..idle
    };
    let locked = VrrFacts {
        locked: true,
        front_fullscreen: true,
        ..idle
    };
    let stopped = VrrFacts {
        stopped: true,
        ..idle
    };
    let table = [
        (VrrMode::Off, false, fullscreen, (Forbidden, ModeOff)),
        (VrrMode::Off, true, fullscreen, (Forbidden, ModeOff)),
        (VrrMode::Always, false, idle, (Enter, Always)),
        (VrrMode::Always, false, locked, (Forbidden, Locked)),
        (VrrMode::Always, false, stopped, (Forbidden, Stopped)),
        (VrrMode::OnDemand, false, idle, (Leave, NoTrigger)),
        (VrrMode::OnDemand, false, fullscreen, (Enter, Fullscreen)),
        (VrrMode::OnDemand, false, locked, (Forbidden, Locked)),
        (VrrMode::OnDemand, true, idle, (Enter, Always)),
        (VrrMode::OnDemand, true, locked, (Enter, Always)),
        (VrrMode::Always, true, stopped, (Enter, Always)),
    ];
    for (mode, pinned, facts, ask) in table {
        assert_eq!(
            mode_ask(mode, pinned, &facts),
            ask,
            "{mode:?} pinned {pinned} {facts:?}"
        );
    }
}

/// m5a-plan 4.6's time line (L0): a fullscreen window, then every 100 ms the lock, the
/// unlock, a window covering it for 200 ms, an overview and a color switch. The value wanted
/// changes (each a try of the backend) in this order, never on while something forbids it,
/// and the flash does not leave.
#[test]
fn a_time_line_of_forbids_and_flashes_switches_only_as_the_debounce_says() {
    let fullscreen = VrrFacts {
        front_fullscreen: true,
        ..VrrFacts::default()
    };
    let covered = VrrFacts::default();
    let locked = VrrFacts {
        locked: true,
        ..fullscreen
    };
    let overview = VrrFacts {
        overview: true,
        ..fullscreen
    };
    let color = VrrFacts {
        color_switch: true,
        ..fullscreen
    };
    // (from ms, facts) until the next.
    let line = [
        (0, fullscreen),
        (100, locked),
        (200, fullscreen),
        (1200, covered),
        (1400, fullscreen),
        (1500, overview),
        (1600, fullscreen),
        (1700, color),
        (1800, fullscreen),
    ];
    let mut policy = OutputVrrPolicy::default();
    let mut changes = Vec::new();
    let mut steps = Vec::new();
    for ms in (0..=3000).step_by(100) {
        let facts = line
            .iter()
            .rev()
            .find(|(from, _)| *from <= ms)
            .map(|(_, facts)| *facts)
            .expect("a fact from 0");
        let before = policy.wanted();
        let step = policy.follow(mode_ask(VrrMode::OnDemand, false, &facts), at(ms));
        if !matches!(step, VrrPolicyStep::Held) {
            steps.push((ms, step));
        }
        if policy.wanted() != before {
            changes.push((ms, policy.wanted()));
        }
        let forbidden = facts.locked || facts.overview || facts.color_switch;
        assert!(!(forbidden && policy.wanted()), "on at {ms} under a forbid");
    }

    assert_eq!(
        changes,
        [
            (0, true),
            (100, false),
            (1100, true),
            (1500, false),
            (2500, true)
        ]
    );
    assert_eq!(
        steps,
        [
            (0, VrrPolicyStep::Entered(VrrReason::Fullscreen)),
            (100, VrrPolicyStep::Exited(VrrReason::Locked)),
            (
                200,
                VrrPolicyStep::Waits {
                    reason: VrrReason::Fullscreen,
                    until: at(1100)
                }
            ),
            (1100, VrrPolicyStep::Entered(VrrReason::Fullscreen)),
            (1500, VrrPolicyStep::Exited(VrrReason::Overview)),
            (
                1600,
                VrrPolicyStep::Waits {
                    reason: VrrReason::Fullscreen,
                    until: at(2500)
                }
            ),
            (
                1800,
                VrrPolicyStep::Waits {
                    reason: VrrReason::Fullscreen,
                    until: at(2500)
                }
            ),
            (2500, VrrPolicyStep::Entered(VrrReason::Fullscreen)),
        ]
    );
    assert_eq!(policy.engaged(), Some(VrrReason::Fullscreen));
}

/// A normal exit is told with the ask that left, after its 500 ms.
#[test]
fn a_normal_exit_is_told_with_its_reason_after_500_ms() {
    let mut policy = OutputVrrPolicy::default();
    let fullscreen = VrrFacts {
        front_fullscreen: true,
        ..VrrFacts::default()
    };
    let ask = |facts| mode_ask(VrrMode::OnDemand, false, &facts);
    assert_eq!(
        policy.follow(ask(fullscreen), at(0)),
        VrrPolicyStep::Entered(VrrReason::Fullscreen)
    );
    assert_eq!(
        policy.follow(ask(VrrFacts::default()), at(100)),
        VrrPolicyStep::Held
    );
    assert_eq!(policy.deadline(), Some(at(600)));
    assert_eq!(
        policy.follow(ask(VrrFacts::default()), at(599)),
        VrrPolicyStep::Held
    );
    assert!(policy.wanted());
    assert_eq!(
        policy.follow(ask(VrrFacts::default()), at(600)),
        VrrPolicyStep::Exited(VrrReason::NoTrigger)
    );
    assert_eq!(policy.engaged(), None);
}

/// An exit after the ask to leave held tells that ask's reason, even when the step that finds
/// it due asks to enter again (it then waits for the cooldown).
#[test]
fn an_exit_tells_the_reason_of_the_ask_that_left() {
    let mut policy = OutputVrrPolicy::default();
    let fullscreen = VrrFacts {
        front_fullscreen: true,
        ..VrrFacts::default()
    };
    let rule_off = VrrFacts {
        focused: Some(FocusedWindow {
            rule: Some(RuleVrr::Off),
            ..FocusedWindow::default()
        }),
        ..fullscreen
    };
    let ask = |facts| mode_ask(VrrMode::OnDemand, false, &facts);
    policy.follow(ask(fullscreen), at(0));
    assert_eq!(policy.follow(ask(rule_off), at(100)), VrrPolicyStep::Held);
    assert_eq!(
        policy.follow(ask(VrrFacts::default()), at(300)),
        VrrPolicyStep::Held
    );
    assert_eq!(
        policy.follow(ask(fullscreen), at(600)),
        VrrPolicyStep::Exited(VrrReason::RuleOff)
    );
    assert_eq!(
        policy.follow(ask(fullscreen), at(610)),
        VrrPolicyStep::Waits {
            reason: VrrReason::Fullscreen,
            until: at(1600)
        }
    );
}

/// m5a-s9 3.3: `vrr exit` tells a normal exit as `debounce` and one a forbid made as
/// `forbidden:<reason>` (the mode `off` forbids too).
#[test]
fn an_exit_is_named_as_the_s9_report_reads_it() {
    let named: Vec<(VrrReason, String)> = [
        VrrReason::Stopped,
        VrrReason::Inactive,
        VrrReason::Locked,
        VrrReason::ColorSwitch,
        VrrReason::Overview,
        VrrReason::ModeOff,
        VrrReason::RuleOff,
        VrrReason::NoTrigger,
    ]
    .into_iter()
    .map(|reason| (reason, reason.exit_name()))
    .collect();
    assert_eq!(
        named,
        [
            (VrrReason::Stopped, "forbidden:stopped".to_owned()),
            (VrrReason::Inactive, "forbidden:inactive".to_owned()),
            (VrrReason::Locked, "forbidden:lock".to_owned()),
            (VrrReason::ColorSwitch, "forbidden:color-switch".to_owned()),
            (VrrReason::Overview, "forbidden:overview".to_owned()),
            (VrrReason::ModeOff, "forbidden:mode-off".to_owned()),
            (VrrReason::RuleOff, "debounce".to_owned()),
            (VrrReason::NoTrigger, "debounce".to_owned()),
        ]
    );
}

// L2 on the headless fixture.

/// The fixture, a client and its mapped window (focused), on the left output.
struct Desk {
    fixture: Fixture,
    client: TestClient,
    toplevel: ClientToplevel,
    output: OutputId,
    policy: OutputVrrPolicy,
}

impl Desk {
    fn new() -> Self {
        let mut fixture = Fixture::two_outputs().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let toplevel = fixture
            .map_toplevel(&mut client)
            .expect("a mapped toplevel");
        let output = fixture.output_ids()[0];
        Self {
            fixture,
            client,
            toplevel,
            output,
            policy: OutputVrrPolicy::default(),
        }
    }

    fn facts(&self) -> VrrFacts {
        self.fixture.state().vrr_facts(self.output)
    }

    /// Steps the output's policy at `ms` with what the state reads now (on demand), as the
    /// backend does; returns the value wanted.
    fn step(&mut self, ms: u64) -> bool {
        let facts = self.facts();
        self.policy
            .follow(mode_ask(VrrMode::OnDemand, false, &facts), at(ms));
        self.policy.wanted()
    }

    fn roundtrip(&mut self) {
        self.fixture
            .roundtrip(&mut self.client)
            .expect("a roundtrip");
    }

    fn fullscreen(&mut self, on: bool) {
        if on {
            self.client
                .set_fullscreen(self.toplevel)
                .expect("a request");
        } else {
            self.client
                .unset_fullscreen(self.toplevel)
                .expect("a request");
        }
        self.roundtrip();
    }

    /// Locks the session with a new client (its lock surfaces drawn and shown).
    fn lock(&mut self) -> TestClient {
        let mut locker = self.fixture.connect().expect("a locker");
        locker.lock_session().expect("a lock");
        self.fixture.roundtrip(&mut locker).expect("a roundtrip");
        let surfaces: Vec<ClientLockSurface> = ["fixture-1", "fixture-2"]
            .iter()
            .map(|name| locker.lock_surface(name).expect("a lock surface"))
            .collect();
        self.fixture.roundtrip(&mut locker).expect("a roundtrip");
        for &surface in &surfaces {
            locker
                .ack_lock_surface_and_attach(surface)
                .expect("a drawn lock surface");
        }
        self.fixture.roundtrip(&mut locker).expect("a roundtrip");
        for id in self.fixture.output_ids() {
            let _ = self.fixture.state_mut().scene_lock(id);
            self.fixture.state_mut().lock_frame_shown(id);
        }
        self.fixture.roundtrip(&mut locker).expect("a roundtrip");
        locker
    }

    fn unlock(&mut self, mut locker: TestClient) {
        locker.unlock_session().expect("an unlock");
        self.fixture.roundtrip(&mut locker).expect("a roundtrip");
        self.roundtrip();
    }
}

/// A fullscreen window enters VRR at once; leaving fullscreen leaves it 500 ms later.
#[test]
fn a_fullscreen_window_enters_at_once_and_its_end_leaves_after_500_ms() {
    let mut desk = Desk::new();
    assert!(!desk.step(0), "a normal window");

    desk.fullscreen(true);
    assert!(desk.facts().front_fullscreen);
    assert!(desk.step(10));
    assert_eq!(desk.policy.engaged(), Some(VrrReason::Fullscreen));

    desk.fullscreen(false);
    assert!(!desk.facts().front_fullscreen);
    assert!(desk.step(100));
    assert!(desk.step(599));
    assert!(!desk.step(600));
}

/// Only the output the fullscreen window is on enters VRR.
#[test]
fn a_fullscreen_window_asks_only_of_its_output() {
    let mut desk = Desk::new();
    desk.fullscreen(true);
    let right = desk.fixture.output_ids()[1];
    assert!(desk.facts().front_fullscreen);
    assert!(!desk.fixture.state().vrr_facts(right).front_fullscreen);
}

/// A window shown over the fullscreen one for 200 ms (a notification's window) does not
/// leave VRR.
#[test]
fn a_window_over_the_fullscreen_one_for_a_moment_does_not_leave() {
    let mut desk = Desk::new();
    desk.fullscreen(true);
    assert!(desk.step(0));

    let flash = desk
        .fixture
        .map_toplevel(&mut desk.client)
        .expect("a window over it");
    assert!(!desk.facts().front_fullscreen, "covered");
    assert!(desk.step(100));
    assert!(desk.step(250));
    desk.client.destroy_toplevel(flash).expect("its end");
    desk.roundtrip();
    assert!(desk.facts().front_fullscreen, "uncovered");
    assert!(desk.step(300));
    assert!(desk.step(1000), "never left");
}

/// The lock leaves VRR at once; after the unlock it comes back once the cooldown of that
/// exit ends.
#[test]
fn the_lock_leaves_at_once_and_vrr_comes_back_after_the_cooldown() {
    let mut desk = Desk::new();
    desk.fullscreen(true);
    assert!(desk.step(0));

    let locker = desk.lock();
    assert!(desk.facts().locked);
    assert!(!desk.step(100), "at once");

    desk.unlock(locker);
    assert!(!desk.facts().locked);
    assert!(desk.facts().front_fullscreen);
    assert!(!desk.step(400), "within the cooldown");
    assert!(matches!(
        desk.policy
            .follow(mode_ask(VrrMode::OnDemand, false, &desk.facts()), at(500)),
        VrrPolicyStep::Held
    ));
    assert!(desk.step(1100), "at its end");
}

/// An overview shown on the output leaves VRR at once.
#[test]
fn an_overview_leaves_at_once() {
    let mut desk = Desk::new();
    desk.fullscreen(true);
    assert!(desk.step(0));

    let output = desk.output;
    desk.fixture
        .state_mut()
        .open_overview(OverviewMode::FastSwitcher, output, None);
    assert!(desk.facts().overview);
    assert!(!desk.step(100));
    let right = desk.fixture.output_ids()[1];
    assert!(
        !desk.fixture.state().vrr_facts(right).overview,
        "on its own output"
    );
}

/// A color switch (the backend's fact) leaves VRR at once.
#[test]
fn a_color_switch_leaves_at_once() {
    let mut desk = Desk::new();
    desk.fullscreen(true);
    assert!(desk.step(0));
    let mut facts = desk.facts();
    facts.color_switch = true;
    assert_eq!(
        desk.policy
            .follow(mode_ask(VrrMode::OnDemand, false, &facts), at(100)),
        VrrPolicyStep::Exited(VrrReason::ColorSwitch)
    );
}

/// A focused game (wp_content_type_v1) maximized on the output enters VRR; the same window
/// without the content type does not.
#[test]
fn a_maximized_game_enters_and_a_maximized_window_does_not() {
    let mut desk = Desk::new();
    assert_eq!(
        desk.client.announced_globals("wp_content_type_manager_v1"),
        1,
        "the global"
    );
    desk.client.set_maximized(desk.toplevel).expect("a request");
    desk.roundtrip();
    assert_eq!(
        desk.facts().focused,
        Some(FocusedWindow {
            rule: None,
            game: false,
            fills: true
        })
    );
    assert!(!desk.step(0));

    desk.client
        .set_content_type(desk.toplevel, ContentKind::Game)
        .expect("a content type");
    desk.client.commit(desk.toplevel).expect("a commit");
    desk.roundtrip();
    assert!(desk.facts().focused.is_some_and(|f| f.game));
    assert!(desk.step(1100));
    assert_eq!(desk.policy.engaged(), Some(VrrReason::Game));

    desk.client
        .set_content_type(desk.toplevel, ContentKind::Video)
        .expect("a content type");
    desk.client.commit(desk.toplevel).expect("a commit");
    desk.roundtrip();
    assert!(desk.facts().focused.is_some_and(|f| !f.game));
}

/// A `[[vrr.rule]]` off for the focused window wins over its fullscreen; one on enters VRR
/// for a window that is only shown there.
#[test]
fn the_rules_of_the_focused_window_decide_over_the_rest() {
    let mut desk = Desk::new();
    desk.client
        .set_app_id(desk.toplevel, "video-player")
        .expect("an app_id");
    desk.client
        .set_title(desk.toplevel, "a film")
        .expect("a title");
    desk.client.commit(desk.toplevel).expect("a commit");
    desk.roundtrip();
    let rule = |app_id: &str, vrr| VrrRule {
        app_id: Some(NamePattern::new(app_id)),
        title: None,
        vrr,
    };
    let with_rules = |rules| Config {
        vrr: VrrConfig {
            rules,
            ..VrrConfig::default()
        },
        ..Config::default()
    };

    desk.fixture
        .state_mut()
        .use_config(with_rules(vec![rule("video-*", RuleVrr::Off)]));
    desk.fullscreen(true);
    assert_eq!(
        desk.facts().focused.and_then(|f| f.rule),
        Some(RuleVrr::Off)
    );
    assert!(!desk.step(0), "off wins over fullscreen");

    desk.fullscreen(false);
    desk.fixture
        .state_mut()
        .use_config(with_rules(vec![rule("video-player", RuleVrr::On)]));
    assert!(desk.step(100), "on for a window shown there");
    assert_eq!(desk.policy.engaged(), Some(VrrReason::RuleOn));
}
