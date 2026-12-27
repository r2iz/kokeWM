// SPDX-License-Identifier: GPL-3.0-or-later
//! The seat's idleness (m2-plan 3.30, 4.6): kokeWM's own ext-idle-notify-v1
//! (`protocols::idle_notify`), idle-inhibit's inhibitors and the programs that hold the
//! idleness back over D-Bus (`org.freedesktop.ScreenSaver`, m3-plan P6b, and
//! `org.freedesktop.PowerManagement`'s `Inhibit`, judgment-log 138), over the pure `timers`.
//!
//! The user's input is the activity: it resumes the idle notifications and starts their
//! countdowns again. An inhibitor counts while its surface is visible: mapped (it and each
//! surface up to its root hold a buffer), and a shown window's (or one of its popups' or
//! subsurfaces'), a mapped layer surface's (or its popup's), or while the session is locked a
//! lock surface's, on a lit output. An output that goes dark (its session paused, or powered
//! off by DPMS) shows nothing, so the inhibitors on it stop counting; that is no activity, and
//! neither is the output lighting up again. Whether an inhibitor counts is looked at once per
//! loop iteration ([`State::follow_idle`]), which also sends the `idled` events that are due
//! and gives the loop its next deadline.
//!
//! A program's D-Bus inhibitor has no surface: it counts as a visible surface's does, from
//! the program's `Inhibit` to its `UnInhibit` (or its going), whatever is shown.
//!
//! Which holds there are is told (judgment-log 138): an INFO line when an idle inhibitor is
//! made (with whether it holds the idleness back now), each time it starts or stops holding
//! it back, when it is destroyed and when it goes with its surface, by its client's pid
//! alone; and the census counts the live inhibitors (`idle.inhibitors`, client-scoped) and
//! the programs' D-Bus cookies (`idle.dbus_holds`; koke-dbus logs those).
//!
//! The built-in DPMS timeout (`[power]`, m2-plan 3.26, O5) counts from the same activity: a
//! watcher of its own among the notifications' (`app::power` asks the outputs off when it is
//! idle). It obeys the inhibitors too, and with `disable_on_fullscreen` a fullscreen window
//! shown on a lit output. It counts only while an output is lit: not while the session is
//! paused (the user is on another VT), so that the user comes back to lit outputs, and its
//! countdown starts again when an output lights up.
//!
//! The idle lock (`[lock] after`, ADR-024) counts as the DPMS timeout does, by the same
//! activity, inhibitors and `disable_on_fullscreen`, but for one thing: dark outputs do not
//! hold it back. The session is left alone all the same when DPMS put the outputs off before
//! the lock was due, or when the user is on another VT, and is locked then too.

#[cfg(all(test, feature = "testkit"))]
mod tests;
mod timers;

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use koke_geom::{GlobalLogical, Rect};
use koke_resource::census::Tracked;
use koke_time::{Clock, MonoTime};
use smithay::backend::renderer::utils::with_renderer_surface_state;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{DisplayHandle, Resource, Weak};
use smithay::wayland::compositor::{get_parent, with_states};
use smithay::wayland::idle_inhibit::IdleInhibitHandler;

use super::State;
use super::census_keys::{IDLE_DBUS_HOLDS, IDLE_INHIBITORS};
use super::client::ClientProcess;
use super::locker::LockReason;
use super::windows::root_surface;
use crate::config::PowerConfig;
use crate::input::{InputEvent, KeySource};
use crate::protocols::idle_notify::{
    self, IdleKind, IdleNotification, IdleNotificationId, IdleNotifyHandler,
};
use crate::wm::Desk;
use timers::{IdleTimers, Inhibition};

/// A watcher of the seat's idleness.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Watch {
    Notification(IdleNotificationId),
    /// The built-in DPMS timeout.
    Dpms,
    /// The idle lock.
    Lock,
}

/// What a built-in watcher (the DPMS timeout's, the idle lock's) counts with.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct Countdown {
    timeout: Duration,
    /// A fullscreen window shown holds it back (`disable_on_fullscreen`).
    obeys_fullscreen: bool,
}

