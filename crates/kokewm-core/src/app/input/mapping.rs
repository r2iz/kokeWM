// SPDX-License-Identifier: GPL-3.0-or-later
//! What a device that points at places spans on the desktop (ADR-043, ADR-049): every
//! output, one output, or the picture of one on a mirror; and why.

use koke_geom::{GlobalLogical, OutputFrame, Point, Rect, Transform};

use super::State;
use crate::app::outputs::{MirrorView, OutputEntry};
use crate::elements::mirrored::letterbox;
use crate::input::constraint::onto_desktop;
use crate::input::own_screen::{Evidence, Monitor, Unsure, likely_screen, may_be_on, own_screen};
use crate::input::tablet::mapping::{Fit, Space};
use crate::input::{DeviceInfo, OutputId};
use crate::output::configure::HeadIdentity;
use crate::wm::Desk;

/// The monitor that is a device's own picture, as the monitors come and go.
///
/// One that was found and is unplugged stays the device's: what it shows is on no other
/// monitor, however alike, unless something surer than what showed the first speaks for one.
/// So it is where more than one may have been from the start: that one of them went does not
/// tell that the device is on the one that is left. One that was found is a guess until a finger or
/// a pen worked the device there: another one that comes, and may be it as well, may have been
/// meant. Only a device that is plugged in again starts anew.
///
/// A monitor may tell what it is only after it was connected, or no more: as long as it stays so,
/// it is the same one.
pub(super) struct OwnScreen {
    /// Fingers touch it: a likely monitor will do.
    fingers: bool,
    known: Option<Known>,
    /// Those there were since the device came, while it was found on none.
    met: Vec<Met>,
    /// Those that were connected at the last look.
    last: Vec<HeadIdentity>,
    /// By its connector.
    now: Result<(String, Evidence), Unsure>,
    /// The log said that the configuration may name it.
    told: bool,
}

/// The last monitor it was found on.
struct Known {
    monitor: HeadIdentity,
    /// What showed that.
    by: Evidence,
    /// A finger or a pen came down on the device while it was on this one.
    worked: bool,
}

/// A monitor that is or was connected.
#[derive(Clone)]
struct Met {
    identity: HeadIdentity,
    size_mm: [f64; 2],
}

impl Met {
    fn monitor(&self) -> Monitor<'_> {
        Monitor {
            make: &self.identity.make,
            model: &self.identity.model,
            size_mm: self.size_mm,
            built_in: self.identity.is_built_in(),
        }
    }
}

impl OwnScreen {
    /// The one of tablet `device`.
    pub(super) fn of_tablet(state: &State, device: &DeviceInfo) -> Self {
        Self::found(state, device, false)
    }

    /// The one of touch screen `device`.
    pub(super) fn of_touch_screen(state: &State, device: &DeviceInfo) -> Self {
        Self::found(state, device, true)
    }

    fn found(state: &State, device: &DeviceInfo, fingers: bool) -> Self {
        let mut own = Self {
            fingers,
            known: None,
            met: Vec::new(),
            last: Vec::new(),
            now: Err(Unsure::NoneKnown),
            told: false,
        };
        own.look(state, device);
        own
    }

    /// Looks among the monitors connected now for the one of `device`: one that is off or
    /// shows another's image is its own too.
    pub(super) fn look(&mut self, state: &State, device: &DeviceInfo) {
        let heads = state.heads.connected().iter();
        let connected = heads.map(|head| Met {
            identity: head.identity.clone(),
            size_mm: [head.physical_mm.0, head.physical_mm.1].map(f64::from),
        });
        let connected: Vec<Met> = connected.collect();
        self.follow_the_told(&connected);
        let found = self.among(device, &connected);
        let is_there = |known: &Known| {
            connected
                .iter()
                .any(|met| is_product(&met.identity, &known.monitor))
        };
        self.known
            .take_if(|known| found.is_err() && !known.worked && is_there(known));
        self.now = if let Some(known) = &self.known {
            let is_surer = found.is_ok_and(|(_, evidence)| evidence > known.by);
            if is_there(known) || is_surer {
                found
            } else {
                Err(Unsure::Away)
            }
        } else {
            self.met = with_those_gone(&self.met, &connected);
            self.beside_those_gone(device, connected.len(), found)
        }
        .map(|(at, evidence)| {
            let identity = &connected[at].identity;
            let is_it = |known: &Known| is_product(&known.monitor, identity);
            self.known = Some(Known {
                monitor: identity.clone(),
                by: evidence,
                worked: (self.known.as_ref()).is_some_and(|known| known.worked && is_it(known)),
            });
            self.met.clear();
            (identity.connector.clone(), evidence)
        });
    }

