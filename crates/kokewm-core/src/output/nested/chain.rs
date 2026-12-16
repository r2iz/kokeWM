// SPDX-License-Identifier: GPL-3.0-or-later
//! The buffers handed to the host: Smithay's `Swapchain` plus the slots the host holds
//! until `wl_buffer.release`.
//!
//! A slot is registered with the host once, on its first acquire; the registration lives
//! in the slot's user data. When a slot is dropped (a resize, or a release after the
//! swapchain has forgotten it), its registration queues the id, and the next `acquire` or
//! `released` destroys the host `wl_buffer`. So a `wl_buffer` is destroyed only after the
//! host released it, or if it never reached the host.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io;
use std::rc::Rc;

use koke_geom::{Framebuffer, Size};
use koke_resource::census::{Census, CensusKey, Tracked};
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::allocator::{Allocator, Fourcc, Modifier};
use smithay::backend::allocator::{Slot, Swapchain};

use crate::backend::nested::{HostBufferId, HostError, HostSurface};

/// Census key: buffers registered with the host (`wl_buffer`s not yet destroyed).
pub(crate) const HOST_BUFFERS: CensusKey = CensusKey::new("nested.host_buffers");
/// Census key: committed buffers the host holds until their release.
pub(crate) const IN_FLIGHT: CensusKey = CensusKey::new("nested.in_flight");

/// The host buffer chain.
#[derive(Debug)]
pub(crate) struct HostBufferChain<A: Allocator<Buffer = Dmabuf>> {
    swapchain: Swapchain<A>,
    in_flight: HashMap<HostBufferId, HeldSlot>,
    unregister: Rc<RefCell<Vec<HostBufferId>>>,
    registered: HashMap<HostBufferId, Tracked>,
    census: Census,
    /// Buffers submitted before the latest `reset_buffer_ages` have unknown contents.
    generation: u64,
}

/// A committed slot, kept until the host releases it.
#[derive(Debug)]
struct HeldSlot {
    _slot: Slot<Dmabuf>,
    _tracked: Tracked,
}

/// A slot acquired for one frame. Owns the `Slot` (which is not `Clone`); dropping the
/// lease without [`HostBufferChain::submitted`] frees the slot.
#[derive(Debug)]
pub(crate) struct HostLease {
    slot: Slot<Dmabuf>,
    id: HostBufferId,
    age: usize,
}

/// Kept in a slot's user data: its host registration. Dropping it queues the id for
/// `unregister_buffer`, which `acquire` and `released` send.
#[derive(Debug)]
pub(crate) struct HostBufferRegistration {
    id: HostBufferId,
    queue: Rc<RefCell<Vec<HostBufferId>>>,
    /// The chain generation of the buffer's contents (set when submitted).
    contents: Cell<Option<u64>>,
}

impl Drop for HostBufferRegistration {
    fn drop(&mut self) {
        self.queue.borrow_mut().push(self.id);
    }
}

/// The chain could not provide a buffer.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ChainError {
    /// Allocating a buffer failed.
    #[error("cannot allocate a host buffer: {0}")]
    Allocate(io::Error),
    /// Registering the buffer with the host failed.
    #[error(transparent)]
    Host(#[from] HostError),
}

impl HostLease {
    /// The buffer to render into.
    pub(crate) fn dmabuf(&self) -> &Dmabuf {
        &self.slot
    }

    /// The buffer's host registration.
    pub(crate) fn id(&self) -> HostBufferId {
        self.id
    }

    /// The buffer age (0: unknown contents).
    pub(crate) fn age(&self) -> usize {
        self.age
    }
}

