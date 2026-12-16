// SPDX-License-Identifier: GPL-3.0-or-later
//! The toplevels as a taskbar's wlr-foreign-toplevel handles show them (m6-plan 3 の 5–9,
//! 13, 4.4; ADR-030 decisions 6–9): what one handle is told of its toplevel ([`Told`]), and
//! the events that bring a handle from what it was told to what the toplevel is now
//! ([`tell`]), ending with one `done`.
//!
//! - A handle is told the title and app_id the toplevel list tells (the same strings), the
//!   outputs a taskbar shows the toplevel on (`ToplevelInfo::shell_outputs`: a minimized
//!   window and one hidden by its group or the policy stay on their own output's bar), its
//!   state (maximized, minimized, activated, fullscreen; hidden by the policy is none of
//!   them), and its parent.
//! - What its version cannot be told ([`Reach`]) is left out, so that a change of it alone
//!   sends nothing.
//! - A new handle is told everything it can be (its parent only when it has one), then
//!   `done`; a handle whose toplevel changed is told what changed (the outputs it left
//!   before those it entered), then `done`; nothing, if nothing it can be told changed.
//!
//! The rectangles taskbars show the toplevels in, the squeezimize's targets, are
//! [`rectangles`]'s.

pub(crate) mod rectangles;
pub(crate) mod taskbars;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;

use crate::input::OutputId;
use crate::wm::export::{ExportId, ToplevelInfo};

/// What a handle can be told, by its version.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Reach {
    /// The fullscreen state (version 2 on).
    pub(crate) fullscreen: bool,
    /// The parent (version 3 on).
    pub(crate) parent: bool,
}

/// A toplevel's state as a handle is told it.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct States {
    pub(crate) maximized: bool,
    pub(crate) minimized: bool,
    /// It has the policy's window focus.
    pub(crate) activated: bool,
    pub(crate) fullscreen: bool,
}

/// A toplevel as one handle is told it.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Told {
    pub(crate) title: String,
    pub(crate) app_id: String,
    pub(crate) outputs: BTreeSet<OutputId>,
    pub(crate) state: States,
    pub(crate) parent: Option<ExportId>,
}

impl std::fmt::Debug for Told {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Told")
            .field("title", &format_args!("<{} bytes>", self.title.len()))
            .field("app_id", &self.app_id)
            .field("outputs", &self.outputs)
            .field("state", &self.state)
            .field("parent", &self.parent)
            .finish()
    }
}

impl Told {
    /// What a handle that reaches `reach` is told of `toplevel`.
    pub(crate) fn of(toplevel: &ToplevelInfo, reach: Reach) -> Self {
        let state = toplevel.state;
        Self {
            title: toplevel.title.clone(),
            app_id: toplevel.app_id.clone(),
            outputs: toplevel.shell_outputs.clone(),
            state: States {
                maximized: state.maximized,
                minimized: state.minimized,
                activated: state.focused,
                fullscreen: state.fullscreen && reach.fullscreen,
            },
            parent: toplevel.parent.filter(|_| reach.parent),
        }
    }
}

/// One event of a handle.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Tell {
    Title(String),
    AppId(String),
    /// `output_enter` (on each of the client's `wl_output`s of the output).
    Enter(OutputId),
    /// `output_leave`.
    Leave(OutputId),
    State(States),
    Parent(Option<ExportId>),
    Done,
}

impl std::fmt::Debug for Tell {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Title(title) => write!(f, "Title(<{} bytes>)", title.len()),
            Self::AppId(app_id) => f.debug_tuple("AppId").field(app_id).finish(),
            Self::Enter(output) => f.debug_tuple("Enter").field(output).finish(),
            Self::Leave(output) => f.debug_tuple("Leave").field(output).finish(),
            Self::State(state) => f.debug_tuple("State").field(state).finish(),
            Self::Parent(parent) => f.debug_tuple("Parent").field(parent).finish(),
            Self::Done => f.write_str("Done"),
        }
    }
}

/// The events that bring a handle told `before` (`None`: a new handle) to `now` (see the
/// module documentation).
pub(crate) fn tell(before: Option<&Told>, now: &Told) -> Vec<Tell> {
    let mut events = Vec::new();
    let Some(before) = before else {
        events.push(Tell::Title(now.title.clone()));
        events.push(Tell::AppId(now.app_id.clone()));
        events.extend(now.outputs.iter().copied().map(Tell::Enter));
        events.push(Tell::State(now.state));
        events.extend(now.parent.map(|parent| Tell::Parent(Some(parent))));
        events.push(Tell::Done);
        return events;
    };
    if before.title != now.title {
        events.push(Tell::Title(now.title.clone()));
    }
    if before.app_id != now.app_id {
        events.push(Tell::AppId(now.app_id.clone()));
    }
    events.extend(
        before
            .outputs
            .difference(&now.outputs)
            .copied()
            .map(Tell::Leave),
    );
    events.extend(
        now.outputs
            .difference(&before.outputs)
            .copied()
            .map(Tell::Enter),
    );
    if before.state != now.state {
        events.push(Tell::State(now.state));
    }
    if before.parent != now.parent {
        events.push(Tell::Parent(now.parent));
    }
    if !events.is_empty() {
        events.push(Tell::Done);
    }
    events
}
