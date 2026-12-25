// SPDX-License-Identifier: GPL-3.0-or-later
//! How a request names a window and what it asks of its states.

use serde::{Deserialize, Serialize};

/// The window a request acts on: the one with the focus, or one by its identifier. In JSON a
/// string: `focused`, or the identifier (`GENERATION.NUMBER`, which is never that word).
///
/// The focus is the window manager's, as `activated` tells it: a layer surface that holds the
/// keyboard (a launcher, a logout menu) does not take it from the window.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum WindowSelector {
    /// The window with the focus.
    Focused,
    /// The window of this identifier (as [`Request::ToplevelList`](crate::Request::ToplevelList)
    /// tells).
    Id(String),
}

/// The word that selects the window with the focus.
const FOCUSED: &str = "focused";

impl From<String> for WindowSelector {
    fn from(name: String) -> Self {
        if name == FOCUSED {
            Self::Focused
        } else {
            Self::Id(name)
        }
    }
}

impl From<&str> for WindowSelector {
    fn from(name: &str) -> Self {
        name.to_owned().into()
    }
}

impl From<WindowSelector> for String {
    fn from(selector: WindowSelector) -> Self {
        match selector {
            WindowSelector::Focused => FOCUSED.into(),
            WindowSelector::Id(id) => id,
        }
    }
}

/// A state of a window a taskbar may change. In JSON its name, as
/// [`ToplevelInfo::state`](crate::event::ToplevelInfo::state) tells it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowState {
    /// It fills the usable part of its output.
    Maximized,
    /// It is hidden until it is restored.
    Minimized,
    /// It covers its output.
    Fullscreen,
}

/// What becomes of a [`WindowState`]. In JSON `on`, `off` or `toggle`.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StateChange {
    /// The window has the state.
    On,
    /// The window does not have it.
    Off,
    /// The other than it has when kokeWM takes the request.
    Toggle,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{StateChange, WindowSelector, WindowState};

    #[test]
    fn a_window_is_the_focused_one_or_an_identifier() {
        for (selector, value) in [
            (WindowSelector::Focused, json!("focused")),
            (WindowSelector::Id("0000002a.7".into()), json!("0000002a.7")),
        ] {
            assert_eq!(serde_json::to_value(&selector).unwrap(), value);
            assert_eq!(
                serde_json::from_value::<WindowSelector>(value).unwrap(),
                selector
            );
        }
        assert_eq!(WindowSelector::from("focused"), WindowSelector::Focused);
    }

    #[test]
    fn states_and_changes_are_told_by_name() {
        for (state, name) in [
            (WindowState::Maximized, "maximized"),
            (WindowState::Minimized, "minimized"),
            (WindowState::Fullscreen, "fullscreen"),
        ] {
            assert_eq!(serde_json::to_value(state).unwrap(), json!(name));
        }
        for (change, name) in [
            (StateChange::On, "on"),
            (StateChange::Off, "off"),
            (StateChange::Toggle, "toggle"),
        ] {
            assert_eq!(serde_json::to_value(change).unwrap(), json!(name));
        }
    }
}
