// SPDX-License-Identifier: GPL-3.0-or-later
//! A window's current revision painted into its elements on one output: the hand-off the
//! U5 wiring calls (m6-plan 4.2 step 4; U4 → U5). It reads only the revision it is given
//! (the entity's current one: m6-plan 4.12), at rest or with the draw-only motion's values,
//! which never change it.
//!
//! [`Painter`] is the app's side of the drawing ([`UiDraw`]): the colors of
//! [`super`]'s one path, the texts' rasters and their text shadows' masks (m8-plan 3.1) of
//! the [`TextCache`] in a renderer's generation,
//! and the declared images' textures that the wiring looks up (the image store's), and the
//! output frame's glasses ([`AeroFrame`]).

use std::hash::{Hash, Hasher};

use koke_geom::Scale120;
use koke_text::{RasterKey, RasterPaint, RasterSpec, ShadowSpec, TextStyle};
use koke_ui::{Animator, Color, TextPaint, TextShadow};
use smithay::backend::renderer::Color32F;

use super::fills::FillPaint;
use super::window_icons::WindowIcons;
use super::{premultiplied, raster_color, text_alpha, texture_tint};
use crate::app::ui::revision::UiSceneRevision;
use crate::app::ui::text_cache::measure::run_style;
use crate::app::ui::text_cache::{
    TextAsk, TextCache, TextHolder, TextLayer, TextViewer, TextWant, UiTextureStore,
};
use crate::capture::{SharedNames, TextUnder};
#[cfg(test)]
use crate::elements::effect::EffectRenderer;
use crate::elements::ui::aero::AeroFrame;
use crate::elements::ui::{
    UiDraw, UiElementIds, UiImage, UiOps, UiPiece, UiPlace, UiShaderCache, UiShaderFillRun,
    UiShadowMask, UiTextBands, UiTextRun, scene_pieces,
};
#[cfg(test)]
use crate::elements::ui::{UiElement, scene_elements};
use crate::wm::WindowId;

/// The elements of `revision` at `place`, front to back: its scene at rest, or with
/// `motion`'s draw-only values (springs, tracks, bindings, FLIP boxes at the frame's target
/// presentation time). The colors, texts and images come from `draw`, the ids from `ids`
/// (the tests'; the frames take [`revision_pieces`]).
#[cfg(test)]
pub(crate) fn revision_elements<R: EffectRenderer>(
    revision: &UiSceneRevision,
    motion: Option<&dyn Animator>,
    place: &UiPlace,
    draw: &mut dyn UiDraw<R::TextureId>,
    ids: &mut UiElementIds,
) -> Vec<UiElement<R>>
where
    R::TextureId: Clone,
{
    match motion {
        None => scene_elements(revision.scene(), place, draw, ids),
        Some(motion) => scene_elements(&revision.scene_with(motion), place, draw, ids),
    }
}

/// The pieces of `revision` at `place`, front to back, as [`revision_elements`] has them,
/// within `ops` (from the emergency frame's share if `emergency`): what the output frame's
/// scene carries to where its elements are made.
pub(crate) fn revision_pieces<T>(
    revision: &UiSceneRevision,
    motion: Option<&dyn Animator>,
    place: &UiPlace,
    draw: &mut dyn UiDraw<T>,
    ids: &mut UiElementIds,
    ops: &mut UiOps,
    emergency: bool,
) -> Vec<UiPiece<T>> {
    match motion {
        None => scene_pieces(revision.scene(), place, draw, ids, ops, emergency),
        Some(motion) => scene_pieces(
            &revision.scene_with(motion),
            place,
            draw,
            ids,
            ops,
            emergency,
        ),
    }
}

/// The app's side of drawing a decoration on `output`: `texts` in `store`'s generation, and
/// `images` (a declared image's key to its texture, if it is up).
pub(crate) struct Painter<'a, T, S, I> {
    pub(crate) client_clip: Option<crate::elements::layer::ClientClip>,
    /// The text rasters.
    pub(crate) texts: &'a mut TextCache<T>,
    /// The renderer's generation.
    pub(crate) store: &'a S,
    /// The declared images' textures.
    pub(crate) images: I,
    /// The window icons resolved at the sizes requested by this frame.
    pub(crate) icons: Option<&'a mut WindowIcons<T>>,
    /// Whose frames it draws for (an output's: its texts' holders are its own, J-4148; the
    /// shares of the window's frame at a scale: theirs, and no shape's shadow, judgment-log
    /// 144.3, 144.7; a screenshot of the window: its own, its shapes' shadows as it asks,
    /// judgment-log 149.5).
    pub(crate) viewer: TextViewer,
    /// What the glasses may do in the output's frame (`None`: their tints alone).
    pub(crate) aero: Option<&'a mut AeroFrame>,
    /// The shader fills' caches (G6; `None`: a shader fill draws nothing).
    pub(crate) fills: Option<FillPaint<'a, 'a, T>>,
    /// The names that count for the revision drawn now, if it is a window's: its texts are
    /// drawn under them.
    pub(crate) under: Option<SharedNames>,
    /// How many of its lookups drew nothing yet: a text's raster or a text shadow's mask, a
    /// declared image, and an app icon the window awaits (`WindowIcons::awaits_icon`). Exact
    /// only for fresh holders (`TextViewer::Shot`): another viewer's holder draws its earlier
    /// raster while the one it wants is not up.
    pub(crate) unready: usize,
}

impl<T, S, I> Painter<'_, T, S, I> {
    /// The holder of `run`'s glyphs for the viewer drawn for.
    fn holder(&self, run: &UiTextRun<'_>) -> TextHolder {
        TextHolder {
            window: run.window,
            node: run.node,
            viewer: self.viewer,
            layer: TextLayer::Glyphs,
        }
    }

    /// The names that count for a text drawn now, an earlier one asked under `former` if so.
    fn text_under(&self, former: Option<SharedNames>) -> Option<TextUnder> {
        let made = self.under.clone()?;
        Some(TextUnder { made, former })
    }
}

