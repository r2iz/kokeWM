// SPDX-License-Identifier: GPL-3.0-or-later
//! One window's decoration as kokeWM shows it (m6-plan 4.12, 3.30, 3.60, 4.3a the window
//! state now and pending; ADR-031 decisions 9, 33): the revision the draw and hit paths read
//! (`current`), the one a configure waits on (`pending`), and the layouts each waits for.
//!
//! | Lane | Published |
//! |---|---|
//! | now ([`Lane::Now`]) | when its layout comes: changes that keep the insets the window is sized for |
//! | configured ([`Lane::Configured`]) | when its layout came **and** its configure was committed (or timed out): a change of the insets (a window state's configure carries them; a declaration's asks for one); a newer configure replaces the one it waits for (a new serial), and the layout the older one waited for is stale |
//!
//! A built decoration is taken only for the request its lane waits for ([`LayoutToken`]);
//! a revision is installed whole as built of one tree, selection and layout (on the layout
//! worker or in the loop: `layouts::job`), its id taken at the install, so boxes, hits and
//! insets are published together. A proposal holds no selection: what the budget counts of
//! it and its insets come of its tree's `present` markers in its combination
//! (`koke_ui::presence`). Dropping the entity (the window's unmap) drops what waits.
//!
//! A decoration the layout worker built comes prepared over the revision the window showed
//! when it was asked for (`playback::Prepared`: what its publication moves; m7-plan C16-5,
//! CX1-10). It becomes current only while the window's visible revision (the one last
//! published) is still that one: else (the other lane published between) it is dropped and
//! the lane asks again ([`Install::Rebase`], [`Settle::Rebase`]), never built in the loop. The
//! prepared publication of the current revision waits there for the publication to take it
//! ([`UiEntity::take_prepared`]).

use std::sync::Arc;

use koke_time::MonoTime;
use koke_ui::{Combination, Insets, Presence, Tree, WindowFacts};

use super::budget::Holding;
use super::layouts::job::BuiltDecoration;
use super::layouts::{Lane, LayoutToken};
use super::playback::Prepared;
use super::pointer::Declared;
use super::revision::{HeldTree, UiRevisionId, UiSceneRevision};
use crate::capture::Names;

/// The insets of kokeWM's emergency frame (m6-plan 4.5, ADR-031 decision 43: top 28, the
/// other sides 3): `app::ui::emergency`'s.
pub(crate) const EMERGENCY_INSETS: Insets = super::emergency::INSETS;

/// What a window shows of its decoration.
#[derive(Clone, Debug)]
pub(crate) enum Shown {
    /// No decoration: a window its client decorates, or fullscreen (insets 0).
    Bare,
    /// kokeWM's emergency frame (no tree of a slot or of kokeWM's own, or past the budget).
    Emergency,
    /// A decoration's revision, and the policy's declaration it is of (none: kokeWM's own).
    Decorated {
        /// The revision.
        revision: UiSceneRevision,
        /// Its declaration.
        declared: Option<Declared>,
    },
}

impl Shown {
    /// The insets around the window.
    pub(crate) fn insets(&self) -> Insets {
        match self {
            Self::Bare => Insets::default(),
            Self::Emergency => EMERGENCY_INSETS,
            Self::Decorated { revision, .. } => revision.insets(),
        }
    }

    /// The revision, if decorated.
    pub(crate) fn revision(&self) -> Option<&UiSceneRevision> {
        match self {
            Self::Decorated { revision, .. } => Some(revision),
            _ => None,
        }
    }

    fn holding(&self) -> Holding {
        self.revision().map_or_else(Holding::default, |r| Holding {
            nodes: r.tree().len(),
            regions: r.layout().nodes().len(),
        })
    }
}

/// A window's facts, owned while its layout runs.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct OwnedFacts {
    /// The atoms.
    pub(crate) states: koke_ui::StateSet,
    /// The title, whole.
    pub(crate) title: String,
    /// The app id.
    pub(crate) app_id: String,
    /// The names its tree may have been made under, if the policy made it for the window
    /// (`rebuild`).
    pub(crate) told: Vec<Arc<Names>>,
}

impl OwnedFacts {
    /// `facts`, owned.
    pub(crate) fn of(facts: &WindowFacts<'_>) -> Self {
        Self {
            states: facts.states,
            title: facts.title.to_owned(),
            app_id: facts.app_id.to_owned(),
            told: Vec::new(),
        }
    }

    pub(crate) fn facts(&self) -> WindowFacts<'_> {
        WindowFacts {
            states: self.states,
            title: &self.title,
            app_id: &self.app_id,
        }
    }
}

