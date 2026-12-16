// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 tables of the commits (m6-plan 5 章 W5): the answers of a bundle (allowed, denied, the
//! stand-in's after a timeout, dropped, mixed), the lock, the later bundles, and two answers
//! with commands along them settling the same in either order (J-3540).

use std::collections::{BTreeMap, BTreeSet};

use super::{Ask, BundleId, Commits, Committed, Committer, ManagerId, Step};
use crate::app::shell::workspace::Model;
use crate::input::OutputId;
use crate::output::configure::HeadIdentity;
use crate::wm::groups::{GroupId, GroupSpec};

/// What the tests keep of an answer: what the policy decided and the commands along it.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Answer {
    Allow(Vec<Along>),
    Deny(Vec<Along>),
    /// FloatingPolicy's, the policy late or away: allowed, nothing along it.
    StandIn,
}

/// A command decided along an answer, of the toy world below.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Along {
    Declare(u32),
    Undeclare(u32),
}

const M1: ManagerId = ManagerId(1);
const M2: ManagerId = ManagerId(2);

fn head(n: u32) -> HeadIdentity {
    HeadIdentity {
        make: "Maker".into(),
        model: "M".into(),
        serial: String::new(),
        connector: format!("DP-{n}"),
    }
}

fn spec(id: u32, on: Option<u32>) -> GroupSpec {
    GroupSpec {
        id: GroupId(id),
        name: String::new(),
        head: on.map(head),
        cell: None,
    }
}

/// DP-1 has groups 10, 11 and shows 10; DP-2 has 20, 21 and shows 20; group 30's monitor is
/// away; group 40 is for any output; leaving out `without`.
fn desk_without(without: &[u32]) -> Model {
    let declared: Vec<GroupSpec> = [
        spec(10, Some(1)),
        spec(11, Some(1)),
        spec(20, Some(2)),
        spec(21, Some(2)),
        spec(30, Some(9)),
        spec(40, None),
    ]
    .into_iter()
    .filter(|g| !without.contains(&g.id.0))
    .collect();
    let outputs = [(OutputId(1), head(1)), (OutputId(2), head(2))];
    Model::of(&outputs, &declared, |o| match o.0 {
        1 => Some(GroupId(10)),
        2 => Some(GroupId(20)),
        _ => None,
    })
}

fn desk() -> Model {
    desk_without(&[])
}

fn commit(
    commits: &mut Commits<Answer>,
    manager: ManagerId,
    activates: &[u32],
) -> Committed<Answer> {
    for &w in activates {
        commits.activate(manager, GroupId(w));
    }
    commits.commit(manager, &desk())
}

fn asked(asks: &[Ask]) -> Vec<(u32, u32)> {
    asks.iter().map(|a| (a.output.0, a.group.0)).collect()
}

fn steps(steps: &[Step<Answer>]) -> Vec<(u32, u32, Answer)> {
    steps
        .iter()
        .map(|s| (s.output.0, s.group.0, s.answer.clone()))
        .collect()
}

fn bundle_of(asks: &[Ask]) -> BundleId {
    asks.first().expect("an ask").bundle
}

#[test]
fn activates_ask_nothing_until_their_managers_commit() {
    let mut commits: Commits<Answer> = Commits::default();
    commits.activate(M1, GroupId(11));
    commits.activate(M2, GroupId(21));
    assert!(commits.settle().is_empty());
    let committed = commits.commit(M2, &desk());
    assert_eq!(asked(&committed.asks), vec![(2, 21)], "M1's activate waits");
    assert!(committed.dropped.is_empty());
    assert_eq!(asked(&commits.commit(M1, &desk()).asks), vec![(1, 11)]);
    assert!(
        commits.commit(M1, &desk()).asks.is_empty(),
        "a commit takes the activates"
    );
}

/// 3 の 16: each output's last activate, the outputs in the order of their first.
#[test]
fn a_commit_asks_each_output_once_in_the_order_of_its_first_activate() {
    let mut commits: Commits<Answer> = Commits::default();
    let committed = commit(&mut commits, M1, &[21, 11, 20, 10]);
    assert_eq!(asked(&committed.asks), vec![(2, 20), (1, 10)]);
    let bundle = bundle_of(&committed.asks);
    assert!(
        committed.asks.iter().all(|a| a.bundle == bundle),
        "one bundle"
    );
}

