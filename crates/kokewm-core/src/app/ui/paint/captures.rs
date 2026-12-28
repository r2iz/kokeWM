// SPDX-License-Identifier: GPL-3.0-or-later
//! The decorations of window shares (judgment-log 144.3): the pieces a share that shows a
//! window's frame (`[capture] window_decoration = "frame"`, `app::capture::area`) draws the
//! window with in its layer (`app::window_layers::decorated`), made for the shares.
//!
//! | | |
//! |---|---|
//! | from what | the window's current revision ([`UiPaint::pieces_over`]), never an output frame's latest pieces (they record no revision: a change while no output draws the window would leave a share on stale pieces; and they may hold shader fills' textures: Codex's F3 and F7 of the plan) |
//! | where | on an output of the share's scale (the window's own first, else the first in the table at that scale; none: [`Undressed::OtherScale`]), the window's surface tree's origin where its geometry's corner rests, snapped on that output (its corner when the window's place does not fit the output's coordinates); the pieces move into the tree's space by whole px, so the place does not change them |
//! | texts | the shares' own text holders at the share's scale (`TextViewer::Share`; judgment-log 144.7): a share asks at another time than the screen (now, the screen at its frame's target time), and the two never replace each other's pending raster; a raster of the same key is one for both; the holders go once no share of the window's frame at that scale lives (`UiPaint::follow_frame_shares`) |
//! | with | the playback's motion now; no aero frame (a glass is left out and its tint drawn: a share's layer has no backdrop, and a blur would show what lies behind the window) |
//! | without | every shader fill (a shader-filled node draws nothing in a share, whether it reads the backdrop or not: its cache texture may still hold a backdrop's pixels) and every shape's shadow (the share's painter draws none, `UiDraw::draws_shadows`: cut inside the frame as outside it, before they take a draw operation; a text's shadow stays) |
//! | how often | once per loop per window and scale ([`SharePieces`]), for every share of the window at that scale in the loop, within one budget of draw operations for all of them |
//!
//! A share is dressed in them only when the window's surfaces need no adaptation (checked
//! first: the pieces of another window are never made) and they draw something in an image
//! ([`dressing`]: the bent layer's and the cards' rule); otherwise it shows the window's own
//! surfaces at the frame's size ([`Undressed`]).
//!
//! A window's screenshot is the other user of these pieces ([`window_pieces`] for its own
//! viewer, at a spot found as a share's: `app::ui::paint::shots`, judgment-log 149.5).

use std::fmt;
use std::rc::Rc;

use koke_geom::{GlobalLogical, OutputFrame, Point, Scale120};
use smithay::desktop::Window;

use super::cards::CardPieces;
use super::decorations::UiPaint;
use super::frames::UiMotions;
use super::images::ImageCopy;
use crate::app::State;
use crate::app::color::planned_colors;
use crate::app::policy::images::ImageStore;
use crate::app::ui::text_cache::{TextViewer, UiTextureStore};
use crate::capture::Audience;
use crate::elements::effect::Radii;
use crate::elements::ui::{UiOps, UiPlace};
use crate::input::OutputId;
use crate::vk_smithay::texture::VkTexture;
use crate::wm::WindowId;

/// Why a share of a window's frame does not show the window's decoration: it shows the
/// window's own surfaces at the frame's size, transparent where none lies.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Undressed {
    /// No output has the share's scale (a decoration's texts are drawn at an output's).
    OtherScale,
    /// The draw path draws no decoration of the window.
    NoDecoration,
    /// Its place does not fit the output's coordinates.
    Unplaced,
    /// Its surfaces need color adaptation (one image cannot be adapted for its surfaces and
    /// not for its decoration).
    ManagedColor,
    /// Its decoration draws nothing in an image (glass alone).
    NothingDrawn,
    /// The renderer refused its layer an image: past the pool's budget, or past what the
    /// device draws (an edge past its largest image, a size past the coordinates).
    LayerRefused,
}

impl fmt::Display for Undressed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::OtherScale => "no output has the share's scale",
            Self::NoDecoration => "no decoration of it is drawn",
            Self::Unplaced => "its place does not fit the output's coordinates",
            Self::ManagedColor => "its surfaces need color adaptation",
            Self::NothingDrawn => "its decoration draws nothing in an image",
            Self::LayerRefused => "the renderer refused its layer an image",
        })
    }
}