/// What a lane would show next.
#[derive(Clone, Debug)]
pub(crate) enum Proposal {
    /// No decoration.
    Bare,
    /// The emergency frame.
    Emergency,
    /// A tree to build.
    Laid {
        /// The tree (let go of off the loop: `revision::HeldTree`).
        tree: HeldTree,
        /// The window's combination of it.
        combination: Combination,
        /// What it holds in the combination and where it is built.
        presence: Presence,
        /// The window's facts.
        facts: OwnedFacts,
        /// The declaration it is of.
        declared: Option<Declared>,
    },
}

impl Proposal {
    /// Whether it is a tree to lay out.
    pub(crate) fn is_laid(&self) -> bool {
        matches!(self, Self::Laid { .. })
    }

    /// The insets it shows with.
    pub(crate) fn insets(&self) -> Insets {
        match self {
            Self::Bare => Insets::default(),
            Self::Emergency => EMERGENCY_INSETS,
            Self::Laid {
                tree, combination, ..
            } => tree.insets(*combination),
        }
    }

    /// What it holds of the budget.
    pub(crate) fn holding(&self) -> Holding {
        match self {
            Self::Laid { tree, presence, .. } => Holding {
                nodes: tree.len(),
                regions: presence.present,
            },
            _ => Holding::default(),
        }
    }
}

/// What became of a built decoration ([`UiEntity::install`]).
#[derive(Debug)]
pub(crate) enum Install {
    /// Installed: the now lane's is current, the configured lane's made.
    Installed,
    /// Its lane does not wait for it (an earlier request's, another lane's state): handed
    /// back, to be let go.
    Stale(BuiltDecoration),
    /// Prepared over another revision than the visible one: handed back, to be let go, and
    /// its lane asks again (it still waits).
    Rebase(BuiltDecoration),
}

impl Install {
    /// Whether it was installed.
    #[cfg(test)]
    pub(crate) fn installed(&self) -> bool {
        matches!(self, Self::Installed)
    }
}

/// What [`UiEntity::settle`] did.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Settle {
    /// Nothing to publish (its configure or its layout still to come).
    Waits,
    /// The configured lane's revision is current.
    Published,
    /// What the configured lane made was prepared over another revision than the visible one:
    /// dropped, and the lane asks again.
    Rebase,
}

impl Settle {
    /// Whether it published.
    #[cfg(test)]
    pub(crate) fn published(self) -> bool {
        self == Self::Published
    }
}

/// What a lane made, and what its publication moves (none: worked out at the publication).
#[derive(Clone, Debug)]
struct Made {
    shown: Shown,
    prepared: Option<Prepared>,
}

/// Whether `prepared` is of use over `visible` (none: none to check).
fn prepared_over(prepared: Option<&Prepared>, visible: Option<UiRevisionId>) -> bool {
    prepared.is_none_or(|p| p.base() == visible)
}

/// Whether a lane's proposal is shown at once or waits for its layout.
#[derive(Debug)]
pub(crate) enum Proposed {
    /// Shown at once (no layout to wait for).
    Shown,
    /// Waits for the layout of this token.
    Waits(LayoutToken),
}

#[derive(Clone, Debug)]
enum Wait<S> {
    /// The configure is still to be sent.
    Unsent,
    /// Sent with `serial`; taken by `deadline` at the latest.
    Sent { serial: S, deadline: MonoTime },
    /// Committed, or timed out.
    Done,
}

#[derive(Clone, Debug)]
struct Configured<S> {
    wait: Wait<S>,
    insets: Insets,
    awaited: Option<(LayoutToken, Proposal)>,
    made: Option<Made>,
}

/// One window's decoration (the table of [`self`](crate::app::ui::entity)).
#[derive(Clone, Debug)]
pub(crate) struct UiEntity<S> {
    generation: u64,
    requests: u64,
    current: Shown,
    /// What the publication of `current` moves, until it takes it.
    prepared: Option<Prepared>,
    sized: Insets,
    now: Option<(LayoutToken, Proposal)>,
    configured: Option<Configured<S>>,
}

impl<S: PartialOrd + Copy> UiEntity<S> {
    /// The entity of a window's mapping `generation`, which shows nothing yet and whose size
    /// was asked for with `sized` insets.
    pub(crate) fn new(generation: u64, sized: Insets) -> Self {
        Self {
            generation,
            requests: 0,
            current: Shown::Bare,
            prepared: None,
            sized,
            now: None,
            configured: None,
        }
    }

    /// The mapping it is of.
    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    /// What the draw and hit paths read.
    pub(crate) fn current(&self) -> &Shown {
        &self.current
    }

