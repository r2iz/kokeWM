// SPDX-License-Identifier: GPL-3.0-or-later
//! The elements of the cube on its output (m4-plan E12): each face seen, nearest first,
//! drawn straight in perspective (no offscreen of its own: its windows' surfaces are planes,
//! mapped by the face's map and cut off at its edges), then the scene's sky if it has one, and
//! the cube's background over the whole output.
//!
//! A face shows, front to back: its group's windows with their persistent turns and
//! decorations, the output's bottom and
//! background panels, and black. Every part is darkened by the face's light (its colors, not
//! their alpha) and named in the face's own namespace of the overview's
//! ([`EffectNamespace::overview`]), apart from the plain elements of the same surfaces. On a bent
//! face ([`SceneFold`]) every part is drawn in the face's pieces, under the face's shade
//! (`elements::folded`).
//! A surface of a single color (a single-pixel buffer: no texture) is a filled shape. A window
//! or a panel whose surfaces no plane draws as they are (a YCbCr surface; two or more under
//! the curve, CP-M5b-0's D-2) is its raw layer on one plane, when the scene carries it
//! (J-3062 for the panels: a video wallpaper's).
//!
//! One face is [`face_elements`]: the cube's, and a declared overview mode's GROUP nodes on the
//! cube's path (O2; `elements::declared`), which may leave out the panels or the black.

use koke_geom::{GeomError, Homography, OutputFrame, OutputPhysical, Rect};
use koke_render::ops::TextureColor;
use smithay::backend::renderer::element::solid::SolidColorRenderElement;
use smithay::backend::renderer::element::surface::{
    WaylandSurfaceRenderElement, WaylandSurfaceTexture, render_elements_from_surface_tree,
};
use smithay::backend::renderer::element::{AsRenderElements, Element, Id, Kind};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::backend::renderer::{Color32F, ImportAll};
use smithay::utils::{Physical, Point as SmithayPoint, Rectangle, Scale, Transform};

use super::color::{RootColor, SceneColor, adapt_key, solid_in};
use super::commit::{DrawnBits, commit_of};
use super::effect::{EffectRenderer, PlaneEffect, Radii, RoundedArea, SdfShape, ShapePlace};
use super::folded::{SceneFold, folded};
use super::plane::{PlaneElement, ShapeElement, cropped_src};
use super::scene::{
    EffectNamespace, OutputElement, SceneCube, SceneElements, SceneLayer, SceneSnapshot,
    SceneWindow, SceneWindowLayer, SurfaceElement, SurfacePlane, plane_map, popup_elements,
};
use super::sky::SkyElement;
use super::withheld::blacked_out;
use crate::geom_bridge::{
    global_point_from_smithay, point_to_smithay, rect_from_smithay, rect_to_smithay,
    render_scale_to_smithay,
};

/// The elements of `cube` on `out` (whose namespace is `effects`), front to back: see the
/// module documentation. The panels come from `scene`; the surfaces are drawn in `color`.
pub(crate) fn cube_elements<R>(
    r: &mut R,
    cube: &SceneCube,
    scene: &SceneSnapshot,
    out: &OutputFrame,
    effects: EffectNamespace,
    color: &SceneColor,
) -> SceneElements<R>
where
    R: EffectRenderer + ImportAll,
    R::TextureId: Clone + 'static,
{
    let mut drawn = SceneElements {
        elements: Vec::new(),
        unplaced: Vec::new(),
    };
    let face_rect = Rect::from_size(out.physical_size()).to_f64();
    for face in &cube.faces {
        let b = face.brightness;
        let face_draw = Face {
            place: ShapePlace {
                map: face.map,
                clip: Some(face_rect),
            },
            tint: [b, b, b, 1.0],
            windows: &face.windows,
            panels: true,
            fill: Some(&face.fill),
            fold: face.fold.as_ref(),
        };
        let parts = face_elements(
            r,
            &face_draw,
            scene,
            out,
            effects.overview(face.part),
            color,
        );
        drawn.elements.extend(parts.elements);
        drawn.unplaced.extend(parts.unplaced);
    }
    let sky = scene.sky.as_ref().and_then(|sky| SkyElement::new(sky, out));
    drawn.elements.extend(sky.map(OutputElement::Sky));
    drawn
        .elements
        .push(OutputElement::Solid(SolidColorRenderElement::new(
            cube.background.id.clone(),
            rect_to_smithay(Rect::from_size(out.physical_size())),
            // Its color alone may change (the configuration read anew: CP-M4-4 R4-3).
            commit_of(&cube.background.color),
            cube.background.color,
            Kind::Unspecified,
        )));
    drawn
}

