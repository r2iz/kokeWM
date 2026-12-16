// SPDX-License-Identifier: GPL-3.0-or-later
//! What a window (or a layer-shell surface) shows beyond SDR white, as its captures need to
//! know it (m5b-plan 4.11; ADR-029 decisions 10 and 25): whether it is an HDR window (its
//! headroom is above SDR white, `H_w > 1`: its adaptation to SDR's limit is the curve,
//! J-2584's rule for untagged and identity surfaces included), and whether its pixels may go
//! beyond SDR white at all (a surface of managed color, whose clamp on an HDR output is the
//! display's limit, or a half-float buffer, whose untagged values pass as they are).
//!
//! Each surface's decode is its color plan's (`surfaces`: the applied description and
//! representation and the buffer format); a surface without a plan is untagged.
//!
//! An output's scene shows what its windows show past the opaque surfaces in front of them
//! ([`HdrContent::shown_in`]: a covered window is not visible, ADR-029 decision 25).

use koke_color::{AdaptKind, AdaptTarget, OutputAdapt};
use koke_geom::{GlobalLogical, Point, Rect, Size};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::utils::RendererSurfaceStateUserData;
use smithay::desktop::{LayerSurface, Window};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point as SmithayPoint, Rectangle};
use smithay::wayland::alpha_modifier::AlphaModifierSurfaceCachedState;
use smithay::wayland::compositor::{SurfaceData, TraversalAction, with_surface_tree_downward};
use smithay::wayland::seat::WaylandFocus;

use super::surfaces::{plan_in, shown_format_in};
use crate::elements::scene::{SceneSnapshot, SceneWindow};
use crate::geom_bridge::global_point_f64_from_smithay;

/// What a window or a layer-shell surface (or those of an output) shows beyond SDR white.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct HdrContent {
    /// An HDR window: its headroom is above SDR white.
    pub(crate) hdr: bool,
    /// Its pixels may go beyond SDR white.
    pub(crate) beyond_white: bool,
}

impl HdrContent {
    /// What `window` (its surface tree and its popups) shows now.
    pub(crate) fn of(window: &Window) -> Self {
        Self::of_surfaces(|each| window.with_surfaces(|surface, states| each(surface, states)))
    }

    /// What the layer-shell surface `layer` (its surface tree and its popups) shows now.
    pub(crate) fn of_layer(layer: &LayerSurface) -> Self {
        Self::of_surfaces(|each| layer.with_surfaces(|surface, states| each(surface, states)))
    }

    /// What the surfaces that `surfaces` visits (one root's) show now.
    fn of_surfaces(surfaces: impl FnOnce(&mut dyn FnMut(&WlSurface, &SurfaceData))) -> Self {
        let mut decodes = Vec::new();
        let mut half_float = false;
        surfaces(&mut |_, states| {
            let plan = plan_in(states);
            let format = match &plan {
                Some(plan) => plan.format,
                None => shown_format_in(states),
            };
            half_float |= format.is_some_and(|format| {
                matches!(format.fourcc, Fourcc::Abgr16161616f | Fourcc::Xbgr16161616f)
            });
            // A surface without a plan is untagged: SDR as kokeWM has always shown it, or
            // half-float values that pass as they are.
            if let Some(decode) = plan.and_then(|plan| plan.decode) {
                decodes.push(decode);
            }
        });
        let kind = OutputAdapt::for_window(AdaptTarget::sdr(), &decodes).kind();
        Self {
            hdr: kind == AdaptKind::Curve,
            beyond_white: kind != AdaptKind::None || half_float,
        }
    }

    /// What an output's `scene` shows in the output's logical `area` (m5b-plan 4.11): its
    /// windows of which something is drawn there past what the windows in front of them hide,
    /// and its layer-shell surfaces (J-2935), which always count. A window drawn as it is (no
    /// look of fx's, no crossfade) hides what lies behind its surfaces' opaque regions (the
    /// renderer's: an opaque buffer, or the client's opaque region); one fx draws otherwise
    /// hides nothing, and shows wherever fx draws it. Its popups hide nothing, and so does
    /// everything that is not a window. While an overview mode (today's, the cube, or a
    /// declared one: J-6935) shows, every window counts (they draw the windows their own way).
    pub(crate) fn shown_in(scene: &SceneSnapshot, area: Rect<i32, GlobalLogical>) -> Self {
        let hiding = scene.overview.is_none() && scene.cube.is_none() && scene.declared.is_none();
        let mut hidden: Vec<Rect<i32, GlobalLogical>> = Vec::new();
        let mut content = Self::default();
        for w in &scene.windows {
            let as_it_is = w.visual.is_none() && w.crossfade.is_none();
            let origin = tree_origin(w);
            if as_it_is && !shows_past(&w.window, origin, area, &hidden) {
                continue;
            }
            content = content.and(Self::of(&w.window));
            if hiding && as_it_is {
                hidden.extend(opaque_rects(&w.window, origin));
            }
        }
        scene
            .layers
            .iter()
            .map(|l| Self::of_layer(&l.surface))
            .fold(content, Self::and)
    }

