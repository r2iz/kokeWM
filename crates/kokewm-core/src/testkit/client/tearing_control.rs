// SPDX-License-Identifier: GPL-3.0-or-later

use super::{ClientSurface, ClientToplevel, Events, TestClient};
use crate::{protocols::tearing_control::wants_async, testkit::fixture::Fixture};
use smithay::reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface};
use smithay::wayland::compositor::get_children;
use wayland_client::{Connection, Proxy, delegate_noop};
pub(super) use wayland_protocols::wp::tearing_control::v1::client::wp_tearing_control_manager_v1::WpTearingControlManagerV1 as Manager;
use wayland_protocols::wp::tearing_control::v1::client::{
    wp_tearing_control_manager_v1::Error,
    wp_tearing_control_v1::{PresentationHint, WpTearingControlV1},
};

delegate_noop!(Events: ignore Manager);
delegate_noop!(Events: ignore WpTearingControlV1);

impl TestClient {
    pub(crate) fn request_async(&self, surface: impl Into<ClientSurface>) -> WpTearingControlV1 {
        let obj = control(self, surface);
        obj.set_presentation_hint(PresentationHint::Async);
        obj
    }
}

fn mapped() -> (Fixture, TestClient, ClientToplevel, WlSurface) {
    let mut f = Fixture::new().unwrap();
    let mut c = f.connect().unwrap();
    assert_eq!(c.global_version("wp_tearing_control_manager_v1"), Some(1));
    let top = f.map_toplevel(&mut c).unwrap();
    let surface = f
        .state()
        .windows()
        .iter()
        .next()
        .unwrap()
        .1
        .window()
        .toplevel()
        .unwrap()
        .wl_surface()
        .clone();
    (f, c, top, surface)
}

fn control(c: &TestClient, surface: impl Into<ClientSurface>) -> WpTearingControlV1 {
    c.events.tearing.as_ref().unwrap().get_tearing_control(
        c.events.wl_surface(surface.into()).unwrap(),
        &c.queue.handle(),
        (),
    )
}

#[test]
fn manager_destroy_preserves_control_and_only_commits_apply_hints() {
    let (mut f, mut c, top, s) = mapped();
    assert!(!wants_async(&s));
    let obj = control(&c, top);
    c.events.tearing.take().unwrap().destroy();
    obj.set_presentation_hint(PresentationHint::Async);
    f.roundtrip(&mut c).unwrap();
    assert!(!wants_async(&s));
    c.commit(top).unwrap();
    f.roundtrip(&mut c).unwrap();
    assert!(wants_async(&s));
    obj.set_presentation_hint(PresentationHint::Vsync);
    c.commit(top).unwrap();
    f.roundtrip(&mut c).unwrap();
    assert!(!wants_async(&s));
}

#[test]
fn duplicate_ends_client_with_manager_error() {
    let (mut f, mut c, top, _) = mapped();
    let connection = Connection::from_backend(c.display.backend().upgrade().unwrap());
    control(&c, top);
    control(&c, top);
    assert!(f.roundtrip(&mut c).is_err());
    let error = connection.protocol_error().unwrap();
    assert_eq!(error.object_interface, "wp_tearing_control_manager_v1");
    assert_eq!(error.code, Error::TearingControlExists as u32);
}

#[test]
fn recreation_can_replace_the_staged_reset() {
    use crate::protocols::tearing_control::buffer_wants_async;
    let (mut f, mut c, top, s) = mapped();
    let obj = control(&c, top);
    obj.set_presentation_hint(PresentationHint::Async);
    c.attach_shm(top, super::ShmContents::Zero).unwrap();
    obj.destroy();
    let next = control(&c, top);
    f.roundtrip(&mut c).unwrap();
    assert!(wants_async(&s));
    next.set_presentation_hint(PresentationHint::Async);
    c.commit(top).unwrap();
    f.roundtrip(&mut c).unwrap();
    assert!(wants_async(&s));
    assert!(buffer_wants_async(&s), "no revocation was applied");
    next.destroy();
    control(&c, top);
    c.commit(top).unwrap();
    f.roundtrip(&mut c).unwrap();
    assert!(!wants_async(&s));
}

