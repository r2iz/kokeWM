// SPDX-License-Identifier: GPL-3.0-or-later
//! Version 8 of the contract (ADR-047): the user's messages and the overlays' refusals, which
//! no session of a lower version is sent, and the frames both sides read (`testdata/tier8/`,
//! which the C# suite reads too). `KOKE_REGEN=1` writes the frames instead:
//! `KOKE_REGEN=1 cargo test -p koke-policy --test tier8`.

mod strategies;

use std::fmt::Debug;

use koke_policy::contract::ui::{
    UiAlign, UiAnimation, UiContent, UiDirection, UiFill, UiLength, UiNode, UiNodeId, UiSpring,
    UiStyle, UiText, UiVec2,
};
use koke_policy::contract::{
    Command, DeclarationKind, DeclarationRefusal, Event, FromPolicy, Overlay, OverlayAnchor,
    OverlayId, OwnerKind, PolicyMessage, PolicyOutputId, RefusedDeclaration, ShowOverlay, ToPolicy,
    World,
};
use koke_policy::tier::outgoing;
use koke_policy::wire::{Decoder, Encoder, WireMessage};
use koke_policy::{bundle, overlay};
use proptest::prelude::*;
use strategies::to_policy;

/// `msg` as a kokeWM that knows nothing of version 8 makes it; `None`: it makes no such
/// message.
fn before_version_8(msg: ToPolicy) -> Option<ToPolicy> {
    match msg {
        ToPolicy::Event(Event::Message(_)) => None,
        ToPolicy::Event(Event::DeclarationsRefused(refused)) => {
            let told = refused.len();
            let refused: Vec<_> = refused
                .into_iter()
                .filter(|r| r.kind != DeclarationKind::Overlay)
                .collect();
            (told == 0 || !refused.is_empty())
                .then_some(ToPolicy::Event(Event::DeclarationsRefused(refused)))
        }
        msg => Some(msg),
    }
}

proptest! {
    /// A session of a lower version is sent what a kokeWM without version 8 sent it.
    #[test]
    fn a_lower_session_is_sent_nothing_of_version_8(msg in to_policy(), version in 2..=7_u32) {
        let without = before_version_8(msg.clone()).and_then(|msg| outgoing(msg, version));
        prop_assert_eq!(outgoing(msg, version), without);
    }
}

fn message(name: &str, body: &str) -> ToPolicy {
    ToPolicy::Event(Event::Message(PolicyMessage {
        name: name.into(),
        body: body.into(),
    }))
}

/// A message with a body, one without, one of several lines; an overlay refused for an image, one
/// refused without a word.
fn to_the_policy() -> Vec<ToPolicy> {
    vec![
        message("volume", "42"),
        message("mute", ""),
        message("note", "音量\n42 %"),
        ToPolicy::Event(Event::DeclarationsRefused(vec![
            RefusedDeclaration {
                kind: DeclarationKind::Overlay,
                index: 1,
                detail: "an image kokeWM does not hold".into(),
                reason: Some(DeclarationRefusal::UnknownImage),
                image: vec![9; 32],
                slot: None,
                declared_id: Some(7),
                shader: Vec::new(),
            },
            RefusedDeclaration {
                kind: DeclarationKind::Overlay,
                index: 64,
                detail: String::new(),
                reason: Some(DeclarationRefusal::Budget),
                image: Vec::new(),
                slot: None,
                declared_id: Some(8),
                shader: Vec::new(),
            },
        ])),
    ]
}

fn px(value: f32) -> Option<UiLength> {
    Some(UiLength::Px(value))
}

/// A bar of 42 % with its number, at the bottom of an output; one with nothing but its size, in
/// the middle of the output the pointer is on; one let go.
fn from_the_policy() -> Vec<FromPolicy> {
    let filled = UiNode {
        style: Some(UiStyle {
            width: Some(UiLength::Fraction(0.42)),
            height: Some(UiLength::Fraction(1.0)),
            fill: Some(UiFill::Solid(0x4ade_80ff)),
            ..UiStyle::default()
        }),
        animation: Some(UiAnimation::Spring(UiSpring {
            response: 0.25,
            damping_fraction: 1.0,
        })),
        ..UiNode::new(UiNodeId(3))
    };
    let track = UiNode {
        style: Some(UiStyle {
            grow: Some(1.0),
            height: px(8.0),
            corner_radius: Some(4.0),
            fill: Some(UiFill::Solid(0xffff_ff33)),
            ..UiStyle::default()
        }),
        children: vec![filled],
        ..UiNode::new(UiNodeId(2))
    };
    let number = UiNode {
        content: UiContent::Text(UiText::Literal("42".into())),
        ..UiNode::new(UiNodeId(4))
    };
    let bar = UiNode {
        style: Some(UiStyle {
            direction: Some(UiDirection::Row),
            align_items: Some(UiAlign::Center),
            gap: Some(12.0),
            width: px(320.0),
            height: px(56.0),
            corner_radius: Some(16.0),
            fill: Some(UiFill::Solid(0x1010_14e6)),
            ..UiStyle::default()
        }),
        children: vec![track, number],
        ..UiNode::new(UiNodeId(1))
    };
    let plain = UiNode {
        style: Some(UiStyle {
            width: px(1.0),
            height: px(1.0),
            ..UiStyle::default()
        }),
        ..UiNode::new(UiNodeId(1))
    };
    let show = |id, overlay| {
        Command::ShowOverlay(Box::new(ShowOverlay {
            id: OverlayId(id),
            overlay,
        }))
    };
    vec![FromPolicy::Commands(vec![
        show(
            7,
            Some(Overlay {
                tree: bar,
                output: Some(PolicyOutputId(2)),
                anchor: OverlayAnchor::Bottom,
                margin: UiVec2 { x: 0.0, y: 96.0 },
                duration_ms: 1200,
            }),
        ),
        show(
            8,
            Some(Overlay {
                tree: plain,
                output: None,
                anchor: OverlayAnchor::Center,
                margin: UiVec2 { x: 0.0, y: 0.0 },
                duration_ms: 0,
            }),
        ),
        show(7, None),
    ])]
}

