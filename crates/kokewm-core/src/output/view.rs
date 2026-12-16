// SPDX-License-Identifier: GPL-3.0-or-later
//! Per-output views of a renderer and the output scene they borrow (ADR-003). Frozen in
//! M1a stage 0 and changed in M1b stage 0 (effects, memory imports, the encode plan) and G3
//! (koke-color's encode plan); changes go through the integrator.

use koke_geom::{Framebuffer, Size};
use smithay::backend::renderer::{ImportAll, ImportMem, RendererSuper, Texture};

use super::capture::CaptureView;
use super::presenter::PresentRenderer;
use crate::elements::effect::EffectRenderer;

/// How an output's scene is encoded into the buffers it presents: koke-color's plan, the
/// one definition of the encode (M1b G3).
pub(crate) use koke_color::EncodePlan;

/// The scene state of one output (`FakeOutputScene` in tests).
pub(crate) trait OutputSceneOps {
    /// Forgets the scene's contents: the next frame redraws it entirely.
    fn invalidate(&mut self);
    /// The scene size.
    fn size(&self) -> Size<i32, Framebuffer>;
    /// Encodes the next frames with `plan` (a new scene encodes with the SDR plan). The
    /// presented buffers then hold stale encodings: the caller invalidates
    /// (`OutputRenderState::set_color` does both).
    fn set_encode(&mut self, plan: &EncodePlan);
}

/// An output's view of the renderer that post-processes its frames (ADR-027 decision 12;
/// m4-plan E17, E18).
pub(crate) trait PostView {
    /// The output's next frame shows its scene through `warp` (on its framebuffer), its
    /// encodes reading all of it; `None`: as it is.
    fn post_process(&mut self, warp: Option<koke_render::Warp>);
}

/// An output's view of the renderer that tells which users' shaders its frames drew (G5's
/// trial and watch count only those: J-7397).
pub(crate) trait UserDrawView {
    /// The pipelines of the users' draws (effects' and UI fills') that the latest frame
    /// submitted through the renderer drew, as its common budget let them; empty for a
    /// frame that drew none or submitted nothing, and once taken.
    fn take_user_drawn(&mut self) -> Vec<koke_render::UserDrawKey>;
}

/// Makes the per-output view of a renderer that borrows the output's scene. The texture and
/// error types are fixed on the source, so every view of one source shares them.
pub(crate) trait OutputViewSource<S> {
    type Tex: Texture + Clone + 'static;
    type Err: std::error::Error + Send + Sync + 'static;
    type View<'a>: PresentRenderer
        + ImportAll
        + ImportMem
        + EffectRenderer
        + CaptureView<Error = Self::Err>
        + PostView
        + UserDrawView
        + RendererSuper<TextureId = Self::Tex, Error = Self::Err>
    where
        Self: 'a,
        S: 'a;

    /// The view of this renderer for the output whose scene is `scene`.
    fn view<'a>(&'a mut self, scene: &'a mut S) -> Self::View<'a>;
}