#[test]
fn ancestor_sync_delays_hint_and_reset_even_after_local_desync() {
    let (mut f, mut c, top, s) = mapped();
    let parent = c.create_subsurface(top, (0, 0)).unwrap();
    let child = c.create_subsurface(parent, (0, 0)).unwrap();
    c.set_subsurface_sync(parent, true).unwrap();
    c.set_subsurface_sync(child, true).unwrap();
    let obj = control(&c, child);
    obj.set_presentation_hint(PresentationHint::Async);
    c.commit_subsurface(child).unwrap();
    c.set_subsurface_sync(child, false).unwrap();
    c.commit_subsurface(parent).unwrap();
    f.roundtrip(&mut c).unwrap();
    let leaf = get_children(&get_children(&s)[0])[0].clone();
    assert!(!wants_async(&leaf));
    c.commit(top).unwrap();
    f.roundtrip(&mut c).unwrap();
    assert!(wants_async(&leaf));
    obj.destroy();
    c.commit_subsurface(child).unwrap();
    c.commit_subsurface(parent).unwrap();
    f.roundtrip(&mut c).unwrap();
    assert!(wants_async(&leaf));
    c.commit(top).unwrap();
    f.roundtrip(&mut c).unwrap();
    assert!(!wants_async(&leaf));
}

#[test]
fn surface_destroy_leaves_inert_control() {
    let (mut f, mut c, top, s) = mapped();
    let obj = control(&c, top);
    c.destroy_toplevel(top).unwrap();
    obj.set_presentation_hint(PresentationHint::Async);
    obj.destroy();
    f.roundtrip(&mut c).unwrap();
    assert!(!s.is_alive());
}

#[test]
fn disconnect_releases_surface_and_control() {
    let (mut f, mut c, top, s) = mapped();
    control(&c, top);
    f.roundtrip(&mut c).unwrap();
    f.disconnect(c).unwrap();
    assert!(!s.is_alive());
}

#[test]
fn only_a_new_buffer_can_enable_and_hint_only_commits_can_revoke() {
    use crate::protocols::tearing_control::buffer_wants_async;
    let (mut f, mut c, top, s) = mapped();
    let obj = control(&c, top);
    c.attach_shm(top, super::ShmContents::Zero).unwrap();
    obj.set_presentation_hint(PresentationHint::Async);
    c.commit(top).unwrap();
    f.roundtrip(&mut c).unwrap();
    assert!(wants_async(&s));
    assert!(!buffer_wants_async(&s));
    c.attach_shm(top, super::ShmContents::Zero).unwrap();
    obj.set_presentation_hint(PresentationHint::Vsync);
    f.roundtrip(&mut c).unwrap();
    assert!(buffer_wants_async(&s), "the revocation is still pending");
    c.commit(top).unwrap();
    obj.set_presentation_hint(PresentationHint::Async);
    c.commit(top).unwrap();
    f.roundtrip(&mut c).unwrap();
    assert!(wants_async(&s));
    assert!(!buffer_wants_async(&s), "a revoked buffer stays revoked");
}

#[test]
fn merged_child_commits_keep_the_hint_of_the_buffer_commit() {
    use crate::protocols::tearing_control::buffer_wants_async;
    let (mut f, mut c, top, s) = mapped();
    let child = c.create_subsurface(top, (0, 0)).unwrap();
    c.set_subsurface_sync(child, true).unwrap();
    let obj = control(&c, child);
    c.attach_subsurface_shm(child, super::ShmContents::Zero)
        .unwrap();
    obj.set_presentation_hint(PresentationHint::Async);
    c.commit_subsurface(child).unwrap();
    c.commit(top).unwrap();
    f.roundtrip(&mut c).unwrap();
    let child_surface = &get_children(&s)[0];
    assert!(wants_async(child_surface));
    assert!(!buffer_wants_async(child_surface));
    c.attach_subsurface_shm(child, super::ShmContents::Zero)
        .unwrap();
    f.roundtrip(&mut c).unwrap();
    assert!(
        !buffer_wants_async(child_surface),
        "parent has not committed"
    );
    c.commit(top).unwrap();
    f.roundtrip(&mut c).unwrap();
    assert!(buffer_wants_async(child_surface));
}
