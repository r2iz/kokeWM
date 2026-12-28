// SPDX-License-Identifier: GPL-3.0-or-later
//! What a window was called as its contents were drawn (ADR-045 decision 5). A client says a
//! title at any time, and draws what goes with it later: until a new buffer comes to a surface
//! of the window's tree, what the window shows goes by its former names.
//!
//! A picture taken without drawing (a ghost's, a crossfade's) may show a surface as it was
//! last drawn, before its latest buffer: each surface keeps the names of both.

use std::cell::RefCell;
use std::sync::Arc;

use smithay::desktop::Window;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::compositor::{
    BufferAssignment, SurfaceAttributes, SurfaceData, TraversalAction, with_states,
    with_surface_tree_downward,
};
use smithay::wayland::shell::xdg::XdgToplevelSurfaceData;

use crate::capture::{AllNames, Names};
use crate::vk_smithay::renderer::snapshots::LastImport;

impl Names {
    fn are(&self, (app_id, title): (&str, &str)) -> bool {
        self.app_id == app_id && self.title == title
    }

    fn of((app_id, title): (&str, &str)) -> Self {
        Self::new(app_id, title)
    }
}

/// The names toplevel `root`'s contents were drawn under, kept with its surface.
#[derive(Debug, Default)]
struct DrawnUnder(RefCell<Option<Arc<Names>>>);

/// The names the buffers of one surface of a toplevel's tree came under, kept with it.
#[derive(Debug, Default)]
struct CameUnder(RefCell<Buffers>);

#[derive(Debug, Default)]
struct Buffers {
    latest: Option<Arc<Names>>,
    /// The one a frame last drew before the latest.
    drawn: Option<Arc<Names>>,
}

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
pub(super) fn counting(root: &WlSurface) -> Vec<Arc<Names>> {
    with_states(root, |states| {
        let drawn_under = states
            .data_map
            .get::<DrawnUnder>()
            .and_then(|names| names.0.borrow().clone());
        let others = read_said(states, |said| {
            let known = drawn_under.as_ref().is_some_and(|names| names.are(said));
            (!known).then(|| Arc::new(Names::of(said)))
        });
        others.flatten().into_iter().chain(drawn_under).collect()
    })
}

/// The names that count for what `window` shows ([`counting`]): a picture of it keeps them.
pub(in crate::app) fn names_shown(window: &Window) -> AllNames {
    let toplevel = window.toplevel();
    toplevel.map_or_else(AllNames::default, |toplevel| {
        counting(toplevel.wl_surface()).into()
    })
}

/// The names under which what a renderer still holds of toplevel `root` was drawn, of the
/// surfaces whose latest buffers no frame drew.
pub(super) fn left_behind(root: &WlSurface) -> Vec<Arc<Names>> {
    let mut names: Vec<Arc<Names>> = Vec::new();
    with_surface_tree_downward(
        root,
        (),
        |_, _, ()| TraversalAction::DoChildren(()),
        |_, states, ()| {
            if let Some(came) = states.data_map.get::<CameUnder>()
                && let Some(drawn) = &came.0.borrow().drawn
                && !names.contains(drawn)
                && LastImport::is_behind(states)
            {
                names.push(drawn.clone());
            }
        },
        |_, _, ()| true,
    );
    names
}

/// A new buffer came to `surface`, of the tree of toplevel `root`: the window's contents go by
/// what its client says now. Returns the names they went by until now, if those were others.
/// To call before the buffer is taken.
pub(super) fn drawn_anew(surface: &WlSurface, root: &WlSurface) -> Option<Arc<Names>> {
    let former = named_anew(root);
    let now = with_states(root, |states| {
        (states.data_map.get::<DrawnUnder>()).and_then(|names| names.0.borrow().clone())
    });
    with_states(surface, |states| {
        states.data_map.insert_if_missing(CameUnder::default);
        if let Some(came) = states.data_map.get::<CameUnder>() {
            let mut buffers = came.0.borrow_mut();
            let latest = std::mem::replace(&mut buffers.latest, now);
            if !LastImport::is_behind(states) {
                buffers.drawn = latest;
            }
        }
    });
    former
}

/// Toplevel `root`'s contents go by what its client says now (most say nothing new: nothing is
/// copied for them). Returns the names they went by until now, if those were others.
fn named_anew(root: &WlSurface) -> Option<Arc<Names>> {
    with_states(root, |states| {
        states.data_map.insert_if_missing(DrawnUnder::default);
        let mut names = states.data_map.get::<DrawnUnder>()?.0.borrow_mut();
        let new = read_said(states, |said| {
            let known = names.as_ref().is_some_and(|names| names.are(said));
            (!known).then(|| Arc::new(Names::of(said)))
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
