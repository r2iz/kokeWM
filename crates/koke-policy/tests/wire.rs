// SPDX-License-Identifier: GPL-3.0-or-later
//! The wire through its public API: every message of the contract survives the prost bytes,
//! frames survive any split of the stream, and what is too large or not a message is refused.

mod strategies;

use koke_policy::contract::{
    Answer, BindingAction, BindingDecl, BindingFlags, CallbackId, Command, FromPolicy, Hello,
    IrSymbol, OverviewSymbol, SimulationChoice, SimulationRule, SimulationSymbol, ToPolicy,
};
use koke_policy::wire::{Decoder, Encoder, MAX_FRAME, WireError, WireMessage};
use proptest::collection::vec;
use proptest::prelude::*;
use strategies::{command, event, from_policy, reply, request, to_policy, world, world_delta};

fn frame<M: WireMessage>(msg: M) -> Vec<u8> {
    Encoder::default()
        .encode(msg)
        .expect("a small message fits a frame")
}

fn decode_all<M: WireMessage>(bytes: &[u8]) -> Result<Vec<M>, WireError> {
    let mut decoder = Decoder::default();
    decoder.push(bytes);
    let mut out = Vec::new();
    while let Some(msg) = decoder.next_message()? {
        out.push(msg);
    }
    Ok(out)
}

fn round_trip<M: WireMessage + Clone>(msg: &M) -> M {
    let mut decoded = decode_all::<M>(&frame(msg.clone())).expect("a frame decodes");
    assert_eq!(decoded.len(), 1, "one frame, one message");
    decoded.remove(0)
}

proptest! {
    #[test]
    fn every_message_to_the_policy_round_trips(msg in to_policy()) {
        prop_assert_eq!(round_trip(&msg), msg);
    }

    #[test]
    fn every_message_from_the_policy_round_trips(msg in from_policy()) {
        prop_assert_eq!(round_trip(&msg), msg);
    }

    #[test]
    fn every_event_round_trips(event in event()) {
        let msg = ToPolicy::Event(event);
        prop_assert_eq!(round_trip(&msg), msg);
    }

    #[test]
    fn every_request_round_trips(request in request()) {
        let msg = ToPolicy::Request(request);
        prop_assert_eq!(round_trip(&msg), msg);
    }

    #[test]
    fn every_world_round_trips(world in world()) {
        let msg = ToPolicy::FullState(world);
        prop_assert_eq!(round_trip(&msg), msg);
    }

    #[test]
    fn every_command_round_trips(command in command()) {
        let msg = FromPolicy::Commands(vec![command]);
        prop_assert_eq!(round_trip(&msg), msg);
    }

    #[test]
    fn every_reply_round_trips(seq in any::<u64>(), reply in reply()) {
        let msg = FromPolicy::Answer(Answer { seq, reply, along: Vec::new() });
        prop_assert_eq!(round_trip(&msg), msg);
    }

    #[test]
    fn every_world_delta_round_trips(delta in world_delta()) {
        let msg = ToPolicy::WorldDelta(delta);
        prop_assert_eq!(round_trip(&msg), msg);
    }

    /// Frames come out whole and in order however the stream is cut into reads.
    #[test]
    fn frames_survive_any_split_of_the_stream(
        msgs in vec(to_policy(), 1..5),
        cuts in vec(any::<prop::sample::Index>(), 0..8),
    ) {
        let stream: Vec<u8> = msgs.iter().cloned().flat_map(frame).collect();
        let mut cuts: Vec<usize> = cuts.iter().map(|c| c.index(stream.len() + 1)).collect();
        cuts.push(0);
        cuts.push(stream.len());
        cuts.sort_unstable();
        let mut decoder = Decoder::default();
        let mut got = Vec::new();
        for read in cuts.windows(2) {
            decoder.push(&stream[read[0]..read[1]]);
            while let Some(msg) = decoder.next_message::<ToPolicy>().expect("valid frames") {
                got.push(msg);
            }
        }
        prop_assert_eq!(got, msgs);
    }

    /// Garbage never panics the decoder: it is refused, or waits for more bytes, or happens
    /// to be valid.
    #[test]
    fn garbage_is_refused_or_awaited_without_panic(bytes in vec(any::<u8>(), 0..64)) {
        let mut decoder = Decoder::default();
        decoder.push(&bytes);
        for _ in 0..bytes.len() + 1 {
            match decoder.next_message::<FromPolicy>() {
                Ok(Some(_)) => {}
                Ok(None) | Err(_) => break,
            }
        }
    }
}

/// The frame of X2 that the C# tests decode too (docs/research/evidence/m2-x2).
const GOLDEN_PING_300: [u8; 6] = [0x05, 0x1A, 0x03, 0x08, 0xAC, 0x02];

#[test]
fn the_golden_ping_frame_of_x2_is_a_ping_of_300() {
    assert_eq!(frame(ToPolicy::Ping { nonce: 300 }), GOLDEN_PING_300);
    assert_eq!(
        decode_all::<ToPolicy>(&GOLDEN_PING_300).unwrap(),
        [ToPolicy::Ping { nonce: 300 }]
    );
}

