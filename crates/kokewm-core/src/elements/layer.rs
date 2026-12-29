// SPDX-License-Identifier: GPL-3.0-or-later
//! The elements of a window's raw layer (m4-plan 3 の 10 and 39; ADR-003's M4 addendum, 4):
//! its surfaces (its popups and its surface tree) as Smithay places them for the tree's
//! origin at the physical origin, whatever any output shows (a layer-shell surface's too,
//! for the cube's faces: J-3062); the rectangle the layer covers (in `i32` whatever a client
//! places: [`bounding_rect`]); what the elements show, to tell whether the layer changed, and
//! where. A color-managed surface is drawn into the layer decoded alone (m5b-plan 4.2 step 4:
//! the layer is the same on every output; what samples it adapts it).

use koke_geom::{GeomError, OutputFrame, OutputPhysical, Rect, Scale120, Size};
use koke_render::ops::TextureColor;
use smithay::backend::renderer::ImportAll;
use smithay::backend::renderer::element::surface::{
    WaylandSurfaceRenderElement, WaylandSurfaceTexture, render_elements_from_surface_tree,
};
use smithay::backend::renderer::element::{
    AsRenderElements as _, Element, Id, Kind, render_elements,
};
use smithay::backend::renderer::utils::{Buffer, CommitCounter};
use smithay::desktop::{LayerSurface, Window};
use smithay::utils::{
    Buffer as BufferCoords, Logical, Physical, Point, Rectangle, Scale, Transform,
};

use super::color::{ColorRenderer, ColorSurfaceElement, SceneColor};
use super::effect::Radii;
use super::plane::{Sampled, cropped_src};
use super::scene::{SurfaceElement, popup_elements};
use crate::geom_bridge::{rect_from_smithay, rect_to_smithay};

render_elements! {
    /// A surface of a raw layer: Smithay's plain element, or one decoded.
    #[derive(Debug)]
    pub(crate) LayerSurfaceElement<R> where R: ColorRenderer + ImportAll;
    Plain = SurfaceElement<R>,
    Decoded = ColorSurfaceElement<R>,
}

impl<R: ColorRenderer + ImportAll> LayerSurfaceElement<R> {
    /// The client buffer the element samples.
    pub(crate) fn buffer(&self) -> &Buffer {
        match self {
            Self::Plain(e) => e.buffer(),
            Self::Decoded(e) => e.buffer(),
            Self::_GenericCatcher((_, never)) => match *never {},
        }
    }

    /// The decoded RGB sample of a layer surface that fills the entire client rectangle.
    pub(crate) fn sample_exact_client(
        &self,
        scale: Scale<f64>,
        client: Rectangle<i32, Physical>,
    ) -> Option<(Sampled<R::TextureId>, TextureColor, f32)>
    where
        R::TextureId: Clone,
    {
        let (surface, color) = match self {
            Self::Plain(e) => (e.surface(), TextureColor::BLEND_SPACE),
            Self::Decoded(e) => (e.surface(), e.color()),
            Self::_GenericCatcher((_, never)) => match *never {},
        };
        if surface.geometry(scale) != client || color.ycbcr().is_some() {
            return None;
        }
        let WaylandSurfaceTexture::Texture(texture) = surface.texture() else {
            return None;
        };
        Some((
            Sampled {
                texture: texture.clone(),
                src: surface.src(),
                transform: surface.transform(),
            },
            color,
            surface.alpha(),
        ))
    }
}

/// The surfaces of `window`, front to back: its popups, then its surface tree, the tree's
/// origin at `origin` (the physical origin for a raw layer; an X11 window's surfaces as
/// Smithay places them there), each in its decode as `color` has it. No decoration: a raw
/// layer shows the client's surfaces only.
pub(crate) fn window_layer_elements<R>(
    r: &mut R,
    window: &Window,
    origin: Point<i32, Physical>,
    scale: Scale<f64>,
    color: &SceneColor,
) -> Vec<LayerSurfaceElement<R>>
where
    R: ColorRenderer + ImportAll,
    R::TextureId: Clone + 'static,
{
    let mut elements: Vec<_> = popup_elements(r, window, origin, scale, 1.0)
        .into_iter()
        .map(|e| e.0)
        .collect();
    elements.extend(client_surfaces(r, window, origin, scale));
    decode_layer_elements(elements, &color.window(window))
}

