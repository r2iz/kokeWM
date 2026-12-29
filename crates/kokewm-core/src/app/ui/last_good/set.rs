// SPDX-License-Identifier: GPL-3.0-or-later
//! A stage of the copy as a self-contained set (m6-plan 4.3a's "the copy's set", ADR-031
//! decision 42): the declarations of its slots and every image they name, taken from what the
//! policy declared, and checked when read back as the host's declarations are.
//!
//! | Stage | Its set |
//! |---|---|
//! | now ([`StageSet::now_of`]) | every slot kokeWM applied, in order (the windows' diffs are the windows', not kept), and the images they name |
//! | default ([`StageSet::default_of`]) | the slot of the default package's mark, and the images it names |
//!
//! A set shares its slots' trees with the policy's declarations (`UiDeclarations::shared_slots`:
//! nothing of a tree is copied on the main loop; J-4380, judgment-log J-4997). Whether a set is
//! the one the policy's declarations make now is told where they are, without copying them
//! ([`StageSet::is_now_of`], [`StageSet::is_default_of`]: the same slots, of the same trees (the
//! same `Arc`, else equal), and images of the same keys, an image's key being its pixels'
//! hash).
//!
//! Read back, a set is never trusted ([`StageSet::check`]): each image is checked as a
//! `DeclareImage` is (its shape and its key's hash), the slots are declared in order on no
//! declarations as a batch of the host's (`koke_policy::ui`: every rule, cap and the whole
//! budget; an image the set does not hold is unknown), and each slot's tree is one kokeWM lays
//! out. One refusal and the stage is not used.

use std::sync::Arc;

use koke_policy::contract::ui::{UiDecoration, UiSlotKind};
use koke_policy::contract::{DeclareImage, UiDeclare, UiSlotId};
use koke_policy::ui::{InvalidImage, UiChange, UiDeclarations, check_image};

use super::CopySource;
use crate::app::policy::images::ImageKey;
use crate::app::ui::convert;

/// One stage of the copy: slots' declarations, in their order, and the images they name.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct StageSet {
    /// The slots.
    pub(crate) slots: Vec<StageSlot>,
    /// The images, each once.
    pub(crate) images: Vec<DeclareImage>,
}

/// A slot of a [`StageSet`]: a `UiDeclare` whose tree is shared.
#[derive(Clone, Debug)]
pub(crate) struct StageSlot {
    /// The slot.
    pub(crate) slot: UiSlotId,
    /// Its revision.
    pub(crate) revision: u32,
    /// Its tree; `None`: a declaration that forgets the slot (read back only).
    pub(crate) decoration: Option<Arc<UiDecoration>>,
}

/// Two slots are equal when they are of one slot and revision and of the same tree: the same
/// `Arc` (J-5008: the trees a set shares with the declarations), else equal.
impl PartialEq for StageSlot {
    fn eq(&self, other: &Self) -> bool {
        self.slot == other.slot
            && self.revision == other.revision
            && match (&self.decoration, &other.decoration) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a == b,
                (a, b) => a.is_none() && b.is_none(),
            }
    }
}

impl From<UiDeclare> for StageSlot {
    fn from(declare: UiDeclare) -> Self {
        Self {
            slot: declare.slot,
            revision: declare.revision,
            decoration: declare
                .kind
                .map(|UiSlotKind::Decoration(decoration)| Arc::new(decoration)),
        }
    }
}

impl StageSlot {
    /// The slot as the host declares it (its tree copied).
    pub(crate) fn declare(&self) -> UiDeclare {
        UiDeclare {
            slot: self.slot,
            kind: self
                .decoration
                .as_deref()
                .map(|decoration| UiSlotKind::Decoration(decoration.clone())),
            revision: self.revision,
        }
    }
}

/// The trees of the slots of a [`UiDeclarations`], held: whether the declarations hold them
/// still is told by the trees' identity, without comparing one (J-5005: a batch that declares
/// equal trees anew gives them new `Arc`s, which [`StageSet::is_now_of`] compares whole).
#[derive(Clone, Debug)]
pub(crate) struct HeldTrees(Vec<(UiSlotId, u32, Arc<UiDecoration>)>);

impl HeldTrees {
    /// The trees `ui` holds now.
    pub(crate) fn of(ui: &UiDeclarations) -> Self {
        Self(
            ui.shared_slots()
                .map(|(slot, revision, tree)| (slot, revision, Arc::clone(tree)))
                .collect(),
        )
    }

    /// Whether `ui` holds these slots, of these revisions and these very trees, in this order.
    pub(crate) fn are_of(&self, ui: &UiDeclarations) -> bool {
        let mut slots = ui.shared_slots();
        self.0.iter().all(|(slot, revision, tree)| {
            slots
                .next()
                .is_some_and(|(s, r, t)| s == *slot && r == *revision && Arc::ptr_eq(t, tree))
        }) && slots.next().is_none()
    }
}

/// A stage read back and checked: the declarations it makes and the images they name.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct CheckedStage {
    /// As the policy's declarations would be after the stage's slots in one batch.
    pub(crate) declarations: UiDeclarations,
    /// The images, checked.
    pub(crate) images: Vec<DeclareImage>,
}