#[test]
fn a_frame_completes_on_its_last_byte() {
    let bytes = frame(FromPolicy::Hello(Hello {
        protocol_version: 1,
        host_name: "host".into(),
        min_version: 0,
    }));
    assert!(bytes.len() > 2, "a prefix and a body");
    let mut decoder = Decoder::default();
    for (i, byte) in bytes.iter().enumerate() {
        decoder.push(std::slice::from_ref(byte));
        let got = decoder.next_message::<FromPolicy>().unwrap();
        assert_eq!(got.is_some(), i + 1 == bytes.len(), "after {} bytes", i + 1);
    }
}

#[test]
fn the_encoder_refuses_a_message_over_its_cap() {
    let big = FromPolicy::Hello(Hello {
        protocol_version: 1,
        host_name: "x".repeat(100),
        min_version: 0,
    });
    assert!(matches!(
        Encoder::new(64).encode(big.clone()),
        Err(WireError::TooLarge { max: 64 })
    ));
    assert!(Encoder::new(MAX_FRAME).encode(big).is_ok());
}

#[test]
fn a_length_over_the_cap_is_refused_before_the_body_arrives() {
    let mut decoder = Decoder::new(300);
    decoder.push(&[0xAD, 0x02]); // 301
    assert!(matches!(
        decoder.next_message::<ToPolicy>(),
        Err(WireError::TooLarge { max: 300 })
    ));
}

#[test]
fn a_third_prefix_byte_that_continues_is_refused_at_once() {
    let mut decoder = Decoder::default();
    decoder.push(&[0x80, 0x80]);
    assert!(matches!(decoder.next_message::<ToPolicy>(), Ok(None)));
    decoder.push(&[0x80]);
    assert!(matches!(
        decoder.next_message::<ToPolicy>(),
        Err(WireError::TooLarge { max: MAX_FRAME })
    ));
}

#[test]
fn a_body_that_is_no_protobuf_message_is_malformed() {
    // A length-delimited field whose length runs past the body.
    assert!(matches!(
        decode_all::<ToPolicy>(&[0x02, 0x1A, 0x05]),
        Err(WireError::Malformed(_))
    ));
}

#[test]
fn an_empty_message_is_refused() {
    assert!(matches!(
        decode_all::<ToPolicy>(&[0x00]),
        Err(WireError::Missing("ToPolicy.msg"))
    ));
}

#[test]
fn an_answer_without_its_reply_is_refused() {
    // FromPolicy { answer: Answer { seq: 1 } }
    assert!(matches!(
        decode_all::<FromPolicy>(&[0x04, 0x12, 0x02, 0x08, 0x01]),
        Err(WireError::Missing("Answer.reply"))
    ));
}

/// A host that knows no flags (an older one) sends none: its bindings have no flags.
#[test]
fn a_binding_declared_without_flags_has_none() {
    // FromPolicy { commands: [SetBindings([BindingDecl { spec: "a", action: callback 1 }])] }
    let frame = [
        0x11, 0x22, 0x0F, 0x0A, 0x0D, 0x5A, 0x0B, 0x0A, 0x09, 0x0A, 0x01, 0x61, 0x12, 0x04, 0x12,
        0x02, 0x08, 0x01,
    ];
    assert_eq!(
        decode_all::<FromPolicy>(&frame).unwrap(),
        [FromPolicy::Commands(vec![Command::SetBindings(vec![
            BindingDecl {
                spec: "a".into(),
                action: BindingAction::Callback(CallbackId(1)),
                flags: BindingFlags::default(),
            }
        ])])]
    );
}

#[test]
fn an_unspecified_or_unknown_enum_value_is_refused() {
    // ToPolicy { event: Event { session: 0 } }, then the same with 7.
    for value in [0, 7] {
        assert!(matches!(
            decode_all::<ToPolicy>(&[0x04, 0x2A, 0x02, 0x48, value]),
            Err(WireError::BadEnum { field: "Event.session", value: v }) if v == i32::from(value)
        ));
    }
}

#[test]
fn a_frame_after_a_refused_message_still_decodes() {
    let mut bytes = vec![0x00];
    bytes.extend(frame(ToPolicy::Ping { nonce: 1 }));
    let mut decoder = Decoder::default();
    decoder.push(&bytes);
    assert!(decoder.next_message::<ToPolicy>().is_err());
    assert_eq!(
        decoder.next_message::<ToPolicy>().unwrap(),
        Some(ToPolicy::Ping { nonce: 1 })
    );
}

// --- Version 2. ---

