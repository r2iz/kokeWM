// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: the version gate against the XML the bindings are generated from. The requests, the
//! errors, the events and the objects' lives are tested with the app, whose toplevels they
//! need (`app::session_restore::tests::protocol`).

use super::wire::server::{
    xdg_session_manager_v1 as manager, xdg_session_v1 as session,
    xdg_toplevel_session_v1 as toplevel,
};
use crate::protocols::protocol_xml::Element::{Event, Request};
use crate::protocols::protocol_xml::Gate::Since;
use crate::protocols::protocol_xml::{GateRow, ProtocolXml, XDG_SESSION_MANAGEMENT};

const MANAGER: &str = "xdg_session_manager_v1";
const SESSION: &str = "xdg_session_v1";
const TOPLEVEL: &str = "xdg_toplevel_session_v1";

#[rustfmt::skip]
const GATES: [GateRow; 13] = [
    (MANAGER, Request("destroy"), Since(manager::REQ_DESTROY_SINCE)),
    (MANAGER, Request("get_session"), Since(manager::REQ_GET_SESSION_SINCE)),
    (SESSION, Request("destroy"), Since(session::REQ_DESTROY_SINCE)),
    (SESSION, Request("remove"), Since(session::REQ_REMOVE_SINCE)),
    (SESSION, Request("add_toplevel"), Since(session::REQ_ADD_TOPLEVEL_SINCE)),
    (SESSION, Request("restore_toplevel"), Since(session::REQ_RESTORE_TOPLEVEL_SINCE)),
    (SESSION, Request("remove_toplevel"), Since(session::REQ_REMOVE_TOPLEVEL_SINCE)),
    (SESSION, Event("created"), Since(session::EVT_CREATED_SINCE)),
    (SESSION, Event("restored"), Since(session::EVT_RESTORED_SINCE)),
    (SESSION, Event("replaced"), Since(session::EVT_REPLACED_SINCE)),
    (TOPLEVEL, Request("destroy"), Since(toplevel::REQ_DESTROY_SINCE)),
    (TOPLEVEL, Request("rename"), Since(toplevel::REQ_RENAME_SINCE)),
    (TOPLEVEL, Event("restored"), Since(toplevel::EVT_RESTORED_SINCE)),
];

#[test]
fn version_gate_every_event_and_request_against_the_xml() {
    let xml = ProtocolXml::read(&XDG_SESSION_MANAGEMENT);
    assert_eq!(
        xml.gate_mismatches(super::VERSION, &GATES),
        Vec::<String>::new()
    );
}