/// 12 の 8: a workspace in no group (stray, or for any output) cannot be activated; nor can
/// a group not declared.
#[test]
fn a_commit_asks_nothing_for_workspaces_in_no_group() {
    let mut commits: Commits<Answer> = Commits::default();
    let committed = commit(&mut commits, M1, &[30, 40, 99]);
    assert!(committed.asks.is_empty());
    assert!(commits.settle().is_empty());
}

/// The answers table: a bundle settles once every output is answered (or dropped), with the
/// answered ones in its order of outputs, whatever they answered.
#[test]
fn a_bundle_settles_once_every_output_is_answered_or_dropped() {
    let allow = Answer::Allow(vec![Along::Declare(50)]);
    let deny = Answer::Deny(vec![Along::Undeclare(50)]);
    let cases: [(&str, Option<Answer>, Option<Answer>); 6] = [
        (
            "both allowed",
            Some(allow.clone()),
            Some(Answer::Allow(Vec::new())),
        ),
        ("mixed", Some(deny.clone()), Some(allow.clone())),
        (
            "both denied",
            Some(deny.clone()),
            Some(Answer::Deny(Vec::new())),
        ),
        (
            "timed out: the stand-in's",
            Some(Answer::StandIn),
            Some(deny.clone()),
        ),
        ("one dropped", None, Some(allow.clone())),
        ("both dropped", None, None),
    ];
    for (case, first, second) in cases {
        let mut commits: Commits<Answer> = Commits::default();
        let committed = commit(&mut commits, M1, &[21, 11]);
        let bundle = bundle_of(&committed.asks);
        // Dropped: their workspaces left the declaration.
        let mut gone = Vec::new();
        if first.is_none() {
            gone.push(21);
        }
        if second.is_none() {
            gone.push(11);
        }
        assert!(commits.follow(&desk_without(&gone)).is_empty(), "{case}");
        if let Some(answer) = second.clone() {
            assert_eq!(commits.answer(bundle, OutputId(1), answer), None, "{case}");
            if first.is_some() {
                assert!(commits.settle().is_empty(), "{case}: one to come");
            }
        }
        if let Some(answer) = first.clone() {
            assert_eq!(commits.answer(bundle, OutputId(2), answer), None, "{case}");
        }
        let want: Vec<_> = [(2, 21, first), (1, 11, second)]
            .into_iter()
            .filter_map(|(o, g, a)| Some((o, g, a?)))
            .collect();
        assert_eq!(steps(&commits.settle()), want, "{case}");
        assert!(commits.settle().is_empty(), "{case}: settled once");
    }
}

/// The toy world the answers apply to: as `app::policy`'s `apply_group_switch` does, a
/// switch whose group is no longer declared drops its answer and the commands along it
/// (allowed or not: J-3857); otherwise the commands along an answer apply first, and an
/// allowed switch then shows its group if they left it declared.
#[derive(Debug, Default, PartialEq, Eq)]
struct World {
    declared: BTreeSet<u32>,
    shown: BTreeMap<u32, u32>,
}

impl World {
    /// The world of [`desk`]: its groups declared, DP-1 (output 1) showing 10 and DP-2
    /// (output 2) 20.
    fn desk() -> Self {
        Self {
            declared: BTreeSet::from([10, 11, 20, 21, 30, 40]),
            shown: BTreeMap::from([(1, 10), (2, 20)]),
        }
    }

    fn apply(&mut self, output: u32, group: u32, answer: &Answer) {
        if !self.declared.contains(&group) {
            return;
        }
        let (along, allowed) = match answer {
            Answer::Allow(along) => (along.as_slice(), true),
            Answer::Deny(along) => (along.as_slice(), false),
            Answer::StandIn => (&[][..], true),
        };
        for command in along {
            match *command {
                Along::Declare(g) => self.declared.insert(g),
                Along::Undeclare(g) => self.declared.remove(&g),
            };
        }
        if allowed && self.declared.contains(&group) {
            self.shown.insert(output, group);
        }
    }
}