/// The pieces a share of a window's frame is dressed in: those `make` makes if the window's
/// surfaces are `plain` (need no adaptation) and the pieces draw something in an image (the
/// bent layer's, the ghost's and the cards' rule: judgment-log 142, J-10764); else why not.
fn dressing<T>(
    plain: bool,
    make: impl FnOnce() -> Result<CardPieces<T>, Undressed>,
) -> Result<CardPieces<T>, Undressed> {
    if !plain {
        return Err(Undressed::ManagedColor);
    }
    let pieces = make()?;
    if pieces.draw_in_an_image() {
        Ok(pieces)
    } else {
        Err(Undressed::NothingDrawn)
    }
}

/// Where a share's (or a screenshot's) pieces are made: on output `output` (`out`), the
/// window's geometry's corner resting at `loc`. The output is named for the tests alone: the
/// share's texts have holders of their own (`TextViewer::Share`), not the output's.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ShareSpot {
    #[cfg(test)]
    output: OutputId,
    out: OutputFrame,
    loc: Point<f64, GlobalLogical>,
}

impl ShareSpot {
    /// The scale of the output the pieces are made on.
    #[cfg(test)]
    pub(crate) fn scale(&self) -> Scale120 {
        self.out.scale()
    }
}

/// The pieces of window `id`'s (`window`'s) frame made at `spot` for `viewer` (a share's, or a
/// screenshot's: see the module documentation), from `paint`'s decorations, `store`'s
/// generation and `images`, with `motions`' values, within `ops`, and how many of their
/// lookups drew nothing yet (`MadePieces::unready`); or why there are none.
#[allow(clippy::too_many_arguments)]
pub(super) fn window_pieces<T, S>(
    paint: &mut UiPaint<T>,
    images: &mut ImageStore<ImageCopy<T>>,
    store: &S,
    id: WindowId,
    window: &Window,
    spot: &ShareSpot,
    motions: &dyn UiMotions,
    ops: &mut UiOps,
    viewer: TextViewer,
) -> Result<(CardPieces<T>, usize), Undressed>
where
    T: Clone + 'static,
    S: UiTextureStore<Texture = T>,
{
    use crate::elements::scene::{tree_origin_at, ui_origin_at};

    let insets = paint.insets(id).ok_or(Undressed::NoDecoration)?;
    let out = &spot.out;
    let corner = out.logical_rect().to_f64().origin();
    let tree = tree_origin_at(window, spot.loc, out)
        .or_else(|_| tree_origin_at(window, corner, out))
        .map_err(|_| Undressed::Unplaced)?;
    let origin = ui_origin_at(window, tree, out, insets).map_err(|_| Undressed::Unplaced)?;
    let place = UiPlace {
        window: id,
        origin,
        scale: out.scale(),
    };
    let motion = motions.motion(id);
    let fading = motions.fading(id);
    let made = paint
        .pieces_over(
            id,
            &place,
            viewer,
            store,
            images,
            ops,
            motion.as_deref(),
            &fading,
            None,
            None,
            |radii, _| {
                let rect =
                    crate::elements::layer::client_geometry(window, tree, out.scale()).ok()?;
                Some(crate::elements::layer::ClientClip { rect, radii })
            },
        )
        .ok_or(Undressed::NoDecoration)?;
    let pieces = CardPieces::new(Rc::new(made.pieces), tree).with_client_radii(made.radii);
    Ok((pieces, made.unready))
}

/// The pieces the shares of one loop are dressed in, by window and scale: made once each,
/// within one budget of draw operations ([`UiOps::per_frame`]) for all of them.
#[derive(Debug)]
pub(crate) struct SharePieces<T> {
    made: Vec<(WindowId, Scale120, Result<CardPieces<T>, Undressed>)>,
    ops: UiOps,
}

impl<T> Default for SharePieces<T> {
    fn default() -> Self {
        Self {
            made: Vec::new(),
            ops: UiOps::per_frame(),
        }
    }
}

