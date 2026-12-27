// SPDX-License-Identifier: GPL-3.0-or-later
//! What the plane policy reads of the pointer's cursor (m5a-plan C1, m5a-tables 2.2): the
//! facts of the cursor an output's next frame shows, from its scene snapshot. Whether the
//! cursor is offered to the cursor plane is the plane policy's (`output::planes`); the
//! cursor's element offers it (`elements::cursor`). A cursor of the policy's that replaces
//! the plain one is `CursorFacts::Policy` (m6-plan 4.8, [`scene_cursor_facts`]).
use koke_color::{ScanoutBlock, ScanoutEligibility};
use koke_geom::{OutputPhysical, Scale120, Size};
use smithay::backend::allocator::Buffer as _;
use smithay::backend::renderer::buffer_dimensions;
use smithay::backend::renderer::utils::RendererSurfaceStateUserData;
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_shm;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::compositor::{
    SurfaceData, TraversalAction, with_states, with_surface_tree_downward,
};
use smithay::wayland::{dmabuf, shm};

use crate::app::color::scanout_eligibility;
use crate::elements::scene::{SceneCursor, SceneCursorDecoration, SceneSnapshot};
use crate::output::planes::{CursorBuffer, CursorFacts};

/// What the plane policy reads of `cursor`, the cursor an output's next frame shows (its
/// scene snapshot's), at the output's `scale` (m5a-tables 2.2): `Hidden` without one (or for
/// a surface tree with no buffer), a theme image's size (made for the output, one texel per
/// physical pixel), or a cursor surface tree's shape and the buffer of its surface, with
/// whether that buffer may bypass composition as it is (ADR-029 decision 27).
pub(crate) fn cursor_facts(cursor: Option<&SceneCursor>, scale: Scale120) -> CursorFacts {
    match cursor {
        None => CursorFacts::Hidden,
        Some(SceneCursor::Image(image)) => {
            Size::new(image.size.w(), image.size.h()).map_or(CursorFacts::Hidden, |size| {
                CursorFacts::Theme {
                    size,
                    binary_alpha: false,
                }
            })
        }
        Some(SceneCursor::Surface(tree)) => surface_facts(&CursorTree::read(&tree.surface), scale),
    }
}

/// What the plane policy reads of the cursor of `scene`'s frame at the output's `scale`: a
/// cursor of the policy's that is there without the plain one (m6-plan 4.8), else the plain
/// cursor's facts ([`cursor_facts`]).
pub(crate) fn scene_cursor_facts(scene: &SceneSnapshot, scale: Scale120) -> CursorFacts {
    match scene.policy_cursor_alone() {
        Some(cursor) => policy_facts(cursor, scale),
        None => cursor_facts(scene.cursor.as_ref(), scale),
    }
}

/// The facts of `decoration`, a cursor of the policy's without the plain one, at the output's
/// `scale`: the size of its picture, and the size it shows at. A tree's picture is
/// made at the scale; a declared image's at its own, stretched on an output of another.
fn policy_facts(decoration: &SceneCursorDecoration, scale: Scale120) -> CursorFacts {
    let picture = decoration.picture.size;
    let sizes = Size::new(picture.w(), picture.h())
        .and_then(|picture_size| Ok((picture_size, decoration.shown_size(scale)?)));
    sizes.map_or(CursorFacts::Hidden, |(picture_size, shown_size)| {
        CursorFacts::Policy {
            picture_size,
            shown_size,
        }
    })
}

/// What [`cursor_facts`] reads of a cursor surface tree.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct CursorTree {
    /// How many of its surfaces have a buffer.
    pub(super) mapped: usize,
    /// The buffer of the first of them (the tree's root when it has one).
    pub(super) buffer: Option<TreeBuffer>,
}

/// A buffer of a cursor surface tree.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(super) struct TreeBuffer {
    pub(super) kind: CursorBuffer,
    /// Whether it may bypass composition as it is (`app::color::scanout_eligibility`).
    pub(super) color: ScanoutEligibility,
    /// Its size in buffer pixels, as the client made it (before its buffer transform).
    pub(super) size: Size<i32, OutputPhysical>,
    /// The size its surface shows at, in logical pixels.
    pub(super) shown: (i32, i32),
}

