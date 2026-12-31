// SPDX-License-Identifier: GPL-3.0-or-later
//! The elements of an overview mode on its output (m4-plan E9, E13): each window it shows
//! small, front to back, drawn from its thumbnail on a plane mapped from where the window
//! rests (sampled through the thumbnail's mips: `vk_smithay::frame_ops`); then the mode's
//! backdrop over the whole output. kokeWM's decorations are UI trees: a decorated window's
//! thumbnail carries its decoration, copied with its surfaces (`app::thumbnails`;
//! judgment-log 142), and the overview draws no decoration of its own (m6-plan U6).
//!
//! The elements are named in the overview's namespace of the output
//! ([`EffectNamespace::overview`]), apart from the same windows' own elements below the
//! mode. A window whose thumbnail the renderer does not have (not resolved yet, another
//! generation's) shows nothing.
//!
//! [`picture_plane`] draws a thumbnail with the window's turn in Expo, then the mode's map:
//! a uniform scale and a move for today's modes, any homography for a declared mode's node
//! (O2; `elements::declared`). A large card draws its window's own layer the same way (K4').

use koke_color::{OutputAdapt, SurfaceDecode};
use koke_geom::{Affine2, GlobalLogical, Homography, OutputFrame, OutputPhysical, Rect};
use koke_render::ops::TextureColor;
use smithay::backend::renderer::element::solid::SolidColorRenderElement;
use smithay::backend::renderer::element::{Id, Kind};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::backend::renderer::{ImportAll, Texture as _};
use smithay::utils::{Rectangle, Transform};

use super::color::{SceneColor, adapt_key};
use super::commit::commit_of;
use super::effect::{EffectRenderer, PlaneEffect, Radii, RoundedArea, ShapePlace};
use super::plane::PlaneElement;
use super::scene::{
    EffectNamespace, OutputElement, SceneCover, SceneElements, SceneMiniature, SceneOverview,
    physical_projection,
};
use super::withheld::blacked_out;
use crate::geom_bridge::rect_to_smithay;

/// The elements of `overview` on `out` (whose namespace is `effects`), front to back: see
/// the module documentation. A thumbnail (a copy of its window's decoded layer) is adapted
/// to `color`'s target as its window was when its layer was copied.
pub(crate) fn overview_elements<R>(
    r: &mut R,
    overview: &SceneOverview,
    out: &OutputFrame,
    effects: EffectNamespace,
    color: &SceneColor,
) -> SceneElements<R>
where
    R: EffectRenderer + ImportAll,
    R::TextureId: Clone + 'static,
{
    let mut elements = Vec::new();
    for miniature in &overview.windows {
        let effects = effects.overview(miniature.part);
        let map = physical_map(out, miniature);
        if let Some(mut plane) = thumbnail_element(r, miniature, &map, out, effects, color) {
            if miniature.projection.is_some() {
                plane.clip_to(ShapePlace {
                    map: tile_map(out, miniature),
                    clip: Some(Rect::from_size(out.physical_size()).to_f64()),
                });
            }
            let picture = vec![OutputElement::Picture(plane)];
            elements.extend(if color.withheld.hides_window(&miniature.window) {
                blacked_out(picture, None, out, effects)
            } else {
                picture
            });
        }
    }
    if let Some(cover) = &overview.backdrop {
        elements.push(backdrop_element(cover, out));
    }
    SceneElements {
        elements,
        unplaced: Vec::new(),
    }
}

/// The map of `miniature` in `out`'s physical pixels: a point `q` after the window's turn is drawn at
/// `q · scale + (o · (scale − 1) + offset) · k`, with `o` the output's origin and `k` its
/// scale.
pub(crate) fn physical_map(
    out: &OutputFrame,
    miniature: &SceneMiniature,
) -> Homography<OutputPhysical, OutputPhysical> {
    picture_map(out, miniature.projection.as_ref(), tile_map(out, miniature))
}

fn tile_map(
    out: &OutputFrame,
    miniature: &SceneMiniature,
) -> Homography<OutputPhysical, OutputPhysical> {
    let k = out.scale().as_f64();
    let origin = out.origin();
    let a = miniature.scale;
    let shift = |o: i32, t: f64| (f64::from(o) * (a - 1.0) + t) * k;
    let map = Affine2::scaling(a, a).then(&Affine2::translation(
        shift(origin.x(), miniature.offset.x()),
        shift(origin.y(), miniature.offset.y()),
    ));
    map.homography()
}

/// Apply the window's desktop projection before placing its picture in the overview.
pub(crate) fn picture_map(
    out: &OutputFrame,
    projection: Option<&Homography<GlobalLogical, GlobalLogical>>,
    placement: Homography<OutputPhysical, OutputPhysical>,
) -> Homography<OutputPhysical, OutputPhysical> {
    projection.map_or(placement, |turn| {
        physical_projection(out, turn).then(&placement)
    })
}

