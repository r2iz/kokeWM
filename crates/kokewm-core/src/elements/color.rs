// SPDX-License-Identifier: GPL-3.0-or-later
//! How the elements draw color-managed surfaces (m5b-plan 4.2 steps 3–5, W1; ADR-029
//! decisions 9, 10, 22–24 and 39; CP-M5b-0's D-2 and D-3).
//!
//! A surface's color ([`SurfaceColor`]: its decode, the same on every output, and the id of
//! the elements that draw it in that color) comes from where the scene finds it
//! ([`SurfaceColors`]: the app's plans of the applied commits). The surfaces of one root (a
//! window with its popups, a layer surface, a lock surface, an input method's popup, a
//! drag's icon) are adapted to the output together ([`RootColor`]: one `OutputAdapt` from
//! their decodes and the output's target). A surface whose decode changes nothing and whose
//! root needs no adaptation is Smithay's plain element (the identity is the plain element,
//! which direct scanout needs); any other is a [`ColorSurfaceElement`]: drawn by the
//! renderer's [`ColorRenderer::draw_surface_color`], or scanned out if eligible, under an id of its
//! color revision and of its root's adaptation, so that a new color of the surface or of its
//! root draws all of it again (m5b-plan 4.2's table of invalidations, rows 1 and 2).
//!
//! The curve does not commute with blending (D-2): under the curve, a root that shows two
//! or more surfaces is drawn into its raw layer decoded only, and the layer is adapted once
//! where it is sampled ([`AdaptStage::AfterComposite`]); a root of one surface is adapted
//! with its decode (the same pixels). The clamp and the gamut map run on each surface.

use std::fmt::Debug;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use koke_color::{AdaptKind, AdaptStage, AdaptTarget, OutputAdapt, SurfaceDecode};
use koke_render::ops::TextureColor;
use smithay::backend::renderer::element::surface::{
    WaylandSurfaceRenderElement, WaylandSurfaceTexture,
};
use smithay::backend::renderer::element::{Element, Id, Kind, RenderElement, UnderlyingStorage};
use smithay::backend::renderer::utils::{Buffer, CommitCounter, DamageSet, OpaqueRegions};
use smithay::backend::renderer::{Color32F, Frame, ImportAll, Renderer, Texture};
use smithay::desktop::{LayerSurface, Window};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::user_data::UserDataMap;
use smithay::utils::{Buffer as BufferCoords, Physical, Point, Rectangle, Scale, Transform};
use smithay::wayland::compositor::{TraversalAction, with_surface_tree_downward};

use super::commit::DrawnBits;
use super::scene::SurfaceElement;
use super::withheld::Withheld;

/// The color a surface's content is drawn in: how its samples read into the blend space,
/// and the id of the elements that draw it so (its color revision's: another one with each
/// new color, never the surface's own).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SurfaceColor {
    pub(crate) decode: SurfaceDecode,
    pub(crate) id: Id,
}

impl SurfaceColor {
    /// Whether the decode leaves the samples as they are: the identity, or untagged content
    /// (the blend space as it is, ADR-029 decision 10).
    fn passes_through(&self) -> bool {
        self.decode.is_identity() || self.decode.is_untagged()
    }
}

/// Where the elements find the colors of the surfaces they draw.
pub(crate) trait SurfaceColors: Debug {
    /// The color `surface` is drawn in; `None`: it has none (untagged), and is drawn as it
    /// is.
    fn color(&self, surface: &WlSurface) -> Option<SurfaceColor>;
}

/// The colors of one root's surfaces on one output: each surface's color, and the root's
/// adaptation to the output's target (m5b-plan 4.2's table of roots: a window's popups and
/// subsurfaces are adapted with it).
#[derive(Clone, Debug)]
pub(crate) struct RootColor {
    /// By the id of each surface's plain element.
    surfaces: Vec<(Id, SurfaceColor)>,
    adapt: OutputAdapt,
}

