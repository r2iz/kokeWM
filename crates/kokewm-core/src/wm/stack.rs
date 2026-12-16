// SPDX-License-Identifier: GPL-3.0-or-later
//! The order the mapped windows are drawn in, and the order the Alt+Tab cycle visits them.
//!
//! A dialog is always right in front of its parent: each window's family (the window, its
//! dialogs, theirs, and so on) is together in the stack, the window at its back. The parents
//! come from the caller (`parent`: the window a window's client named, which counts only
//! while that window is in the stack too). Raising a window brings its whole family to the
//! front, the window's own family in front of its siblings'; lowering one takes its own
//! family to the back, or, for a dialog, behind its siblings right in front of its parent.
//!
//! A window kept above (a portal's dialog: [`Stack::keep_above`]) stays in front of the
//! others, and with it its family: the families that hold one go in front of those that do
//! not, and among themselves as the others do (m3-plan P4's remainder, J-421).
//!
//! A change asks `parent` about each stacked window once (twice to lower one) and regroups
//! in O(n log n), without recursion: a client may make a chain of thousands of dialogs of
//! dialogs (B6-01).

use std::collections::{HashMap, HashSet};

use super::WindowId;

/// The mapped windows, front to back, each once.
#[derive(Debug, Default)]
pub(crate) struct Stack {
    order: Vec<WindowId>,
    /// The windows kept above, while they are stacked.
    above: HashSet<WindowId>,
}

impl Stack {
    /// Puts `id`, which the stack does not hold, in front (as [`Self::raise`] does).
    pub(crate) fn push_front(
        &mut self,
        id: WindowId,
        parent: impl Fn(WindowId) -> Option<WindowId>,
    ) {
        debug_assert!(!self.order.contains(&id), "{id:?} is in the stack once");
        self.order.insert(0, id);
        self.regroup(parent);
    }

    /// Takes `id` out. False if the stack did not hold it.
    pub(crate) fn remove(
        &mut self,
        id: WindowId,
        parent: impl Fn(WindowId) -> Option<WindowId>,
    ) -> bool {
        let Some(at) = self.position(id) else {
            return false;
        };
        self.order.remove(at);
        self.above.remove(&id);
        self.regroup(parent);
        true
    }

    /// Puts `id` in front with its whole family: its own dialogs stay in front of it, its
    /// parent's other dialogs and its parent come right behind it. False if the stack does
    /// not hold it.
    pub(crate) fn raise(
        &mut self,
        id: WindowId,
        parent: impl Fn(WindowId) -> Option<WindowId>,
    ) -> bool {
        let Some(at) = self.position(id) else {
            return false;
        };
        self.order[..=at].rotate_right(1);
        self.regroup(parent);
        true
    }

    /// Puts `id` with its dialogs at the back, or, if it is a dialog, right in front of its
    /// parent behind the parent's other dialogs. False if the stack does not hold it.
    pub(crate) fn lower(
        &mut self,
        id: WindowId,
        parent: impl Fn(WindowId) -> Option<WindowId>,
    ) -> bool {
        let Some(at) = self.position(id) else {
            return false;
        };
        let own = Families::of(&self.order, &parent).family(at);
        let (own, others): (Vec<(WindowId, bool)>, Vec<_>) = self
            .order
            .iter()
            .copied()
            .zip(own)
            .partition(|&(_, member)| member);
        self.order = others.into_iter().chain(own).map(|(w, _)| w).collect();
        self.regroup(parent);
        true
    }

    /// Brings each family together again (after the parents changed): a family goes where
    /// its front-most member is, and so does each dialog's own family among its siblings',
    /// those that hold a window kept above in front of those that do not.
    pub(crate) fn regroup(&mut self, parent: impl Fn(WindowId) -> Option<WindowId>) {
        let lifted: Vec<bool> = self.order.iter().map(|w| self.above.contains(w)).collect();
        let order = Families::of(&self.order, parent).grouped(&lifted);
        self.order = order.into_iter().map(|at| self.order[at]).collect();
    }

