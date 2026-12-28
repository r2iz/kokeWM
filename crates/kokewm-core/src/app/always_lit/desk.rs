// SPDX-License-Identifier: GPL-3.0-or-later
//! A desk without a device, for the tests: monitors that are plugged in and out, and a KMS that
//! takes them or refuses them. What is wanted of them, how it is configured, and the rule itself
//! are the app's own code; between them it does what `app::tty` does with the real heads
//! (`a_long_walk_goes_as_on_the_desk_without_a_device` holds the two to each other).

use std::cell::Cell;
use std::collections::BTreeSet;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};

use koke_geom::{Framebuffer, Size};

use super::{Desk, Lid, LidAndLight, panels_are_to_change};
use crate::app::control::{BackendControl, ConfigureMode, ControlError};
use crate::app::output_config::{ConfigureOutputsError, Step, configure};
use crate::app::power::PowerAsk;
use crate::app::profiles::{KeptOff, ModeSpec, OutputSettings, OutputWishes, Sight};
use crate::app::tty::refused_kept_off;
use crate::output::configure::{
    ConfigureError, DesiredColor, DesiredOutput, DesiredOutputs, Head, HeadId, HeadIdentity,
    KmsStep, Mode, Power, Rules, Shows,
};

/// What KMS drives a monitor in. The mode wanted of it is its fast one.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Takes {
    Any,
    /// Its preferred mode, not the fast one.
    Preferred,
    Nothing,
}

#[derive(Clone, Debug)]
pub(crate) struct Monitor {
    pub(crate) head: Head,
    pub(crate) takes: Takes,
    pub(crate) enabled: bool,
    pub(crate) plugged: bool,
    /// KMS refuses to power it on again.
    pub(crate) stays_off: bool,
    /// It did so, and the monitor is not on since.
    pub(crate) was_refused: Cell<bool>,
    /// KMS refuses to power it off.
    pub(crate) stays_on: bool,
    /// The one it mirrors, by its place. Without that one it shows the desktop.
    pub(crate) mirrors: Option<usize>,
}

impl Monitor {
    /// The one on `connector`, plugged in.
    pub(crate) fn on(connector: &str, id: HeadId, modes: [Mode; 2], takes: Takes) -> Self {
        let identity = HeadIdentity {
            make: String::new(),
            model: String::new(),
            serial: String::new(),
            connector: connector.into(),
        };
        Self {
            head: Head {
                id,
                identity,
                modes: modes.to_vec(),
            },
            takes,
            enabled: true,
            plugged: true,
            stays_off: false,
            was_refused: Cell::new(false),
            stays_on: false,
            mirrors: None,
        }
    }

    fn fast(&self) -> Mode {
        self.head.modes[1]
    }

    fn drives(&self, mode: Mode) -> bool {
        match self.takes {
            Takes::Any => true,
            Takes::Preferred => mode != self.fast(),
            Takes::Nothing => false,
        }
    }
}

/// What happens at the desk. A monitor is one by its place among them.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Event {
    Lid {
        closed: bool,
    },
    Plug(usize),
    Unplug(usize),
    /// `kokectl output NAME power off|on`.
    Named(usize, Power),
    /// `kokectl output all power off|on`.
    All(Power),
    /// The DPMS timeout.
    Idle,
    Input,
    Sleep,
    Woken,
    /// To another VT and back.
    RoundTrip,
    /// KMS refuses from now on to power the monitor on, or no longer.
    StaysOff(usize, bool),
    /// KMS refuses from now on to power the monitor off, or no longer.
    StaysOn(usize, bool),
}

#[derive(Clone, Debug)]
pub(crate) struct FakeDesk {
    pub(crate) monitors: Vec<Monitor>,
    /// Those the app took in.
    connected: Vec<Head>,
    wishes: OutputWishes,
    desired: DesiredOutputs,
    shown: DesiredOutputs,
    light: LidAndLight,
    lid: Lid,
    /// What the next input asks on.
    wakeable: BTreeSet<HeadId>,
    /// What the end of the sleep asks on.
    asleep: BTreeSet<HeadId>,
}