impl CursorTree {
    /// The tree of the cursor surface `surface`.
    fn read(surface: &WlSurface) -> Self {
        let mut surfaces = Vec::new();
        with_surface_tree_downward(
            surface,
            (),
            |_, _, ()| TraversalAction::DoChildren(()),
            |surface, _, ()| surfaces.push(surface.clone()),
            |_, _, ()| true,
        );
        let mut buffers = surfaces.iter().filter_map(TreeBuffer::of);
        let buffer = buffers.next();
        Self {
            mapped: usize::from(buffer.is_some()) + buffers.count(),
            buffer,
        }
    }
}

impl TreeBuffer {
    /// The buffer of `surface`, if it has one Smithay knows the size of.
    fn of(surface: &WlSurface) -> Option<Self> {
        with_states(surface, |states| {
            let data = states.data_map.get::<RendererSurfaceStateUserData>()?;
            let state = data.lock().ok()?;
            let buffer = state.buffer()?;
            let size = buffer_dimensions(buffer)?;
            let view = state.view()?;
            let kind = buffer_kind(buffer);

            Some(Self {
                kind,
                color: buffer_color(states, buffer),
                size: Size::new(size.w, size.h).ok()?,
                shown: (view.dst.w, view.dst.h),
            })
        })
    }
}

/// Whether `buffer`, shown by the surface of `states`, may bypass composition as it is: a
/// buffer of no format (a single-pixel buffer) may not.
fn buffer_color(states: &SurfaceData, buffer: &WlBuffer) -> ScanoutEligibility {
    let fourcc =
        shm::with_buffer_contents(buffer, |_, _, data| shm::shm_format_to_fourcc(data.format))
            .ok()
            .flatten()
            .or_else(|| dmabuf::get_dmabuf(buffer).ok().map(|d| d.format().code));
    fourcc.map_or(ScanoutEligibility::Ineligible(ScanoutBlock::Format), |f| {
        scanout_eligibility(states, f)
    })
}

/// The kind of `buffer` as a cursor plane cares: shm ARGB8888 is the one format Smithay
/// copies into a cursor plane's buffer; a buffer neither shm nor dmabuf (a single-pixel
/// buffer) is copied no more than shm of another format.
fn buffer_kind(buffer: &WlBuffer) -> CursorBuffer {
    match shm::with_buffer_contents(buffer, |_, _, data| data.format) {
        Ok(wl_shm::Format::Argb8888) => CursorBuffer::ShmArgb8888,
        Ok(_) => CursorBuffer::ShmOther,
        Err(_) if dmabuf::get_dmabuf(buffer).is_ok() => CursorBuffer::Dmabuf,
        Err(_) => CursorBuffer::ShmOther,
    }
}

/// The facts of a cursor surface tree at `scale`: its shape, its buffer's kind and size, and
/// the size its surface shows at, in physical pixels. A buffer shown other than whole and
/// upright (a viewport's crop, a buffer transform) at its own size is not told apart here:
/// its element offers the plane no storage (`elements::cursor`), so that the plane does
/// not take it (J-1723).
pub(super) fn surface_facts(tree: &CursorTree, scale: Scale120) -> CursorFacts {
    let Some(buffer) = tree.buffer else {
        return CursorFacts::Hidden;
    };
    let physical = |v: i32| scale.logical_edge_to_physical(v).ok();
    let shown = physical(buffer.shown.0)
        .zip(physical(buffer.shown.1))
        .and_then(|(w, h)| Size::new(w, h).ok());
    let Some(shown_size) = shown else {
        return CursorFacts::Hidden;
    };
    CursorFacts::Surface {
        tree: tree.mapped > 1,
        buffer: buffer.kind,
        color: buffer.color,
        binary_alpha: false,
        buffer_size: buffer.size,
        shown_size,
    }
}