    /// Each monitor of which nothing was known at the last look, or nothing is now, is the one that
    /// was on its connector then, and so is a laptop's panel at any time.
    fn follow_the_told(&mut self, connected: &[Met]) {
        for now in connected.iter().map(|met| &met.identity) {
            let is_it = |was: &HeadIdentity| {
                let stayed = self.last.contains(was) && !(is_told(was) && is_told(now));
                was.connector == now.connector && (stayed || now.is_built_in())
            };
            let met = self.met.iter_mut().map(|met| &mut met.identity);
            let known = self.known.iter_mut().map(|known| &mut known.monitor);
            for was in met.chain(known).filter(|was| is_it(was)) {
                was.clone_from(now);
            }
        }
        self.last = connected.iter().map(|met| met.identity.clone()).collect();
    }

    /// A finger or a pen came down on the device as it is on the monitor on `connector`, or on none:
    /// who touches it sees what that shows.
    pub(super) fn worked(&mut self, connector: Option<&str>) {
        let is_on = |(own, _): &(String, Evidence)| Some(own.as_str()) == connector;
        if self.now.as_ref().is_ok_and(is_on)
            && let Some(known) = &mut self.known
        {
            known.worked = true;
        }
    }

    /// Which of `monitors` is the one of `device`, if they are all there are.
    fn among(&self, device: &DeviceInfo, monitors: &[Met]) -> Result<(usize, Evidence), Unsure> {
        let monitors: Vec<_> = monitors.iter().map(Met::monitor).collect();
        match own_screen(device, &monitors) {
            Err(Unsure::NoneKnown) if self.fingers => {
                likely_screen(device, &monitors).ok_or(Unsure::NoneKnown)
            }
            found => found,
        }
    }

    /// `found` of the monitors met, of which the first `connected` still are: it stands if it does
    /// beside those that went as well.
    fn beside_those_gone(
        &self,
        device: &DeviceInfo,
        connected: usize,
        found: Result<(usize, Evidence), Unsure>,
    ) -> Result<(usize, Evidence), Unsure> {
        let mut gone = self.met[connected..].iter().map(Met::monitor);
        match found {
            Ok((at, _)) => match self.among(device, &self.met) {
                Ok((of_all, _)) if of_all == at => found,
                _ => Err(Unsure::SomeAway),
            },
            Err(Unsure::NoneKnown | Unsure::Several)
                if self.fingers && gone.any(|monitor| may_be_on(device, &monitor)) =>
            {
                Err(Unsure::SomeAway)
            }
            Err(_) => found,
        }
    }

    /// Says in the log, once, that the configuration may name the monitor of `device`, if that
    /// says no `output` and one that it may be on went.
    pub(super) fn tell_doubt(&mut self, device: &DeviceInfo, output: &str) {
        if output != "auto" || self.told || !matches!(self.now, Err(Unsure::SomeAway)) {
            return;
        }
        self.told = true;
        tracing::warn!(
            id = device.id.0,
            name = %device.name,
            "it is not sure which monitor the input device is on, as one that it may be on is no \
             longer connected: name its monitor with `output` in the configuration, or plug the \
             device in again"
        );
    }
}

/// The monitors that are `connected`, then those of `met` that are not.
fn with_those_gone(met: &[Met], connected: &[Met]) -> Vec<Met> {
    let mut there: Vec<&HeadIdentity> = connected.iter().map(|met| &met.identity).collect();
    // Of two alike, one may have gone.
    let is_gone = |met: &&Met| match there.iter().position(|id| is_product(id, &met.identity)) {
        Some(at) => {
            there.swap_remove(at);
            false
        }
        None => true,
    };
    let gone: Vec<Met> = met.iter().filter(is_gone).cloned().collect();
    connected.iter().cloned().chain(gone).collect()
}

/// Whether its EDID was read.
fn is_told(identity: &HeadIdentity) -> bool {
    !(identity.make.is_empty() && identity.model.is_empty() && identity.serial.is_empty())
}

/// Whether both are one monitor as far as their EDIDs tell: it may be plugged in elsewhere.
fn is_product(one: &HeadIdentity, other: &HeadIdentity) -> bool {
    (&one.make, &one.model, &one.serial) == (&other.make, &other.model, &other.serial)
}

