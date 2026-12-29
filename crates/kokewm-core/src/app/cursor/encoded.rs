// SPDX-License-Identifier: GPL-3.0-or-later
//! The cursor's pixels as its output's encode shows them, for the cursor plane, which bypasses
//! that encode ([`CursorEncode`]). The latest are kept, and so is that there are none: pointer
//! motion changes neither the pixels nor their encoding.

use crate::elements::scene::{SceneCursor, ScenePlanePicture};
use crate::vk_smithay::renderer::shm::ShmBuffer;
use koke_color::{EncodePlan, HdrCursorEncoder, Lut3};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::MemoryBuffer;
use smithay::backend::renderer::utils::{CommitCounter, RendererSurfaceStateUserData};
use smithay::reexports::wayland_server::{Resource, backend::ObjectId};
use smithay::wayland::alpha_modifier::AlphaModifierSurfaceCachedState;
use smithay::wayland::compositor::with_states;
use std::rc::Rc;
use std::sync::Arc;

/// What an output's encode does to the pixels of its cursor.
#[derive(Copy, Clone, Debug)]
pub(crate) enum CursorEncode<'a> {
    /// It shows them as HDR10, those of a binary alpha.
    Hdr(&'a EncodePlan),
    /// It shows them through a LUT (ADR-048). A translucent pixel keeps its alpha: over what
    /// the output shows, it comes close to what the LUT makes of the two composited, and is
    /// that where the LUT is affine.
    Corrected(&'a Arc<Lut3>),
}

/// What the cursor plane is to show.
#[derive(Copy, Clone, Debug)]
pub(crate) enum PlaneCursor<'a> {
    /// The plain cursor.
    Plain(&'a SceneCursor),
    /// The picture that a cursor of the policy's is in (`SceneSnapshot::plane_picture`).
    Picture(&'a ScenePlanePicture),
}

#[derive(Debug)]
enum Encoder {
    Hdr(EncodePlan, Box<HdrCursorEncoder>),
    Corrected(Arc<Lut3>),
}

impl Encoder {
    /// `None` for a plan that is not HDR10's.
    fn of(encode: CursorEncode<'_>) -> Option<Self> {
        Some(match encode {
            CursorEncode::Hdr(plan) => {
                Self::Hdr(*plan, Box::new(HdrCursorEncoder::from_encode(plan)?))
            }
            CursorEncode::Corrected(lut) => Self::Corrected(lut.clone()),
        })
    }

    fn does(&self, encode: CursorEncode<'_>) -> bool {
        match (self, encode) {
            (Self::Hdr(was, _), CursorEncode::Hdr(plan)) => was == plan,
            (Self::Corrected(was), CursorEncode::Corrected(lut)) => Arc::ptr_eq(was, lut),
            _ => false,
        }
    }

    /// `None` for pixels it has no encoding of, which may be left half encoded.
    fn encode(&self, pixels: &mut [u8]) -> Option<()> {
        match self {
            Self::Hdr(_, encoder) => encoder.encode_argb8888(pixels),
            Self::Corrected(lut) => {
                lut.apply_argb8888(pixels);
                Some(())
            }
        }
    }
}

#[derive(Debug)]
enum Image {
    /// A theme's image, or a picture that a cursor of the policy's is in.
    Pixels(Rc<[u8]>),
    Client(ObjectId, ObjectId, CommitCounter),
}

impl Image {
    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Pixels(a), Self::Pixels(b)) => Rc::ptr_eq(a, b),
            (Self::Client(a, b, c), Self::Client(x, y, z)) => (a, b, c) == (x, y, z),
            _ => false,
        }
    }
}

#[derive(Debug)]
struct CachedImage {
    source: Image,
    size: (i32, i32),
    memory: Option<MemoryBuffer>,
}

#[derive(Debug, Default)]
pub(crate) struct EncodedCursor {
    encoder: Option<Encoder>,
    last: Option<CachedImage>,
}

impl EncodedCursor {
    /// The pixels of `cursor` after `encode`; `None` if they cannot be read or have no such
    /// encoding.
    pub(crate) fn prepare(
        &mut self,
        cursor: PlaneCursor<'_>,
        encode: CursorEncode<'_>,
    ) -> Option<MemoryBuffer> {
        if !self.encoder.as_ref().is_some_and(|e| e.does(encode)) {
            self.encoder = Some(Encoder::of(encode)?);
            self.last = None;
        }
        match cursor {
            PlaneCursor::Picture(ScenePlanePicture { pixels, size, .. }) => {
                self.encode_pixels(pixels, (size.w(), size.h()))
            }
            PlaneCursor::Plain(SceneCursor::Image(image)) => {
                self.encode_pixels(&image.pixels, (image.size.w(), image.size.h()))
            }
            PlaneCursor::Plain(SceneCursor::Surface(tree)) => {
                with_states(&tree.surface, |states| {
                    if states
                        .cached_state
                        .get::<AlphaModifierSurfaceCachedState>()
                        .current()
                        .multiplier_f32()
                        .is_some_and(|v| v < 1.0)
                    {
                        return None;
                    }
                    let state = states
                        .data_map
                        .get::<RendererSurfaceStateUserData>()?
                        .lock()
                        .ok()?;
                    let buffer = state.buffer()?;
                    let shm = ShmBuffer::of(buffer).ok()?;
                    let key = Image::Client(tree.surface.id(), buffer.id(), state.current_commit());
                    self.encode(key, (shm.size.w, shm.size.h), |pixels| {
                        shm.copy_packed(buffer, pixels).ok()
                    })
                })
            }
        }
    }

    fn encode_pixels(&mut self, pixels: &Rc<[u8]>, size: (i32, i32)) -> Option<MemoryBuffer> {
        self.encode(Image::Pixels(Rc::clone(pixels)), size, |encoded| {
            encoded.copy_from_slice(pixels.get(..encoded.len())?);
            Some(())
        })
    }

    fn encode(
        &mut self,
        key: Image,
        size: (i32, i32),
        read: impl FnOnce(&mut [u8]) -> Option<()>,
    ) -> Option<MemoryBuffer> {
        if let Some(old) = &self.last
            && old.size == size
            && old.source.same(&key)
        {
            return old.memory.clone();
        }
        // MemoryBuffer computes its packed byte count in i32.
        size.0.checked_mul(size.1)?.checked_mul(4)?;
        let encoder = self.encoder.as_ref()?;
        let mut pixels = MemoryBuffer::new(Fourcc::Argb8888, size);
        let memory = read(&mut pixels)
            .and_then(|()| encoder.encode(&mut pixels))
            .map(|()| pixels);
        self.last = Some(CachedImage {
            source: key,
            size,
            memory: memory.clone(),
        });
        memory
    }
}