impl<T> SharePieces<T> {
    /// The pieces of `window`'s shares at `scale`: made by `make` (within the loop's budget)
    /// the first time they are asked for in the loop, the same ones after.
    fn of(
        &mut self,
        window: WindowId,
        scale: Scale120,
        make: impl FnOnce(&mut UiOps) -> Result<CardPieces<T>, Undressed>,
    ) -> Result<CardPieces<T>, Undressed> {
        if let Some((_, _, made)) = (self.made.iter()).find(|(w, s, _)| *w == window && *s == scale)
        {
            return made.clone();
        }
        let made = make(&mut self.ops);
        self.made.push((window, scale, made.clone()));
        made
    }
}

impl State {
    pub(crate) fn share_client_radii(&self, id: WindowId, scale: Scale120) -> Radii {
        if self
            .windows
            .get(id)
            .and_then(|record| self.scene_decoration(id, record.window()))
            .is_none()
        {
            return Radii::SQUARE;
        }
        let now = koke_time::Clock::now(&self.clock);
        let motions = self.ui.motions_at(now);
        let motion = motions.motion(id);
        self.ui_paint.client_radii(id, scale, motion.as_deref())
    }

    /// Where the pieces of `window`'s shares at `scale` are made: on the window's output if
    /// it has that scale, else on the first output of the table that has it, where the
    /// window's geometry's corner rests (shown or not; the output's corner if it is not
    /// placed). [`Undressed::OtherScale`] if no output has the scale.
    pub(super) fn share_spot(
        &self,
        window: WindowId,
        scale: Scale120,
    ) -> Result<ShareSpot, Undressed> {
        let of_scale = |output: OutputId| {
            self.outputs
                .get(output)
                .filter(|entry| entry.frame.scale() == scale)
                .map(|entry| (output, entry.frame))
        };
        let (_output, out) = self
            .output_of_window(window)
            .and_then(of_scale)
            .or_else(|| {
                (self.outputs.iter())
                    .find(|(_, entry)| entry.frame.scale() == scale)
                    .map(|(output, entry)| (output, entry.frame))
            })
            .ok_or(Undressed::OtherScale)?;
        let record = self.windows.get(window).ok_or(Undressed::NoDecoration)?;
        let loc = match self.windows.position(window) {
            Some(frame) => self.geometry_corner(record.window(), frame),
            None => out.logical_rect().to_f64().origin(),
        };
        Ok(ShareSpot {
            #[cfg(test)]
            output: _output,
            out,
            loc,
        })
    }

    /// The pieces a share of `window` at `scale` is dressed in this loop (made once in
    /// `shares` from `store`'s generation, with the playback's motion now), or why it is not
    /// dressed ([`dressing`]).
    pub(crate) fn share_dressing<S>(
        &mut self,
        shares: &mut SharePieces<VkTexture>,
        window: WindowId,
        scale: Scale120,
        store: &S,
    ) -> Result<CardPieces<VkTexture>, Undressed>
    where
        S: UiTextureStore<Texture = VkTexture>,
    {
        let now = koke_time::Clock::now(&self.clock);
        let plain = (self.windows.get(window))
            .is_some_and(|record| planned_colors().window(record.window()).is_plain());
        dressing(plain, || {
            shares.of(window, scale, |ops| {
                let spot = self.share_spot(window, scale)?;
                let of = (self.windows.get(window))
                    .ok_or(Undressed::NoDecoration)?
                    .window()
                    .clone();
                window_pieces(
                    &mut self.ui_paint,
                    self.policy.images_mut(),
                    store,
                    window,
                    &of,
                    &spot,
                    &self.ui.motions_at(now),
                    ops,
                    TextViewer::Share(scale),
                )
                .map(|(pieces, _)| pieces)
            })
        })
    }

    /// Whether the rules hide a text that the shares of `window` at `scale` are dressed in this
    /// loop ([`Self::share_dressing`]): a former title in it may still match one (ADR-045).
    pub(crate) fn share_hides_texts<S>(
        &mut self,
        shares: &mut SharePieces<VkTexture>,
        window: WindowId,
        scale: Scale120,
        store: &S,
    ) -> bool
    where
        S: UiTextureStore<Texture = VkTexture>,
    {
        if self.config().capture.hide.is_empty() {
            return false;
        }
        let made = self.share_dressing(shares, window, scale, store);
        made.is_ok_and(|made| self.texts_hidden_from(made.pieces(), Audience::Share))
    }
}

#[cfg(all(test, feature = "testkit"))]
mod tests;
