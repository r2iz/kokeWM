// SPDX-License-Identifier: GPL-3.0-or-later
//! xdg-toplevel-tag: what a client says a toplevel of its is, for a policy to tell its
//! windows apart by across restarts. A tag counts at the request, is cut to what the policy
//! contract tells, and goes when the window unmaps, as every attribute of a toplevel does
//! (`wm::ToplevelTag`). Smithay keeps the uncut text by surface too, past an unmap: nothing
//! reads it there.

#[cfg(all(test, feature = "testkit"))]
mod tests;

use koke_policy::check;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::XdgToplevel;
use smithay::wayland::xdg_toplevel_tag::XdgToplevelTagHandler;

use super::State;
use crate::wm::ToplevelTag;

impl XdgToplevelTagHandler for State {
    fn set_tag(&mut self, toplevel: XdgToplevel, tag: String) {
        let tag = check::clipped(&tag, check::MAX_TOPLEVEL_TAG);
        self.tag_toplevel(&toplevel, |said| tag.clone_into(&mut said.tag));
    }

    fn set_description(&mut self, toplevel: XdgToplevel, description: String) {
        let description = check::clipped(&description, check::MAX_TOPLEVEL_DESCRIPTION);
        self.tag_toplevel(&toplevel, |said| {
            description.clone_into(&mut said.description);
        });
    }
}

impl State {
    /// `change`s what the client of `toplevel` tagged its window with. The policy sees it with
    /// the next world, as it does a new title.
    fn tag_toplevel(&mut self, toplevel: &XdgToplevel, change: impl FnOnce(&mut ToplevelTag)) {
        let Some(id) = self.windows.iter().find_map(|(id, record)| {
            let of = record.window().toplevel()?;
            (of.xdg_toplevel() == toplevel).then_some(id)
        }) else {
            return;
        };
        let mut said = self.windows.toplevel_tag(id).cloned().unwrap_or_default();
        change(&mut said);
        let _known = self.windows.set_toplevel_tag(id, said);
    }
}
