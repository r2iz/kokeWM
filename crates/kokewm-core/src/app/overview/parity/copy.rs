// SPDX-License-Identifier: GPL-3.0-or-later
//! What an output shows of an overview mode, in one shape for today's Rust modes and the
//! declared ones (the parity tool's copy).
//!
//! | The scene shows | Its parts, nearest first |
//! |---|---|
//! | a `SceneOverview` (today's expo and switcher) | each miniature: its window's thumbnail, mapped as it is drawn (`elements::overview::physical_map`), its tint; the backdrop the background |
//! | a `SceneCube` (today's cube) | each face: its live windows over the panels and black, its map, its light as the tint; the cube's background |
//! | a `SceneDeclared` | each node: a thumbnail node's windows, each its own part, then its panels if it shows them; a face node's face; its background |
//! | fx's windows in place (today's fast switcher, a declared mode's WINDOWS_IN_PLACE nodes) | each window named with its alpha, by name, and the window in front (K6 of judgment-log 142) |
//!
//! A part's map takes the output's physical space onto itself (the space its window rests in,
//! or the output's for a face and the panels), scaled so that its last entry is 1 where it is
//! not 0. Its bounds are where it is drawn on the output (the box of its corners): the
//! comparison holds two parts to their order only where they may cover each other.

use koke_geom::{GlobalLogical, Homography, OutputFrame, OutputPhysical, Point};

use super::super::Mode;
use super::super::declared::mode::{Action, ItemId};
use super::world::Side;
use crate::app::State;
use crate::app::policy::bridge::policy_window;
use crate::elements::declared::NodeContent;
use crate::elements::scene::{SceneCover, SceneSnapshot};
use crate::wm::WindowId;

/// What a part shows.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Shows {
    /// A window from its thumbnail.
    Thumbnail(String),
    /// A face: its live windows front to back, the panels under them or not, and black.
    Face { windows: Vec<String>, panels: bool },
    /// The output's bottom and background panels of a node of thumbnails.
    Panels,
}

impl std::fmt::Display for Shows {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Thumbnail(window) => write!(f, "thumbnail {window}"),
            Self::Face { windows, panels } => {
                write!(f, "face [{}]", windows.join(" "))?;
                if *panels {
                    f.write_str(" panels")?;
                }
                Ok(())
            }
            Self::Panels => f.write_str("panels"),
        }
    }
}

/// One part an output draws of a mode.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Part {
    pub(crate) shows: Shows,
    /// Of the output's physical space onto it, row by row (the last entry 1 where it is not
    /// 0).
    pub(crate) map: [[f64; 3]; 3],
    /// Premultiplied: a brightness `b` at an alpha `a` is `[b·a, b·a, b·a, a]`.
    pub(crate) tint: [f64; 4],
    /// Where it is drawn on the output (physical): left, top, right, bottom; none when a
    /// corner does not map.
    pub(crate) bounds: Option<[f64; 4]>,
}

/// What an output shows of a mode.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct OutputCopy {
    /// RGBA, over the whole output behind the parts.
    pub(crate) background: Option<[f64; 4]>,
    /// Nearest first.
    pub(crate) parts: Vec<Part>,
    /// The windows it draws in place below their whole alpha, front to back, each with its
    /// alpha (K6 of judgment-log 142: a mode dims its own output's windows alone).
    pub(crate) dimmed: Vec<(String, f64)>,
    /// Every window it draws in place, front to back, each with its alpha (1: whole). The
    /// sides are not compared by it (each side's own pins read it).
    pub(crate) windows: Vec<(String, f64)>,
}

/// What the pointer does at a point of the mode shown.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Answer {
    /// What hovering there chooses ("-": nothing).
    pub(crate) hover: String,
    /// What a click there does ("-": nothing).
    pub(crate) click: String,
}

/// One side's copy at a sample.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Copy {
    /// The mode's phase and the output it shows on ("inactive" when none shows).
    pub(crate) phase: String,
    /// Whether the mode shown is a declared one (none: no mode shows); the declared side's
    /// keys open today's Rust mode when its mode was not taken.
    pub(crate) declared: Option<bool>,
    /// Each output's, in the world's order.
    pub(crate) outputs: Vec<OutputCopy>,
    /// The windows fx draws in place at alphas of their own (`fx::InPlace`).
    pub(crate) in_place: Option<InPlaceCopy>,
    /// The pointer's answer at each probe (global logical).
    pub(crate) hits: Vec<((f64, f64), Answer)>,
    /// What was asked of the policy since the copy before.
    pub(crate) asked: Vec<String>,
}

/// fx's windows in place, by the world's names.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct InPlaceCopy {
    /// Each window named, with its alpha, by name.
    pub(crate) alphas: Vec<(String, f64)>,
    /// The window drawn in front, if one is.
    pub(crate) front: Option<String>,
}

