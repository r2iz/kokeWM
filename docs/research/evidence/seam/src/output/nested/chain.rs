// SPDX-License-Identifier: GPL-3.0-or-later
//! Body 3a: kokewm-core `output/nested/chain.rs` with `acquire` and `submitted` filled in
//! (only what the presenter body needs).

use std::collections::HashMap;
use std::io;

use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::allocator::{Allocator, Slot, Swapchain};

use crate::backend::nested::{HostBufferId, HostError, HostSurface};

#[derive(Debug)]
pub(crate) struct HostBufferChain<A: Allocator<Buffer = Dmabuf>> {
    swapchain: Swapchain<A>,
    in_flight: HashMap<HostBufferId, Slot<Dmabuf>>,
}

#[derive(Debug)]
pub(crate) struct HostLease {
    slot: Slot<Dmabuf>,
    id: HostBufferId,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum ChainError {
    #[error("cannot allocate a host buffer: {0}")]
    Allocate(io::Error),
    #[error(transparent)]
    Host(#[from] HostError),
}

impl HostLease {
    pub(crate) fn dmabuf(&self) -> &Dmabuf {
        &self.slot
    }

    pub(crate) fn id(&self) -> HostBufferId {
        self.id
    }

    pub(crate) fn age(&self) -> usize {
        self.slot.age().into()
    }
}

impl<A: Allocator<Buffer = Dmabuf>> HostBufferChain<A>
where
    A::Error: Send + Sync + 'static,
{
    pub(crate) fn acquire<H: HostSurface>(
        &mut self,
        host: &mut H,
    ) -> Result<Option<HostLease>, ChainError> {
        let Some(slot) = self
            .swapchain
            .acquire()
            .map_err(|e| ChainError::Allocate(io::Error::other(e)))?
        else {
            return Ok(None);
        };
        let id = match slot.userdata().get::<HostBufferId>() {
            Some(id) => *id,
            None => {
                let id = host.register_buffer(&slot)?;
                slot.userdata().insert_if_missing(|| id);
                id
            }
        };
        Ok(Some(HostLease { slot, id }))
    }

    pub(crate) fn submitted(&mut self, lease: HostLease) {
        self.swapchain.submitted(&lease.slot);
        self.in_flight.insert(lease.id, lease.slot);
    }

    pub(crate) fn reset_buffer_ages(&mut self) {
        self.swapchain.reset_buffer_ages();
    }
}
