// SPDX-License-Identifier: GPL-3.0-or-later
//! The heads served to output-management clients, and their configurations carried out
//! (m6-plan 3 の 18–22, 4.4, 4.13; ADR-030 decisions 4, 16, 17, 19): the state hands each
//! `apply` and `test` over ([`ServedHeads`] queues them in the dispatch); after the dispatch
//! the backend of the session ([`serve`]) tells the clients the heads as they are now, then
//! answers each configuration in turn:
//!
//! 1. One the client used before is `already_used`; one made at another serial than the
//!    heads' now is `cancelled` (its client saw heads that changed since, an earlier
//!    configuration's included); one that leaves out a head of its serial is
//!    `unconfigured_head` (`check_configuration`).
//! 2. A `test` destroyed before its answer is dropped; an `apply` is carried out all the
//!    same (its answer is never sent).
//! 3. What it asks becomes a change of every head ([`change_of`]); one that cannot be (a
//!    head or a mode that went) fails. Else the backend carries it out (`apply`: all or
//!    nothing) or TESTs it (`test`: nothing changes), and the answer is `succeeded` or
//!    `failed`.
//! 4. The answer goes first, then the heads as they are now and one `done` (when anything
//!    changed): a client reads what was applied after its answer, never a head's state in
//!    the middle of a change.
//!
//! `outputs.toml` is never written, and a color never changes (`HeadsChange` has neither).
//! A line tells each answer (S11's s11-outputs counts the `cancelled` and the `failed`).

use koke_geom::Size;
use koke_resource::census::Census;
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::reexports::wayland_server::backend::GlobalId;

use super::{Change, HeadView, Shown, Snapshot, change_of, head_key as key, wire_transform};
use crate::app::State;
use crate::app::census_keys::{
    SHELL_OUTPUT_CONFIGURATIONS, SHELL_OUTPUT_HEADS, SHELL_OUTPUT_MODES,
};
use crate::app::client::ClientCaps;
use crate::app::deferred::AppData;
use crate::app::output_change::{
    ConfigurationCheck, HeadsBackend, HeadsChangeOutcome, HeadsSerial, check_configuration,
};
use crate::app::outputs::Outputs;
use crate::output::configure::Mode;
use crate::protocols::output_management::{
    self, Answer, AskKind, ConfigurationAsk, ObjectKeys, OutputManagement, OutputManagementHandler,
};

/// The backend's heads as they are applied now.
pub(crate) trait ShowsHeads {
    fn heads_snapshot(&mut self) -> Snapshot;

    /// Optional monotonic stamp that changes whenever [`Self::heads_snapshot`] could differ.
    fn heads_stamp(&self) -> Option<u64> {
        None
    }

    /// Cheap, allocation-free check whether the backend's current heads match `told`.
    fn heads_unchanged(&self, _told: &Snapshot) -> bool {
        false
    }
}

/// The heads as the clients were told them, and the configurations waiting for the backend.
#[derive(Debug)]
pub(crate) struct ServedHeads {
    protocol: OutputManagement,
    #[expect(
        dead_code,
        reason = "held for its global: it lives as long as the state"
    )]
    global: GlobalId,
    /// What the clients were told last.
    told: Snapshot,
    /// Last [`ShowsHeads::heads_stamp`] observed when `told` was synced.
    last_stamp: Option<u64>,
    serial: HeadsSerial,
    asks: Vec<ConfigurationAsk>,
}

impl ServedHeads {
    /// The global for the clients that hold `OUTPUT_MANAGEMENT`, no head told yet.
    pub(crate) fn new(display: &DisplayHandle, census: &Census) -> Self {
        let global = output_management::create_global::<State>(
            display,
            ClientCaps::filter(ClientCaps::OUTPUT_MANAGEMENT),
        );
        let keys = ObjectKeys {
            heads: SHELL_OUTPUT_HEADS,
            modes: SHELL_OUTPUT_MODES,
            configurations: SHELL_OUTPUT_CONFIGURATIONS,
        };
        Self {
            protocol: OutputManagement::new(display, census, keys),
            global,
            told: Snapshot::default(),
            last_stamp: None,
            serial: HeadsSerial::default(),
            asks: Vec::new(),
        }
    }

    /// The connected heads as they were last.
    pub(crate) fn connected(&self) -> &[HeadView] {
        self.told.heads()
    }

    /// The heads are `now`: the clients are told the changes from before, then `done` with the
    /// next serial; nothing when nothing changed that the protocol tells of a head it has (a
    /// monitor's size is not). Whether anything had.
    fn tell(&mut self, now: Snapshot) -> bool {
        if self.told == now {
            return false;
        }
        let changes = Snapshot::diff(&self.told, &now);
        self.told = now;
        if changes.is_empty() {
            return true;
        }
        let protocol = &mut self.protocol;
        for change in changes {
            match change {
                Change::Removed(head) => protocol.remove_head(key(head)),
                Change::Added(view) => protocol.add_head::<State>(view.key(), view.facts()),
                Change::ModeRemoved(head, mode) => protocol.remove_mode(key(head), mode),
                Change::ModeAdded(head, mode) => protocol.add_mode::<State>(key(head), mode),
                Change::Enabled(head, on) => protocol.set_enabled(key(head), on),
                Change::CurrentMode(head, mode) => protocol.set_current_mode(key(head), mode),
                Change::Position(head, at) => protocol.set_position(key(head), at.x(), at.y()),
                Change::Transform(head, t) => {
                    protocol.set_transform(key(head), wire_transform(t));
                }
                Change::Scale(head, scale) => protocol.set_scale(key(head), scale.as_f64()),
                Change::AdaptiveSync(head, on) => protocol.set_adaptive_sync(key(head), on),
            }
        }
        self.serial = self.serial.next();
        protocol.done(self.serial.0);
        true
    }
}