/// J-3540's table: two answers with commands along them settle in the bundle's order of
/// outputs, so they give one world whichever came first (applied as they came, they would
/// not).
#[test]
fn two_answers_with_commands_along_them_settle_the_same_in_either_order() {
    let first = Answer::Allow(vec![Along::Undeclare(50)]);
    let second = Answer::Allow(vec![Along::Declare(50)]);
    let (in_order, world, _) = settled_and_arrived(&first, &second, false);
    let (reversed, reversed_world, arrived) = settled_and_arrived(&first, &second, true);
    assert_eq!(in_order, reversed);
    assert_eq!(world, reversed_world);
    assert_eq!(world.shown, BTreeMap::from([(1, 11), (2, 21)]));
    assert!(
        world.declared.contains(&50),
        "declared last in the bundle's order"
    );
    assert_ne!(
        arrived.declared, world.declared,
        "as they came: 50 undeclared last"
    );
}

/// CP-M6-2 E3-1 (4): the commands along the first answer take the second's group away, so
/// the second answer is dropped with its commands (`apply_group_switch` checks the switch's
/// group before them), in either order of arrival: 21 is undeclared, 50 never declared, and
/// DP-2 shows what it showed.
#[test]
fn an_answer_whose_group_the_earlier_one_took_away_is_dropped_in_either_order() {
    let first = Answer::Allow(vec![Along::Undeclare(21)]);
    let second = Answer::Allow(vec![Along::Declare(50)]);
    for reversed in [false, true] {
        let (_, world, _) = settled_and_arrived(&first, &second, reversed);
        let mut declared = World::desk().declared;
        declared.remove(&21);
        assert_eq!(world.declared, declared, "reversed: {reversed}");
        assert_eq!(
            world.shown,
            BTreeMap::from([(1, 11), (2, 20)]),
            "reversed: {reversed}"
        );
    }
}

/// M1 commits DP-1's 11 and DP-2's 21 from [`desk`]; DP-1 answers `first` and DP-2
/// `second`, DP-2 first if `reversed`. The steps they settle in, the world of [`World::desk`]
/// they give, and the world they would give applied as they came.
fn settled_and_arrived(
    first: &Answer,
    second: &Answer,
    reversed: bool,
) -> (Vec<(u32, u32, Answer)>, World, World) {
    let mut commits: Commits<Answer> = Commits::default();
    let committed = commit(&mut commits, M1, &[11, 21]);
    let bundle = bundle_of(&committed.asks);
    let mut answers = vec![(OutputId(1), first.clone()), (OutputId(2), second.clone())];
    if reversed {
        answers.reverse();
    }
    let mut arrived = World::desk();
    for (output, answer) in answers {
        arrived.apply(output.0, if output.0 == 1 { 11 } else { 21 }, &answer);
        assert_eq!(commits.answer(bundle, output, answer), None);
    }
    let settled = commits.settle();
    let mut world = World::desk();
    for step in &settled {
        world.apply(step.output.0, step.group.0, &step.answer);
    }
    (steps(&settled), world, arrived)
}

/// 3 の 16's last note: a later bundle (of any manager) that asks for an output again drops
/// the earlier one's switch of it; its answer is handed back.
#[test]
fn a_later_bundle_drops_the_earlier_switch_of_the_same_output() {
    let mut commits: Commits<Answer> = Commits::default();
    let first = bundle_of(&commit(&mut commits, M1, &[11, 21]).asks);
    assert_eq!(commits.answer(first, OutputId(1), Answer::StandIn), None);
    let later = commit(&mut commits, M2, &[10]);
    assert_eq!(asked(&later.asks), vec![(1, 10)]);
    assert_eq!(later.dropped, vec![Answer::StandIn], "its answer to drop");
    let again = commit(&mut commits, M1, &[20]);
    assert!(again.dropped.is_empty(), "not answered yet");
    assert_eq!(
        commits.answer(first, OutputId(2), Answer::Deny(Vec::new())),
        Some(Answer::Deny(Vec::new())),
        "dropped: handed back"
    );
    assert!(
        commits.settle().is_empty(),
        "every switch of the first dropped"
    );
    let later = bundle_of(&later.asks);
    assert_eq!(commits.answer(later, OutputId(1), Answer::StandIn), None);
    assert_eq!(steps(&commits.settle()), vec![(1, 10, Answer::StandIn)]);
}

