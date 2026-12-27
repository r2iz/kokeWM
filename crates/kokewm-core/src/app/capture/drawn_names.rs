// SPDX-License-Identifier: GPL-3.0-or-later
//! What a window was called as its contents were drawn (ADR-045 decision 5). A client says a
//! title at any time, and draws what goes with it later: until a new buffer comes to a surface
//! of the window's tree, what the window shows goes by its former names.

use std::cell::RefCell;

use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::compositor::{BufferAssignment, SurfaceAttributes, SurfaceData, with_states};
use smithay::wayland::shell::xdg::XdgToplevelSurfaceData;

/// What a client calls one of its windows.
#[derive(Clone, Debug)]
pub(super) struct Names {
    pub(super) app_id: String,
    pub(super) title: String,
}

impl Names {
    fn are(&self, (app_id, title): (&str, &str)) -> bool {
        self.app_id == app_id && self.title == title
    }

    fn of((app_id, title): (&str, &str)) -> Self {
        Self {
            app_id: app_id.to_owned(),
            title: title.to_owned(),
        }
    }
}

/// The names toplevel `root`'s contents were drawn under, kept with its surface.
#[derive(Debug, Default)]
struct DrawnUnder(RefCell<Option<Names>>);

/// Whether the commit of `surface` that applied attached a new buffer. Its handler takes it.
pub(super) fn has_new_buffer(surface: &WlSurface) -> bool {
    with_states(surface, |states| {
        matches!(
            (states.cached_state.get::<SurfaceAttributes>())
                .current()
                .buffer,
            Some(BufferAssignment::NewBuffer(_))
        )
    })
}

/// The names that count for what toplevel `root` shows: what its client says now, and what it
/// said as the contents were drawn. None for a surface that is no toplevel.
pub(super) fn counting(root: &WlSurface) -> Vec<Names> {
    with_states(root, |states| {
        let drawn_under = states
            .data_map
            .get::<DrawnUnder>()
            .and_then(|names| names.0.borrow().clone());
        read_said(states, Names::of)
            .into_iter()
            .chain(drawn_under)
            .collect()
    })
}

/// A new buffer came to the tree of toplevel `root`: its contents go by what its client says
/// now (most say nothing new: nothing is copied for them). Returns the names they went by until
/// now, if those were others.
pub(super) fn drawn_anew(root: &WlSurface) -> Option<Names> {
    with_states(root, |states| {
        states.data_map.insert_if_missing(DrawnUnder::default);
        let mut names = states.data_map.get::<DrawnUnder>()?.0.borrow_mut();
        let new = read_said(states, |said| {
            let known = names.as_ref().is_some_and(|names| names.are(said));
            (!known).then(|| Names::of(said))
        });
        names.replace(new??)
    })
}

/// What the client of a toplevel says its app ID and its title are now, as `read` takes them;
/// `None` for a surface that is no toplevel.
fn read_said<R>(states: &SurfaceData, read: impl FnOnce((&str, &str)) -> R) -> Option<R> {
    let data = states.data_map.get::<XdgToplevelSurfaceData>()?;
    let data = data.lock().ok()?;
    Some(read((
        data.app_id.as_deref().unwrap_or_default(),
        data.title.as_deref().unwrap_or_default(),
    )))
}
