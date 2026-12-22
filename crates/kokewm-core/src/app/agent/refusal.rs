// SPDX-License-Identifier: GPL-3.0-or-later
//! Why a command was refused: a code for programs beside the text for people.
use std::borrow::Cow;

use crate::app::agent_observe::ObserveError;

/// A refused command. Version 1 replies carry only the text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Refusal {
    pub(super) code: &'static str,
    pub(super) error: Cow<'static, str>,
}

impl From<&'static str> for Refusal {
    fn from(error: &'static str) -> Self {
        let code = match error {
            "locked" => "locked",
            "unknown peer" | "inactive grant" => "inactive_grant",
            "access not granted" => "access_not_granted",
            "application takes no seat" => "seat_unsupported",
            "busy"
            | "protected input"
            | "user is operating this client"
            | "existing seat already delegated"
            | "existing seat already delegated for this client" => "busy",
            "grant limit" => "limit",
            "presentation feedback unavailable" => "presentation_unavailable",
            "unsupported version" | "unsupported recipient" | "unsupported character" => {
                "unsupported"
            }
            "window not shown" => "target_hidden",
            "outside window" | "outside application" => "outside_target",
            "input held"
            | "keys held"
            | "keys held on another target"
            | "release keys on the previous target first" => "input_held",
            "unavailable target"
            | "unknown window"
            | "ineligible target"
            | "target gone"
            | "held target unavailable"
            | "clicked target unavailable"
            | "lost pointer window"
            | "lost pointer grab"
            | "lost pointer target"
            | "lost keyboard focus"
            | "lost keyboard target"
            | "cannot create grant"
            | "no agent seat"
            | "agent keyboard unavailable"
            | "keyboard unavailable"
            | "keyboard not bound"
            | "pointer not bound"
            | "agent devices not bound"
            | "existing devices not bound" => "target_unavailable",
            _ => "invalid_request",
        };
        Self {
            code,
            error: error.into(),
        }
    }
}

impl From<ObserveError> for Refusal {
    fn from(error: ObserveError) -> Self {
        Self {
            code: error.code(),
            error: error.to_string().into(),
        }
    }
}
