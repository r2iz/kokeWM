// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: the events from one observation to the next, kind by kind.

use koke_ipc::event::{
    CaptureState, ConfigState, Event, Focus, GroupInfo, Groups, OutputBlurState, OutputGroup,
    OutputInfo, PolicyState, Snapshot, ToplevelChange, ToplevelInfo,
};
use koke_ipc::reply::{EffectState, Mode};

use super::{Observed, changes};

fn output(name: &str, scale: f64) -> OutputInfo {
    OutputInfo {
        name: name.into(),
        enabled: true,
        powered: true,
        mode: Some(Mode {
            width: 1920,
            height: 1200,
            refresh_mhz: Some(60_000),
        }),
        scale,
        transform: "normal".into(),
        x: 0,
        y: 0,
        width: 1920,
        height: 1200,
        hdr: false,
        is_virtual: false,
    }
}

fn toplevel(id: &str, app_id: &str, output: Option<&str>, state: &[&str]) -> ToplevelInfo {
    ToplevelInfo {
        id: id.into(),
        app_id: app_id.into(),
        output: output.map(Into::into),
        state: state.iter().map(|&s| s.into()).collect(),
    }
}

fn effect(name: &str, trial: &str) -> EffectState {
    EffectState {
        name: name.into(),
        trial: trial.into(),
        reverted: None,
    }
}

fn blur(output: &str, state: &str, reason: Option<&str>) -> OutputBlurState {
    OutputBlurState {
        output: output.into(),
        state: state.into(),
        reason: reason.map(Into::into),
    }
}

fn policy(host: &str, stage: Option<u32>) -> PolicyState {
    PolicyState {
        host: host.into(),
        stage,
    }
}

fn config(applied: bool, message: &str) -> ConfigState {
    ConfigState {
        applied,
        message: message.into(),
    }
}

/// Every kind observed.
fn everything() -> Observed {
    Observed {
        snapshot: Snapshot {
            outputs: Some(vec![output("DP-1", 1.0), output("DP-2", 1.5)]),
            toplevels: Some(vec![
                toplevel("a.1", "foot", Some("DP-1"), &["activated"]),
                toplevel("a.2", "mpv", Some("DP-2"), &[]),
            ]),
            focus: Some(Focus {
                toplevel: Some("a.1".into()),
                output: Some("DP-1".into()),
            }),
            groups: Some(Groups {
                groups: vec![GroupInfo {
                    id: 1,
                    name: "1".into(),
                    output: None,
                }],
                current: vec![OutputGroup {
                    output: "DP-1".into(),
                    group: 1,
                }],
            }),
            capture: Some(CaptureState {
                active: false,
                sessions: 0,
            }),
            policy: Some(policy("failover", None)),
            config: Some(config(true, "")),
            effects: Some(vec![effect("zap", "untried"), effect("expo", "untried")]),
            blur: Some(vec![blur("DP-1", "enabled", None)]),
        },
        config_loads: 1,
    }
}

#[test]
fn the_same_state_tells_nothing() {
    assert_eq!(changes(&everything(), &everything()), []);
}

#[test]
fn outputs_that_went_then_those_new_or_changed() {
    let before = everything();
    let mut now = everything();
    let outputs = now.snapshot.outputs.as_mut().unwrap();
    outputs.remove(0);
    outputs[0].scale = 2.0;
    outputs.push(output("HDMI-A-1", 1.0));
    assert_eq!(
        changes(&before, &now),
        [
            Event::OutputRemoved {
                name: "DP-1".into()
            },
            Event::OutputChanged(output("DP-2", 2.0)),
            Event::OutputChanged(output("HDMI-A-1", 1.0)),
        ]
    );
}

