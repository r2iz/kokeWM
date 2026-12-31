// SPDX-License-Identifier: GPL-3.0-or-later
//! security-context on a nested kokewm (m3-plan R4, 2.2 の 7): a client of a sandbox's
//! listening socket, made through `wp_security_context_manager_v1` by an ordinary client
//! (as flatpak does), sees none of the privileged globals (capture, the toplevel list, the
//! session lock, data control, virtual input, the input method, the shell protocols', the
//! manager itself) and maps its window as any client; the launcher, an ordinary client,
//! sees the capture globals, the toplevel list and the manager.

use std::os::linux::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixListener, UnixStream};

use kokewm_core::testkit::client::{SandboxSpec, TestClient};

use crate::artifacts::Artifacts;
use crate::nested_session::{Host, NestedSession};
use crate::sway::HostRenderer;

/// The privileged globals (`ClientCaps`; the shell protocols' from M6's W2), and the
/// security-context manager.
const PRIVILEGED: [&str; 16] = [
    "zwlr_screencopy_manager_v1",
    "ext_image_copy_capture_manager_v1",
    "ext_output_image_capture_source_manager_v1",
    "ext_foreign_toplevel_image_capture_source_manager_v1",
    "ext_foreign_toplevel_list_v1",
    "ext_session_lock_manager_v1",
    "ext_data_control_manager_v1",
    "zwlr_data_control_manager_v1",
    "zwp_virtual_keyboard_manager_v1",
    "zwp_input_method_manager_v2",
    "wp_security_context_manager_v1",
    "zwlr_foreign_toplevel_manager_v1",
    "ext_workspace_manager_v1",
    "zwlr_output_manager_v1",
    "zwlr_output_power_manager_v1",
    "zwlr_gamma_control_manager_v1",
];

#[test]
fn nested_security_context() {
    let artifacts = Artifacts::new("nested_security_context");
    let mut s = NestedSession::start(artifacts, Host::full_hd(HostRenderer::Gles2, 1.0), &[]);

    let mut launcher = s.kokewm.connect();
    let name = format!("kokewm-e2e-sc-{}", std::process::id());
    let address = SocketAddr::from_abstract_name(name).expect("an abstract name");
    let listener = UnixListener::bind_addr(&address).expect("a listening socket");
    let (_close, given) = UnixStream::pair().expect("a close socket");
    launcher
        .create_security_context(
            &listener,
            &given,
            SandboxSpec {
                engine: "flatpak",
                app_id: "org.example.App",
                instance_id: "1",
            },
        )
        .expect("a security context");
    launcher.roundtrip_blocking().expect("a round trip");
    drop(given);

    let stream = UnixStream::connect_addr(&address).expect("a connection");
    let mut sandboxed = TestClient::connect_stream(stream).expect("a client of the sandbox");
    for interface in PRIVILEGED {
        assert_eq!(
            sandboxed.global_version(interface),
            None,
            "{interface} is listed to a sandboxed client"
        );
    }
    // The launcher, an ordinary client, sees what the sandboxed one does not (the input
    // method's and the session lock's are not ordinary).
    assert_eq!(
        launcher.global_version("zwlr_screencopy_manager_v1"),
        Some(3)
    );
    for interface in [
        "ext_image_copy_capture_manager_v1",
        "ext_foreign_toplevel_list_v1",
        "wp_security_context_manager_v1",
        "zwlr_gamma_control_manager_v1",
    ] {
        assert!(
            launcher.global_version(interface).is_some(),
            "{interface} is listed to the launcher"
        );
    }
    for interface in ["wl_compositor", "xdg_wm_base", "wl_shm", "wl_seat"] {
        assert!(sandboxed.global_version(interface).is_some(), "{interface}");
    }
    let toplevel = sandboxed.create_toplevel().expect("a toplevel");
    sandboxed.roundtrip_blocking().expect("a round trip");
    assert!(
        sandboxed.is_configured(toplevel),
        "kokewm configures its window"
    );
    drop(sandboxed);
    drop(launcher);
    s.close_from_host();
}
