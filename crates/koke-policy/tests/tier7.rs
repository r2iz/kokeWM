// SPDX-License-Identifier: GPL-3.0-or-later
//! Version 7 of the contract (ADR-035): what a client says of its toplevel and the bell, which
//! no session of a lower version is sent, wherever a message has a window; and the frames both
//! sides read (`testdata/tier7/`, which the C# suite reads too). `KOKE_REGEN=1` writes the
//! frames instead: `KOKE_REGEN=1 cargo test -p koke-policy --test tier7`.

mod strategies;

use koke_policy::contract::{
    Event, ManageHints, OwnerKind, Point, PolicyWindowId, Rect, Request, RequestKind, Size,
    ToPolicy, WindowInfo, WindowState, WorldDelta,
};
use koke_policy::tier::outgoing;
use koke_policy::wire::{Decoder, Encoder};
use proptest::prelude::*;
use strategies::to_policy;

/// `msg` as a kokeWM that knows nothing of version 7 makes it; `None`: it makes no such
/// message.
fn before_version_7(mut msg: ToPolicy) -> Option<ToPolicy> {
    let unsaid = |modal: &mut bool, tag: &mut String, description: &mut String| {
        *modal = false;
        tag.clear();
        description.clear();
    };
    let window = |w: &mut WindowInfo| {
        unsaid(
            &mut w.modal,
            &mut w.toplevel_tag,
            &mut w.toplevel_description,
        );
    };
    match &mut msg {
        ToPolicy::FullState(world) => world.windows.iter_mut().for_each(window),
        ToPolicy::WorldDelta(delta) => delta.windows.iter_mut().for_each(window),
        ToPolicy::Event(Event::Bell(_)) => return None,
        ToPolicy::Event(Event::WindowMapped(info) | Event::WindowChanged { info, .. }) => {
            window(info);
        }
        ToPolicy::Request(Request {
            kind: RequestKind::Manage { hints, .. },
            ..
        }) => unsaid(
            &mut hints.modal,
            &mut hints.toplevel_tag,
            &mut hints.toplevel_description,
        ),
        _ => {}
    }
    Some(msg)
}

proptest! {
    /// A session of a lower version is sent what a kokeWM without version 7 sent it.
    #[test]
    fn a_lower_session_is_sent_nothing_of_version_7(msg in to_policy(), version in 2..=6_u32) {
        let without = before_version_7(msg.clone()).and_then(|msg| outgoing(msg, version));
        prop_assert_eq!(outgoing(msg, version), without);
    }
}

fn id(index: u32) -> PolicyWindowId {
    PolicyWindowId {
        index,
        generation: 1,
    }
}

/// A modal dialog with a tag and a description, in the world and as a new window; a bell with
/// a window and without.
fn messages() -> Vec<ToPolicy> {
    let dialog = WindowInfo {
        id: id(4),
        app_id: "org.example.Editor".into(),
        title: "Save changes?".into(),
        rect: Rect {
            x: 100.0,
            y: 80.0,
            width: 400.0,
            height: 200.0,
        },
        output: None,
        state: WindowState::Normal,
        minimized: false,
        hidden_by_policy: false,
        parent: Some(id(3)),
        home: None,
        tag: "ws=0,1".into(),
        group: None,
        modal: true,
        toplevel_tag: "confirm-close".into(),
        toplevel_description: "保存の確認".into(),
    };
    let hints = ManageHints {
        app_id: dialog.app_id.clone(),
        title: dialog.title.clone(),
        parent: dialog.parent,
        size: Some(Size {
            width: 400.0,
            height: 200.0,
        }),
        min_size: None,
        max_size: None,
        requested: WindowState::Normal,
        modal: true,
        toplevel_tag: dialog.toplevel_tag.clone(),
        toplevel_description: dialog.toplevel_description.clone(),
    };
    vec![
        ToPolicy::Request(Request {
            seq: 7,
            budget_ms: 100,
            kind: RequestKind::Manage {
                id: id(4),
                hints,
                pointer: Some(Point { x: 5.0, y: 6.0 }),
            },
        }),
        ToPolicy::WorldDelta(WorldDelta {
            serial: 9,
            base: 8,
            windows: vec![dialog],
            removed: Vec::new(),
            outputs: None,
            stack: Some(vec![id(4), id(3)]),
            window_focus: Some(Some(id(4))),
            keyboard_owner: Some(OwnerKind::Window),
            groups: None,
        }),
        ToPolicy::Event(Event::Bell(Some(id(4)))),
        ToPolicy::Event(Event::Bell(None)),
    ]
}

#[test]
fn the_frames_of_version_7_are_what_both_sides_read() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../proto/kokewm/policy/v1/testdata/tier7/toplevels-and-bell.frames"
    );
    let frames: Vec<u8> = messages()
        .into_iter()
        .map(|msg| outgoing(msg, 7).expect("version 7 has it"))
        .flat_map(|msg| Encoder::default().encode(msg).expect("it fits a frame"))
        .collect();
    if std::env::var_os("KOKE_REGEN").is_some_and(|v| v == "1") {
        std::fs::write(path, &frames).expect("the frames written");
        return;
    }
    assert_eq!(std::fs::read(path).expect("the frames"), frames);
    let mut decoder = Decoder::default();
    decoder.push(&frames);
    for msg in messages() {
        assert_eq!(decoder.next_message().expect("a frame decodes"), Some(msg));
    }
    assert_eq!(decoder.next_message::<ToPolicy>().expect("the end"), None);
}
