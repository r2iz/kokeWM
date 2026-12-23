// SPDX-License-Identifier: GPL-3.0-or-later
//! The order in which a window's surfaces entered the outputs they are on, so that the
//! window's output (the one that paces it and gives its scale) is the one they entered
//! last. Clients guess their output from `wl_surface.enter`; mpv takes the latest one's
//! refresh as its display rate, and on the border of a 144 Hz and a 60 Hz output played
//! 2.4 times too fast or too slowly when that was not the output pacing it (S6a).

/// The outputs a window's surfaces are on, oldest entered first.
#[derive(Debug)]
pub(super) struct EnterOrder<K>(Vec<K>);

impl<K> Default for EnterOrder<K> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<K: Copy + PartialEq> EnterOrder<K> {
    /// The outputs the window's surfaces are on, oldest entered first.
    pub(super) fn outputs(&self) -> impl Iterator<Item = K> + '_ {
        self.0.iter().copied()
    }

    /// The window's surfaces were told they are on `on` (outputs they were on already, and
    /// the ones they entered now, in the order they entered them), and `last` is the
    /// window's output: forgets the outputs they left and adds the ones they entered.
    /// Returns true if `last` came before an output they entered after it: the caller makes
    /// them leave `last` and enter it again, which this takes as done.
    #[cfg(test)]
    pub(super) fn update(&mut self, on: &[K], last: Option<K>) -> bool {
        self.update_checked(on, last).1
    }

    /// Like [`Self::update`], returning `(changed, again)`.
    pub(super) fn update_checked(&mut self, on: &[K], last: Option<K>) -> (bool, bool) {
        if self.0.len() == on.len()
            && self.0.iter().all(|output| on.contains(output))
            && last.is_none_or(|last| !self.0.contains(&last) || self.0.last() == Some(&last))
        {
            return (false, false);
        }
        let before_len = self.0.len();
        self.0.retain(|output| on.contains(output));
        let mut changed = self.0.len() != before_len;
        for &output in on {
            if !self.0.contains(&output) {
                self.0.push(output);
                changed = true;
            }
        }
        let Some(last) = last.filter(|last| self.0.contains(last)) else {
            return (changed, false);
        };
        if self.0.last() == Some(&last) {
            return (changed, false);
        }
        self.0.retain(|output| *output != last);
        self.0.push(last);
        (true, true)
    }
}

#[cfg(test)]
mod tests {
    use super::EnterOrder;

    #[test]
    fn the_windows_output_entered_last_needs_nothing() {
        let mut order = EnterOrder::default();
        assert!(!order.update(&[2, 1], Some(1)), "both entered now, 1 last");
        assert!(!order.update(&[2, 1], Some(1)), "nothing new");
        assert!(
            !order.update(&[1, 2], Some(1)),
            "the order of outputs known is no news"
        );
    }

    #[test]
    fn an_output_entered_after_the_windows_output_sends_it_again() {
        let mut order = EnterOrder::default();
        order.update(&[1], Some(1));
        assert!(order.update(&[1, 2], Some(1)), "2 came after 1");
        assert!(!order.update(&[1, 2], Some(1)), "1 came last again");
    }

    #[test]
    fn a_window_output_that_changes_to_one_entered_before_is_sent_again() {
        let mut order = EnterOrder::default();
        order.update(&[1], Some(1));
        order.update(&[1, 2], Some(1));
        assert!(
            order.update(&[1, 2], Some(2)),
            "2 is the window's output now"
        );
        assert!(!order.update(&[1, 2], Some(2)));
        assert!(order.update(&[1, 2], Some(1)), "and back");
    }

    #[test]
    fn outputs_left_are_forgotten_and_entered_again_as_new() {
        let mut order = EnterOrder::default();
        order.update(&[1, 2], Some(2));
        assert!(!order.update(&[2], Some(2)), "1 left");
        assert!(!order.update(&[1, 2], Some(1)), "1 entered again, after 2");
        assert!(!order.update(&[], Some(1)), "hidden: on none");
        assert!(
            !order.update(&[2, 1], Some(1)),
            "shown again, its output last"
        );
    }

    #[test]
    fn a_window_without_an_output_on_it_sends_nothing() {
        let mut order = EnterOrder::default();
        assert!(!order.update(&[1, 2], None));
        assert!(!order.update(&[1, 2], Some(3)), "its output is elsewhere");
    }
}
