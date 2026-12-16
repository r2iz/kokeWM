// SPDX-License-Identifier: GPL-3.0-or-later
//! What kokeWM answers to a request: a payload, or an error with a code and a message.

use std::fmt;

use serde::{Deserialize, Serialize};
/// A JSON value: the payload of a successful [`Response`].
pub use serde_json::Value;

/// kokeWM's answer to one request, as JSON: `{"ok":<payload>}` or
/// `{"error":{"code":"unsupported","message":"…"}}`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Response {
    /// Done; the payload is the request's documented reply (see [`reply`](crate::reply)),
    /// or `null` for a request that has none.
    Ok(Value),
    /// Not done.
    Error {
        /// Why, for programs.
        code: ErrorCode,
        /// Why, for people.
        message: String,
    },
}

impl Response {
    /// A success carrying `payload` (one of the [`reply`](crate::reply) types). A payload that
    /// JSON cannot hold (a map with keys that are not strings) is a [`ErrorCode::Failed`]
    /// error instead.
    pub fn ok(payload: &impl Serialize) -> Self {
        match serde_json::to_value(payload) {
            Ok(value) => Self::Ok(value),
            Err(e) => Self::error(ErrorCode::Failed, format!("cannot write the reply: {e}")),
        }
    }

    /// A failure with `code` and `message`.
    pub fn error(code: ErrorCode, message: impl Into<String>) -> Self {
        Self::Error {
            code,
            message: message.into(),
        }
    }
}

/// Why kokeWM did not do what was asked. In JSON the snake_case name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// The line is no request kokeWM knows: not JSON, an unknown request, a missing field,
    /// or longer than the line cap.
    BadRequest,
    /// kokeWM cannot do this: not yet, or not with its backend.
    Unsupported,
    /// The request names something that is not there, such as an output.
    NotFound,
    /// kokeWM understood the request and refused it, such as a scale it cannot show.
    Refused,
    /// kokeWM tried and failed.
    Failed,
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::BadRequest => "bad_request",
            Self::Unsupported => "unsupported",
            Self::NotFound => "not_found",
            Self::Refused => "refused",
            Self::Failed => "failed",
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde_json::json;

    use super::{ErrorCode, Response};

    #[test]
    fn responses_have_their_documented_json() {
        let ok = Response::ok(&json!({"compositor": "0.1.0"}));
        assert_eq!(
            serde_json::to_value(&ok).unwrap(),
            json!({"ok": {"compositor": "0.1.0"}})
        );
        let none = Response::ok(&());
        assert_eq!(serde_json::to_value(&none).unwrap(), json!({"ok": null}));
        let error = Response::error(ErrorCode::Unsupported, "not yet");
        assert_eq!(
            serde_json::to_value(&error).unwrap(),
            json!({"error": {"code": "unsupported", "message": "not yet"}})
        );
        for response in [ok, none, error] {
            let text = serde_json::to_string(&response).unwrap();
            assert_eq!(serde_json::from_str::<Response>(&text).unwrap(), response);
        }
    }

    #[test]
    fn every_code_displays_as_its_json_name() {
        for code in [
            ErrorCode::BadRequest,
            ErrorCode::Unsupported,
            ErrorCode::NotFound,
            ErrorCode::Refused,
            ErrorCode::Failed,
        ] {
            assert_eq!(serde_json::to_value(code).unwrap(), json!(code.to_string()));
        }
    }

    #[test]
    fn a_payload_json_cannot_hold_is_a_failure() {
        let keys_not_strings = BTreeMap::from([((1, 2), 3)]);
        assert!(matches!(
            Response::ok(&keys_not_strings),
            Response::Error {
                code: ErrorCode::Failed,
                ..
            }
        ));
    }
}