/// Version 2 sends no pointer with the world; version 1's world still carries one.
#[test]
fn a_world_without_its_pointer_is_a_version_2_world() {
    use koke_policy::contract::{OwnerKind, Point, World};
    let world = |pointer| World {
        serial: 3,
        outputs: Vec::new(),
        windows: Vec::new(),
        stack: Vec::new(),
        window_focus: None,
        keyboard_owner_kind: OwnerKind::None,
        pointer,
        groups: Vec::new(),
    };
    for pointer in [None, Some(Point { x: 1.0, y: 2.0 })] {
        let msg = ToPolicy::FullState(world(pointer));
        assert_eq!(round_trip(&msg), msg);
    }
    // ToPolicy { full_state: World { serial: 3, keyboard_owner_kind: NONE } }
    assert_eq!(
        decode_all::<ToPolicy>(&[0x06, 0x22, 0x04, 0x08, 0x03, 0x30, 0x01]).unwrap(),
        [ToPolicy::FullState(world(None))]
    );
}

/// EFFECT_UNSPECIFIED is the one 0 the contract takes (m4-stage2-freeze 3); a value it does
/// not know refuses the whole message (decision 2).
#[test]
fn an_effect_of_0_is_not_specified_and_an_unknown_one_is_refused() {
    use koke_policy::contract::{AnimationSpec, Effect, PolicyWindowId};
    // FromPolicy { commands: [SetMinimized { id: {}, minimized: true, transition: { effect,
    // duration_ms: 5 } }] }, the effect written even when it is 0.
    let frame = |effect: u8| {
        vec![
            0x10, 0x22, 0x0E, 0x0A, 0x0C, 0x3A, 0x0A, 0x0A, 0x00, 0x10, 0x01, 0x1A, 0x04, 0x08,
            effect, 0x10, 0x05,
        ]
    };
    let fine = frame(0);
    assert_eq!(
        decode_all::<FromPolicy>(&fine).unwrap(),
        [FromPolicy::Commands(vec![Command::SetMinimized {
            id: PolicyWindowId {
                index: 0,
                generation: 0,
            },
            minimized: true,
            transition: Some(AnimationSpec {
                effect: Effect::Unspecified,
                duration_ms: 5,
                curve: None,
                params: None,
                user_effect: None,
            }),
        }])]
    );
    assert!(matches!(
        decode_all::<FromPolicy>(&frame(8)),
        Err(WireError::BadEnum {
            field: "AnimationSpec.effect",
            value: 8
        })
    ));
}

/// A version 1 activation names no source: it is a client's.
#[test]
fn an_activation_of_version_1_names_no_source() {
    use koke_policy::contract::{ActivationToken, PolicyWindowId, Request, RequestKind};
    // ToPolicy { request: Request { seq: 1, kind: activate { id: {}, token: { from_focused } } } }
    let bytes = [
        0x0C, 0x12, 0x0A, 0x08, 0x01, 0x2A, 0x06, 0x0A, 0x00, 0x12, 0x02, 0x08, 0x01,
    ];
    assert_eq!(
        decode_all::<ToPolicy>(&bytes).unwrap(),
        [ToPolicy::Request(Request {
            seq: 1,
            budget_ms: 0,
            kind: RequestKind::Activate {
                id: PolicyWindowId {
                    index: 0,
                    generation: 0,
                },
                token: Some(ActivationToken {
                    from_focused: true,
                    from_press: false,
                }),
                source: None,
                mode: None,
            },
        })]
    );
}

/// A world at the contract's caps: `n` windows whose titles and app ids are at their caps,
/// each with `tag` and, if `homes`, a home; 256 groups whose names are; 8 outputs.
fn world_at_the_caps(n: u32, tag: &str, homes: bool) -> koke_policy::contract::World {
    use koke_policy::check::{MAX_APP_ID, MAX_GROUPS, MAX_NAME, MAX_TITLE};
    use koke_policy::contract::{
        GridCell, GroupDecl, GroupId, HeadIdentity, Home, OutputInfo, OwnerKind, PolicyOutputId,
        PolicyWindowId, Rect, WindowInfo, WindowState, World,
    };
    let rect = Rect {
        x: -12345.5,
        y: 6789.25,
        width: 1920.0,
        height: 1080.0,
    };
    let head = HeadIdentity {
        make: "Dell Inc.".into(),
        model: "DELL U2723QE".into(),
        serial: "ABCD1234".into(),
        connector: "DP-12".into(),
    };
    let windows = (0..n)
        .map(|n| WindowInfo {
            id: PolicyWindowId {
                index: n + 100_000,
                generation: 70_000,
            },
            app_id: "a".repeat(MAX_APP_ID),
            title: "t".repeat(MAX_TITLE),
            rect,
            output: Some(PolicyOutputId(1_000_000)),
            state: WindowState::Maximized,
            minimized: true,
            hidden_by_policy: true,
            parent: Some(PolicyWindowId {
                index: 100_000,
                generation: 70_000,
            }),
            home: homes.then(|| Home {
                head: head.clone(),
                rect,
            }),
            tag: tag.into(),
            group: Some(GroupId(u32::MAX)),
            modal: false,
            toplevel_tag: String::new(),
            toplevel_description: String::new(),
        })
        .collect::<Vec<_>>();
    let groups = (0..MAX_GROUPS as u32)
        .map(|n| GroupDecl {
            id: GroupId(u32::MAX - n),
            name: "g".repeat(MAX_NAME),
            output: Some(head.clone()),
            cell: Some(GridCell {
                column: 63,
                row: 63,
            }),
        })
        .collect();
    let outputs = (0..8u32)
        .map(|n| OutputInfo {
            id: PolicyOutputId(1_000_000 + n),
            identity: head.clone(),
            rect,
            usable: rect,
            scale: 1.75,
            powered: true,
            active_group: Some(GroupId(u32::MAX)),
        })
        .collect();
    let stack = windows.iter().map(|w| w.id).collect();
    World {
        serial: u64::MAX,
        outputs,
        windows,
        stack,
        window_focus: Some(PolicyWindowId {
            index: 100_000,
            generation: 70_000,
        }),
        keyboard_owner_kind: OwnerKind::Window,
        pointer: None,
        groups,
    }
}

