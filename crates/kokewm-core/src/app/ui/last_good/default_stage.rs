// SPDX-License-Identifier: GPL-3.0-or-later
//! The default stage's condition (m6-plan 4.3a; ADR-031 decision 41's note; judgment-log
//! J-3552): whether a declaration of the default package may be what kokeWM falls back to,
//! checked on the copy's writing path, off the main loop.
//!
//! | It holds when | Else |
//! |---|---|
//! | the decoration has the default package's mark | [`NotDefault::NotMarked`] |
//! | it has no `match` (every window) | [`NotDefault::Matched`] |
//! | kokeWM lays its tree out | [`NotDefault::Tree`] |
//! | it has a node of each role `CLOSE`, `RESIZE_EDGE` and `MOVE` or `TITLE` | [`NotDefault::NoRole`] |
//! | such a node and its ancestors have no `present` (each is there in every combination) | [`NotDefault::NotAlways`] |
//! | laid out in every combination at the reference size ([`REFERENCE`], its texts of a fixed advance), each such role is hit somewhere | [`NotDefault::NoHit`] |
//!
//! (A second slot of the mark is the host's checks' `INVALID`, before this.) A declaration that
//! does not hold is applied as any slot, but kokeWM keeps the default stage it had.

use std::sync::Arc;

use koke_policy::contract::ui::UiDecoration;
use koke_ui::{
    Action, Combination, FixedAdvance, Hit, HitTable, Laid, LayoutInput, Node, PointerState, Role,
    Selection, Tree, TreeError, UiPoint, Visit, WindowFacts, WindowSize, layout,
};

use crate::app::ui::convert;

/// The window size the condition lays a declaration out at, logical px.
pub(crate) const REFERENCE: WindowSize = WindowSize {
    width: 640,
    height: 400,
};

/// The title the condition lays a declaration out with.
const TITLE: &str = "kokeWM";

/// Points tried across a node's box, per axis, when its center and bands are not its role's.
const GRID: u32 = 8;

/// Why a declaration of the default package is not the default stage.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub(crate) enum NotDefault {
    /// It has not the default package's mark.
    #[error("not of the default package")]
    NotMarked,
    /// It has a `match`: not every window takes it.
    #[error("it matches some windows only")]
    Matched,
    /// kokeWM cannot lay its tree out.
    #[error(transparent)]
    Tree(#[from] TreeError),
    /// No node has this role (for `MOVE` or `TITLE`: neither).
    #[error("no node of the role {0:?}")]
    NoRole(Role),
    /// The role's nodes or their ancestors are not there in some combinations.
    #[error("the role {0:?} is not there in every combination")]
    NotAlways(Role),
    /// Laid out, nothing hits the role in this combination.
    #[error("nothing hits the role {role:?} in combination {}", combination.0)]
    NoHit {
        /// The role.
        role: Role,
        /// The combination.
        combination: Combination,
    },
}

/// The roles a fallback needs: closing, resizing and moving the window.
const NEEDED: [&[Role]; 3] = [
    &[Role::Close],
    &[Role::ResizeEdge],
    &[Role::Move, Role::Title],
];

/// The tree of `decoration` if it may be the default stage (the module's table).
pub(crate) fn check(decoration: &UiDecoration) -> Result<Arc<Tree>, NotDefault> {
    if !decoration.default_package {
        return Err(NotDefault::NotMarked);
    }
    if decoration.window_match.is_some() {
        return Err(NotDefault::Matched);
    }
    let tree = convert::tree(decoration)?;
    holds(&tree)?;
    Ok(Arc::new(tree))
}

/// Whether the tree of a declaration (its mark and `match` aside) holds the condition: its
/// roles always there and hit (the emergency frame holds it too).
pub(crate) fn holds(tree: &Tree) -> Result<(), NotDefault> {
    let visits: Vec<_> = tree.walk().collect();
    for roles in NEEDED {
        let name = roles[roles.len() - 1];
        let mut found = false;
        let mut always = false;
        for visit in &visits {
            if visit.node.role.is_some_and(|r| roles.contains(&r)) {
                found = true;
                always |= always_there(&visits, visit.index);
            }
        }
        if !found {
            return Err(NotDefault::NoRole(name));
        }
        if !always {
            return Err(NotDefault::NotAlways(name));
        }
    }
    let facts = WindowFacts {
        title: TITLE,
        ..WindowFacts::default()
    };
    for c in 0..tree.space().combinations() {
        let combination = Combination(u8::try_from(c).unwrap_or(u8::MAX));
        let selection = Selection::new(tree, combination, &PointerState::default());
        let input = LayoutInput::new(
            tree,
            &selection,
            &facts,
            REFERENCE,
            &FixedAdvance::default(),
        );
        let laid = layout(&input);
        let hits = HitTable::new(tree, &selection, &laid);
        for roles in NEEDED {
            let hit = tree.walk().any(|visit| {
                visit.node.role.is_some_and(|r| roles.contains(&r))
                    && laid
                        .get(visit.node.id)
                        .is_some_and(|box_| hit_somewhere(&hits, visit.node, box_, roles))
            });
            if !hit {
                return Err(NotDefault::NoHit {
                    role: roles[roles.len() - 1],
                    combination,
                });
            }
        }
    }
    Ok(())
}

/// Whether the node at `index` of a tree's walk (`visits`) and its ancestors have no
/// `present`.
fn always_there(visits: &[Visit<'_>], index: usize) -> bool {
    let mut at = Some(index);
    while let Some(i) = at {
        if visits[i].node.present.is_some() {
            return false;
        }
        at = visits[i].parent;
    }
    true
}

/// Whether some point of `laid`'s box hits one of `roles` (on `node`'s band, for a resize
/// edge): its center, its bands' middles, then a grid across it.
fn hit_somewhere(hits: &HitTable, node: &Node, laid: &Laid, roles: &[Role]) -> bool {
    let f = laid.frame;
    if f.width() <= 0.0 || f.height() <= 0.0 {
        return false;
    }
    let is_role = |p: UiPoint| match hits.at(p) {
        Some(Hit::Decoration {
            action: Action::Role { role, .. },
            ..
        }) => roles.contains(&role),
        Some(Hit::Decoration {
            action: Action::Resize { node: by, .. },
            ..
        }) => roles.contains(&Role::ResizeEdge) && by == node.id,
        _ => false,
    };
    let (cx, cy) = (f.left() + f.width() / 2.0, f.top() + f.height() / 2.0);
    let band = f64::from(node.edge_band.unwrap_or(koke_ui::limits::DEFAULT_EDGE_BAND)) / 2.0;
    let mut points = vec![
        UiPoint::new(cx, cy),
        UiPoint::new(f.left() + band, cy),
        UiPoint::new(f.right() - band, cy),
        UiPoint::new(cx, f.top() + band),
        UiPoint::new(cx, f.bottom() - band),
    ];
    let step =
        |n: u32, from: f64, across: f64| from + across * (f64::from(n) + 0.5) / f64::from(GRID);
    for i in 0..GRID {
        for j in 0..GRID {
            points.push(UiPoint::new(
                step(i, f.left(), f.width()),
                step(j, f.top(), f.height()),
            ));
        }
    }
    points.into_iter().any(is_role)
}
