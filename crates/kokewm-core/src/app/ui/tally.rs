// SPDX-License-Identifier: GPL-3.0-or-later
//! What the decorations' changes cost, as S11's report reads it from kokewm's log (m6-plan
//! 7.1's s11-decor and s11-glass; `docs/design/m6-s11.md` 2.1): the configures a declaration
//! asked of the windows and the windows whose insets it changed, a window's configures for a
//! change of its states, and the state sets its atoms switched. `UiWindows` keeps the tallies
//! and hands back what closed in a loop's run; the app logs it.
//!
//! | Tally | Opens | Counts | Closes |
//! |---|---|---|---|
//! | a declaration's ([`Declaration`]) | a declaration that changed the policy's UI (one still open takes the next as its own) | the windows mapped then with the insets they show; the configures the decorations sent them for new insets; the revisions those configures settled, the timed out among them; each window's apart, those of a window that unmaps or goes before it closes left out | none of its windows is to be laid out, waits for a layout, a configure or a hand-over's answer: [`DeclarationSettled`] |
//! | a window's configures ([`Configures`]) | a configure of its own states or one its decoration asked for | the configures of its states; every configure | the revision they wait with settles: [`ConfigureSettled`] |
//! | a switch ([`Switched`]) | — | — | a window's shown revision is of the same tree as before in another combination |

use std::collections::BTreeMap;

use koke_ui::Insets;

use crate::wm::WindowId;

/// A declaration's tally as it closed.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DeclarationSettled {
    /// The declarations that changed the policy's UI while it was open (1: one alone).
    pub(crate) declarations: u32,
    /// The windows mapped at its first declaration (and still mapped as it closed).
    pub(crate) windows: u32,
    /// Those of them whose shown insets are other than at its first declaration.
    pub(crate) insets_changed: u32,
    /// The configures their decorations' new insets asked for, sent (of the windows it
    /// counts).
    pub(crate) configures: u32,
    /// The revisions those configures settled.
    pub(crate) settled: u32,
    /// Those settled at their configure's timeout, not at a commit.
    pub(crate) timed_out: u32,
}

/// A declaration's tally while it is open (the module's first row): each window's counts
/// apart, so that a window that unmaps or goes while it is open takes its configures and
/// revisions out with it (J-5088 (2)).
#[derive(Clone, Debug)]
pub(crate) struct Declaration {
    declarations: u32,
    windows: BTreeMap<WindowId, Counted>,
}

/// One window's part of a declaration's tally.
#[derive(Copy, Clone, Debug)]
struct Counted {
    /// The insets it showed at the declaration.
    before: Insets,
    configures: u32,
    settled: u32,
    timed_out: u32,
}

impl Declaration {
    /// Opened by a declaration, with the windows mapped and the insets they show.
    pub(crate) fn open(windows: impl IntoIterator<Item = (WindowId, Insets)>) -> Self {
        Self {
            declarations: 1,
            windows: windows
                .into_iter()
                .map(|(window, before)| {
                    let counted = Counted {
                        before,
                        configures: 0,
                        settled: 0,
                        timed_out: 0,
                    };
                    (window, counted)
                })
                .collect(),
        }
    }

    /// Another declaration changed the policy's UI while it is open.
    pub(crate) fn again(&mut self) {
        self.declarations += 1;
    }

    /// The windows it counts.
    pub(crate) fn windows(&self) -> impl Iterator<Item = WindowId> + '_ {
        self.windows.keys().copied()
    }

    /// `window`'s decoration sent the configure its new insets asked for.
    pub(crate) fn configured(&mut self, window: WindowId) {
        if let Some(counted) = self.windows.get_mut(&window) {
            counted.configures += 1;
        }
    }

    /// `window`'s revision of `settled` (the configures it waited with) is shown.
    pub(crate) fn settled(&mut self, settled: &ConfigureSettled) {
        if let Some(counted) = self.windows.get_mut(&settled.window)
            && settled.configures > settled.states
        {
            counted.settled += 1;
            if settled.timed_out {
                counted.timed_out += 1;
            }
        }
    }

    /// `window` unmapped: it is not counted, nor its configures and revisions.
    pub(crate) fn unmapped(&mut self, window: WindowId) {
        self.windows.remove(&window);
    }

    /// The tally as it closes, the windows showing the insets `now` gives (none: gone, and
    /// not counted).
    pub(crate) fn close(self, now: impl Fn(WindowId) -> Option<Insets>) -> DeclarationSettled {
        let mut tally = DeclarationSettled {
            declarations: self.declarations,
            ..DeclarationSettled::default()
        };
        for (window, counted) in self.windows {
            let Some(now) = now(window) else {
                continue;
            };
            tally.windows += 1;
            if now != counted.before {
                tally.insets_changed += 1;
            }
            tally.configures += counted.configures;
            tally.settled += counted.settled;
            tally.timed_out += counted.timed_out;
        }
        tally
    }
}

/// A window's configures as the revision they waited with settled.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct ConfigureSettled {
    /// The window.
    pub(crate) window: WindowId,
    /// The configures of its own states (a window state, its decoration's mode).
    pub(crate) states: u32,
    /// Every configure (those of its states and those its decoration's insets asked for).
    pub(crate) configures: u32,
    /// The last of them settled at its timeout, not at a commit.
    pub(crate) timed_out: bool,
}

/// A window's configures until the revision they wait with settles (the module's second
/// row).
#[derive(Copy, Clone, Debug, Default)]
pub(crate) struct Configures {
    states: u32,
    configures: u32,
    timed_out: bool,
}

impl Configures {
    /// A configure of the window's own states went out.
    pub(crate) fn of_states(&mut self) {
        self.states += 1;
        self.configures += 1;
        self.timed_out = false;
    }

    /// The configure its decoration's new insets asked for went out.
    pub(crate) fn of_insets(&mut self) {
        self.configures += 1;
        self.timed_out = false;
    }

    /// The configure waited on timed out.
    pub(crate) fn timed_out(&mut self) {
        self.timed_out = true;
    }

    /// `window`'s revision they waited with is shown: what they were, counted from nothing
    /// again (none if no configure went out).
    pub(crate) fn settle(&mut self, window: WindowId) -> Option<ConfigureSettled> {
        let Self {
            states,
            configures,
            timed_out,
        } = std::mem::take(self);
        (configures > 0).then_some(ConfigureSettled {
            window,
            states,
            configures,
            timed_out,
        })
    }
}

/// A window's shown revision switched its tree's combination (an atom's change, drawn without
/// the host).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Switched {
    /// The window.
    pub(crate) window: WindowId,
    /// The combination before and now.
    pub(crate) from: u8,
    pub(crate) to: u8,
}

#[cfg(test)]
mod tests;
