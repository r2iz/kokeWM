// SPDX-License-Identifier: GPL-3.0-or-later
//! The decorations of an overview's cards (judgment-log 142, K3): the pieces each window an
//! overview shows on a card or a cube face is drawn with on an output's frame. The decorated
//! layer holds them with its surfaces (`app::thumbnails`, `app::window_layers::decorated`).
//!
//! | A card's window | Its pieces |
//! |---|---|
//! | one the frame drew | the frame's own ([`UiPaint::latest_pieces`]: the same `Rc` and the surface tree's origin it drew them at), whatever its alpha in place |
//! | one it did not draw (another workspace's, a minimized or hidden one) | made now where the window rests on the output, around its frame rectangle, with the frame's motion; without an aero frame (no glass: its tint alone, as a layer draws it); with the frame's shader fills, but a fill that reads the backdrop draws its fallback (a card has no backdrop); within a share of draw operations of the cards' own (the windows' own pieces never go for them) |
//! | one kokeWM does not decorate (client-side, fullscreen, bare) | none |
//!
//! The frame makes them after its windows' pieces and before its shader fills are queued
//! (`State::queue_ui_fills`), so that its submission draws the fills' redraws a card asks for
//! (`app::ui::paint::frames`).

use std::rc::Rc;

use koke_geom::{GlobalLogical, OutputFrame, Point};
use smithay::desktop::Window;
use smithay::utils::{Physical, Point as SmithayPoint};

use super::decorations::UiPaint;
use super::fills::FillsFrame;
use super::frames::UiMotions;
use super::images::ImageCopy;
use crate::app::policy::images::ImageStore;
use crate::app::ui::text_cache::{TextViewer, UiTextureStore};
use crate::elements::declared::NodeContent;
use crate::elements::effect::Radii;
use crate::elements::scene::{SceneDecoration, SceneSnapshot, tree_origin_at, ui_origin_at};
use crate::elements::ui::{UiOps, UiPiece, UiPlace};
use crate::input::OutputId;
use crate::wm::WindowId;

/// The pieces a window's card is drawn with: front to back, where they lie on the output, and
/// the origin of the window's surface tree there (whole physical px), which they move from
/// into the card's image.
#[derive(Debug)]
pub(crate) struct CardPieces<T> {
    pieces: Rc<Vec<UiPiece<T>>>,
    tree: SmithayPoint<i32, Physical>,
    client_radii: Radii,
}

impl<T> Clone for CardPieces<T> {
    fn clone(&self) -> Self {
        Self {
            pieces: Rc::clone(&self.pieces),
            tree: self.tree,
            client_radii: self.client_radii,
        }
    }
}

impl<T> CardPieces<T> {
    /// `pieces`, made with the window's surface tree's origin at `tree` on the output.
    pub(crate) fn new(pieces: Rc<Vec<UiPiece<T>>>, tree: SmithayPoint<i32, Physical>) -> Self {
        Self {
            pieces,
            tree,
            client_radii: Radii::SQUARE,
        }
    }

    pub(crate) fn with_client_radii(mut self, radii: Radii) -> Self {
        self.client_radii = radii;
        self
    }

    pub(crate) fn client_radii(&self) -> Radii {
        self.client_radii
    }

    /// The pieces, front to back.
    pub(crate) fn pieces(&self) -> &Rc<Vec<UiPiece<T>>> {
        &self.pieces
    }

    /// Where the window's surface tree's origin was on the output.
    pub(crate) fn tree(&self) -> SmithayPoint<i32, Physical> {
        self.tree
    }

    /// Whether they draw something in an image ([`UiPiece::draws_in_an_image`]): anything
    /// but glass.
    pub(crate) fn draw_in_an_image(&self) -> bool {
        self.pieces.iter().any(UiPiece::draws_in_an_image)
    }
}

impl CardPieces<crate::vk_smithay::texture::VkTexture> {
    pub(crate) fn layer_decoration(
        &self,
    ) -> crate::app::window_layers::decorated::LayerDecoration<'_> {
        crate::app::window_layers::decorated::LayerDecoration {
            pieces: self.pieces(),
            tree: self.tree(),
            client_radii: self.client_radii(),
            capture: None,
        }
    }
}

/// The pieces of an output frame's cards, by window.
#[derive(Debug)]
pub(crate) struct CardDecorations<T> {
    cards: Vec<(WindowId, CardPieces<T>)>,
}