#[test]
fn toplevels_that_went_then_those_added_or_changed_with_the_fields_that_changed() {
    let before = everything();
    let mut now = everything();
    let toplevels = now.snapshot.toplevels.as_mut().unwrap();
    toplevels.remove(0);
    toplevels[0].state = vec!["activated".into(), "maximized".into()];
    toplevels[0].output = None;
    toplevels.push(toplevel("a.3", "foot", Some("DP-1"), &[]));
    assert_eq!(
        changes(&before, &now),
        [
            Event::ToplevelRemoved { id: "a.1".into() },
            Event::ToplevelChanged(ToplevelChange {
                id: "a.2".into(),
                app_id: None,
                output: Some(None),
                state: Some(vec!["activated".into(), "maximized".into()]),
            }),
            Event::ToplevelAdded(toplevel("a.3", "foot", Some("DP-1"), &[])),
        ]
    );
}

#[test]
fn a_toplevels_new_app_id_alone() {
    let before = everything();
    let mut now = everything();
    now.snapshot.toplevels.as_mut().unwrap()[1].app_id = "mpv-2".into();
    assert_eq!(
        changes(&before, &now),
        [Event::ToplevelChanged(ToplevelChange {
            id: "a.2".into(),
            app_id: Some("mpv-2".into()),
            output: None,
            state: None,
        })]
    );
}

#[test]
fn the_focus_groups_captures_and_host_are_one_event_each() {
    let before = everything();
    let mut now = everything();
    let snapshot = &mut now.snapshot;
    let focus = Focus {
        toplevel: None,
        output: Some("DP-2".into()),
    };
    snapshot.focus = Some(focus.clone());
    let groups = snapshot.groups.as_mut().unwrap();
    groups.current[0].group = 2;
    let groups = groups.clone();
    let capture = CaptureState {
        active: true,
        sessions: 2,
    };
    snapshot.capture = Some(capture.clone());
    snapshot.policy = Some(policy("up", Some(3)));
    assert_eq!(
        changes(&before, &now),
        [
            Event::Focus(focus),
            Event::Groups(groups),
            Event::Capture(capture),
            Event::Policy(policy("up", Some(3))),
        ]
    );
}

#[test]
fn each_configuration_load_is_an_event_even_with_the_same_result() {
    let before = everything();
    let mut now = everything();
    now.config_loads = 2;
    assert_eq!(changes(&before, &now), [Event::Config(config(true, ""))]);
    let mut refused = now.clone();
    refused.config_loads = 3;
    refused.snapshot.config = Some(config(false, "line 3: no such key"));
    assert_eq!(
        changes(&now, &refused),
        [Event::Config(config(false, "line 3: no such key"))]
    );
}

#[test]
fn each_effect_that_changed_is_an_event() {
    let before = everything();
    let mut now = everything();
    now.snapshot.effects.as_mut().unwrap()[1].trial = "quarantined".into();
    assert_eq!(
        changes(&before, &now),
        [Event::Effect(effect("expo", "quarantined"))]
    );
}

/// ADR-031 decision 40: an output's blur that falls back, is probed or comes back, and an
/// output's blur that comes or goes, is one `blur` event with every output's, after the
/// effects'.
#[test]
fn a_change_of_the_outputs_blur_is_one_event_after_the_effects() {
    let before = everything();
    let mut now = everything();
    now.snapshot.effects.as_mut().unwrap()[0].trial = "trying".into();
    now.snapshot.blur = Some(vec![
        blur("DP-1", "fallback", Some("overrun")),
        blur("DP-2", "enabled", None),
    ]);
    assert_eq!(
        changes(&before, &now),
        [
            Event::Effect(effect("zap", "trying")),
            Event::Blur {
                outputs: vec![
                    blur("DP-1", "fallback", Some("overrun")),
                    blur("DP-2", "enabled", None),
                ]
            },
        ]
    );
    let mut gone = everything();
    gone.snapshot.blur = Some(vec![]);
    assert_eq!(changes(&before, &gone), [Event::Blur { outputs: vec![] }]);
}

/// A kind starts to be observed when its first subscriber comes (whose snapshot tells it),
/// and stops when its last goes: neither is an event.
#[test]
fn a_kind_observed_at_one_side_alone_tells_nothing() {
    let mut before = everything();
    before.snapshot.toplevels = None;
    before.snapshot.capture = None;
    let mut now = everything();
    now.snapshot.outputs = None;
    now.config_loads = 9;
    now.snapshot.config = None;
    assert_eq!(changes(&before, &now), []);
}
