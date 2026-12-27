// SPDX-License-Identifier: GPL-3.0-or-later
//! What a device that points at places spans on the desktop (ADR-043, ADR-049): every
//! output, one output, or the picture of one on a mirror; and why.

use koke_geom::{GlobalLogical, OutputFrame, Rect, Transform};

use super::State;
use crate::app::outputs::{MirrorView, OutputEntry};
use crate::elements::mirrored::letterbox;
use crate::input::DeviceInfo;
use crate::input::own_screen::{Evidence, Monitor, Unsure, own_screen};
use crate::input::tablet::mapping::{Fit, Space};

/// The connector of the monitor that is a device's own picture, and what shows it.
pub(super) type OwnScreen = Result<(String, Evidence), Unsure>;

/// Which of the connected monitors is the picture under `device`: one that is off or shows
/// another's image is its own too.
pub(super) fn screen_of(state: &State, device: &DeviceInfo) -> OwnScreen {
    let heads = state.heads.connected();
    let monitors: Vec<Monitor<'_>> = heads
        .iter()
        .map(|head| Monitor {
            make: &head.identity.make,
            model: &head.identity.model,
            size_mm: [head.physical_mm.0, head.physical_mm.1].map(f64::from),
            built_in: head.identity.is_built_in(),
        })
        .collect();
    let (own, evidence) = own_screen(device, &monitors)?;
    Ok((heads[own].identity.connector.clone(), evidence))
}

/// What a device spans.
#[derive(Copy, Clone, Debug)]
pub(super) enum Span<'a> {
    /// Every output.
    Layout,
    Output(&'a OutputEntry),
    /// The image of an output on a mirror.
    Mirror(&'a MirrorView, &'a OutputEntry),
}

/// Where a device's places are on the desktop, and on which output's glass.
#[derive(Clone, Debug)]
pub(super) struct Laid {
    pub(super) space: Space,
    /// The connector of the output or the mirror; every output without one.
    pub(super) connector: Option<String>,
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
    /// Which monitor its picture is on is not sure.
    Unsure(Unsure),
    /// It has no picture under it.
    NoScreen,
    /// Fingers touch it, and no monitor is known to be its own but the machine has a panel.
    Panel,
    /// Fingers touch it, and there is no other output.
    OnlyOutput,
    /// Fingers touch it, and the monitor under them shows nothing.
    Dark,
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
            Self::Own(Evidence::Size) => "own-size",
            Self::OwnIsOff => "own-off",
            Self::Unsure(Unsure::NoneKnown) => "own-unknown",
            Self::Unsure(Unsure::Several) => "own-ambiguous",
            Self::NoScreen => "no-screen",
            Self::Panel => "likely-built-in",
            Self::OnlyOutput => "only-output",
            Self::Dark => "dark",
        }
    }
}

impl<'a> Span<'a> {
    /// What a device spans whose `output` the configuration says, and whose own monitor is
    /// `screen` if it has a picture under it.
    pub(super) fn of(state: &'a State, output: &str, screen: Option<&OwnScreen>) -> (Self, Why) {
        match output {
            "auto" => match screen {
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
                    .and_then(|id| state.outputs.get(id))
                    .or_else(|| state.outputs.first());
                (focused.map_or(Self::Layout, Self::Output), Why::Focused)
            }
            name => Self::on(state, name).map_or((Self::Layout, Why::NotConnected), |span| {
                (span, Why::Configured)
            }),
        }
    }

    /// What a touch screen spans whose `output` the configuration says, and whose own monitor
    /// is `own`: none while what it is on is off. Where no monitor is known to be its own, it is likely
    /// the machine's panel; a finger is never meant for every output.
    pub(super) fn of_touch_screen(
        state: &'a State,
        output: &str,
        own: &OwnScreen,
    ) -> (Option<Self>, Why) {
        let (mut span, mut why) = Self::of(state, output, Some(own));
        if let Why::Unsure(Unsure::NoneKnown) = why
            && let Some(likely) = Self::likely(state)
        {
            (span, why) = likely;
        }
        match (why, &span) {
            (Why::OwnIsOff, _) => (None, Why::Dark),
            (_, Self::Output(entry)) if !entry.lit => (None, Why::Dark),
            _ => (Some(span), why),
        }
    }

    /// The machine's panel, or else the only output there is.
    fn likely(state: &'a State) -> Option<(Self, Why)> {
        let mut panels = (state.heads.connected().iter())
            .map(|head| &head.identity)
            .filter(|monitor| monitor.is_built_in());
        if let (Some(panel), None) = (panels.next(), panels.next())
            && let Some(span) = Self::on(state, &panel.connector)
        {
            return Some((span, Why::Panel));
        }
        let mut outputs = state.outputs.iter();
        match (outputs.next(), outputs.next()) {
            (Some((_, only)), None) => Some((Self::Output(only), Why::OnlyOutput)),
            _ => None,
        }
    }

    /// The output or the mirror on `connector`.
    fn on(state: &'a State, connector: &str) -> Option<Self> {
        (state.outputs.iter())
            .map(|(_, entry)| entry)
            .find(|entry| entry.output.name() == connector)
            .map(Self::Output)
            .or_else(|| {
                let (mirror, source) = state.outputs.mirrored_on(connector)?;
                Some(Self::Mirror(mirror, source))
            })
    }

    /// The connector of the one it is.
    pub(super) fn connector(&self) -> Option<&'a str> {
        match self {
            Self::Layout => None,
            Self::Output(entry) => Some(&entry.identity.connector),
            Self::Mirror(mirror, _) => Some(&mirror.connector),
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
            Self::Output(entry) => Some(one(&entry.frame)),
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
                let desktop = state.desktop();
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