/// The idle notifications, their countdowns, and the idle inhibitors.
pub(super) struct Idle {
    timers: IdleTimers<Watch>,
    /// The DPMS timeout's watcher, if there is one.
    dpms: Option<Countdown>,
    /// The idle lock's watcher, if there is one.
    lock: Option<Countdown>,
    notifications: BTreeMap<IdleNotificationId, IdleNotification>,
    /// The idle inhibitors (a surface may have several).
    inhibitors: Vec<Inhibitor>,
    /// The cookies programs hold over D-Bus to hold the idleness back, each counted in the
    /// census.
    programs: Vec<Tracked>,
}

/// An idle inhibitor, as the idleness follows it.
struct Inhibitor {
    /// Its surface, held weakly: Smithay does not tell when an inhibitor goes with its
    /// client, and a surface held here would keep its data (its held commits' buffers) until
    /// the next loop iteration, past the exit's census check.
    surface: Weak<WlSurface>,
    /// Its client's pid when it was made, for the log (unknown once the client is gone).
    pid: Option<u32>,
    /// It held the idleness back at the last look: its surface was shown on a lit output.
    holds: bool,
}

impl Inhibitor {
    /// Its client's pid as the log writes it.
    fn pid_text(&self) -> String {
        self.pid
            .map_or_else(|| "unknown".to_owned(), |pid| pid.to_string())
    }
}

/// The census's count of the idle inhibitors on a surface, one each, in the surface's data
/// map: one goes when an inhibitor is destroyed (its surface gone or not), and the rest with
/// the surface's data, at once when its client goes (the exit checks the census without
/// another loop iteration), while [`Idle::inhibitors`] forgets an inhibitor whose surface
/// went only at the next [`State::follow_idle`].
#[derive(Default)]
struct CountedInhibitors(Mutex<Vec<Tracked>>);

impl Idle {
    /// Creates the `ext_idle_notifier_v1` global on `display`.
    pub(super) fn new(display: &DisplayHandle) -> Self {
        // The global lives as long as the display.
        let _global = idle_notify::create_global::<State>(display);
        Self {
            timers: IdleTimers::default(),
            dpms: None,
            lock: None,
            notifications: BTreeMap::new(),
            inhibitors: Vec::new(),
            programs: Vec::new(),
        }
    }
}

impl State {
    /// Follows the loop iteration that just ran, at `now`: whether an idle inhibitor counts
    /// now, and the idle notifications that became idle by then. Returns when to call this
    /// again at the latest (the loop's idle timer).
    pub(crate) fn follow_idle(&mut self, now: MonoTime) -> Option<MonoTime> {
        let surfaces = self.follow_inhibitors();
        let fullscreen = [self.idle.dpms, self.idle.lock]
            .into_iter()
            .flatten()
            .any(|countdown| countdown.obeys_fullscreen)
            && self.fullscreen_shown();
        let inhibition = Inhibition {
            surfaces: surfaces || !self.idle.programs.is_empty(),
            fullscreen,
            dark: !self.outputs.monitors().any(|(_, entry)| entry.lit),
        };
        self.idle.timers.set_inhibition(inhibition, now);
        for watch in self.idle.timers.due(now) {
            match watch {
                Watch::Notification(id) => {
                    if let Some(notification) = self.idle.notifications.get(&id) {
                        notification.idled();
                    }
                }
                Watch::Dpms => self.dpms_idle(),
                Watch::Lock => self.ask_lock(LockReason::Idle),
            }
        }
        self.idle.timers.deadline()
    }

    /// Follows the input `event` that the input path handles: the user's activity resumes
    /// the idle notifications and starts their countdowns again.
    pub(super) fn idle_input(&mut self, event: &InputEvent) {
        if !is_activity(event) {
            return;
        }
        self.user_activity();
    }

    pub(super) fn user_activity(&mut self) {
        let now = self.clock.now();
        for watch in self.idle.timers.activity(now) {
            if let Watch::Notification(id) = watch
                && let Some(notification) = self.idle.notifications.get(&id)
            {
                notification.resumed();
            }
        }
        self.wake_outputs();
    }

    /// Programs hold the idleness back over D-Bus with `holds` cookies now (0: none does any
    /// more): any counts as an idle inhibitor's visible surface does, from the next loop
    /// iteration on, and the census counts them (`idle.dbus_holds`).
    pub(super) fn programs_hold_idle(&mut self, holds: usize) {
        let census = &self.census;
        self.idle
            .programs
            .resize_with(holds, || census.track(IDLE_DBUS_HOLDS));
    }