/// The frames of `messages` are the file `name`, and are read back as `messages`; `KOKE_REGEN=1`
/// writes the file.
fn is_read_by_both<M: WireMessage + Clone + Debug + PartialEq>(name: &str, messages: &[M]) {
    let path = format!(
        "{}/../../proto/kokewm/policy/v1/testdata/tier8/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    let frames: Vec<u8> = messages
        .iter()
        .flat_map(|msg| {
            let msg = msg.clone();
            Encoder::default().encode(msg).expect("it fits a frame")
        })
        .collect();
    if std::env::var_os("KOKE_REGEN").is_some_and(|v| v == "1") {
        std::fs::write(path, &frames).expect("the frames written");
        return;
    }
    assert_eq!(std::fs::read(path).expect("the frames"), frames, "{name}");
    let mut decoder = Decoder::default();
    decoder.push(&frames);
    for msg in messages {
        let read = decoder.next_message().expect("a frame decodes");
        assert_eq!(read.as_ref(), Some(msg), "{name}");
    }
    assert_eq!(decoder.next_message::<M>().expect("the end"), None);
}

#[test]
fn the_frames_of_version_8_are_what_both_sides_read() {
    let sent: Vec<ToPolicy> = (to_the_policy().into_iter())
        .map(|msg| outgoing(msg, 8).expect("version 8 has it"))
        .collect();
    assert_eq!(sent, to_the_policy(), "whole");
    is_read_by_both("messages-to-policy.frames", &sent);
    is_read_by_both("show-overlay.frames", &from_the_policy());
}

/// The overlays of the frames are ones kokeWM takes, and a lower session's command is refused.
#[test]
fn a_session_of_version_8_alone_shows_overlays() {
    let [FromPolicy::Commands(commands)] = &from_the_policy()[..] else {
        panic!("one batch of commands");
    };
    let world = World {
        serial: 1,
        windows: Vec::new(),
        outputs: Vec::new(),
        stack: Vec::new(),
        window_focus: None,
        keyboard_owner_kind: OwnerKind::None,
        groups: Vec::new(),
        pointer: None,
    };
    let taken = bundle::check(commands.clone(), &world, 8);
    assert_eq!(taken.refused, []);
    let places: Vec<u32> = taken.overlays.iter().map(|o| o.index).collect();
    assert_eq!(places, [0, 1, 2]);
    for change in taken.overlays {
        if let Some(overlay) = change.show.overlay {
            overlay::check(overlay, &|_: &[u8]| false).expect("an overlay kokeWM takes");
        }
    }
    let lower = bundle::check(commands.clone(), &world, 7);
    assert_eq!(lower.overlays, []);
    assert_eq!(lower.refused.len(), 3, "{:?}", lower.refused);
}

/// What the sample of an on-screen display (`policy/samples/ui-osd`) shows of four messages, as
/// the C# suite writes it: kokeWM takes each whole.
#[test]
fn kokewm_takes_the_overlays_of_the_sample() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../proto/kokewm/policy/v1/testdata/tier8/osd-sample.frames"
    );
    let mut decoder = Decoder::default();
    decoder.push(&std::fs::read(path).expect("the frames"));
    let mut shown = Vec::new();
    while let Some(msg) = decoder.next_message().expect("a frame decodes") {
        let FromPolicy::Commands(commands) = msg else {
            panic!("only commands: {msg:?}");
        };
        shown.extend(commands);
    }
    assert_eq!(shown.len(), 4);
    for command in shown {
        let Command::ShowOverlay(show) = command else {
            panic!("only overlays: {command:?}");
        };
        let overlay = show.overlay.expect("an overlay");
        let taken = overlay::check(overlay, &|_: &[u8]| false).expect("one kokeWM takes");
        assert_eq!(taken.size, (320, 56));
    }
}
