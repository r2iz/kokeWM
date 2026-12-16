// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m8-plan 3.1's copy row, m8-stage5-freeze 3; J-8405, J-8452): the UI's copy of a
//! decoration with text shadows, their animation and a hover's mix, read as M8 reads it and
//! as a build of the third stage does: the frozen stage-3 descriptor
//! (`proto/kokewm/policy/v1/frozen/tier3.binpb`) skips the fields it does not have and
//! refuses an enum's value it does not have, as prost's generated code of that stage does.

use std::collections::BTreeMap;
use std::path::Path;

use koke_policy::contract::ui::{
    UiAnimation, UiBindTarget, UiBinding, UiInputComponent, UiInteraction, UiProperty,
    UiPropertyAnimation, UiSpring, UiTextShadow,
};
use koke_policy::contract::{Command, FromPolicy, UiSlotId};
use koke_policy::wire::{Decoder, MAX_FRAME};
use prost::Message as _;
use prost_types::field_descriptor_proto::Type;
use prost_types::{DescriptorProto, FileDescriptorSet};

use super::super::format::HEADER;
use super::{
    Source, captured_bar, captured_bar_fixed_false, declare, file_of, open, slots, state_dir,
};
use crate::app::ui::convert;
use crate::app::ui::test_support::bar;

/// A frozen stage's messages and enums by their full names (`.kokewm.policy.v1.X`).
struct Stage {
    messages: BTreeMap<String, DescriptorProto>,
    enums: BTreeMap<String, Vec<i32>>,
}

impl Stage {
    fn frozen(name: &str) -> Self {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../proto/kokewm/policy/v1/frozen")
            .join(format!("{name}.binpb"));
        let set = FileDescriptorSet::decode(&*std::fs::read(&path).expect("the frozen stage"))
            .expect("a descriptor set");
        let mut stage = Self {
            messages: BTreeMap::new(),
            enums: BTreeMap::new(),
        };
        for file in &set.file {
            let scope = format!(".{}", file.package());
            for message in &file.message_type {
                stage.message(&scope, message);
            }
            for e in &file.enum_type {
                stage.enums.insert(
                    format!("{scope}.{}", e.name()),
                    e.value.iter().map(|v| v.number()).collect(),
                );
            }
        }
        stage
    }

    fn message(&mut self, scope: &str, message: &DescriptorProto) {
        let name = format!("{scope}.{}", message.name());
        for nested in &message.nested_type {
            self.message(&name, nested);
        }
        for e in &message.enum_type {
            self.enums.insert(
                format!("{name}.{}", e.name()),
                e.value.iter().map(|v| v.number()).collect(),
            );
        }
        self.messages.insert(name, message.clone());
    }