impl RootColor {
    /// The colors of `surfaces` that `colors` has, adapted to `target` together.
    fn of<'a>(
        colors: Option<&dyn SurfaceColors>,
        surfaces: impl IntoIterator<Item = &'a WlSurface>,
        target: AdaptTarget,
    ) -> Self {
        let surfaces: Vec<(Id, SurfaceColor)> = match colors {
            Some(colors) => surfaces
                .into_iter()
                .filter_map(|s| colors.color(s).map(|c| (Id::from_wayland_resource(s), c)))
                .collect(),
            None => Vec::new(),
        };
        let adapt = OutputAdapt::for_window(target, surfaces.iter().map(|(_, c)| &c.decode));
        Self { surfaces, adapt }
    }

    /// Whether no surface of the root has a color: all of them are drawn as they are.
    pub(crate) fn is_plain(&self) -> bool {
        // `OutputAdapt::for_window` adapts nothing only when every surface passes through.
        self.adapt.kind() == AdaptKind::None
    }

    /// The root's adaptation; `None` if it does nothing.
    pub(crate) fn adapt(&self) -> Option<OutputAdapt> {
        (self.adapt.kind() != AdaptKind::None).then_some(self.adapt)
    }

    /// Where the adaptation runs when the root shows `visible` surfaces (D-2).
    pub(crate) fn stage(&self, visible: usize) -> AdaptStage {
        self.adapt.stage(visible)
    }

    /// Whether the root, drawn on planes (a cube's face) with `visible` surfaces, needs its
    /// raw layer: a plane cannot sample a YCbCr surface, and under the curve two or more
    /// surfaces are adapted after their composite (D-2).
    pub(crate) fn needs_layer_on_planes(&self, visible: usize) -> bool {
        let ycbcr = self.decodes().any(|d| d.ycbcr().is_some());
        ycbcr || (self.adapt().is_some() && self.stage(visible) == AdaptStage::AfterComposite)
    }

    /// The decodes of the root's surfaces that have a color.
    pub(crate) fn decodes(&self) -> impl Iterator<Item = &SurfaceDecode> {
        self.surfaces.iter().map(|(_, c)| &c.decode)
    }

    /// How the surface of the plain element `plain` is drawn, adapted on each surface: its
    /// decode and the root's adaptation under its color's id (namespaced by the adaptation),
    /// or `None` if it is drawn as it is (it has no color, or its decode passes its samples
    /// through: the root's clamp and gamut map leave them as they are). Under the curve,
    /// every surface of the root takes it, whatever its decode: a root of one surface (the
    /// only stage of the curve on each surface) shows the same pixels as through its layer.
    pub(crate) fn surface_draw(&self, plain: &Id) -> Option<(Id, TextureColor)> {
        let color = self
            .surfaces
            .iter()
            .find(|(id, _)| id == plain)
            .map(|(_, c)| c);
        let adapt = self.adapt();
        let curve = self.adapt.kind() == AdaptKind::Curve;
        match color {
            Some(color) if !color.passes_through() => Some((
                adapted_id(&color.id, adapt),
                TextureColor::decoded(color.decode, adapt),
            )),
            // Samples that are blend-space values already, curved with their root's.
            Some(color) if curve => Some((
                adapted_id(&color.id, adapt),
                TextureColor::adapted(self.adapt),
            )),
            None if curve => Some((adapted_id(plain, adapt), TextureColor::adapted(self.adapt))),
            _ => None,
        }
    }

    /// How the surface of the plain element `plain` is drawn into a raw layer: its decode
    /// alone (the layer is the same on every output), or `None` if it is drawn as it is.
    pub(crate) fn layer_draw(&self, plain: &Id) -> Option<(Id, TextureColor)> {
        let (_, color) = self.surfaces.iter().find(|(id, _)| id == plain)?;
        (!color.passes_through())
            .then(|| (color.id.clone(), TextureColor::decoded(color.decode, None)))
    }
}

/// The surfaces of one root in the order its walk gives them: a surface's color is looked up
/// after the walk, which holds the states of each surface it is at. The first few (most roots
/// have no more) lie here without a list of their own.
#[derive(Debug, Default)]
struct RootSurfaces {
    first: [Option<WlSurface>; 4],
    rest: Vec<WlSurface>,
}

impl RootSurfaces {
    fn push(&mut self, surface: &WlSurface) {
        match self.first.iter_mut().find(|slot| slot.is_none()) {
            Some(slot) => *slot = Some(surface.clone()),
            None => self.rest.push(surface.clone()),
        }
    }

