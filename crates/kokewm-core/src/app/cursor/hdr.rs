// SPDX-License-Identifier: GPL-3.0-or-later
//! Cache the exact binary-alpha pixels offered to the cursor plane, including negative
//! results. Pointer motion changes neither the pixels nor their encoding.

use crate::elements::scene::SceneCursor;
use crate::vk_smithay::renderer::shm::ShmBuffer;
use koke_color::{EncodePlan, HdrCursorEncoder};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::MemoryBuffer;
use smithay::backend::renderer::utils::{CommitCounter, RendererSurfaceStateUserData};
use smithay::reexports::wayland_server::{Resource, backend::ObjectId};
use smithay::wayland::alpha_modifier::AlphaModifierSurfaceCachedState;
use smithay::wayland::compositor::with_states;
use std::rc::Rc;

#[derive(Debug)]
enum Image {
    Theme(Rc<[u8]>),
    Client(ObjectId, ObjectId, CommitCounter),
}

impl Image {
    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Theme(a), Self::Theme(b)) => Rc::ptr_eq(a, b),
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
pub(crate) struct HdrCursor {
    encoder: Option<(EncodePlan, Box<HdrCursorEncoder>)>,
    last: Option<CachedImage>,
}

impl HdrCursor {
    pub(crate) fn prepare(
        &mut self,
        cursor: &SceneCursor,
        plan: &EncodePlan,
    ) -> Option<MemoryBuffer> {
        if self.encoder.as_ref().is_none_or(|(was, _)| was != plan) {
            self.encoder = Some((*plan, Box::new(HdrCursorEncoder::from_encode(plan)?)));
            self.last = None;
        }
        match cursor {
            SceneCursor::Image(image) => self.encode(
                Image::Theme(image.pixels.clone()),
                (image.size.w(), image.size.h()),
                |pixels| {
                    pixels.copy_from_slice(image.pixels.get(..pixels.len())?);
                    Some(())
                },
            ),
            SceneCursor::Surface(tree) => with_states(&tree.surface, |states| {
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
            }),
        }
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
        let (_, encoder) = self.encoder.as_ref()?;
        let mut pixels = MemoryBuffer::new(Fourcc::Argb8888, size);
        let memory = read(&mut pixels)
            .and_then(|()| encoder.encode_argb8888(&mut pixels))
            .map(|()| pixels);
        self.last = Some(CachedImage {
            source: key,
            size,
            memory: memory.clone(),
        });
        memory
    }
}