    /// `bytes` of `message` as a reader of this stage keeps them: the fields it does not know
    /// skipped; `Err` names an enum's value it does not know (its reader refuses the frame).
    fn read(&self, message: &str, mut bytes: &[u8]) -> Result<Vec<u8>, String> {
        let shape = &self.messages[message];
        let mut kept = Vec::new();
        while !bytes.is_empty() {
            let start = bytes;
            let key = prost::encoding::decode_varint(&mut bytes).map_err(|e| e.to_string())?;
            let (number, wire) = ((key >> 3) as i32, key & 7);
            let value = match wire {
                0 => prost::encoding::decode_varint(&mut bytes)
                    .map(|v| (Some(v), &[][..]))
                    .map_err(|e| e.to_string())?,
                1 => take(&mut bytes, 8).map(|b| (None, b))?,
                2 => {
                    let len =
                        prost::encoding::decode_varint(&mut bytes).map_err(|e| e.to_string())?;
                    take(&mut bytes, len as usize).map(|b| (None, b))?
                }
                5 => take(&mut bytes, 4).map(|b| (None, b))?,
                other => return Err(format!("wire type {other}")),
            };
            let whole = &start[..start.len() - bytes.len()];
            let Some(field) = shape.field.iter().find(|f| f.number() == number) else {
                continue;
            };
            match (field.r#type(), value) {
                (Type::Message, (None, body)) => {
                    let inner = self.read(field.type_name(), body)?;
                    prost::encoding::encode_key(
                        number as u32,
                        prost::encoding::WireType::LengthDelimited,
                        &mut kept,
                    );
                    prost::encoding::encode_varint(inner.len() as u64, &mut kept);
                    kept.extend(inner);
                }
                (Type::Enum, (Some(v), _)) => {
                    let known = &self.enums[field.type_name()];
                    if !known.contains(&(v as i32)) {
                        return Err(format!("{}.{} = {v}", message, field.name()));
                    }
                    kept.extend_from_slice(whole);
                }
                (Type::Enum, (None, mut packed)) => {
                    while !packed.is_empty() {
                        let v = prost::encoding::decode_varint(&mut packed)
                            .map_err(|e| e.to_string())?;
                        if !self.enums[field.type_name()].contains(&(v as i32)) {
                            return Err(format!("{}.{} = {v}", message, field.name()));
                        }
                    }
                    kept.extend_from_slice(whole);
                }
                _ => kept.extend_from_slice(whole),
            }
        }
        Ok(kept)
    }
}

fn take<'a>(bytes: &mut &'a [u8], len: usize) -> Result<&'a [u8], String> {
    if bytes.len() < len {
        return Err("cut short".into());
    }
    let (head, rest) = bytes.split_at(len);
    *bytes = rest;
    Ok(head)
}

/// The now stage's frames of the copy at `file`.
fn now_frames(file: &[u8]) -> &[u8] {
    let body = &file[HEADER..];
    assert_eq!(body[0], 1, "the now stage first");
    let len = u64::from_le_bytes(body[1..9].try_into().expect("8 bytes")) as usize;
    &body[9..9 + len]
}

/// The `UiDeclare`s of `frames` (a stage's) as a reader of `stage` reads them.
fn declares_as(
    stage: &Stage,
    mut frames: &[u8],
) -> Result<Vec<koke_policy::contract::UiDeclare>, String> {
    let mut declares = Vec::new();
    while !frames.is_empty() {
        let len = prost::encoding::decode_varint(&mut frames).map_err(|e| e.to_string())?;
        let body = take(&mut frames, len as usize)?;
        let kept = stage.read(".kokewm.policy.v1.FromPolicy", body)?;
        let mut framed = Vec::new();
        prost::encoding::encode_varint(kept.len() as u64, &mut framed);
        framed.extend(kept);
        let mut decoder = Decoder::new(MAX_FRAME);
        decoder.push(&framed);
        if let Some(FromPolicy::Commands(commands)) = decoder
            .next_message::<FromPolicy>()
            .map_err(|e| e.to_string())?
        {
            for command in commands {
                if let Command::UiDeclare(declare) = command {
                    declares.push(*declare);
                }
            }
        }
    }
    Ok(declares)
}