/// A run asked for by a revision that goes by the names `under`.
struct RunUnder<'a> {
    run: &'a UiTextRun<'a>,
    under: Option<&'a SharedNames>,
}

impl TextAsk for RunUnder<'_> {
    fn is(&self, held: &TextWant) -> bool {
        self.run.is(held)
    }

    fn want(&self) -> TextWant {
        self.run.want()
    }

    fn under(&self) -> Option<&SharedNames> {
        self.under
    }
}

/// What a run's glyphs are asked as: its text in its style within its room, at its scale and
/// subpixel offset, of its color opaque ([`raster_color`]).
impl TextAsk for UiTextRun<'_> {
    fn is(&self, held: &TextWant) -> bool {
        held.spec == glyph_spec(self)
            && held.room == self.room
            && held.text == self.paint.text
            && is_style_of(&held.style, self.paint)
    }

    fn want(&self) -> TextWant {
        let paint = self.paint;
        TextWant {
            text: paint.text.clone(),
            style: run_style(&paint.family, paint.size, paint.weight, paint.overflow),
            room: self.room,
            spec: glyph_spec(self),
        }
    }
}

fn glyph_spec(run: &UiTextRun<'_>) -> RasterSpec {
    RasterSpec {
        scale: run.scale,
        paint: RasterPaint::Color(raster_color(run.paint.color)),
        subpixel_x: run.subpixel_x,
    }
}

/// Whether `style` is `paint`'s ([`run_style`]); a named family is compared, not copied.
fn is_style_of(style: &TextStyle, paint: &TextPaint) -> bool {
    use koke_ui::{FontFamily, GenericFamily};
    let of = |family: &FontFamily| run_style(family, paint.size, paint.weight, paint.overflow);
    match (style.family(), &paint.family) {
        (koke_text::FontFamily::Named(held), FontFamily::Name(name)) => {
            let sized = of(&FontFamily::Generic(GenericFamily::SansSerif));
            held == name
                && style.size() == sized.size()
                && style.weight() == sized.weight()
                && style.overflow() == sized.overflow()
        }
        (koke_text::FontFamily::Named(_), _) | (_, FontFamily::Name(_)) => false,
        (_, generic) => *style == of(generic),
    }
}

/// A hash of what a raster is of: its pieces' commits follow it.
fn identity(key: &RasterKey) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    key.hash(&mut hasher);
    hasher.finish()
}

impl<T, S, I> UiDraw<T> for Painter<'_, T, S, I>
where
    T: Clone,
    S: UiTextureStore<Texture = T>,
    I: FnMut(&[u8]) -> Option<UiImage<T>>,
{
    fn client_clip(&self) -> Option<crate::elements::layer::ClientClip> {
        self.client_clip
    }

    fn shape_color(&self, color: Color, opacity: f32, tint: Color) -> Color32F {
        premultiplied(color, opacity, tint)
    }

    fn texture_tint(&self, opacity: f32, tint: Color) -> [f32; 4] {
        texture_tint(opacity, tint)
    }

    fn text(&mut self, run: &UiTextRun<'_>) -> Option<UiTextBands<T>> {
        let holder = self.holder(run);
        let under = self.under.as_ref();
        let ask = RunUnder { run, under };
        let drawn = self.texts.text(holder, &ask, self.store);
        self.unready += usize::from(drawn.is_none());
        let drawn = drawn?;
        Some(UiTextBands {
            identity: identity(&drawn.key),
            size: drawn.size,
            bands: drawn.bands,
            alpha: text_alpha(run.paint.color),
            under: self.text_under(drawn.former),
        })
    }

    fn text_shadow(
        &mut self,
        run: &UiTextRun<'_>,
        index: u8,
        shadow: &TextShadow,
    ) -> Option<UiShadowMask<T>> {
        let spec = ShadowSpec::new(shadow.radius, shadow.spread);
        let holder = self.holder(run);
        let under = self.under.as_ref();
        let ask = RunUnder { run, under };
        let drawn = self.texts.shadow(holder, &ask, index, spec, self.store);
        self.unready += usize::from(drawn.is_none());
        let drawn = drawn?;
        Some(UiShadowMask {
            identity: identity(&drawn.key),
            size: drawn.size,
            pad: drawn.pad,
            bands: drawn.bands,
            under: self.text_under(drawn.former),
        })
    }

    fn image(&mut self, key: &[u8]) -> Option<UiImage<T>> {
        let up = (self.images)(key);
        self.unready += usize::from(up.is_none());
        up
    }

    fn window_app_icon(
        &mut self,
        window: WindowId,
        logical: f64,
        scale: Scale120,
    ) -> Option<(UiImage<T>, u64)> {
        let icons = self.icons.as_mut()?;
        let drawn = icons.drawn(
            window,
            crate::icons::IconSize::new(logical, scale),
            self.store,
        );
        self.unready += usize::from(drawn.is_none() && icons.awaits_icon(window));
        drawn
    }

    fn shader_fill(&mut self, run: &UiShaderFillRun<'_>) -> Option<UiShaderCache<T>> {
        self.fills.as_mut()?.shown(run)
    }

    fn aero(&mut self) -> Option<&mut AeroFrame> {
        self.aero.as_deref_mut()
    }

    fn draws_shadows(&self) -> bool {
        match self.viewer {
            TextViewer::Output(_) => true,
            TextViewer::Share(_) => false,
            TextViewer::Shot(shot) => shot.shadows,
        }
    }
}

#[cfg(all(test, feature = "testkit"))]
mod tests;