/// The popups of a window in the blend space, separate from its clipped client tree.
pub(crate) fn popup_layer_elements<R>(
    r: &mut R,
    window: &Window,
    origin: Point<i32, Physical>,
    scale: Scale<f64>,
    color: &SceneColor,
) -> Vec<LayerSurfaceElement<R>>
where
    R: ColorRenderer + ImportAll,
    R::TextureId: Clone + 'static,
{
    decode_layer_elements(
        popup_elements(r, window, origin, scale, 1.0)
            .into_iter()
            .map(|e| e.0),
        &color.window(window),
    )
}

/// The toplevel's tree in the blend space, with its popups left for the caller to place.
pub(crate) fn client_layer_elements<R>(
    r: &mut R,
    window: &Window,
    origin: Point<i32, Physical>,
    scale: Scale<f64>,
    color: &SceneColor,
) -> Vec<LayerSurfaceElement<R>>
where
    R: ColorRenderer + ImportAll,
    R::TextureId: Clone + 'static,
{
    decode_layer_elements(
        client_surfaces(r, window, origin, scale),
        &color.window(window),
    )
}

fn client_surfaces<R>(
    r: &mut R,
    window: &Window,
    origin: Point<i32, Physical>,
    scale: Scale<f64>,
) -> Vec<WaylandSurfaceRenderElement<R>>
where
    R: ColorRenderer + ImportAll,
    R::TextureId: Clone + 'static,
{
    match window.toplevel() {
        Some(toplevel) => render_elements_from_surface_tree(
            r,
            toplevel.wl_surface(),
            origin,
            scale,
            1.0,
            Kind::Unspecified,
        ),
        None => window.render_elements(r, origin, scale, 1.0),
    }
}

fn decode_layer_elements<R>(
    elements: impl IntoIterator<Item = WaylandSurfaceRenderElement<R>>,
    root: &super::color::RootColor,
) -> Vec<LayerSurfaceElement<R>>
where
    R: ColorRenderer + ImportAll,
{
    elements
        .into_iter()
        .map(|e| match root.layer_draw(e.id()) {
            Some((id, decoded)) => {
                LayerSurfaceElement::Decoded(ColorSurfaceElement::new(e, id, decoded))
            }
            None => LayerSurfaceElement::Plain(SurfaceElement(e)),
        })
        .collect()
}

/// The surfaces of the layer-shell surface `layer` (a panel a cube's face shows), front to
/// back: its popups, then its surface tree, the tree's origin at the physical origin, each
/// in its decode as `color` has it (as [`window_layer_elements`] for a window).
pub(crate) fn layer_surface_layer_elements<R>(
    r: &mut R,
    layer: &LayerSurface,
    scale: Scale<f64>,
    color: &SceneColor,
) -> Vec<LayerSurfaceElement<R>>
where
    R: ColorRenderer + ImportAll,
    R::TextureId: Clone + 'static,
{
    let origin = Point::<i32, Physical>::from((0, 0));
    let elements: Vec<WaylandSurfaceRenderElement<R>> =
        layer.render_elements::<WaylandSurfaceRenderElement<R>>(r, origin, scale, 1.0);
    let root = color.layer_surface(layer);
    elements
        .into_iter()
        .map(|e| match root.layer_draw(e.id()) {
            Some((id, decoded)) => {
                LayerSurfaceElement::Decoded(ColorSurfaceElement::new(e, id, decoded))
            }
            None => LayerSurfaceElement::Plain(SurfaceElement(e)),
        })
        .collect()
}

/// The rectangle a raw layer covers: the bounding rectangle of its elements' geometries and
/// of `geometry` (the window's geometry in the same physical space, which a capture of the
/// window shows whole even where no surface is). `None` if that is empty, or does not fit the
/// coordinates ([`bounding_rect`]).
pub(crate) fn layer_rect<E: Element>(
    elements: &[E],
    scale: Scale<f64>,
    geometry: Rectangle<i32, Physical>,
) -> Option<Rectangle<i32, Physical>> {
    bounding_rect(
        elements
            .iter()
            .map(|e| e.geometry(scale))
            .chain(std::iter::once(geometry)),
    )
}