    fn iter(&self) -> impl Iterator<Item = &WlSurface> {
        self.first.iter().flatten().chain(&self.rest)
    }
}

/// The colors a scene draws its surfaces in (m5b-plan 4.2): where it finds each surface's
/// (`None`: every surface is untagged), and the target of the output it is drawn for: the
/// output's drawing color (its render state's, CP-M5b-0's D-4: the color of the frames from
/// the first one of a new color on, not the one advertised once a frame showed it); and the
/// roots drawn as black instead, in a scene of the captures' own.
#[derive(Clone, Debug)]
pub(crate) struct SceneColor {
    pub(crate) surfaces: Option<Rc<dyn SurfaceColors>>,
    pub(crate) target: AdaptTarget,
    pub(crate) withheld: Withheld,
}

impl Default for SceneColor {
    /// No surface has a color; an SDR output's target; every root is drawn as it is.
    fn default() -> Self {
        Self {
            surfaces: None,
            target: AdaptTarget::sdr(),
            withheld: Withheld::default(),
        }
    }
}

impl SceneColor {
    fn surfaces(&self) -> Option<&dyn SurfaceColors> {
        self.surfaces.as_deref()
    }

    /// The colors of the root whose surfaces `visit` gives to the closure it takes.
    fn root(&self, visit: impl FnOnce(&mut dyn FnMut(&WlSurface))) -> RootColor {
        let mut surfaces = RootSurfaces::default();
        if self.surfaces.is_some() {
            visit(&mut |surface| surfaces.push(surface));
        }
        RootColor::of(self.surfaces(), surfaces.iter(), self.target)
    }

    /// The colors of `window`'s surfaces (its surface tree's and its popups': one root).
    pub(crate) fn window(&self, window: &Window) -> RootColor {
        self.root(|each| window.with_surfaces(|surface, _| each(surface)))
    }

    /// The colors of the surface tree of `root` (one root).
    pub(crate) fn tree(&self, root: &WlSurface) -> RootColor {
        self.root(|each| {
            with_surface_tree_downward(
                root,
                (),
                |_, _, ()| TraversalAction::DoChildren(()),
                |surface, _, ()| each(surface),
                |_, _, ()| true,
            );
        })
    }

    /// The colors of `layer`'s surfaces (its tree's and its popups': one root).
    pub(crate) fn layer_surface(&self, layer: &LayerSurface) -> RootColor {
        self.root(|each| layer.with_surfaces(|surface, _| each(surface)))
    }

    /// The adaptation of an image of decoded surfaces whose decodes were `decodes` (a
    /// snapshot's, a crossfade's old and new contents: D-3), to the scene's target; `None`
    /// if it does nothing.
    pub(crate) fn adapt_of<'a>(
        &self,
        decodes: impl IntoIterator<Item = &'a SurfaceDecode>,
    ) -> Option<OutputAdapt> {
        let adapt = OutputAdapt::for_window(self.target, decodes);
        (adapt.kind() != AdaptKind::None).then_some(adapt)
    }
}

/// A root's raw layer (its surfaces composited and decoded alone) drawn where they are,
/// adapted once (CP-M5b-0's D-2: a root of two or more surfaces under the curve). Its commit
/// follows the layer's contents; it has no opaque region.
#[derive(Debug)]
pub(crate) struct LayerElement<T> {
    id: Id,
    commit: CommitCounter,
    texture: T,
    src: Rectangle<f64, BufferCoords>,
    geometry: Rectangle<i32, Physical>,
    adapt: OutputAdapt,
    surfaces: Vec<Id>,
}

impl<T> LayerElement<T> {
    /// `src` of `texture` (a layer) over `geometry`, adapted by `adapt`, under `id` and
    /// `commit`; it shows the surfaces whose plain elements' ids are `surfaces`.
    pub(crate) fn new(
        id: Id,
        commit: CommitCounter,
        texture: T,
        src: Rectangle<f64, BufferCoords>,
        geometry: Rectangle<i32, Physical>,
        adapt: OutputAdapt,
        surfaces: Vec<Id>,
    ) -> Self {
        Self {
            id,
            commit,
            texture,
            src,
            geometry,
            adapt,
            surfaces,
        }
    }

