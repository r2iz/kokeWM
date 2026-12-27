// SPDX-License-Identifier: GPL-3.0-or-later
//! A closed window's ghost that a policy's own close effect bends, turns or draws by a user's
//! shader ([`GhostLook`]; the user's decision of 2026-12-26), on one output's frame: its image
//! goes where a live window of the same look would.
//!
//! | The look | The ghost's image | Its decoration's glasses |
//! |---|---|---|
//! | squeezes | over its own part of the mesh of its window's frame (its shadow lies past the frame) | each blurs on the same mesh where its mask covers it ([`GhostMask`]); one without a mask leaves its tint alone, which the image holds |
//! | turns, or is drawn by a plane's shader | on its window's plane | their tints alone, as a live window's |
//!
//! A user's shader draws the image whole, the window with its decoration, and on a mesh the
//! glasses' masks with the same values. It would keep neither an image's color adaptation nor
//! the rounded corners a client is shown through ([`SceneGhost::clip`]): an image that needs
//! either is bent or turned without it.

use koke_color::OutputAdapt;
use koke_geom::{GeomError, GlobalLogical, OutputFrame, OutputPhysical, Point, Rect};
use koke_render::UserVertex;
use koke_render::ops::TextureColor;
use smithay::backend::renderer::ImportAll;
use smithay::backend::renderer::element::Element as _;
use smithay::utils::{Buffer, Rectangle, Transform};

use super::{
    EffectNamespace, OutputElement, SceneGhost, WindowMesh, adapt_key, effect_coordinates,
    effect_map, mesh_commit, mesh_shape, plane_map, user_shade,
};
use crate::elements::commit::commit_of;
use crate::elements::effect::{
    EffectRenderer, MeshEffect, MeshPart, PlaneEffect, Radii, RoundedArea, UserShade,
};
use crate::elements::ghost::GhostMask;
use crate::elements::plane::{MeshElement, PlaneElement, Sampled};
use crate::elements::ui::aero::{AeroElement, BentGlassElement};
use crate::elements::ui::{UiElement, UiPiece};
use crate::fx::GhostLook;
use crate::geom_bridge::rect_from_smithay;

/// The part of a ghost's image an output draws: all of it, or its client box through its
/// rounded corners.
struct Shown {
    /// The part, in the image's px.
    src: Rectangle<f64, Buffer>,
    /// Where it lies on the output while the window's frame rests, and its corners' radii.
    area: RoundedArea,
}

impl Shown {
    /// What `ghost`'s image shows, the image whole lying at `whole`; `None` if it is empty.
    fn of(ghost: &SceneGhost, whole: Rect<f64, OutputPhysical>) -> Option<Self> {
        let image = Rectangle::from_size(ghost.content.to_f64());
        if whole.is_empty() || image.is_empty() {
            return None;
        }
        let Some(clip) = ghost.clip else {
            let radii = Radii::SQUARE;
            return Some(Self {
                src: image,
                area: RoundedArea { rect: whole, radii },
            });
        };
        let rect = rect_from_smithay(clip.rect).ok()?.to_f64();
        let across = whole.width() / image.size.w;
        let down = whole.height() / image.size.h;
        let there = Rect::from_edges(
            whole.left() + rect.left() * across,
            whole.top() + rect.top() * down,
            whole.left() + rect.right() * across,
            whole.top() + rect.bottom() * down,
        );
        Some(Self {
            src: Rectangle::new(
                (rect.left(), rect.top()).into(),
                (rect.width(), rect.height()).into(),
            ),
            area: RoundedArea {
                rect: there.ok().filter(|there| !there.is_empty())?,
                radii: Radii(clip.radii.0.map(|radius| radius * across)),
            },
        })
    }
}

/// Where `rest`, a window's frame, lies on `out`, to a fraction of a physical px.
fn frame_on(
    out: &OutputFrame,
    rest: Rect<f64, GlobalLogical>,
) -> Result<Rect<f64, OutputPhysical>, GeomError> {
    let (_, to_physical) = effect_coordinates(out);
    let from = to_physical.map(Point::new(rest.left(), rest.top()));
    let to = to_physical.map(Point::new(rest.right(), rest.bottom()));
    Rect::from_edges(from.x(), from.y(), to.x(), to.y())
}