/// What a device spans.
#[derive(Copy, Clone, Debug)]
pub(super) enum Span<'a> {
    /// Every monitor.
    Layout,
    Output(OutputId, &'a OutputEntry),
    /// The image of an output on a mirror.
    Mirror(&'a MirrorView, &'a OutputEntry),
}

/// Where a device's places are on the desktop, and on which output's glass.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Laid {
    pub(super) space: Space,
    /// The desk they are on.
    pub(super) desk: Desk,
    /// The connector of the output or the mirror; every output without one.
    pub(super) connector: Option<String>,
}

impl Laid {
    /// Where `at` of the device is on the desktop: nowhere once the output is gone that is its
    /// desk, whatever lies in its place.
    pub(super) fn place(&self, state: &State, at: [f64; 2]) -> Option<Point<f64, GlobalLogical>> {
        onto_desktop(self.space.place(at)?, &state.areas_of(self.desk))
    }
}

/// Why a device spans what it does.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Why {
    /// The configuration names it.
    Configured,
    /// The window with the focus is there, or else the pointer.
    Focused,
    /// The output that the configuration names is away.
    NotConnected,
    /// Its picture is on this monitor.
    Own(Evidence),
    /// Its picture is on a monitor that shows nothing.
    OwnIsOff,
    /// Which monitor its picture is on is not sure, or it is not connected.
    Unsure(Unsure),
    /// It has no picture under it.
    NoScreen,
    /// Fingers touch it, and the monitor under them shows nothing.
    Dark,
    /// Fingers touch it, and the monitor under them is not connected.
    Away,
    /// Fingers touch it, and the monitor under them may be one that is no longer connected.
    MayBeAway,
}

impl Why {
    /// As `kokectl input-devices` has it.
    pub(super) fn word(self) -> &'static str {
        match self {
            Self::Configured => "configured",
            Self::Focused => "focused",
            Self::NotConnected => "not-connected",
            Self::Own(Evidence::Model) => "own-model",
            Self::Own(Evidence::BuiltIn) => "own-built-in",
            Self::Own(Evidence::Maker) => "own-maker",
            Self::Own(Evidence::Panel) => "likely-built-in",
            Self::Own(Evidence::Only) => "only-output",
            Self::OwnIsOff | Self::Unsure(Unsure::Away) => "own-off",
            Self::Unsure(Unsure::NoneKnown) => "own-unknown",
            Self::Unsure(Unsure::Several | Unsure::SomeAway) => "own-ambiguous",
            Self::NoScreen => "no-screen",
            Self::Dark => "dark",
            Self::Away => "away",
            Self::MayBeAway => "may-be-away",
        }
    }
}

impl<'a> Span<'a> {
    /// What a device spans whose `output` the configuration says, and whose own monitor is
    /// `screen` if it has a picture under it.
    pub(super) fn of(state: &'a State, output: &str, screen: Option<&OwnScreen>) -> (Self, Why) {
        match output {
            "auto" => match screen.map(|screen| &screen.now) {
                None => (Self::Layout, Why::NoScreen),
                Some(Err(unsure)) => (Self::Layout, Why::Unsure(*unsure)),
                Some(Ok((connector, evidence))) => Self::on(state, connector)
                    .map_or((Self::Layout, Why::OwnIsOff), |span| {
                        (span, Why::Own(*evidence))
                    }),
            },
            "layout" => (Self::Layout, Why::Configured),
            "focused" => {
                let focused = (state.windows.focus())
                    .and_then(|window| state.window_output(window))
                    .or_else(|| state.pointer_output())
                    .and_then(|id| Some((id, state.outputs.get(id)?)))
                    .or_else(|| state.outputs.monitors().next());
                let span = focused.map_or(Self::Layout, |(id, entry)| Self::Output(id, entry));
                (span, Why::Focused)
            }
            name => Self::on(state, name).map_or((Self::Layout, Why::NotConnected), |span| {
                (span, Why::Configured)
            }),
        }
    }

    /// What a touch screen spans whose `output` the configuration says, and whose own monitor
    /// is `own`: none while what it is on is off or not connected, or may be, for what the
    /// fingers mean is on no other.
    pub(super) fn of_touch_screen(
        state: &'a State,
        output: &str,
        own: &OwnScreen,
    ) -> (Option<Self>, Why) {
        let (span, why) = Self::of(state, output, Some(own));
        let is_connected = || {
            let mut heads = state.heads.connected().iter();
            heads.any(|head| head.identity.connector == output)
        };
        match (why, &span) {
            (Why::NotConnected, _) if !is_connected() => (None, Why::Away),
            (Why::Unsure(Unsure::Away), _) => (None, Why::Away),
            (Why::Unsure(Unsure::SomeAway), _) => (None, Why::MayBeAway),
            (Why::NotConnected | Why::OwnIsOff, _) => (None, Why::Dark),
            (_, Self::Output(_, entry)) if !entry.lit => (None, Why::Dark),
            (_, Self::Mirror(mirror, source)) if mirror.pictured != Some(source.frame) => {
                (None, Why::Dark)
            }
            _ => (Some(span), why),
        }
    }