impl FakeDesk {
    /// The app starts with `monitors`; its panel goes off with the lid if that `covers`.
    pub(crate) fn new(monitors: Vec<Monitor>, covers: bool) -> Self {
        let mut wishes = OutputWishes::default();
        for monitor in &monitors {
            let settings = OutputSettings {
                enabled: Some(monitor.enabled),
                mode: Some(ModeSpec::of(monitor.fast())),
                ..OutputSettings::default()
            };
            wishes.change_session(&monitor.head.identity, settings);
        }
        let all: Vec<Head> = monitors.iter().map(|m| m.head.clone()).collect();
        for monitor in &monitors {
            if let Some(source) = monitor.mirrors {
                let source = Some(&all[source].identity);
                wishes = wishes.mirrored(&monitor.head.identity, source, &all);
            }
        }
        let plugged = monitors.iter().filter(|monitor| monitor.plugged);
        let mut desk = Self {
            connected: plugged.map(|monitor| monitor.head.clone()).collect(),
            monitors,
            wishes,
            desired: DesiredOutputs::default(),
            shown: DesiredOutputs::default(),
            light: LidAndLight::default(),
            lid: Lid {
                closed: false,
                open: true,
                covers,
            },
            wakeable: BTreeSet::new(),
            asleep: BTreeSet::new(),
        };
        desk.want_connected();
        desk.settle();
        desk
    }

    /// Whether the monitor shows the desktop.
    pub(crate) fn is_lit(&self, nth: usize) -> bool {
        self.knows(nth) && self.is_on(self.monitors[nth].head.id)
    }

    /// Whether the monitor is driven, on or off.
    pub(crate) fn is_driven(&self, nth: usize) -> bool {
        let id = self.monitors[nth].head.id;
        self.knows(nth) && self.shown.enabled(id).is_some()
    }

    /// Whether the monitor is driven, and off.
    pub(crate) fn is_powered_off(&self, nth: usize) -> bool {
        self.knows(nth) && self.is_off(self.monitors[nth].head.id)
    }

    fn is_off(&self, head: HeadId) -> bool {
        let shown = self.shown.enabled(head);
        shown.is_some_and(|output| output.power == Power::Off)
    }

    /// Whether the monitor may be asked on or off by its name: a mirror goes with its source.
    pub(crate) fn has_own_power(&self, nth: usize) -> bool {
        let shown = self.shown.enabled(self.monitors[nth].head.id);
        shown.is_none_or(|output| !matches!(output.shows, Shows::Mirror(_)))
    }

    /// Whether what the app has the heads do is what the wishes ask by now.
    pub(crate) fn wants_what_is_wished(&self) -> bool {
        self.wishes.desired(&self.connected) == self.desired
    }

    /// Whether the app took the monitor in.
    pub(crate) fn knows(&self, nth: usize) -> bool {
        let id = self.monitors[nth].head.id;
        self.connected.iter().any(|head| head.id == id)
    }

    pub(crate) fn is_lid_closed(&self) -> bool {
        self.lid.closed
    }

    /// Whether the lid turns the panel off (`panel_off_when_lid_closed`).
    pub(crate) fn covers(&self) -> bool {
        self.lid.covers
    }

    pub(crate) fn kept_off(&self) -> &KeptOff {
        self.wishes.kept_off()
    }

    /// All that what happens next depends on: two desks that are alike go on alike.
    pub(crate) fn fingerprint(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        let all: Vec<Head> = (self.monitors.iter())
            .map(|monitor| monitor.head.clone())
            .collect();
        // The modes that were kept, of the unplugged monitors too.
        let kept = self.wishes.uncovered().desired(&all);
        for monitor in &self.monitors {
            (monitor.plugged, monitor.stays_off, monitor.stays_on).hash(&mut hasher);
            monitor.was_refused.get().hash(&mut hasher);
            let id = monitor.head.id;
            self.connected
                .iter()
                .any(|head| head.id == id)
                .hash(&mut hasher);
            for outputs in [&self.desired, &self.shown, &kept] {
                let output = outputs.get(id);
                let output =
                    output.map(|o| (o.enabled, o.is_laid_out(), o.power, o.mode.refresh_mhz));
                output.hash(&mut hasher);
            }
        }
        (self.lid.closed, self.light.closed, self.light.hid_panels).hash(&mut hasher);
        (self.wishes.kept_off(), &self.wakeable, &self.asleep).hash(&mut hasher);
        hasher.finish()
    }

