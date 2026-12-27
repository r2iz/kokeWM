// SPDX-License-Identifier: GPL-3.0-or-later
//! The privileges of a client (m2-plan 3.35): which privileged globals it may see. A
//! privileged global is visible to, and bindable by, only the clients that hold its cap: one
//! of Smithay's takes [`ClientCaps::filter`] as its filter, and so does one of kokeWM's own
//! (`protocols`, which do not know the app) for its `GlobalDispatch2::can_view`.
//!
//! Every client of the listening socket holds [`ClientCaps::ORDINARY`] (session-lock for
//! swaylock, data-control for cliphist, capture and the toplevel list for grim and xdpw:
//! m3-plan 3.13, ADR-010 decision 15; virtual input for typing tools and remote control;
//! the security-context manager for a sandbox's launcher, m3-plan R4; the toplevel, the
//! workspace, the output and the output power managers for a taskbar, wlr-randr and
//! fcitx5's per-window state, m6-plan 3 の 3, ADR-030 decision 3; the lease device for
//! SteamVR's compositor, ADR-044). A client of a
//! security context's listener (a sandboxed application: `app::security_context`) holds
//! none: the trust boundary is the sandbox (ADR-020, M3 addendum R4). The input method is
//! for the input method kokeWM starts with a connection of its own (`app::services`), whose
//! virtual keyboard is read as the input method's (`app::ime::virtual_keyboard`). The
//! connection the portal backend's dialogs open (`app::portal`, ServiceChannel) holds the
//! portal dialog's alone: ServiceChannel answers any caller, so it gives no privilege. The
//! satellite's connection of the listening socket (its peer the satellite instance kokeWM
//! started) holds [`ClientCaps::XWAYLAND`] besides: a mark of whose windows they are, not a
//! privilege.

use std::fmt;
use std::ops::BitOr;

use smithay::reexports::wayland_server::Client;

use super::ClientState;

#[cfg(test)]
pub(crate) mod gated;
#[cfg(test)]
mod shell_tests;

/// A set of client privileges.
#[derive(Copy, Clone, Default, PartialEq, Eq, Hash)]
pub(crate) struct ClientCaps(u16);

impl ClientCaps {
    /// No privilege.
    pub(crate) const NONE: Self = Self(0);
    /// `zwp_input_method_manager_v2`.
    pub(crate) const INPUT_METHOD: Self = Self(1);
    /// `zwp_virtual_keyboard_manager_v1`.
    pub(crate) const VIRTUAL_KEYBOARD: Self = Self(1 << 1);
    /// `ext_session_lock_manager_v1`.
    pub(crate) const SESSION_LOCK: Self = Self(1 << 2);
    /// The wlr and ext data-control managers.
    pub(crate) const DATA_CONTROL: Self = Self(1 << 3);
    /// `zwlr_screencopy_manager_v1`, `ext_image_copy_capture_manager_v1` and the output
    /// and toplevel image capture source managers.
    pub(crate) const CAPTURE: Self = Self(1 << 4);
    /// `ext_foreign_toplevel_list_v1`.
    pub(crate) const TOPLEVEL_LIST: Self = Self(1 << 5);
    /// `wp_security_context_manager_v1`: never for a client of a security context.
    pub(crate) const SECURITY_CONTEXT: Self = Self(1 << 6);
    /// A portal dialog's connection (m3-plan 3.13, ServiceChannel): its windows are the
    /// portal's dialogs.
    pub(crate) const PORTAL_DIALOG: Self = Self(1 << 7);
    /// `zwlr_foreign_toplevel_manager_v1`.
    pub(crate) const TOPLEVEL_MANAGEMENT: Self = Self(1 << 8);
    /// `ext_workspace_manager_v1`.
    pub(crate) const WORKSPACE: Self = Self(1 << 9);
    /// `zwlr_output_manager_v1`.
    pub(crate) const OUTPUT_MANAGEMENT: Self = Self(1 << 10);
    /// `zwlr_output_power_manager_v1`.
    pub(crate) const OUTPUT_POWER: Self = Self(1 << 11);
    /// xwayland-satellite's connection (the instance kokeWM started, J-4280): its windows are
    /// X11 clients' (the decorations' `xwayland` atom). No global needs it.
    pub(crate) const XWAYLAND: Self = Self(1 << 12);
    /// `zwlr_virtual_pointer_manager_v1`.
    pub(crate) const VIRTUAL_POINTER: Self = Self(1 << 13);
    /// `wp_drm_lease_device_v1`.
    pub(crate) const DRM_LEASE: Self = Self(1 << 14);
    /// `zwlr_gamma_control_manager_v1`.
    pub(crate) const GAMMA_CONTROL: Self = Self(1 << 15);
    /// What every client of the listening socket holds.
    pub(crate) const ORDINARY: Self = Self::SESSION_LOCK
        .union(Self::DATA_CONTROL)
        .union(Self::CAPTURE)
        .union(Self::TOPLEVEL_LIST)
        .union(Self::VIRTUAL_KEYBOARD)
        .union(Self::VIRTUAL_POINTER)
        .union(Self::SECURITY_CONTEXT)
        .union(Self::TOPLEVEL_MANAGEMENT)
        .union(Self::WORKSPACE)
        .union(Self::OUTPUT_MANAGEMENT)
        .union(Self::OUTPUT_POWER)
        .union(Self::DRM_LEASE)
        .union(Self::GAMMA_CONTROL);
    /// What a client of the listening socket holds: the ordinary privileges, and the mark of
    /// xwayland-satellite's connection when it is the satellite's (J-4280).
    pub(crate) const fn listening(satellite: bool) -> Self {
        if satellite {
            Self::ORDINARY.union(Self::XWAYLAND)
        } else {
            Self::ORDINARY
        }
    }

