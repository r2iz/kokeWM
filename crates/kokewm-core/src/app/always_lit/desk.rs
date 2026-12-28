// SPDX-License-Identifier: GPL-3.0-or-later
//! A desk without a device, for the tests: monitors that are plugged in and out, and a KMS that
//! takes them or refuses them. What is wanted of them, how it is configured, and the rule itself
//! are the app's own code; between them it does what `app::tty` does with the real heads
//! (`a_long_walk_goes_as_on_the_desk_without_a_device` holds the two to each other).

use std::cell::Cell;
use std::collections::BTreeSet;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::time::Duration;

use koke_geom::{Framebuffer, Size};
use koke_time::MonoTime;

use super::{Desk, Lid, LidAndLight, Retry};
use crate::app::control::{BackendControl, ConfigureMode, ControlError};
use crate::app::output_config::{ConfigureOutputsError, Step, configure};
use crate::app::power::{PowerAsk, Resting};
use crate::app::profiles::{KeptOff, ModeSpec, OutputSettings, OutputWishes, Resort, Sight};
use crate::app::tty::{all_outputs, refused_but_needed, refused_kept_off};
use crate::output::configure::{
    ConfigureError, DesiredColor, DesiredOutput, DesiredOutputs, Head, HeadId, HeadIdentity,
    KmsStep, Mode, Power, Rules, Shows,
};

/// What KMS drives a monitor in. The mode wanted of it is its fast one.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Takes {
    Any,
    /// Its preferred mode only.
    Preferred,
    /// Neither that nor the fast one, but another it offers.
    Slow,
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
    pub(crate) fn on(connector: &str, id: HeadId, modes: [Mode; 3], takes: Takes) -> Self {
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
            _ if !self.plugged => false,
            Takes::Any => true,
            Takes::Preferred => mode == self.head.modes[0],
            Takes::Slow => mode == self.head.modes[2],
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
    /// An output-power client asks the monitor's output off or on.
    Client(usize, Power),
    /// The DPMS timeout.
    Idle,
    Input,
    Sleep,
    Woken,
    /// To another VT and back.
    RoundTrip,
    /// Time passes: longer than the refused heads are left alone.
    Later,
    /// The configuration is read again: the monitor is enabled from now on, or not.
    Enable(usize, bool),
    /// So is whether the lid turns the panel off.
    Covers(bool),
    /// The switch of the lid goes: it is not known any more where the lid is.
    NoLid,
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
    retry: Retry,
    lid: Lid,
    resting: Resting,
    now: MonoTime,
    /// How many monitors KMS drives at once.
    crtcs: usize,
    /// The monitors found gone by the last event, without having been lit.
    lost: BTreeSet<HeadId>,
}