/// The elements of `ghost` on `out`, front to back, its image (`texture`, adapted by `adapt`)
/// drawn as `look` says; none where it is folded to nothing.
pub(super) fn elements<R>(
    r: &mut R,
    ghost: &SceneGhost,
    look: &GhostLook,
    texture: R::TextureId,
    adapt: Option<OutputAdapt>,
    out: &OutputFrame,
    effects: EffectNamespace,
) -> Result<Vec<OutputElement<R>>, GeomError>
where
    R: EffectRenderer + ImportAll,
    R::TextureId: Clone + 'static,
{
    let visual = &look.visual;
    let whole = out.rect_to_physical(look.area)?.to_f64();
    let Some(shown) = Shown::of(ghost, whole) else {
        return Ok(Vec::new());
    };
    let shaded = |vertex: UserVertex| {
        let kept = adapt.is_none() && ghost.clip.is_none();
        kept.then(|| user_shade(visual, out, vertex)).flatten()
    };
    let id = effects.id(&ghost.id);
    let tint = [visual.alpha as f32; 4];
    let frame = frame_on(out, visual.rest)?;
    let map = effect_map(out, visual);
    let Some(shape) = mesh_shape(visual, frame, &map) else {
        let effect = PlaneEffect {
            area: shown.area,
            transform: plane_map(out, visual),
            tint,
            color: adapt.map_or(TextureColor::BLEND_SPACE, TextureColor::adapted),
        };
        let commit = commit_of(&(
            effect.transform,
            tint,
            effect.area.rect,
            adapt.as_ref().map(adapt_key),
        ));
        let plane = PlaneElement::new(id, commit, texture, shown.src, Transform::Normal, effect);
        let plane = plane.map(|plane| match shaded(UserVertex::Plane) {
            Some(shade) => plane.with_user(shade),
            None => plane,
        });
        return Ok(plane.map(OutputElement::Picture).into_iter().collect());
    };
    let on_the_mesh = |area: RoundedArea, adapt| {
        Some(MeshEffect {
            shape,
            map,
            part: MeshPart::of(area.rect, frame)?,
            size: area.rect.size(),
            radii: area.radii,
            tint,
            adapt,
        })
    };
    let shade = shaded(UserVertex::Mesh);
    let mut elements = Vec::new();
    if let Some(effect) = on_the_mesh(shown.area, adapt) {
        let sampled = Sampled {
            texture,
            src: shown.src,
            transform: Transform::Normal,
        };
        let commit = mesh_commit(ghost.key.0, &effect);
        let mesh = MeshElement::new(id, commit, sampled, effect).map(|mesh| match shade {
            Some(shade) => mesh.with_user(shade),
            None => mesh,
        });
        elements.extend(mesh.map(|mesh| OutputElement::Mesh(WindowMesh { mesh, buffer: None })));
    }
    let radii = Radii::SQUARE;
    if let Some(effect) = on_the_mesh(RoundedArea { rect: whole, radii }, None) {
        elements.extend(glasses(r, ghost, effect, shade, out, effects));
    }
    Ok(elements)
}

/// The glasses of `ghost`'s decoration that the frame blurs anew and that have their masks, front
/// to back, each on the mesh `effect` of the ghost's whole image, its mask drawn by the user's
/// shader `shade` that draws the image, if any.
fn glasses<R>(
    r: &mut R,
    ghost: &SceneGhost,
    effect: MeshEffect,
    shade: Option<UserShade>,
    out: &OutputFrame,
    effects: EffectNamespace,
) -> Vec<OutputElement<R>>
where
    R: EffectRenderer + ImportAll,
    R::TextureId: Clone + 'static,
{
    let size = out.physical_size();
    let output = Rectangle::from_size((size.w(), size.h()).into());
    let pieces = ghost.glass.pieces.as_ref();
    let pieces = pieces.and_then(|p| p.downcast_ref::<Vec<UiPiece<R::TextureId>>>());
    let blurred = pieces
        .into_iter()
        .flatten()
        .filter_map(|piece| match piece {
            UiPiece::Glass(glass) if glass.blurs_anew() => Some(glass),
            _ => None,
        });
    blurred
        .filter_map(|glass| {
            let GhostMask { image, id, .. } =
                (ghost.glass.masks.iter()).find(|mask| mask.glass == *glass.id())?;
            let mask = Sampled {
                texture: r.snapshot_texture(*image)?,
                src: Rectangle::from_size(ghost.content.to_f64()),
                transform: Transform::Normal,
            };
            let commit = commit_of(&(glass.current_commit(), image.0));
            let blur = glass.blur()?;
            let id = effects.id(id);
            let element = BentGlassElement::new(id, commit, mask, effect, blur, output)?;
            let element = match shade {
                Some(shade) => element.with_user(shade),
                None => element,
            };
            let ui: UiElement<R> = AeroElement::BentGlass(Box::new(element)).into();
            Some(OutputElement::Ui(ui))
        })
        .collect()
}

#[cfg(all(test, feature = "testkit"))]
mod tests;
