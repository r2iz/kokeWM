// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: the declared copy's second of batching across two batches of a host of the fourth stage
//! (J-6365 as the user's question B1's recommendation (a) settles it, source A; J-6296): the
//! launcher's own policy declares the default package, and the user's policy, built from its
//! source within that second, declares its own effect without it. The copy's write keeps the
//! default tier the second saw, so that kokeWM's own declarations fall back to it.

use koke_policy::contract::{Command, EffectId};

use super::Hosted;
use super::tier4::{fixture_commands, written};
use crate::app::policy::remote::RemoteLimits;
use crate::testkit::fixture::Fixture;
use crate::testkit::log_capture::capture;

/// What kokeWM warns once of a fourth stage's batch without the default package.
const NO_DEFAULT: &str = "the policy declares no default package and kokeWM's copy holds no \
                          default tier: without a host, kokeWM's effects run at once (declare \
                          the default package; warned once)";

/// An effect of the user's own (not of the default package's mark): the default package's
/// first effect as `id`, unmarked.
fn own_effect(id: u32) -> Command {
    let declare = fixture_commands("effects-default")
        .into_iter()
        .find_map(|command| match command {
            Command::DeclareEffect(declare) => Some(declare),
            _ => None,
        })
        .expect("an effect of the default package");
    let mut declare = *declare;
    declare.id = EffectId(id);
    declare.default_package = false;
    declare.stands_for = None;
    Command::DeclareEffect(Box::new(declare))
}

/// The ids of the effects of the copy's default tier, if it holds one.
fn default_tier_ids(hosted: &Hosted) -> Option<Vec<u32>> {
    let copy = hosted.fixture.state().policy.declared_copy.as_ref()?;
    let tier = copy.default_tier()?;
    Some(tier.effects.iter().map(|e| e.id.0).collect())
}

/// The default package's batch, then within the same second a reset that leaves only the
/// user's own effect: the write holds the default package as the default tier (the next
/// kokeWM on the state directory reads it), and kokeWM does not warn of a missing default
/// package.
#[test]
fn a_default_tier_seen_within_the_batching_window_is_written() {
    let state = tempfile::tempdir().expect("a state directory");
    let mut hosted = Hosted::speaking(
        Fixture::new().expect("a fixture"),
        RemoteLimits::default(),
        4,
    );
    hosted.fixture.state_mut().start_declared_copy(state.path());
    let ((), log) = capture(|| {
        hosted.send(fixture_commands("effects-default"));
        hosted.advance(400);
        hosted.send(vec![Command::ResetDeclarations, own_effect(50)]);
        assert!(written(&mut hosted, 1), "the copy written");
    });
    let ids = default_tier_ids(&hosted).expect("the default tier the second saw");
    assert!(!ids.is_empty() && !ids.contains(&50), "{ids:?}");
    assert!(log.lines(NO_DEFAULT).is_empty(), "{log:?}");
    drop(hosted);

    let mut next = Fixture::new().expect("a fixture");
    next.state_mut().start_declared_copy(state.path());
    let copy = next.state().policy.declared_copy.as_ref().expect("a copy");
    let read: Vec<u32> = copy
        .default_tier()
        .expect("the default tier read back")
        .effects
        .iter()
        .map(|e| e.id.0)
        .collect();
    assert_eq!(read, ids);
}

/// The same batches a second apart (the first written on its own): the copy keeps the default
/// tier it wrote, as before (pins the write's own keeping, which the window's extends).
#[test]
fn a_default_tier_written_before_a_batch_without_it_is_kept() {
    let state = tempfile::tempdir().expect("a state directory");
    let mut hosted = Hosted::speaking(
        Fixture::new().expect("a fixture"),
        RemoteLimits::default(),
        4,
    );
    hosted.fixture.state_mut().start_declared_copy(state.path());
    hosted.send(fixture_commands("effects-default"));
    assert!(written(&mut hosted, 1), "the default package written");
    let ids = default_tier_ids(&hosted).expect("the default tier");
    hosted.send(vec![Command::ResetDeclarations, own_effect(50)]);
    assert!(written(&mut hosted, 2), "the user's policy written");
    assert_eq!(default_tier_ids(&hosted), Some(ids));
}
