// SPDX-License-Identifier: GPL-3.0-or-later
//! Which outputs mirror another one (ADR-041): what a profile or a runtime change says of it
//! ([`Mirroring`], [`MirrorWish`]), what each connected head shows for it ([`shows`]), and why
//! a wish is refused ([`MirrorProblem`]). An output that mirrors another cannot be mirrored
//! itself: the heads' wishes are refused where that is known ([`check`] for a file,
//! [`problem`] for a change), and a head whose wish turns out so once its monitors are
//! connected shows the desktop.

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use tracing::warn;

use super::{HeadMatch, Profile};
use crate::output::configure::{Head, HeadId, HeadIdentity, Shows};

/// Whether an output mirrors another one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MirrorWish {
    Off,
    /// It mirrors the head this matches.
    Of(HeadMatch),
}

impl MirrorWish {
    fn source(&self) -> Option<&HeadMatch> {
        match self {
            Self::Off => None,
            Self::Of(source) => Some(source),
        }
    }
}

/// What a mirroring output shows while the head it mirrors is unplugged or turned off.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum MirrorFallback {
    /// The desktop, as an output that mirrors none.
    #[default]
    Normal,
    Black,
}

impl MirrorFallback {
    /// The fallbacks by the names `outputs.toml` gives them.
    pub(crate) const NAMED: [(&'static str, Self); 2] =
        [("normal", Self::Normal), ("black", Self::Black)];
}

/// What a profile says of mirroring; what it leaves `None` is the default.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Mirroring {
    pub(crate) wish: Option<MirrorWish>,
    pub(crate) fallback: Option<MirrorFallback>,
}

impl Mirroring {
    /// What it says of the monitor of `identity` alone, of all it is for: nothing to mirror if
    /// the monitor is what the others mirror.
    pub(super) fn of_one(&self, identity: &HeadIdentity, connected: &[Head]) -> Self {
        let source = self.wish.as_ref().and_then(MirrorWish::source);
        let is_source = source.is_some_and(|source| {
            source.matches(identity)
                && !(connected.iter())
                    .any(|head| head.identity != *identity && source.matches(&head.identity))
        });
        Self {
            wish: self.wish.clone().filter(|_| !is_source),
            fallback: self.fallback,
        }
    }
}

/// Why an output cannot mirror another one. The outputs are named as the user knows them: by
/// their connectors, or by their places in the file.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum MirrorProblem {
    #[error("an output cannot mirror itself")]
    Itself,
    #[error("{0} is turned off, so it cannot be mirrored")]
    Off(String),
    #[error("{0} mirrors another output itself, so it cannot be mirrored")]
    Chain(String),
    #[error("{0} mirrors this output, and two outputs cannot mirror each other")]
    Cycle(String),
    #[error("{0} mirrors this output, so this one cannot mirror another")]
    Mirrored(String),
    #[error("the output is turned off, so it cannot mirror another one")]
    Disabled,
}

/// A connected head, with what is wanted of it.
#[derive(Clone, Debug)]
pub(super) struct Candidate<'a> {
    pub(super) head: HeadId,
    pub(super) identity: &'a HeadIdentity,
    pub(super) enabled: bool,
    pub(super) mirror: Option<MirrorWish>,
    /// The wish is for this monitor alone, not of a profile that may be for others too.
    pub(super) alone: bool,
    pub(super) fallback: MirrorFallback,
}

impl<'a> Candidate<'a> {
    /// The head it mirrors, among `all`: before the others an enabled one that has no wish to
    /// mirror another itself, then an enabled one.
    fn source<'c>(&self, all: &'c [Candidate<'a>]) -> Source<'c, 'a> {
        let Some(wanted) = self.mirror.as_ref().and_then(MirrorWish::source) else {
            return Source::None;
        };
        let mut others = all
            .iter()
            .filter(|other| other.head != self.head && wanted.matches(other.identity));
        let mut enabled = others.clone().filter(|other| other.enabled);
        let found = enabled
            .clone()
            .find(|other| {
                other
                    .mirror
                    .as_ref()
                    .is_none_or(|wish| wish.source().is_none())
            })
            .or_else(|| enabled.next())
            .or_else(|| others.next());
        match found {
            Some(source) => Source::Head(source),
            None if wanted.matches(self.identity) => Source::Itself,
            None => Source::Gone,
        }
    }
}

/// What a head's wish names among the connected heads.
#[derive(Debug)]
enum Source<'c, 'a> {
    /// It mirrors none.
    None,
    /// The head itself and no other.
    Itself,
    /// No connected head.
    Gone,
    Head(&'c Candidate<'a>),
}

impl Source<'_, '_> {
    /// Whether the head mirrors another one, connected or not.
    fn is_another(&self) -> bool {
        matches!(self, Self::Gone | Self::Head(_))
    }
}

