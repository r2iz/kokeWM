// SPDX-License-Identifier: GPL-3.0-or-later
//! What a device that points at places spans on the desktop (ADR-043, ADR-049): every
//! output, one output, or the picture of one on a mirror; and why.

use koke_geom::{GlobalLogical, OutputFrame, Rect, Transform};

use super::State;
use crate::app::outputs::{MirrorView, OutputEntry};
use crate::elements::mirrored::letterbox;
use crate::input::tablet::mapping::{Fit, Space};

/// What a device spans.
#[derive(Copy, Clone, Debug)]
pub(super) enum Span<'a> {
    /// Every output.
    Layout,
    Output(&'a OutputEntry),
    /// The image of an output on a mirror.
    Mirror(&'a MirrorView, &'a OutputEntry),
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
}

impl Why {
    /// As `kokectl input-devices` has it.
    pub(super) fn word(self) -> &'static str {
        match self {
            Self::Configured => "configured",
            Self::Focused => "focused",
            Self::NotConnected => "not-connected",
        }
    }
}

impl<'a> Span<'a> {
    /// What a device spans whose `output` the configuration says.
    pub(super) fn of(state: &'a State, output: &str) -> (Self, Why) {
        match output {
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
    pub(super) fn space(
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