    /// What a client of a security context holds (a sandboxed application).
    pub(crate) const SANDBOXED: Self = Self::NONE;

    const NAMES: [(Self, &'static str); 16] = [
        (Self::INPUT_METHOD, "input_method"),
        (Self::VIRTUAL_KEYBOARD, "virtual_keyboard"),
        (Self::VIRTUAL_POINTER, "virtual_pointer"),
        (Self::SESSION_LOCK, "session_lock"),
        (Self::DATA_CONTROL, "data_control"),
        (Self::CAPTURE, "capture"),
        (Self::TOPLEVEL_LIST, "toplevel_list"),
        (Self::SECURITY_CONTEXT, "security_context"),
        (Self::PORTAL_DIALOG, "portal_dialog"),
        (Self::TOPLEVEL_MANAGEMENT, "toplevel_management"),
        (Self::WORKSPACE, "workspace"),
        (Self::OUTPUT_MANAGEMENT, "output_management"),
        (Self::OUTPUT_POWER, "output_power"),
        (Self::DRM_LEASE, "drm_lease"),
        (Self::GAMMA_CONTROL, "gamma_control"),
        (Self::XWAYLAND, "xwayland"),
    ];

    /// Both sets.
    pub(crate) const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Whether every privilege of `required` is in this set.
    pub(crate) const fn contains(self, required: Self) -> bool {
        self.0 & required.0 == required.0
    }

    /// The privileges `client` holds: none for a client kokeWM did not add.
    pub(crate) fn of(client: &Client) -> Self {
        client
            .get_data::<ClientState>()
            .map_or(Self::NONE, ClientState::caps)
    }

    /// The filter of a global for the clients that hold `required` (the filter argument of
    /// Smithay's filtered globals).
    pub(crate) fn filter(
        required: Self,
    ) -> impl Fn(&Client) -> bool + Clone + Send + Sync + 'static {
        move |client| Self::of(client).contains(required)
    }
}

impl BitOr for ClientCaps {
    type Output = Self;

    fn bitor(self, other: Self) -> Self {
        self.union(other)
    }
}

impl fmt::Debug for ClientCaps {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut set = f.debug_set();
        for (cap, name) in Self::NAMES {
            if self.contains(cap) {
                set.entry(&format_args!("{name}"));
            }
        }
        set.finish()
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;

    use super::ClientCaps;
    use super::gated::{GATED_INTERFACE, GatedGlobal};
    use crate::testkit::client::TestClient;
    use crate::testkit::fixture::Fixture;

    const ALL: [ClientCaps; 16] = [
        ClientCaps::INPUT_METHOD,
        ClientCaps::VIRTUAL_KEYBOARD,
        ClientCaps::VIRTUAL_POINTER,
        ClientCaps::SESSION_LOCK,
        ClientCaps::DATA_CONTROL,
        ClientCaps::CAPTURE,
        ClientCaps::TOPLEVEL_LIST,
        ClientCaps::SECURITY_CONTEXT,
        ClientCaps::PORTAL_DIALOG,
        ClientCaps::TOPLEVEL_MANAGEMENT,
        ClientCaps::WORKSPACE,
        ClientCaps::OUTPUT_MANAGEMENT,
        ClientCaps::OUTPUT_POWER,
        ClientCaps::DRM_LEASE,
        ClientCaps::GAMMA_CONTROL,
        ClientCaps::XWAYLAND,
    ];

    /// The name of each cap, as its `Debug` form (and a log line) shows it.
    #[test]
    fn each_cap_is_named() {
        let names = [
            "input_method",
            "virtual_keyboard",
            "virtual_pointer",
            "session_lock",
            "data_control",
            "capture",
            "toplevel_list",
            "security_context",
            "portal_dialog",
            "toplevel_management",
            "workspace",
            "output_management",
            "output_power",
            "drm_lease",
            "gamma_control",
            "xwayland",
        ];
        for (cap, name) in ALL.into_iter().zip(names) {
            assert_eq!(format!("{cap:?}"), format!("{{{name}}}"));
        }
        assert_eq!(format!("{:?}", ClientCaps::NONE), "{}");
    }

