// SPDX-License-Identifier: GPL-3.0-or-later
//! Takes ownership of xdg-toplevel-icon-v1 input while the client resources are alive.

use std::sync::Arc;

use koke_geom::Scale120;
use koke_render::ShmFormat;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::XdgToplevel;
use smithay::reexports::wayland_server::protocol::{wl_buffer::WlBuffer, wl_surface::WlSurface};
use smithay::reexports::wayland_server::{
    DisplayHandle, Resource,
    backend::{ClientId, ObjectId},
};
use smithay::wayland::compositor::{Cacheable, with_states};
use smithay::wayland::shell::xdg::ToplevelSurface;
use smithay::wayland::xdg_toplevel_icon::{ToplevelIconCachedState, XdgToplevelIconHandler};

use crate::icons::{
    IconBitmap, IconSize, MAX_ICON_DIM, ProtocolIcon, ProtocolIconBudget, ProtocolIconBuffer,
    valid_icon_name,
};
use crate::vk_smithay::renderer::shm::ShmBuffer;
use crate::wm::WindowId;

use super::State;

const MAX_BUFFERS: usize = 16;
const MAX_CANDIDATES: usize = 64;
const ICON_BYTES: usize = 1024 * 1024;

#[derive(Default)]
struct IconState {
    role: Option<ObjectId>,
    icon: Option<Arc<ProtocolIcon>>,
}

impl Cacheable for IconState {
    fn commit(&mut self, _: &DisplayHandle) -> Self {
        std::mem::take(self)
    }

    fn merge_into(self, current: &mut Self, _: &DisplayHandle) {
        if self.role.is_some() {
            *current = self;
        }
    }
}

impl XdgToplevelIconHandler for State {
    fn set_icon(&mut self, toplevel: XdgToplevel, surface: WlSurface) {
        let budget = self.ui_paint.icons.protocol_budget();
        let client = toplevel.client().map(|client| client.id());
        with_states(&surface, |states| {
            let pending = std::mem::take(
                states
                    .cached_state
                    .get::<ToplevelIconCachedState>()
                    .pending(),
            );
            let Some(client) = client.as_ref() else {
                return;
            };
            let Ok(icon) = snapshot_icon(&pending, budget, client) else {
                return;
            };
            *states.cached_state.get::<IconState>().pending() = IconState {
                role: Some(toplevel.id()),
                icon,
            };
        });
    }
}

impl State {
    pub(super) fn refresh_window_icon(&mut self, id: WindowId, toplevel: &ToplevelSurface) {
        let app_id = self.client_facts(toplevel).app_id;
        self.refresh_window_icon_with_app_id(id, toplevel, &app_id);
    }

    pub(super) fn refresh_window_icon_from_facts(
        &mut self,
        id: WindowId,
        toplevel: &ToplevelSurface,
    ) {
        let scale = self.window_icon_scale(id);
        let app_id = self.windows.app_id(id).unwrap_or("");
        self.ui_paint.icons.set_sources(
            id,
            app_id,
            committed_icon(toplevel),
            IconSize::new(24.0, scale),
        );
    }

    fn refresh_window_icon_with_app_id(
        &mut self,
        id: WindowId,
        toplevel: &ToplevelSurface,
        app_id: &str,
    ) {
        let scale = self.window_icon_scale(id);
        self.ui_paint.icons.set_sources(
            id,
            app_id,
            committed_icon(toplevel),
            IconSize::new(24.0, scale),
        );
    }

    fn window_icon_scale(&self, id: WindowId) -> Scale120 {
        self.window_output(id)
            .or_else(|| self.windows.output_of(id))
            .and_then(|output| self.outputs.get(output))
            .or_else(|| self.outputs.first())
            .map_or(Scale120::ONE, |output| output.frame.scale())
    }
}

/// Returns the owned icon from the applied commit of this particular toplevel role.
pub(super) fn committed_icon(toplevel: &ToplevelSurface) -> Option<Arc<ProtocolIcon>> {
    with_states(toplevel.wl_surface(), |states| {
        let mut cached = states.cached_state.get::<IconState>();
        let current = cached.current();
        (current.role.as_ref() == Some(&toplevel.xdg_toplevel().id()))
            .then(|| current.icon.clone())
            .flatten()
    })
}

pub(super) fn forget_role(toplevel: &ToplevelSurface) {
    if !toplevel.wl_surface().is_alive() {
        return;
    }
    let role = toplevel.xdg_toplevel().id();
    with_states(toplevel.wl_surface(), |states| {
        let mut cached = states.cached_state.get::<IconState>();
        let clear = |entry: &mut IconState| {
            if entry.role.as_ref() == Some(&role) {
                *entry = IconState::default();
            }
        };
        clear(cached.pending());
        clear(cached.current());
    });
}

struct IconBudgetExhausted;

fn snapshot_icon(
    pending: &ToplevelIconCachedState,
    budget: &ProtocolIconBudget,
    client: &ClientId,
) -> Result<Option<Arc<ProtocolIcon>>, IconBudgetExhausted> {
    let name = pending
        .icon_name()
        .filter(|name| valid_icon_name(name))
        .map(|name| {
            budget
                .reserve(client, name.len())
                .map(|reservation| (name.to_owned(), reservation))
                .ok_or(IconBudgetExhausted)
        })
        .transpose()?;
    let mut remaining = ICON_BYTES - name.as_ref().map_or(0, |(name, _)| name.len());
    let buffers = pending
        .buffers()
        .iter()
        .take(MAX_CANDIDATES)
        .filter_map(|(buffer, scale)| {
            snapshot(buffer, *scale, budget, client, &mut remaining).transpose()
        })
        .take(MAX_BUFFERS)
        .collect::<Result<Vec<_>, _>>()?;
    Ok((name.is_some() || !buffers.is_empty()).then(|| Arc::new(ProtocolIcon::new(name, buffers))))
}

fn snapshot(
    buffer: &WlBuffer,
    scale: i32,
    budget: &ProtocolIconBudget,
    client: &ClientId,
    remaining: &mut usize,
) -> Result<Option<ProtocolIconBuffer>, IconBudgetExhausted> {
    let Some(scale) = u32::try_from(scale).ok().filter(|&scale| scale > 0) else {
        return Ok(None);
    };
    let Ok(shm) = ShmBuffer::of(buffer) else {
        return Ok(None);
    };
    let Ok(edge) = u32::try_from(shm.size.w) else {
        return Ok(None);
    };
    if shm.size.w != shm.size.h || !(1..=MAX_ICON_DIM).contains(&edge) {
        return Ok(None);
    }
    let opaque = match shm.layout {
        ShmFormat::Argb8888 => false,
        ShmFormat::Xrgb8888 => true,
        _ => return Ok(None),
    };
    let bytes = (edge * edge * 4) as usize;
    if bytes > *remaining {
        return Ok(None);
    }
    let reservation = budget.reserve(client, bytes).ok_or(IconBudgetExhausted)?;
    let mut rgba = vec![0; bytes];
    if shm.copy_packed(buffer, &mut rgba).is_err() {
        return Ok(None);
    }
    for px in rgba.as_chunks_mut::<4>().0 {
        let [blue, green, red, alpha] = *px;
        let alpha = if opaque { 255 } else { alpha };
        *px = [red.min(alpha), green.min(alpha), blue.min(alpha), alpha];
    }
    *remaining -= bytes;
    Ok(Some(ProtocolIconBuffer {
        scale,
        bitmap: Arc::new(IconBitmap::from_protocol(edge, rgba, reservation)),
    }))
}

#[cfg(all(test, feature = "testkit"))]
mod tests;
