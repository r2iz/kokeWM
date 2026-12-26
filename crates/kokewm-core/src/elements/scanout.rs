// SPDX-License-Identifier: GPL-3.0-or-later
//! What an output shows on its scanout alone (m6-plan 4.6 and 3 の 41; ADR-010's M6
//! addendum): shapes drawn on the output's own buffer after its encode, which no capture
//! shows (the capture indicator, `app::capture::indicator`; the agents' controls,
//! `app::agent_ui`, with their texts' rasters). Like the cursor, such a shape is
//! never in the persistent scene: to Smithay's damage tracker it is a rectangle without an
//! opaque region, damaged when it comes, changes or goes, so that the scene under it is drawn
//! and encoded again there, and the shape is then drawn over what the encode wrote.

use std::any::Any;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use koke_text::TextRaster;
use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::element::{Element, Id, RenderElement};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::utils::user_data::UserDataMap;
use smithay::utils::{Buffer, Physical, Point, Rectangle, Scale, Size};

use super::effect::{EffectRenderer, SdfShape};

/// The scanout's operations recorded into an in-progress frame.
///
/// Rectangles are in the frame's output Physical space, the same space as
/// `Frame::draw_solid`'s `dst`, before `Frame::transformation` is applied.
pub(crate) trait ScanoutOps {
    type Error;
    type Texture;

    /// Draws `shape` (where it lies), blended, on the output's own buffer after the frame's
    /// encode, limited to `damage` (relative to `dst`, the element's geometry) and to what
    /// the encode wrote: nothing of it goes to the scene, nor to a capture's encode. A frame
    /// that is no output's (a window's layer) draws nothing.
    fn draw_on_scanout(
        &mut self,
        shape: &SdfShape,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), Self::Error>;

    /// As [`Self::draw_on_scanout`], the whole of `texture` (premultiplied blend-space
    /// samples) times `tint`, one texel a pixel, its top-left corner at `at`.
    fn draw_texture_on_scanout(
        &mut self,
        texture: &Self::Texture,
        at: Point<i32, Physical>,
        tint: Color32F,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), Self::Error>;
}

/// A text's raster to show on the scanout. Each output uploads it once and keeps it while a
/// frame shows it, so keep one of a raster and clone it.
#[derive(Debug, Clone)]
pub(crate) struct ScanoutTexture {
    raster: Arc<TextRaster>,
    failed: Rc<Cell<bool>>,
}

impl ScanoutTexture {
    pub(crate) fn new(raster: Arc<TextRaster>) -> Self {
        Self {
            raster,
            failed: Rc::default(),
        }
    }

    pub(crate) fn raster(&self) -> &Arc<TextRaster> {
        &self.raster
    }

    fn size(&self) -> Option<Size<i32, Physical>> {
        let (w, h) = self.raster.size_px();
        Some((i32::try_from(w).ok()?, i32::try_from(h).ok()?).into())
    }

    /// Whether an output could not upload it (it or a clone): the frame then showed none of
    /// the scene's panels, or only not a [`ScanoutShapeElement::dispensable`] one. It stays so,
    /// also if another output could.
    pub(crate) fn upload_failed(&self) -> bool {
        self.failed.get()
    }

    /// Notes a failed upload; whether it is the first.
    pub(super) fn note_failed(&self) -> bool {
        !self.failed.replace(true)
    }
}

/// What a panel is painted with ([`ScanoutShapeElement::mixed`]).
#[derive(Debug, Clone)]
pub(crate) enum ScanoutItem {
    Shape(SdfShape),
    Texture {
        texture: ScanoutTexture,
        /// Where the raster's top-left texel goes (its [`TextRaster::pad_px`] included).
        at: Point<i32, Physical>,
        /// Multiplies the raster, premultiplied: a white raster shows this color as a shape
        /// of it would, on SDR and HDR outputs.
        tint: Color32F,
    },
}

impl ScanoutItem {
    fn reach(&self) -> Option<Rectangle<i32, Physical>> {
        match self {
            Self::Shape(shape) => shape.reach(),
            Self::Texture { texture, at, .. } => {
                let size = texture.size()?;
                at.x.checked_add(size.w)?;
                at.y.checked_add(size.h)?;
                Some(Rectangle::new(*at, size))
            }
        }
    }
}