/// The first of `heads` that is on and mirrors `head`.
fn mirror_of<'c, 'a>(heads: &'c [Candidate<'a>], head: HeadId) -> Option<&'c Candidate<'a>> {
    heads.iter().find(|other| {
        other.enabled && matches!(other.source(heads), Source::Head(of) if of.head == head)
    })
}

/// Whether `head` is asked to mirror itself: by a wish for it alone, a profile for several
/// monitors being free to name one of them as what they mirror.
fn mirrors_itself(heads: &[Candidate<'_>], head: &Candidate<'_>) -> bool {
    head.alone && matches!(head.source(heads), Source::Itself)
}

/// What each of `heads` shows while it is enabled.
pub(super) fn shows(heads: &[Candidate<'_>]) -> BTreeMap<HeadId, Shows> {
    let shown = |head: &Candidate<'_>| {
        if head.enabled && mirrors_itself(heads, head) {
            warn!(
                connector = %head.identity.connector,
                "the output is asked to mirror itself; it shows the desktop"
            );
        }
        let without_source = match head.fallback {
            MirrorFallback::Normal => Shows::Desktop,
            MirrorFallback::Black => Shows::Black,
        };
        match head.source(heads) {
            // A profile for several monitors may name one of them: it is what they mirror.
            Source::None | Source::Itself => Shows::Desktop,
            Source::Gone => without_source,
            Source::Head(source) if !source.enabled => without_source,
            Source::Head(source) if !source.source(heads).is_another() => {
                Shows::Mirror(source.head)
            }
            Source::Head(_) => {
                if let Some(problem) = problem(heads, head.head).filter(|_| head.enabled) {
                    warn!(
                        connector = %head.identity.connector,
                        %problem,
                        "the output is not mirrored; it shows the desktop"
                    );
                }
                Shows::Desktop
            }
        }
    };
    heads.iter().map(|head| (head.head, shown(head))).collect()
}

/// Why `head` cannot mirror what its wish names, or be mirrored with that wish; `None` if it
/// can, or if it mirrors none.
pub(super) fn problem(heads: &[Candidate<'_>], head: HeadId) -> Option<MirrorProblem> {
    let head = heads.iter().find(|candidate| candidate.head == head)?;
    let name = |of: &Candidate<'_>| of.identity.connector.clone();
    let source = head.source(heads);
    match &source {
        Source::None => return None,
        Source::Itself => return Some(MirrorProblem::Itself),
        Source::Gone => {}
        Source::Head(source) => {
            if !source.enabled {
                return Some(MirrorProblem::Off(name(source)));
            }
            match source.source(heads) {
                Source::Head(back) if back.head == head.head => {
                    return Some(MirrorProblem::Cycle(name(source)));
                }
                Source::Head(_) | Source::Gone => {
                    return Some(MirrorProblem::Chain(name(source)));
                }
                Source::None | Source::Itself => {}
            }
        }
    }
    match mirror_of(heads, head.head) {
        Some(other) => Some(MirrorProblem::Mirrored(name(other))),
        None => (!head.enabled).then_some(MirrorProblem::Disabled),
    }
}

/// The wishes of `profiles` that cannot be granted whatever is connected, each with the place
/// of its profile: an output that mirrors itself, and one that mirrors an output whose every
/// possible profile mirrors another one.
pub(super) fn check(profiles: &[Profile]) -> Vec<(usize, MirrorProblem)> {
    let source = |profile: &'_ Profile| match &profile.mirror.wish {
        Some(MirrorWish::Of(source)) if *source != profile.matcher => Some(source.clone()),
        _ => None,
    };
    let name = |index: usize| format!("[[output]] {}", index + 1);
    let mut problems = Vec::new();
    for (index, profile) in profiles.iter().enumerate() {
        let Some(MirrorWish::Of(wanted)) = &profile.mirror.wish else {
            continue;
        };
        if *wanted == profile.matcher {
            problems.push((index, MirrorProblem::Itself));
            continue;
        }
        // The profile that is certainly for the wanted output, unless a more specific one is.
        let Some((governing, least)) = profiles
            .iter()
            .enumerate()
            .filter(|(_, other)| other.matcher.is_named_by(wanted))
            .map(|(index, other)| (index, other.matcher.specificity()))
            .reduce(|best, next| if next.1 > best.1 { next } else { best })
        else {
            continue;
        };
        // What it mirrors may be the wanted output itself, which then mirrors none.
        let mirrors_another =
            |other: &Profile| source(other).is_some_and(|of| !of.is_compatible(wanted));
        let certain = profiles
            .iter()
            .filter(|other| {
                other.matcher.specificity() >= least && other.matcher.is_compatible(wanted)
            })
            .all(mirrors_another);
        if !certain {
            continue;
        }
        let back = source(&profiles[governing]).is_some_and(|of| profile.matcher.is_named_by(&of));
        problems.push((
            index,
            if back {
                MirrorProblem::Cycle(name(governing))
            } else {
                MirrorProblem::Chain(name(governing))
            },
        ));
    }
    problems
}
