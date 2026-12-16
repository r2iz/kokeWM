// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: the UI declarations a host sends while the policy is handed over pass the same check of
//! their shader fills as those it sends while it speaks (G6, J-7230; CXR2-3): a decoration
//! that fills a node with a shader the connection does not know as a UI fill's (a key never
//! declared, or a window effect's) is refused, so that what the restore declares is what the
//! speaking host's batch would have left: the UI before it, or, after a reset in the same
//! batch, none (as in M6).

use koke_policy::contract::ui::{UiDecoration, UiFill, UiShaderFill, UiSlotKind, UiStyle};
use koke_policy::contract::{Command, UiDeclare, UiSlotId};

use super::Hosted;
use super::tier4_shaders::{declare, hosted, shader};

/// The tests' stage-3 decoration with its root filled by the shader of `key`.
fn filled(key: &[u8]) -> UiDecoration {
    let mut decoration = super::tier4::stage3_decoration();
    decoration.root.style = Some(UiStyle {
        fill: Some(UiFill::Shader(UiShaderFill {
            key: key.to_vec(),
            params: Vec::new(),
            animated: false,
        })),
        ..UiStyle::default()
    });
    decoration
}

/// Slot 1's declaration of `decoration`, of `revision`.
fn declaring(decoration: UiDecoration, revision: u32) -> Command {
    Command::UiDeclare(Box::new(UiDeclare {
        slot: UiSlotId(1),
        kind: Some(UiSlotKind::Decoration(decoration)),
        revision,
    }))
}

/// The slots of the policy's UI, with their revisions.
fn slots(hosted: &Hosted) -> Vec<(UiSlotId, u32)> {
    let ui = hosted.fixture.state().policy.declarations().ui();
    ui.slots()
        .map(|(slot, revision, _)| (slot, revision))
        .collect()
}

/// What the UI is after `batch`, sent while the host speaks (`handed: false`) or while the
/// policy is handed over and then handed back (`handed: true`), on top of slot 1's plain
/// decoration of revision 1. The connection declared the window effect's shader 61.
fn after(batch: impl Fn(&[u8]) -> Vec<Command>, handed: bool) -> Vec<(UiSlotId, u32)> {
    let (mut hosted, _queue) = hosted(4);
    let window_kind = shader(61);
    declare(&mut hosted, window_kind.clone());
    hosted.send(vec![declaring(super::tier4::stage3_decoration(), 1)]);
    assert_eq!(slots(&hosted), [(UiSlotId(1), 1)]);
    let unknown = [0x7e; 32];
    let mut seen = Vec::new();
    for key in [&unknown[..], &window_kind.key] {
        if handed {
            hosted.fixture.state_mut().toggle_policy_fallback();
        }
        hosted.send(batch(key));
        if handed {
            hosted.fixture.state_mut().toggle_policy_fallback();
        }
        seen.push(slots(&hosted));
    }
    assert_eq!(
        seen[0], seen[1],
        "an unknown key and a window effect's alike"
    );
    seen.remove(0)
}

/// Without a reset, the refused declaration leaves the UI before it, handed over or not.
#[test]
fn a_refused_fill_sent_while_handed_over_leaves_the_ui_before_it() {
    let batch = |key: &[u8]| vec![declaring(filled(key), 2)];
    assert_eq!(after(batch, false), [(UiSlotId(1), 1)], "while it speaks");
    assert_eq!(
        after(batch, true),
        [(UiSlotId(1), 1)],
        "while handed over, after the restore"
    );
}

/// With a reset before it in the batch, the refused declaration leaves no UI (as in M6),
/// handed over or not.
#[test]
fn a_refused_fill_after_a_reset_sent_while_handed_over_leaves_no_ui() {
    let batch = |key: &[u8]| vec![Command::ResetDeclarations, declaring(filled(key), 2)];
    assert_eq!(after(batch, false), [], "while it speaks");
    assert_eq!(
        after(batch, true),
        [],
        "while handed over, after the restore"
    );
}
