// SPDX-License-Identifier: GPL-3.0-or-later
//! What a subscriber hears (m6-plan 3 の 42, 4.7): the kinds of events it picks with
//! [`Request::Subscribe`](crate::Request::Subscribe), the [`Snapshot`] of their state it gets
//! first and again after it lagged, and the [`Event`]s that change that state.
//!
//! Every line of the stream carries `seq`, the connection's line number. The lines are:
//!
//! ```text
//! {"seq":1,"event":"sync","revision":4711,"outputs":[…],"toplevels":[…],…}
//! {"seq":2,"event":"toplevel_changed","id":"6e3f…","state":["minimized"]}
//! {"seq":3,"event":"capture","active":true,"sessions":1}
//! {"seq":41,"lagged":37}
//! {"seq":42,"event":"sync_chunk","revision":4790,"index":0,"last":false,"data":"{\"outputs\":…"}
//! ```
//!
//! A snapshot too long for one line comes in `sync_chunk`s: the `data` of chunks `0` to
//! `last`, joined, is the snapshot's JSON object. `lagged` tells how many events the
//! subscriber missed because it did not read; a snapshot follows it. Titles are never sent.
//! [`EventStream`](crate::EventStream) reads the lines back. kokeWM may add fields and events;
//! a reader ignores fields it does not know.

use serde::{Deserialize, Serialize};

use crate::reply::{EffectState, Mode};

/// A kind of event a subscriber picks. In JSON its snake_case name.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    /// The outputs: their heads, modes, scales, HDR and power.
    Outputs,
    /// The mapped toplevels: their identifiers, app_ids, states and outputs (no titles).
    Toplevels,
    /// Which toplevel and output have the focus.
    Focus,
    /// The groups (workspaces) and the one each output shows.
    Groups,
    /// Whether anything captures the screen, and how many sessions.
    Capture,
    /// The policy host: up, failed over, given up or evacuated by hand, and its stage.
    Policy,
    /// The result of the latest configuration (re)load.
    Config,
    /// The heavy effects' trials and quarantines, and each output's blur (ADR-031 decision
    /// 40).
    Effects,
}

impl EventKind {
    /// Every kind, in the order of their fields in a [`Snapshot`].
    pub const ALL: [Self; 8] = [
        Self::Outputs,
        Self::Toplevels,
        Self::Focus,
        Self::Groups,
        Self::Capture,
        Self::Policy,
        Self::Config,
        Self::Effects,
    ];
}

/// A set of [`EventKind`]s.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct KindSet(u8);

impl KindSet {
    /// The kinds a subscription names; none names them all.
    pub(crate) fn picked(kinds: &[EventKind]) -> Self {
        if kinds.is_empty() {
            return Self(u8::MAX);
        }
        Self(kinds.iter().fold(0, |bits, &kind| bits | Self::bit(kind)))
    }

    pub(crate) fn contains(self, kind: EventKind) -> bool {
        self.0 & Self::bit(kind) != 0
    }

    fn bit(kind: EventKind) -> u8 {
        1 << kind as u8
    }
}

/// The state of the picked kinds at one moment: the first thing a subscriber gets, and what
/// it gets again after it lagged. A kind not picked is absent.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    /// Every output kokeWM knows, enabled or not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outputs: Option<Vec<OutputInfo>>,
    /// The mapped toplevels, in the order they mapped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub toplevels: Option<Vec<ToplevelInfo>>,
    /// The focus.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus: Option<Focus>,
    /// The groups.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub groups: Option<Groups>,
    /// The captures.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capture: Option<CaptureState>,
    /// The policy host.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub policy: Option<PolicyState>,
    /// The latest configuration load.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config: Option<ConfigState>,
    /// Every heavy effect.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effects: Option<Vec<EffectState>>,
    /// Each output's blur (with the effects; none from a kokeWM before M6's wave 4a).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blur: Option<Vec<OutputBlurState>>,
}