/// A face as it is drawn (the cube's, a declared mode's GROUP node on the cube's path: O2):
/// its windows over the output's bottom and background panels over black, where they rest on
/// the output, at `place` (its map of the output's physical space and its clip there), tinted.
pub(crate) struct Face<'a> {
    pub(crate) place: ShapePlace,
    /// Premultiplied, multiplies its windows' colors; the panels' at their own alpha too, and
    /// the black's alpha (the cube's `[b, b, b, 1]`).
    pub(crate) tint: [f32; 4],
    /// Front to back.
    pub(crate) windows: &'a [SceneWindow],
    /// The output's bottom and background panels show under the windows.
    pub(crate) panels: bool,
    /// The element id of its black, if it has one.
    pub(crate) fill: Option<&'a Id>,
    /// How it is bent, in place of the map of `place`; `None`: flat.
    pub(crate) fold: Option<&'a SceneFold>,
}

/// The elements of `face` on `out` in namespace `ns`, front to back: its windows, its panels
/// (from `scene`) and its black. The surfaces are drawn in `color`.
pub(crate) fn face_elements<R>(
    r: &mut R,
    face: &Face<'_>,
    scene: &SceneSnapshot,
    out: &OutputFrame,
    ns: EffectNamespace,
    color: &SceneColor,
) -> SceneElements<R>
where
    R: EffectRenderer + ImportAll,
    R::TextureId: Clone + 'static,
{
    let mut elements = Vec::new();
    let mut unplaced = Vec::new();
    // The parts of a bent face are made where they lie on the flat one, then folded.
    let place = &match face.fold {
        Some(_) => ShapePlace {
            map: Homography::identity(),
            ..face.place
        },
        None => face.place,
    };
    let tint = face.tint;
    for w in face.windows {
        let root = color.window(&w.window);
        match window_elements(r, w, place, tint, out, ns, &root) {
            Ok(mut parts) => {
                if w.visual.is_some() && face.fold.is_none() {
                    for part in &mut parts {
                        match part {
                            OutputElement::Picture(p) => p.clip_to(*place),
                            OutputElement::Plane(p) => p.clip_to(*place),
                            OutputElement::Shape(p) => p.clip_to(*place),
                            _ => {}
                        }
                    }
                }
                elements.extend(if color.withheld.hides_window(&w.window) {
                    blacked_out(parts, None, out, ns)
                } else {
                    parts
                });
            }
            Err(e) => unplaced.push(e),
        }
    }
    let panels = [SceneLayer::Bottom, SceneLayer::Background];
    for layer in panels.into_iter().filter(|_| face.panels) {
        for shown in scene.layers.iter().filter(|shown| shown.layer == layer) {
            let loc = match out.snap(shown.loc) {
                Ok(loc) => point_to_smithay(loc),
                Err(e) => {
                    unplaced.push(e);
                    continue;
                }
            };
            let scale = render_scale_to_smithay(out.scale());
            let alpha = shown.alpha as f32;
            let surfaces = shown
                .surface
                .render_elements::<WaylandSurfaceRenderElement<R>>(r, loc, scale, 1.0);
            let tint = tint.map(|c| c * alpha);
            let root = color.layer_surface(&shown.surface);
            let layered = root
                .needs_layer_on_planes(surfaces.len())
                .then(|| {
                    let layer = shown.raw_layer.as_ref()?;
                    layer_on_face(layer, loc, out, place, tint, ns, &root)
                })
                .flatten();
            let parts = match layered {
                Some(layer) => vec![OutputElement::Picture(layer)],
                None => surfaces
                    .into_iter()
                    .filter_map(|e| surface_element(e, scale, place, tint, ns, &root))
                    .collect(),
            };
            let withheld = color.withheld.hides_tree(shown.surface.wl_surface());
            elements.extend(if withheld {
                blacked_out(parts, None, out, ns)
            } else {
                parts
            });
        }
    }
    if let (Some(fill_id), Some(clip)) = (face.fill, place.clip) {
        let fill = SdfShape::Fill {
            area: RoundedArea {
                rect: clip,
                radii: Radii::SQUARE,
            },
            color: Color32F::new(0.0, 0.0, 0.0, tint[3]),
        };
        // The clip is the fill's own rectangle: their one edge is covered once.
        let place = ShapePlace {
            clip: None,
            ..*place
        };
        // Its alpha is the tint's: a face fading at a still place is drawn anew.
        let commit = commit_of(&(fill, place));
        if let Some(fill) = ShapeElement::projected(ns.id(fill_id), commit, fill, place) {
            elements.push(OutputElement::Shape(fill));
        }
    }
    if let Some(fold) = face.fold {
        elements = folded(elements, fold, ns.id(&fold.shade), tint[3]);
    }
    SceneElements { elements, unplaced }
}

