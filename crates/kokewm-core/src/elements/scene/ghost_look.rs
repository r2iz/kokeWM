// SPDX-License-Identifier: GPL-3.0-or-later
//! A closed window's ghost that a policy's own close effect bends, turns or draws by a user's
//! shader, or whose window the user had turned (wrot), on one output's frame ([`GhostLook`]; the
//! user's decisions of 2026-12-26 and 2026-12-28): its image goes where a live window of the same
//! look would.
//!
//! | The look | The ghost's image | Its decoration's glasses |
//! |---|---|---|
//! | squeezes | over its own part of the mesh of its window's frame (its shadow lies past the frame) | each blurs on the same mesh where its mask covers it ([`GhostMask`]); one without a mask leaves its tint alone, which the image holds |
//! | turns or tilts | on its window's plane | each blurs on the same plane, mapped with the image |
//! | a plane's shader draws it | on its window's plane | each blurs there where the shader keeps its mask; one without a mask, or of a shader that reads what is behind the window (a mask has nothing behind it), leaves its tint alone |
//!
//! A user's shader draws the image whole, the window with its decoration, and the glasses' masks
//! with the same values. It would keep neither an image's color adaptation nor the rounded
//! corners a client is shown through ([`SceneGhost::clip`]): an image that needs either is bent
//! or turned without it (an adapted one on a plane with its glasses' tints alone).

use std::rc::Rc;

use koke_color::OutputAdapt;
use koke_geom::{Affine2, GeomError, OutputFrame, OutputPhysical, Point, Rect};
use koke_render::UserVertex;
use koke_render::ops::{self, TextureColor};
use smithay::backend::renderer::ImportAll;
use smithay::backend::renderer::element::Element as _;
use smithay::utils::{Buffer, Rectangle, Transform};

use super::{
    EffectNamespace, OutputElement, SceneGhost, WindowMesh, adapt_key, effect_map, mapped_glasses,
    mesh_commit, mesh_shape, plane_map, user_shade,
};
use crate::elements::commit::commit_of;
use crate::elements::effect::{
    EffectRenderer, MeshEffect, MeshPart, MeshShape, PlaneEffect, Radii, RoundedArea, UserBinding,
    UserShade, UserSurface,
};
use crate::elements::ghost::GhostMask;
use crate::elements::plane::{MeshElement, PlaneElement, Sampled};
use crate::elements::ui::aero::{
    AeroElement, BentGlassElement, BentPicture, GlassDrawn, GlassMap, MaskDraw, MaskReach,
};
use crate::elements::ui::{UiElement, UiPiece};
use crate::fx::{GhostLook, VisualState};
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

/// The frame whose `part` lies over `image`: the window's as its image is rounded to the pixels,
/// to a fraction of one. The image itself, if the part is none of a frame.
fn frame_under(image: Rect<f64, OutputPhysical>, part: ops::MeshPart) -> Rect<f64, OutputPhysical> {
    let whole = |start: f64, length: f64, [from, to]: [f64; 2]| {
        let whole = length / (to - from);
        (start - from * whole, start + (1.0 - from) * whole)
    };
    let (left, right) = whole(image.left(), image.width(), part.u);
    let (top, bottom) = whole(image.top(), image.height(), part.v);
    Rect::from_edges(left, top, right, bottom).unwrap_or(image)
}

/// A look on an output: what of its ghost lies where while the window's frame rests, and what
/// draws it from there.
struct Placed<'a> {
    visual: &'a VisualState,
    out: &'a OutputFrame,
    /// The ghost's whole image.
    image: Rect<f64, OutputPhysical>,
    /// The window's frame.
    frame: Rect<f64, OutputPhysical>,
    /// The mesh that bends the frame, before `map`; `None`: it stays on its plane.
    shape: Option<MeshShape>,
    map: Affine2<OutputPhysical>,
}

impl<'a> Placed<'a> {
    fn of(look: &'a GhostLook, out: &'a OutputFrame) -> Result<Self, GeomError> {
        let visual = &look.visual;
        let image = out.rect_to_physical(look.area)?.to_f64();
        let frame = frame_under(image, look.part);
        let map = effect_map(out, visual);
        Ok(Self {
            visual,
            out,
            image,
            frame,
            shape: mesh_shape(visual, frame, &map),
            map,
        })
    }

    fn whole_image(&self) -> RoundedArea {
        RoundedArea {
            rect: self.image,
            radii: Radii::SQUARE,
        }
    }

    /// The mesh `shape` under what lies in `area`.
    fn on_the_mesh(
        &self,
        shape: MeshShape,
        area: RoundedArea,
        adapt: Option<OutputAdapt>,
    ) -> Option<MeshEffect> {
        Some(MeshEffect {
            shape,
            map: self.map,
            part: MeshPart::of(area.rect, self.frame)?,
            size: area.rect.size(),
            radii: area.radii,
            tint: [self.visual.alpha as f32; 4],
            adapt,
        })
    }

    /// The window's plane under what lies in `area`.
    fn on_the_plane(&self, area: RoundedArea, adapt: Option<OutputAdapt>) -> PlaneEffect {
        PlaneEffect {
            area,
            transform: plane_map(self.out, self.visual),
            tint: [self.visual.alpha as f32; 4],
            color: adapt.map_or(TextureColor::BLEND_SPACE, TextureColor::adapted),
        }
    }

