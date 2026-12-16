use crate::{
    backend::renderer::{
        Color32F, Frame, Renderer,
        element::{Element, Id, RenderElement},
        utils::{CommitCounter, DamageSet, OpaqueRegions},
    },
    render_elements,
    utils::{Buffer, Physical, Rectangle, Scale, Transform, user_data::UserDataMap},
};

render_elements! {
    pub DrmRenderElements<'a, R, E>;
    Holepunch=HolepunchRenderElement,
    Overlay=OverlayPlaneElement,
    Other=&'a E,
}

pub struct HolepunchRenderElement {
    id: Id,
    geometry: Rectangle<i32, Physical>,
}

impl HolepunchRenderElement {
    pub fn from_render_element<R, E>(id: Id, element: &E, scale: impl Into<Scale<f64>>) -> Self
    where
        R: Renderer,
        E: RenderElement<R>,
    {
        HolepunchRenderElement {
            id,
            geometry: element.geometry(scale.into()),
        }
    }
}

impl<R> RenderElement<R> for HolepunchRenderElement
where
    R: Renderer,
{
    fn draw(
        &self,
        frame: &mut R::Frame<'_, '_>,
        _src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        _opaque_regions: &[Rectangle<i32, Physical>],
        _cache: Option<&UserDataMap>,
    ) -> Result<(), R::Error> {
        frame.clear(
            Color32F::TRANSPARENT,
            &damage
                .iter()
                .cloned()
                .map(|mut d| {
                    d.loc += dst.loc;
                    d
                })
                .collect::<Vec<_>>(),
        )
    }
}

impl Element for HolepunchRenderElement {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        CommitCounter::default()
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        Rectangle::default()
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.geometry
    }

    fn transform(&self) -> Transform {
        Transform::Normal
    }

    fn opaque_regions(&self, _scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        OpaqueRegions::from_slice(&[Rectangle::from_size(self.geometry.size)])
    }
}

/// The stand-in [`DrmCompositor::render_frame`](super::DrmCompositor::render_frame) puts in
/// front of the primary plane's elements for an element an overlay plane above the primary
/// shows: it carries the element's opaque regions, so that nothing behind it is drawn
/// there.
#[derive(Debug)]
pub struct OverlayPlaneElement {
    id: Id,
    geometry: Rectangle<i32, Physical>,
    opaque_regions: OpaqueRegions<i32, Physical>,
}

impl OverlayPlaneElement {
    /// The stand-in of `element` at `scale`, of the id `id`, or `None` if the element has
    /// no opaque region.
    pub fn from_render_element<R, E>(id: Id, element: &E, scale: impl Into<Scale<f64>>) -> Option<Self>
    where
        R: Renderer,
        E: RenderElement<R>,
    {
        let scale = scale.into();
        let opaque_regions = element.opaque_regions(scale);
        let geometry = element.geometry(scale);

        // We use the opaque regions to create a bounding box around them to
        // create a fake geometry that only includes the opaque regions.
        // If the element is not fully opaque this can save the renderer
        // from some damage when the element is moved.
        let mut opaque_geometry = opaque_regions
            .iter()
            .fold(Rectangle::default(), |acc, item| acc.merge(*item));

        if opaque_geometry.is_empty() {
            return None;
        }

        // Because we will move the geometry by the top-left corner of
        // the opaque geometry we calculated we have to subtract
        // that from the element local opaque regions.
        let opaque_regions = opaque_regions
            .into_iter()
            .map(|mut region| {
                region.loc -= opaque_geometry.loc;
                region
            })
            .collect();

        // Move the opaque geometry relative to the original
        // element location
        opaque_geometry.loc += geometry.loc;

        Some(OverlayPlaneElement {
            id,
            geometry: opaque_geometry,
            opaque_regions,
        })
    }
}

impl Element for OverlayPlaneElement {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        CommitCounter::default()
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        Rectangle::default()
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.geometry
    }

    fn transform(&self) -> Transform {
        Transform::Normal
    }

    fn damage_since(&self, _scale: Scale<f64>, _commit: Option<CommitCounter>) -> DamageSet<i32, Physical> {
        DamageSet::default()
    }

    fn opaque_regions(&self, _scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        OpaqueRegions::from_slice(&self.opaque_regions)
    }
}

impl<R> RenderElement<R> for OverlayPlaneElement
where
    R: Renderer,
{
    fn draw(
        &self,
        frame: &mut R::Frame<'_, '_>,
        _src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
        _cache: Option<&UserDataMap>,
    ) -> Result<(), R::Error> {
        // The plane hides what we clear, but clearing it leaves no pixel of the damage
        // we claim undefined, which a renderer that keeps its target's contents, or checks
        // that a frame draws everything it must repair, relies on. Only the damage within
        // the opaque regions: the elements behind us were drawn in the rest of our
        // geometry, the bounding box of the regions.
        let at = damage
            .iter()
            .flat_map(|damage| {
                opaque_regions
                    .iter()
                    .filter_map(move |region| damage.intersection(*region))
            })
            .map(|mut rect| {
                rect.loc += dst.loc;
                rect
            })
            .collect::<Vec<_>>();
        if at.is_empty() {
            return Ok(());
        }
        frame.clear(Color32F::TRANSPARENT, &at)
    }
}
