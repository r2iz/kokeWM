// SPDX-License-Identifier: GPL-3.0-or-later
//! Exercise the TTY loop from a committed fullscreen PQ buffer to the fake connector.

use std::time::Duration;

use wayland_protocols::wp::color_management::v1::client::wp_color_manager_v1::{
    Primaries, TransferFunction,
};

use super::*;
use crate::testkit::client::{ParamsRequest, ShmContents, TestClient};

fn automatic_desk(profile: &str) -> tempfile::TempDir {
    with_outputs(
        &profile
            .replace("position = [0, 0]", "position = [0, 0]\nauto_hdr = true")
            .replace("position = [600, 0]", "enabled = false"),
    )
}

fn fullscreen_pq(s: &mut Session) -> (TestClient, koke_time::MonoTime) {
    s.until_no_flip_pending("the first frame is flipped");
    let mut c = s.connect();
    let top = s.map_window(&mut c);
    let manager = c.bind_color_manager(2).unwrap();
    let surface = c.get_color_surface(manager, top).unwrap();
    let params = c.create_params(manager).unwrap();
    c.params(
        params,
        ParamsRequest::TfNamed(TransferFunction::St2084Pq.into()),
    )
    .unwrap();
    c.params(
        params,
        ParamsRequest::PrimariesNamed(Primaries::Bt2020.into()),
    )
    .unwrap();
    let description = c.create_from_params(params).unwrap();
    let token = c.sync();
    s.until(&mut c, "the PQ description is ready", |_, c| {
        c.is_synced(token)
    });
    c.set_surface_description(surface, description, 0).unwrap();
    c.set_fullscreen(top).unwrap();
    let submitted = s.app.runtime.now();
    c.attach_shm(
        top,
        ShmContents::White {
            width: 600,
            height: 360,
        },
    )
    .unwrap();
    s.until(&mut c, "the committed buffer qualifies", |s, _| {
        let output = s.app.heads.get(DP2).unwrap().id;
        s.app.runtime.state().fullscreen_hdr_owner(output).is_some()
    });
    assert_eq!(s.shows_hdr(DP2), (false, ScanoutDepth::Bits8));
    (c, submitted)
}

fn enter_hdr(s: &mut Session) -> TestClient {
    let (client, submitted) = fullscreen_pq(s);
    s.until_app("the automatic switch starts", |s| s.head().hdr.held());
    assert!(s.app.runtime.now().saturating_duration_since(submitted) >= Duration::from_millis(500));
    s.until_switched(DP2, "HDR is presented");
    assert_eq!(s.shows_hdr(DP2), (true, ScanoutDepth::Bits10));
    assert_eq!(s.told_hdr("DP-2"), (true, Some(250.)));
    client
}

fn assert_no_retry(s: &mut Session) {
    s.journal.take();
    s.run_for(Duration::from_millis(600));
    assert!(
        !s.journal
            .entries()
            .iter()
            .any(|e| matches!(e, TtyEntry::ColorApply(_) | TtyEntry::CreateChain { .. }))
    );
}

#[test]
fn auto_hdr_activation_fallback_releases_ownership_without_retrying() {
    let _slot = koke_gpu::testing::GpuSlot::acquire();
    let dir = automatic_desk(SDR_DESK);
    let mut s = on_desk(dir.path(), &[]);
    let _client = enter_hdr(&mut s);
    let identity = s.app.identity_of(DP2).unwrap();
    assert!(s.app.wishes.owns_hdr(&identity));
    s.pause();
    s.iterate(None);
    let color = s.app.kms.color_kms();
    color
        .borrow_mut()
        .set_value(dp2::CONNECTOR, dp2::COLORSPACE, 0);
    color
        .borrow_mut()
        .refuse_next(CommitMode::Test, Errno::INVAL);
    s.activate();
    s.until_app("the session is active", |s| s.app.session.is_active());
    s.until_switched(DP2, "the fallback is shown");
    assert_no_retry(&mut s);
    assert_eq!(s.shows_hdr(DP2), (false, ScanoutDepth::Bits8));
    assert!(!s.app.wishes.owns_hdr(&identity));
    assert_eq!(s.app.desired.get(DP2), s.app.shown.get(DP2));
    s.end();
}

