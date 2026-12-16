// SPDX-License-Identifier: GPL-3.0-or-later
//! wlr-output-management on a nested kokewm (m6-plan 4.4, 4.13; 付録 C の C-10's smoke): the
//! nested backend shows its one output as the host window is and changes no output while
//! running (m6-output-change 0 の 2), so a client bound at v4 is told that output as one
//! enabled head (its mode, position, scale, transform, no adaptive sync) and `done`; its
//! `test` and its `apply` fail, nothing is told after them, and a configuration of another
//! serial is cancelled.

use kokewm_core::testkit::client::{OutputManagementEvent as E, TestClient};

use crate::artifacts::Artifacts;
use crate::nested_session::{Host, NestedSession};
use crate::sway::HostRenderer;

/// Round trips until `done` holds (the compositor answers after its dispatch).
fn until(client: &mut TestClient, what: &str, done: impl Fn(&TestClient) -> bool) {
    for _ in 0..50 {
        if done(client) {
            return;
        }
        client.roundtrip_blocking().expect("a round trip");
    }
    panic!("{what}");
}

#[test]
fn nested_output_management_lists_heads_and_fails_apply() {
    let artifacts = Artifacts::new("nested_output_management_lists_heads_and_fails_apply");
    let mut s = NestedSession::start(artifacts, Host::full_hd(HostRenderer::Gles2, 1.0), &[]);
    let mut client = s.kokewm.connect();
    assert_eq!(client.output_manager_version(), Some(4));
    let manager = client.bind_output_manager(4).expect("the manager");
    until(&mut client, "the heads are told", |c| {
        c.output_serial(manager).is_some()
    });
    let serial = client.output_serial(manager).expect("a serial");

    let heads = client.told_heads(manager);
    let [head] = &heads[..] else {
        panic!("one head: {heads:?}");
    };
    assert!(head.enabled);
    assert!(!head.name.is_empty());
    assert_eq!(head.position, Some((0, 0)));
    assert_eq!(head.scale, Some(1.0));
    assert_eq!(head.transform, Some(0));
    assert_eq!(head.adaptive_sync, Some(false));
    let current = client.told_mode(head.current_mode.expect("a current mode"));
    assert!(current.width > 0 && current.height > 0, "{current:?}");
    let object = head.head.expect("the head object");
    let told_before = client.output_management_events().len();

    let tested = client.create_output_configuration(manager, serial);
    let enabled = client.enable_output_head(tested, object);
    client.set_output_head_scale(enabled, 2.0);
    client.test_output_configuration(tested);
    let applied = client.create_output_configuration(manager, serial);
    let enabled = client.enable_output_head(applied, object);
    client.set_output_head_scale(enabled, 2.0);
    client.apply_output_configuration(applied);
    let stale = client.create_output_configuration(manager, serial.wrapping_sub(1));
    client.enable_output_head(stale, object);
    client.apply_output_configuration(stale);
    until(&mut client, "the configurations are answered", |c| {
        [tested, applied, stale]
            .iter()
            .all(|&configuration| !c.configuration_answers(configuration).is_empty())
    });

    assert_eq!(client.configuration_answers(tested), [E::Failed(tested)]);
    assert_eq!(client.configuration_answers(applied), [E::Failed(applied)]);
    assert_eq!(client.configuration_answers(stale), [E::Cancelled(stale)]);
    let after: Vec<&E> = client.output_management_events()[told_before..]
        .iter()
        .filter(|e| !matches!(e, E::Failed(_) | E::Cancelled(_)))
        .collect();
    assert!(
        after.is_empty(),
        "nothing told after the answers: {after:?}"
    );
    assert_eq!(client.output_serial(manager), Some(serial));
    drop(client);
    s.close_from_host();
}