/// A shape on the output's scanout alone ([`ScanoutOps`]), or a panel of shapes and texts,
/// as the app describes it: [`ScanoutElement`] draws it. Its geometry is the shape's reach
/// ([`SdfShape::reach`]); it has no opaque region, so the damage tracker draws what lies under
/// it wherever it is damaged.
///
/// Its commit must advance whenever the shape changes other than by its geometry.
#[derive(Debug, Clone)]
pub(crate) struct ScanoutShapeElement {
    id: Id,
    commit: CommitCounter,
    draw: Draw,
    reach: Rectangle<i32, Physical>,
    dispensable: bool,
}

#[derive(Debug, Clone)]
enum Draw {
    Shape(SdfShape),
    Group(Rc<[SdfShape]>),
    Mixed(Rc<[ScanoutItem]>),
    /// A texture of the renderer that draws it, whole, its top-left texel at the reach's, with
    /// this opacity.
    Picture(Rc<dyn Any>, f32),
}

impl ScanoutShapeElement {
    /// An element that draws `shape` on the scanout; `None` if it draws nothing.
    pub(crate) fn new(id: Id, commit: CommitCounter, shape: SdfShape) -> Option<Self> {
        Some(Self {
            id,
            commit,
            reach: shape.reach()?,
            draw: Draw::Shape(shape),
            dispensable: false,
        })
    }

    /// An immutable group, painted back to front. Track one damage rectangle for a
    /// complete panel instead of tracking each stroke of its text independently.
    pub(crate) fn group(shapes: Vec<SdfShape>) -> Option<Self> {
        let mut reach = shapes.first()?.reach()?;
        for shape in &shapes[1..] {
            reach = reach.merge(shape.reach()?);
        }
        Some(Self {
            id: Id::new(),
            commit: CommitCounter::default(),
            reach,
            draw: Draw::Group(shapes.into()),
            dispensable: false,
        })
    }

    /// As [`Self::group`], with texts among the shapes; `None` if an item draws nothing.
    pub(crate) fn mixed(items: Vec<ScanoutItem>) -> Option<Self> {
        let mut reach = items.first()?.reach()?;
        for item in &items[1..] {
            reach = reach.merge(item.reach()?);
        }
        Some(Self {
            id: Id::new(),
            commit: CommitCounter::default(),
            reach,
            draw: Draw::Mixed(items.into()),
            dispensable: false,
        })
    }

    /// The part of `texture` (of the renderer that draws the element: premultiplied
    /// blend-space samples) that lies over `at`, one texel a pixel from its top-left texel on,
    /// with `opacity`: a picture of the policy's ([`Self::is_picture`]). One of another
    /// renderer's textures draws nothing.
    pub(crate) fn picture<T: 'static>(
        id: Id,
        commit: CommitCounter,
        texture: T,
        at: Rectangle<i32, Physical>,
        opacity: f32,
    ) -> Self {
        Self {
            id,
            commit,
            reach: at,
            draw: Draw::Picture(Rc::new(texture), opacity),
            dispensable: true,
        }
    }

    /// Whether it is a [`Self::picture`]: nothing the user must see whole before they answer
    /// it, as the panels kokeWM draws itself.
    pub(crate) fn is_picture(&self) -> bool {
        matches!(self.draw, Draw::Picture(..))
    }

    /// It may be missing from a frame: if a texture of its own cannot be uploaded, the scene's
    /// other panels are still shown.
    pub(crate) fn dispensable(self) -> Self {
        Self {
            dispensable: true,
            ..self
        }
    }

    pub(super) fn is_dispensable(&self) -> bool {
        self.dispensable
    }

    /// The textures it is painted with, in order.
    pub(super) fn textures(&self) -> impl Iterator<Item = &ScanoutTexture> {
        let items: &[ScanoutItem] = match &self.draw {
            Draw::Mixed(items) => items,
            Draw::Shape(_) | Draw::Group(_) | Draw::Picture(..) => &[],
        };
        items.iter().filter_map(|item| match item {
            ScanoutItem::Texture { texture, .. } => Some(texture),
            ScanoutItem::Shape(_) => None,
        })
    }

    /// Whether an output could not show it, for want of a texture
    /// ([`ScanoutTexture::upload_failed`]).
    pub(crate) fn upload_failed(&self) -> bool {
        self.textures().any(ScanoutTexture::upload_failed)
    }
}

