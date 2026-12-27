// SPDX-License-Identifier: GPL-3.0-or-later
//! What kokeWM refused of the policy's declarations, as messages that fit a frame however much
//! it is: a batch of small declarations is told in more bytes than it came in.
//!
//! | Message | Told |
//! |---|---|
//! | `DeclarationsRefused` | in as many messages, in order, as frames need; kokeWM's words for as many as go into [`WORDS`] bytes |
//! | `BindingsRefused` | in one message, since it tells which bindings hold (all but these); past a frame, kokeWM's words for as many as go into it |
//!
//! Without kokeWM's words a refusal takes some 10 bytes and what it names, and the smallest
//! declaration takes 4: what one frame of the policy's brings is told in at most 3 MiB, which may
//! wait for a host that is slow to read.

use prost::Message;

use super::pb;
use super::pb::event::Kind;
use super::pb::to_policy::Msg;

/// The bytes of kokeWM's words (`RefusedDeclaration.detail`) told at once: more than anyone
/// reads of a log, and little of what may wait for the policy to read it.
const WORDS: usize = 256 * 1024;

/// The most that goes around a list: a tag and a length for the event, and for its kind.
const AROUND: usize = 16;

/// `msg` as messages of at most `max` bytes each where it tells of refusals, else as it is.
pub(super) fn fitted(msg: pb::ToPolicy, max: usize) -> Vec<pb::ToPolicy> {
    let room = max.saturating_sub(AROUND);
    match msg.msg {
        Some(Msg::Event(pb::Event {
            kind: Some(Kind::DeclarationsRefused(mut refused)),
        })) => {
            keep_words(
                refused.declarations.iter_mut().map(|r| &mut r.detail),
                WORDS,
            );
            (split(refused.declarations, room).into_iter())
                .map(|declarations| {
                    event(Kind::DeclarationsRefused(pb::DeclarationsRefused {
                        declarations,
                    }))
                })
                .collect()
        }
        Some(Msg::Event(pb::Event {
            kind: Some(Kind::BindingsRefused(mut refused)),
        })) => {
            let whole: usize = refused.bindings.iter().map(in_list).sum();
            if whole > room {
                let words: usize = refused.bindings.iter().map(|r| words(&r.detail)).sum();
                let left = room.saturating_sub(whole - words);
                keep_words(refused.bindings.iter_mut().map(|r| &mut r.detail), left);
            }
            vec![event(Kind::BindingsRefused(refused))]
        }
        msg => vec![pb::ToPolicy { msg }],
    }
}

fn event(kind: Kind) -> pb::ToPolicy {
    pb::ToPolicy {
        msg: Some(Msg::Event(pb::Event { kind: Some(kind) })),
    }
}

/// Leaves out those of `details` that do not go into `room` bytes with the ones before them.
fn keep_words<'a>(details: impl Iterator<Item = &'a mut String>, mut room: usize) {
    for detail in details {
        match room.checked_sub(words(detail)) {
            Some(left) => room = left,
            None => detail.clear(),
        }
    }
}

/// The bytes `detail` takes in its refusal.
fn words(detail: &str) -> usize {
    if detail.is_empty() {
        return 0;
    }
    1 + prost::length_delimiter_len(detail.len()) + detail.len()
}

/// The bytes `item` takes in its list.
fn in_list(item: &impl Message) -> usize {
    let length = item.encoded_len();
    1 + prost::length_delimiter_len(length) + length
}

/// `list` in order as lists of at most `room` bytes each (one at the least, and an item in each
/// but an empty `list`'s).
fn split<M: Message>(list: Vec<M>, room: usize) -> Vec<Vec<M>> {
    let mut lists = vec![Vec::new()];
    let mut taken = 0;
    for item in list {
        let length = in_list(&item);
        if taken > 0 && taken + length > room {
            lists.push(Vec::new());
            taken = 0;
        }
        taken += length;
        lists.last_mut().expect("the first").push(item);
    }
    lists
}

#[cfg(test)]
mod tests {
    use super::*;

