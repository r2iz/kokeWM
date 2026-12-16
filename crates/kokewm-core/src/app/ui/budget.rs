// SPDX-License-Identifier: GPL-3.0-or-later
//! kokeWM's whole budget of decoration nodes and hit regions (m6-plan 4.11, the entities'
//! rows and the live revisions'; ADR-031 decision 25): what every window's live revisions
//! hold together, its current and its pending revisions (the layouts they wait for
//! included) and the trees it keeps drawing after a redeclaration, each window's trees
//! counted for it (a tree two windows draw counts twice).
//!
//! | When | |
//! |---|---|
//! | a window's holding grows | first checked against what all hold, then taken ([`UiBudget::exchange`]); past [`MAX_ENTITY_NODES`] or [`MAX_HIT_REGIONS`] it is not taken (the window keeps what it had; a new window draws the emergency frame, which this budget does not count) |
//! | refused | warned once, counted ([`UiBudget::refused`]) |
//! | shrinks or goes | released at once |

/// The most nodes all windows' decorations hold (m6-plan 4.11).
pub(crate) const MAX_ENTITY_NODES: usize = 262_144;
/// The most hit regions all windows' decorations hold (m6-plan 4.11).
pub(crate) const MAX_HIT_REGIONS: usize = 65_536;

/// What a window's live revisions hold.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Holding {
    /// Their trees' nodes.
    pub(crate) nodes: usize,
    /// Their hit regions (their present nodes).
    pub(crate) regions: usize,
}

impl Holding {
    /// Both.
    pub(crate) fn plus(self, other: Holding) -> Holding {
        Holding {
            nodes: self.nodes + other.nodes,
            regions: self.regions + other.regions,
        }
    }
}

/// The whole budget (the table of [`self`](crate::app::ui::budget)).
#[derive(Clone, Debug)]
pub(crate) struct UiBudget {
    held: Holding,
    most: Holding,
    refused: u64,
    warned: bool,
}

impl Default for UiBudget {
    fn default() -> Self {
        Self::with_most(Holding {
            nodes: MAX_ENTITY_NODES,
            regions: MAX_HIT_REGIONS,
        })
    }
}

impl UiBudget {
    /// A budget of `most`.
    pub(crate) fn with_most(most: Holding) -> Self {
        Self {
            held: Holding::default(),
            most,
            refused: 0,
            warned: false,
        }
    }

    /// A window that held `from` would hold `to`: taken if all would still be within the
    /// budget (or `to` is no more than `from`); else nothing changes.
    pub(crate) fn exchange(&mut self, from: Holding, to: Holding) -> Result<(), Holding> {
        let rest = Holding {
            nodes: self.held.nodes.saturating_sub(from.nodes),
            regions: self.held.regions.saturating_sub(from.regions),
        };
        let after = rest.plus(to);
        let grows = to.nodes > from.nodes || to.regions > from.regions;
        if grows && (after.nodes > self.most.nodes || after.regions > self.most.regions) {
            self.refused += 1;
            if !std::mem::replace(&mut self.warned, true) {
                tracing::warn!(
                    nodes = after.nodes,
                    regions = after.regions,
                    "the windows' decorations are past kokeWM's budget: no more is taken"
                );
            }
            return Err(after);
        }
        self.held = after;
        Ok(())
    }

    /// A window's holding went.
    pub(crate) fn release(&mut self, from: Holding) {
        let _ = self.exchange(from, Holding::default());
    }

    /// What all windows could hold more.
    pub(crate) fn room(&self) -> Holding {
        Holding {
            nodes: self.most.nodes.saturating_sub(self.held.nodes),
            regions: self.most.regions.saturating_sub(self.held.regions),
        }
    }

    /// What all windows hold.
    pub(crate) fn held(&self) -> Holding {
        self.held
    }

    /// How many times a holding was refused.
    pub(crate) fn refused(&self) -> u64 {
        self.refused
    }
}

#[cfg(test)]
mod tests {
    use super::{Holding, MAX_ENTITY_NODES, MAX_HIT_REGIONS, UiBudget};

    fn holding(nodes: usize, regions: usize) -> Holding {
        Holding { nodes, regions }
    }

    #[test]
    fn the_whole_budget_holds_the_numbers_of_the_plan() {
        let mut budget = UiBudget::default();
        assert_eq!(MAX_ENTITY_NODES, 262_144);
        assert_eq!(MAX_HIT_REGIONS, 65_536);
        assert!(
            budget
                .exchange(Holding::default(), holding(MAX_ENTITY_NODES, 10))
                .is_ok()
        );
        assert!(budget.exchange(Holding::default(), holding(1, 0)).is_err());
    }

    #[test]
    fn a_holding_past_the_budget_is_not_taken_and_a_smaller_one_always_is() {
        let mut budget = UiBudget::with_most(holding(10, 4));
        assert!(budget.exchange(Holding::default(), holding(6, 2)).is_ok());
        assert_eq!(
            budget.exchange(Holding::default(), holding(5, 1)),
            Err(holding(11, 3))
        );
        assert_eq!(budget.held(), holding(6, 2), "nothing changed");
        assert_eq!(budget.refused(), 1);
        assert!(
            budget.exchange(Holding::default(), holding(2, 3)).is_err(),
            "the regions too"
        );
        assert!(
            budget.exchange(holding(6, 2), holding(9, 4)).is_ok(),
            "in its place"
        );
        assert_eq!(budget.held(), holding(9, 4));
        let mut full = UiBudget::with_most(holding(1, 1));
        assert!(full.exchange(Holding::default(), holding(1, 1)).is_ok());
        full.most = holding(0, 0);
        assert!(
            full.exchange(holding(1, 1), holding(1, 0)).is_ok(),
            "a holding that does not grow is taken past the budget"
        );
        full.release(holding(1, 0));
        assert_eq!(full.held(), Holding::default());
    }
}