/// The whole world kokeWM may send fits a frame (m4-plan 3.29): 1000 windows whose titles
/// and app ids are at their caps, and 256 groups whose names are.
#[test]
fn the_largest_world_fits_a_frame() {
    let frame = Encoder::default()
        .encode(ToPolicy::FullState(world_at_the_caps(
            1000, "ws=63,63", false,
        )))
        .expect("the largest world fits a frame");
    assert!(frame.len() <= MAX_FRAME + 3, "{} bytes", frame.len());
}

/// The bound of the whole world (ADR-022's addendum of M4's stage 2, 6; J-757; ADR-035): with
/// every tag at `MAX_TAG` and every window away from its home, the world of 700 windows fits a
/// frame and that of 1000 does not (kokeWM then cuts the host, and FloatingPolicy decides).
/// With the clients' tags and descriptions (version 7) at their caps too, that of 550 does.
#[test]
fn a_world_of_the_longest_tags_fits_a_frame_up_to_700_windows() {
    use koke_policy::check::{MAX_TAG, MAX_TOPLEVEL_DESCRIPTION, MAX_TOPLEVEL_TAG};
    let tag = "t".repeat(MAX_TAG);
    let fits = |n: u32, toplevel_tag: usize, description: usize| {
        let mut world = world_at_the_caps(n, &tag, true);
        for window in &mut world.windows {
            window.modal = true;
            window.toplevel_tag = "t".repeat(toplevel_tag);
            window.toplevel_description = "d".repeat(description);
        }
        Encoder::default()
            .encode(ToPolicy::FullState(world))
            .is_ok()
    };
    assert!(fits(700, 0, 0));
    assert!(!fits(1000, 0, 0));
    assert!(fits(550, MAX_TOPLEVEL_TAG, MAX_TOPLEVEL_DESCRIPTION));
    assert!(!fits(700, MAX_TOPLEVEL_TAG, MAX_TOPLEVEL_DESCRIPTION));
}

// --- Version 3 (m6-stage3-freeze 1, 4's samples 11). ---

/// Protobuf bytes, written by hand: a varint.
fn varint(mut value: u64) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let byte = (value & 0x7F) as u8;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            return out;
        }
        out.push(byte | 0x80);
    }
}

/// A length-delimited field.
fn len(field: u64, body: &[u8]) -> Vec<u8> {
    let mut out = varint(field << 3 | 2);
    out.extend(varint(body.len() as u64));
    out.extend(body);
    out
}

/// A varint field.
fn int(field: u64, value: u64) -> Vec<u8> {
    let mut out = varint(field << 3);
    out.extend(varint(value));
    out
}

/// One frame of `FromPolicy { commands: [Command { ui_declare: UiDeclare { slot: {},
/// decoration, revision: 1 }] }`.
fn declaring(decoration: &[u8]) -> Vec<u8> {
    let declare = [len(1, &[]), len(2, decoration), int(4, 1)].concat();
    let body = len(4, &len(1, &len(100, &declare)));
    [varint(body.len() as u64), body].concat()
}

/// A decoration whose root (id 1) holds a client area (id 2) and `node`.
fn decoration_with(node: &[u8]) -> Vec<u8> {
    let client = [len(1, &int(1, 2)), len(5, &len(4, &[]))].concat();
    let root = [len(1, &int(1, 1)), len(4, &client), len(4, node)].concat();
    len(3, &root)
}

#[test]
fn a_decoration_without_its_root_is_refused() {
    assert!(matches!(
        decode_all::<FromPolicy>(&declaring(&[])),
        Err(WireError::Missing("UiDecoration.root"))
    ));
}