/// `side`'s copy of now: each output's frame drawn and read, the answers at `probes`, and
/// `asked`.
pub(crate) fn copy_of(side: &mut Side, probes: &[(f64, f64)], asked: Vec<String>) -> Copy {
    let now = side.now();
    let ids = side.fixture.output_ids();
    let names = side.windows.clone();
    let mut outputs = Vec::new();
    for &output in &ids {
        let scene = side.fixture.state_mut().scene_at(output, now);
        let state = side.fixture.state();
        let out = state.output_frame(output).expect("the output");
        outputs.push(output_copy(state, &scene, &out, &names));
    }
    let state = side.fixture.state();
    let phase = match state.overview_shown() {
        Some((_, on)) => format!(
            "{:?} on output {}",
            state.overview_phase(),
            ids.iter().position(|&o| o == on).unwrap_or(usize::MAX)
        ),
        None => "inactive".to_owned(),
    };
    let declared = (state.overview_shown()).map(|(mode, _)| matches!(mode, Mode::Declared(_)));
    let in_place = state.fx.in_place().map(|in_place| {
        let mut alphas: Vec<(String, f64)> = (in_place.alphas.iter())
            .map(|(&id, &alpha)| (name_of(&names, id), alpha))
            .collect();
        alphas.sort_by(|a, b| a.0.cmp(&b.0));
        InPlaceCopy {
            alphas,
            front: in_place.front.map(|id| name_of(&names, id)),
        }
    });
    let hits = (probes.iter())
        .map(|&(x, y)| ((x, y), answer(state, Point::new(x, y), &names)))
        .collect();
    Copy {
        phase,
        declared,
        outputs,
        in_place,
        hits,
        asked,
    }
}