    /// What the publication of the current revision moves, if it was prepared (once).
    pub(crate) fn take_prepared(&mut self) -> Option<Prepared> {
        self.prepared.take()
    }

    /// What the publication of the current revision applies on the main loop
    /// (`playback::publication_work`: what was prepared, else its nodes walked there).
    pub(crate) fn publication_work(&self) -> usize {
        let nodes = self.current.revision().map_or(0, |r| r.looks().len());
        super::playback::publication_work(self.prepared.as_ref(), nodes)
    }

    /// What the publication of the configured lane's revision would apply on the main loop if
    /// it settled in the loop at `now` (its configure done, or timed out by `now`, and its
    /// revision made); none: it would not.
    pub(crate) fn settling_work(&self, now: MonoTime) -> Option<usize> {
        if !self.configure_ends_by(now) {
            return None;
        }
        let c = self.configured.as_ref()?;
        let made = c.made.as_ref()?;
        let nodes = made.shown.revision().map_or(0, |r| r.looks().len());
        Some(super::playback::publication_work(
            made.prepared.as_ref(),
            nodes,
        ))
    }

    fn show(&mut self, shown: Shown, prepared: Option<Prepared>) {
        self.current = shown;
        // An untaken plan of a large tree's publication goes off the loop (L2-3).
        if let Some(untaken) = std::mem::replace(&mut self.prepared, prepared) {
            super::revision::drop_off_loop(untaken);
        }
    }

    /// The insets the window's size was asked for with (its newest committed configure's).
    pub(crate) fn sized(&self) -> Insets {
        self.sized
    }

    /// Whether a configure is waited on.
    pub(crate) fn waits_for_configure(&self) -> bool {
        self.configured.is_some()
    }

    /// Whether the configure waited on is committed (or timed out) and only its layout is
    /// awaited.
    pub(crate) fn configure_done(&self) -> bool {
        self.configured
            .as_ref()
            .is_some_and(|c| matches!(c.wait, Wait::Done))
    }

    /// Whether the configure waited on is done by the loop at `now`: committed, or timed out
    /// (its deadline at `now` or before: the loop's `due` ends its wait before it publishes).
    pub(crate) fn configure_ends_by(&self, now: MonoTime) -> bool {
        self.configure_done() || self.deadline().is_some_and(|deadline| deadline <= now)
    }

    /// Whether the configure waited on is still to be sent.
    #[cfg(test)]
    pub(crate) fn configure_unsent(&self) -> bool {
        self.configured
            .as_ref()
            .is_some_and(|c| matches!(c.wait, Wait::Unsent))
    }

    /// Whether the configured lane waits for a layout or holds what it made.
    pub(crate) fn configured_has_work(&self) -> bool {
        self.configured
            .as_ref()
            .is_some_and(|c| c.awaited.is_some() || c.made.is_some())
    }

    /// Whether a lane waits for a layout.
    pub(crate) fn waits_for_layout(&self) -> bool {
        self.now.is_some()
            || self
                .configured
                .as_ref()
                .is_some_and(|c| c.awaited.is_some())
    }

    /// The insets the configure waited on carries.
    pub(crate) fn configured_insets(&self) -> Option<Insets> {
        self.configured.as_ref().map(|c| c.insets)
    }

    /// A configure that carries `insets` is to be sent (in place of any waited on); what
    /// the configured lane waited for or made of older values goes.
    pub(crate) fn ask_configure(&mut self, insets: Insets) {
        self.open(Wait::Unsent, insets);
    }

    /// The configure [`Self::ask_configure`] asked for went out with `serial`; taken by
    /// `deadline` at the latest. What the lane made stays (it is of the insets asked);
    /// whether a configure was to be sent.
    pub(crate) fn configure_sent(&mut self, serial: S, deadline: MonoTime) -> bool {
        match &mut self.configured {
            Some(c) if matches!(c.wait, Wait::Unsent) => {
                c.wait = Wait::Sent { serial, deadline };
                true
            }
            _ => false,
        }
    }

    /// A configure of the window's own states (a window state, its decoration's mode) went
    /// out with `serial`, carrying `insets`, in place of any waited on (a newer one is waited
    /// for); taken by `deadline` at the latest. What the lane waited for or made of older
    /// values goes.
    pub(crate) fn window_configured(&mut self, serial: S, insets: Insets, deadline: MonoTime) {
        self.open(Wait::Sent { serial, deadline }, insets);
    }

