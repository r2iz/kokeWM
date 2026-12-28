// SPDX-License-Identifier: GPL-3.0-or-later
//! The rule that one head shows the desktop (`app::always_lit`), on the real loop: it lights what
//! the desk without a device does, on which every order of what may happen is tried.

use super::*;
use crate::app::always_lit::desk::{Event, FakeDesk, Monitor, Takes, modes};
use crate::app::always_lit::walk::{Happens, Random};
use crate::output::configure::Power;

/// The heads by their places at the desk.
const HEADS: [HeadId; 3] = [PANEL, MONITOR, OTHER];

/// What KMS drives each of [`HEADS`] in, and which are enabled, the last one unplugged at first;
/// and which one mirrors which, if one does.
type Setup = ([(Takes, bool); 3], Option<[usize; 2]>);

const ANY: (Takes, bool) = (Takes::Any, true);
const PREFERRED: (Takes, bool) = (Takes::Preferred, true);
const NOTHING: (Takes, bool) = (Takes::Nothing, true);
const DISABLED: (Takes, bool) = (Takes::Any, false);

const SETUPS: [Setup; 9] = [
    ([ANY, ANY, ANY], None),
    ([ANY, ANY, NOTHING], None),
    ([ANY, PREFERRED, DISABLED], None),
    ([PREFERRED, NOTHING, ANY], None),
    ([NOTHING, ANY, PREFERRED], None),
    ([DISABLED, ANY, ANY], None),
    ([ANY, ANY, PREFERRED], Some([1, 0])),
    ([PREFERRED, NOTHING, ANY], Some([2, 1])),
    ([ANY, ANY, ANY], Some([0, 1])),
];

/// How much happens at each.
const STEPS: usize = 40;

/// `connector` with a second mode, [`fast`] for its size, that `outputs.toml` wants it in.
fn with_fast(mut connector: ConnectorFacts) -> ConnectorFacts {
    let preferred = connector.modes[0];
    let fast = mode_facts(preferred.width, preferred.height, 120_000, false);
    connector.modes.push(fast);
    connector
}

impl Session {
    /// A laptop on whose lid the panel depends, with the monitors of `setup`.
    fn start_at_desk(dir: &tempfile::TempDir, (kinds, mirror): &Setup) -> Self {
        let sizes = [
            ("eDP-1", "320x240"),
            ("DP-2", "600x360"),
            ("HDMI-A-2", "320x240"),
        ];
        let profile = |((connector, size), (_, enabled)): (_, &(Takes, bool))| {
            let mirrors = mirror.filter(|[mirror, _]| sizes[*mirror].0 == connector);
            let mirrors = mirrors.map(|[_, source]| format!("mirror = \"{}\"\n", sizes[source].0));
            let mirrors = mirrors.unwrap_or_default();
            format!(
                "[[output]]\nmatch = {{ connector = \"{connector}\" }}\nmode = \"{size}@120\"\n\
                 enabled = {enabled}\n{mirrors}"
            )
        };
        let profiles: String = sizes.into_iter().zip(kinds).map(profile).collect();
        std::fs::write(dir.path().join("outputs.toml"), profiles).expect("written");
        let monitors = [small(dp2_connector(), 600, 360), unplugged_other()].map(with_fast);
        let outputs = "panel_off_when_lid_closed = true";
        let refuse = |kms: &mut FakeKms| {
            for (head, (takes, _)) in HEADS.iter().zip(kinds) {
                let modes = kms.connector(head.0).expect("a connector").modes;
                for mode in modes {
                    let is_refused = match takes {
                        Takes::Any => false,
                        Takes::Preferred => !mode.preferred,
                        Takes::Nothing => true,
                    };
                    if is_refused {
                        kms.refuse_chains_in(head.0, mode);
                    }
                }
            }
        };
        Self::start_laptop_beside(dir, outputs, monitors.into(), None, &Rc::default(), refuse)
    }