/// The name of the world's window `id`.
fn name_of(names: &[(&'static str, WindowId)], id: WindowId) -> String {
    (names.iter())
        .find(|(_, w)| *w == id)
        .map_or_else(|| format!("{id:?}"), |(name, _)| (*name).to_owned())
}

/// The name of the world's window `window` shows.
fn name_of_window(
    state: &State,
    names: &[(&'static str, WindowId)],
    window: &smithay::desktop::Window,
) -> String {
    (names.iter())
        .find(|(_, id)| {
            state
                .windows()
                .get(*id)
                .is_some_and(|r| r.window() == window)
        })
        .map_or_else(|| "?".to_owned(), |(name, _)| (*name).to_owned())
}

/// What `out` shows of a mode in `scene` (the module's table).
fn output_copy(
    state: &State,
    scene: &SceneSnapshot,
    out: &OutputFrame,
    names: &[(&'static str, WindowId)],
) -> OutputCopy {
    let mut copy = OutputCopy {
        dimmed: (scene.windows.iter())
            .filter_map(|w| Some((w, w.visual.as_ref().filter(|v| v.alpha < 1.0)?.alpha)))
            .map(|(w, alpha)| (name_of_window(state, names, &w.window), alpha))
            .collect(),
        windows: (scene.windows.iter())
            .map(|w| {
                let alpha = w.visual.as_ref().map_or(1.0, |v| v.alpha);
                (name_of_window(state, names, &w.window), alpha)
            })
            .collect(),
        ..OutputCopy::default()
    };
    let whole = output_rect(out);
    if let Some(overview) = &scene.overview {
        copy.background = overview.backdrop.as_ref().map(color);
        for m in &overview.windows {
            let map = crate::elements::overview::physical_map(out, m);
            let rest = window_rect(state, names, &m.window, out);
            copy.parts.push(Part {
                shows: Shows::Thumbnail(name_of_window(state, names, &m.window)),
                map: normalized(&map),
                tint: m.tint.map(f64::from),
                bounds: rest.and_then(|r| bounds(&map, r)),
            });
        }
    }
    if let Some(cube) = &scene.cube {
        copy.background = Some(color(&cube.background));
        for face in &cube.faces {
            let b = f64::from(face.brightness);
            copy.parts.push(Part {
                shows: Shows::Face {
                    windows: (face.windows.iter())
                        .map(|w| name_of_window(state, names, &w.window))
                        .collect(),
                    panels: true,
                },
                map: normalized(&face.map),
                tint: [b, b, b, 1.0],
                bounds: bounds(&face.map, whole),
            });
        }
    }
    if let Some(declared) = &scene.declared {
        copy.background = declared.background.as_ref().map(color);
        for node in &declared.nodes {
            let tint = node.tint.map(f64::from);
            match &node.content {
                NodeContent::Thumbnails {
                    windows, panels, ..
                } => {
                    for w in windows {
                        let rest = window_rect(state, names, &w.window, out);
                        let map = crate::elements::overview::picture_map(
                            out,
                            w.projection.as_ref(),
                            node.map,
                        );
                        copy.parts.push(Part {
                            shows: Shows::Thumbnail(name_of_window(state, names, &w.window)),
                            map: normalized(&map),
                            tint,
                            bounds: rest.and_then(|r| bounds(&map, r)),
                        });
                    }
                    if *panels {
                        copy.parts.push(Part {
                            shows: Shows::Panels,
                            map: normalized(&node.map),
                            tint,
                            bounds: bounds(&node.map, whole),
                        });
                    }
                }
                NodeContent::Face {
                    windows, panels, ..
                } => copy.parts.push(Part {
                    shows: Shows::Face {
                        windows: (windows.iter())
                            .map(|w| name_of_window(state, names, &w.window))
                            .collect(),
                        panels: *panels,
                    },
                    map: normalized(&node.map),
                    tint,
                    bounds: bounds(&node.map, whole),
                }),
            }
        }
    }
    copy
}

fn color(cover: &SceneCover) -> [f64; 4] {
    cover.color.components().map(f64::from)
}

/// `h`'s entries, scaled so that the last is 1 where it is not 0.
fn normalized(h: &Homography<OutputPhysical, OutputPhysical>) -> [[f64; 3]; 3] {
    let rows = h.rows();
    let k = rows[2][2];
    if k.abs() > 1e-12 {
        rows.map(|row| row.map(|v| v / k))
    } else {
        rows
    }
}

/// The output's physical rectangle: left, top, right, bottom.
fn output_rect(out: &OutputFrame) -> [f64; 4] {
    let size = out.physical_size();
    [0.0, 0.0, f64::from(size.w()), f64::from(size.h())]
}

/// Where the world's window `window` rests on `out`'s physical space.
fn window_rect(
    state: &State,
    names: &[(&'static str, WindowId)],
    window: &smithay::desktop::Window,
    out: &OutputFrame,
) -> Option<[f64; 4]> {
    let id = (names.iter()).map(|&(_, id)| id).find(|&id| {
        state
            .windows()
            .get(id)
            .is_some_and(|r| r.window() == window)
    })?;
    let r = state.windows().rect(id)?;
    let k = out.scale().as_f64();
    let o = out.origin();
    let (ox, oy) = (f64::from(o.x()), f64::from(o.y()));
    Some([
        (r.left() - ox) * k,
        (r.top() - oy) * k,
        (r.right() - ox) * k,
        (r.bottom() - oy) * k,
    ])
}

/// The box of `rect`'s corners mapped by `h`; none when one does not map (`w ≤ 0`).
fn bounds(h: &Homography<OutputPhysical, OutputPhysical>, rect: [f64; 4]) -> Option<[f64; 4]> {
    let [l, t, r, b] = rect;
    let mut out = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    for (x, y) in [(l, t), (r, t), (r, b), (l, b)] {
        let [px, py, w] = h.homogeneous(Point::new(x, y));
        if w.is_nan() || w <= 0.0 {
            return None;
        }
        let (px, py) = (px / w, py / w);
        out = [
            out[0].min(px),
            out[1].min(py),
            out[2].max(px),
            out[3].max(py),
        ];
    }
    Some(out)
}

/// What the pointer at `at` does to the mode shown (the module's last paragraph): a declared
/// mode's by its drawn frame's hits, today's expo's by its tiles as last drawn; the other
/// modes take no hover or click.
fn answer(
    state: &State,
    at: Point<f64, GlobalLogical>,
    names: &[(&'static str, WindowId)],
) -> Answer {
    let window = |id: WindowId| format!("window {}", name_of(names, id));
    let item = |item: ItemId| match item {
        ItemId::Group(g) => format!("group {}", g.0),
        ItemId::Window(w) => (names.iter())
            .find(|(_, id)| policy_window(*id) == w)
            .map_or_else(
                || format!("window {w:?}"),
                |(name, _)| format!("window {name}"),
            ),
    };
    let none = || "-".to_owned();
    if state.overview.declared.is_some() {
        let hover = state.declared_hovered(at).map_or_else(none, item);
        let click = state
            .declared_clicked(at)
            .map_or_else(none, |(hit, action, under)| {
                let hit_item = hit.item.map(|(_, i)| i);
                match (action, hit_item) {
                    (Action::ShowUnderPointer, _) if under.is_some() => {
                        format!("show {}", window(under.expect("a window")))
                    }
                    (Action::ShowUnderPointer, Some(i)) => format!("show {}", item(i)),
                    (Action::ShowGroup, Some(i @ ItemId::Group(_)))
                    | (Action::ShowWindow, Some(i @ ItemId::Window(_))) => {
                        format!("show {}", item(i))
                    }
                    (action, _) => format!("{action:?}"),
                }
            });
        return Answer { hover, click };
    }
    if state.overview.expo.is_some() {
        let under = state.expo_under(at);
        let hover = under.map_or_else(none, |(cell, group, _)| {
            group.map_or_else(
                || format!("empty cell {cell:?}"),
                |g| format!("group {}", g.0),
            )
        });
        let click = under
            .and_then(|(_, group, w)| match (w, group) {
                (Some(w), _) => Some(format!("show {}", window(w))),
                (None, Some(g)) => Some(format!("show group {}", g.0)),
                (None, None) => None,
            })
            .unwrap_or_else(none);
        return Answer { hover, click };
    }
    Answer {
        hover: none(),
        click: none(),
    }
}