    /// The ids of the plain elements of the surfaces the layer shows.
    pub(crate) fn surface_ids(&self) -> &[Id] {
        &self.surfaces
    }

    /// The adaptation it draws the layer with.
    #[cfg(test)]
    pub(crate) fn adapt(&self) -> OutputAdapt {
        self.adapt
    }
}

impl<T> Element for LayerElement<T> {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.commit
    }

    fn src(&self) -> Rectangle<f64, BufferCoords> {
        self.src
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.geometry
    }
}

impl<R, T> RenderElement<R> for LayerElement<T>
where
    R: ColorRenderer<TextureId = T>,
{
    fn draw(
        &self,
        frame: &mut R::Frame<'_, '_>,
        src: Rectangle<f64, BufferCoords>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        _opaque_regions: &[Rectangle<i32, Physical>],
        _cache: Option<&UserDataMap>,
    ) -> Result<(), R::Error> {
        R::draw_surface_color(
            frame,
            &self.texture,
            src,
            dst,
            damage,
            &[],
            Transform::Normal,
            1.0,
            TextureColor::adapted(self.adapt),
        )
    }
}

/// The id of an element that draws in `color`'s revision adapted by `adapt`: the revision's
/// id, namespaced by the adaptation if there is one (another adaptation of the same surface,
/// when its root's headroom changes, is another element: it is drawn whole).
pub(crate) fn adapted_id(id: &Id, adapt: Option<OutputAdapt>) -> Id {
    match adapt {
        None => id.clone(),
        Some(adapt) => id.namespaced(adapt_key(&adapt)),
    }
}

/// What an adaptation draws, as [`adapt_key`] names it: its kind, its limit's bits and its
/// gamut. Its Debug prints its curve's knee and two matrices besides, which koke-color makes
/// from the limit (`0.8 · limit`) and as constants: a koke-color test pins that the three tell
/// every adaptation it makes apart.
impl DrawnBits for OutputAdapt {
    fn feed<H: Hasher>(&self, h: &mut H) {
        self.kind().hash(h);
        self.target().limit().feed(h);
        self.target().gamut().hash(h);
    }
}

/// A number that names what `adapt` does: its kind, its limit and its gamut.
pub(crate) fn adapt_key(adapt: &OutputAdapt) -> usize {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    adapt.kind().hash(&mut hasher);
    adapt.target().limit().to_bits().hash(&mut hasher);
    adapt.target().gamut().hash(&mut hasher);
    hasher.finish() as usize
}

/// A renderer whose frames draw textures in a color (ADR-029 decisions 22–24): a
/// color-managed surface's decode and its root's adaptation, or a layer's adaptation.
///
/// The accessor lives on the renderer, as `EffectRenderer::effects` does, because a generic
/// higher-ranked bound on `R::Frame<'f, 'b>` does not compile against Smithay's frame GAT.
pub(crate) trait ColorRenderer: Renderer {
    /// Draws `texture` into `frame` as `Frame::render_texture_from_to` draws it, its samples
    /// read into the blend space by `color` before the alpha.
    #[expect(
        clippy::too_many_arguments,
        reason = "Frame::render_texture_from_to's arguments and the color"
    )]
    fn draw_surface_color<'f, 'b>(
        frame: &mut Self::Frame<'f, 'b>,
        texture: &Self::TextureId,
        src: Rectangle<f64, BufferCoords>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
        src_transform: Transform,
        alpha: f32,
        color: TextureColor,
    ) -> Result<(), Self::Error>
    where
        'b: 'f;
}

/// A surface drawn in a color (m5b-plan 0 章, 3 の 15: the plan's `ColorSurfaceElement`):
/// Smithay's surface element under the id of its color, its samples drawn through the
/// renderer's [`ColorRenderer::draw_surface_color`]. Everything else is the surface's: its
/// geometry, damage, opaque regions, alpha and client buffer (so that the frame holds and
/// releases it, and the surface's frame callbacks and presentation, which follow its
/// output, come as for its plain element). Never a candidate for a plane (ADR-029 decision
/// 27: color-managed content is composited).
#[derive(Debug)]
pub(crate) struct ColorSurfaceElement<R: Renderer> {
    id: Id,
    surface: SurfaceElement<R>,
    color: TextureColor,
}