    #[test]
    fn a_set_contains_its_subsets_only() {
        let im = ClientCaps::INPUT_METHOD | ClientCaps::VIRTUAL_KEYBOARD;
        assert!(im.contains(ClientCaps::INPUT_METHOD));
        assert!(im.contains(ClientCaps::NONE));
        assert!(im.contains(im));
        assert!(!im.contains(ClientCaps::SESSION_LOCK));
        assert!(!ClientCaps::INPUT_METHOD.contains(im));
        assert!(!ClientCaps::NONE.contains(ClientCaps::DATA_CONTROL));
        for (i, a) in ALL.into_iter().enumerate() {
            for (j, b) in ALL.into_iter().enumerate() {
                assert_eq!(a.contains(b), i == j, "{a:?} {b:?}");
            }
        }
        assert_eq!(
            format!("{:?}", ClientCaps::SESSION_LOCK | ClientCaps::INPUT_METHOD),
            "{input_method, session_lock}"
        );
        assert_eq!(
            format!("{:?}", ClientCaps::ORDINARY | ClientCaps::INPUT_METHOD),
            "{input_method, virtual_keyboard, virtual_pointer, session_lock, data_control, capture, \
             toplevel_list, security_context, toplevel_management, workspace, \
             output_management, output_power, drm_lease, gamma_control}"
        );
    }

    /// 3.35: a client of the listening socket may lock the session and read the selection,
    /// and (m3-plan R5) make a virtual keyboard, but not act as the input method. m3-plan
    /// 3.13 (ADR-010 decision 15): it may capture outputs and toplevels and list the
    /// toplevels.
    #[test]
    fn ordinary_clients_hold_the_ordinary_caps_and_not_the_input_method() {
        assert!(ClientCaps::ORDINARY.contains(ClientCaps::SESSION_LOCK));
        assert!(ClientCaps::ORDINARY.contains(ClientCaps::DATA_CONTROL));
        assert!(ClientCaps::ORDINARY.contains(ClientCaps::CAPTURE));
        assert!(ClientCaps::ORDINARY.contains(ClientCaps::TOPLEVEL_LIST));
        assert!(ClientCaps::ORDINARY.contains(ClientCaps::VIRTUAL_KEYBOARD));
        assert!(ClientCaps::ORDINARY.contains(ClientCaps::SECURITY_CONTEXT));
        assert!(!ClientCaps::ORDINARY.contains(ClientCaps::INPUT_METHOD));
        assert!(!ClientCaps::ORDINARY.contains(ClientCaps::PORTAL_DIALOG));
    }

    /// m6-plan 3 の 3 (ADR-030 decision 3): a client of the listening socket may manage the
    /// toplevels, the workspaces, the outputs and their power, as kokectl may (taskbars,
    /// wlr-randr, way-displays and the input method's per-window state need them).
    #[test]
    fn ordinary_clients_hold_the_shell_protocols_caps() {
        for cap in [
            ClientCaps::TOPLEVEL_MANAGEMENT,
            ClientCaps::WORKSPACE,
            ClientCaps::OUTPUT_MANAGEMENT,
            ClientCaps::OUTPUT_POWER,
        ] {
            assert!(ClientCaps::ORDINARY.contains(cap), "{cap:?}");
        }
    }

    /// m3-plan R4 (ADR-020, M3 addendum R4): a sandboxed client holds no privilege.
    #[test]
    fn a_sandboxed_client_holds_no_cap() {
        for cap in ALL {
            assert!(!ClientCaps::SANDBOXED.contains(cap), "{cap:?}");
        }
    }

    #[test]
    fn virtual_pointer_v2_is_listed_only_to_authorized_clients() {
        let mut fixture = Fixture::new().unwrap();
        for (caps, version) in [
            (ClientCaps::ORDINARY, Some(2)),
            (ClientCaps::VIRTUAL_POINTER, Some(2)),
            (ClientCaps::SANDBOXED, None),
            (
                ClientCaps::VIRTUAL_KEYBOARD | ClientCaps::INPUT_METHOD,
                None,
            ),
            (ClientCaps::CAPTURE, None),
        ] {
            let client = connect_holding(&mut fixture, caps);
            assert_eq!(
                client.global_version("zwlr_virtual_pointer_manager_v1"),
                version
            );
        }
    }