impl Element for ScanoutShapeElement {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.commit
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        Rectangle::from_size((f64::from(self.reach.size.w), f64::from(self.reach.size.h)).into())
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.reach
    }
}

/// A [`ScanoutShapeElement`] with its textures in the renderer that draws it.
#[derive(Debug)]
pub(crate) struct ScanoutElement<T> {
    element: ScanoutShapeElement,
    /// Of its texture items, in order; a picture's own.
    textures: Vec<T>,
}

impl<T> ScanoutElement<T> {
    /// `element`, each of its textures looked up with `import`.
    pub(super) fn new<E>(
        element: ScanoutShapeElement,
        import: impl FnMut(&ScanoutTexture) -> Result<T, E>,
    ) -> Result<Self, E>
    where
        T: Clone + 'static,
    {
        let textures = match &element.draw {
            Draw::Picture(texture, _) => texture.downcast_ref::<T>().cloned().into_iter().collect(),
            _ => element.textures().map(import).collect::<Result<_, E>>()?,
        };
        Ok(Self { element, textures })
    }

    /// `element`, which has no textures.
    pub(super) fn shapes(element: ScanoutShapeElement) -> Self {
        debug_assert!(element.textures().next().is_none());
        Self {
            element,
            textures: Vec::new(),
        }
    }
}

impl<T> Element for ScanoutElement<T> {
    fn id(&self) -> &Id {
        self.element.id()
    }

    fn current_commit(&self) -> CommitCounter {
        self.element.current_commit()
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        self.element.src()
    }

    fn geometry(&self, scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.element.geometry(scale)
    }
}

impl<R: EffectRenderer> RenderElement<R> for ScanoutElement<R::TextureId> {
    fn draw(
        &self,
        frame: &mut R::Frame<'_, '_>,
        _src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        _opaque_regions: &[Rectangle<i32, Physical>],
        _cache: Option<&UserDataMap>,
    ) -> Result<(), R::Error> {
        let damaged = |reach: Option<Rectangle<i32, Physical>>| {
            reach.is_some_and(|reach| {
                (damage.iter()).any(|r| reach.overlaps(Rectangle::new(r.loc + dst.loc, r.size)))
            })
        };
        match &self.element.draw {
            Draw::Shape(shape) => R::effects(frame).draw_on_scanout(shape, dst, damage)?,
            Draw::Group(shapes) => {
                for shape in shapes.iter().filter(|shape| damaged(shape.reach())) {
                    R::effects(frame).draw_on_scanout(shape, dst, damage)?;
                }
            }
            Draw::Picture(_, opacity) => {
                if let Some(texture) = self.textures.first() {
                    let at = self.element.reach.loc;
                    let tint = Color32F::from([*opacity; 4]);
                    R::effects(frame).draw_texture_on_scanout(texture, at, tint, dst, damage)?;
                }
            }
            Draw::Mixed(items) => {
                let mut textures = self.textures.iter();
                for item in items.iter() {
                    let texture = match item {
                        ScanoutItem::Shape(_) => None,
                        ScanoutItem::Texture { .. } => textures.next(),
                    };
                    if !damaged(item.reach()) {
                        continue;
                    }
                    let mut ops = R::effects(frame);
                    match (item, texture) {
                        (ScanoutItem::Shape(shape), _) => {
                            ops.draw_on_scanout(shape, dst, damage)?
                        }
                        (ScanoutItem::Texture { at, tint, .. }, texture) => {
                            let texture = texture.expect("one texture for each texture item");
                            ops.draw_texture_on_scanout(texture, *at, *tint, dst, damage)?;
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(all(test, feature = "testkit"))]
mod tests;