    /// Whether every window is right in front of its parent: between the two, the stack
    /// holds only other members of the parent's family.
    #[cfg(test)]
    pub(crate) fn is_grouped(&self, parent: impl Fn(WindowId) -> Option<WindowId>) -> bool {
        let families = Families::of(&self.order, parent);
        (0..self.order.len()).all(|at| {
            let Some(p_at) = families.up[at] else {
                return true;
            };
            p_at > at && (at + 1..p_at).all(|between| families.line(between).any(|a| a == p_at))
        })
    }

    /// The windows, front to back.
    pub(crate) fn front_to_back(&self) -> &[WindowId] {
        &self.order
    }

    /// Keeps `id` in front of the other windows with its family, from now until it leaves
    /// the stack.
    pub(crate) fn keep_above(&mut self, id: WindowId) {
        self.above.insert(id);
    }

    /// A stack of `order` (tests).
    #[cfg(test)]
    fn of(order: Vec<WindowId>) -> Self {
        Self {
            order,
            above: HashSet::new(),
        }
    }

    fn position(&self, id: WindowId) -> Option<usize> {
        self.order.iter().position(|&w| w == id)
    }
}

/// The families of the stacked windows, by their places in the stack: a window's parent
/// counts if it is stacked, unless the chain of parents from it comes back to the window (no
/// client should make one, but nothing stops it).
struct Families {
    /// The place of each window's parent, by the window's place.
    up: Vec<Option<usize>>,
    /// The places of each window's dialogs, front to back.
    dialogs: Vec<Vec<usize>>,
    /// The places of the windows that are no dialog, front to back.
    roots: Vec<usize>,
}

/// How far the walk up the parents went at a place.
#[derive(Copy, Clone, PartialEq, Eq)]
enum Walked {
    Not,
    OnTheWay,
    Done,
}

impl Families {
    /// Asks `parent` once for each of `stacked`.
    fn of(stacked: &[WindowId], parent: impl Fn(WindowId) -> Option<WindowId>) -> Self {
        let at: HashMap<WindowId, usize> =
            stacked.iter().enumerate().map(|(i, &w)| (w, i)).collect();
        let mut up: Vec<Option<usize>> = stacked
            .iter()
            .map(|&w| parent(w).and_then(|p| at.get(&p).copied()))
            .collect();
        // Each chain of parents is walked once: a walk that comes back to a place on its
        // way went round a loop, whose windows lose their parents (only theirs: a window
        // whose chain runs into a loop keeps its parent).
        let mut walked = vec![Walked::Not; up.len()];
        let mut way = Vec::new();
        for start in 0..up.len() {
            let mut next = Some(start);
            while let Some(i) = next
                && walked[i] == Walked::Not
            {
                walked[i] = Walked::OnTheWay;
                way.push(i);
                next = up[i];
            }
            if let Some(i) = next
                && walked[i] == Walked::OnTheWay
            {
                let round = way.iter().position(|&j| j == i).expect("on the way");
                for &j in &way[round..] {
                    up[j] = None;
                }
            }
            for j in way.drain(..) {
                walked[j] = Walked::Done;
            }
        }
        let mut dialogs = vec![Vec::new(); up.len()];
        let mut roots = Vec::new();
        for (i, p) in up.iter().enumerate() {
            match p {
                Some(p) => dialogs[*p].push(i),
                None => roots.push(i),
            }
        }
        Self { up, dialogs, roots }
    }

    /// Whether each place holds a member of the family of the window at `head`: it, its
    /// dialogs, theirs, and so on.
    fn family(&self, head: usize) -> Vec<bool> {
        let mut member = vec![false; self.up.len()];
        let mut todo = vec![head];
        while let Some(at) = todo.pop() {
            member[at] = true;
            todo.extend(&self.dialogs[at]);
        }
        member
    }