    /// The real global table (C1, T1): each capture global and the toplevel list are
    /// listed to exactly the clients that hold their cap, the listening socket's among them.
    #[test]
    fn the_capture_globals_and_the_toplevel_list_follow_their_caps() {
        const CAPTURE: [(&str, u32); 4] = [
            ("ext_image_copy_capture_manager_v1", 1),
            ("ext_output_image_capture_source_manager_v1", 1),
            ("ext_foreign_toplevel_image_capture_source_manager_v1", 1),
            ("zwlr_screencopy_manager_v1", 3),
        ];
        const LIST: &str = "ext_foreign_toplevel_list_v1";
        let holders = [
            ClientCaps::NONE,
            ClientCaps::INPUT_METHOD | ClientCaps::VIRTUAL_KEYBOARD,
            ClientCaps::CAPTURE,
            ClientCaps::TOPLEVEL_LIST,
            ClientCaps::ORDINARY,
        ];
        let mut fixture = Fixture::new().unwrap();
        for holder in holders {
            let client = connect_holding(&mut fixture, holder);
            for (interface, version) in CAPTURE {
                assert_eq!(
                    client.global_version(interface),
                    holder.contains(ClientCaps::CAPTURE).then_some(version),
                    "{interface} listed to {holder:?}"
                );
            }
            assert_eq!(
                client.global_version(LIST),
                holder.contains(ClientCaps::TOPLEVEL_LIST).then_some(1),
                "{LIST} listed to {holder:?}"
            );
        }
        let ordinary = fixture.connect().unwrap();
        for (interface, version) in CAPTURE.into_iter().chain([(LIST, 1)]) {
            assert_eq!(
                ordinary.global_version(interface),
                Some(version),
                "{interface}"
            );
        }
    }

    /// Connects a client that holds `caps`, and waits until it has the globals.
    fn connect_holding(fixture: &mut Fixture, caps: ClientCaps) -> TestClient {
        let (server_end, client_end) = UnixStream::pair().unwrap();
        fixture
            .state_mut()
            .insert_client_with(server_end, caps)
            .unwrap();
        let mut client = TestClient::new(client_end).unwrap();
        fixture.roundtrip(&mut client).unwrap();
        fixture.roundtrip(&mut client).unwrap();
        client
    }

    /// J-4280: the listening socket's client that is the satellite kokeWM started holds the
    /// ordinary privileges and the satellite's mark, which no other holds; its windows' decorations
    /// hold the `xwayland` atom, other windows' do not.
    #[test]
    fn the_satellite_s_windows_hold_the_xwayland_atom() {
        assert_eq!(
            ClientCaps::listening(true),
            ClientCaps::ORDINARY | ClientCaps::XWAYLAND
        );
        assert_eq!(ClientCaps::listening(false), ClientCaps::ORDINARY);
        assert!(!ClientCaps::ORDINARY.contains(ClientCaps::XWAYLAND));
        let mut fixture = Fixture::new().unwrap();
        let mut atoms = Vec::new();
        for satellite in [true, false] {
            let mut client = connect_holding(&mut fixture, ClientCaps::listening(satellite));
            fixture.map_toplevel(&mut client).unwrap();
            let id = fixture.state().windows().focus().expect("the new window");
            let now = fixture
                .state()
                .decoration_atoms(id)
                .expect("its decoration's atoms");
            atoms.push(now.contains(koke_ui::StateAtom::Xwayland));
        }
        assert_eq!(atoms, [true, false], "the satellite's window alone");
    }

    /// The global table per caps: a global gated on a cap is listed to exactly the clients
    /// that hold it, and the listening socket's clients hold the ordinary caps.
    #[test]
    fn a_gated_global_is_listed_only_to_the_clients_that_hold_its_cap() {
        let holders = [
            ClientCaps::NONE,
            ClientCaps::ORDINARY,
            ClientCaps::INPUT_METHOD,
            ClientCaps::ORDINARY | ClientCaps::INPUT_METHOD | ClientCaps::VIRTUAL_KEYBOARD,
        ];
        let required = ALL
            .into_iter()
            .chain([ClientCaps::INPUT_METHOD | ClientCaps::VIRTUAL_KEYBOARD]);
        for required in required {
            let mut fixture = Fixture::new().unwrap();
            let display = fixture.state().display.clone();
            let gated = GatedGlobal::create(&display, required);
            for holder in holders {
                let client = connect_holding(&mut fixture, holder);
                assert_eq!(
                    client.global_version(GATED_INTERFACE).is_some(),
                    holder.contains(required),
                    "{required:?} listed to {holder:?}"
                );
                assert!(
                    client.global_version("wl_compositor").is_some(),
                    "the ordinary globals are listed to {holder:?}"
                );
            }
            let ordinary = fixture.connect().unwrap();
            assert_eq!(
                ordinary.global_version(GATED_INTERFACE).is_some(),
                ClientCaps::ORDINARY.contains(required),
                "{required:?} listed to a client of the listening socket"
            );
            assert!(gated.binds().is_empty());
        }
    }
}