impl<R: Renderer + ImportAll> ColorSurfaceElement<R> {
    /// `surface` drawn in `color` under `id`.
    pub(crate) fn new(
        surface: WaylandSurfaceRenderElement<R>,
        id: Id,
        color: TextureColor,
    ) -> Self {
        Self {
            id,
            surface: SurfaceElement(surface),
            color,
        }
    }

    /// The client buffer the element samples.
    pub(crate) fn buffer(&self) -> &Buffer {
        self.surface.buffer()
    }

    /// The color it draws its samples in.
    pub(crate) fn color(&self) -> TextureColor {
        self.color
    }

    pub(super) fn surface(&self) -> &WaylandSurfaceRenderElement<R> {
        &self.surface.0
    }

    /// The id of the surface's plain element.
    pub(crate) fn surface_id(&self) -> &Id {
        self.surface.id()
    }
}

impl<R: Renderer + ImportAll> Element for ColorSurfaceElement<R> {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.surface.current_commit()
    }

    fn location(&self, scale: Scale<f64>) -> Point<i32, Physical> {
        self.surface.location(scale)
    }

    fn src(&self) -> Rectangle<f64, BufferCoords> {
        self.surface.src()
    }

    fn transform(&self) -> Transform {
        self.surface.transform()
    }

    fn geometry(&self, scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.surface.geometry(scale)
    }

    fn damage_since(
        &self,
        scale: Scale<f64>,
        commit: Option<CommitCounter>,
    ) -> DamageSet<i32, Physical> {
        self.surface.damage_since(scale, commit)
    }

    fn opaque_regions(&self, scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        self.surface.opaque_regions(scale)
    }

    fn alpha(&self) -> f32 {
        self.surface.alpha()
    }

    fn kind(&self) -> Kind {
        if self
            .color
            .adapt
            .is_some_and(|adapt| adapt.kind() == AdaptKind::Curve)
        {
            Kind::Unspecified
        } else {
            self.surface.kind()
        }
    }
}

impl<R> RenderElement<R> for ColorSurfaceElement<R>
where
    R: ColorRenderer + ImportAll,
    R::TextureId: Texture + 'static,
{
    /// A single-pixel buffer is drawn as a solid of its color decoded and adapted (the CPU
    /// reference of the GPU's: `SurfaceDecode::apply`, `OutputAdapt::apply`).
    fn draw(
        &self,
        frame: &mut R::Frame<'_, '_>,
        src: Rectangle<f64, BufferCoords>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
        _cache: Option<&UserDataMap>,
    ) -> Result<(), R::Error> {
        match self.surface.0.texture() {
            WaylandSurfaceTexture::Texture(texture) => R::draw_surface_color(
                frame,
                texture,
                src,
                dst,
                damage,
                opaque_regions,
                self.surface.transform(),
                self.surface.alpha(),
                self.color,
            ),
            WaylandSurfaceTexture::SolidColor(color) => {
                let color = solid_in(self.color, *color) * self.surface.alpha();
                frame.draw_solid(dst, damage, color)
            }
        }
    }

    fn underlying_storage(&self, renderer: &mut R) -> Option<UnderlyingStorage<'_>> {
        if self.kind() != Kind::ScanoutCandidate {
            return None;
        }
        self.surface.underlying_storage(renderer)
    }
}

/// A premultiplied single-pixel color read by `color` into the blend space.
pub(super) fn solid_in(color: TextureColor, solid: Color32F) -> Color32F {
    let mut rgba = solid.components().map(f64::from);
    if let Some(decode) = color.decode {
        rgba = decode.apply(rgba);
    }
    if let Some(adapt) = color.adapt {
        rgba = adapt.apply(rgba);
    }
    let [r, g, b, a] = rgba.map(|v| v as f32);
    Color32F::new(r, g, b, a)
}

#[cfg(test)]
mod tests {
    use koke_color::{
        AdaptKind, AdaptStage, AdaptTarget, BufferFormat, ImageDescription, Luminances,
        NamedPrimaries, Nits, ParametricParams, PrimariesParam, Representation, SurfaceColorState,
        SurfaceDecode, TargetGamut, Tf,
    };
    use koke_render::ops::TextureColor;
    use smithay::backend::renderer::Color32F;
    use smithay::backend::renderer::element::Id;