    /// The places in the grouped order: the families, each where its front-most member is,
    /// a family's dialogs' families (likewise among themselves) in front of the window at
    /// its back; among siblings, the families that hold a place `above` says first.
    fn grouped(mut self, above: &[bool]) -> Vec<usize> {
        // The front-most place in each window's family: the first place whose chain of
        // parents reaches the window (a place already reached was reached by an earlier
        // one, and so were its parents).
        let mut front = vec![usize::MAX; self.up.len()];
        for i in 0..self.up.len() {
            let mut next = Some(i);
            while let Some(a) = next
                && front[a] == usize::MAX
            {
                front[a] = i;
                next = self.up[a];
            }
        }
        // Whether each window's family holds a place kept above: each such place marks its
        // chain of parents up to a place already marked.
        let mut lifted = vec![false; self.up.len()];
        for (i, _) in above.iter().enumerate().filter(|(_, above)| **above) {
            let mut next = Some(i);
            while let Some(a) = next
                && !lifted[a]
            {
                lifted[a] = true;
                next = self.up[a];
            }
        }
        for siblings in self.dialogs.iter_mut().chain([&mut self.roots]) {
            siblings.sort_unstable_by_key(|&at| (!lifted[at], front[at]));
        }
        // Backwards, the order is each window before its dialogs' families, the back-most
        // family first: taken off a stack of places, without recursion.
        let mut order = Vec::with_capacity(self.up.len());
        let mut todo = self.roots;
        while let Some(at) = todo.pop() {
            order.push(at);
            todo.extend(&self.dialogs[at]);
        }
        order.reverse();
        order
    }

    /// The place `at`, its parent's, its parent's parent's, and so on.
    #[cfg(test)]
    fn line(&self, at: usize) -> impl Iterator<Item = usize> + '_ {
        std::iter::successors(Some(at), |&a| self.up[a])
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::collections::{HashMap, HashSet};

    use proptest::prelude::*;

    use super::Stack;
    use crate::wm::{WindowId, WindowRegistry};

    fn ids(n: usize) -> Vec<WindowId> {
        let mut registry = WindowRegistry::new();
        (0..n).map(|_| registry.insert(())).collect()
    }