impl<A: Allocator<Buffer = Dmabuf>> HostBufferChain<A> {
    /// A chain of buffers of `px` in `format` with one of `modifiers`, from `alloc`,
    /// counted in `census`.
    pub(crate) fn new(
        alloc: A,
        px: Size<i32, Framebuffer>,
        format: Fourcc,
        modifiers: Vec<Modifier>,
        census: Census,
    ) -> Self {
        let (w, h) = extent(px);
        Self {
            swapchain: Swapchain::new(alloc, w, h, format, modifiers),
            in_flight: HashMap::new(),
            unregister: Rc::default(),
            registered: HashMap::new(),
            census,
            generation: 0,
        }
    }

    /// A free slot, registered with the host once per slot; `None` if every slot is taken.
    pub(crate) fn acquire<H: HostSurface>(
        &mut self,
        host: &mut H,
    ) -> Result<Option<HostLease>, ChainError>
    where
        A::Error: Send + Sync + 'static,
    {
        self.send_unregistrations(host);
        let Some(slot) = self
            .swapchain
            .acquire()
            .map_err(|e| ChainError::Allocate(io::Error::other(e)))?
        else {
            return Ok(None);
        };
        let (id, contents) = match slot.userdata().get::<HostBufferRegistration>() {
            Some(registration) => (registration.id, registration.contents.get()),
            None => {
                let id = host.register_buffer(&slot)?;
                self.registered.insert(id, self.census.track(HOST_BUFFERS));
                let queue = Rc::clone(&self.unregister);
                slot.userdata()
                    .insert_if_missing(|| HostBufferRegistration {
                        id,
                        queue,
                        contents: Cell::new(None),
                    });
                (id, None)
            }
        };
        let age = if contents == Some(self.generation) {
            usize::from(slot.age())
        } else {
            0
        };
        Ok(Some(HostLease { slot, id, age }))
    }

    /// Marks the lease's slot submitted and keeps it until the host releases it.
    pub(crate) fn submitted(&mut self, lease: HostLease) {
        self.swapchain.submitted(&lease.slot);
        if let Some(registration) = lease.slot.userdata().get::<HostBufferRegistration>() {
            registration.contents.set(Some(self.generation));
        }
        let held = HeldSlot {
            _slot: lease.slot,
            _tracked: self.census.track(IN_FLIGHT),
        };
        let previous = self.in_flight.insert(lease.id, held);
        debug_assert!(previous.is_none(), "{:?} was held twice", lease.id);
    }

    /// The host released `id`: its slot becomes free.
    pub(crate) fn released<H: HostSurface>(&mut self, id: HostBufferId, host: &mut H) {
        if self.in_flight.remove(&id).is_none() {
            tracing::debug!(?id, "the host released a buffer it does not hold");
        }
        self.send_unregistrations(host);
    }

    /// Resizes the buffers; free slots are dropped now, held slots after their release.
    pub(crate) fn resize(&mut self, px: Size<i32, Framebuffer>) {
        let (w, h) = extent(px);
        self.swapchain.resize(w, h);
    }

    /// Forgets the contents of every buffer.
    pub(crate) fn reset_buffer_ages(&mut self) {
        self.generation += 1;
    }

    /// Forgets every buffer, held or free, and destroys its host `wl_buffer` now (the
    /// protocol allows destroying a buffer the host still uses). For a presenter that goes
    /// away; the chain allocates new buffers on the next `acquire`.
    pub(crate) fn destroy_buffers<H: HostSurface>(&mut self, host: &mut H) {
        self.in_flight.clear();
        self.swapchain.reset_buffers();
        self.send_unregistrations(host);
    }

    fn send_unregistrations<H: HostSurface>(&mut self, host: &mut H) {
        let ids = std::mem::take(&mut *self.unregister.borrow_mut());
        for id in ids {
            host.unregister_buffer(id);
            self.registered.remove(&id);
        }
    }
}

/// The swapchain's buffer extent of `px`.
fn extent(px: Size<i32, Framebuffer>) -> (u32, u32) {
    let edge = |v: i32| u32::try_from(v).expect("a koke-geom size is never negative");
    (edge(px.w()), edge(px.h()))
}

#[cfg(test)]
mod tests;