    fn open(&mut self, wait: Wait<S>, insets: Insets) {
        match &mut self.configured {
            // What the lane waited for or made is of the older configure's values: its layout
            // is stale from now on (CP-M6-3 G2-02).
            Some(c) => {
                c.wait = wait;
                c.insets = insets;
                c.awaited = None;
                c.made = None;
            }
            None => {
                self.configured = Some(Configured {
                    wait,
                    insets,
                    awaited: None,
                    made: None,
                });
            }
        }
    }

    /// The window committed the configure of `acked` (or a newer one); whether that ended
    /// the wait for the configure.
    pub(crate) fn committed(&mut self, acked: S) -> bool {
        self.end_wait(|wait| matches!(wait, Wait::Sent { serial, .. } if acked >= *serial))
    }

    /// The configure waited on is past its deadline at `now`; whether that ended the wait.
    pub(crate) fn due(&mut self, now: MonoTime) -> bool {
        self.end_wait(|wait| matches!(wait, Wait::Sent { deadline, .. } if *deadline <= now))
    }

    fn end_wait(&mut self, ends: impl Fn(&Wait<S>) -> bool) -> bool {
        let Some(c) = &mut self.configured else {
            return false;
        };
        if !ends(&c.wait) {
            return false;
        }
        c.wait = Wait::Done;
        self.sized = c.insets;
        true
    }

    /// When the configure waited on times out.
    pub(crate) fn deadline(&self) -> Option<MonoTime> {
        match self.configured.as_ref()?.wait {
            Wait::Sent { deadline, .. } => Some(deadline),
            _ => None,
        }
    }

    /// `lane` would show `proposal` next (in place of what it waited for); a bare or an
    /// emergency proposal is shown at once, a tree waits for its layout.
    pub(crate) fn propose(&mut self, lane: Lane, proposal: Proposal) -> Proposed {
        let shown = match &proposal {
            Proposal::Bare => Some(Shown::Bare),
            Proposal::Emergency => Some(Shown::Emergency),
            Proposal::Laid { .. } => None,
        };
        match (lane, shown) {
            (Lane::Now, Some(shown)) => {
                self.now = None;
                self.show(shown, None);
                Proposed::Shown
            }
            (Lane::Configured, Some(shown)) => {
                if let Some(c) = &mut self.configured {
                    c.awaited = None;
                    c.made = Some(Made {
                        shown,
                        prepared: None,
                    });
                }
                Proposed::Shown
            }
            (lane, None) => {
                self.requests += 1;
                let token = LayoutToken {
                    generation: self.generation,
                    lane,
                    request: self.requests,
                };
                match lane {
                    Lane::Now => self.now = Some((token, proposal)),
                    Lane::Configured => {
                        if let Some(c) = &mut self.configured {
                            c.awaited = Some((token, proposal));
                            c.made = None;
                        }
                    }
                }
                Proposed::Waits(token)
            }
        }
    }

    /// Whether it shows nothing while a lane waits for its tree's layout.
    pub(crate) fn waits_bare(&self) -> bool {
        matches!(self.current, Shown::Bare) && self.waits_for_layout()
    }

    /// Shows the emergency frame in place of nothing while its tree is laid out (m7-plan
    /// C16-1: a safe revision by the configure's deadline): the now lane's tree, or the
    /// configured lane's once its configure is done (before, the window still shows the
    /// states it had); what the lane waits for stays awaited. Whether it did.
    pub(crate) fn stand_in(&mut self) -> bool {
        if !self.may_stand_in() {
            return false;
        }
        self.show(Shown::Emergency, None);
        true
    }

    /// Whether [`Self::stand_in`] would show the emergency frame now (not: nothing waits, a
    /// revision shows, or the configure the tree waits on is still out).
    pub(crate) fn may_stand_in(&self) -> bool {
        let waits = self.now.is_some()
            || self
                .configured
                .as_ref()
                .is_some_and(|c| c.awaited.is_some() && matches!(c.wait, Wait::Done));
        waits && matches!(self.current, Shown::Bare)
    }

    /// The proposal `token` waits with, if its lane waits for it.
    pub(crate) fn awaited(&self, token: LayoutToken) -> Option<&Proposal> {
        let awaited = match token.lane {
            Lane::Now => self.now.as_ref(),
            Lane::Configured => self.configured.as_ref().and_then(|c| c.awaited.as_ref()),
        };
        awaited.filter(|(t, _)| *t == token).map(|(_, p)| p)
    }

