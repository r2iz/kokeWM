// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 (m6-plan 4.4a's version table, ADR-030 decision 2; 付録 C の C-36): the version each
//! event and request of wlr-foreign-toplevel-management is of, against the XML's copy the
//! bindings are generated from, and the `state` array each version is told.

use smithay::reexports::wayland_protocols_wlr::foreign_toplevel::v1::server::zwlr_foreign_toplevel_handle_v1 as handle;
use smithay::reexports::wayland_protocols_wlr::foreign_toplevel::v1::server::zwlr_foreign_toplevel_manager_v1 as manager;

use super::{ACTIVATED, FULLSCREEN, FULLSCREEN_SINCE, HandleState, MAXIMIZED, MINIMIZED, VERSION};
use crate::protocols::protocol_xml::Element::{Entry, Event, Request};
use crate::protocols::protocol_xml::Gate::Since;
use crate::protocols::protocol_xml::{FOREIGN_TOPLEVEL_MANAGEMENT, GateRow, ProtocolXml};

const MANAGER: &str = "zwlr_foreign_toplevel_manager_v1";
const HANDLE: &str = "zwlr_foreign_toplevel_handle_v1";

/// What this module sends and takes at each version (m6-plan 4.4a): an event sent to every
/// version is from 1, one its sender gates is from the gate the sender reads, and a request
/// is from the version the backend takes it.
const GATES: [GateRow; 22] = [
    (MANAGER, Event("toplevel"), Since(1)),
    (MANAGER, Event("finished"), Since(1)),
    (MANAGER, Request("stop"), Since(manager::REQ_STOP_SINCE)),
    (HANDLE, Event("title"), Since(1)),
    (HANDLE, Event("app_id"), Since(1)),
    (HANDLE, Event("output_enter"), Since(1)),
    (HANDLE, Event("output_leave"), Since(1)),
    (HANDLE, Event("state"), Since(1)),
    (HANDLE, Event("done"), Since(1)),
    (HANDLE, Event("closed"), Since(1)),
    // `ToplevelHandle::tells_parent`.
    (HANDLE, Event("parent"), Since(handle::EVT_PARENT_SINCE)),
    // `HandleState::encode`.
    (
        HANDLE,
        Entry("state", "fullscreen"),
        Since(FULLSCREEN_SINCE),
    ),
    (
        HANDLE,
        Request("set_maximized"),
        Since(handle::REQ_SET_MAXIMIZED_SINCE),
    ),
    (
        HANDLE,
        Request("unset_maximized"),
        Since(handle::REQ_UNSET_MAXIMIZED_SINCE),
    ),
    (
        HANDLE,
        Request("set_minimized"),
        Since(handle::REQ_SET_MINIMIZED_SINCE),
    ),
    (
        HANDLE,
        Request("unset_minimized"),
        Since(handle::REQ_UNSET_MINIMIZED_SINCE),
    ),
    (
        HANDLE,
        Request("activate"),
        Since(handle::REQ_ACTIVATE_SINCE),
    ),
    (HANDLE, Request("close"), Since(handle::REQ_CLOSE_SINCE)),
    (
        HANDLE,
        Request("set_rectangle"),
        Since(handle::REQ_SET_RECTANGLE_SINCE),
    ),
    (HANDLE, Request("destroy"), Since(handle::REQ_DESTROY_SINCE)),
    (
        HANDLE,
        Request("set_fullscreen"),
        Since(handle::REQ_SET_FULLSCREEN_SINCE),
    ),
    (
        HANDLE,
        Request("unset_fullscreen"),
        Since(handle::REQ_UNSET_FULLSCREEN_SINCE),
    ),
];

/// ADR-030 decision 2 (C-36): every event, request and newer entry, at each version from 1
/// to the global's, against the XML's copy (wayland-protocols-wlr 0.3.12).
#[test]
fn version_gate_every_event_request_and_entry_against_the_xml() {
    let xml = ProtocolXml::read(&FOREIGN_TOPLEVEL_MANAGEMENT);
    assert_eq!(xml.gate_mismatches(VERSION, &GATES), Vec::<String>::new());
}

/// The `state` values are the XML's enum.
#[test]
fn the_state_values_are_the_enum_s() {
    assert_eq!(MAXIMIZED, handle::State::Maximized as u32);
    assert_eq!(MINIMIZED, handle::State::Minimized as u32);
    assert_eq!(ACTIVATED, handle::State::Activated as u32);
    assert_eq!(FULLSCREEN, handle::State::Fullscreen as u32);
}

fn values(bytes: &[u8]) -> Vec<u32> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&chunk| u32::from_ne_bytes(chunk))
        .collect()
}

/// Each state on each version: native-endian u32 values in the enum's order, fullscreen
/// from version 2 on alone.
#[test]
fn version_gate_the_state_array() {
    let every = HandleState {
        maximized: true,
        minimized: true,
        activated: true,
        fullscreen: true,
    };
    let fullscreen = HandleState {
        fullscreen: true,
        activated: true,
        ..HandleState::default()
    };
    let rows = [
        (HandleState::default(), 1, vec![]),
        (every, 1, vec![0, 1, 2]),
        (every, 2, vec![0, 1, 2, 3]),
        (every, 3, vec![0, 1, 2, 3]),
        (fullscreen, 1, vec![2]),
        (fullscreen, 2, vec![2, 3]),
        (fullscreen, 3, vec![2, 3]),
    ];
    for (state, version, expected) in rows {
        assert_eq!(
            values(&state.encode(version)),
            expected,
            "{state:?} on version {version}"
        );
    }
}