impl FakeDesk {
    /// The app starts with `monitors`, of which KMS drives as many at once as it has `crtcs`; its
    /// panel goes off with the lid if that `covers`.
    pub(crate) fn new(monitors: Vec<Monitor>, crtcs: usize, covers: bool) -> Self {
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
            retry: Retry::default(),
            lid: Lid {
                closed: false,
                open: true,
                covers,
            },
            resting: Resting::default(),
            now: MonoTime::from_since_origin(Duration::from_secs(1_000)),
            crtcs,
            lost: BTreeSet::new(),
        };
        desk.want_connected();
        desk.settle();
        desk
    }

    /// Whether the monitor shows the desktop.
    pub(crate) fn is_lit(&self, nth: usize) -> bool {
        self.knows(nth) && self.is_on(self.monitors[nth].head.id)
    }

    /// Whether the monitor is on, whatever it shows.
    pub(crate) fn is_alight(&self, nth: usize) -> bool {
        self.is_driven(nth) && !self.is_powered_off(nth)
    }

    /// The monitor that is lit alone, if that is the last resort.
    pub(crate) fn last_resort(&self) -> Option<Resort> {
        self.wishes.clone().forget_resort()
    }

    /// Whether the session is idle, and asleep.
    pub(crate) fn resting(&self) -> Resting {
        self.resting
    }

    /// Whether the lid has a panel off that is on otherwise.
    pub(crate) fn hides_a_panel(&self) -> bool {
        !self.wishes.covered(&self.connected).is_empty()
    }

    /// Whether the app wants the monitor driven, but for a last resort.
    pub(crate) fn is_wanted(&self, nth: usize) -> bool {
        let id = self.monitors[nth].head.id;
        self.knows(nth) && self.wanted_of_all().enabled(id).is_some()
    }

    /// What is wanted but for a last resort.
    fn wanted_of_all(&self) -> DesiredOutputs {
        self.wishes.without_resort().desired(&self.connected)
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

    /// Whether an output-power client may ask something of the monitor: it has an output.
    pub(crate) fn has_an_output(&self, nth: usize) -> bool {
        let id = self.monitors[nth].head.id;
        self.outputs().iter().any(|head| head.id == id)
    }

    /// Whether the heads KMS refused are asked again before long, whatever happens.
    pub(crate) fn will_ask_again(&self) -> bool {
        self.retry.deadline().is_some()
    }

    /// Whether what the app has the heads do is what the wishes ask by now.
    pub(crate) fn wants_what_is_wished(&self) -> bool {
        let wished = self.wishes.desired(&self.connected);
        let mut heads = self.connected.iter().map(|head| head.id);
        heads.all(|head| wished.enabled(head) == self.desired.enabled(head))
    }

    /// Whether the app took the monitor in.
    pub(crate) fn knows(&self, nth: usize) -> bool {
        let id = self.monitors[nth].head.id;
        self.connected.iter().any(|head| head.id == id)
    }

    /// Whether the last event had the monitor found gone, without it having been lit.
    pub(crate) fn is_lost(&self, nth: usize) -> bool {
        self.lost.contains(&self.monitors[nth].head.id)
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
        (self.lid.closed, self.lid.open, self.lid.covers).hash(&mut hasher);
        self.light.closed.hash(&mut hasher);
        (self.wishes.kept_off(), self.resting).hash(&mut hasher);
        let was_refused = self.retry.refused_at.is_some();
        (was_refused, self.retry.may_ask(self.now)).hash(&mut hasher);
        (self.retry.is_owed, &self.retry.tried).hash(&mut hasher);
        hasher.finish()
    }

    pub(crate) fn happens(&mut self, event: Event) {
        self.lost.clear();
        match event {
            Event::Lid { closed } => {
                self.lid.closed = closed;
                self.lid.open = !closed;
            }
            Event::Plug(nth) => self.monitors[nth].plugged = true,
            Event::Unplug(nth) => self.monitors[nth].plugged = false,
            Event::NoLid => (self.lid.closed, self.lid.open) = (false, false),
            Event::Covers(covers) => self.lid.covers = covers,
            Event::Named(nth, power) => {
                let monitor = self.monitors[nth].head.identity.clone();
                self.power_outputs(vec![monitor], power, false);
            }
            Event::All(power) => {
                let wanted = self.wanted_of_all();
                let all = [&self.shown, &wanted];
                let all = all_outputs(&self.connected, all, power);
                self.power_outputs(all, power, true);
            }
            Event::Client(nth, power) => {
                if power == Power::On {
                    self.resting.asleep = false;
                }
                let monitor = self.monitors[nth].head.identity.clone();
                self.session_asks(
                    vec![(monitor, PowerAsk::explicit(power))],
                    power == Power::On,
                );
            }
            Event::Idle => {
                self.resting.idle = true;
                self.session_asks(self.outputs_asked(PowerAsk::IdleOff), false);
            }
            Event::Input => {
                self.resting = Resting::default();
                self.session_asks(Vec::new(), true);
            }
            Event::Sleep => {
                self.resting.asleep = true;
                let mut asks = self.outputs_asked(PowerAsk::SleepOff);
                asks.retain(|(monitor, _)| {
                    let mut heads = self.connected.iter();
                    heads.any(|head| head.identity == *monitor && self.is_on(head.id))
                });
                self.session_asks(asks, false);
            }
            Event::Woken => {
                self.resting.asleep = false;
                self.session_asks(Vec::new(), true);
            }
            Event::RoundTrip => {
                // `TtyApp::resumed`.
                self.retry.anew();
                if self.shown != self.desired {
                    let _ = self.configure(&self.desired.clone());
                }
                self.resting.asleep = false;
                self.session_asks(Vec::new(), true);
            }
            Event::Later => self.retry.wait(),
            Event::Enable(nth, enabled) => {
                let settings = OutputSettings {
                    enabled: Some(enabled),
                    ..OutputSettings::default()
                };
                let monitor = &self.monitors[nth].head.identity;
                if self.want_changed(self.wishes.changed(monitor, settings)) {
                    self.monitors[nth].enabled = enabled;
                }
            }
            Event::StaysOff(nth, stays_off) => self.monitors[nth].stays_off = stays_off,
            Event::StaysOn(nth, stays_on) => self.monitors[nth].stays_on = stays_on,
        }
        self.settle();
        for (nth, monitor) in self.monitors.iter().enumerate() {
            // A modeset may light it too, and one that comes back is another one.
            if self.is_driven(nth) && !self.is_powered_off(nth) || !self.knows(nth) {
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

    /// `ask` of each of them.
    fn outputs_asked(&self, ask: PowerAsk) -> Vec<(HeadIdentity, PowerAsk)> {
        let outputs = self.outputs().into_iter();
        outputs.map(|head| (head.identity, ask)).collect()
    }

    fn is_on(&self, head: HeadId) -> bool {
        let shown = self.shown.get(head);
        shown.is_some_and(|output| output.is_laid_out() && output.power == Power::On)
    }

    /// `TtyApp::power_outputs`.
    fn power_outputs(&mut self, monitors: Vec<HeadIdentity>, power: Power, are_all: bool) {
        let asks = match power {
            Power::On => {
                self.retry.anew();
                if monitors.is_empty() {
                    self.wishes.forget_put_off();
                }
                vec![PowerAsk::Resume, PowerAsk::ExplicitOn]
            }
            Power::Off => vec![PowerAsk::ExternalOff],
        };
        let asks = (monitors.iter()).flat_map(|m| asks.iter().map(|&ask| (m.clone(), ask)));
        self.ask_power(&asks.collect::<Vec<_>>(), are_all);
    }

    /// `TtyApp::carry_out_power`: the state asks, and says whether the user `is_there`.
    fn session_asks(&mut self, asked: Vec<(HeadIdentity, PowerAsk)>, is_there: bool) {
        let resting = self.resting;
        let changed = (self.wishes).follow_rest(resting, &self.connected, &self.shown);
        let ended = changed.unwrap_or_default();
        if is_there {
            self.retry.called();
        }
        if ended.contains(&PowerAsk::Resume)
            || asked.iter().any(|(_, ask)| *ask == PowerAsk::ExplicitOn)
        {
            self.retry.anew();
        }
        let asks = self.wishes.asks_of_the_session(asked, &ended);
        self.desired = self.wishes.desired(&self.connected);
        self.ask_power(&asks, true);
    }

    /// `TtyApp::power_monitors`.
    fn ask_power(&mut self, asks: &[(HeadIdentity, PowerAsk)], may_be_of_all: bool) {
        if asks.is_empty() {
            return;
        }
        let heads = &self.connected;
        let wishes = (self.wishes).asked(asks, heads, &self.shown, may_be_of_all);
        let desired = wishes.desired(heads);
        let desired = wishes.wanted_powered(&self.wishes, heads, desired, &self.desired);
        let desired = desired.power_alone(&self.desired);
        let kept_off = refused_kept_off(heads, &desired, &self.desired, &self.shown, &[]);
        let refused = self.configure(&kept_off.power_alone(&self.shown));
        let refused = refused.expect("a power takes no modeset");
        let before = std::mem::replace(&mut self.wishes, wishes);
        self.desired = desired;
        self.power_refused(&refused, Some((&before, asks)));
    }

    /// The power of `refused` is no longer wanted (`TtyApp::unwish_refused_asks`).
    fn power_refused(
        &mut self,
        refused: &[HeadId],
        asked: Option<(&OutputWishes, &[(HeadIdentity, PowerAsk)])>,
    ) {
        let wished = self.wishes.clone();
        for &id in refused {
            let head = self.connected.iter().find(|head| head.id == id);
            if let (Some(head), Some(shown)) = (head, self.shown.get(id)) {
                self.wishes = (self.wishes).power_refused(&head.identity, shown, asked);
            }
        }
        if !refused.is_empty() {
            self.retry.refused(self.now);
            let wanted = self.wishes.desired(&self.connected);
            let before = asked.map_or(&wished, |(before, _)| before);
            let heads = &self.connected;
            self.desired = (self.wishes).wanted_powered(before, heads, wanted, &self.desired);
        }
    }

    /// `TtyApp::want_changed`, but for the TEST of what the lid covers. Whether KMS takes it.
    fn want_changed(&mut self, wishes: OutputWishes) -> bool {
        let desired = wishes.desired(&self.connected);
        let retried = refused_but_needed(&self.connected, &desired, &self.desired, &self.shown);
        let before = self.desired.clone();
        let is_taken = self.want(wishes, &retried).is_ok();
        if is_taken && self.desired != before {
            self.retry.anew();
        }
        is_taken
    }

    /// `TtyApp::want`, those of `retried` tried again that KMS refused before.
    fn want(&mut self, wishes: OutputWishes, retried: &[HeadId]) -> Result<(), ConfigureError> {
        let heads = &self.connected;
        let desired = wishes.desired(heads);
        let target = refused_kept_off(heads, &desired, &self.desired, &self.shown, retried);
        let refused = self.configure(&target)?;
        self.wishes = wishes;
        self.desired = desired;
        self.power_refused(&refused, None);
        Ok(())
    }

    /// Shows `target`, and returns the heads whose power is refused; none is changed if one is
    /// refused its mode.
    fn configure(&mut self, target: &DesiredOutputs) -> Result<Vec<HeadId>, ConfigureError> {
        let rules = Rules {
            hdr_max_refresh_mhz: u32::MAX,
        };
        let driven = self.monitors.iter().map(|monitor| monitor.head.id);
        let mut kms = FakeKms {
            monitors: &self.monitors,
            driven: (driven.filter(|id| self.shown.enabled(*id).is_some())).collect(),
            crtcs: self.crtcs,
        };
        match configure(&self.shown, target, &rules, &mut kms) {
            Ok(configured) => {
                self.shown = configured.shown;
                let powers = |step: &Step| matches!(step, Step::Power(_));
                let refused = configured.refused.iter().filter(|r| powers(&r.step));
                Ok(refused.map(|refused| refused.head).collect())
            }
            Err(ConfigureOutputsError::Modes(ControlError::Configure(e))) => {
                self.is_rolled_back(target);
                Err(e)
            }
            Err(e) => panic!("{e}"),
        }
    }

    /// The configuration that `target` would take was refused. KMS drives no monitor again that went
    /// while it was off.
    fn is_rolled_back(&mut self, target: &DesiredOutputs) {
        for monitor in self.monitors.iter().filter(|monitor| !monitor.plugged) {
            let id = monitor.head.id;
            if let Some(&was) = self.shown.enabled(id)
                && !(target.enabled(id)).is_some_and(|output| output.is_driven_as(&was))
            {
                self.shown.set(id, off(was));
                self.lost.insert(id);
            }
        }
    }

    /// `TtyApp::configure_wanted`: all that KMS takes, then one it refused as far as it goes.
    fn configure_wanted(&mut self) {
        let refused = self.configure_what_lights(self.desired.clone());
        if !refused.is_empty() {
            self.retry.refused(self.now);
        }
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
                Err(e) => {
                    let (ConfigureError::Refused { head, .. } | ConfigureError::NoCrtc(head)) = e
                    else {
                        panic!("{e}");
                    };
                    let output = *target.get(head).expect("it was asked");
                    target.set(head, off(output));
                    if !matches!(e, ConfigureError::NoCrtc(_)) {
                        left_off.push((head, output));
                    }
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
                self.resting = Resting::default();
                self.session_asks(Vec::new(), true);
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
        self.retry.anew();
        self.connected = connected;
        self.wishes = self.wishes.followed(&self.connected);
        self.want_connected();
        true
    }
}

fn off(output: DesiredOutput) -> DesiredOutput {
    DesiredOutput {
        enabled: false,
        ..output
    }
}

impl Desk for FakeDesk {
    fn now(&self) -> MonoTime {
        self.now
    }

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

    fn retry(&mut self) -> &mut Retry {
        &mut self.retry
    }

    fn wanted_now(&mut self) -> DesiredOutputs {
        self.wishes.desired(&self.connected)
    }

    /// `TtyApp::want_connected_heads`.
    fn want_connected(&mut self) {
        self.desired = self.wishes.desired(&self.connected);
        self.configure_wanted();
    }

    fn want_what_else_is_lit(&mut self) {
        if self.want(self.wishes.clone(), &[]).is_err() {
            self.retry.refused(self.now);
            self.desired = self.wishes.desired(&self.connected);
        }
    }

    fn want_alone(&mut self, wishes: OutputWishes, lit: HeadId) {
        let was = self.shown.enabled(lit).copied();
        let is_lit = |monitor: &&Monitor| monitor.head.id == lit;
        let monitor = self.monitors.iter().find(is_lit).expect("it is there");
        let is_plugged = monitor.plugged;
        let was = was.filter(|_| self.wishes.is_refused(&monitor.head.identity));
        if was.is_some() {
            self.shown.disable(lit);
        }
        if self.want(wishes, &[lit]).is_err()
            && let Some(was) = was
        {
            if is_plugged {
                self.shown.set(lit, was);
            } else {
                self.lost.insert(lit);
            }
        }
    }

    fn ask_on(&mut self, asks: &[(HeadIdentity, PowerAsk)]) {
        self.ask_power(asks, true);
    }

    fn tries_by_itself(&self) -> bool {
        false
    }
}

/// Drives the monitors as each takes it, as many as it has CRTCs for.
struct FakeKms<'a> {
    monitors: &'a [Monitor],
    driven: BTreeSet<HeadId>,
    crtcs: usize,
}

impl BackendControl for FakeKms<'_> {
    fn switch_vt(&mut self, _: u32) -> Result<(), ControlError> {
        Err(ControlError::Unsupported)
    }

    fn configure_outputs(&mut self, _: ConfigureMode, kms: &[KmsStep]) -> Result<(), ControlError> {
        let mut driven = self.driven.clone();
        for step in kms {
            let (head, mode) = match *step {
                KmsStep::Enable { head, mode } => (head, mode),
                KmsStep::Disable(head) => {
                    driven.remove(&head);
                    continue;
                }
            };
            driven.insert(head);
            if driven.len() > self.crtcs {
                return Err(ConfigureError::NoCrtc(head).into());
            }
            if !(self.monitors.iter()).any(|m| m.head.id == head && m.drives(mode)) {
                let reason = "it cannot".into();
                return Err(ConfigureError::Refused { head, reason }.into());
            }
        }
        Ok(())
    }

    fn set_power(&mut self, head: HeadId, power: Power) -> Result<(), ControlError> {
        let monitor = self.monitors.iter().find(|monitor| monitor.head.id == head);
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

/// The modes of a monitor: the preferred one, the fast one and a slow one.
pub(crate) fn modes(width: i32, height: i32) -> [Mode; 3] {
    [60_000, 120_000, 50_000].map(|refresh_mhz| Mode {
        size: Size::<i32, Framebuffer>::new(width, height).expect("a size"),
        refresh_mhz,
    })
}
