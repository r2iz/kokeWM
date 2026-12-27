// SPDX-License-Identifier: GPL-3.0-or-later
//! What lies on a bent face of the cube ([`Fold`]), drawn on it: an element made for the flat
//! face ([`FoldedElement`]), which draws as it does but in the face's pieces
//! ([`EffectOps::begin_pieces`]), and the shade over the whole face ([`ShadeElement`]), which
//! gives each of its lines its light.
//!
//! The parts of a face have one light, its brightest line's ([`Fold::brightest`]): a tint
//! cannot differ across a texture. The shade in front of them takes the rest away.

use std::rc::Rc;

use koke_geom::{Homography, OutputPhysical, Rect};
use smithay::backend::renderer::element::{Element, Id, RenderElement};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::backend::renderer::{Color32F, ImportAll, Renderer};
use smithay::utils::{Buffer as BufferCoords, Physical, Rectangle, Scale, user_data::UserDataMap};

use super::commit::commit_of;
use super::effect::{
    EffectOps, EffectRenderer, FillPaint, PlaneEffect, Radii, RoundedArea, SdfShape, ShapePlace,
};
use super::fold::{Fold, Piece, Shade};
use super::plane::{PlaneElement, ShapeElement};
use super::scene::{OutputElement, SurfacePlane};
use crate::geom_bridge::{rect_from_smithay, rect_to_smithay};

/// An element that lies on the flat face, as it is or with a turn of its own.
pub(crate) enum Lying<R: Renderer> {
    Picture(PlaneElement<R>),
    Surface(SurfacePlane<R>),
    /// A plain fill.
    Shape(ShapeElement),
}

impl<R: Renderer> Lying<R> {
    /// The fill of `rect` in `color`, as the element `id` drew it; `None` if it draws nothing.
    pub(super) fn filled(
        id: Id,
        commit: CommitCounter,
        rect: Rect<f64, OutputPhysical>,
        color: Color32F,
    ) -> Option<Self> {
        let area = RoundedArea {
            rect,
            radii: Radii::SQUARE,
        };
        let fill = SdfShape::Fill { area, color };
        ShapeElement::projected(id, commit, fill, ShapePlace::identity()).map(Self::Shape)
    }

    /// Its rectangle in its own units, and their map onto the flat face; `None` for a shape
    /// that is no plain fill.
    fn place(&self) -> Option<(Rect<f64, OutputPhysical>, Map)> {
        let plane = |effect: &PlaneEffect| (effect.area.rect, effect.transform);
        Some(match self {
            Self::Picture(picture) => plane(picture.effect()),
            Self::Surface(surface) => plane(surface.effect()),
            Self::Shape(shape) => match shape.shape() {
                SdfShape::Fill { area, .. } => (area.rect, shape.place().map),
                _ => return None,
            },
        })
    }

    /// The same drawing over `part` of the plane it lies in, instead of its own rectangle.
    fn over(self, part: Rect<f64, OutputPhysical>) -> Self {
        match self {
            Self::Picture(picture) => Self::Picture(picture.over(part)),
            Self::Surface(surface) => Self::Surface(surface.over(part)),
            Self::Shape(shape) => Self::Shape(shape.over(part)),
        }
    }
}

type Map = Homography<OutputPhysical, OutputPhysical>;

/// An element of a flat face drawn on the bent one: its id, its commit changing with the bend
/// too, never opaque.
pub(crate) struct FoldedElement<R: Renderer> {
    lying: Lying<R>,
    commit: CommitCounter,
    pieces: Vec<Piece>,
    reach: Rectangle<i32, Physical>,
}

impl<R: Renderer + ImportAll> FoldedElement<R> {
    /// `lying` on `fold`; `None` if nothing of it is seen there.
    pub(super) fn new(lying: Lying<R>, fold: &Fold) -> Option<Self> {
        let (rect, turn) = lying.place()?;
        let (lying, rect) = if turn.is_identity() {
            let part = fold.part(rect)?;
            (lying.over(part), part)
        } else {
            (lying, rect)
        };
        let pieces = fold.pieces(rect, &turn);
        let commit = commit_of(&(lying.element().current_commit(), &pieces));
        Some(Self {
            commit,
            reach: reach(&pieces)?,
            lying,
            pieces,
        })
    }
}

impl<R: Renderer> FoldedElement<R> {
    /// What it draws, as it lies on the flat face.
    pub(crate) fn lying(&self) -> &Lying<R> {
        &self.lying
    }

    /// The pieces it is drawn in.
    #[cfg(test)]
    pub(crate) fn pieces(&self) -> &[Piece] {
        &self.pieces
    }
}

impl<R: Renderer + ImportAll> Lying<R> {
    fn element(&self) -> &dyn Element {
        match self {
            Self::Picture(picture) => picture,
            Self::Surface(surface) => surface,
            Self::Shape(shape) => shape,
        }
    }
}

/// The pixels that `pieces` may change; `None` if none.
fn reach(pieces: &[Piece]) -> Option<Rectangle<i32, Physical>> {
    let mut least = [f64::INFINITY; 2];
    let mut most = [f64::NEG_INFINITY; 2];
    for piece in pieces {
        for corner in piece.part {
            let seen = piece.map.map(corner).ok()?;
            for (i, at) in [seen.x(), seen.y()].into_iter().enumerate() {
                least[i] = least[i].min(at);
                most[i] = most[i].max(at);
            }
        }
    }
    let bounds = Rect::<_, OutputPhysical>::from_edges(least[0], least[1], most[0], most[1]);
    Some(rect_to_smithay(bounds.ok()?.round_out().ok()?))
}