/// m8-plan 3.1 (J-8452): a decoration whose title has a text shadow, its color sprung
/// (`TEXT_SHADOWS`) and mixed on hover (`TEXT_SHADOW_MIX`), is written as it is now, its text
/// shadows' animation and mix taken out (not held at the stage before): M8 reads it back with
/// its text shadows; a reader of the third stage (M6's and M7's builds) reads the same tree
/// without them (it skips the field), and finds no enum's value it refuses.
#[test]
fn a_copy_with_text_shadows_reads_as_the_same_tree_without_them_at_the_third_stage() {
    let mut shadowed = bar(20);
    let title = &mut shadowed.root.children[0];
    if let Some(style) = title.style.as_mut() {
        style.text_shadows = Some(vec![UiTextShadow {
            color: 0x0000_0066,
            radius: 3.0,
            offset_x: 0.0,
            offset_y: 1.0,
            spread: 0.0,
            blend: None,
        }]);
    }
    title.animations = vec![UiPropertyAnimation {
        property: UiProperty::TextShadows,
        animation: UiAnimation::Spring(UiSpring {
            response: 0.3,
            damping_fraction: 1.0,
        }),
    }];
    title.bindings = vec![UiBinding {
        target: UiBindTarget::TextShadowMix,
        source: UiInteraction::Pointer,
        component: UiInputComponent::X,
        stages: Vec::new(),
        mix_to: 0xffff_ffff,
        chase: None,
        spin_back: None,
        spin_back_ms_per_degree: 0.0,
    }];
    let mut written = shadowed.clone();
    written.root.children[0].animations.clear();
    written.root.children[0].bindings.clear();
    let mut without = written.clone();
    if let Some(style) = without.root.children[0].style.as_mut() {
        style.text_shadows = None;
    }

    let state = state_dir();
    let mut copy = open(state.path());
    let mut source = Source::default();
    source.batch(&[declare(1, 1, Some(bar(24)))]);
    copy.write(&source);
    source.batch(&[declare(1, 2, Some(shadowed))]);
    copy.write(&source);
    drop(copy);

    let file = std::fs::read(file_of(state.path())).expect("the copy");
    let third = Stage::frozen("tier3");
    let read = declares_as(&third, now_frames(&file)).expect("no value it refuses");
    let [declare] = &read[..] else {
        panic!("one slot: {read:?}");
    };
    let Some(koke_policy::contract::ui::UiSlotKind::Decoration(decoration)) = &declare.kind else {
        panic!("a decoration: {declare:?}");
    };
    assert_eq!((declare.slot, declare.revision), (UiSlotId(1), 2));
    assert_eq!(*decoration, without, "the third stage's reading");
    assert_eq!(
        convert::tree(decoration).expect("a tree"),
        convert::tree(&without).expect("a tree")
    );
    assert_ne!(
        convert::tree(&written).expect("a tree"),
        convert::tree(&without).expect("a tree"),
        "M8 draws its text shadows"
    );

    let again = open(state.path());
    let now = &again
        .restored
        .now
        .as_ref()
        .expect("the now stage")
        .declarations;
    assert_eq!(slots(now), [(UiSlotId(1), 2, written)], "M8's reading");
}

/// Judgment-log 144.4 (verify-feasibility A-3 (b)): a decoration whose space holds the captured
/// state (the contract's 14, which the third stage has not) is written with it fixed false, so a
/// reader of the third stage (M6's and M7's builds) finds no enum's value it refuses and reads
/// the same tree as M8, without the atom.
#[test]
fn a_copy_of_a_captured_decoration_reads_at_the_third_stage() {
    let state = state_dir();
    let mut copy = open(state.path());
    let mut source = Source::default();
    source.batch(&[declare(1, 3, Some(captured_bar()))]);
    copy.write(&source);
    drop(copy);

    let file = std::fs::read(file_of(state.path())).expect("the copy");
    let third = Stage::frozen("tier3");
    let read = declares_as(&third, now_frames(&file)).expect("no value it refuses");
    let [declare] = &read[..] else {
        panic!("one slot: {read:?}");
    };
    let Some(koke_policy::contract::ui::UiSlotKind::Decoration(decoration)) = &declare.kind else {
        panic!("a decoration: {declare:?}");
    };
    assert_eq!((declare.slot, declare.revision), (UiSlotId(1), 3));
    assert_eq!(
        *decoration,
        captured_bar_fixed_false(),
        "the third stage's reading"
    );

    let again = open(state.path());
    let now = &again
        .restored
        .now
        .as_ref()
        .expect("the now stage")
        .declarations;
    assert_eq!(
        slots(now),
        [(UiSlotId(1), 3, captured_bar_fixed_false())],
        "M8's reading"
    );
}