/// An enum of version 3 that holds UNSPECIFIED or a value kokeWM does not know refuses the
/// whole message (sample 11).
#[test]
fn an_unknown_icon_or_an_unspecified_atom_or_blend_is_refused() {
    let icon = |value| [len(1, &int(1, 3)), len(5, &int(5, value))].concat();
    assert!(matches!(
        decode_all::<FromPolicy>(&declaring(&decoration_with(&icon(9)))),
        Err(WireError::BadEnum {
            field: "UiContent.icon",
            value: 9
        })
    ));
    assert_eq!(
        decode_all::<FromPolicy>(&declaring(&decoration_with(&icon(1))))
            .expect("a known icon")
            .len(),
        1
    );
    // UiDecoration.space: UiStateSpace { atoms: [UiAtom { state: 0 }] }, the 0 written.
    let mut unspecified_atom = decoration_with(&len(1, &int(1, 3)));
    unspecified_atom.extend(len(4, &len(1, &int(1, 0))));
    assert!(matches!(
        decode_all::<FromPolicy>(&declaring(&unspecified_atom)),
        Err(WireError::BadEnum {
            field: "UiAtom.state",
            value: 0
        })
    ));
    // A node whose style's blend is 0, written.
    let blended = [len(1, &int(1, 3)), len(6, &int(47, 0))].concat();
    assert!(matches!(
        decode_all::<FromPolicy>(&declaring(&decoration_with(&blended))),
        Err(WireError::BadEnum {
            field: "UiStyle.blend",
            value: 0
        })
    ));
}

/// A node without content is a box, a text without its kind the empty text (m6-plan 4.3a's
/// defaults).
#[test]
fn a_node_without_content_is_a_box_and_a_text_without_kind_is_empty() {
    use koke_policy::contract::ui::{UiContent, UiNodeId, UiSlotKind, UiText};
    let empty_text = [len(1, &int(1, 3)), len(5, &len(2, &[]))].concat();
    let [FromPolicy::Commands(commands)] =
        &decode_all::<FromPolicy>(&declaring(&decoration_with(&empty_text)))
            .expect("a declaration")[..]
    else {
        panic!("one batch");
    };
    let [Command::UiDeclare(declare)] = &commands[..] else {
        panic!("one declaration");
    };
    let Some(UiSlotKind::Decoration(decoration)) = &declare.kind else {
        panic!("a decoration");
    };
    assert_eq!(decoration.root.id, UiNodeId(1));
    assert_eq!(decoration.root.content, UiContent::Box);
    assert_eq!(decoration.root.children[0].content, UiContent::ClientArea);
    assert_eq!(
        decoration.root.children[1].content,
        UiContent::Text(UiText::Literal(String::new()))
    );
    assert_eq!(declare.revision, 1);
    assert!(decoration.insets.is_none() && decoration.space.is_none());
}

/// One frame of `FromPolicy { commands: [Command { <field>: <body> }] }`.
fn commanding(field: u64, body: &[u8]) -> Vec<u8> {
    let frame = len(4, &len(1, &len(field, body)));
    [varint(frame.len() as u64), frame].concat()
}

/// A simulation's program that reads a `SimulationSymbol` of `value`, and the rule's choice
/// left out, refuse the whole message as other enums and oneofs do (m7-stage4-freeze 1.3).
#[test]
fn a_simulation_of_an_unknown_symbol_or_a_rule_of_no_choice_is_refused() {
    let reading = |value| {
        let program = len(2, &int(6, value));
        let body = len(4, &program);
        commanding(21, &[len(1, &int(1, 1)), len(2, &body)].concat())
    };
    assert!(matches!(
        decode_all::<FromPolicy>(&reading(13)),
        Err(WireError::BadEnum {
            field: "IrSymbol.simulation",
            value: 13
        })
    ));
    assert!(matches!(
        decode_all::<FromPolicy>(&reading(0)),
        Err(WireError::BadEnum {
            field: "IrSymbol.simulation",
            value: 0
        })
    ));
    let read = decode_all::<FromPolicy>(&reading(12)).expect("a known symbol");
    let [FromPolicy::Commands(commands)] = read.as_slice() else {
        panic!("one batch: {read:?}");
    };
    let [Command::DeclareSimulation(declare)] = commands.as_slice() else {
        panic!("one declaration: {commands:?}");
    };
    let init = declare.body.as_ref().and_then(|b| b.init.as_ref());
    assert_eq!(
        init.map(|p| p.inputs.clone()),
        Some(vec![IrSymbol::Simulation(SimulationSymbol::Scale)])
    );
    let no_choice = commanding(22, &len(1, &[]));
    assert!(matches!(
        decode_all::<FromPolicy>(&no_choice),
        Err(WireError::Missing("SimulationRule.kind"))
    ));
    let none = commanding(22, &len(1, &len(4, &[])));
    let read = decode_all::<FromPolicy>(&none).expect("a rule of no wobble");
    assert_eq!(
        read,
        [FromPolicy::Commands(vec![Command::SetSimulationRules(
            vec![SimulationRule {
                window_match: None,
                choice: SimulationChoice::None,
                enabled_by_config: None,
            }]
        )])]
    );
}

