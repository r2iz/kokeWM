// SPDX-License-Identifier: GPL-3.0-or-later
//! The bounds of what the user sends the policy (`kokectl policy message`; version 8,
//! ADR-047). kokeWM reads neither part: the policy names its messages and gives their contents
//! their meaning.

use std::time::Duration;

use crate::contract::PolicyMessage;

/// The longest name, in bytes (of UTF-8).
pub const MAX_NAME: usize = 64;

/// The longest body, in bytes (of UTF-8).
pub const MAX_BODY: usize = 4096;

/// How many messages kokeWM passes on in [`PER`], from all who send them: twice what a key held
/// down repeats.
pub const MOST: usize = 64;

/// The time [`MOST`] is counted over.
pub const PER: Duration = Duration::from_secs(1);

/// Why kokeWM does not pass a message on.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum InvalidMessage {
    /// No name.
    #[error("a message needs a name")]
    NoName,
    /// A name past [`MAX_NAME`].
    #[error("a name of {0} bytes: at most {MAX_NAME}")]
    NameTooLong(usize),
    /// A name with a control character.
    #[error("a control character in the name")]
    ControlInName,
    /// A body past [`MAX_BODY`].
    #[error("a body of {0} bytes: at most {MAX_BODY}")]
    BodyTooLong(usize),
}

/// The message of `name` and `body`, if it is within the bounds.
pub fn check(name: String, body: String) -> Result<PolicyMessage, InvalidMessage> {
    if name.is_empty() {
        return Err(InvalidMessage::NoName);
    }
    if name.len() > MAX_NAME {
        return Err(InvalidMessage::NameTooLong(name.len()));
    }
    if name.chars().any(char::is_control) {
        return Err(InvalidMessage::ControlInName);
    }
    if body.len() > MAX_BODY {
        return Err(InvalidMessage::BodyTooLong(body.len()));
    }
    Ok(PolicyMessage { name, body })
}

#[cfg(test)]
mod tests {
    use super::{InvalidMessage, MAX_BODY, MAX_NAME, check};

    fn refused(name: &str, body: &str) -> InvalidMessage {
        check(name.into(), body.into()).expect_err("refused")
    }

    #[test]
    fn a_message_within_its_bounds_is_passed_on_as_it_is() {
        let name = "é".repeat(MAX_NAME / 2);
        let body = "a\n\0".repeat(MAX_BODY / 3);
        let message = check(name.clone(), body.clone()).expect("within the bounds");
        assert_eq!((message.name, message.body), (name, body));
        assert!(check("volume".into(), String::new()).is_ok(), "no body");
    }

    #[test]
    fn a_message_past_a_bound_is_refused() {
        assert_eq!(refused("", "42"), InvalidMessage::NoName);
        assert_eq!(
            refused(&"a".repeat(MAX_NAME + 1), ""),
            InvalidMessage::NameTooLong(MAX_NAME + 1)
        );
        assert_eq!(refused("a\nb", ""), InvalidMessage::ControlInName);
        assert_eq!(
            refused("a", &"b".repeat(MAX_BODY + 1)),
            InvalidMessage::BodyTooLong(MAX_BODY + 1)
        );
    }
}