    /// Looks at the idle inhibitors: forgets those whose surface went, tells of each that
    /// starts or stops holding the idleness back, and returns whether any holds it back now.
    fn follow_inhibitors(&mut self) -> bool {
        let mut inhibitors = std::mem::take(&mut self.idle.inhibitors);
        inhibitors.retain_mut(|inhibitor| {
            let Ok(surface) = inhibitor.surface.upgrade() else {
                tracing::info!(
                    pid = %inhibitor.pid_text(),
                    "an idle inhibitor went with its surface"
                );
                return false;
            };
            let holds = self.inhibitor_counts(&surface);
            if holds != inhibitor.holds {
                inhibitor.holds = holds;
                let pid = inhibitor.pid_text();
                if holds {
                    tracing::info!(%pid, "an idle inhibitor holds the idleness back");
                } else {
                    tracing::info!(%pid, "an idle inhibitor no longer holds the idleness back");
                }
            }
            true
        });
        let any = inhibitors.iter().any(|inhibitor| inhibitor.holds);
        self.idle.inhibitors = inhibitors;
        any
    }

    /// Follows `[power]` of the configuration: the DPMS timeout's watcher counts down its
    /// `dpms_timeout` from now when that or `disable_on_fullscreen` changed (none without a
    /// timeout).
    pub(super) fn configure_dpms(&mut self, power: &PowerConfig) {
        let dpms = power.dpms_timeout.map(|timeout| Countdown {
            timeout,
            obeys_fullscreen: power.disable_on_fullscreen,
        });
        if std::mem::replace(&mut self.idle.dpms, dpms) != dpms {
            self.watch_countdown(Watch::Dpms, dpms, true);
        }
    }

    /// Follows the idle lock of the configuration: its watcher counts down `after` from now
    /// when that or `[power] disable_on_fullscreen` changed (none without it).
    pub(super) fn configure_idle_lock(&mut self, after: Option<Duration>) {
        let lock = after.map(|timeout| Countdown {
            timeout,
            obeys_fullscreen: self.config().power.disable_on_fullscreen,
        });
        if std::mem::replace(&mut self.idle.lock, lock) != lock {
            self.watch_countdown(Watch::Lock, lock, false);
        }
    }

    /// Counts `countdown` down from now for the built-in watcher `watch` (nothing for `None`),
    /// held back by the inhibitors, by a fullscreen window if it says so, and by dark outputs
    /// if `obeys_dark`.
    fn watch_countdown(&mut self, watch: Watch, countdown: Option<Countdown>, obeys_dark: bool) {
        let Some(countdown) = countdown else {
            self.idle.timers.remove(watch);
            return;
        };
        let obeys = Inhibition {
            surfaces: true,
            fullscreen: countdown.obeys_fullscreen,
            dark: obeys_dark,
        };
        let now = self.clock.now();
        self.idle.timers.add(watch, countdown.timeout, obeys, now);
    }

    /// Whether a fullscreen window is shown in front on a lit monitor.
    fn fullscreen_shown(&self) -> bool {
        if !self.any_shown_fullscreen() {
            return false;
        }
        self.outputs
            .monitors()
            .any(|(id, entry)| entry.lit && self.has_front_fullscreen(id))
    }

    /// Whether an inhibitor on `surface` counts: the surface is visible on a lit monitor (who
    /// watches a virtual output does not sit at this seat). It is mapped (it and each surface
    /// up to its root hold a buffer: idle-inhibit-unstable-v1 honours no inhibitor of an
    /// unmapped surface), and its root shows there.
    fn inhibitor_counts(&self, surface: &WlSurface) -> bool {
        let mut part = Some(surface.clone());
        while let Some(current) = part {
            let mapped = with_renderer_surface_state(&current, |state| state.buffer().is_some());
            if mapped != Some(true) {
                return false;
            }
            part = get_parent(&current);
        }
        let Some(shown) = self.visible_rect(&root_surface(surface)) else {
            return false;
        };
        self.surface_desk(surface) == Desk::Monitors
            && (self.outputs.monitors()).any(|(_, entry)| {
                entry.lit && entry.frame.logical_rect().to_f64().intersects(&shown)
            })
    }