    /// The output or the mirror on `connector`.
    fn on(state: &'a State, connector: &str) -> Option<Self> {
        (state.outputs.iter())
            .find(|(_, entry)| entry.output.name() == connector)
            .map(|(id, entry)| Self::Output(id, entry))
            .or_else(|| {
                let (mirror, source) = state.outputs.mirrored_on(connector)?;
                Some(Self::Mirror(mirror, source))
            })
    }

    /// The connector of the one it is.
    pub(super) fn connector(&self) -> Option<&'a str> {
        match self {
            Self::Layout => None,
            Self::Output(_, entry) => Some(&entry.identity.connector),
            Self::Mirror(mirror, _) => Some(&mirror.connector),
        }
    }

    fn desk(&self, state: &State) -> Desk {
        match self {
            Self::Layout => Desk::Monitors,
            Self::Output(id, _) => state.outputs.desk_of(*id),
            Self::Mirror(mirror, _) => state.outputs.desk_of(mirror.source),
        }
    }

    /// Where the places of a device of `size_mm` are, laid as `fit` says; one that `shows` the
    /// picture turns with it. None without an output.
    pub(super) fn lay(
        self,
        state: &State,
        fit: Fit,
        size_mm: Option<[f64; 2]>,
        shows: bool,
    ) -> Option<Laid> {
        Some(Laid {
            space: self.space(state, fit, size_mm, shows)?,
            desk: self.desk(state),
            connector: self.connector().map(ToOwned::to_owned),
        })
    }

    fn space(
        self,
        state: &State,
        fit: Fit,
        size_mm: Option<[f64; 2]>,
        shows: bool,
    ) -> Option<Space> {
        let upright = |turn| if shows { turn } else { Transform::Normal };
        let one = |frame: &OutputFrame| {
            let target = frame.logical_rect().to_f64();
            Space::new(&fit, size_mm, upright(frame.transform()), target)
        };
        match self {
            Self::Output(_, entry) => Some(one(&entry.frame)),
            Self::Mirror(mirror, source) => {
                let target = source.frame.logical_rect().to_f64();
                let fit = if shows {
                    fit.within(picture(&mirror.frame, &source.frame))
                } else {
                    fit
                };
                let turn = upright(mirror.frame.transform());
                Some(Space::new(&fit, size_mm, turn, target))
            }
            Self::Layout => {
                let desktop = state.areas_of(Desk::Monitors);
                // The layout of one output is that output.
                match (&desktop[..], state.outputs.first()) {
                    ([_], Some(only)) => Some(one(&only.frame)),
                    _ => Some(Space::new(
                        &fit,
                        size_mm,
                        Transform::Normal,
                        bounds(&desktop)?,
                    )),
                }
            }
        }
    }
}

/// The part of the screen of `mirror`, as the user sees it, that shows `source` (x, y, width
/// and height, as fractions).
fn picture(mirror: &OutputFrame, source: &OutputFrame) -> [f64; 4] {
    let upright = |frame: &OutputFrame| {
        let size = frame.physical_size();
        (size.w(), size.h()).into()
    };
    let screen = upright(mirror);
    let place = letterbox(upright(source), screen).to_f64();
    let (w, h) = (f64::from(screen.w), f64::from(screen.h));
    [
        place.loc.x / w,
        place.loc.y / h,
        place.size.w / w,
        place.size.h / h,
    ]
}

/// The rectangle around `rects`.
fn bounds(rects: &[Rect<f64, GlobalLogical>]) -> Option<Rect<f64, GlobalLogical>> {
    let least =
        |edge: fn(&Rect<f64, GlobalLogical>) -> f64| rects.iter().map(edge).reduce(f64::min);
    let most = |edge: fn(&Rect<f64, GlobalLogical>) -> f64| rects.iter().map(edge).reduce(f64::max);
    Rect::from_edges(
        least(|r| r.left())?,
        least(|r| r.top())?,
        most(|r| r.right())?,
        most(|r| r.bottom())?,
    )
    .ok()
}
