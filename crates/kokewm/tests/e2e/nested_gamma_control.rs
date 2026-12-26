// SPDX-License-Identifier: GPL-3.0-or-later
//! wlr-gamma-control on a nested kokewm (ADR-046 decision 1): the host's window has no gamma
//! ramp, so a control of its output is told `failed` and nothing else, as gammastep and
//! wlsunset expect of an output they cannot set.

use kokewm_core::testkit::client::GammaEvent;

use crate::artifacts::Artifacts;
use crate::nested_session::{Host, NestedSession};
use crate::sway::HostRenderer;

#[test]
fn nested_gamma_control_fails() {
    let artifacts = Artifacts::new("nested_gamma_control");
    let mut s = NestedSession::start(artifacts, Host::full_hd(HostRenderer::Gles2, 1.0), &[]);
    let mut client = s.kokewm.connect();
    assert_eq!(
        client.global_version("zwlr_gamma_control_manager_v1"),
        Some(1)
    );
    let output = client
        .output_names()
        .into_iter()
        .next()
        .expect("an output with a name");

    let control = client.gamma_control(&output).expect("a control");
    client.roundtrip_blocking().expect("a round trip");
    assert_eq!(client.gamma_events(control), [GammaEvent::Failed]);
    client.set_gamma(control, &[0; 3]);
    client
        .roundtrip_blocking()
        .expect("a failed control's request is ignored");

    assert_eq!(client.gamma_events(control), [GammaEvent::Failed]);
    drop(client);
    s.close_from_host();
}