    pub(crate) fn happens(&mut self, event: Event) {
        match event {
            Event::Lid { closed } => {
                self.lid.closed = closed;
                self.lid.open = !closed;
            }
            Event::Plug(nth) => self.monitors[nth].plugged = true,
            Event::Unplug(nth) => self.monitors[nth].plugged = false,
            Event::Named(nth, power) => {
                let monitor = self.monitors[nth].head.identity.clone();
                self.ask_power(vec![monitor], &explicit(power), false);
            }
            Event::All(power) => {
                let outputs = self.outputs().into_iter().map(|head| head.identity);
                self.ask_power(outputs.collect(), &explicit(power), true);
            }
            Event::Idle => {
                let outputs = self.outputs();
                self.wakeable.extend(outputs.iter().map(|head| head.id));
                let outputs = outputs.into_iter().map(|head| head.identity);
                self.state_asks(outputs.collect(), &[PowerAsk::IdleOff]);
            }
            Event::Input => {
                self.sleep_ends();
                self.wake();
            }
            Event::Sleep => {
                let is_on = |head: &Head| {
                    let shown = self.shown.get(head.id);
                    shown.is_some_and(|output| output.power == Power::On)
                };
                let on: Vec<Head> = self.outputs().into_iter().filter(is_on).collect();
                self.asleep.extend(on.iter().map(|head| head.id));
                let on = on.into_iter().map(|head| head.identity);
                self.state_asks(on.collect(), &[PowerAsk::SleepOff]);
            }
            Event::Woken => self.sleep_ends(),
            Event::RoundTrip => {
                // `TtyApp::reapply_desired`.
                if self.shown != self.desired {
                    let _ = self.configure(&self.desired.clone());
                }
                self.light.look_again();
                self.sleep_ends();
            }
            Event::StaysOff(nth, stays_off) => self.monitors[nth].stays_off = stays_off,
            Event::StaysOn(nth, stays_on) => self.monitors[nth].stays_on = stays_on,
        }
        self.settle();
        for (nth, monitor) in self.monitors.iter().enumerate() {
            // A modeset may light it too.
            if self.is_driven(nth) && !self.is_powered_off(nth) {
                monitor.was_refused.set(false);
            }
        }
    }

    /// Those with an output.
    fn outputs(&self) -> Vec<Head> {
        let heads = self.connected.iter();
        let laid_out = |head: &&Head| {
            let shown = self.shown.get(head.id);
            shown.is_some_and(DesiredOutput::is_laid_out)
        };
        heads.filter(laid_out).cloned().collect()
    }

    fn wake(&mut self) {
        let woken = std::mem::take(&mut self.wakeable);
        if woken.is_empty() {
            return;
        }
        let asked = self
            .connected
            .iter()
            .filter(|head| woken.contains(&head.id));
        let asked = asked.map(|head| head.identity.clone()).collect();
        self.state_asks(asked, &[PowerAsk::Wake]);
    }

    fn sleep_ends(&mut self) {
        if std::mem::take(&mut self.asleep).is_empty() {
            return;
        }
        self.state_asks(Vec::new(), &[PowerAsk::Resume]);
    }

    /// `TtyApp::carry_out_power`: the state asks, and asks on again later what was refused.
    fn state_asks(&mut self, asked: Vec<HeadIdentity>, asks: &[PowerAsk]) {
        let way_back = asks.iter().find(|ask| ask.is_way_back());
        let waiting = way_back
            .into_iter()
            .flat_map(|ask| self.wishes.waiting_for(*ask));
        let mut monitors: BTreeSet<_> = waiting.cloned().collect();
        monitors.extend(asked);
        let mut off = self.ask_power(monitors.into_iter().collect(), asks, true);
        off.retain(|&head| !self.is_on(head));
        if asks.contains(&PowerAsk::Resume) {
            self.asleep.extend(&off);
        }
        self.wakeable.extend(off);
    }

    fn is_on(&self, head: HeadId) -> bool {
        let shown = self.shown.get(head);
        shown.is_some_and(|output| output.is_laid_out() && output.power == Power::On)
    }

    /// `TtyApp::power_monitors`: `asks` of each of `monitors`. The heads whose power is refused.
    fn ask_power(
        &mut self,
        monitors: Vec<HeadIdentity>,
        asks: &[PowerAsk],
        may_be_of_all: bool,
    ) -> Vec<HeadId> {
        let asks: Vec<_> = (monitors.into_iter())
            .flat_map(|monitor| asks.iter().map(move |&ask| (monitor.clone(), ask)))
            .collect();
        if asks.is_empty() {
            return Vec::new();
        }
        if asks.iter().any(|(_, ask)| ask.is_way_back()) {
            self.light.look_again();
        }
        let heads = &self.connected;
        let wishes = (self.wishes).asked(&asks, heads, &self.shown, may_be_of_all);
        let desired = wishes.desired(heads);
        let desired = wishes.wanted_powered(&self.wishes, heads, desired, &self.desired);
        let desired = desired.power_alone(&self.desired);
        let kept_off = refused_kept_off(heads, &desired, &self.desired, &self.shown, &[]);
        let Ok(refused) = self.configure(&kept_off.power_alone(&self.shown)) else {
            let asked = |head: &&Head| asks.iter().any(|(monitor, _)| *monitor == head.identity);
            return (self.connected.iter().filter(asked))
                .map(|head| head.id)
                .collect();
        };
        let before = std::mem::replace(&mut self.wishes, wishes);
        self.desired = desired;
        self.power_refused(&refused, Some((&before, &asks)));
        refused
    }

