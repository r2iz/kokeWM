#![allow(dead_code, unused)]
use std::fmt;
use std::marker::PhantomData;
pub trait Texture: fmt::Debug {}
pub trait Frame { type Error: std::error::Error; type TextureId: Texture;
  fn finish(self) -> Result<(), Self::Error>; }
pub trait RendererSuper: fmt::Debug {
  type Error: std::error::Error; type TextureId: Texture; type Framebuffer<'buffer>: Texture;
  type Frame<'frame, 'buffer>: Frame<Error = Self::Error, TextureId = Self::TextureId> where 'buffer: 'frame, Self: 'frame;
}
pub trait Renderer: RendererSuper {
  fn render<'frame, 'buffer>(&'frame mut self, fb: &'frame mut Self::Framebuffer<'buffer>) -> Result<Self::Frame<'frame,'buffer>, Self::Error> where 'buffer: 'frame;
}
pub trait RenderElement<R: Renderer> { fn draw(&self, frame: &mut R::Frame<'_, '_>) -> Result<(), R::Error>; }
pub trait EffectFrame<'frame, 'buffer>: Frame where 'buffer: 'frame {
  type Backdrop;
  fn draw_sdf(&mut self) -> Result<(), Self::Error>;
}
struct Blur;
impl<R> RenderElement<R> for Blur where R: Renderer, for<'frame, 'buffer> R::Frame<'frame, 'buffer>: EffectFrame<'frame, 'buffer> {
  fn draw(&self, frame: &mut R::Frame<'_, '_>) -> Result<(), R::Error> { frame.draw_sdf() }
}
#[derive(Debug)] struct Err_; impl fmt::Display for Err_ { fn fmt(&self,f:&mut fmt::Formatter)->fmt::Result{Ok(())}} impl std::error::Error for Err_{}
#[derive(Debug)] struct Tex; impl Texture for Tex {}
#[derive(Debug)] struct Fb<'b>(PhantomData<&'b mut ()>); impl Texture for Fb<'_> {}
#[derive(Debug)] struct VkRenderer;
struct VkFrame<'f,'b>(&'f mut VkRenderer, PhantomData<&'b ()>);
impl Frame for VkFrame<'_,'_> { type Error=Err_; type TextureId=Tex; fn finish(self)->Result<(),Err_>{Ok(())} }
impl<'f,'b: 'f> EffectFrame<'f,'b> for VkFrame<'f,'b> { type Backdrop=(); fn draw_sdf(&mut self)->Result<(),Err_>{Ok(())} }
impl RendererSuper for VkRenderer { type Error=Err_; type TextureId=Tex; type Framebuffer<'b>=Fb<'b>;
  type Frame<'f,'b> = VkFrame<'f,'b> where 'b:'f, Self:'f; }
impl Renderer for VkRenderer { fn render<'f,'b>(&'f mut self, fb:&'f mut Fb<'b>)->Result<VkFrame<'f,'b>,Err_> where 'b:'f { Ok(VkFrame(self,PhantomData)) } }

#[derive(Debug)] struct OutputRenderer<'a>{ r: &'a mut VkRenderer }
impl<'a> RendererSuper for OutputRenderer<'a> { type Error=Err_; type TextureId=Tex; type Framebuffer<'b>=Fb<'b>;
  type Frame<'f,'b> = VkFrame<'f,'b> where 'b:'f, Self:'f; }
impl<'a> Renderer for OutputRenderer<'a> { fn render<'f,'b>(&'f mut self, fb:&'f mut Fb<'b>)->Result<VkFrame<'f,'b>,Err_> where 'b:'f { Ok(VkFrame(&mut *self.r,PhantomData)) } }

fn render_frame<R, E>(r: &mut R, e: &[E]) where R: Renderer, E: RenderElement<R> {}
fn use_static(vk: &mut VkRenderer) { render_frame(vk, &[Blur]); }
fn use_view(vk: &mut VkRenderer) { let mut o = OutputRenderer{ r: vk }; render_frame(&mut o, &[Blur]); }