    fn happens(&mut self, event: Event) {
        let power = |s: &mut Self, output, power| {
            // KMS may refuse it.
            let on = power == Power::On;
            let _ = answer(&mut s.app, Request::OutputPower { output, on });
        };
        match event {
            Event::Lid { closed } => self.turn_lid(closed),
            Event::Plug(nth) | Event::Unplug(nth) => {
                let is_plugged = event == Event::Plug(nth);
                self.app.kms.set_connected(HEADS[nth].0, is_plugged);
                self.udev.connectors_changed();
            }
            Event::Named(nth, to) => {
                let name = self.app.name_of(HEADS[nth]);
                power(self, OutputSelector::Named(name), to);
            }
            Event::All(to) => power(self, OutputSelector::All, to),
            Event::Idle => self.app.runtime.state_mut().dpms_idle(),
            Event::Input => self.app.runtime.state_mut().user_activity(),
            Event::Sleep => self.every_head_to_sleep(),
            Event::Woken => self.app.runtime.state_mut().resumed_from_sleep(),
            Event::RoundTrip => {
                self.pause();
                self.iterate(None);
                self.activate();
            }
            Event::StaysOff(..) | Event::StaysOn(..) => unreachable!("not asked for"),
        }
    }
}

/// The heads that are on in `s` and those at `desk`, once both did `what`.
fn both_on(s: &mut Session, desk: &FakeDesk, what: &str) -> [Vec<HeadId>; 2] {
    s.until_app(&format!("{what}: the monitors are taken in"), |s| {
        let is_known = |nth: usize| s.app.identity_of(HEADS[nth]).is_some();
        (0..HEADS.len()).all(|nth| is_known(nth) == desk.knows(nth))
    });
    s.until_no_flip_pending("what happened is shown");
    for _ in 0..3 {
        s.iterate(None);
    }
    let is_on = |nth: &usize| desk.is_driven(*nth) && !desk.is_powered_off(*nth);
    let on = (0..HEADS.len()).filter(is_on).map(|nth| HEADS[nth]);
    let mut on: Vec<_> = on.collect();
    on.sort();
    [s.heads_on(), on]
}

#[test]
fn a_long_walk_goes_as_on_the_desk_without_a_device() {
    let _slot = GpuSlot::acquire();
    let happens = Happens {
        idles: true,
        sleeps: true,
        may_stay_off: &[],
        may_stay_on: &[],
    };
    let mut random = Random::new();
    let mut wrong = Vec::new();
    for setup in SETUPS {
        let monitors = [
            ("eDP-1", 320, 240),
            ("DP-2", 600, 360),
            ("HDMI-A-2", 320, 240),
        ];
        let (kinds, mirror) = setup;
        let monitors = monitors.into_iter().zip(HEADS).zip(kinds);
        let monitors = monitors.map(|(((connector, w, h), id), (takes, enabled))| Monitor {
            enabled,
            plugged: id != OTHER,
            ..Monitor::on(connector, id, modes(w, h), takes)
        });
        let mut monitors: Vec<_> = monitors.collect();
        if let Some([mirror, source]) = mirror {
            monitors[mirror].mirrors = Some(source);
        }
        let mut desk = FakeDesk::new(monitors, true);
        let dir = tempfile::tempdir().expect("a directory");
        let mut s = Session::start_at_desk(&dir, &setup);
        let mut path = Vec::new();
        'walk: for _ in 0..STEPS {
            let event = random.one_of(&happens.next(&desk));
            // Right after a sleep is announced, the user is not there for the app
            // (`sleep::INPUT_HOLD`); the desk has no clock.
            let is_input = matches!(event, Event::Input | Event::Lid { closed: false });
            let wakes = is_input && path.contains(&Event::Sleep);
            for event in wakes.then_some(Event::Woken).into_iter().chain([event]) {
                path.push(event);
                desk.happens(event);
                s.happens(event);
                let [is, was_to_be] = both_on(&mut s, &desk, &format!("{setup:?} {path:?}"));
                if is != was_to_be {
                    wrong.push(format!("{setup:?} {path:?}: {is:?}, not {was_to_be:?}"));
                    break 'walk;
                }
            }
        }
        s.end();
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
