// SPDX-License-Identifier: GPL-3.0-or-later
//! What the tests of `app::ui` share: declarations as the policy sends them and the world a
//! window's patch is checked against.

use koke_policy::contract::ui::{
    UiAtom, UiContent, UiDecoration, UiInsets, UiInsetsCase, UiMask, UiNode, UiNodeId, UiOp,
    UiRebuildInputs, UiRole, UiSlotKind, UiStateAtom, UiStateSpace, UiStyle, UiText,
};
use koke_policy::contract::{
    OwnerKind, PolicyWindowId, Rect, UiDeclare, UiPatch, UiSlotId, WindowInfo, WindowMatch,
    WindowState, World,
};
use koke_policy::ui::{UiChange, UiDeclarations};

use crate::app::policy::bridge;
use crate::wm::WindowId;

/// The window of index `n` (generation 1).
pub(crate) fn window(n: u32) -> WindowId {
    WindowId::from_parts(n, 1)
}

/// The policy's id of [`window`] `n`.
pub(crate) fn policy_window(n: u32) -> PolicyWindowId {
    bridge::policy_window(window(n))
}

/// A world of the windows `windows`.
pub(crate) fn world(windows: &[u32]) -> World {
    World {
        serial: 1,
        outputs: Vec::new(),
        windows: windows
            .iter()
            .map(|&n| WindowInfo {
                id: policy_window(n),
                app_id: "foot".into(),
                title: "t".into(),
                rect: Rect {
                    x: 0.0,
                    y: 0.0,
                    width: 100.0,
                    height: 100.0,
                },
                output: None,
                state: WindowState::Normal,
                minimized: false,
                hidden_by_policy: false,
                parent: None,
                home: None,
                tag: String::new(),
                group: None,
                modal: false,
                toplevel_tag: String::new(),
                toplevel_description: String::new(),
            })
            .collect(),
        stack: Vec::new(),
        window_focus: None,
        keyboard_owner_kind: OwnerKind::None,
        pointer: None,
        groups: Vec::new(),
    }
}

/// The node of `id` showing `content`.
pub(crate) fn node(id: u32, content: UiContent) -> UiNode {
    UiNode {
        content,
        ..UiNode::new(UiNodeId(id))
    }
}

/// A bar of `height` logical px: node 2 (a title role) holding the title's text (node 3),
/// over the client area (node 4), in a column (node 1) of insets `top` above. Its atoms are
/// `maximized` alone: maximized, the insets are 0 and the bar is not there.
pub(crate) fn bar(top: u32) -> UiDecoration {
    let title = node(3, UiContent::Text(UiText::WindowTitle));
    let bar = UiNode {
        role: Some(UiRole::Title),
        children: vec![title],
        style: Some(UiStyle {
            height: Some(koke_policy::contract::ui::UiLength::Px(top as f32)),
            ..UiStyle::default()
        }),
        present: Some(UiMask::of([0])),
        ..UiNode::new(UiNodeId(2))
    };
    UiDecoration {
        window_match: None,
        insets: Some(UiInsets {
            top,
            right: 0,
            bottom: 0,
            left: 0,
        }),
        root: UiNode {
            children: vec![bar, node(4, UiContent::ClientArea)],
            style: Some(UiStyle {
                direction: Some(koke_policy::contract::ui::UiDirection::Column),
                ..UiStyle::default()
            }),
            ..UiNode::new(UiNodeId(1))
        },
        space: Some(UiStateSpace {
            atoms: vec![UiAtom::State(UiStateAtom::Maximized)],
        }),
        insets_cases: vec![UiInsetsCase {
            when: UiMask::of([1]),
            insets: UiInsets::default(),
        }],
        default_package: false,
        rebuild_on: None,
    }
}

/// [`bar`] for windows of `app_id` alone.
pub(crate) fn bar_for(top: u32, app_id: &str) -> UiDecoration {
    UiDecoration {
        window_match: Some(WindowMatch {
            app_id: app_id.to_owned(),
            roles: Vec::new(),
        }),
        ..bar(top)
    }
}

/// [`bar`] whose windows' rebuilds the title and `focused` ask for.
pub(crate) fn rebuilt_bar(top: u32) -> UiDecoration {
    UiDecoration {
        rebuild_on: Some(UiRebuildInputs {
            atoms: vec![UiAtom::State(UiStateAtom::Focused)],
            title: true,
            app_id: false,
        }),
        ..bar(top)
    }
}

/// `UiDeclare` of `decoration` (none: the slot forgotten).
pub(crate) fn declare(slot: u32, revision: u32, decoration: Option<UiDecoration>) -> UiChange {
    UiChange::Declare {
        index: 0,
        declare: Box::new(UiDeclare {
            slot: UiSlotId(slot),
            kind: decoration.map(UiSlotKind::Decoration),
            revision,
        }),
    }
}

/// `UiPatch` of a slot (`window` none) or of a window's diff.
pub(crate) fn patch(
    slot: u32,
    revision: u32,
    window: Option<u32>,
    rebuild_id: Option<u32>,
    ops: Vec<UiOp>,
) -> UiChange {
    UiChange::Patch {
        index: 0,
        patch: UiPatch {
            slot: UiSlotId(slot),
            ops,
            window: window.map(policy_window),
            revision,
            rebuild_id,
        },
    }
}

/// `declared` after `changes`, with the windows `windows` in the world; every change taken.
pub(crate) fn apply(
    declared: &UiDeclarations,
    changes: &[UiChange],
    windows: &[u32],
) -> UiDeclarations {
    let applied = declared.apply(changes, &world(windows), &|_: &[u8]| true, &());
    assert_eq!(applied.refused, [], "every change is taken");
    applied.declarations
}

/// [`bar`] of `top` as a proposal in `combination` (bit 0: maximized), declared in slot 1.
pub(crate) fn proposal(top: u32, combination: u8) -> crate::app::ui::entity::Proposal {
    let tree = std::sync::Arc::new(crate::app::ui::convert::tree(&bar(top)).expect("a tree"));
    let combination = koke_ui::Combination(combination);
    crate::app::ui::entity::Proposal::Laid {
        presence: koke_ui::presence(&tree, combination),
        tree: crate::app::ui::window_tree::WindowTree::of_every_window(
            crate::app::ui::revision::HeldTree::new(tree),
        ),
        combination,
        facts: crate::app::ui::entity::OwnedFacts::default(),
        declared: Some(crate::app::ui::pointer::Declared {
            slot: UiSlotId(1),
            revision: 1,
        }),
    }
}

/// `proposal` built at rest for a window of 200 × 100, the pointer on none of its nodes (its
/// publication worked out where it is published).
pub(crate) fn built_of(
    proposal: &crate::app::ui::entity::Proposal,
) -> crate::app::ui::layouts::job::BuiltDecoration {
    let crate::app::ui::entity::Proposal::Laid {
        tree, combination, ..
    } = proposal
    else {
        panic!("a tree to build");
    };
    crate::app::ui::layouts::job::BuiltDecoration {
        built: koke_ui::build(
            tree,
            *combination,
            &koke_ui::PointerState::default(),
            &koke_ui::WindowFacts::default(),
            koke_ui::WindowSize {
                width: 200,
                height: 100,
            },
            &koke_ui::FixedAdvance::default(),
        ),
        motion: std::sync::Arc::new(crate::app::ui::motion_decl::MotionDecl::of(tree)),
        prepared: None,
    }
}
pub(crate) mod largest;
