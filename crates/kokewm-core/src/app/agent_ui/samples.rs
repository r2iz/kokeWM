// SPDX-License-Identifier: GPL-3.0-or-later
//! The states of the controls to look at and to test the layout with.

use koke_geom::{OutputFrame, Point, Rect, Scale120, Size, Transform};

use super::words::Language;
use super::{Area, View};
use crate::app::agent::{Access, Cue, Decision, Grant, Panel, Remaining, Scope, SeatMode};
use crate::wm::WindowId;

pub(super) struct Sample {
    /// `<language>-<state>`.
    pub(super) name: String,
    pub(super) view: View,
    pub(super) language: Language,
}

const EDITOR: (u32, &str) = (3, "k3f9a27c1.4 org.gnome.TextEditor");
const BROWSER: (u32, &str) = (5, "k3f9a27c1.7 org.mozilla.firefox");
const LONG: (u32, &str) = (
    8,
    "k3f9a27c1.12 com.example.workspace.WonderfullyWideMultimediaWorkstation.Main1",
);

fn window((index, _): (u32, &str)) -> Scope {
    Scope::Window(WindowId::from_parts(index, 1))
}

fn grant(id: u64, peer: u64, scope: Scope, access: Access) -> Grant {
    let seat = match access {
        Access::Input(SeatMode::Existing) => "existing seat",
        Access::Input(SeatMode::Separate) => "separate seat",
        Access::Screen => "view screen",
    };
    Grant {
        id,
        peer,
        label: format!("Agent #{peer} · PID {} · {seat}", 41_200 + peer),
        scope,
        access,
        fallback: false,
        epoch: 1,
        sole: false,
    }
}

const OWN: Access = Access::Input(SeatMode::Separate);
const SHARED: Access = Access::Input(SeatMode::Existing);

/// An output of `width` by `height` logical px at `scale`.
fn frame(scale: Scale120, width: f64, height: f64) -> OutputFrame {
    let physical = |v: f64| (v * scale.as_f64()).round() as i32;
    OutputFrame::new(
        Point::new(0, 0),
        Size::new(physical(width), physical(height)).unwrap(),
        scale,
        Transform::Normal,
    )
    .unwrap()
}

fn view(frame: OutputFrame, pending: Option<Grant>, active: Vec<Grant>) -> View {
    let time = |grant: &Grant, secs, total| (grant.id, Remaining { secs, total });
    let left = (pending.iter().map(|g| time(g, 24, 30)))
        .chain(active.iter().map(|g| time(g, 290 - 45 * g.id as u32, 300)))
        .collect();
    let panel = Panel {
        revision: 4,
        pending,
        active,
        notice: None,
        left,
        armed: true,
    };
    let label = |scope| {
        [EDITOR, BROWSER, LONG]
            .into_iter()
            .find(|w| window(*w) == scope)
            .map_or("All displays", |w| w.1)
            .to_owned()
    };
    View::new(frame, panel, label, |_| None)
}

fn at(mut view: View, app: (u32, &str), rect: Area) -> View {
    let Scope::Window(id) = window(app) else {
        unreachable!("a window's scope");
    };
    view.windows.get_mut(&id).expect("a shown target").1 = Some(rect);
    view
}

/// Every state in both languages, on outputs of `scale`.
pub(super) fn samples(scale: Scale120) -> Vec<Sample> {
    let wide = frame(scale, 1280., 800.);
    let ask = |app, access| grant(9, 7, window(app), access);
    let whole = |access| grant(9, 7, Scope::Desktop, access);
    let cued = |decision, pressed| {
        let mut v = view(wide, Some(ask(EDITOR, OWN)), vec![]);
        v.cue = Some(Cue { decision, pressed });
        v
    };
    let mut asleep = view(wide, Some(ask(EDITOR, OWN)), vec![]);
    asleep.panel.armed = false;
    let mut notice = view(wide, None, vec![]);
    notice.panel.notice = Some("Control returned".into());
    let room = Rect::from_edges(180., 260., 980., 700.).unwrap();
    let badge = at(
        view(wide, None, vec![grant(1, 2, window(EDITOR), OWN)]),
        EDITOR,
        room,
    );
    let conflict = view(
        wide,
        Some(ask(EDITOR, OWN)),
        vec![
            grant(1, 2, window(EDITOR), SHARED),
            grant(2, 3, window(BROWSER), Access::Screen),
        ],
    );
    let both = view(
        wide,
        Some(ask(BROWSER, SHARED)),
        vec![grant(1, 7, window(BROWSER), Access::Screen)],
    );
    let narrowest = view(
        frame(scale, 492., 960.),
        Some(whole(SHARED)),
        vec![grant(1, 2, window(EDITOR), OWN)],
    );
    let several = vec![
        grant(1, 2, window(EDITOR), OWN),
        grant(2, 3, window(BROWSER), Access::Screen),
        grant(3, 3, Scope::Desktop, Access::Screen),
    ];
    let views = [
        (
            "view-window",
            view(wide, Some(ask(BROWSER, Access::Screen)), vec![]),
        ),
        (
            "view-desktop",
            view(wide, Some(whole(Access::Screen)), vec![]),
        ),
        ("control-window", view(wide, Some(ask(EDITOR, OWN)), vec![])),
        ("control-desktop", view(wide, Some(whole(SHARED)), vec![])),
        (
            "control-long-name",
            view(wide, Some(ask(LONG, OWN)), vec![]),
        ),
        ("conflict", conflict),
        ("view-then-control", both),
        ("asleep", asleep),
        ("hover", cued(Decision::Allow, false)),
        ("pressed", cued(Decision::Allow, true)),
        ("hover-deny", cued(Decision::Deny, false)),
        ("badge", badge),
        ("several", view(wide, None, several)),
        (
            "desktop-active",
            view(wide, None, vec![grant(1, 2, Scope::Desktop, SHARED)]),
        ),
        (
            "viewing",
            view(
                wide,
                None,
                vec![grant(1, 2, window(BROWSER), Access::Screen)],
            ),
        ),
        ("notice", notice),
        (
            "narrow",
            view(frame(scale, 540., 960.), Some(ask(EDITOR, OWN)), vec![]),
        ),
        ("narrowest", narrowest),
    ];
    let mut samples = Vec::new();
    for (prefix, language) in [("ja", Language::Japanese), ("en", Language::English)] {
        samples.extend(views.iter().map(|(name, view)| Sample {
            name: format!("{prefix}-{name}"),
            view: view.clone(),
            language,
        }));
    }
    samples
}