    use super::{RootColor, SceneColor, SurfaceColor, SurfaceColors, adapted_id, solid_in};
    use crate::elements::commit::oracle::{adaptation, assert_drawn_bits};
    use crate::testkit::fixture::Fixture;

    /// Gives every surface a color of its own, and keeps which it was asked.
    #[derive(Debug, Default)]
    struct EverySurface(std::cell::RefCell<Vec<(Id, Id)>>);

    impl SurfaceColors for EverySurface {
        fn color(&self, surface: &super::WlSurface) -> Option<SurfaceColor> {
            // As the app's plans do: the surface's states are locked while it is asked.
            smithay::wayland::compositor::with_states(surface, |_| ());
            let id = Id::new();
            let plain = Id::from_wayland_resource(surface);
            self.0.borrow_mut().push((plain, id.clone()));
            Some(SurfaceColor { decode: pq(), id })
        }
    }

    /// Every surface of a root has its color, in the order of its tree, however many it has;
    /// without a source of colors the root is plain.
    #[test]
    fn a_root_of_many_surfaces_has_the_color_of_each() {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
        for asked in 1..=7 {
            let window = fixture.state().windows().iter().next().expect("one").1;
            let window = window.window().clone();
            let colors = std::rc::Rc::new(EverySurface::default());
            let scene = SceneColor {
                surfaces: Some(colors.clone()),
                ..SceneColor::default()
            };
            let tree = scene.tree(window.toplevel().expect("a toplevel").wl_surface());
            assert_eq!(tree.decodes().count(), asked);
            colors.0.borrow_mut().clear();
            let root = scene.window(&window);
            let told = colors.0.borrow();
            assert_eq!(told.len(), asked);
            for (plain, id) in told.iter() {
                assert_eq!(root.layer_draw(plain).expect("its color").0, *id);
            }
            assert!(SceneColor::default().window(&window).is_plain());

            client
                .create_subsurface(toplevel, (asked as i32, 0))
                .expect("a subsurface");
            client.commit(toplevel).expect("a commit");
            fixture.roundtrip(&mut client).expect("a roundtrip");
        }
    }

    /// Judgment-log 146.1: an adaptation is fed by what `adapt_key` names (its kind, its
    /// limit's bits and its gamut), which tell apart what its Debug text did.
    #[test]
    fn an_adaptation_feeds_its_kind_limit_and_gamut() {
        let bases = [
            (AdaptKind::Curve, 4.0, TargetGamut::Bt2020),
            (AdaptKind::ClampOnly, 1.5, TargetGamut::Bt709),
            (AdaptKind::None, 1.0, TargetGamut::Bt709),
        ];
        for (kind, limit, gamut) in bases {
            let adapt = adaptation(kind, limit, gamut).expect("an adaptation koke-color makes");
            assert_drawn_bits(&adapt);
            assert_drawn_bits(&Some(adapt));
        }
    }

    fn decode(tf: Tf, primaries: NamedPrimaries) -> SurfaceDecode {
        let description = ImageDescription::parametric(ParametricParams {
            tf: Some(tf),
            primaries: Some(PrimariesParam::Named(primaries)),
            ..ParametricParams::default()
        })
        .expect("a description");
        SurfaceDecode::from_state(&SurfaceColorState {
            description: Some(description),
            representation: Representation::default(),
            format: BufferFormat::Unorm8Rgb,
        })
        .expect("a decode")
    }

    fn pq() -> SurfaceDecode {
        decode(Tf::St2084Pq, NamedPrimaries::Bt2020)
    }

    fn gamma22() -> SurfaceDecode {
        decode(Tf::Gamma22, NamedPrimaries::Srgb)
    }