#[test]
fn auto_hdr_lock_requests_sdr_in_the_same_iteration() {
    let _slot = koke_gpu::testing::GpuSlot::acquire();
    let dir = automatic_desk(SDR_DESK);
    let mut s = on_desk(dir.path(), &[]);
    let _client = enter_hdr(&mut s);
    let identity = s.app.identity_of(DP2).unwrap();
    let mut locker = s.connect();
    locker.lock_session().unwrap();
    s.until(&mut locker, "the session locks", |s, _| {
        s.app.runtime.state().session_locked()
    });
    assert_eq!(s.app.desired.get(DP2).unwrap().color, DesiredColor::Sdr);
    s.until_switched(DP2, "the lock is presented in SDR");
    assert_eq!(s.shows_hdr(DP2), (false, ScanoutDepth::Bits8));
    assert!(!s.app.wishes.owns_hdr(&identity));
    assert_eq!(s.app.wishes.restoring_from(&identity), None);
    s.end();
}

#[test]
fn auto_hdr_locked_restore_rollback_keeps_what_the_head_shows() {
    let _slot = koke_gpu::testing::GpuSlot::acquire();
    let dir = automatic_desk(SDR_DESK);
    let mut s = on_desk(dir.path(), &[]);
    let _client = enter_hdr(&mut s);
    let before = s.app.shown.get(DP2).copied().unwrap();
    let identity = s.app.identity_of(DP2).unwrap();
    s.app
        .kms
        .color_kms()
        .borrow_mut()
        .refuse_next(CommitMode::Test, Errno::INVAL);
    let mut locker = s.connect();
    s.journal.take();
    locker.lock_session().unwrap();
    s.until(&mut locker, "the lock withdraws HDR", |s, _| {
        s.app.runtime.state().session_locked()
            && s.journal
                .entries()
                .iter()
                .any(|e| matches!(e, TtyEntry::ColorApply(_)))
    });
    s.until_switched(DP2, "the SDR restore rolls back");
    assert_no_retry(&mut s);
    assert!(s.app.wishes.owns_hdr(&identity));
    assert_eq!(s.app.desired.get(DP2), Some(&before));
    assert_eq!(s.app.shown.get(DP2), Some(&before));
    assert_eq!(s.shows_hdr(DP2), (true, ScanoutDepth::Bits10));
    assert_eq!(s.told_hdr("DP-2"), (true, Some(250.)));
    s.end();
}

#[test]
fn auto_hdr_refused_modeset_returns_to_the_original_sdr_mode() {
    let _slot = koke_gpu::testing::GpuSlot::acquire();
    let dir = automatic_desk(FAST_DESK);
    let mut s = on_fast_desk(dir.path());
    let before = s.app.shown.get(DP2).copied().unwrap();
    let (_client, _) = fullscreen_pq(&mut s);
    s.journal.take();
    s.app
        .kms
        .color_kms()
        .borrow_mut()
        .fail_next_blob(Errno::NOSPC);
    s.until_app("the HDR plan is attempted", |s| {
        s.journal
            .entries()
            .iter()
            .any(|e| matches!(e, TtyEntry::CreateChain { .. }))
    });
    s.until_no_flip_pending("SDR is presented");
    assert_no_retry(&mut s);
    assert_eq!(s.refresh_of(DP2), 143_998);
    assert_eq!(s.shows_hdr(DP2), (false, ScanoutDepth::Bits8));
    assert_eq!(s.app.desired.get(DP2), Some(&before));
    assert_eq!(s.app.shown.get(DP2), Some(&before));
    assert!(!s.app.wishes.owns_hdr(&s.app.identity_of(DP2).unwrap()));
    s.end();
}