    /// The power of `refused` is no longer wanted (`TtyApp::unwish_refused_asks`).
    fn power_refused(
        &mut self,
        refused: &[HeadId],
        asked: Option<(&OutputWishes, &[(HeadIdentity, PowerAsk)])>,
    ) {
        for &id in refused {
            let Some(head) = self.connected.iter().find(|head| head.id == id) else {
                continue;
            };
            let last_on = asked.and_then(|(before, asks)| {
                let mut asks = asks.iter().rev();
                asks.find(|(monitor, ask)| *monitor == head.identity && ask.power() == Power::On)
                    .map(|&(_, ask)| (ask, before))
            });
            let shown = self.shown.get(id).map_or(Power::Off, |output| output.power);
            self.wishes = self.wishes.kept_power(&head.identity, shown, last_on);
        }
        if !refused.is_empty() {
            self.desired = self.wishes.desired(&self.connected);
        }
    }

    /// Shows `target`, and returns the heads whose power is refused; none is changed if one is
    /// refused its mode.
    fn configure(&mut self, target: &DesiredOutputs) -> Result<Vec<HeadId>, HeadId> {
        let rules = Rules {
            hdr_max_refresh_mhz: u32::MAX,
        };
        let mut kms = FakeKms(&self.monitors);
        match configure(&self.shown, target, &rules, &mut kms) {
            Ok(configured) => {
                self.shown = configured.shown;
                let powers = |step: &Step| matches!(step, Step::Power(_));
                let refused = configured.refused.iter().filter(|r| powers(&r.step));
                Ok(refused.map(|refused| refused.head).collect())
            }
            Err(ConfigureOutputsError::Modes(ControlError::Configure(
                ConfigureError::Refused { head, .. },
            ))) => Err(head),
            Err(e) => panic!("{e}"),
        }
    }

    /// `TtyApp::want_connected_heads`.
    fn want_connected(&mut self) {
        self.desired = self.wishes.desired(&self.connected);
        self.configure_wanted();
    }

    /// `TtyApp::configure_wanted`: all that KMS takes, then one it refused as far as it goes.
    fn configure_wanted(&mut self) {
        let refused = self.configure_what_lights(self.desired.clone());
        for (id, output) in refused
            .into_iter()
            .filter(|(_, output)| output.is_laid_out())
        {
            if self.wishes.sight(&self.connected, &self.shown) != Sight::Dark {
                return;
            }
            let heads = self.connected.iter();
            let head = heads.clone().find(|head| head.id == id).cloned();
            let head = head.expect("it is connected");
            let preferred = head.modes[0];
            let unlit = (self.wishes).unlit(&self.connected, &self.desired, &self.shown);
            if output.mode == preferred
                || !(self.wishes).may_be_lit_otherwise(&self.connected, unlit, &head.identity)
            {
                continue;
            }
            let color = DesiredColor::Sdr;
            let wishes = self.wishes.kept_lit(&head.identity, preferred, color);
            let desired = wishes.desired(&self.connected);
            let mut target = desired.clone();
            for other in heads.map(|head| head.id).filter(|other| *other != id) {
                if let Some(&output) = desired.get(other)
                    && self.shown.enabled(other).is_none()
                {
                    target.set(other, off(output));
                }
            }
            let wishes = std::mem::replace(&mut self.wishes, wishes);
            let desired = std::mem::replace(&mut self.desired, desired);
            self.configure_what_lights(target);
            if self.shown.enabled(id).is_none() {
                self.wishes = wishes;
                self.desired = desired;
            }
        }
    }

    /// `TtyApp::configure_what_lights`: returns the heads that are refused.
    fn configure_what_lights(
        &mut self,
        mut target: DesiredOutputs,
    ) -> Vec<(HeadId, DesiredOutput)> {
        let mut left_off = Vec::new();
        loop {
            match self.configure(&target) {
                Ok(refused) => {
                    self.power_refused(&refused, None);
                    return left_off;
                }
                Err(head) => {
                    let output = *target.get(head).expect("it was asked");
                    target.set(head, off(output));
                    left_off.push((head, output));
                }
            }
        }
    }