    /// An SDR description mastered up to `peak` cd/m² over 203 (headroom `peak / 203`).
    fn bright_sdr(peak: f64) -> SurfaceDecode {
        let nits = |v| Nits::new(v).expect("a luminance");
        let description = ImageDescription::parametric(ParametricParams {
            tf: Some(Tf::Gamma22),
            primaries: Some(PrimariesParam::Named(NamedPrimaries::Bt2020)),
            luminances: Some(Luminances::new(nits(0.2), nits(peak), nits(203.0)).expect("ok")),
            ..ParametricParams::default()
        })
        .expect("a description");
        SurfaceDecode::from_state(&SurfaceColorState {
            description: Some(description),
            representation: Representation::default(),
            format: BufferFormat::Unorm8Rgb,
        })
        .expect("a decode")
    }

    fn root(colors: &[(Id, SurfaceDecode)], target: AdaptTarget) -> RootColor {
        let surfaces: Vec<(Id, SurfaceColor)> = colors
            .iter()
            .map(|(plain, decode)| {
                (
                    plain.clone(),
                    SurfaceColor {
                        decode: *decode,
                        id: Id::new(),
                    },
                )
            })
            .collect();
        let adapt =
            koke_color::OutputAdapt::for_window(target, surfaces.iter().map(|(_, c)| &c.decode));
        RootColor { surfaces, adapt }
    }

    fn hdr(limit: f64) -> AdaptTarget {
        AdaptTarget::new(limit, TargetGamut::Bt2020).expect("a target")
    }

    /// m5b-plan 3 の 15: a root of untagged and identity surfaces is plain on every output
    /// (no adaptation, every surface its plain element); in the layer too.
    #[test]
    fn untagged_and_identity_surfaces_are_plain() {
        let (a, b, none) = (Id::new(), Id::new(), Id::new());
        for target in [AdaptTarget::sdr(), hdr(4.9), hdr(0.5)] {
            let color = root(&[(a.clone(), gamma22())], target);
            assert!(color.is_plain());
            assert_eq!(color.adapt(), None);
            assert_eq!(color.surface_draw(&a), None);
            assert_eq!(color.surface_draw(&b), None, "no color at all");
            assert_eq!(color.layer_draw(&a), None);
            assert!(root(&[], target).is_plain());
            assert_eq!(root(&[], target).surface_draw(&none), None);
        }
    }

    /// ADR-029 decision 10 and D-2: a PQ surface on SDR is decoded and curved; an untagged
    /// surface of its root (an OSD) takes the same curve, alone, under its own adapted id;
    /// the layer draws the decode alone. Two visible surfaces under the curve are adapted
    /// after their composite.
    #[test]
    fn a_curved_root_adapts_every_surface_and_its_layer_decodes_only() {
        let (video, osd) = (Id::new(), Id::new());
        let color = root(&[(video.clone(), pq())], AdaptTarget::sdr());
        assert!(!color.is_plain());
        let adapt = color.adapt().expect("an adaptation");
        assert_eq!(adapt.kind(), AdaptKind::Curve);
        let (id, drawn) = color.surface_draw(&video).expect("in color");
        assert_eq!(drawn, TextureColor::decoded(pq(), Some(adapt)));
        assert_ne!(id, video, "not the plain element's id");
        let (osd_id, osd_drawn) = color.surface_draw(&osd).expect("the curve");
        assert_eq!(osd_drawn, TextureColor::adapted(adapt));
        assert_ne!(osd_id, osd);
        assert_eq!(osd_id, adapted_id(&osd, Some(adapt)));
        let (layer_id, layer) = color.layer_draw(&video).expect("decoded");
        assert_eq!(layer, TextureColor::decoded(pq(), None));
        assert_ne!(layer_id, id, "the layer's is the revision's own");
        assert_eq!(color.layer_draw(&osd), None);
        assert_eq!(color.stage(1), AdaptStage::PerSurface);
        assert_eq!(color.stage(2), AdaptStage::AfterComposite);
    }

    /// D-2 and J-2353: under the clamp (the content fits the output), the passthrough
    /// surfaces stay plain and the managed one is decoded and clamped on itself, whatever
    /// how many surfaces show.
    #[test]
    fn a_clamped_root_keeps_its_passthrough_surfaces_plain() {
        let (wide, plain) = (Id::new(), Id::new());
        let color = root(
            &[
                (wide.clone(), bright_sdr(203.0)),
                (plain.clone(), gamma22()),
            ],
            AdaptTarget::sdr(),
        );
        let adapt = color.adapt().expect("the clamp");
        assert_eq!(adapt.kind(), AdaptKind::ClampOnly);
        assert!(color.surface_draw(&wide).is_some());
        assert_eq!(color.surface_draw(&plain), None);
        assert_eq!(color.stage(2), AdaptStage::PerSurface);
    }