    /// The decoration built of `token`'s request, while the window's visible revision is
    /// `visible` (the one last published): installed if its lane waits for it and it was
    /// prepared over `visible` (if prepared at all); then the revision takes its id, and the
    /// now lane's is shown. A stale one is dropped; one prepared over another revision is
    /// dropped and its lane waits on, to ask again.
    pub(crate) fn install(
        &mut self,
        token: LayoutToken,
        decoration: BuiltDecoration,
        visible: Option<UiRevisionId>,
    ) -> Install {
        let slot = match token.lane {
            Lane::Now => &mut self.now,
            Lane::Configured => match &mut self.configured {
                Some(c) => &mut c.awaited,
                None => return Install::Stale(decoration),
            },
        };
        if slot.as_ref().is_none_or(|(t, _)| *t != token) {
            return Install::Stale(decoration);
        }
        if !prepared_over(decoration.prepared.as_ref(), visible) {
            return Install::Rebase(decoration);
        }
        let Some((_, proposal)) = slot.take() else {
            return Install::Stale(decoration);
        };
        let BuiltDecoration {
            built,
            motion,
            prepared,
        } = decoration;
        let shown = match proposal {
            Proposal::Laid {
                tree,
                facts,
                declared,
                ..
            } => Shown::Decorated {
                revision: UiSceneRevision::built(
                    tree.into_arc(),
                    built,
                    motion,
                    &facts.facts(),
                    &facts.told,
                ),
                declared,
            },
            Proposal::Bare => Shown::Bare,
            Proposal::Emergency => Shown::Emergency,
        };
        match token.lane {
            Lane::Now => self.show(shown, prepared),
            Lane::Configured => {
                if let Some(c) = &mut self.configured {
                    c.made = Some(Made { shown, prepared });
                }
            }
        }
        Install::Installed
    }

    /// Publishes the configured lane's revision once it is made and its configure is done,
    /// if what it made was prepared over `visible` (the window's visible revision; if it was
    /// prepared at all): else what it made goes, and the lane asks again.
    pub(crate) fn settle(&mut self, visible: Option<UiRevisionId>) -> Settle {
        let Some(c) = self.configured.as_mut() else {
            return Settle::Waits;
        };
        if !matches!(c.wait, Wait::Done) {
            return Settle::Waits;
        }
        let Some(made) = c.made.as_ref() else {
            return Settle::Waits;
        };
        if !prepared_over(made.prepared.as_ref(), visible) {
            c.made = None;
            return Settle::Rebase;
        }
        let Some(made) = self.configured.take().and_then(|c| c.made) else {
            return Settle::Waits;
        };
        // A layout of the now lane is of the values before: the published one is newer.
        self.now = None;
        self.show(made.shown, made.prepared);
        Settle::Published
    }

    /// The trees its revisions are of: the current one's, the now lane's proposal's, and
    /// the configured lane's (waited for, or made).
    pub(crate) fn trees(&self) -> Vec<&Arc<Tree>> {
        fn proposal(p: &Proposal) -> Option<&Arc<Tree>> {
            match p {
                Proposal::Laid { tree, .. } => Some(tree.arc()),
                _ => None,
            }
        }
        let configured = self.configured.as_ref();
        [
            self.current.revision().map(UiSceneRevision::tree_arc),
            self.now.as_ref().and_then(|(_, p)| proposal(p)),
            configured.and_then(|c| c.awaited.as_ref().and_then(|(_, p)| proposal(p))),
            configured.and_then(|c| {
                c.made
                    .as_ref()
                    .and_then(|m| m.shown.revision())
                    .map(UiSceneRevision::tree_arc)
            }),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    /// What it holds of the budget: the current revision (or the now lane's proposal, the
    /// larger), and what the configured lane waits with or made.
    pub(crate) fn holding(&self) -> Holding {
        self.holding_with(None)
    }

    /// What it would hold with `lane` waiting with `proposal` instead. The now lane's
    /// proposal takes the current revision's place once laid, so the larger of the two
    /// counts (J-4104).
    pub(crate) fn holding_with(&self, instead: Option<(Lane, &Proposal)>) -> Holding {
        let of = |lane: Lane, waits: Option<&Proposal>| match instead {
            Some((l, p)) if l == lane => p.holding(),
            _ => waits.map_or_else(Holding::default, Proposal::holding),
        };
        let configured = self.configured.as_ref();
        let current = self.current.holding();
        let now = of(Lane::Now, self.now.as_ref().map(|(_, p)| p));
        Holding {
            nodes: current.nodes.max(now.nodes),
            regions: current.regions.max(now.regions),
        }
        .plus(of(
            Lane::Configured,
            configured.and_then(|c| c.awaited.as_ref().map(|(_, p)| p)),
        ))
        .plus(
            configured
                .and_then(|c| c.made.as_ref())
                .map_or_else(Holding::default, |m| m.shown.holding()),
        )
    }
}

#[cfg(test)]
mod tests;