/// A frame program that reads an `OverviewSymbol` of `value`, an answer left without its mode
/// or its kind, and a mode without its id refuse the whole message as other enums and oneofs
/// do; a mode whose body lacks its parts is read, for the shape check to refuse
/// (m7-stage4-freeze 1.4).
#[test]
fn an_overview_of_an_unknown_symbol_or_an_answer_of_no_mode_is_refused() {
    let reading = |value| {
        let program = len(2, &int(7, value));
        let body = len(11, &program);
        commanding(23, &[len(1, &int(1, 1)), len(2, &body)].concat())
    };
    // The body's enums are 0 here: the source's is read first.
    assert!(matches!(
        decode_all::<FromPolicy>(&reading(3)),
        Err(WireError::BadEnum {
            field: "OverviewBody.source",
            value: 0
        })
    ));
    let mode = |value| {
        let program = len(2, &int(7, value));
        let body = [
            int(2, 1),
            int(3, 1),
            int(7, 1),
            int(8, 2),
            len(11, &program),
        ]
        .concat();
        commanding(23, &[len(1, &int(1, 1)), len(2, &body), int(5, 9)].concat())
    };
    for bad in [0, 17] {
        assert!(matches!(
            decode_all::<FromPolicy>(&mode(bad)),
            Err(WireError::BadEnum {
                field: "IrSymbol.overview",
                value
            }) if i64::from(value) == bad as i64
        ));
    }
    let read = decode_all::<FromPolicy>(&mode(16)).expect("a known symbol");
    let [FromPolicy::Commands(commands)] = read.as_slice() else {
        panic!("one batch: {read:?}");
    };
    let [Command::DeclareOverview(declare)] = commands.as_slice() else {
        panic!("one declaration: {commands:?}");
    };
    assert_eq!(declare.revision, 9);
    let body = declare.body.as_ref().expect("a body");
    assert_eq!(
        body.frame.as_ref().map(|p| p.inputs.clone()),
        Some(vec![IrSymbol::Overview(OverviewSymbol::Columns)])
    );
    assert_eq!(
        (body.entry.as_ref(), body.open_animation.as_ref()),
        (None, None)
    );
    assert!(matches!(
        decode_all::<FromPolicy>(&commanding(23, &[])),
        Err(WireError::Missing("DeclareOverview.id"))
    ));
    assert!(matches!(
        decode_all::<FromPolicy>(&commanding(24, &len(2, &[]))),
        Err(WireError::Missing("OverviewCommand.mode"))
    ));
    assert!(matches!(
        decode_all::<FromPolicy>(&commanding(24, &len(1, &int(1, 1)))),
        Err(WireError::Missing("OverviewCommand.kind"))
    ));
}

// --- Version 5's chase and spin back of a binding (m8-stage5-freeze 1.1, judgment-log 132.2). ---

/// A 32-bit field.
fn fixed32(field: u64, value: f32) -> Vec<u8> {
    let mut out = varint(field << 3 | 5);
    out.extend(value.to_le_bytes());
    out
}

/// Whether `bytes` hold `part` somewhere.
fn holds(bytes: &[u8], part: &[u8]) -> bool {
    bytes.windows(part.len()).any(|w| w == part)
}

/// A binding's chase (6), spin back (7) and milliseconds per degree (8) go over the wire by
/// their numbers and come back as sent; a binding without them is written as before version 5
/// (fields 1 to 5 alone, none of 6 to 8).
#[test]
fn a_binding_s_chase_and_spin_back_go_over_the_wire() {
    use koke_policy::contract::ui::{
        UiAnimation, UiBindTarget, UiInputComponent, UiInteraction, UiSlotKind,
    };
    // ROTATION (6) by the PRESS's (2) ANGLE (7); a chase timed over 120 ms, a spin back over
    // 200 ms, 0.5 ms a degree.
    let plain = [int(1, 6), int(2, 2), int(3, 7)].concat();
    let turning = [
        plain.clone(),
        len(6, &len(3, &int(2, 120))),
        len(7, &int(2, 200)),
        fixed32(8, 0.5),
    ]
    .concat();
    let node = [len(1, &int(1, 3)), len(17, &turning)].concat();
    let [FromPolicy::Commands(commands)] =
        &decode_all::<FromPolicy>(&declaring(&decoration_with(&node))).expect("a declaration")[..]
    else {
        panic!("one batch");
    };
    let [Command::UiDeclare(declare)] = &commands[..] else {
        panic!("one declaration");
    };
    let Some(UiSlotKind::Decoration(decoration)) = &declare.kind else {
        panic!("a decoration");
    };
    let binding = &decoration.root.children[1].bindings[0];
    assert_eq!(
        (binding.target, binding.source, binding.component),
        (
            UiBindTarget::Rotation,
            UiInteraction::Press,
            UiInputComponent::Angle
        )
    );
    let Some(UiAnimation::Timed(chase)) = &binding.chase else {
        panic!("a timed chase: {binding:?}");
    };
    assert_eq!(chase.duration_ms, 120);
    assert_eq!(binding.spin_back.as_ref().map(|s| s.duration_ms), Some(200));
    assert_eq!(binding.spin_back_ms_per_degree, 0.5);

    let sent = FromPolicy::Commands(commands.clone());
    assert_eq!(round_trip(&sent), sent);
    assert!(holds(&frame(sent), &len(17, &turning)));

    let mut without = commands.clone();
    let Command::UiDeclare(declare) = &mut without[0] else {
        unreachable!()
    };
    let Some(UiSlotKind::Decoration(decoration)) = &mut declare.kind else {
        unreachable!()
    };
    let binding = &mut decoration.root.children[1].bindings[0];
    (
        binding.chase,
        binding.spin_back,
        binding.spin_back_ms_per_degree,
    ) = (None, None, 0.0);
    assert!(holds(
        &frame(FromPolicy::Commands(without)),
        &len(17, &plain)
    ));
}

