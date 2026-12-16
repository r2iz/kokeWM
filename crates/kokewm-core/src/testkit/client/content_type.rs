// SPDX-License-Identifier: GPL-3.0-or-later
//! What a [`TestClient`] says its surfaces show (wp_content_type_v1): the compositor reads it
//! for the VRR policy (`app::vrr`).

use wayland_client::delegate_noop;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_protocols::wp::content_type::v1::client::wp_content_type_manager_v1::WpContentTypeManagerV1;
pub use wayland_protocols::wp::content_type::v1::client::wp_content_type_v1::Type as ContentKind;
use wayland_protocols::wp::content_type::v1::client::wp_content_type_v1::WpContentTypeV1;

use super::{ClientError, ClientSurface, Events, TestClient};

/// The client's content-type manager and the content type object of each surface it made.
#[derive(Default)]
pub(super) struct ContentTypes {
    pub(super) manager: Option<WpContentTypeManagerV1>,
    /// By surface.
    objects: Vec<(WlSurface, WpContentTypeV1)>,
}

impl TestClient {
    /// Says that `surface` shows `kind` (applied on its next commit), making its content
    /// type object the first time.
    pub fn set_content_type(
        &mut self,
        surface: impl Into<ClientSurface>,
        kind: ContentKind,
    ) -> Result<(), ClientError> {
        let qh = self.queue.handle();
        let surface = self.events.wl_surface(surface.into())?.clone();
        let types = &mut self.events.content_types;
        let object = match types.objects.iter().find(|(s, _)| *s == surface) {
            Some((_, object)) => object.clone(),
            None => {
                let manager = types
                    .manager
                    .as_ref()
                    .ok_or(ClientError::MissingGlobal("wp_content_type_manager_v1"))?;
                let object = manager.get_surface_content_type(&surface, &qh, ());
                types.objects.push((surface, object.clone()));
                object
            }
        };
        object.set_content_type(kind);
        Ok(())
    }
}

delegate_noop!(Events: ignore WpContentTypeManagerV1);
delegate_noop!(Events: ignore WpContentTypeV1);