/// The bounding rectangle of the non-empty ones of `rects` (judgment-log 145): `None` if there
/// is none, or if it does not fit the coordinates (its edges and its size in `i32`). A client
/// places its subsurfaces anywhere, and Smithay's `Rectangle::merge` saturates past `i32`
/// (a box that no longer holds what it merged).
pub(crate) fn bounding_rect(
    rects: impl IntoIterator<Item = Rectangle<i32, Physical>>,
) -> Option<Rectangle<i32, Physical>> {
    let edges = rects
        .into_iter()
        .filter(|r| !r.is_empty())
        .map(|r| {
            let (x, y) = (i64::from(r.loc.x), i64::from(r.loc.y));
            [x, y, x + i64::from(r.size.w), y + i64::from(r.size.h)]
        })
        .reduce(|a, b| {
            [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ]
        })?;
    let [left, top, right, bottom] = edges.map(|edge| i32::try_from(edge).ok());
    let bounds = Rect::<i32, OutputPhysical>::from_edges(left?, top?, right?, bottom?).ok()?;
    Some(rect_to_smithay(bounds))
}

/// What one element of a layer shows: which surface, at which commit, where, from what
/// part of its buffer, how turned, at what alpha.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ElementState {
    id: Id,
    commit: CommitCounter,
    geometry: Rectangle<i32, Physical>,
    src: Rectangle<f64, BufferCoords>,
    transform: Transform,
    /// The alpha's bits: an alpha that changed alone changes the element whole.
    alpha_bits: u32,
}

/// What `elements` (front to back) show at `scale`, in order.
pub(crate) fn element_states<E: Element>(elements: &[E], scale: Scale<f64>) -> Vec<ElementState> {
    elements
        .iter()
        .map(|e| ElementState {
            id: e.id().clone(),
            commit: e.current_commit(),
            geometry: e.geometry(scale),
            src: e.src(),
            transform: e.transform(),
            alpha_bits: e.alpha().to_bits(),
        })
        .collect()
}

/// Where `elements` (front to back, at `scale`) show something else than `before` showed,
/// in their physical space: each element's damage since its commit then, if it stayed in
/// place; the old and the new geometry of one that moved, was resized, turned, cropped or
/// shown at another alpha; the geometry of one that came or went. `None` (all of it) if the
/// elements that stayed changed their order.
pub(crate) fn changed_area<E: Element>(
    before: &[ElementState],
    elements: &[E],
    scale: Scale<f64>,
) -> Option<Vec<Rectangle<i32, Physical>>> {
    let kept_before: Vec<&Id> = before
        .iter()
        .map(|s| &s.id)
        .filter(|id| elements.iter().any(|e| e.id() == *id))
        .collect();
    let kept_now: Vec<&Id> = elements
        .iter()
        .map(|e| e.id())
        .filter(|id| before.iter().any(|s| s.id == **id))
        .collect();
    if kept_before != kept_now {
        return None;
    }
    let mut area = Vec::new();
    for e in elements {
        let geometry = e.geometry(scale);
        match before.iter().find(|s| s.id == *e.id()) {
            Some(s)
                if s.geometry == geometry
                    && s.src == e.src()
                    && s.transform == e.transform()
                    && s.alpha_bits == e.alpha().to_bits() =>
            {
                area.extend(
                    e.damage_since(scale, Some(s.commit))
                        .into_iter()
                        .map(|d| Rectangle::new(d.loc + geometry.loc, d.size)),
                );
            }
            Some(s) => area.extend([s.geometry, geometry]),
            None => area.push(geometry),
        }
    }
    area.extend(
        before
            .iter()
            .filter(|s| elements.iter().all(|e| *e.id() != s.id))
            .map(|s| s.geometry),
    );
    area.retain(|r| !r.is_empty());
    Some(area)
}