/// 4.4a: a workspace that goes (or leaves its output's group) while its bundle waits drops
/// that output's switch.
#[test]
fn a_workspace_that_goes_while_its_bundle_waits_drops_its_switch() {
    let mut commits: Commits<Answer> = Commits::default();
    let bundle = bundle_of(&commit(&mut commits, M1, &[11, 21]).asks);
    assert_eq!(commits.answer(bundle, OutputId(1), Answer::StandIn), None);
    assert!(commits.follow(&desk()).is_empty(), "nothing went");
    assert_eq!(
        commits.follow(&desk_without(&[11])),
        vec![Answer::StandIn],
        "answered: handed back"
    );
    let moved = Model::of(
        &[(OutputId(1), head(1)), (OutputId(2), head(2))],
        &[spec(10, Some(1)), spec(20, Some(2)), spec(21, Some(1))],
        |_| None,
    );
    assert!(commits.follow(&moved).is_empty(), "21 is DP-1's now");
    assert_eq!(
        commits.answer(bundle, OutputId(2), Answer::StandIn),
        Some(Answer::StandIn)
    );
    assert!(commits.settle().is_empty());
}

/// 3 の 16: while locked, a commit is held without asking; the unlock asks for it.
#[test]
fn a_commit_while_locked_asks_at_the_unlock() {
    let mut commits: Commits<Answer> = Commits::default();
    commits.lock();
    let held = commit(&mut commits, M1, &[11]);
    assert!(held.asks.is_empty());
    let asks = commits.unlock();
    assert_eq!(asked(&asks), vec![(1, 11)]);
    assert_eq!(
        commits.answer(bundle_of(&asks), OutputId(1), Answer::StandIn),
        None
    );
    assert_eq!(steps(&commits.settle()), vec![(1, 11, Answer::StandIn)]);
}

#[test]
fn a_bundle_answered_while_locked_settles_at_the_unlock() {
    let mut commits: Commits<Answer> = Commits::default();
    let bundle = bundle_of(&commit(&mut commits, M1, &[11]).asks);
    commits.lock();
    assert_eq!(commits.answer(bundle, OutputId(1), Answer::StandIn), None);
    assert!(commits.settle().is_empty());
    assert!(commits.unlock().is_empty(), "asked before");
    assert_eq!(steps(&commits.settle()), vec![(1, 11, Answer::StandIn)]);
}

/// 3 の 16: while locked, a manager's next commit replaces its bundles that wait (held, or
/// asked before the lock), their answers dropped; other managers' bundles stay. A commit of
/// nothing replaces nothing.
#[test]
fn a_commit_while_locked_replaces_the_managers_waiting_bundles() {
    let mut commits: Commits<Answer> = Commits::default();
    let before = bundle_of(&commit(&mut commits, M1, &[11]).asks);
    let other = bundle_of(&commit(&mut commits, M2, &[21]).asks);
    commits.lock();
    assert_eq!(commits.answer(before, OutputId(1), Answer::StandIn), None);
    let replaced = commit(&mut commits, M1, &[10]);
    assert_eq!(
        replaced.dropped,
        vec![Answer::StandIn],
        "the bundle before the lock's"
    );
    assert!(replaced.asks.is_empty(), "held");
    let again = commit(&mut commits, M1, &[20]);
    assert!(again.dropped.is_empty(), "the held one had no answer");
    assert!(again.asks.is_empty());
    assert!(commit(&mut commits, M1, &[]).dropped.is_empty());
    assert_eq!(
        commits.answer(other, OutputId(2), Answer::StandIn),
        Some(Answer::StandIn),
        "M1's held commit asks for DP-2 again: M2's switch of it dropped"
    );
    let asks = commits.unlock();
    assert_eq!(asked(&asks), vec![(2, 20)], "only the last held one");
    assert_eq!(
        commits.answer(bundle_of(&asks), OutputId(2), Answer::StandIn),
        None
    );
    assert_eq!(steps(&commits.settle()), vec![(2, 20, Answer::StandIn)]);
}