    /// The user's shader that draws the image of `ghost` whole, if its colors need no
    /// adaptation.
    fn shade(&self, ghost: &SceneGhost) -> Option<UserShade> {
        let vertex = match self.shape {
            Some(_) => UserVertex::Mesh,
            None => UserVertex::Plane,
        };
        let whole = ghost.clip.is_none();
        whole.then(|| user_shade(self.visual, self.out, vertex))?
    }
}

/// How the glasses of `ghost`'s decoration are drawn on `out`, from the px of its image, which is
/// drawn as `look` says; `None`: their tints alone.
pub(super) fn glasses_drawn(
    ghost: &SceneGhost,
    look: &GhostLook,
    out: &OutputFrame,
) -> Option<GlassDrawn> {
    let placed = Placed::of(look, out).ok()?;
    let lies = ghost.image_over(placed.image)?;
    let whole = placed.whole_image();
    let shade = placed.shade(ghost);
    let Some(shape) = placed.shape else {
        let plane = placed.on_the_plane(whole, None);
        return match shade {
            Some(shade) if shade.second == UserBinding::Backdrop => None,
            Some(_) => Some(GlassDrawn::Masked(MaskReach::Anywhere(plane.reach()?))),
            None => Some(GlassDrawn::Mapped(GlassMap {
                map: lies.homography().then(&plane.transform),
                alpha: placed.visual.alpha as f32,
            })),
        };
    };
    let mesh = placed.on_the_mesh(shape, whole, None)?;
    Some(GlassDrawn::Masked(match shade {
        Some(_) => MaskReach::Anywhere(mesh.reach()?),
        None => {
            let in_image = lies.inverse()?;
            let corner = |x, y| in_image.map(Point::new(x, y));
            let frame = &placed.frame;
            let from = corner(frame.left(), frame.top());
            let to = corner(frame.right(), frame.bottom());
            let image = Rect::from_edges(0.0, 0.0, ghost.content.w.into(), ghost.content.h.into());
            MaskReach::Bent(Rc::new(BentPicture {
                mesh,
                frame: Rect::from_edges(from.x(), from.y(), to.x(), to.y()).ok()?,
                size: image.ok()?.size(),
            }))
        }
    }))
}

/// The elements of `ghost` on `out`, front to back, its image (`texture`, adapted by `adapt`)
/// drawn as `look` says, then its glasses ([`glasses_drawn`]); none where it is folded to
/// nothing.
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
    let placed = Placed::of(look, out)?;
    let Some(shown) = Shown::of(ghost, placed.image) else {
        return Ok(Vec::new());
    };
    let shade = placed.shade(ghost).filter(|_| adapt.is_none());
    let id = effects.id(&ghost.id);
    let (picture, masks) = match placed.shape {
        None => {
            let effect = placed.on_the_plane(shown.area, adapt);
            let commit = commit_of(&(
                effect.transform,
                effect.tint,
                effect.area.rect,
                adapt.as_ref().map(adapt_key),
            ));
            let plane =
                PlaneElement::new(id, commit, texture, shown.src, Transform::Normal, effect);
            let plane = plane.map(|plane| match shade {
                Some(shade) => plane.with_user(shade),
                None => plane,
            });
            let whole = UserSurface::Plane(placed.on_the_plane(placed.whole_image(), None));
            let masks = shade.map(|shade| MaskDraw::Shaded(whole, shade));
            (plane.map(OutputElement::Picture), masks)
        }
        Some(shape) => {
            let mesh = placed.on_the_mesh(shape, shown.area, adapt);
            let mesh = mesh.and_then(|effect| {
                let sampled = Sampled {
                    texture,
                    src: shown.src,
                    transform: Transform::Normal,
                };
                let commit = mesh_commit(ghost.key.0, &effect);
                MeshElement::new(id, commit, sampled, effect)
            });
            let mesh = mesh.map(|mesh| match shade {
                Some(shade) => mesh.with_user(shade),
                None => mesh,
            });
            let whole = placed.on_the_mesh(shape, placed.whole_image(), None);
            let masks = whole.map(|effect| MaskDraw::on_mesh(effect, shade));
            let window = |mesh| OutputElement::Mesh(WindowMesh { mesh, buffer: None });
            (mesh.map(window), masks)
        }
    };
    let glasses = match (&ghost.glass.drawn, masks) {
        (Some(GlassDrawn::Masked(_)), Some(masks)) => masked_glasses(r, ghost, masks, out, effects),
        _ => mapped_glasses(ghost, effects),
    };
    Ok(picture.into_iter().chain(glasses).collect())
}

/// The glasses of `ghost`'s decoration that the frame blurs anew and that have their masks, front
/// to back, each mask drawn as `drawn` draws the ghost's whole image.
fn masked_glasses<R>(
    r: &mut R,
    ghost: &SceneGhost,
    drawn: MaskDraw,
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
                texture: r.snapshot_texture((*image)?)?,
                src: Rectangle::from_size(ghost.content.to_f64()),
                transform: Transform::Normal,
            };
            let commit = commit_of(&(glass.current_commit(), image.map(|image| image.0)));
            let id = effects.id(id);
            let element = BentGlassElement::new(id, commit, mask, drawn, glass.blur()?, output)?;
            let ui: UiElement<R> = AeroElement::BentGlass(Box::new(element)).into();
            Some(OutputElement::Ui(ui))
        })
        .collect()
}

#[cfg(all(test, feature = "testkit"))]
mod tests;
