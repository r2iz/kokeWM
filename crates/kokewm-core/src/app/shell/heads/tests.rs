// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 (m6-plan W7: the table of what the heads are told; 3 の 20, 3 の 23; ADR-030 decisions
//! 18, 19, 21, 22): the changes from one snapshot of the heads to the next, in the protocol's
//! order, and what a configuration's asks become as a change of every head.

use koke_geom::{Point, Scale120, Size, Transform};
use smithay::reexports::wayland_server::protocol::wl_output::Transform as WireTransform;

use super::{Change, HeadView, Shown, Snapshot, change_of};
use crate::app::output_change::{
    HeadMode, HeadScale, HeadSettings, HeadWanted, HeadsChange, HeadsChangeRefusal,
};
use crate::output::configure::{HeadId, HeadIdentity, Mode};
use crate::protocols::output_management::{
    AskedHead, AskedMode, AskedSettings, HeadKey, HeadRef, ModeFacts,
};

const DP2: HeadId = HeadId(521);
const HDMI: HeadId = HeadId(548);

fn mode(w: i32, h: i32, refresh_mhz: u32) -> Mode {
    Mode {
        size: Size::new(w, h).expect("a size"),
        refresh_mhz,
    }
}

fn identity(connector: &str, serial: &str) -> HeadIdentity {
    HeadIdentity {
        make: "IOC".into(),
        model: "27M2V".into(),
        serial: serial.into(),
        connector: connector.into(),
    }
}

fn scale(n: u32) -> Scale120 {
    Scale120::from_wire(n).expect("a scale")
}

/// DP-2 in 600x360 at 60 Hz (preferred; 30 Hz too) at (0, 0), scale 1.5; HDMI-A-2 disabled.
fn desk() -> Snapshot {
    Snapshot::new(vec![
        HeadView {
            id: DP2,
            identity: identity("DP-2", "0001"),
            physical_mm: (600, 340),
            modes: vec![mode(600, 360, 60_000), mode(600, 360, 30_000)],
            preferred: vec![mode(600, 360, 60_000)],
            shown: Some(Shown {
                mode: mode(600, 360, 60_000),
                position: Point::new(0, 0),
                scale: scale(180),
                transform: Transform::Normal,
            }),
            adaptive_sync: false,
        },
        HeadView {
            id: HDMI,
            identity: identity("HDMI-A-2", ""),
            physical_mm: (0, 0),
            modes: vec![mode(320, 240, 60_000)],
            preferred: Vec::new(),
            shown: None,
            adaptive_sync: false,
        },
    ])
}

fn facts(m: Mode, preferred: bool) -> ModeFacts {
    ModeFacts {
        width: m.size.w(),
        height: m.size.h(),
        refresh_mhz: i32::try_from(m.refresh_mhz).expect("a refresh"),
        preferred,
    }
}

/// Changes `desk`'s head `id` by `f`.
fn changed(id: HeadId, f: impl FnOnce(&mut HeadView)) -> Snapshot {
    let mut heads = desk().heads().to_vec();
    f(heads.iter_mut().find(|h| h.id == id).expect("the head"));
    Snapshot::new(heads)
}

/// Bound to nothing told yet: each head with its facts, its modes, and (enabled) its whole
/// state; a disabled head is not told enabled (it starts disabled).
#[test]
fn heads_against_nothing_are_added_with_their_modes_and_state() {
    let now = desk();
    let changes = Snapshot::diff(&Snapshot::default(), &now);
    assert_eq!(
        changes,
        [
            Change::Added(now.heads()[0].clone()),
            Change::ModeAdded(DP2, facts(mode(600, 360, 60_000), true)),
            Change::ModeAdded(DP2, facts(mode(600, 360, 30_000), false)),
            Change::Enabled(DP2, true),
            Change::CurrentMode(DP2, facts(mode(600, 360, 60_000), true)),
            Change::Position(DP2, Point::new(0, 0)),
            Change::Transform(DP2, Transform::Normal),
            Change::Scale(DP2, scale(180)),
            Change::Added(now.heads()[1].clone()),
            Change::ModeAdded(HDMI, facts(mode(320, 240, 60_000), false)),
        ]
    );
}

#[test]
fn nothing_changed_is_no_change() {
    assert_eq!(Snapshot::diff(&desk(), &desk()), []);
}

/// 3 の 20: only what changed of the state as applied.
#[test]
fn a_change_of_the_applied_state_tells_only_that() {
    let now = changed(DP2, |h| {
        let shown = h.shown.as_mut().expect("shown");
        shown.mode = mode(600, 360, 30_000);
        shown.position = Point::new(320, 0);
        shown.scale = scale(120);
        shown.transform = Transform::_90;
        h.adaptive_sync = true;
    });
    assert_eq!(
        Snapshot::diff(&desk(), &now),
        [
            Change::CurrentMode(DP2, facts(mode(600, 360, 30_000), false)),
            Change::Position(DP2, Point::new(320, 0)),
            Change::Transform(DP2, Transform::_90),
            Change::Scale(DP2, scale(120)),
            Change::AdaptiveSync(DP2, true),
        ]
    );
}

/// A head turned off is told disabled alone; one turned on is told its whole state.
#[test]
fn a_head_disabled_or_enabled() {
    let off = changed(DP2, |h| h.shown = None);
    assert_eq!(Snapshot::diff(&desk(), &off), [Change::Enabled(DP2, false)]);
    let on = changed(HDMI, |h| {
        h.shown = Some(Shown {
            mode: mode(320, 240, 60_000),
            position: Point::new(400, 0),
            scale: scale(120),
            transform: Transform::Normal,
        });
    });
    assert_eq!(
        Snapshot::diff(&desk(), &on),
        [
            Change::Enabled(HDMI, true),
            Change::CurrentMode(HDMI, facts(mode(320, 240, 60_000), false)),
            Change::Position(HDMI, Point::new(400, 0)),
            Change::Transform(HDMI, Transform::Normal),
            Change::Scale(HDMI, scale(120)),
        ]
    );
}