    /// The app takes in what is plugged in, and has one light.
    fn settle(&mut self) {
        for _ in 0..=3 * self.monitors.len() {
            let mut light = std::mem::take(&mut self.light);
            let is_user_there = light.follow(self, self.lid);
            self.light = light;
            if is_user_there {
                self.sleep_ends();
                self.wake();
            } else if !self.take_in_monitors() {
                return;
            }
        }
        panic!("the desk does not settle: {self:?}");
    }

    /// Whether a monitor came or went for the app. One that went while it is off goes only once
    /// it is on again (`output::hotplug`).
    fn take_in_monitors(&mut self) -> bool {
        let stays = |monitor: &&Monitor| {
            let id = monitor.head.id;
            let known = self.connected.iter().any(|head| head.id == id);
            monitor.plugged || (known && self.is_off(id))
        };
        let connected: Vec<Head> = (self.monitors.iter().filter(stays))
            .map(|monitor| monitor.head.clone())
            .collect();
        if connected == self.connected {
            return false;
        }
        for head in &self.connected {
            if !connected.contains(head) {
                self.shown.remove(head.id);
                self.desired.remove(head.id);
            }
        }
        self.connected = connected;
        self.wishes = self.wishes.followed(&self.connected);
        self.want_connected();
        self.light.look_again();
        true
    }
}

fn explicit(power: Power) -> Vec<PowerAsk> {
    match power {
        Power::On => vec![PowerAsk::Resume, PowerAsk::ExplicitOn],
        Power::Off => vec![PowerAsk::ExternalOff],
    }
}

fn off(output: DesiredOutput) -> DesiredOutput {
    DesiredOutput {
        enabled: false,
        ..output
    }
}

impl Desk for FakeDesk {
    fn heads(&self) -> &[Head] {
        &self.connected
    }

    fn wishes(&self) -> &OutputWishes {
        &self.wishes
    }

    fn wishes_mut(&mut self) -> &mut OutputWishes {
        &mut self.wishes
    }

    fn follow_put_off(&mut self) -> bool {
        self.wishes.follow_put_off(&self.connected, &self.shown)
    }

    fn desired(&self) -> &DesiredOutputs {
        &self.desired
    }

    fn shown(&self) -> &DesiredOutputs {
        &self.shown
    }

    fn configure_what_is_wanted_now(&mut self, they_may_be_on: bool) -> bool {
        let unlit = (self.wishes).unlit(&self.connected, &self.desired, &self.shown);
        let changed = self.wishes.cannot_light(unlit);
        let wanted = self.wishes.desired(&self.connected);
        if panels_are_to_change(&self.connected, &wanted, &self.desired, &self.shown) {
            self.want_connected();
            return true;
        }
        if (changed || they_may_be_on) && wanted != self.desired {
            self.want_connected();
        }
        changed
    }

    fn light_refused(&mut self) {
        self.configure_wanted();
    }

    fn let_on(&mut self, monitor: &HeadIdentity) {
        self.state_asks(vec![monitor.clone()], &[PowerAsk::AlwaysLit]);
    }
}

/// Drives the monitors as each takes it.
struct FakeKms<'a>(&'a [Monitor]);

impl BackendControl for FakeKms<'_> {
    fn switch_vt(&mut self, _: u32) -> Result<(), ControlError> {
        Err(ControlError::Unsupported)
    }

    fn configure_outputs(&mut self, _: ConfigureMode, kms: &[KmsStep]) -> Result<(), ControlError> {
        for step in kms {
            if let KmsStep::Enable { head, mode } = *step
                && !(self.0.iter()).any(|m| m.head.id == head && m.drives(mode))
            {
                let reason = "it cannot".into();
                return Err(ConfigureError::Refused { head, reason }.into());
            }
        }
        Ok(())
    }

    fn set_power(&mut self, head: HeadId, power: Power) -> Result<(), ControlError> {
        let monitor = self.0.iter().find(|monitor| monitor.head.id == head);
        let is_refused = monitor.is_some_and(|monitor| match power {
            Power::On => {
                monitor.was_refused.set(monitor.stays_off);
                monitor.stays_off
            }
            Power::Off => monitor.stays_on,
        });
        if is_refused {
            return Err(ControlError::Refused("it stays as it is".into()));
        }
        Ok(())
    }

    fn set_color(&mut self, _: HeadId, _: DesiredColor) -> Result<(), ControlError> {
        Ok(())
    }

    fn request_exit(&mut self) {}
}

/// Two modes of a monitor, the preferred one first.
pub(crate) fn modes(width: i32, height: i32) -> [Mode; 2] {
    [60_000, 120_000].map(|refresh_mhz| Mode {
        size: Size::<i32, Framebuffer>::new(width, height).expect("a size"),
        refresh_mhz,
    })
}