impl Snapshot {
    /// The JSON object of the fields of `kinds` alone.
    pub(crate) fn to_json(&self, kinds: KindSet) -> Result<String, serde_json::Error> {
        let pick = |kind| kinds.contains(kind);
        serde_json::to_string(&SnapshotView {
            outputs: self.outputs.as_ref().filter(|_| pick(EventKind::Outputs)),
            toplevels: self
                .toplevels
                .as_ref()
                .filter(|_| pick(EventKind::Toplevels)),
            focus: self.focus.as_ref().filter(|_| pick(EventKind::Focus)),
            groups: self.groups.as_ref().filter(|_| pick(EventKind::Groups)),
            capture: self.capture.as_ref().filter(|_| pick(EventKind::Capture)),
            policy: self.policy.as_ref().filter(|_| pick(EventKind::Policy)),
            config: self.config.as_ref().filter(|_| pick(EventKind::Config)),
            effects: self.effects.as_ref().filter(|_| pick(EventKind::Effects)),
            blur: self.blur.as_ref().filter(|_| pick(EventKind::Effects)),
        })
    }
}

/// A [`Snapshot`] seen through a [`KindSet`], written without a copy. Its fields are the
/// snapshot's.
#[derive(Serialize)]
struct SnapshotView<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    outputs: Option<&'a Vec<OutputInfo>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    toplevels: Option<&'a Vec<ToplevelInfo>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    focus: Option<&'a Focus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    groups: Option<&'a Groups>,
    #[serde(skip_serializing_if = "Option::is_none")]
    capture: Option<&'a CaptureState>,
    #[serde(skip_serializing_if = "Option::is_none")]
    policy: Option<&'a PolicyState>,
    #[serde(skip_serializing_if = "Option::is_none")]
    config: Option<&'a ConfigState>,
    #[serde(skip_serializing_if = "Option::is_none")]
    effects: Option<&'a Vec<EffectState>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    blur: Option<&'a Vec<OutputBlurState>>,
}

/// A change of the state a [`Snapshot`] holds. In JSON its fields with `event`, the variant's
/// snake_case name: `{"event":"capture","active":true,"sessions":1}`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    /// An output appeared or changed: its whole state now.
    OutputChanged(OutputInfo),
    /// An output went away.
    OutputRemoved {
        /// Its connector name.
        name: String,
    },
    /// A toplevel mapped.
    ToplevelAdded(ToplevelInfo),
    /// A mapped toplevel changed: the fields that changed.
    ToplevelChanged(ToplevelChange),
    /// A toplevel unmapped. Its identifier is never used again.
    ToplevelRemoved {
        /// Its identifier.
        id: String,
    },
    /// The focus moved: where it is now.
    Focus(Focus),
    /// The groups or the group an output shows changed: all of them now.
    Groups(Groups),
    /// A capture started or ended: the captures now.
    Capture(CaptureState),
    /// The policy host changed: its state now.
    Policy(PolicyState),
    /// The configuration was loaded again: the result.
    Config(ConfigState),
    /// A heavy effect's trial or quarantine changed: its state now.
    Effect(EffectState),
    /// An output's blur fell back to its tint, was probed or came back, or an output's blur
    /// came or went (ADR-031 decision 40): every output's now.
    Blur {
        /// Each output's blur, in the order of the outputs.
        outputs: Vec<OutputBlurState>,
    },
}

impl Event {
    /// The JSON names of every event, `sync` and `sync_chunk` aside.
    pub(crate) const NAMES: [&'static str; 12] = [
        "output_changed",
        "output_removed",
        "toplevel_added",
        "toplevel_changed",
        "toplevel_removed",
        "focus",
        "groups",
        "capture",
        "policy",
        "config",
        "effect",
        "blur",
    ];

    /// The kind a subscriber picks to hear it.
    pub fn kind(&self) -> EventKind {
        match self {
            Self::OutputChanged(_) | Self::OutputRemoved { .. } => EventKind::Outputs,
            Self::ToplevelAdded(_) | Self::ToplevelChanged(_) | Self::ToplevelRemoved { .. } => {
                EventKind::Toplevels
            }
            Self::Focus(_) => EventKind::Focus,
            Self::Groups(_) => EventKind::Groups,
            Self::Capture(_) => EventKind::Capture,
            Self::Policy(_) => EventKind::Policy,
            Self::Config(_) => EventKind::Config,
            Self::Effect(_) | Self::Blur { .. } => EventKind::Effects,
        }
    }
}

