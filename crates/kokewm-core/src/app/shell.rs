// SPDX-License-Identifier: GPL-3.0-or-later
//! What kokeWM tells taskbars and docks of its shell, and what they ask of it (m6-plan 4.4;
//! ADR-030): the pure models the shell protocols are told from.
//!
//! - [`heads`]: the heads as wlr-output-management tells them, the changes from one state
//!   of them to the next, and the configurations clients apply or test.
//! - [`workspace`]: the policy's groups as ext-workspace-v1's workspace groups and
//!   workspaces, the changes from one state of them to the next, and the commits of the
//!   activates taskbars ask for.
//! - [`toplevels`]: the toplevels as wlr-foreign-toplevel's handles show them, and the
//!   rectangles taskbars show them in (the squeezimize's targets).

pub(crate) mod heads;
pub(crate) mod toplevels;
pub(crate) mod workspace;