    fn declaration(index: u32, detail: &str) -> pb::RefusedDeclaration {
        pb::RefusedDeclaration {
            kind: pb::DeclarationKind::Ui.into(),
            index,
            detail: detail.into(),
            ..pb::RefusedDeclaration::default()
        }
    }

    fn declarations(refused: Vec<pb::RefusedDeclaration>) -> pb::ToPolicy {
        event(Kind::DeclarationsRefused(pb::DeclarationsRefused {
            declarations: refused,
        }))
    }

    fn bindings(refused: Vec<pb::RefusedBinding>) -> pb::ToPolicy {
        event(Kind::BindingsRefused(pb::BindingsRefused {
            bindings: refused,
        }))
    }

    fn refused_in(msg: pb::ToPolicy) -> Vec<pb::RefusedDeclaration> {
        let Some(Msg::Event(pb::Event {
            kind: Some(Kind::DeclarationsRefused(refused)),
        })) = msg.msg
        else {
            panic!("refused declarations: {msg:?}");
        };
        refused.declarations
    }

    #[test]
    fn what_fits_a_frame_goes_as_it_is() {
        let ping = pb::ToPolicy {
            msg: Some(Msg::Ping(pb::Ping { nonce: 7 })),
        };
        for msg in [
            declarations(Vec::new()),
            declarations(vec![declaration(0, "why"), declaration(3, "why not")]),
            bindings(Vec::new()),
            ping,
        ] {
            assert_eq!(fitted(msg.clone(), 64), [msg]);
        }
    }

    #[test]
    fn declarations_past_a_frame_go_in_several_in_order() {
        let all: Vec<_> = (0..1000).map(|index| declaration(index, "why")).collect();
        for max in [40, 41, 42, 100, 1024] {
            let told = fitted(declarations(all.clone()), max);
            assert!(told.iter().all(|msg| msg.encoded_len() <= max), "{max}");
            assert!(told.len() <= 1000, "{max}: none empty");
            let refused: Vec<_> = told.into_iter().flat_map(refused_in).collect();
            assert_eq!(refused, all, "{max}");
        }
    }

    /// Those past the bound are told without words; what they need to be acted on stays.
    #[test]
    fn the_words_told_at_once_are_bounded() {
        let detail = "x".repeat(1000);
        let all = (0..1000).map(|index| declaration(index, &detail)).collect();
        let told = fitted(declarations(all), 1 << 20);
        let refused: Vec<_> = told.into_iter().flat_map(refused_in).collect();
        let indexes: Vec<u32> = refused.iter().map(|r| r.index).collect();
        assert_eq!(indexes, (0..1000).collect::<Vec<_>>());
        let with_words = refused.iter().take_while(|r| r.detail == detail).count();
        assert_eq!(with_words, WORDS / 1003);
        assert!(refused[with_words..].iter().all(|r| r.detail.is_empty()));
    }

    #[test]
    fn bindings_stay_in_one_message_without_the_words_it_has_no_room_for() {
        let binding = |n: usize| pb::RefusedBinding {
            spec: format!("{n:03}"),
            reason: pb::BindingRefusal::Unreadable.into(),
            detail: "unknown key".into(),
        };
        let all: Vec<_> = (0..100).map(binding).collect();
        let max = 1200;
        let [told] = &fitted(bindings(all.clone()), max)[..] else {
            panic!("one message");
        };
        assert!(told.encoded_len() <= max, "{}", told.encoded_len());
        let Some(Msg::Event(pb::Event {
            kind: Some(Kind::BindingsRefused(told)),
        })) = &told.msg
        else {
            panic!("refused bindings");
        };
        let specs = |list: &[pb::RefusedBinding]| -> Vec<String> {
            list.iter().map(|r| r.spec.clone()).collect()
        };
        assert_eq!(specs(&told.bindings), specs(&all));
        let with_words = (told.bindings.iter()).take_while(|r| !r.detail.is_empty());
        assert_eq!(with_words.count(), (max - AROUND - 100 * 9) / 13);
    }
}