    /// The parents of `pairs` (dialog, parent).
    fn parents(pairs: &[(WindowId, WindowId)]) -> impl Fn(WindowId) -> Option<WindowId> + '_ {
        let map: HashMap<WindowId, WindowId> = pairs.iter().copied().collect();
        move |w| map.get(&w).copied()
    }

    #[test]
    fn windows_are_raised_and_lowered_past_all_others() {
        let [a, b, c] = ids(3)[..] else {
            unreachable!()
        };
        let none = |_| None;
        let mut stack = Stack::default();
        for id in [a, b, c] {
            stack.push_front(id, none);
        }
        assert_eq!(stack.front_to_back(), [c, b, a], "the latest in front");

        assert!(stack.raise(a, none));
        assert_eq!(stack.front_to_back(), [a, c, b]);
        assert!(stack.lower(c, none));
        assert_eq!(stack.front_to_back(), [a, b, c]);
        assert!(stack.remove(b, none));
        assert_eq!(stack.front_to_back(), [a, c]);
        assert!(!stack.raise(b, none) && !stack.lower(b, none) && !stack.remove(b, none));
    }

    /// m3-plan P4's remainder (J-421): a window kept above (a portal's dialog) stays in front
    /// of the others with its family, whatever is raised or lowered; among themselves such
    /// families go as the others do. Once it leaves the stack it is an ordinary window again.
    #[test]
    fn a_window_kept_above_stays_in_front_with_its_family() {
        let [a, b, c, d] = ids(4)[..] else {
            unreachable!()
        };
        let pairs = [(d, b)];
        let parent = parents(&pairs);
        let mut stack = Stack::default();
        stack.keep_above(a);
        stack.push_front(a, &parent);
        stack.push_front(b, &parent);
        stack.push_front(c, &parent);
        assert_eq!(stack.front_to_back(), [a, c, b]);
        assert!(stack.raise(b, &parent));
        assert_eq!(stack.front_to_back(), [a, b, c]);
        assert!(stack.lower(a, &parent));
        assert_eq!(
            stack.front_to_back(),
            [a, b, c],
            "no further back than the others"
        );

        stack.keep_above(d);
        stack.push_front(d, &parent);
        assert_eq!(
            stack.front_to_back(),
            [d, b, a, c],
            "its parent comes with it, in front of the other kept above"
        );
        assert!(stack.raise(a, &parent));
        assert_eq!(stack.front_to_back(), [a, d, b, c]);
        assert!(stack.raise(c, &parent));
        assert_eq!(stack.front_to_back(), [a, d, b, c]);
        assert!(stack.is_grouped(&parent));

        assert!(stack.remove(a, &parent));
        stack.push_front(a, &parent);
        assert!(stack.raise(c, &parent));
        assert_eq!(
            stack.front_to_back(),
            [d, b, c, a],
            "an ordinary window now"
        );
    }

    /// S6b (dolphin's confirmation behind its window): a dialog that maps goes in front with
    /// its parent, and stays right in front of it whichever of the two is raised or lowered.
    #[test]
    fn a_dialog_stays_right_in_front_of_its_parent() {
        let [p, x, d] = ids(3)[..] else {
            unreachable!()
        };
        let pairs = [(d, p)];
        let parent = parents(&pairs);
        let mut stack = Stack::default();
        stack.push_front(p, &parent);
        stack.push_front(x, &parent);

        stack.push_front(d, &parent);
        assert_eq!(
            stack.front_to_back(),
            [d, p, x],
            "it maps in front, with its parent"
        );
        assert!(stack.raise(x, &parent));
        assert_eq!(stack.front_to_back(), [x, d, p]);
        assert!(stack.raise(p, &parent));
        assert_eq!(
            stack.front_to_back(),
            [d, p, x],
            "the parent brings its dialog"
        );
        assert!(stack.raise(x, &parent) && stack.raise(d, &parent));
        assert_eq!(
            stack.front_to_back(),
            [d, p, x],
            "the dialog brings its parent"
        );
        assert!(stack.lower(d, &parent));
        assert_eq!(
            stack.front_to_back(),
            [d, p, x],
            "no further back than its parent"
        );
        assert!(stack.lower(p, &parent));
        assert_eq!(
            stack.front_to_back(),
            [x, d, p],
            "the parent takes its dialog back"
        );
        assert!(stack.is_grouped(&parent));
    }

    /// A family of dialogs of dialogs stays together, each parent at the back of its own;
    /// a raised dialog goes in front of its siblings, a lowered one behind them.
    #[test]
    fn a_family_of_dialogs_stays_together() {
        let [g, x, p, d1, d2] = ids(5)[..] else {
            unreachable!()
        };
        let pairs = [(p, g), (d1, p), (d2, p)];
        let parent = parents(&pairs);
        let mut stack = Stack::default();
        for id in [g, x, p, d1, d2] {
            stack.push_front(id, &parent);
        }
        assert_eq!(stack.front_to_back(), [d2, d1, p, g, x]);

        assert!(stack.raise(x, &parent) && stack.raise(d1, &parent));
        assert_eq!(stack.front_to_back(), [d1, d2, p, g, x]);
        assert!(stack.lower(d1, &parent));
        assert_eq!(stack.front_to_back(), [d2, d1, p, g, x]);
        assert!(stack.raise(x, &parent) && stack.raise(g, &parent));
        assert_eq!(
            stack.front_to_back(),
            [d2, d1, p, g, x],
            "all of it comes along"
        );
        assert!(stack.is_grouped(&parent));
    }

    /// A window that becomes a dialog of another (xdg-foreign's portal, say) joins its
    /// parent's family where the family's front-most member is; a dialog whose parent goes
    /// keeps its place.
    #[test]
    fn the_families_change_with_the_parents() {
        let [p, x, d, e] = ids(4)[..] else {
            unreachable!()
        };
        let mut stack = Stack::default();
        for id in [p, x, d] {
            stack.push_front(id, |_| None);
        }
        assert_eq!(stack.front_to_back(), [d, x, p]);

        let pairs = [(d, p), (e, d)];
        let parent = parents(&pairs);
        assert!(!stack.is_grouped(&parent));
        stack.regroup(&parent);
        assert_eq!(stack.front_to_back(), [d, p, x]);

        stack.push_front(e, &parent);
        assert!(stack.raise(x, &parent));
        assert_eq!(stack.front_to_back(), [x, e, d, p]);
        assert!(stack.remove(d, &parent));
        assert_eq!(
            stack.front_to_back(),
            [x, e, p],
            "its dialog stays where it was"
        );
        assert!(stack.is_grouped(&parent));
    }

    /// Parents that come back round (a window its own parent, or two each other's) count as
    /// none: no window is lost.
    #[test]
    fn parents_that_come_back_round_count_as_none() {
        let [a, b, c] = ids(3)[..] else {
            unreachable!()
        };
        let pairs = [(a, b), (b, a), (c, c)];
        let parent = parents(&pairs);
        let mut stack = Stack::default();
        for id in [a, b, c] {
            stack.push_front(id, &parent);
        }
        assert!(stack.raise(a, &parent) && stack.lower(c, &parent));
        assert_eq!(stack.front_to_back(), [a, b, c]);
        assert!(stack.is_grouped(&parent));
    }

    /// `c[i]` a dialog of `c[i - 1]`: the chain a hostile client makes.
    fn chain(c: &[WindowId]) -> HashMap<WindowId, WindowId> {
        c.windows(2).map(|pair| (pair[1], pair[0])).collect()
    }

    /// `parents`, counting the windows it is asked about in `calls`.
    fn counted<'a>(
        parents: &'a HashMap<WindowId, WindowId>,
        calls: &'a Cell<usize>,
    ) -> impl Fn(WindowId) -> Option<WindowId> + 'a {
        move |w| {
            calls.set(calls.get() + 1);
            parents.get(&w).copied()
        }
    }

    /// B6-01: a client's chain of dialogs of dialogs costs a regroup one look at each
    /// window's parent, not one for each window and each of its ancestors (which froze the
    /// session for a chain of thousands).
    #[test]
    fn regroup_asks_each_window_for_its_parent_once() {
        let n = 2048;
        let c = ids(n);
        let parents = chain(&c);
        let calls = Cell::new(0);
        let grouped: Vec<WindowId> = c.iter().rev().copied().collect();
        let mut stack = Stack::of(grouped.clone());

        stack.regroup(counted(&parents, &calls));

        assert!(calls.get() <= n, "{} looks at {n} windows", calls.get());
        assert_eq!(stack.front_to_back(), grouped);
    }

    /// B6-01: lowering a window of such a chain is bounded as well.
    #[test]
    fn lower_asks_each_window_for_its_parent_a_bounded_number_of_times() {
        let n = 2048;
        let c = ids(n);
        let parents = chain(&c);
        let calls = Cell::new(0);
        let grouped: Vec<WindowId> = c.iter().rev().copied().collect();
        let mut stack = Stack::of(grouped.clone());

        assert!(stack.lower(c[n / 2], counted(&parents, &calls)));

        assert!(calls.get() <= 2 * n, "{} looks at {n} windows", calls.get());
        assert_eq!(
            stack.front_to_back(),
            grouped,
            "its family is right in front of its parent still"
        );
    }

    /// B6-01: a chain far deeper than a client's dialogs go regroups, raises and lowers on
    /// a test thread's stack (2 MiB): nothing recurses along the chain.
    #[test]
    fn a_deep_chain_regroups_without_recursion() {
        let n = 100_000;
        let mut all = ids(n + 1);
        let x = all.pop().expect("one more window");
        let c = all;
        let parents = chain(&c);
        let parent = |w| parents.get(&w).copied();
        let grouped: Vec<WindowId> = c.iter().rev().copied().collect();
        let mut stack = Stack::of(std::iter::once(x).chain(grouped.clone()).collect());

        stack.regroup(parent);
        assert_eq!(stack.front_to_back()[0], x);
        assert_eq!(stack.front_to_back()[1..], grouped);

        assert!(stack.raise(c[n / 2], parent));
        assert_eq!(
            stack.front_to_back()[..n],
            grouped,
            "the whole chain comes along"
        );
        assert_eq!(stack.front_to_back()[n], x);

        assert!(stack.lower(c[0], parent));
        assert_eq!(stack.front_to_back()[0], x);
        assert_eq!(stack.front_to_back()[1..], grouped);
    }

    /// The parents the regroup before B6-01 counted (the order's oracle): a window's parent
    /// if it is held, unless the chain of parents from the window comes back to it.
    fn reference_families(
        held: &[WindowId],
        parent: &impl Fn(WindowId) -> Option<WindowId>,
    ) -> HashMap<WindowId, WindowId> {
        let set: HashSet<WindowId> = held.iter().copied().collect();
        let up = |w: WindowId| parent(w).filter(|p| set.contains(p));
        let comes_back = |w: WindowId| {
            std::iter::successors(up(w), |&a| up(a))
                .take(held.len())
                .any(|a| a == w)
        };
        held.iter()
            .filter_map(|&w| up(w).filter(|_| !comes_back(w)).map(|p| (w, p)))
            .collect()
    }

    /// `w`, its parent, its parent's parent, and so on among `families`.
    fn reference_line(
        families: &HashMap<WindowId, WindowId>,
        w: WindowId,
    ) -> impl Iterator<Item = WindowId> + '_ {
        std::iter::successors(Some(w), |a| families.get(a).copied())
    }

    /// The regroup before B6-01: each window sorted by the fronts of its families, from the
    /// outermost one to its own, then one past every front.
    fn reference_regroup(order: &mut [WindowId], parent: &impl Fn(WindowId) -> Option<WindowId>) {
        let families = reference_families(order, parent);
        let mut front = HashMap::new();
        for (at, &w) in order.iter().enumerate() {
            for a in reference_line(&families, w) {
                front.entry(a).or_insert(at);
            }
        }
        order.sort_by_cached_key(|&w| {
            let mut key: Vec<usize> = reference_line(&families, w).map(|a| front[&a]).collect();
            key.reverse();
            key.push(usize::MAX);
            key
        });
    }

    /// The lower before B6-01: `id`'s family to the back, then the regroup.
    fn reference_lower(
        order: &[WindowId],
        id: WindowId,
        parent: &impl Fn(WindowId) -> Option<WindowId>,
    ) -> Vec<WindowId> {
        let families = reference_families(order, parent);
        let (mut own, others): (Vec<WindowId>, Vec<WindowId>) = order
            .iter()
            .copied()
            .partition(|&w| reference_line(&families, w).any(|a| a == id));
        let mut lowered = others;
        lowered.append(&mut own);
        reference_regroup(&mut lowered, parent);
        lowered
    }

    /// Up to 9 windows, each with any parent or none (itself, or round in a loop, too), in
    /// any order, of which the first `stacked` are in the stack.
    fn families() -> impl Strategy<Value = (Vec<Option<usize>>, Vec<usize>, usize)> {
        (0..10usize).prop_flat_map(|n| {
            (
                proptest::collection::vec(proptest::option::of(0..n.max(1)), n),
                Just((0..n).collect::<Vec<usize>>()).prop_shuffle(),
                0..=n,
            )
        })
    }

    proptest! {
        /// B6-01: the regroup that looks at each parent once puts every window where the
        /// one before it did, whatever the stack does.
        #[test]
        fn regroup_and_lower_keep_the_family_order((parents, order, stacked) in families()) {
            let w = ids(parents.len());
            let pairs: HashMap<WindowId, WindowId> = parents
                .iter()
                .enumerate()
                .filter_map(|(i, p)| p.map(|p| (w[i], w[p])))
                .collect();
            let parent = |id| pairs.get(&id).copied();
            let held: Vec<WindowId> = order[..stacked].iter().map(|&i| w[i]).collect();

            let mut expected = held.clone();
            reference_regroup(&mut expected, &parent);
            let mut stack = Stack::of(held.clone());
            stack.regroup(parent);
            prop_assert_eq!(stack.front_to_back(), &expected[..], "regroup");

            for (at, &id) in held.iter().enumerate() {
                let mut expected = held.clone();
                expected[..=at].rotate_right(1);
                reference_regroup(&mut expected, &parent);
                let mut stack = Stack::of(held.clone());
                prop_assert!(stack.raise(id, parent));
                prop_assert_eq!(stack.front_to_back(), &expected[..], "raise {:?}", id);

                let expected = reference_lower(&held, id, &parent);
                let mut stack = Stack::of(held.clone());
                prop_assert!(stack.lower(id, parent));
                prop_assert_eq!(stack.front_to_back(), &expected[..], "lower {:?}", id);

                let mut expected = held.clone();
                expected.remove(at);
                reference_regroup(&mut expected, &parent);
                let mut stack = Stack::of(held.clone());
                prop_assert!(stack.remove(id, parent));
                prop_assert_eq!(stack.front_to_back(), &expected[..], "remove {:?}", id);
            }
            for &i in &order[stacked..] {
                let mut expected = held.clone();
                expected.insert(0, w[i]);
                reference_regroup(&mut expected, &parent);
                let mut stack = Stack::of(held.clone());
                stack.push_front(w[i], parent);
                prop_assert_eq!(stack.front_to_back(), &expected[..], "push_front {:?}", w[i]);
            }
        }
    }
}