/// One output: what kokeWM applied, not what it was asked (m6-plan 3 の 20).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OutputInfo {
    /// The connector name, such as `DP-2`.
    pub name: String,
    /// Whether it shows windows (false also for one that mirrors another output).
    pub enabled: bool,
    /// Whether its screen is on (false: powered off, by kokectl, a client or idleness).
    pub powered: bool,
    /// The mode it is driven at; `null` when disabled.
    pub mode: Option<Mode>,
    /// The scale, such as 1.5.
    pub scale: f64,
    /// The transform, as in [`reply::Output`](crate::reply::Output).
    pub transform: String,
    /// The left edge in the global logical space.
    pub x: i32,
    /// The top edge in the global logical space.
    pub y: i32,
    /// The logical width.
    pub width: i32,
    /// The logical height.
    pub height: i32,
    /// Whether it shows HDR10 (false: SDR).
    pub hdr: bool,
    /// Whether it is a virtual one, with no monitor. Absent (an older kokeWM): false.
    #[serde(rename = "virtual", default)]
    pub is_virtual: bool,
}

/// One mapped toplevel. Never its title.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToplevelInfo {
    /// Its identifier, as in [`reply::Toplevel`](crate::reply::Toplevel).
    pub id: String,
    /// Its app_id (empty if its client set none).
    pub app_id: String,
    /// The output it belongs to (its shell output: the one it is shown on, or was last);
    /// `null` when none.
    pub output: Option<String>,
    /// Its states: `activated`, `maximized`, `minimized`, `fullscreen`.
    pub state: Vec<String>,
}

/// What changed of a mapped toplevel: the fields present changed to their values.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToplevelChange {
    /// Its identifier.
    pub id: String,
    /// Its new app_id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_id: Option<String>,
    /// Its new output; `null` when it has none now.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    pub output: Option<Option<String>>,
    /// Its new states.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<Vec<String>>,
}

/// A field that is present, even as `null`.
fn present<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

/// Where the focus is.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Focus {
    /// The toplevel with the keyboard focus; `null` when none has it.
    pub toplevel: Option<String>,
    /// The output the focus is on; `null` when there is none.
    pub output: Option<String>,
}

/// The groups the policy declared and the one each output shows.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Groups {
    /// Every group, in the order declared.
    pub groups: Vec<GroupInfo>,
    /// The group each enabled output shows.
    pub current: Vec<OutputGroup>,
}

/// One group.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupInfo {
    /// The policy's identifier of it.
    pub id: u32,
    /// Its name for people (empty if none).
    pub name: String,
    /// The output it belongs to; `null` for one any output may show.
    pub output: Option<String>,
}

/// The group an output shows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutputGroup {
    /// The output's connector name.
    pub output: String,
    /// The group's identifier.
    pub group: u32,
}

/// The captures (the values of the capture indicator, m3-plan C4).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureState {
    /// Whether anything captures.
    pub active: bool,
    /// How many capture sessions run.
    pub sessions: u32,
}

/// One output's blur (ADR-031 decision 40), as `effects status` tells it, without its counts
/// and its cooling's time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutputBlurState {
    /// The output's connector name.
    pub output: String,
    /// `enabled` (its glasses blur), `fallback` (they draw their tint alone for a cooling) or
    /// `probe` (they blur again and are measured).
    pub state: String,
    /// Why it fell back, while it is `fallback`: `overrun`, `probe` or `allocation`.
    pub reason: Option<String>,
}

/// The policy host.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyState {
    /// `up` (the host decides), `failover` (kokeWM's own policy decides while the host is
    /// restarted), `give_up` (kokeWM stopped restarting it) or `evacuated` (by hand).
    pub host: String,
    /// The stage of the contract the host speaks; `null` while no host is connected.
    pub stage: Option<u32>,
}

