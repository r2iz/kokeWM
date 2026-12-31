// SPDX-License-Identifier: GPL-3.0-or-later
//! The event sources (m6-plan 4.7, I2): the state of each kind of event as the app holds it
//! now, read once a loop iteration (after `State::refresh_published`) for the kinds the
//! subscribers picked.
//!
//! | kind | from |
//! |---|---|
//! | outputs | the backend's heads as applied ([`ShowsHeads`]; every connected head, enabled or not), their power (`OutputEntry::powered`) and their HDR (`IpcTarget::output_color`) |
//! | toplevels | the toplevel list (`wm::export`): its identifiers, app_ids, primary outputs and states (`activated` for the policy's focus, `maximized`, `minimized`, `fullscreen`). Never a title |
//! | focus | the toplevel with the policy's focus and its output, else the output under the pointer |
//! | groups | the groups the policy declared and the one each output shows |
//! | capture | the captures that run, as the capture indicator counts them (`State::captures_running`: the capture sessions kokeWM holds, ext-image-copy-capture's with the cursor's, the ScreenCast face's casts, and the window shots under way) |
//! | policy | who decides for the policy (`State::policy_host`) and the host's stage |
//! | config | the configuration's loads (`State::config_load`) |
//! | effects | each heavy effect's trial and budget revert, and each output's blur (its state and why it fell back, ADR-031 decision 40), as `effects status` tells them (`IpcTarget::blur_status`) |

use std::collections::BTreeSet;

use koke_ipc::event::{
    CaptureState, ConfigState, EventKind, Focus, GroupInfo, Groups, OutputBlurState, OutputGroup,
    OutputInfo, PolicyState, Snapshot, ToplevelInfo,
};
use koke_ipc::reply::Mode;

use super::IpcTarget;
use super::answer::{effect_states, transform_name};
use super::blur_status::output_blur;
use super::observed::Observed;
use crate::app::State;
use crate::app::policy::HostDecides;
use crate::app::shell::heads::served::{ShowsHeads, output_view};
use crate::output::configure::DesiredColor;
use crate::wm::export::ToplevelState;

/// The state of `kinds` in `app` now.
pub(crate) fn observe<A: IpcTarget + ShowsHeads>(
    app: &mut A,
    kinds: &BTreeSet<EventKind>,
) -> Observed {
    let wants = |kind| kinds.contains(&kind);
    let outputs = wants(EventKind::Outputs).then(|| outputs(app));
    let blur = wants(EventKind::Effects).then(|| blur(app));
    let state = app.state_mut();
    let load = state.config_load();
    Observed {
        config_loads: load.count,
        snapshot: Snapshot {
            outputs,
            toplevels: wants(EventKind::Toplevels).then(|| toplevels(state)),
            focus: wants(EventKind::Focus).then(|| focus(state)),
            groups: wants(EventKind::Groups).then(|| groups(state)),
            capture: wants(EventKind::Capture).then(|| capture(state)),
            policy: wants(EventKind::Policy).then(|| policy(state)),
            config: wants(EventKind::Config).then(|| ConfigState {
                applied: load.refused.is_none(),
                message: load.refused.clone().unwrap_or_default(),
            }),
            effects: wants(EventKind::Effects).then(|| effect_states(state)),
            blur,
        },
    }
}

/// Every connected head as applied, in the backend's order, then the virtual outputs.
fn outputs<A: IpcTarget + ShowsHeads>(app: &mut A) -> Vec<OutputInfo> {
    let mut heads = app.heads_snapshot().heads().to_vec();
    let of_none = app.state_mut().outputs.iter();
    heads.extend(
        of_none
            .filter(|(_, entry)| entry.is_virtual)
            .map(|(_, entry)| output_view(entry)),
    );
    heads
        .iter()
        .map(|head| {
            let color = app.output_color(head.id);
            let state = app.state_mut();
            let entry = state
                .outputs
                .iter()
                .map(|(_, entry)| entry)
                .find(|entry| entry.head == head.id);
            let logical = entry.map(|entry| entry.frame.logical_rect());
            // A mirror's head is told with its source's place (ADR-041), and shows no windows.
            let shown = head.shown.filter(|_| entry.is_some());
            OutputInfo {
                name: head.identity.connector.clone(),
                enabled: shown.is_some(),
                powered: entry.is_some_and(|entry| entry.powered),
                mode: shown.map(|shown| Mode {
                    width: shown.mode.size.w(),
                    height: shown.mode.size.h(),
                    refresh_mhz: Some(shown.mode.refresh_mhz).filter(|&mhz| mhz > 0),
                }),
                scale: shown.map_or(1.0, |shown| shown.scale.as_f64()),
                transform: transform_name(
                    shown.map_or(koke_geom::Transform::Normal, |shown| shown.transform),
                )
                .into(),
                x: shown.map_or(0, |shown| shown.position.x()),
                y: shown.map_or(0, |shown| shown.position.y()),
                width: logical.map_or(0, |rect| rect.width()),
                height: logical.map_or(0, |rect| rect.height()),
                hdr: shown.is_some() && matches!(color, DesiredColor::Hdr(_)),
                is_virtual: entry.is_some_and(|entry| entry.is_virtual),
            }
        })
        .collect()
}

