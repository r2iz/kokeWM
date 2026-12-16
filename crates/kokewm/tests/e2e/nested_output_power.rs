// SPDX-License-Identifier: GPL-3.0-or-later
//! wlr-output-power-management on a nested kokewm (m6-plan 4.4a's output-power row, C-11;
//! ADR-030 decision 24): the nested backend cannot power its outputs, so a power control is
//! told `mode(on)` as it is made and `failed` after its `set_mode`, and is inert from then
//! on; another control of the output stays live. The control is driven by the procedure of
//! S11's test client (`testkit::shell_client`, which `examples/shell_client` runs), through
//! its check that the socket's server is kokewm; a mode the protocol does not have is the
//! protocol error `invalid_mode`.

use kokewm_core::testkit::client::{OutputPowerEvent, POWER_OFF, POWER_ON};
use kokewm_core::testkit::shell_client::{
    Ended, PowerArgs, PowerCommand, Stop, connect_to_kokewm, run_output_power,
};

use crate::artifacts::Artifacts;
use crate::nested_session::{Host, NestedSession};
use crate::sway::HostRenderer;

#[test]
fn nested_output_power_reports_and_fails() {
    let artifacts = Artifacts::new("nested_output_power");
    let mut s = NestedSession::start(artifacts, Host::full_hd(HostRenderer::Gles2, 1.0), &[]);

    let mut client = connect_to_kokewm(s.kokewm.socket_path()).expect("kokewm's socket");
    assert_eq!(
        client.global_version("zwlr_output_power_manager_v1"),
        Some(1)
    );
    let output = client
        .output_names()
        .into_iter()
        .next()
        .expect("an output with a name");
    let watching = client.output_power(&output).expect("a control");
    let mut records = Vec::new();
    let args = PowerArgs {
        command: PowerCommand::Off,
        output: output.clone(),
        wait: None,
    };
    let mut t = 0;
    let ended = run_output_power(
        &mut client,
        &args,
        || {
            t += 1;
            t
        },
        || Stop::No,
        &mut records,
    )
    .expect("the procedure runs");

    assert_eq!(ended, Ended::Failed);
    let records = String::from_utf8(records).expect("UTF-8 records");
    let events: Vec<&str> = records
        .lines()
        .map(|line| {
            line.split(r#""event":"#)
                .nth(1)
                .expect("an event in each record")
        })
        .collect();
    assert_eq!(
        events[..2],
        [r#""mode","mode":"on"}"#, r#""failed"}"#],
        "{records}"
    );
    // The last record says how it ended: the control told `failed` (CP-M6-R R4-1).
    assert!(
        events.len() == 3 && events[2].starts_with(r#""ended","how":"failed","t":"#),
        "{records}"
    );
    client.roundtrip_blocking().expect("a round trip");
    assert_eq!(
        client.output_power_events(watching),
        [OutputPowerEvent::Mode(POWER_ON)],
        "the control that did not ask stays live"
    );

    // A mode the protocol does not have is a protocol error; an inert control's is not.
    let failed = client.output_power(&output).expect("a control");
    client.set_output_power_mode(failed, POWER_OFF);
    client.roundtrip_blocking().expect("a round trip");
    client.roundtrip_blocking().expect("the answer comes");
    assert_eq!(
        client.output_power_events(failed),
        [OutputPowerEvent::Mode(POWER_ON), OutputPowerEvent::Failed]
    );
    client.set_output_power_mode(failed, 7);
    client
        .roundtrip_blocking()
        .expect("an inert control's request is ignored");
    client.set_output_power_mode(watching, 7);
    assert!(
        client.roundtrip_blocking().is_err(),
        "invalid_mode ends the client"
    );
    drop(client);
    s.close_from_host();
}
