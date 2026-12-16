// SPDX-License-Identifier: GPL-3.0-or-later
//! The records of S11's test client (m6-s11 3): one JSON object a line, `t` in milliseconds
//! of `CLOCK_MONOTONIC`, then what was told, by ids, output names, states and counts. No
//! record holds a title or an app_id: the events that carry them are left out.

use koke_ipc::Value;

use crate::testkit::client::{OutputManagementEvent, TaskbarEvent, WorkspaceEvent};

/// One record: `t` and `fields`, as one line of JSON.
pub fn record(t_ms: u64, fields: &[(&str, Value)]) -> String {
    let mut line = Value::Object(Default::default());
    line["t"] = Value::from(t_ms);
    for (key, value) in fields {
        line[*key] = value.clone();
    }
    line.to_string()
}

fn event(name: &str) -> (&'static str, Value) {
    ("event", Value::from(name))
}

/// The record of a foreign-toplevel handle's or manager's event; `None` for the title and
/// the app_id.
pub fn toplevel_record(t_ms: u64, told: &TaskbarEvent) -> Option<String> {
    let handle = |h: usize| ("handle", Value::from(h));
    let fields = match told {
        TaskbarEvent::Title(..) | TaskbarEvent::AppId(..) => return None,
        TaskbarEvent::Toplevel(h) => vec![event("toplevel"), handle(*h)],
        TaskbarEvent::OutputEnter(h, output) => vec![
            event("output_enter"),
            handle(*h),
            ("output", Value::from(output.as_str())),
        ],
        TaskbarEvent::OutputLeave(h, output) => vec![
            event("output_leave"),
            handle(*h),
            ("output", Value::from(output.as_str())),
        ],
        TaskbarEvent::State(h, state) => vec![
            event("state"),
            handle(*h),
            (
                "state",
                Value::from(state.iter().map(|&s| state_name(s)).collect::<Vec<_>>()),
            ),
        ],
        TaskbarEvent::Parent(h, parent) => vec![
            event("parent"),
            handle(*h),
            ("parent", parent.map_or(Value::Null, Value::from)),
        ],
        TaskbarEvent::Done(h) => vec![event("done"), handle(*h)],
        TaskbarEvent::Closed(h) => vec![event("closed"), handle(*h)],
        TaskbarEvent::Finished => vec![event("finished")],
    };
    Some(record(t_ms, &fields))
}

/// The name of a value of zwlr_foreign_toplevel_handle_v1's state array.
fn state_name(state: u32) -> Value {
    match state {
        0 => Value::from("maximized"),
        1 => Value::from("minimized"),
        2 => Value::from("activated"),
        3 => Value::from("fullscreen"),
        other => Value::from(other),
    }
}

/// The record of an ext-workspace event; `None` for a workspace's `id` (kokeWM's own key).
pub fn workspace_record(t_ms: u64, told: &WorkspaceEvent) -> Option<String> {
    let group = |g: usize| ("group", Value::from(g));
    let workspace = |w: usize| ("workspace", Value::from(w));
    let fields = match told {
        WorkspaceEvent::Id(..) => return None,
        WorkspaceEvent::Group(g) => vec![event("group"), group(*g)],
        WorkspaceEvent::GroupCapabilities(g, c) => vec![
            event("group_capabilities"),
            group(*g),
            ("capabilities", Value::from(*c)),
        ],
        WorkspaceEvent::OutputEnter(g, output) => vec![
            event("output_enter"),
            group(*g),
            ("output", Value::from(output.as_str())),
        ],
        WorkspaceEvent::OutputLeave(g, output) => vec![
            event("output_leave"),
            group(*g),
            ("output", Value::from(output.as_str())),
        ],
        WorkspaceEvent::WorkspaceEnter {
            group: g,
            workspace: w,
        } => {
            vec![event("workspace_enter"), group(*g), workspace(*w)]
        }
        WorkspaceEvent::WorkspaceLeave {
            group: g,
            workspace: w,
        } => {
            vec![event("workspace_leave"), group(*g), workspace(*w)]
        }
        WorkspaceEvent::GroupRemoved(g) => vec![event("group_removed"), group(*g)],
        WorkspaceEvent::Workspace(w) => vec![event("workspace"), workspace(*w)],
        WorkspaceEvent::Name(w, name) => vec![
            event("name"),
            workspace(*w),
            ("name", Value::from(name.as_str())),
        ],
        WorkspaceEvent::Coordinates(w, c) => vec![
            event("coordinates"),
            workspace(*w),
            ("coordinates", Value::from(c.clone())),
        ],
        WorkspaceEvent::State(w, s) => {
            vec![event("state"), workspace(*w), ("state", Value::from(*s))]
        }
        WorkspaceEvent::Capabilities(w, c) => vec![
            event("capabilities"),
            workspace(*w),
            ("capabilities", Value::from(*c)),
        ],
        WorkspaceEvent::Removed(w) => vec![event("removed"), workspace(*w)],
        WorkspaceEvent::Done => vec![event("done")],
        WorkspaceEvent::Finished => vec![event("finished")],
    };
    Some(record(t_ms, &fields))
}