    /// What this and `other` show together.
    pub(crate) fn and(self, other: Self) -> Self {
        Self {
            hdr: self.hdr || other.hdr,
            beyond_white: self.beyond_white || other.beyond_white,
        }
    }
}

/// Where the origin of the surface tree of `w` is: its geometry's corner at
/// [`SceneWindow::loc`].
fn tree_origin(w: &SceneWindow) -> Point<f64, GlobalLogical> {
    let geometry = w.window.geometry().loc;
    Point::new(
        w.loc.x() - f64::from(geometry.x),
        w.loc.y() - f64::from(geometry.y),
    )
}

/// `rect` (relative to the surface tree's origin `origin`) where it is in the global space,
/// or `None` if it is empty.
fn placed(
    rect: Rectangle<i32, Logical>,
    origin: Point<f64, GlobalLogical>,
) -> Option<Rect<f64, GlobalLogical>> {
    let at = global_point_f64_from_smithay(rect.loc.to_f64());
    let size = Size::new(f64::from(rect.size.w), f64::from(rect.size.h)).ok()?;
    let rect = Rect::new(Point::new(origin.x() + at.x(), origin.y() + at.y()), size).ok()?;
    (!rect.is_empty()).then_some(rect)
}

/// Whether something of `window` (its surfaces and popups, their tree's origin at `origin`)
/// is drawn in `area` outside every one of `hidden`: what is drawn is rounded out to whole
/// logical pixels, what hides it in.
fn shows_past(
    window: &Window,
    origin: Point<f64, GlobalLogical>,
    area: Rect<i32, GlobalLogical>,
    hidden: &[Rect<i32, GlobalLogical>],
) -> bool {
    let Some(drawn) = placed(window.bbox_with_popups(), origin)
        .and_then(|bbox| bbox.round_out().ok())
        .and_then(|bbox| bbox.intersection(&area))
        .filter(|drawn| !drawn.is_empty())
    else {
        return false;
    };
    let mut left = vec![drawn];
    for hole in hidden {
        left = left.iter().flat_map(|part| part.subtract(hole)).collect();
        if left.is_empty() {
            return false;
        }
    }
    true
}

/// The opaque regions of the surfaces of `window`'s tree (not its popups), their tree's
/// origin at `origin`, rounded in to whole logical pixels: placed as the renderer places
/// each surface (the offsets of the surfaces' views), as the renderer has them; none of a
/// surface drawn at an alpha-modifier under 1.
fn opaque_rects(
    window: &Window,
    origin: Point<f64, GlobalLogical>,
) -> Vec<Rect<i32, GlobalLogical>> {
    let Some(surface) = window.wl_surface() else {
        return Vec::new();
    };
    let mut rects = Vec::new();
    with_surface_tree_downward(
        &surface,
        SmithayPoint::<i32, Logical>::from((0, 0)),
        |_, states, &at| {
            let view = states
                .data_map
                .get::<RendererSurfaceStateUserData>()
                .and_then(|data| data.lock().ok()?.view());
            match view {
                Some(view) => TraversalAction::DoChildren(at + view.offset),
                None => TraversalAction::SkipChildren,
            }
        },
        |_, states, &at| {
            let Some(data) = states.data_map.get::<RendererSurfaceStateUserData>() else {
                return;
            };
            let Ok(data) = data.lock() else {
                return;
            };
            let Some(view) = data.view() else {
                return;
            };
            // Drawn at an alpha-modifier under 1 (wp_alpha_modifier_v1), it hides nothing,
            // as Smithay's surface elements and the scene's `PlacedSurface` read it.
            let alpha = states
                .cached_state
                .get::<AlphaModifierSurfaceCachedState>()
                .current()
                .multiplier_f32()
                .unwrap_or(1.0);
            if alpha < 1.0 {
                return;
            }
            let at = at + view.offset;
            for &region in data.opaque_regions().unwrap_or_default() {
                let region = Rectangle::new(at + region.loc, region.size);
                rects.extend(placed(region, origin).and_then(|r| r.round_in()));
            }
        },
        |_, _, _| true,
    );
    rects
}

#[cfg(test)]
mod tests {
    use super::HdrContent;

    #[test]
    fn content_shown_together_is_either() {
        let hdr = HdrContent {
            hdr: true,
            beyond_white: true,
        };
        let beyond = HdrContent {
            hdr: false,
            beyond_white: true,
        };
        let sdr = HdrContent::default();
        assert_eq!(sdr.and(sdr), sdr);
        assert_eq!(sdr.and(beyond), beyond);
        assert_eq!(beyond.and(hdr), hdr);
    }
}
