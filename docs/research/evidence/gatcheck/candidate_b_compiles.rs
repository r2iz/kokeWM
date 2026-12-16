#![allow(dead_code, unused)]
include!("common.rs");
trait EffectOps { type Tex; type Error; fn draw_sdf(&mut self) -> Result<(), Self::Error>; }
trait EffectRenderer: Renderer {
    type Ops<'a, 'f, 'b>: EffectOps<Tex = Self::TextureId, Error = Self::Error> where Self: 'f, 'b: 'f, 'f: 'a;
    fn effects<'a, 'f, 'b>(frame: &'a mut Self::Frame<'f, 'b>) -> Self::Ops<'a, 'f, 'b> where 'b: 'f;
}
struct VkOps<'a,'f,'b>(&'a mut VkFrame<'f,'b>);
impl EffectOps for VkOps<'_,'_,'_> { type Tex=Tex; type Error=Err_; fn draw_sdf(&mut self)->Result<(),Err_>{Ok(())} }
impl EffectRenderer for VkRenderer {
  type Ops<'a,'f,'b> = VkOps<'a,'f,'b> where Self: 'f, 'b: 'f, 'f: 'a;
  fn effects<'a,'f,'b>(frame: &'a mut VkFrame<'f,'b>) -> VkOps<'a,'f,'b> where Self: 'f, 'b: 'f { VkOps(frame) }
}
impl<'r> EffectRenderer for OutputRenderer<'r> {
  type Ops<'a,'f,'b> = VkOps<'a,'f,'b> where Self: 'f, 'b: 'f, 'f: 'a;
  fn effects<'a,'f,'b>(frame: &'a mut VkFrame<'f,'b>) -> VkOps<'a,'f,'b> where Self: 'f, 'b: 'f { VkOps(frame) }
}
struct Blur;
impl<R: EffectRenderer> RenderElement<R> for Blur {
  fn draw(&self, frame: &mut R::Frame<'_, '_>) -> Result<(), R::Error> { R::effects(frame).draw_sdf() }
}
fn render_frame<R, E>(r: &mut R, e: &[E]) where R: Renderer, E: RenderElement<R> {}
fn use_static(vk: &mut VkRenderer) { render_frame(vk, &[Blur]); }
fn use_view(vk: &mut VkRenderer) { let mut o = OutputRenderer{ r: vk }; render_frame(&mut o, &[Blur]); }