impl<T> Default for CardDecorations<T> {
    fn default() -> Self {
        Self { cards: Vec::new() }
    }
}

impl<T> CardDecorations<T> {
    /// The pieces of `window`'s card, if it has one.
    pub(crate) fn of(&self, window: WindowId) -> Option<&CardPieces<T>> {
        self.cards
            .iter()
            .find(|(id, _)| *id == window)
            .map(|(_, card)| card)
    }
}

/// Decorated windows on cards and cube faces, once each, in front-to-back order.
fn card_windows(scene: &SceneSnapshot) -> Vec<(WindowId, &Window, Point<f64, GlobalLogical>)> {
    let mut cards: Vec<(WindowId, &Window, Point<f64, GlobalLogical>)> = Vec::new();
    let mut add = |decoration: Option<&SceneDecoration>, window, loc| {
        if let Some(id) = decoration.map(|d| d.ui.window)
            && !cards.iter().any(|(seen, _, _)| *seen == id)
        {
            cards.push((id, window, loc));
        }
    };
    for node in scene.declared.iter().flat_map(|d| &d.nodes) {
        match &node.content {
            NodeContent::Thumbnails { windows, .. } => {
                for w in windows {
                    add(w.decoration.as_ref(), &w.window, w.loc);
                }
            }
            NodeContent::Face { windows, .. } => {
                for w in windows {
                    add(w.decoration.as_ref(), &w.window, w.loc);
                }
            }
        }
    }
    for face in scene.cube.iter().flat_map(|cube| &cube.faces) {
        for w in &face.windows {
            add(w.decoration.as_ref(), &w.window, w.loc);
        }
    }
    for w in scene.overview.iter().flat_map(|o| &o.windows) {
        add(w.decoration.as_ref(), &w.window, w.loc);
    }
    cards
}

/// The pieces of the cards of `scene` (output `output`'s frame, on `out`), from `paint`'s
/// decorations, `store`'s generation and `images`, with `motions`' values and `fills`' shader
/// fills, within `ops` (the cards' own share): see the module documentation.
#[allow(clippy::too_many_arguments)]
pub(crate) fn card_pieces<T, S>(
    paint: &mut UiPaint<T>,
    images: &mut ImageStore<ImageCopy<T>>,
    store: &S,
    output: OutputId,
    out: &OutputFrame,
    scene: &SceneSnapshot,
    motions: &dyn UiMotions,
    fills: Option<&FillsFrame<'_, T>>,
    ops: &mut UiOps,
) -> CardDecorations<T>
where
    T: Clone + 'static,
    S: UiTextureStore<Texture = T>,
{
    // A card has no backdrop: a fill that reads it draws its fallback.
    let without_backdrop = |key: &[u8; 32]| {
        fills
            .and_then(|frame| (frame.shaders)(key))
            .filter(|shader| !shader.backdrop)
    };
    let fills = fills.map(|frame| FillsFrame {
        store: frame.store,
        shaders: &without_backdrop,
        now: frame.now,
        output: frame.output,
    });
    let mut cards = CardDecorations::default();
    for (id, window, loc) in card_windows(scene) {
        if let Some(latest) = paint.latest_pieces(id, output) {
            let card = CardPieces::new(latest.pieces().clone(), latest.tree())
                .with_client_radii(latest.client_radii());
            cards.cards.push((id, card));
            continue;
        }
        let Some(insets) = paint.insets(id) else {
            continue;
        };
        let Ok(tree) = tree_origin_at(window, loc, out) else {
            continue;
        };
        let Ok(origin) = ui_origin_at(window, tree, out, insets) else {
            continue;
        };
        let place = UiPlace {
            window: id,
            origin,
            scale: out.scale(),
        };
        let motion = motions.motion(id);
        let fading = motions.fading(id);
        let made = paint.pieces_over(
            id,
            &place,
            TextViewer::Output(output),
            store,
            images,
            ops,
            motion.as_deref(),
            &fading,
            None,
            fills.as_ref(),
            |radii, _| {
                let rect =
                    crate::elements::layer::client_geometry(window, tree, out.scale()).ok()?;
                Some(crate::elements::layer::ClientClip { rect, radii })
            },
        );
        if let Some(made) = made {
            cards.cards.push((
                id,
                CardPieces::new(Rc::new(made.pieces), tree).with_client_radii(made.radii),
            ));
        }
    }
    cards
}

#[cfg(all(test, feature = "testkit"))]
mod tests;