/// A window's decorated layer or live surfaces, turned before the face's projection.
/// A window whose surfaces a plane cannot draw as they are (a YCbCr surface, which no plane
/// samples; two or more surfaces under the curve, adapted after their composite: D-2) is its
/// raw layer on one plane when the scene carries it (J-2930, J-2972; its popups, which the
/// layer shows, show on the face with it); without it, its surfaces one by one (a YCbCr
/// surface's plane draws nothing).
fn window_elements<R>(
    r: &mut R,
    w: &SceneWindow,
    place: &ShapePlace,
    tint: [f32; 4],
    out: &OutputFrame,
    ns: EffectNamespace,
    root: &RootColor,
) -> Result<Vec<OutputElement<R>>, GeomError>
where
    R: EffectRenderer + ImportAll,
    R::TextureId: Clone + 'static,
{
    let geometry = global_point_from_smithay(w.window.geometry().loc).to_f64();
    let origin = koke_geom::Point::new(w.loc.x() - geometry.x(), w.loc.y() - geometry.y());
    let loc: SmithayPoint<i32, Physical> = point_to_smithay(out.snap(origin)?);
    let mut placed = *place;
    if let Some(visual) = &w.visual {
        placed.map = plane_map(out, visual).then(&place.map);
        // The face boundary is in the space after the window's own turn.
        placed.clip = None;
    }
    let place = &placed;
    if let Some(layer) = w.layer.as_ref()
        && let Some(plane) = layer_on_face(layer, loc, out, place, tint, ns, root)
    {
        return Ok(vec![OutputElement::Picture(plane)]);
    }
    let scale = render_scale_to_smithay(out.scale());
    let surfaces: Vec<WaylandSurfaceRenderElement<R>> = match w.window.toplevel() {
        Some(toplevel) => render_elements_from_surface_tree(
            r,
            toplevel.wl_surface(),
            loc,
            scale,
            1.0,
            Kind::Unspecified,
        ),
        None => w.window.render_elements(r, loc, scale, 1.0),
    };
    let mut elements = Vec::new();
    let mut client = *place;
    if w.client_radii() != Radii::SQUARE {
        elements.extend(
            popup_elements(r, &w.window, loc, scale, 1.0)
                .into_iter()
                .filter_map(|e| surface_element(e.0, scale, place, tint, ns, root)),
        );
        let Some(geometry) = w.client_geometry(loc, out.scale()) else {
            return Ok(elements);
        };
        let rect = rect_from_smithay(geometry)?.to_f64();
        client.clip = rect.intersection(&place.clip.unwrap_or(rect));
        if client.clip.is_none() {
            return Ok(elements);
        }
    }
    elements.extend(
        surfaces
            .into_iter()
            .filter_map(|e| surface_element(e, scale, &client, tint, ns, root)),
    );
    Ok(elements)
}