/// The plane that draws `miniature`'s thumbnail mapped by `map`, if the renderer has it,
/// adapted to `color`'s target from the decodes of the layer it copied (K1-2: a thumbnail
/// that waits for its turn shows its window as it was).
fn thumbnail_element<R>(
    r: &mut R,
    miniature: &SceneMiniature,
    map: &Homography<OutputPhysical, OutputPhysical>,
    out: &OutputFrame,
    effects: EffectNamespace,
    color: &SceneColor,
) -> Option<PlaneElement<R>>
where
    R: EffectRenderer + ImportAll,
    R::TextureId: Clone + 'static,
{
    let thumbnail = miniature.thumbnail.as_ref()?;
    let adapt = color.adapt_of(&thumbnail.decodes);
    let commit = plane_commit(thumbnail.revision, map, miniature.tint, adapt);
    let texture = r.thumbnail_texture(thumbnail.key)?;
    // A thumbnail is stretched over its size class: all of its texture.
    let contents = (f64::from(texture.width()), f64::from(texture.height()));
    let pictured = Pictured {
        texture,
        contents,
        rest: thumbnail.rest,
        decodes: &thumbnail.decodes,
    };
    let placed = Placed {
        transform: *map,
        clip: None,
        tint: miniature.tint,
    };
    picture_plane(
        &pictured,
        &placed,
        effects.id(&miniature.id),
        commit,
        out,
        color,
    )
}

/// A window's picture (its thumbnail, or a large card's window's layer) as a plane draws it:
/// its texture, the part of it (from its top-left corner, in texels) its contents fill, where
/// it rests on the desktop, and the decodes of the surfaces it shows (what it is adapted from).
pub(crate) struct Pictured<'a, T> {
    pub(crate) texture: T,
    pub(crate) contents: (f64, f64),
    pub(crate) rest: Rect<f64, GlobalLogical>,
    pub(crate) decodes: &'a [SurfaceDecode],
}

/// How a plane draws a picture: cut to `clip` (of the output's physical space; none: whole),
/// mapped onto the output by `transform`, tinted by `tint` (premultiplied).
pub(crate) struct Placed {
    pub(crate) transform: Homography<OutputPhysical, OutputPhysical>,
    pub(crate) clip: Option<Rect<f64, OutputPhysical>>,
    pub(crate) tint: [f32; 4],
}

/// The plane of element `id` (whose commit is `commit`) that draws `pictured` as `placed`
/// says on `out`, if some of it is within its clip, adapted to `color`'s target from the
/// decodes of the surfaces it shows. The part within the clip samples the part of the
/// picture's contents it shows, so that a homography of any kind (a perspective too) draws it
/// cut where the clip is.
pub(crate) fn picture_plane<R>(
    pictured: &Pictured<'_, R::TextureId>,
    placed: &Placed,
    id: Id,
    commit: CommitCounter,
    out: &OutputFrame,
    color: &SceneColor,
) -> Option<PlaneElement<R>>
where
    R: EffectRenderer + ImportAll,
    R::TextureId: Clone + 'static,
{
    let adapt = color.adapt_of(pictured.decodes);
    let k = out.scale().as_f64();
    let origin = out.origin();
    let rest = pictured.rest;
    let area = Rect::<f64, OutputPhysical>::from_edges(
        (rest.left() - f64::from(origin.x())) * k,
        (rest.top() - f64::from(origin.y())) * k,
        (rest.right() - f64::from(origin.x())) * k,
        (rest.bottom() - f64::from(origin.y())) * k,
    )
    .ok()?;
    let size = pictured.contents;
    let (part, src) = match placed.clip {
        None => (area, Rectangle::from_size(size.into())),
        Some(clip) => {
            let part = area.intersection(&clip)?;
            let (sx, sy) = (size.0 / area.width(), size.1 / area.height());
            let src = Rectangle::new(
                (
                    (part.left() - area.left()) * sx,
                    (part.top() - area.top()) * sy,
                )
                    .into(),
                (part.width() * sx, part.height() * sy).into(),
            );
            (part, src)
        }
    };
    let effect = PlaneEffect {
        area: RoundedArea {
            rect: part,
            radii: Radii::SQUARE,
        },
        transform: placed.transform,
        tint: placed.tint,
        color: TextureColor {
            decode: None,
            adapt,
        },
    };
    PlaneElement::new(
        id,
        commit,
        pictured.texture.clone(),
        src,
        Transform::Normal,
        effect,
    )
}

/// A thumbnail plane's commit: it changes with the thumbnail's contents, its map, its tint
/// and its adaptation.
fn plane_commit(
    revision: u64,
    map: &Homography<OutputPhysical, OutputPhysical>,
    tint: [f32; 4],
    adapt: Option<OutputAdapt>,
) -> CommitCounter {
    commit_of(&(revision, map, tint, adapt.as_ref().map(adapt_key)))
}

/// The element of the backdrop `cover` over the whole of `out`; its commit follows its
/// color (an animated dimming).
pub(crate) fn backdrop_element<R>(cover: &SceneCover, out: &OutputFrame) -> OutputElement<R>
where
    R: EffectRenderer + ImportAll,
    R::TextureId: Clone + 'static,
{
    let [r, g, b, a] = cover.color.components();
    let commit = [r, g, b, a]
        .iter()
        .fold(0usize, |acc, c| acc.rotate_left(16) ^ c.to_bits() as usize);
    SolidColorRenderElement::new(
        cover.id.clone(),
        rect_to_smithay(Rect::from_size(out.physical_size())),
        CommitCounter::from(commit),
        cover.color,
        Kind::Unspecified,
    )
    .into()
}

#[cfg(test)]
mod tests;
