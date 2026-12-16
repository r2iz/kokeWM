// SPDX-License-Identifier: GPL-3.0-or-later
//! A [`TestClient`] as a sandbox's launcher: the security contexts it makes
//! (wp_security_context_manager_v1).

use std::os::fd::AsFd;

use wayland_client::delegate_noop;
use wayland_protocols::wp::security_context::v1::client::wp_security_context_manager_v1::WpSecurityContextManagerV1;
use wayland_protocols::wp::security_context::v1::client::wp_security_context_v1::WpSecurityContextV1;

use super::{ClientError, Events, TestClient};

/// What a sandbox's launcher names its sandbox by.
#[derive(Clone, Copy, Debug)]
pub struct SandboxSpec<'a> {
    pub engine: &'a str,
    pub app_id: &'a str,
    pub instance_id: &'a str,
}

impl TestClient {
    /// Makes a security context whose clients connect to `listener` (a listening socket,
    /// or any fd to see it refused) until `close` (one end of a pipe or socket, whose other
    /// end the launcher keeps) hangs up, and commits it.
    pub fn create_security_context(
        &mut self,
        listener: impl AsFd,
        close: impl AsFd,
        sandbox: SandboxSpec<'_>,
    ) -> Result<(), ClientError> {
        let qh = self.queue.handle();
        let manager = self
            .events
            .security_context_manager
            .as_ref()
            .ok_or(ClientError::MissingGlobal("wp_security_context_manager_v1"))?;
        let context = manager.create_listener(listener.as_fd(), close.as_fd(), &qh, ());
        context.set_sandbox_engine(sandbox.engine.into());
        context.set_app_id(sandbox.app_id.into());
        context.set_instance_id(sandbox.instance_id.into());
        context.commit();
        context.destroy();
        Ok(())
    }

    /// Makes a security context on `listener` and `close` and neither commits nor destroys
    /// it: the compositor holds a dup of each.
    pub fn create_uncommitted_security_context(
        &mut self,
        listener: impl AsFd,
        close: impl AsFd,
    ) -> Result<(), ClientError> {
        let qh = self.queue.handle();
        let manager = self
            .events
            .security_context_manager
            .as_ref()
            .ok_or(ClientError::MissingGlobal("wp_security_context_manager_v1"))?;
        let _context = manager.create_listener(listener.as_fd(), close.as_fd(), &qh, ());
        Ok(())
    }
}

delegate_noop!(Events: ignore WpSecurityContextManagerV1);
delegate_noop!(Events: ignore WpSecurityContextV1);
