// SPDX-License-Identifier: GPL-3.0-or-later
//! A test-only privileged global: `zwp_fullscreen_shell_v1` (which kokeWM never offers),
//! visible only to the clients that hold a cap, through the filter Smithay's filtered
//! globals take. It records each bind with how many other bound objects were alive then,
//! as an exclusive global (the input method) cares.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use smithay::reexports::wayland_server::backend::{ClientId, GlobalId};
use smithay::reexports::wayland_server::{Client, DataInit, DisplayHandle, New};
use smithay::wayland::{Dispatch2, GlobalDispatch2};
use wayland_protocols::wp::fullscreen_shell::zv1::server::zwp_fullscreen_shell_v1::{
    self, ZwpFullscreenShellV1,
};

use super::ClientCaps;
use crate::app::State;

/// The interface of the gated global.
pub(crate) const GATED_INTERFACE: &str = "zwp_fullscreen_shell_v1";

/// One bind of the gated global.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Bind {
    pub(crate) client: ClientId,
    /// The bound objects of other clients still alive when it was bound.
    pub(crate) others_alive: usize,
}

#[derive(Debug, Default)]
struct Shared {
    binds: Vec<Bind>,
    /// The clients of the bound objects alive.
    alive: Vec<ClientId>,
}

/// The gated global on a display, and what its clients did with it.
pub(crate) struct GatedGlobal {
    shared: Arc<Mutex<Shared>>,
    _global: GlobalId,
}

impl GatedGlobal {
    /// Creates the global on `display`, visible to the clients that hold `required`.
    pub(crate) fn create(display: &DisplayHandle, required: ClientCaps) -> Self {
        let shared = Arc::<Mutex<Shared>>::default();
        let global = display.create_global::<State, ZwpFullscreenShellV1, _>(
            1,
            GlobalData {
                filter: Box::new(ClientCaps::filter(required)),
                shared: shared.clone(),
            },
        );
        Self {
            shared,
            _global: global,
        }
    }

    /// Every bind so far, in order.
    pub(crate) fn binds(&self) -> Vec<Bind> {
        lock(&self.shared).binds.clone()
    }

    /// How many bound objects are alive.
    pub(crate) fn alive(&self) -> usize {
        lock(&self.shared).alive.len()
    }
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

struct GlobalData {
    filter: Box<dyn Fn(&Client) -> bool + Send + Sync>,
    shared: Arc<Mutex<Shared>>,
}

struct ObjectData {
    shared: Arc<Mutex<Shared>>,
}

impl GlobalDispatch2<ZwpFullscreenShellV1, State> for GlobalData {
    fn bind(
        &self,
        _state: &mut State,
        _handle: &DisplayHandle,
        client: &Client,
        resource: New<ZwpFullscreenShellV1>,
        data_init: &mut DataInit<'_, State>,
    ) {
        data_init.init(
            resource,
            ObjectData {
                shared: self.shared.clone(),
            },
        );
        let mut shared = lock(&self.shared);
        let bind = Bind {
            client: client.id(),
            others_alive: shared.alive.iter().filter(|&c| *c != client.id()).count(),
        };
        shared.binds.push(bind);
        shared.alive.push(client.id());
    }

    fn can_view(&self, client: &Client) -> bool {
        (self.filter)(client)
    }
}

impl Dispatch2<ZwpFullscreenShellV1, State> for ObjectData {
    fn request(
        &self,
        _state: &mut State,
        _client: &Client,
        _resource: &ZwpFullscreenShellV1,
        request: zwp_fullscreen_shell_v1::Request,
        _handle: &DisplayHandle,
        _data_init: &mut DataInit<'_, State>,
    ) {
        assert!(
            matches!(request, zwp_fullscreen_shell_v1::Request::Release),
            "the test clients only release the gated global"
        );
    }

    fn destroyed(&self, _state: &mut State, client: ClientId, _resource: &ZwpFullscreenShellV1) {
        let mut shared = lock(&self.shared);
        if let Some(at) = shared.alive.iter().position(|c| *c == client) {
            shared.alive.remove(at);
        }
    }
}
