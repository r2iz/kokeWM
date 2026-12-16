// SPDX-License-Identifier: GPL-3.0-or-later
//! Body 4: kokewm-core `elements/scene.rs` with `surface_elements` filled in.

use koke_geom::{GeomError, GlobalLogical, OutputFrame, Point};
use smithay::backend::renderer::element::AsRenderElements;
use smithay::backend::renderer::element::surface::WaylandSurfaceRenderElement;
use smithay::backend::renderer::{ImportAll, Renderer};
use smithay::desktop::Window;
use smithay::utils::Scale;

#[derive(Debug, Default)]
pub(crate) struct SceneSnapshot {
    pub(crate) windows: Vec<SceneWindow>,
}

#[derive(Debug)]
pub(crate) struct SceneWindow {
    pub(crate) window: Window,
    pub(crate) loc: Point<f64, GlobalLogical>,
}

pub(crate) fn surface_elements<R>(
    r: &mut R,
    scene: &SceneSnapshot,
    out: &OutputFrame,
) -> Result<Vec<WaylandSurfaceRenderElement<R>>, GeomError>
where
    R: Renderer + ImportAll,
    R::TextureId: Clone + 'static,
{
    let scale = Scale::from(out.scale().as_f64());
    let mut elements = Vec::new();
    for w in &scene.windows {
        let loc = out.snap(w.loc)?;
        elements.extend(w.window.render_elements::<WaylandSurfaceRenderElement<R>>(
            r,
            (loc.x(), loc.y()).into(),
            scale,
            1.0,
        ));
    }
    Ok(elements)
}