    /// m5b-plan 4.2's table of invalidations, row 2: the same surface's element of another
    /// adaptation (its root's headroom or the output changed) is another element; of the
    /// same adaptation, the same.
    #[test]
    fn another_adaptation_is_another_element() {
        let surface = Id::new();
        let revision = SurfaceColor {
            decode: bright_sdr(600.0),
            id: Id::new(),
        };
        let draw = |target: AdaptTarget, also_pq: bool| {
            let mut surfaces = vec![(surface.clone(), revision.clone())];
            if also_pq {
                surfaces.push((
                    Id::new(),
                    SurfaceColor {
                        decode: pq(),
                        id: Id::new(),
                    },
                ));
            }
            let adapt = koke_color::OutputAdapt::for_window(
                target,
                surfaces.iter().map(|(_, c)| &c.decode),
            );
            RootColor { surfaces, adapt }
                .surface_draw(&surface)
                .expect("in color")
                .0
        };
        let on_sdr = draw(AdaptTarget::sdr(), false);
        assert_eq!(on_sdr, draw(AdaptTarget::sdr(), false), "the same");
        let on_hdr = draw(hdr(4.9), false);
        assert_ne!(on_sdr, on_hdr, "the clamp on HDR, the curve on SDR");
        let brighter_root = draw(hdr(4.9), true);
        assert_ne!(on_hdr, brighter_root, "the PQ subsurface curves the root");
        assert_ne!(on_sdr, revision.id);
    }

    /// NV12 in its default representation (BT.709 in limited range).
    fn ycbcr() -> SurfaceDecode {
        SurfaceDecode::from_state(&SurfaceColorState {
            description: None,
            representation: Representation::default(),
            format: BufferFormat::Ycbcr420(koke_color::ycbcr::CodeDepth::Bits8),
        })
        .expect("a decode")
    }

    /// J-2930 and J-2972: a root drawn on planes needs its layer for a YCbCr surface (which
    /// no plane samples), alone too, and for two or more surfaces under the curve (D-2);
    /// not for one curved surface, nor under the clamp, nor when it is plain.
    #[test]
    fn a_root_on_planes_needs_its_layer_for_ycbcr_or_for_the_curve_of_several_surfaces() {
        let (a, b) = (Id::new(), Id::new());
        let video = root(&[(a.clone(), ycbcr())], AdaptTarget::sdr());
        assert!(video.needs_layer_on_planes(1), "YCbCr");
        let curved = root(&[(a.clone(), pq())], AdaptTarget::sdr());
        assert!(!curved.needs_layer_on_planes(1), "one surface");
        assert!(
            curved.needs_layer_on_planes(2),
            "the curve after the composite"
        );
        let clamped = root(
            &[(a.clone(), bright_sdr(203.0)), (b.clone(), gamma22())],
            AdaptTarget::sdr(),
        );
        assert!(!clamped.needs_layer_on_planes(2), "the clamp runs on each");
        assert!(
            !root(&[(a, gamma22())], hdr(4.9)).needs_layer_on_planes(2),
            "plain"
        );
    }

    /// A single-pixel buffer in color is drawn as its color decoded and adapted on the CPU,
    /// as the GPU would sample it.
    #[test]
    fn a_single_pixel_in_color_is_its_decoded_solid() {
        let decode = pq();
        let adapt = koke_color::OutputAdapt::for_window(AdaptTarget::sdr(), [&decode]);
        let solid = Color32F::new(0.6, 0.5, 0.4, 1.0);
        let drawn = solid_in(TextureColor::decoded(decode, Some(adapt)), solid);
        let expected = adapt.apply(decode.apply([0.6f32, 0.5, 0.4, 1.0].map(f64::from)));
        for (got, want) in drawn.components().into_iter().zip(expected) {
            assert!((f64::from(got) - want).abs() < 1e-6, "{got} {want}");
        }
        assert_eq!(
            solid_in(TextureColor::BLEND_SPACE, solid).components(),
            solid.components()
        );
    }
}