// --- Version 5's captured state (m8-stage5-freeze 1.3, judgment-log 144.4). ---

/// The captured state (`UiStateAtom` 14) goes over the wire by its number in a space and in
/// rebuild inputs, and comes back as sent; 16 is still no atom. The wire takes both: after the
/// decode, a session of version 4 refuses such a declaration by its version (`NotInVersion`:
/// `the_captured_state_makes_a_declaration_of_version_5`) and the UI check refuses it among
/// the rebuild atoms (`CapturedRebuilt`: `the_captured_state_is_never_a_rebuild_input`).
#[test]
fn the_captured_state_goes_over_the_wire_by_its_number() {
    use koke_policy::contract::ui::{UiAtom, UiSlotKind, UiStateAtom};
    let captured = |value| len(1, &int(1, value));
    let decoration = |value| {
        [
            decoration_with(&len(1, &int(1, 3))),
            len(4, &captured(value)),
            len(7, &captured(value)),
        ]
        .concat()
    };
    let [FromPolicy::Commands(commands)] =
        &decode_all::<FromPolicy>(&declaring(&decoration(14))).expect("a declaration")[..]
    else {
        panic!("one batch");
    };
    let [Command::UiDeclare(declare)] = &commands[..] else {
        panic!("one declaration");
    };
    let Some(UiSlotKind::Decoration(d)) = &declare.kind else {
        panic!("a decoration");
    };
    let atoms = [UiAtom::State(UiStateAtom::Captured)];
    assert_eq!(d.space.as_ref().map(|s| &s.atoms[..]), Some(&atoms[..]));
    assert_eq!(
        d.rebuild_on.as_ref().map(|r| &r.atoms[..]),
        Some(&atoms[..])
    );
    let sent = FromPolicy::Commands(commands.clone());
    assert_eq!(round_trip(&sent), sent);
    assert!(holds(&frame(sent), &len(4, &captured(14))));
    assert!(matches!(
        decode_all::<FromPolicy>(&declaring(&decoration(16))),
        Err(WireError::BadEnum {
            field: "UiAtom.state",
            value: 16
        })
    ));
}

#[test]
fn the_window_app_icon_and_has_icon_have_their_stage_5_wire_tags() {
    use koke_policy::contract::ui::{UiAtom, UiContent, UiSlotKind, UiStateAtom};

    let content = len(5, &len(6, &[]));
    let node = [len(1, &int(1, 3)), content.clone()].concat();
    let atom = len(1, &int(1, 15));
    for atom_field in [4, 7] {
        let atom_bytes = len(atom_field, &atom);
        let decoration = [decoration_with(&node), atom_bytes.clone()].concat();
        let [FromPolicy::Commands(commands)] =
            &decode_all::<FromPolicy>(&declaring(&decoration)).unwrap()[..]
        else {
            panic!("one batch");
        };
        let [Command::UiDeclare(declare)] = &commands[..] else {
            panic!("one declaration");
        };
        let Some(UiSlotKind::Decoration(d)) = &declare.kind else {
            panic!("a decoration");
        };
        assert_eq!(d.root.children[1].content, UiContent::WindowAppIcon);
        let atoms = d
            .space
            .iter()
            .flat_map(|s| &s.atoms)
            .chain(d.rebuild_on.iter().flat_map(|r| &r.atoms));
        assert!(atoms.eq([&UiAtom::State(UiStateAtom::HasIcon)]));
        assert_eq!(d.space.is_some(), atom_field == 4);
        assert_eq!(d.rebuild_on.is_some(), atom_field == 7);

        let sent = FromPolicy::Commands(commands.clone());
        assert_eq!(round_trip(&sent), sent);
        let encoded = frame(sent);
        assert!(holds(&encoded, &content));
        assert!(holds(&encoded, &atom_bytes));
    }
}

// --- Version 5's hover notice (m8-stage5-freeze 1.1, 1.2, judgment-log 147). ---