/// Each output's blur the effects' watch holds, in the order of the outputs table, as `effects
/// status` tells it, without the counts and the cooling's time (which change with each frame
/// and each moment).
fn blur<A: IpcTarget>(app: &mut A) -> Vec<OutputBlurState> {
    let blurs = app.blur_status();
    let state = app.state_mut();
    let now = koke_time::Clock::now(&state.clock);
    state
        .outputs
        .iter()
        .filter_map(|(id, entry)| {
            let (_, status) = blurs.iter().find(|(b, _)| *b == id)?;
            let told = output_blur(entry.identity.connector.clone(), status, now);
            Some(OutputBlurState {
                output: told.output,
                state: told.state,
                reason: told.reason,
            })
        })
        .collect()
}

/// The connector name of output `id`, while it shows windows.
fn output_name(state: &State, id: crate::input::OutputId) -> Option<String> {
    state
        .outputs
        .get(id)
        .map(|entry| entry.identity.connector.clone())
}

/// The mapped toplevels, in the order they mapped (kokectl's `toplevel list` too).
pub(super) fn toplevels(state: &State) -> Vec<ToplevelInfo> {
    let list = state.toplevel_list();
    list.list()
        .iter()
        .map(|toplevel| ToplevelInfo {
            id: list.identifier(toplevel.id),
            app_id: toplevel.app_id.clone(),
            output: toplevel.output.and_then(|id| output_name(state, id)),
            state: state_names(&toplevel.state),
        })
        .collect()
}

/// The names of `state`'s states, in the documented order.
fn state_names(state: &ToplevelState) -> Vec<String> {
    [
        (state.focused, "activated"),
        (state.maximized, "maximized"),
        (state.minimized, "minimized"),
        (state.fullscreen, "fullscreen"),
    ]
    .into_iter()
    .filter(|&(on, _)| on)
    .map(|(_, name)| name.into())
    .collect()
}

fn focus(state: &State) -> Focus {
    let list = state.toplevel_list();
    let focused = list.list().iter().find(|toplevel| toplevel.state.focused);
    Focus {
        toplevel: focused.map(|toplevel| list.identifier(toplevel.id)),
        output: focused
            .and_then(|toplevel| toplevel.output)
            .or_else(|| state.pointer_output())
            .and_then(|id| output_name(state, id)),
    }
}

fn groups(state: &State) -> Groups {
    let named = |name: &str| (!name.is_empty()).then(|| name.to_owned());
    Groups {
        groups: state
            .windows
            .declared_groups()
            .iter()
            .map(|group| GroupInfo {
                id: group.id.0,
                name: group.name.clone(),
                output: group.head.as_ref().and_then(|head| {
                    state
                        .outputs
                        .iter()
                        .find(|(_, entry)| group.belongs_to(&entry.identity))
                        .map_or_else(
                            || named(&head.connector),
                            |(_, entry)| Some(entry.identity.connector.clone()),
                        )
                }),
            })
            .collect(),
        current: state
            .outputs
            .iter()
            .filter_map(|(id, entry)| {
                Some(OutputGroup {
                    output: entry.identity.connector.clone(),
                    group: state.windows.shown_group(id)?.0,
                })
            })
            .collect(),
    }
}

fn capture(state: &State) -> CaptureState {
    let sessions = state.captures_running();
    CaptureState {
        active: sessions > 0,
        sessions: u32::try_from(sessions).unwrap_or(u32::MAX),
    }
}

fn policy(state: &State) -> PolicyState {
    let host = state.policy_host();
    PolicyState {
        host: match host.decides {
            HostDecides::Up => "up",
            HostDecides::Failover => "failover",
            HostDecides::GivenUp => "give_up",
            HostDecides::Evacuated => "evacuated",
        }
        .into(),
        stage: host.stage,
    }
}