impl<R: Renderer> std::fmt::Debug for FoldedElement<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FoldedElement")
            .field("commit", &self.commit)
            .field("pieces", &self.pieces.len())
            .field("reach", &self.reach)
            .finish_non_exhaustive()
    }
}

impl<R: Renderer + ImportAll> Element for FoldedElement<R> {
    fn id(&self) -> &Id {
        self.lying.element().id()
    }

    fn current_commit(&self) -> CommitCounter {
        self.commit
    }

    fn src(&self) -> Rectangle<f64, BufferCoords> {
        self.lying.element().src()
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.reach
    }

    fn alpha(&self) -> f32 {
        self.lying.element().alpha()
    }
}

impl<R: EffectRenderer + ImportAll> RenderElement<R> for FoldedElement<R> {
    fn draw(
        &self,
        frame: &mut R::Frame<'_, '_>,
        src: Rectangle<f64, BufferCoords>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
        cache: Option<&UserDataMap>,
    ) -> Result<(), R::Error> {
        R::effects(frame).begin_pieces(&self.pieces);
        let drawn = match &self.lying {
            Lying::Picture(e) => e.draw(frame, src, dst, damage, opaque_regions, cache),
            Lying::Surface(e) => e.draw(frame, src, dst, damage, opaque_regions, cache),
            Lying::Shape(e) => {
                RenderElement::<R>::draw(e, frame, src, dst, damage, opaque_regions, cache)
            }
        };
        R::effects(frame).end_pieces();
        drawn
    }
}

/// The shade over a bent face.
#[derive(Clone, Debug)]
pub(crate) struct ShadeElement {
    id: Id,
    commit: CommitCounter,
    /// The whole face, as far as the shades reach on it.
    area: RoundedArea,
    shades: Vec<Shade>,
    reach: Rectangle<i32, Physical>,
}

impl ShadeElement {
    /// The shade over `fold`, a face of `size`, drawn at `opacity`; `None` if every line that
    /// is seen has the same light.
    pub(super) fn new(id: Id, fold: &Fold, opacity: f32) -> Option<Self> {
        let shades = fold.shades(opacity);
        let reaches = shades.iter().map(|shade| reach(&shade.pieces));
        let reach = reaches.flatten().reduce(|a, b| a.merge(b))?;
        Some(Self {
            id,
            commit: commit_of(&shades),
            area: RoundedArea {
                rect: fold.whole()?,
                radii: Radii::SQUARE,
            },
            shades,
            reach,
        })
    }
}

impl Element for ShadeElement {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.commit
    }

    fn src(&self) -> Rectangle<f64, BufferCoords> {
        Rectangle::from_size((f64::from(self.reach.size.w), f64::from(self.reach.size.h)).into())
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.reach
    }
}

impl<R: EffectRenderer> RenderElement<R> for ShadeElement {
    fn draw(
        &self,
        frame: &mut R::Frame<'_, '_>,
        _src: Rectangle<f64, BufferCoords>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        _opaque_regions: &[Rectangle<i32, Physical>],
        _cache: Option<&UserDataMap>,
    ) -> Result<(), R::Error> {
        for shade in &self.shades {
            let mut ops = R::effects(frame);
            ops.begin_pieces(&shade.pieces);
            let drawn = ops.draw_fill(
                FillPaint::Gradient(&shade.gradient),
                &self.area,
                &ShapePlace::identity(),
                dst,
                damage,
            );
            ops.end_pieces();
            drawn?;
        }
        Ok(())
    }
}

/// How a face of a scene is bent.
#[derive(Clone, Debug)]
pub(crate) struct SceneFold {
    pub(crate) fold: Rc<Fold>,
    /// The element of its shade keeps this id.
    pub(crate) shade: Id,
}

/// The `elements` of a flat face, front to back, on the bent one, under its shade (named
/// `shade`), which is as opaque as the face.
pub(super) fn folded<R>(
    elements: Vec<OutputElement<R>>,
    face: &SceneFold,
    shade: Id,
    opacity: f32,
) -> Vec<OutputElement<R>>
where
    R: EffectRenderer + ImportAll,
{
    let shade = ShadeElement::new(shade, &face.fold, opacity).map(OutputElement::Shade);
    let lying = elements.into_iter().filter_map(|element| {
        let lying = match element {
            OutputElement::Picture(e) => Lying::Picture(e),
            OutputElement::Plane(e) => Lying::Surface(e),
            OutputElement::Shape(e) => Lying::Shape(e),
            // The black over what a capture may not show.
            OutputElement::Solid(e) => {
                let rect = rect_from_smithay(e.geometry(1.0.into())).ok()?;
                Lying::filled(e.id().clone(), e.current_commit(), rect.to_f64(), e.color())?
            }
            // A face is made of no other.
            _ => return None,
        };
        FoldedElement::new(lying, &face.fold).map(OutputElement::Folded)
    });
    shade.into_iter().chain(lying).collect()
}