/// The window under the pointer survives the wire with each cause, with a window and without,
/// at `Event`'s 16.
#[test]
fn a_pointer_hover_round_trips_with_each_cause_with_and_without_a_window() {
    use koke_policy::contract::{Event, HoverCause, Point, PolicyWindowId};

    let hover = |window, cause, pointer| {
        ToPolicy::Event(Event::PointerHover {
            window,
            cause,
            pointer,
        })
    };
    let window = |index, generation| Some(PolicyWindowId { index, generation });
    for msg in [
        hover(window(3, 1), HoverCause::Motion, Point { x: 10.5, y: 20.0 }),
        hover(None, HoverCause::Scene, Point { x: -4.0, y: 1e3 }),
        hover(
            window(7, 2),
            HoverCause::MotionUnfocused,
            Point { x: 0.0, y: 0.25 },
        ),
    ] {
        assert_eq!(round_trip(&msg), msg);
    }
    // ToPolicy { event: Event { pointer_hover: PointerHover { cause: SCENE, pointer: {} } } }.
    assert_eq!(
        frame(hover(None, HoverCause::Scene, Point { x: 0.0, y: 0.0 })),
        [0x09, 0x2A, 0x07, 0x82, 0x01, 0x04, 0x10, 0x02, 0x1A, 0x00]
    );
}

#[test]
fn a_pointer_hover_of_an_unspecified_or_unknown_cause_is_refused() {
    // ToPolicy { event: Event { pointer_hover: { cause: 0, then 9, pointer: {} } } }.
    for value in [0, 9] {
        let decoded =
            decode_all::<ToPolicy>(&[0x09, 0x2A, 0x07, 0x82, 0x01, 0x04, 0x10, value, 0x1A, 0x00]);
        assert!(
            matches!(
                decoded,
                Err(WireError::BadEnum { field: "PointerHover.cause", value: v })
                    if v == i32::from(value)
            ),
            "{decoded:?}"
        );
    }
}

#[test]
fn a_pointer_hover_without_its_pointer_is_refused() {
    // ToPolicy { event: Event { pointer_hover: { cause: MOTION } } }.
    let decoded = decode_all::<ToPolicy>(&[0x07, 0x2A, 0x05, 0x82, 0x01, 0x02, 0x10, 0x01]);
    assert!(
        matches!(decoded, Err(WireError::Missing("PointerHover.pointer"))),
        "{decoded:?}"
    );
}

// --- Version 5's press of an activation token (m8-stage5-freeze 1.1, judgment-log 148). ---

/// Whether a token was made with a click goes over the wire at `ActivationToken`'s 2 and comes
/// back as sent; a token without field 2 (made without a click, or by an older kokeWM) reads
/// false.
#[test]
fn a_token_says_whether_it_was_made_with_a_click() {
    use koke_policy::contract::{ActivationToken, PolicyWindowId, Request, RequestKind};

    let activate = |from_focused, from_press| {
        ToPolicy::Request(Request {
            seq: 1,
            budget_ms: 0,
            kind: RequestKind::Activate {
                id: PolicyWindowId {
                    index: 0,
                    generation: 0,
                },
                token: Some(ActivationToken {
                    from_focused,
                    from_press,
                }),
                source: None,
                mode: None,
            },
        })
    };
    // ToPolicy { request: Request { seq: 1, kind: activate { id: {}, token: { from_press } } } }
    let clicked = [
        0x0C, 0x12, 0x0A, 0x08, 0x01, 0x2A, 0x06, 0x0A, 0x00, 0x12, 0x02, 0x10, 0x01,
    ];
    assert_eq!(
        decode_all::<ToPolicy>(&clicked).unwrap(),
        [activate(false, true)]
    );
    assert_eq!(frame(activate(false, true)), clicked);
    assert_eq!(round_trip(&activate(true, true)), activate(true, true));
    // The same with { from_focused } alone: no field 2.
    let focused = [
        0x0C, 0x12, 0x0A, 0x08, 0x01, 0x2A, 0x06, 0x0A, 0x00, 0x12, 0x02, 0x08, 0x01,
    ];
    assert_eq!(
        decode_all::<ToPolicy>(&focused).unwrap(),
        [activate(true, false)]
    );
}

#[test]
fn the_stage_six_warp_matches_the_sdk_frame() {
    let bytes = include_bytes!("../../../proto/kokewm/policy/v1/testdata/tier6/warp-cursor.frames");
    let msg = FromPolicy::Commands(vec![Command::WarpCursor(koke_policy::contract::Point {
        x: -123.25,
        y: 45.5,
    })]);
    assert_eq!(
        decode_all::<FromPolicy>(bytes).unwrap(),
        std::slice::from_ref(&msg)
    );
    assert_eq!(frame(msg), bytes);
}

#[test]
fn the_stage_six_tiled_edges_match_the_sdk_frame() {
    let bytes = include_bytes!("../../../proto/kokewm/policy/v1/testdata/tier6/set-tiled.frames");
    let id = koke_policy::contract::PolicyWindowId {
        index: 3,
        generation: 1,
    };
    let msg = FromPolicy::Commands(vec![
        Command::SetTiled {
            id,
            edges: koke_policy::contract::TiledEdges {
                top: true,
                bottom: true,
                left: true,
                right: false,
            },
        },
        Command::SetTiled {
            id,
            edges: koke_policy::contract::TiledEdges::NONE,
        },
    ]);
    assert_eq!(
        decode_all::<FromPolicy>(bytes).unwrap(),
        std::slice::from_ref(&msg)
    );
    assert_eq!(frame(msg), bytes);
}