/// A window's `geometry` (its frame, in its surface tree's logical space: Smithay's
/// `Window::geometry`) in that tree's physical space at `scale`, snapped as a capture of the
/// window places it (its corner at the capture's origin, its surfaces snapped there; ADR-010
/// decision 5), and as large as such a capture's buffer; a window drawn as one image on a
/// mesh lies on its frame so too (m4-plan E3, E5). Its corner is the origin if it cannot be
/// snapped there or negated in `i32` (a client places its geometry anywhere).
pub(crate) fn layer_geometry(
    geometry: Rectangle<i32, Logical>,
    scale: Scale120,
) -> Rectangle<i32, Physical> {
    let g = geometry;
    let size = (
        scale.logical_edge_to_physical(g.size.w).unwrap_or(0),
        scale.logical_edge_to_physical(g.size.h).unwrap_or(0),
    );
    let corner = Size::new(size.0.max(1), size.1.max(1))
        .ok()
        .and_then(|frame| {
            OutputFrame::new(
                koke_geom::Point::new(0, 0),
                frame,
                scale,
                koke_geom::Transform::Normal,
            )
            .ok()
        })
        .and_then(|frame| {
            frame
                .snap(koke_geom::Point::new(
                    -f64::from(g.loc.x),
                    -f64::from(g.loc.y),
                ))
                .ok()
        })
        // A surface's corner snapped at `i32::MIN` px is not negated past `i32` (judgment-log
        // 145): the geometry lies at the origin, as one that cannot be snapped does.
        .and_then(|surface| Some((surface.x().checked_neg()?, surface.y().checked_neg()?)))
        .unwrap_or((0, 0));
    Rectangle::new(corner.into(), size.into())
}

/// The client box at the given surface tree origin, with both edges snapped to the same
/// physical pixel grid as its surfaces and decoration.
pub(crate) fn client_geometry(
    window: &Window,
    origin: Point<i32, Physical>,
    scale: Scale120,
) -> Result<Rectangle<i32, Physical>, GeomError> {
    let g = window.geometry();
    let edge = |origin: i32, logical: i32| {
        scale
            .logical_edge_to_physical(logical)
            .ok()
            .and_then(|px| origin.checked_add(px))
            .ok_or(GeomError::Overflow)
    };
    Rect::from_edges(
        edge(origin.x, g.loc.x)?,
        edge(origin.y, g.loc.y)?,
        edge(origin.x, g.loc.x.saturating_add(g.size.w))?,
        edge(origin.y, g.loc.y.saturating_add(g.size.h))?,
    )
    .map(rect_to_smithay)
}

/// The sampled client shape shared by the renderer, decoration and pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ClientClip {
    pub(crate) rect: Rectangle<i32, Physical>,
    pub(crate) radii: Radii,
}

impl ClientClip {
    /// The point in output pixels is outside the active clip.
    pub(crate) fn excludes(self, point: koke_geom::Point<f64, OutputPhysical>) -> bool {
        let Ok(rect) = rect_from_smithay(self.rect).map(|rect| rect.to_f64()) else {
            return true;
        };
        if !rect.contains_point(point) {
            return true;
        }
        let (left, right) = (point.x() - rect.left(), rect.right() - point.x());
        let (top, bottom) = (point.y() - rect.top(), rect.bottom() - point.y());
        let radii = koke_render::ops::CornerRadii(self.radii.0).fitted(rect.width(), rect.height());
        radii
            .0
            .into_iter()
            .zip([(left, top), (right, top), (right, bottom), (left, bottom)])
            .any(|(r, (x, y))| x < r && y < r && (x - r).hypot(y - r) > r)
    }

    /// The squares of its rounded corners in output pixels, each its radius (as
    /// [`Self::excludes`] fits it) on a side: they hold every point of its box it excludes.
    pub(crate) fn corner_squares(self) -> Vec<Rect<f64, OutputPhysical>> {
        let Ok(rect) = rect_from_smithay(self.rect).map(|rect| rect.to_f64()) else {
            return Vec::new();
        };
        let radii = koke_render::ops::CornerRadii(self.radii.0).fitted(rect.width(), rect.height());
        let (left, top, right, bottom) = (rect.left(), rect.top(), rect.right(), rect.bottom());
        radii
            .0
            .into_iter()
            .zip([
                (left, top, 1.0, 1.0),
                (right, top, -1.0, 1.0),
                (right, bottom, -1.0, -1.0),
                (left, bottom, 1.0, -1.0),
            ])
            .filter(|&(r, _)| r > 0.0)
            .filter_map(|(r, (x, y, across, down))| {
                let (x2, y2) = (x + across * r, y + down * r);
                Rect::from_edges(x.min(x2), y.min(y2), x.max(x2), y.max(y2)).ok()
            })
            .collect()
    }
}

