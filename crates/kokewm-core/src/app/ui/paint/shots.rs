// SPDX-License-Identifier: GPL-3.0-or-later
//! The pieces a window's screenshot draws the window with (judgment-log 149.5): the share's
//! (`app::ui::paint::captures`), with text holders of its own, its shapes' shadows as it asks,
//! its own budget of draw operations, and how many of its lookups drew nothing yet.
//!
//! | | |
//! |---|---|
//! | dressed or not | [`State::shot_dress`], store-free: dressed only when the screen draws kokeWM's decoration for the window now (`State::scene_decoration`: not a client's own, not fullscreen, not withdrawn), its surfaces need no adaptation, and an output has the shot's scale; then where its pieces are made (the share's spot: the window's own output first, where the window rests, hidden or minimized too) |
//! | from what | the window's revision now, as a share's ([`State::shot_pieces`]: no aero frame, so a glass is its tint alone; no shader fill), with the playback's motion now |
//! | texts | the shot's own holders (`TextViewer::Shot`): fresh for each shot, and dropping their raster when what they ask changes, so that a text not drawn is one not up, never an earlier raster; they go once the shot is drawn (`State::window_shot_encode`) or ends (`UiPaint::forget_shot_texts`, `UiPaint::follow_frame_shares`) |
//! | shadows | its shapes' shadows unless the shot asks for none (`ShotViewer::shadows`); a text's shadow always |
//! | ready | [`ShotPieces::unready`]: the texts, text shadows, declared images not up and an app icon the window awaits (`Painter::unready`) |
//!
//! Pieces that draw nothing in an image (glass alone, nothing) leave the shot undressed
//! ([`Undressed::NothingDrawn`]), as a share's, once every lookup is up: before, they are
//! made with their unready count (a title-only decoration whose title is not up), and the
//! shot waits for them as a dressed one does (`ShotLook::Bare`, SHOT-A#2).

use smithay::desktop::Window;

use super::captures::{ShareSpot, Undressed, window_pieces};
use super::cards::CardPieces;
use super::decorations::UiPaint;
use super::frames::UiMotions;
use super::images::ImageCopy;
use crate::app::State;
use crate::app::color::planned_colors;
use crate::app::policy::images::ImageStore;
use crate::app::ui::text_cache::{ShotViewer, TextViewer, UiTextureStore};
use crate::elements::ui::UiOps;
use crate::vk_smithay::texture::VkTexture;
use crate::wm::WindowId;

/// The pieces a window's screenshot is dressed in, and how many of their lookups drew nothing
/// yet (0: everything the shot shows is up).
#[derive(Debug)]
pub(crate) struct ShotPieces<T> {
    /// The pieces, and where the window's surface tree's origin was.
    pub(crate) pieces: CardPieces<T>,
    /// The texts, text shadows, declared images and awaited app icon not drawn yet.
    pub(crate) unready: usize,
}

/// The pieces of window `id`'s (`window`'s) screenshot `viewer` made at `spot`, from
/// `paint`'s decorations, `store`'s generation and `images`, with `motions`' values, within a
/// budget of draw operations of its own; or why it is not dressed.
#[allow(clippy::too_many_arguments)]
pub(super) fn pieces_at<T, S>(
    paint: &mut UiPaint<T>,
    images: &mut ImageStore<ImageCopy<T>>,
    store: &S,
    id: WindowId,
    window: &Window,
    spot: &ShareSpot,
    motions: &dyn UiMotions,
    viewer: ShotViewer,
) -> Result<ShotPieces<T>, Undressed>
where
    T: Clone + 'static,
    S: UiTextureStore<Texture = T>,
{
    let (pieces, unready) = window_pieces(
        paint,
        images,
        store,
        id,
        window,
        spot,
        motions,
        &mut UiOps::per_frame(),
        TextViewer::Shot(viewer),
    )?;
    if !pieces.draw_in_an_image() && unready == 0 {
        return Err(Undressed::NothingDrawn);
    }
    Ok(ShotPieces { pieces, unready })
}

impl State {
    /// Where a screenshot of `window` at `scale` is dressed in its decoration, or why it is not
    /// (see the module documentation). Reads no texture store.
    pub(crate) fn shot_dress(
        &self,
        window: WindowId,
        scale: koke_geom::Scale120,
    ) -> Result<ShareSpot, Undressed> {
        let record = self.windows.get(window).ok_or(Undressed::NoDecoration)?;
        if self.scene_decoration(window, record.window()).is_none() {
            return Err(Undressed::NoDecoration);
        }
        if !planned_colors().window(record.window()).is_plain() {
            return Err(Undressed::ManagedColor);
        }
        self.share_spot(window, scale)
    }

    /// The pieces screenshot `viewer` of `window` is dressed in at `spot` (from
    /// [`Self::shot_dress`]), from `store`'s generation, with the playback's motion now; or why
    /// it is not dressed.
    pub(crate) fn shot_pieces<S>(
        &mut self,
        window: WindowId,
        viewer: ShotViewer,
        spot: &ShareSpot,
        store: &S,
    ) -> Result<ShotPieces<VkTexture>, Undressed>
    where
        S: UiTextureStore<Texture = VkTexture>,
    {
        let now = koke_time::Clock::now(&self.clock);
        let of = (self.windows.get(window))
            .ok_or(Undressed::NoDecoration)?
            .window()
            .clone();
        pieces_at(
            &mut self.ui_paint,
            self.policy.images_mut(),
            store,
            window,
            &of,
            spot,
            &self.ui.motions_at(now),
            viewer,
        )
    }
}

#[cfg(all(test, feature = "testkit"))]
mod tests;