    /// Where the surface tree of `root` shows on the desktop, if anywhere: a lock surface's
    /// output while the session is locked, else a mapped layer surface's output (it or its
    /// popup), else the frame of the shown window whose toplevel (or popup) it is.
    fn visible_rect(&self, root: &WlSurface) -> Option<Rect<f64, GlobalLogical>> {
        if self.session_locked() {
            let id = self.lock_surface_output(root)?;
            return Some(self.outputs.get(id)?.frame.logical_rect().to_f64());
        }
        if let Some(id) = self.layer_shown(root) {
            return Some(self.outputs.get(id)?.frame.logical_rect().to_f64());
        }
        let id = self
            .window_of(root)
            .or_else(|| self.popup_window_of(root))?;
        let at = self.windows.shown_at(id)?;
        let size = self.frame_size(self.windows.get(id)?.window());
        Rect::new(at, size).ok()
    }
}

/// Whether input `event` is the user's activity: a physical or remote key (excluding
/// input method handback), the pointer's motion (relative too), buttons and scrolls,
/// touchpad gestures, and a tablet's tool. A nested host's keyboard entering, the pointer
/// leaving or a reset at a pause is not.
fn is_activity(event: &InputEvent) -> bool {
    match event {
        InputEvent::Key { source, .. } => !matches!(source, KeySource::Auxiliary(_)),
        InputEvent::PointerMotion { .. }
        | InputEvent::PointerRelative { .. }
        | InputEvent::PointerMotionAbsolute { .. }
        | InputEvent::VirtualButton { .. }
        | InputEvent::PointerButton { .. }
        | InputEvent::PointerAxis(_)
        | InputEvent::Tablet(_)
        | InputEvent::Gesture(_)
        | InputEvent::DeviceGesture(..) => true,
        InputEvent::KeyboardReset { .. }
        | InputEvent::PointerReset
        | InputEvent::PointerLeft
        | InputEvent::DeviceAdded(_)
        | InputEvent::DeviceRemoved(_) => false,
    }
}

impl IdleNotifyHandler for State {
    fn new_idle_notification(
        &mut self,
        notification: IdleNotification,
        timeout: Duration,
        kind: IdleKind,
    ) {
        let id = notification.id();
        let obeys = Inhibition {
            surfaces: kind == IdleKind::Inhibitable,
            fullscreen: false,
            dark: false,
        };
        self.idle
            .timers
            .add(Watch::Notification(id), timeout, obeys, self.clock.now());
        self.idle.notifications.insert(id, notification);
    }

    fn idle_notification_gone(&mut self, id: IdleNotificationId) {
        self.idle.timers.remove(Watch::Notification(id));
        self.idle.notifications.remove(&id);
    }
}

impl IdleInhibitHandler for State {
    fn inhibit(&mut self, surface: WlSurface) {
        let pid = surface
            .client()
            .and_then(|client| ClientProcess::pid_of(&client.id(), &self.display));
        let holds = self.inhibitor_counts(&surface);
        let counted = self.census.track(IDLE_INHIBITORS);
        with_states(&surface, |states| {
            states
                .data_map
                .insert_if_missing_threadsafe(CountedInhibitors::default);
            if let Some(inhibitors) = states.data_map.get::<CountedInhibitors>() {
                inhibitors
                    .0
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(counted);
            }
        });
        tracing::info!(
            pid = %pid.map_or_else(|| "unknown".to_owned(), |pid| pid.to_string()),
            holds,
            "a client made an idle inhibitor"
        );
        self.idle.inhibitors.push(Inhibitor {
            surface: surface.downgrade(),
            pid,
            holds,
        });
    }

    fn uninhibit(&mut self, surface: WlSurface) {
        // Also when the surface went first: Smithay's handle still carries its data, which
        // the other inhibitors on it keep alive.
        with_states(&surface, |states| {
            if let Some(inhibitors) = states.data_map.get::<CountedInhibitors>() {
                inhibitors
                    .0
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .pop();
            }
        });
        if let Some(at) = self
            .idle
            .inhibitors
            .iter()
            .position(|inhibitor| inhibitor.surface == surface)
        {
            let inhibitor = self.idle.inhibitors.remove(at);
            tracing::info!(
                pid = %inhibitor.pid_text(),
                held = inhibitor.holds,
                "a client destroyed an idle inhibitor"
            );
        }
    }
}