/// The raw `layer` of a window or a panel (its surface tree's origin at `loc`) on a face
/// (at `place`, tinted by `tint`, in namespace `ns`): one plane of its part within the
/// face, in its root's adaptation (`root`: the layer holds the surfaces decoded). `None` if
/// the layer is not of `out`'s scale (or of another renderer), or nothing of it is within
/// the face.
fn layer_on_face<R>(
    layer: &SceneWindowLayer,
    loc: SmithayPoint<i32, Physical>,
    out: &OutputFrame,
    place: &ShapePlace,
    tint: [f32; 4],
    ns: EffectNamespace,
    root: &RootColor,
) -> Option<PlaneElement<R>>
where
    R: EffectRenderer + ImportAll,
    R::TextureId: Clone + 'static,
{
    let layer = Some(layer).filter(|layer| layer.scale == out.scale())?;
    let texture = layer.texture.downcast_ref::<R::TextureId>()?;
    let geometry = Rectangle::new(loc + layer.rect.loc, layer.rect.size);
    let rect = rect_from_smithay(geometry).ok()?.to_f64();
    let part = rect.intersection(&place.clip.unwrap_or(rect))?;
    let whole =
        Rectangle::from_size((f64::from(layer.rect.size.w), f64::from(layer.rect.size.h)).into());
    let src = if part == rect {
        whole
    } else {
        cropped_src(whole, Transform::Normal, geometry.to_f64(), part)
    };
    let adapt = root.adapt();
    let effect = PlaneEffect {
        area: RoundedArea {
            rect: part,
            radii: Radii::SQUARE,
        },
        transform: place.map,
        tint,
        color: adapt.map_or(TextureColor::BLEND_SPACE, TextureColor::adapted),
    };
    let commit = commit_of(&(
        layer.revision,
        place.map,
        tint,
        part,
        adapt.as_ref().map(adapt_key),
    ));
    PlaneElement::new(
        ns.id(&layer.id),
        commit,
        texture.clone(),
        src,
        Transform::Normal,
        effect,
    )
}

/// The element of surface `e` on a face (at `place`, tinted by `tint`, in namespace `ns`):
/// a plane of its texture in its color (`root`'s; each surface adapted on its own), or a
/// filled shape of its single color; `None` if nothing of it shows.
fn surface_element<R>(
    e: WaylandSurfaceRenderElement<R>,
    scale: Scale<f64>,
    place: &ShapePlace,
    tint: [f32; 4],
    ns: EffectNamespace,
    root: &RootColor,
) -> Option<OutputElement<R>>
where
    R: EffectRenderer + ImportAll,
    R::TextureId: Clone + 'static,
{
    let id = ns.id(e.id());
    let clip = match place.clip {
        Some(clip) => clip,
        None => rect_from_smithay(e.geometry(scale)).ok()?.to_f64(),
    };
    if let WaylandSurfaceTexture::SolidColor(color) = e.texture() {
        let rect = rect_from_smithay(e.geometry(scale)).ok()?.to_f64();
        let color = match root.surface_draw(e.id()) {
            Some((_, decode)) => solid_in(decode, *color),
            None => *color,
        };
        let [r, g, b, a] = color.components();
        let shape = SdfShape::Fill {
            area: RoundedArea {
                rect: rect.intersection(&clip)?,
                radii: Radii::SQUARE,
            },
            color: Color32F::new(r * tint[0], g * tint[1], b * tint[2], a * tint[3]),
        };
        let commit = commit_of(&surface_shape_drawn(e.current_commit(), &shape, place));
        return ShapeElement::projected(id, commit, shape, *place).map(OutputElement::Shape);
    }
    let color = root.surface_draw(e.id());
    let commit = commit_of(&surface_plane_drawn(
        e.current_commit(),
        &place.map,
        tint,
        color.as_ref().map(|(id, _)| id),
    ));
    let plane = PlaneElement::of_surface_within(&e, scale, id, commit, place.map, tint, clip)?;
    let commit = commit_of(&(commit, plane.effect().area.rect, plane.src()));
    let plane = plane.with_commit(commit);
    let plane = match color {
        Some((_, color)) => plane.with_color(color),
        None => plane,
    };
    let buffer = SurfaceElement(e).buffer().clone();
    Some(OutputElement::Plane(SurfacePlane::new(plane, buffer)))
}

// A surface on a face keeps its element's id from a single color to a texture: what it draws
// starts with its kind's tag (0 a shape, 1 a plane), as `commit::commit_of` asks.

/// What a surface of commit `surface` draws on a face as `shape` at `place` (its single
/// color, tinted).
fn surface_shape_drawn<'a>(
    surface: CommitCounter,
    shape: &'a SdfShape,
    place: &'a ShapePlace,
) -> impl DrawnBits + 'a {
    (0u8, surface, shape, place)
}

/// What a surface of commit `surface` draws on a face as a plane mapped by `map`, tinted by
/// `tint`, in the color of id `color` (another color draws it whole).
fn surface_plane_drawn<'a>(
    surface: CommitCounter,
    map: &'a Homography<OutputPhysical, OutputPhysical>,
    tint: [f32; 4],
    color: Option<&'a Id>,
) -> impl DrawnBits + 'a {
    (1u8, surface, map, tint, color)
}

#[cfg(test)]
mod tests;
