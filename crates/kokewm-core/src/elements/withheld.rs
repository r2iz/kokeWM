// SPDX-License-Identifier: GPL-3.0-or-later
//! What the captures are not shown of a scene (ADR-045 decision 3): the windows, panels and
//! ghosts drawn as black in a scene composed for the captures alone, never in one a display
//! shows.
//!
//! The black takes the place of the elements a root is drawn with ([`blacked_out`]), whatever
//! they are: its surfaces, a layer of them, a thumbnail, a snapshot, the pieces of its
//! decoration. None of their textures is an element of such a scene, so that nothing in it (a
//! glass in front, a lens) can show a pixel of them.

use koke_geom::OutputFrame;
use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::ImportAll;
use smithay::backend::renderer::element::solid::SolidColorRenderElement;
use smithay::backend::renderer::element::{Element as _, Id, Kind};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::desktop::Window;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Physical, Rectangle};

use super::effect::{EffectRenderer, SnapshotKey};
use super::scene::{EffectNamespace, OutputElement, SceneWindow};
use crate::capture::Audience;
use crate::geom_bridge::{rect_to_smithay, render_scale_to_smithay};
use crate::output::capture::CaptureEncode;

/// The roots of a scene that are drawn as black: surface trees (a window's with its popups, a
/// panel's, a drag's icon, an input method's popup) and closed windows' snapshots.
#[derive(Clone, Debug, Default)]
pub(crate) struct Withheld {
    roots: Vec<WlSurface>,
    ghosts: Vec<SnapshotKey>,
}

/// The captures of one audience that are not shown all of a scene.
#[derive(Clone, Debug)]
pub(crate) struct RedactedCaptures {
    pub(crate) audience: Audience,
    pub(crate) withheld: Withheld,
    pub(crate) captures: Vec<CaptureEncode>,
}

impl Withheld {
    /// Withholds the tree of `root`, and the popups of a window or a panel.
    pub(crate) fn root(&mut self, root: WlSurface) {
        self.roots.push(root);
    }

    /// Withholds the ghost drawn from the snapshot `key`.
    pub(crate) fn ghost(&mut self, key: SnapshotKey) {
        self.ghosts.push(key);
    }

    /// Whether it withholds something `other` does not.
    pub(crate) fn exceeds(&self, other: &Self) -> bool {
        self.roots.iter().any(|root| !other.hides_tree(root))
            || self.ghosts.iter().any(|ghost| !other.hides_ghost(*ghost))
    }

    /// Whether the scene is drawn as it is.
    pub(crate) fn is_empty(&self) -> bool {
        self.roots.is_empty() && self.ghosts.is_empty()
    }

    pub(super) fn hides_tree(&self, root: &WlSurface) -> bool {
        self.roots.contains(root)
    }

    pub(super) fn hides_window(&self, window: &Window) -> bool {
        (window.toplevel()).is_some_and(|toplevel| self.hides_tree(toplevel.wl_surface()))
    }

    pub(super) fn hides_ghost(&self, key: SnapshotKey) -> bool {
        self.ghosts.contains(&key)
    }
}

/// `elements` (of one withheld root on `out`, front to back) as opaque black over the place of
/// each, named apart from them in `effects`: one that comes to be shown, or to be black, is
/// damage. The glasses and the shadows among them are left out, and so is what is transparent.
///
/// `frame`: the window's box ([`frame_box`]). What reaches around it is the shadow its client
/// draws with its content: only the box is black.
pub(super) fn blacked_out<R>(
    elements: Vec<OutputElement<R>>,
    frame: Option<Rectangle<i32, Physical>>,
    out: &OutputFrame,
    effects: EffectNamespace,
) -> Vec<OutputElement<R>>
where
    R: EffectRenderer + ImportAll,
    R::TextureId: Clone + 'static,
{
    let scale = render_scale_to_smithay(out.scale());
    elements
        .into_iter()
        .filter(|e| !e.is_glass() && !e.is_shadow() && e.alpha() > 0.0)
        .map(|e| {
            let place = e.geometry(scale);
            let place = frame.filter(|f| place.contains_rect(*f)).unwrap_or(place);
            black(effects.withheld(e.id()), place)
        })
        .collect()
}

/// Where the frame of window `w` is on `out`: its client's box, or where fx draws its frame,
/// upright. `None` for a window with a decoration at rest (no surface of its client reaches
/// around it) and for one that is turned or bent.
pub(super) fn frame_box(w: &SceneWindow, out: &OutputFrame) -> Option<Rectangle<i32, Physical>> {
    match &w.visual {
        None if w.decoration.is_some() => None,
        None => w.client_geometry(w.tree_origin(out).ok()?, out.scale()),
        Some(visual) => {
            let upright = visual.tilt.is_flat()
                && visual.rotation == 0.0
                && visual.mesh.is_none()
                && visual.squeeze.is_none();
            let drawn = upright.then(|| out.rect_to_physical(visual.drawn))?;
            drawn.ok().map(rect_to_smithay)
        }
    }
}

fn black<R>(id: Id, place: Rectangle<i32, Physical>) -> OutputElement<R>
where
    R: EffectRenderer + ImportAll,
    R::TextureId: Clone + 'static,
{
    SolidColorRenderElement::new(
        id,
        place,
        CommitCounter::default(),
        Color32F::BLACK,
        Kind::Unspecified,
    )
    .into()
}
