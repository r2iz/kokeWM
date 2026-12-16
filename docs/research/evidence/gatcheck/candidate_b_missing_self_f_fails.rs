#![allow(dead_code, unused)]
include!("common.rs");
pub trait EffectOps { type Tex; type Error; fn draw_sdf(&mut self) -> Result<(), Self::Error>; }
// Candidate B as written
pub trait EffectRenderer: Renderer {
    type Ops<'a, 'f, 'b>: EffectOps<Tex = Self::TextureId, Error = Self::Error> where Self: 'a, 'b: 'f, 'f: 'a;
    fn effects<'a, 'f, 'b>(frame: &'a mut Self::Frame<'f, 'b>) -> Self::Ops<'a, 'f, 'b> where 'b: 'f;
}