/// A head that went is removed before anything else; another monitor on the same connector
/// is another head.
#[test]
fn heads_that_go_first_and_another_monitor_is_another_head() {
    let mut heads = desk().heads().to_vec();
    heads.remove(1);
    heads[0].identity = identity("DP-2", "0002");
    let now = Snapshot::new(heads);
    let changes = Snapshot::diff(&desk(), &now);
    assert_eq!(changes[0], Change::Removed(DP2));
    assert_eq!(changes[1], Change::Removed(HDMI));
    assert_eq!(changes[2], Change::Added(now.heads()[0].clone()));
}

/// Modes that went and came; a mode whose preference changed goes and comes back, and the
/// current mode is told again then.
#[test]
fn modes_that_change_go_and_come() {
    let now = changed(DP2, |h| {
        h.modes = vec![mode(600, 360, 60_000), mode(600, 360, 143_998)];
        h.preferred = Vec::new();
    });
    assert_eq!(
        Snapshot::diff(&desk(), &now),
        [
            Change::ModeRemoved(DP2, facts(mode(600, 360, 60_000), true)),
            Change::ModeRemoved(DP2, facts(mode(600, 360, 30_000), false)),
            Change::ModeAdded(DP2, facts(mode(600, 360, 60_000), false)),
            Change::ModeAdded(DP2, facts(mode(600, 360, 143_998), false)),
            Change::CurrentMode(DP2, facts(mode(600, 360, 60_000), false)),
        ]
    );
}

/// 3 の 23 (ADR-030 decision 22): the name is the connector's, the description
/// `wl_output.description`'s form, the size in millimetres, the make, model and serial.
#[test]
fn a_heads_facts() {
    let facts = desk().heads()[0].facts();
    assert_eq!(facts.name, "DP-2");
    assert_eq!(facts.description, "IOC - 27M2V - DP-2");
    assert_eq!(facts.physical_size, (600, 340));
    assert_eq!(
        (
            facts.make.as_str(),
            facts.model.as_str(),
            facts.serial_number.as_str()
        ),
        ("IOC", "27M2V", "0001")
    );
    assert_eq!(desk().heads()[0].key(), HeadKey(521));
}

/// What a configuration asks becomes the change of every head, in its order: a listed mode,
/// the position, the scale rounded to the nearest 1/120 (one out of range kept for the
/// backend to refuse), the transform, adaptive sync; a disabled head; a custom mode.
#[test]
fn a_configuration_becomes_a_change_of_every_head() {
    let asked = [
        AskedHead {
            head: HeadRef::Live(HeadKey(521)),
            wanted: Some(AskedSettings {
                mode: Some(AskedMode::Listed(facts(mode(600, 360, 30_000), false))),
                position: Some((10, 20)),
                transform: Some(WireTransform::Flipped90),
                scale: Some(1.333_333),
                adaptive_sync: Some(true),
            }),
        },
        AskedHead {
            head: HeadRef::Live(HeadKey(548)),
            wanted: None,
        },
    ];
    let change = change_of(&desk(), &asked).expect("a change");
    assert_eq!(
        change,
        HeadsChange {
            heads: vec![
                (
                    identity("DP-2", "0001"),
                    HeadWanted::Enabled(HeadSettings {
                        mode: Some(HeadMode::Listed(mode(600, 360, 30_000))),
                        position: Some(Point::new(10, 20)),
                        scale: Some(HeadScale::Scale(scale(160))),
                        transform: Some(Transform::Flipped90),
                        adaptive_sync: Some(true),
                    }),
                ),
                (identity("HDMI-A-2", ""), HeadWanted::Disabled),
            ],
        }
    );
    let custom = [AskedHead {
        head: HeadRef::Live(HeadKey(521)),
        wanted: Some(AskedSettings {
            mode: Some(AskedMode::Custom {
                width: 640,
                height: 480,
                refresh_mhz: 0,
            }),
            scale: Some(100.0),
            ..AskedSettings::default()
        }),
    }];
    let HeadWanted::Enabled(settings) = change_of(&desk(), &custom).expect("a change").heads[0].1
    else {
        panic!("enabled");
    };
    assert_eq!(settings.mode, Some(HeadMode::Custom));
    assert_eq!(settings.scale, Some(HeadScale::OutOfRange));
}

/// ADR-030 decision 19 (5): a head or a mode that went, or a head the snapshot does not have,
/// cannot be carried out.
#[test]
fn what_went_cannot_be_carried_out() {
    let gone_head = [AskedHead {
        head: HeadRef::Gone,
        wanted: None,
    }];
    assert!(matches!(
        change_of(&desk(), &gone_head),
        Err(HeadsChangeRefusal::Heads)
    ));
    let unknown = [AskedHead {
        head: HeadRef::Live(HeadKey(1)),
        wanted: None,
    }];
    assert!(matches!(
        change_of(&desk(), &unknown),
        Err(HeadsChangeRefusal::Heads)
    ));
    let gone_mode = [AskedHead {
        head: HeadRef::Live(HeadKey(521)),
        wanted: Some(AskedSettings {
            mode: Some(AskedMode::Gone),
            ..AskedSettings::default()
        }),
    }];
    assert!(matches!(
        change_of(&desk(), &gone_mode),
        Err(HeadsChangeRefusal::Mode { head: DP2 })
    ));
}