/// UV crop of an offscreen texture that covers `layer` in the surface tree's space.
pub(crate) fn sample_client<T>(
    texture: T,
    layer: Rectangle<i32, Physical>,
    tree: Point<i32, Physical>,
    client: Rectangle<i32, Physical>,
) -> Option<Sampled<T>> {
    let x = tree.x.checked_add(layer.loc.x)?;
    let y = tree.y.checked_add(layer.loc.y)?;
    let geometry = Rectangle::new((x, y).into(), layer.size);
    let bounds = rect_from_smithay(geometry).ok()?;
    let client = rect_from_smithay(client).ok()?;
    if client.is_empty() || client.intersection(&bounds)? != client {
        return None;
    }
    let whole = Rectangle::from_size((f64::from(layer.size.w), f64::from(layer.size.h)).into());
    Some(Sampled {
        texture,
        src: cropped_src(whole, Transform::Normal, geometry.to_f64(), client.to_f64()),
        transform: Transform::Normal,
    })
}

#[cfg(test)]
mod tests {
    use smithay::backend::renderer::Color32F;
    use smithay::backend::renderer::element::solid::SolidColorRenderElement;
    use smithay::backend::renderer::element::{Id, Kind};
    use smithay::backend::renderer::utils::CommitCounter;
    use smithay::utils::{Physical, Rectangle, Scale};

    use super::{changed_area, element_states, layer_geometry, layer_rect};

    fn scale() -> Scale<f64> {
        Scale::from(1.0)
    }

    fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Physical> {
        Rectangle::new((x, y).into(), (w, h).into())
    }

    fn solid(id: &Id, at: Rectangle<i32, Physical>, commit: usize) -> SolidColorRenderElement {
        SolidColorRenderElement::new(
            id.clone(),
            at,
            CommitCounter::from(commit),
            Color32F::new(1.0, 1.0, 1.0, 1.0),
            Kind::Unspecified,
        )
    }

    /// A raw layer covers its surfaces and the window's geometry, which a capture shows
    /// whole: a subsurface past the geometry, a popup above it.
    #[test]
    fn a_layer_covers_its_surfaces_and_the_windows_geometry() {
        let (a, b) = (Id::new(), Id::new());
        let elements = [
            solid(&a, rect(-10, -20, 30, 30), 1),
            solid(&b, rect(40, 10, 50, 50), 1),
        ];
        assert_eq!(
            layer_rect(&elements, scale(), rect(0, 0, 64, 48)),
            Some(rect(-10, -20, 100, 80))
        );
        let none: [SolidColorRenderElement; 0] = [];
        assert_eq!(
            layer_rect(&none, scale(), rect(0, 0, 64, 48)),
            Some(rect(0, 0, 64, 48))
        );
        assert_eq!(layer_rect(&none, scale(), rect(0, 0, 0, 0)), None);
    }

    /// Judgment-log 145 (C8-1 of the M8 review): a layer whose box does not fit `i32` has
    /// none, instead of a box Smithay's merge saturated (which no longer holds what it merged,
    /// and whose corner the moves into the layer negate): a client places a subsurface far
    /// from its root, so that the box from it to the window's geometry is wider or higher than
    /// `i32::MAX`, or its far edge lies past `i32::MAX`. A box at the limit is the layer's.
    #[test]
    fn a_layer_whose_box_does_not_fit_the_coordinates_has_none() {
        let id = Id::new();
        let geometry = rect(0, 0, 64, 48);
        for far in [
            rect(i32::MIN + 10, 0, 10, 10),
            rect(0, i32::MIN + 10, 10, 10),
            rect(i32::MAX - 5, 0, 10, 10),
            rect(0, i32::MAX - 5, 10, 10),
        ] {
            let elements = [solid(&id, far, 1)];
            assert_eq!(
                layer_rect(&elements, scale(), geometry),
                None,
                "a surface at {far:?}"
            );
        }
        let elements = [solid(&id, rect(i32::MIN + 65, 0, 10, 10), 1)];
        assert_eq!(
            layer_rect(&elements, scale(), geometry),
            Some(rect(i32::MIN + 65, 0, i32::MAX, 48)),
            "the widest box"
        );
    }