/// Why a stage read back is not used.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Unusable {
    /// One of its images is not a `DeclareImage` kokeWM takes.
    #[error("an image: {0}")]
    Image(#[from] InvalidImage),
    /// One of its images' key is not the hash of its image.
    #[error("an image whose key is not its hash")]
    ImageKey,
    /// A slot of nothing (a declaration that forgets its slot).
    #[error("a slot of nothing")]
    Forgotten,
    /// The host's checks refuse a slot (the first refusal's detail).
    #[error("the host's checks refuse a slot: {0}")]
    Refused(String),
    /// kokeWM cannot lay out a slot's tree.
    #[error("kokeWM cannot lay out a slot: {0}")]
    Tree(#[from] koke_ui::TreeError),
}

/// A slot names an image that is not held: the set would not be self-contained.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("a slot names an image kokeWM does not hold")]
pub(crate) struct MissingImage;

impl StageSet {
    /// The now stage of `ui`, the images from `source`.
    pub(crate) fn now_of(
        ui: &UiDeclarations,
        source: &dyn CopySource,
    ) -> Result<Self, MissingImage> {
        Self::of(ui, ui.shared_slots(), source)
    }

    /// The default stage of `ui` (its slot of the default package's mark), the images from
    /// `source`; `None`: `ui` has no such slot.
    pub(crate) fn default_of(
        ui: &UiDeclarations,
        source: &dyn CopySource,
    ) -> Option<Result<Self, MissingImage>> {
        let slot = default_slot(ui)?;
        Some(Self::of(ui, std::iter::once(slot), source))
    }

    /// Whether a slot of this set fills a node with a shader (a part of the fourth stage, which
    /// M6's copy never holds: m7-plan 4.8, J-7416).
    pub(crate) fn has_fills(&self) -> bool {
        self.slots.iter().any(|slot| {
            slot.decoration.as_deref().is_some_and(|decoration| {
                !crate::app::policy::declarations::ui::fill_keys(decoration).is_empty()
            })
        })
    }

    /// Whether this set is [`Self::now_of`] `ui`, told without copying anything.
    pub(crate) fn is_now_of(&self, ui: &UiDeclarations) -> bool {
        self.is_of(ui, ui.shared_slots())
    }

    /// Whether this set is [`Self::default_of`] `ui`, told without copying anything.
    pub(crate) fn is_default_of(&self, ui: &UiDeclarations) -> bool {
        default_slot(ui).is_some_and(|slot| self.is_of(ui, std::iter::once(slot)))
    }

    fn of<'a>(
        ui: &UiDeclarations,
        slots: impl Iterator<Item = (UiSlotId, u32, &'a Arc<UiDecoration>)>,
        source: &dyn CopySource,
    ) -> Result<Self, MissingImage> {
        let mut set = Self::default();
        for (slot, revision, decoration) in slots {
            for key in ui.images_of(slot) {
                if set.images.iter().any(|i| i.key == *key) {
                    continue;
                }
                set.images.push(source.image(key).ok_or(MissingImage)?);
            }
            set.slots.push(StageSlot {
                slot,
                revision,
                decoration: Some(Arc::clone(decoration)),
            });
        }
        Ok(set)
    }

    // The same slots in the same order, and images of the keys they name in the order `of`
    // takes them.
    fn is_of<'a>(
        &self,
        ui: &UiDeclarations,
        slots: impl Iterator<Item = (UiSlotId, u32, &'a Arc<UiDecoration>)>,
    ) -> bool {
        let mut keys: Vec<&[u8]> = Vec::new();
        let mut taken = 0;
        for (slot, revision, decoration) in slots {
            let Some(declared) = self.slots.get(taken) else {
                return false;
            };
            taken += 1;
            let same = declared.slot == slot
                && declared.revision == revision
                && declared
                    .decoration
                    .as_ref()
                    .is_some_and(|d| Arc::ptr_eq(d, decoration) || d == decoration);
            if !same {
                return false;
            }
            for key in ui.images_of(slot) {
                if !keys.contains(&key.as_slice()) {
                    keys.push(key);
                }
            }
        }
        taken == self.slots.len()
            && keys.len() == self.images.len()
            && keys
                .iter()
                .zip(&self.images)
                .all(|(key, image)| *key == image.key.as_slice())
    }

    /// The set checked as the host's declarations are (the module's table).
    pub(crate) fn check(self) -> Result<CheckedStage, Unusable> {
        for image in &self.images {
            check_image(image)?;
            if ImageKey::of(image.width, image.height, image.scale120, &image.rgba).as_bytes()
                != image.key.as_slice()
            {
                return Err(Unusable::ImageKey);
            }
        }
        let mut changes = Vec::with_capacity(self.slots.len());
        for (index, slot) in self.slots.iter().enumerate() {
            if slot.decoration.is_none() {
                return Err(Unusable::Forgotten);
            }
            changes.push(UiChange::Declare {
                index: u32::try_from(index).unwrap_or(u32::MAX),
                declare: Box::new(slot.declare()),
            });
        }
        let held = |key: &[u8]| self.images.iter().any(|i| i.key == key);
        let applied = UiDeclarations::default().apply(&changes, &no_world(), &held, &());
        if let Some(refused) = applied.refused.first() {
            return Err(Unusable::Refused(refused.detail.clone()));
        }
        for (_, _, decoration) in applied.declarations.slots() {
            convert::tree(decoration)?;
        }
        Ok(CheckedStage {
            declarations: applied.declarations,
            images: self.images,
        })
    }
}

/// The slot of `ui` of the default package's mark.
fn default_slot(ui: &UiDeclarations) -> Option<(UiSlotId, u32, &Arc<UiDecoration>)> {
    ui.shared_slots().find(|(_, _, d)| d.default_package)
}

/// The world a stage's slots are checked against: no window (a slot's declaration reads
/// none; the windows' diffs are not kept).
fn no_world() -> koke_policy::contract::World {
    koke_policy::contract::World {
        serial: 0,
        outputs: Vec::new(),
        windows: Vec::new(),
        stack: Vec::new(),
        window_focus: None,
        keyboard_owner_kind: koke_policy::contract::OwnerKind::None,
        pointer: None,
        groups: Vec::new(),
    }
}