/// The result of a configuration load.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfigState {
    /// Whether it was applied (false: refused, the previous configuration stays).
    pub applied: bool,
    /// Why it was refused; empty when applied.
    pub message: String,
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{
        CaptureState, ConfigState, Event, EventKind, Focus, GroupInfo, Groups, KindSet,
        OutputBlurState, OutputGroup, OutputInfo, PolicyState, Snapshot, ToplevelChange,
        ToplevelInfo,
    };
    use crate::reply::{EffectState, Mode};

    fn output() -> OutputInfo {
        OutputInfo {
            name: "DP-2".into(),
            enabled: true,
            powered: true,
            mode: Some(Mode {
                width: 3840,
                height: 2160,
                refresh_mhz: Some(144_000),
            }),
            scale: 1.5,
            transform: "normal".into(),
            x: 0,
            y: 0,
            width: 2560,
            height: 1440,
            hdr: false,
            is_virtual: false,
        }
    }

    fn foot() -> ToplevelInfo {
        ToplevelInfo {
            id: "6e3f".into(),
            app_id: "foot".into(),
            output: Some("DP-2".into()),
            state: vec!["activated".into()],
        }
    }

    fn snapshot() -> Snapshot {
        Snapshot {
            outputs: Some(vec![output()]),
            toplevels: Some(vec![foot()]),
            focus: Some(Focus {
                toplevel: Some("6e3f".into()),
                output: Some("DP-2".into()),
            }),
            groups: Some(Groups {
                groups: vec![GroupInfo {
                    id: 1,
                    name: "1,1".into(),
                    output: Some("DP-2".into()),
                }],
                current: vec![OutputGroup {
                    output: "DP-2".into(),
                    group: 1,
                }],
            }),
            capture: Some(CaptureState {
                active: false,
                sessions: 0,
            }),
            policy: Some(PolicyState {
                host: "up".into(),
                stage: Some(3),
            }),
            config: Some(ConfigState {
                applied: true,
                message: String::new(),
            }),
            effects: Some(vec![EffectState {
                name: "zap".into(),
                trial: "proven".into(),
                reverted: None,
            }]),
            blur: Some(vec![blur("DP-2", "enabled", None)]),
        }
    }

    fn blur(output: &str, state: &str, reason: Option<&str>) -> OutputBlurState {
        OutputBlurState {
            output: output.into(),
            state: state.into(),
            reason: reason.map(Into::into),
        }
    }

    /// Every event with its documented JSON (m6-plan 4.7).
    fn table() -> Vec<(Event, Value)> {
        vec![
            (
                Event::OutputChanged(output()),
                json!({"event": "output_changed", "name": "DP-2", "enabled": true,
                    "powered": true,
                    "mode": {"width": 3840, "height": 2160, "refresh_mhz": 144000},
                    "scale": 1.5, "transform": "normal", "x": 0, "y": 0, "width": 2560,
                    "height": 1440, "hdr": false, "virtual": false}),
            ),
            (
                Event::OutputRemoved {
                    name: "HDMI-A-1".into(),
                },
                json!({"event": "output_removed", "name": "HDMI-A-1"}),
            ),
            (
                Event::ToplevelAdded(foot()),
                json!({"event": "toplevel_added", "id": "6e3f", "app_id": "foot",
                    "output": "DP-2", "state": ["activated"]}),
            ),
            (
                Event::ToplevelChanged(ToplevelChange {
                    id: "6e3f".into(),
                    app_id: None,
                    output: None,
                    state: Some(vec!["minimized".into()]),
                }),
                json!({"event": "toplevel_changed", "id": "6e3f", "state": ["minimized"]}),
            ),
            (
                Event::ToplevelChanged(ToplevelChange {
                    id: "6e3f".into(),
                    app_id: Some("org.foo".into()),
                    output: Some(None),
                    state: None,
                }),
                json!({"event": "toplevel_changed", "id": "6e3f", "app_id": "org.foo",
                    "output": null}),
            ),
            (
                Event::ToplevelRemoved { id: "6e3f".into() },
                json!({"event": "toplevel_removed", "id": "6e3f"}),
            ),
            (
                Event::Focus(Focus {
                    toplevel: None,
                    output: Some("DP-2".into()),
                }),
                json!({"event": "focus", "toplevel": null, "output": "DP-2"}),
            ),
            (
                Event::Groups(Groups {
                    groups: vec![GroupInfo {
                        id: 2,
                        name: String::new(),
                        output: None,
                    }],
                    current: vec![],
                }),
                json!({"event": "groups",
                    "groups": [{"id": 2, "name": "", "output": null}], "current": []}),
            ),
            (
                Event::Capture(CaptureState {
                    active: true,
                    sessions: 1,
                }),
                json!({"event": "capture", "active": true, "sessions": 1}),
            ),
            (
                Event::Policy(PolicyState {
                    host: "failover".into(),
                    stage: None,
                }),
                json!({"event": "policy", "host": "failover", "stage": null}),
            ),
            (
                Event::Config(ConfigState {
                    applied: false,
                    message: "line 3: unknown key".into(),
                }),
                json!({"event": "config", "applied": false,
                    "message": "line 3: unknown key"}),
            ),
            (
                Event::Effect(EffectState {
                    name: "zap".into(),
                    trial: "quarantined".into(),
                    reverted: None,
                }),
                json!({"event": "effect", "name": "zap", "trial": "quarantined",
                    "reverted": null}),
            ),
            (
                Event::Blur {
                    outputs: vec![
                        blur("DP-2", "fallback", Some("overrun")),
                        blur("DP-4", "enabled", None),
                    ],
                },
                json!({"event": "blur", "outputs": [
                    {"output": "DP-2", "state": "fallback", "reason": "overrun"},
                    {"output": "DP-4", "state": "enabled", "reason": null}]}),
            ),
        ]
    }

    #[test]
    fn every_event_has_its_documented_json() {
        for (event, value) in table() {
            assert_eq!(serde_json::to_value(&event).unwrap(), value, "{event:?}");
            assert_eq!(serde_json::from_value::<Event>(value).unwrap(), event);
        }
    }

    #[test]
    fn the_names_list_every_event() {
        let mut names: Vec<String> = table()
            .iter()
            .map(|(_, value)| value["event"].as_str().unwrap().to_owned())
            .collect();
        names.dedup();
        assert_eq!(names, Event::NAMES);
    }

    #[test]
    fn toplevel_change_tells_an_absent_output_from_none() {
        let unchanged: Event =
            serde_json::from_value(json!({"event": "toplevel_changed", "id": "a"})).unwrap();
        let none: Event =
            serde_json::from_value(json!({"event": "toplevel_changed", "id": "a", "output": null}))
                .unwrap();
        let Event::ToplevelChanged(unchanged) = unchanged else {
            panic!()
        };
        let Event::ToplevelChanged(none) = none else {
            panic!()
        };
        assert_eq!(unchanged.output, None);
        assert_eq!(none.output, Some(None));
    }

    #[test]
    fn each_event_belongs_to_its_kind() {
        let kinds: Vec<EventKind> = table().iter().map(|(event, _)| event.kind()).collect();
        use EventKind::*;
        assert_eq!(
            kinds,
            [
                Outputs, Outputs, Toplevels, Toplevels, Toplevels, Toplevels, Focus, Groups,
                Capture, Policy, Config, Effects, Effects
            ]
        );
    }

    #[test]
    fn kinds_have_their_names_and_none_picks_all() {
        let names: Vec<Value> = EventKind::ALL
            .iter()
            .map(|kind| serde_json::to_value(kind).unwrap())
            .collect();
        assert_eq!(
            names,
            [
                "outputs",
                "toplevels",
                "focus",
                "groups",
                "capture",
                "policy",
                "config",
                "effects"
            ]
        );
        let all = KindSet::picked(&[]);
        assert!(EventKind::ALL.iter().all(|&kind| all.contains(kind)));
        let two = KindSet::picked(&[EventKind::Focus, EventKind::Capture]);
        for kind in EventKind::ALL {
            assert_eq!(
                two.contains(kind),
                matches!(kind, EventKind::Focus | EventKind::Capture)
            );
        }
    }

    #[test]
    fn a_snapshot_through_all_kinds_is_the_snapshot() {
        let snapshot = snapshot();
        let all = snapshot.to_json(KindSet::picked(&[])).unwrap();
        assert_eq!(all, serde_json::to_string(&snapshot).unwrap());
        assert_eq!(serde_json::from_str::<Snapshot>(&all).unwrap(), snapshot);
    }

    /// ADR-031 decision 40: each output's blur comes with the effects, and alone with them.
    #[test]
    fn the_blur_comes_with_the_effects() {
        let json = snapshot()
            .to_json(KindSet::picked(&[EventKind::Effects]))
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&json).unwrap(),
            json!({"effects": [{"name": "zap", "trial": "proven", "reverted": null}],
                "blur": [{"output": "DP-2", "state": "enabled", "reason": null}]})
        );
        let older = json!({"effects": []});
        assert_eq!(
            serde_json::from_value::<Snapshot>(older).unwrap().blur,
            None
        );
    }

    #[test]
    fn a_snapshot_shows_the_picked_kinds_alone() {
        let json = snapshot()
            .to_json(KindSet::picked(&[EventKind::Toplevels, EventKind::Capture]))
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&json).unwrap(),
            json!({"toplevels": [{"id": "6e3f", "app_id": "foot", "output": "DP-2",
                "state": ["activated"]}],
                "capture": {"active": false, "sessions": 0}})
        );
    }
}