    /// Judgment-log 145 (W2C-1 of the W2 review): a window's geometry whose corner lies
    /// `i32::MIN` physical px from its surface tree's origin once snapped (a client places its
    /// subsurfaces, and its geometry over them, anywhere: 2^30 logical px at scale 2) lies at
    /// the layer's origin as a corner that cannot be snapped does, instead of its snapped
    /// corner negated past `i32`; a corner that fits is snapped as before.
    #[test]
    fn a_geometry_whose_corner_does_not_fit_the_coordinates_lies_at_the_origin() {
        let at_two = koke_geom::Scale120::from_wire(240).expect("a scale");
        let logical =
            |x, y| Rectangle::<i32, smithay::utils::Logical>::new((x, y).into(), (10, 10).into());
        assert_eq!(
            layer_geometry(logical(5, 7), at_two),
            rect(10, 14, 20, 20),
            "a corner that fits"
        );
        for (x, y) in [(1 << 30, 0), (0, 1 << 30), (-(1 << 30), 0), (0, -(1 << 30))] {
            assert_eq!(
                layer_geometry(logical(x, y), at_two),
                rect(0, 0, 20, 20),
                "a geometry at ({x}, {y})"
            );
        }
    }

    /// What changed in a layer: nothing for the same elements at the same commits; an
    /// element's damage since its last commit; both places of a moved element; the place of
    /// one that came or went; all of it when the elements changed their order.
    #[test]
    fn a_layers_change_is_where_its_elements_changed() {
        let (a, b, c) = (Id::new(), Id::new(), Id::new());
        let before = [
            solid(&a, rect(0, 0, 10, 10), 1),
            solid(&b, rect(20, 0, 10, 10), 1),
        ];
        let states = element_states(&before, scale());
        assert_eq!(changed_area(&states, &before, scale()), Some(vec![]));

        let committed = [
            solid(&a, rect(0, 0, 10, 10), 2),
            solid(&b, rect(20, 0, 10, 10), 1),
        ];
        assert_eq!(
            changed_area(&states, &committed, scale()),
            Some(vec![rect(0, 0, 10, 10)])
        );
        let moved = [
            solid(&a, rect(0, 0, 10, 10), 1),
            solid(&b, rect(25, 0, 10, 10), 1),
        ];
        assert_eq!(
            changed_area(&states, &moved, scale()),
            Some(vec![rect(20, 0, 10, 10), rect(25, 0, 10, 10)])
        );
        let swapped = [
            solid(&c, rect(40, 0, 5, 5), 1),
            solid(&a, rect(0, 0, 10, 10), 1),
        ];
        assert_eq!(
            changed_area(&states, &swapped, scale()),
            Some(vec![rect(40, 0, 5, 5), rect(20, 0, 10, 10)]),
            "c came, b went"
        );
        let reordered = [
            solid(&b, rect(20, 0, 10, 10), 1),
            solid(&a, rect(0, 0, 10, 10), 1),
        ];
        assert_eq!(changed_area(&states, &reordered, scale()), None);
    }

    /// An element whose alpha alone changed (a subsurface of alpha-modifier's: Q1-4) shows
    /// something else, all of it: the layer's state differs, and its change is the element's
    /// place.
    #[test]
    fn an_element_whose_alpha_changed_changed_where_it_is() {
        let (a, b) = (Id::new(), Id::new());
        let at = |alpha: f32| {
            [
                SolidColorRenderElement::new(
                    a.clone(),
                    rect(0, 0, 10, 10),
                    CommitCounter::from(1),
                    Color32F::new(alpha, alpha, alpha, alpha),
                    Kind::Unspecified,
                ),
                solid(&b, rect(20, 0, 10, 10), 1),
            ]
        };
        let before = at(1.0);
        let states = element_states(&before, scale());
        let faded = at(0.5);
        assert_ne!(element_states(&faded, scale()), states);
        assert_eq!(
            changed_area(&states, &faded, scale()),
            Some(vec![rect(0, 0, 10, 10), rect(0, 0, 10, 10)])
        );
    }
}