/// The record of a wlr-output-management event; `None` for a head's description, make,
/// model and serial number (the monitor's identity) and a configuration's answers (told only
/// to the client that configured).
pub fn output_record(t_ms: u64, told: &OutputManagementEvent) -> Option<String> {
    use OutputManagementEvent as E;
    let head = |h: usize| ("head", Value::from(h));
    let mode = |m: usize| ("mode", Value::from(m));
    let fields = match told {
        E::Description(..)
        | E::Make(..)
        | E::Model(..)
        | E::SerialNumber(..)
        | E::Succeeded(_)
        | E::Failed(_)
        | E::Cancelled(_) => return None,
        E::Head(_, h) => vec![event("head"), head(h.0)],
        E::Done(_, serial) => vec![event("done"), ("serial", Value::from(*serial))],
        E::ManagerFinished(_) => vec![event("finished")],
        E::Name(h, name) => vec![
            event("name"),
            head(h.0),
            ("name", Value::from(name.as_str())),
        ],
        E::PhysicalSize(h, w, ht) => vec![
            event("physical_size"),
            head(h.0),
            ("size", Value::from(vec![*w, *ht])),
        ],
        E::Mode(h, m) => vec![event("mode"), head(h.0), mode(m.0)],
        E::Enabled(h, on) => vec![event("enabled"), head(h.0), ("enabled", Value::from(*on))],
        E::CurrentMode(h, m) => vec![event("current_mode"), head(h.0), mode(m.0)],
        E::Position(h, x, y) => vec![
            event("position"),
            head(h.0),
            ("position", Value::from(vec![*x, *y])),
        ],
        E::Transform(h, t) => vec![
            event("transform"),
            head(h.0),
            ("transform", Value::from(*t)),
        ],
        E::Scale(h, s) => vec![event("scale"), head(h.0), ("scale", Value::from(*s))],
        E::HeadFinished(h) => vec![event("head_finished"), head(h.0)],
        E::AdaptiveSync(h, on) => vec![
            event("adaptive_sync"),
            head(h.0),
            ("adaptive_sync", Value::from(*on)),
        ],
        E::Size(m, w, ht) => vec![
            event("mode_size"),
            mode(m.0),
            ("size", Value::from(vec![*w, *ht])),
        ],
        E::Refresh(m, r) => vec![
            event("mode_refresh"),
            mode(m.0),
            ("refresh", Value::from(*r)),
        ],
        E::Preferred(m) => vec![event("mode_preferred"), mode(m.0)],
        E::ModeFinished(m) => vec![event("mode_finished"), mode(m.0)],
    };
    Some(record(t_ms, &fields))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::client::{ClientHead, ClientOutputManager};

    /// m6-plan 2.1 の 14: no record of a watch holds a title or an app_id; the others are
    /// JSON lines of ids, names, states and counts.
    #[test]
    fn the_watch_records_hold_ids_and_states_never_a_title() {
        assert_eq!(
            toplevel_record(5, &TaskbarEvent::Title(1, "S11-TITLE-1".into())),
            None
        );
        assert_eq!(
            toplevel_record(5, &TaskbarEvent::AppId(1, "foot".into())),
            None
        );
        assert_eq!(
            toplevel_record(5, &TaskbarEvent::State(1, vec![0, 2])).as_deref(),
            Some(r#"{"event":"state","handle":1,"state":["maximized","activated"],"t":5}"#)
        );
        assert_eq!(
            toplevel_record(6, &TaskbarEvent::OutputEnter(2, "DP-4".into())).as_deref(),
            Some(r#"{"event":"output_enter","handle":2,"output":"DP-4","t":6}"#)
        );
        assert_eq!(
            workspace_record(7, &WorkspaceEvent::State(3, 1)).as_deref(),
            Some(r#"{"event":"state","state":1,"t":7,"workspace":3}"#)
        );
        assert_eq!(
            workspace_record(7, &WorkspaceEvent::Id(3, "k".into())),
            None
        );
        assert_eq!(
            output_record(8, &OutputManagementEvent::Done(ClientOutputManager(0), 4)).as_deref(),
            Some(r#"{"event":"done","serial":4,"t":8}"#)
        );
        assert_eq!(
            output_record(
                8,
                &OutputManagementEvent::Model(ClientHead(0), "a monitor".into())
            ),
            None
        );
        assert_eq!(
            output_record(9, &OutputManagementEvent::AdaptiveSync(ClientHead(1), true)).as_deref(),
            Some(r#"{"adaptive_sync":true,"event":"adaptive_sync","head":1,"t":9}"#)
        );
        assert_eq!(
            record(1, &[("output", Value::from("a\"b"))]),
            r#"{"output":"a\"b","t":1}"#
        );
    }
}
