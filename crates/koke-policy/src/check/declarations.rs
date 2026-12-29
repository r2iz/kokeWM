// SPDX-License-Identifier: GPL-3.0-or-later
//! The items of a declaration, checked one by one (the second table of [`check`](super)):
//! a refused item is left out (or, a refused transition, taken as not specified) and noted
//! by its place in the declaration.

use std::collections::BTreeSet;

use super::{
    GRID_CELLS, MAX_CORNER, MAX_DEPTH, MAX_GROUPS, MAX_NAME, MAX_RULES, MAX_ZONES, RefusedPart,
    Rejected,
};
use crate::contract::{
    AnimationRule, AnimationSpec, DeclarationKind, Effect, FractionRect, GroupDecl, HeadIdentity,
    SnapResult, SnapTrigger, SnapZone,
};
use crate::transition::{self, Kind};

/// The items of `items` that `check` takes (each with its place), the others noted in
/// `refused` as items of a `kind` declaration; past `max`, every one is refused.
fn each<T>(
    items: Vec<T>,
    kind: DeclarationKind,
    max: usize,
    refused: &mut Vec<RefusedPart>,
    mut check: impl FnMut(T, &mut Vec<Rejected>) -> Result<T, Rejected>,
) -> Vec<T> {
    let mut taken = Vec::new();
    for (index, item) in items.into_iter().enumerate() {
        let item_at = Some((kind, u32::try_from(index).unwrap_or(u32::MAX)));
        if index >= max {
            refused.push(RefusedPart {
                item: item_at,
                why: Rejected::TooMany(max),
            });
            continue;
        }
        let mut notes = Vec::new();
        let checked = check(item, &mut notes);
        refused.extend(
            notes
                .into_iter()
                .map(|why| RefusedPart { item: item_at, why }),
        );
        match checked {
            Ok(item) => taken.push(item),
            Err(why) => refused.push(RefusedPart { item: item_at, why }),
        }
    }
    taken
}

/// A spec of a declaration's item checked for `kind`: a refused one is not specified (it is
/// noted in `notes`).
fn spec_of(spec: AnimationSpec, kind: Kind, notes: &mut Vec<Rejected>) -> Option<AnimationSpec> {
    transition::check(spec, kind).unwrap_or_else(|why| {
        notes.push(why);
        None
    })
}

fn name(text: &str) -> Result<(), Rejected> {
    if text.len() > MAX_NAME {
        Err(Rejected::TooLong {
            bytes: text.len(),
            max: MAX_NAME,
        })
    } else {
        Ok(())
    }
}

/// Each part of a monitor's identity as [`name`] checks a name.
fn monitor(identity: &HeadIdentity) -> Result<(), Rejected> {
    let HeadIdentity {
        make,
        model,
        serial,
        connector,
    } = identity;
    [make, model, serial, connector]
        .into_iter()
        .try_for_each(|part| name(part))
}

/// The rules kokeWM takes of `rules`. A rule whose spec is refused, or specifies nothing,
/// stays with the unspecified spec alone (nothing of what was refused or left unchecked, its
/// declared effect neither): it still matches first, and kokeWM's configuration animates what
/// it matches.
pub(super) fn rules(
    rules: Vec<AnimationRule>,
    refused: &mut Vec<RefusedPart>,
) -> Vec<AnimationRule> {
    each(
        rules,
        DeclarationKind::AnimationRule,
        MAX_RULES,
        refused,
        |rule, notes| {
            if let Some(m) = &rule.window_match {
                name(&m.app_id)?;
            }
            let kind = Kind::of(rule.trigger);
            let checked = spec_of(rule.spec.clone(), kind, notes).unwrap_or(AnimationSpec {
                effect: Effect::Unspecified,
                duration_ms: 0,
                curve: None,
                params: None,
                user_effect: None,
            });
            Ok(AnimationRule {
                spec: checked,
                ..rule
            })
        },
    )
}

/// The zones kokeWM takes of `zones`.
pub(super) fn snap_zones(zones: Vec<SnapZone>, refused: &mut Vec<RefusedPart>) -> Vec<SnapZone> {
    let mut ids = BTreeSet::new();
    each(
        zones,
        DeclarationKind::SnapZone,
        MAX_ZONES,
        refused,
        |zone, notes| {
            let SnapTrigger {
                edge,
                depth,
                corner,
                inner_edges,
            } = zone.trigger;
            if !depth.is_finite() || !corner.is_finite() {
                return Err(Rejected::NotFinite);
            }
            let result = match zone.result {
                SnapResult::Maximize => SnapResult::Maximize,
                SnapResult::Rect(FractionRect {
                    x,
                    y,
                    width,
                    height,
                }) => {
                    if ![x, y, width, height].iter().all(|v| v.is_finite()) {
                        return Err(Rejected::NotFinite);
                    }
                    let part = |v: f64| v.clamp(0.0, 1.0);
                    let (width, height) = (part(width), part(height));
                    if width <= 0.0 || height <= 0.0 {
                        return Err(Rejected::EmptySize);
                    }
                    SnapResult::Rect(FractionRect {
                        x: part(x),
                        y: part(y),
                        width,
                        height,
                    })
                }
            };
            if !ids.insert(zone.id) {
                return Err(Rejected::DuplicateId);
            }
            Ok(SnapZone {
                trigger: SnapTrigger {
                    edge,
                    depth: depth.clamp(0.0, MAX_DEPTH),
                    corner: corner.clamp(0.0, MAX_CORNER),
                    inner_edges,
                },
                result,
                transition: zone
                    .transition
                    .and_then(|spec| spec_of(spec, Kind::Resize, notes)),
                ..zone
            })
        },
    )
}

/// The groups kokeWM takes of `groups`.
pub(super) fn groups(groups: Vec<GroupDecl>, refused: &mut Vec<RefusedPart>) -> Vec<GroupDecl> {
    let mut ids = BTreeSet::new();
    let mut cells = Vec::new();
    each(
        groups,
        DeclarationKind::Group,
        MAX_GROUPS,
        refused,
        |group, _| {
            name(&group.name)?;
            group.output.as_ref().map_or(Ok(()), monitor)?;
            if let Some(cell) = group.cell {
                if cell.column >= GRID_CELLS || cell.row >= GRID_CELLS {
                    return Err(Rejected::OffGrid(cell));
                }
                if cells.contains(&(group.output.clone(), cell)) {
                    return Err(Rejected::DuplicateCell(cell));
                }
            }
            if !ids.insert(group.id) {
                return Err(Rejected::DuplicateId);
            }
            if let Some(cell) = group.cell {
                cells.push((group.output.clone(), cell));
            }
            Ok(group)
        },
    )
}