impl State {
    /// The heads are `now`, as of `stamp`: the clients are told, and the devices that belong
    /// to a monitor find it.
    pub(in crate::app) fn heads_are(&mut self, now: Snapshot, stamp: Option<u64>) {
        let changed = self.heads.tell(now);
        self.heads.last_stamp = stamp;
        if changed {
            self.monitors_changed();
        }
    }
}

impl OutputManagementHandler for State {
    fn output_management(&mut self) -> &mut OutputManagement {
        &mut self.heads.protocol
    }

    fn configuration_asked(&mut self, ask: ConfigurationAsk) {
        self.heads.asks.push(ask);
    }
}

/// Tells the clients the heads of `app` as they are now, then answers the configurations
/// handed over since, each followed by the heads it changed (see the module).
pub(crate) fn serve<A>(app: &mut A)
where
    A: AppData + HeadsBackend + ShowsHeads,
{
    sync_heads(app);
    if app.state_mut().heads.asks.is_empty() {
        return;
    }
    let asks = std::mem::take(&mut app.state_mut().heads.asks);
    for ask in asks {
        if let Some(answer) = answer(app, &ask) {
            tracing::info!(kind = ?ask.kind, ?answer, "an output configuration was answered");
            app.state_mut()
                .heads
                .protocol
                .answer(ask.configuration, answer);
        }
        let now = app.heads_snapshot();
        let stamp = app.heads_stamp();
        app.state_mut().heads_are(now, stamp);
    }
}

/// Syncs `app`'s current heads to clients, skipping snapshot allocation when unchanged.
fn sync_heads<A>(app: &mut A)
where
    A: AppData + ShowsHeads,
{
    let stamp = app.heads_stamp();
    if stamp.is_some() && app.state_mut().heads.last_stamp == stamp {
        return;
    }
    let told = std::mem::take(&mut app.state_mut().heads.told);
    let unchanged = app.heads_unchanged(&told);
    app.state_mut().heads.told = told;
    if unchanged {
        app.state_mut().heads.last_stamp = stamp;
        return;
    }
    let now = app.heads_snapshot();
    app.state_mut().heads_are(now, stamp);
}

/// What `ask` is answered, once carried out; `None` for a `test` dropped.
fn answer<A>(app: &mut A, ask: &ConfigurationAsk) -> Option<Answer>
where
    A: AppData + HeadsBackend,
{
    let served = &app.state_mut().heads;
    let check = check_configuration(
        ask.used,
        HeadsSerial(ask.made_at),
        served.serial,
        ask.names_every_head,
    );
    match check {
        ConfigurationCheck::AlreadyUsed => return Some(Answer::AlreadyUsed),
        ConfigurationCheck::Cancelled => return Some(Answer::Cancelled),
        ConfigurationCheck::UnconfiguredHead => return Some(Answer::UnconfiguredHead),
        ConfigurationCheck::CarryOut => {}
    }
    if ask.kind == AskKind::Test && !served.protocol.is_live(ask.configuration) {
        return None;
    }
    let change = match change_of(&served.told, &ask.heads) {
        Ok(change) => change,
        Err(refusal) => {
            tracing::warn!(%refusal, "the output configuration names what is gone; nothing changed");
            return Some(Answer::Failed);
        }
    };
    Some(match ask.kind {
        AskKind::Apply => match app.change_heads(&change) {
            HeadsChangeOutcome::Applied => Answer::Succeeded,
            HeadsChangeOutcome::Refused(_)
            | HeadsChangeOutcome::RolledBack(_)
            | HeadsChangeOutcome::RollbackFailed { .. } => Answer::Failed,
        },
        AskKind::Test => match app.test_heads(&change) {
            Ok(()) => Answer::Succeeded,
            Err(refusal) => {
                tracing::info!(%refusal, "the output configuration's test was refused");
                Answer::Failed
            }
        },
    })
}

/// The heads of a backend whose heads are its outputs, each driven as the outputs' table
/// shows it (the nested and the headless ones, which change none of them while running):
/// its modes as its output offers them, its frame, no variable refresh.
pub(crate) fn outputs_snapshot(outputs: &Outputs) -> Snapshot {
    let heads = outputs
        .iter()
        .map(|(_, entry)| {
            let mode_of = |mode: smithay::output::Mode| {
                Some(Mode {
                    size: Size::new(mode.size.w, mode.size.h).ok()?,
                    refresh_mhz: u32::try_from(mode.refresh).unwrap_or(0),
                })
            };
            let mut modes: Vec<Mode> = entry
                .output
                .modes()
                .into_iter()
                .filter_map(mode_of)
                .collect();
            let preferred = entry.output.preferred_mode().and_then(mode_of);
            let current = entry
                .output
                .current_mode()
                .and_then(mode_of)
                .unwrap_or(Mode {
                    size: entry.frame.mode_size(),
                    refresh_mhz: 0,
                });
            // The mode it shows is one of its modes, whether its output lists it or not.
            if !modes.contains(&current) {
                modes.push(current);
            }
            let size = entry.output.physical_properties().size;
            let mm = |v: i32| u32::try_from(v).unwrap_or(0);
            HeadView {
                id: entry.head,
                identity: entry.identity.clone(),
                physical_mm: (mm(size.w), mm(size.h)),
                modes,
                preferred: preferred.into_iter().collect(),
                shown: Some(Shown {
                    mode: current,
                    position: entry.frame.origin(),
                    scale: entry.frame.scale(),
                    transform: entry.frame.transform(),
                }),
                adaptive_sync: false,
            }
        })
        .collect();
    Snapshot::new(heads)
}