/// 4.4a: a destroyed handle's activates not yet committed are forgotten, as are a stopped
/// manager's; a bundle committed before still settles.
#[test]
fn forgotten_activates_are_not_committed_and_committed_bundles_go_on() {
    let mut commits: Commits<Answer> = Commits::default();
    commits.activate(M1, GroupId(11));
    commits.activate(M1, GroupId(21));
    commits.activate(M2, GroupId(11));
    commits.forget_activate(M1, GroupId(11));
    let committed = commits.commit(M1, &desk());
    assert_eq!(asked(&committed.asks), vec![(2, 21)]);
    commits.activate(M1, GroupId(10));
    commits.forget_manager(M1);
    assert!(commits.commit(M1, &desk()).asks.is_empty());
    assert_eq!(
        commits.answer(bundle_of(&committed.asks), OutputId(2), Answer::StandIn),
        None
    );
    assert_eq!(steps(&commits.settle()), vec![(2, 21, Answer::StandIn)]);
    assert_eq!(asked(&commits.commit(M2, &desk()).asks), vec![(1, 11)]);
}

#[test]
fn answers_of_no_waiting_switch_are_handed_back() {
    let mut commits: Commits<Answer> = Commits::default();
    let bundle = bundle_of(&commit(&mut commits, M1, &[11]).asks);
    assert_eq!(
        commits.answer(bundle, OutputId(2), Answer::StandIn),
        Some(Answer::StandIn),
        "an output it did not ask for"
    );
    assert_eq!(commits.answer(bundle, OutputId(1), Answer::StandIn), None);
    assert_eq!(
        commits.answer(bundle, OutputId(1), Answer::Deny(Vec::new())),
        Some(Answer::Deny(Vec::new())),
        "answered already"
    );
    assert_eq!(steps(&commits.settle()), vec![(1, 11, Answer::StandIn)]);
    assert_eq!(
        commits.answer(bundle, OutputId(1), Answer::StandIn),
        Some(Answer::StandIn),
        "settled"
    );
}

/// m6-plan I4: kokectl commits as a committer of its own: its activates do not take a
/// manager's (nor a manager's its), a later bundle of either drops the other's switch of the
/// same output, and while the session is locked its commit replaces its own held bundle
/// alone.
#[test]
fn kokectl_commits_as_a_committer_of_its_own() {
    let mut commits: Commits<Answer> = Commits::default();
    commits.activate(M1, GroupId(21));
    let committed = commit_by(&mut commits, Committer::Kokectl, &[11]);
    assert_eq!(asked(&committed.asks), vec![(1, 11)], "M1's activate waits");
    let kokectls = bundle_of(&committed.asks);
    assert_eq!(asked(&commits.commit(M1, &desk()).asks), vec![(2, 21)]);

    assert_eq!(commits.answer(kokectls, OutputId(1), Answer::StandIn), None);
    let later = commit(&mut commits, M2, &[10]);
    assert_eq!(asked(&later.asks), vec![(1, 10)]);
    assert_eq!(
        later.dropped,
        vec![Answer::StandIn],
        "kokectl's switch of DP-1"
    );

    let mut commits: Commits<Answer> = Commits::default();
    commits.lock();
    assert!(
        commit_by(&mut commits, Committer::Kokectl, &[11])
            .asks
            .is_empty()
    );
    assert!(commit(&mut commits, M1, &[21]).asks.is_empty());
    assert!(
        commit_by(&mut commits, Committer::Kokectl, &[10])
            .asks
            .is_empty()
    );
    let asks = commits.unlock();
    assert_eq!(
        asked(&asks),
        vec![(2, 21), (1, 10)],
        "kokectl's second commit replaced its first, not M1's"
    );
}

fn commit_by(commits: &mut Commits<Answer>, by: Committer, activates: &[u32]) -> Committed<Answer> {
    for &w in activates {
        commits.activate(by, GroupId(w));
    }
    commits.commit(by, &desk())
}
