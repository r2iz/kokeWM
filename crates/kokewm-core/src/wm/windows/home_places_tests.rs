// SPDX-License-Identifier: GPL-3.0-or-later
//! m7 dog2 (the homes, J-8149): kokeWM keeps or drops a window's home on each case of
//! koke-policy's `testdata/home-places.txt`, the table a batch's world (koke-policy's
//! bundle) and the SDK's `Changes.Place` play too.

use koke_geom::{GlobalLogical, Point, Rect, Size};

use super::{Home, Windows};
use crate::input::OutputId;
use crate::output::configure::HeadIdentity;
use crate::wm::Desk;
use crate::wm::groups::OutputSlot;
use crate::wm::ops::{WindowMode, WmOp};

const TABLE: &str = include_str!("../../../../koke-policy/testdata/home-places.txt");

struct Case {
    name: String,
    outputs: Vec<(HeadIdentity, Rect<f64, GlobalLogical>)>,
    home: (HeadIdentity, Rect<f64, GlobalLogical>),
    start: Rect<f64, GlobalLogical>,
    places: Vec<Rect<f64, GlobalLogical>>,
    kept: bool,
}

fn rect(text: &str) -> Rect<f64, GlobalLogical> {
    let n: Vec<f64> = text
        .trim()
        .split(',')
        .map(|n| n.parse().expect("a number"))
        .collect();
    let [x, y, width, height] = n[..] else {
        panic!("a rect: {text}");
    };
    Rect::new(Point::new(x, y), Size::new(width, height).expect("a size")).expect("a rect")
}

fn cases() -> Vec<Case> {
    let mut monitors: Vec<(&str, HeadIdentity, Rect<f64, GlobalLogical>)> = Vec::new();
    let mut cases = Vec::new();
    for line in TABLE.lines().map(str::trim) {
        if let Some(monitor) = line.strip_prefix("monitor ") {
            let [name, make, model, serial, connector, at] =
                monitor.split_whitespace().collect::<Vec<_>>()[..]
            else {
                panic!("a monitor: {line}");
            };
            let head = HeadIdentity {
                make: make.into(),
                model: model.into(),
                serial: if serial == "-" { "" } else { serial }.into(),
                connector: connector.into(),
            };
            monitors.push((name, head, rect(at)));
        } else if let Some(case) = line.strip_prefix("case ") {
            let [name, outputs, home, start, places, kept] =
                case.split('|').map(str::trim).collect::<Vec<_>>()[..]
            else {
                panic!("a case: {line}");
            };
            let monitor = |name: &str| {
                monitors
                    .iter()
                    .find(|(n, _, _)| *n == name)
                    .map(|(_, head, at)| (head.clone(), *at))
                    .unwrap_or_else(|| panic!("no monitor {name}"))
            };
            cases.push(Case {
                name: name.into(),
                outputs: outputs.split_whitespace().map(monitor).collect(),
                home: monitor(home),
                start: rect(start),
                places: places.split(';').map(rect).collect(),
                kept: match kept {
                    "kept" => true,
                    "dropped" => false,
                    other => panic!("kept or dropped: {other}"),
                },
            });
        }
    }
    cases
}

/// Each case on a fresh desk: the window, mapped at its rect's size, moved off its home's
/// monitor to its rect, then placed (by the policy, not dragged) at each place in turn.
#[test]
fn kokewm_keeps_or_drops_the_home_on_every_case_of_the_shared_table() {
    let cases = cases();
    assert!(cases.len() >= 20, "the table: {}", cases.len());
    let mut wrong = Vec::new();
    for case in &cases {
        let mut windows: Windows<&'static str> = Windows::default();
        windows.set_outputs(
            (1..)
                .zip(&case.outputs)
                .map(|(n, (head, at))| OutputSlot {
                    id: OutputId(n),
                    desk: Desk::Monitors,
                    head: head.clone(),
                    rect: *at,
                })
                .collect(),
        );
        let id = windows.insert("w");
        windows.apply(WmOp::Place(id, case.home.1)).expect("placed");
        windows.map(id, case.start.size()).expect("mapped");
        let (head, monitor) = case.home.clone();
        let home = Home::left(head, monitor, case.start, WindowMode::Normal, None);
        windows
            .rehome(id, case.start.origin(), None, Some(home))
            .expect("rehomed");
        for place in &case.places {
            windows.apply(WmOp::Place(id, *place)).expect("placed");
        }
        if windows.home(id).is_some() != case.kept {
            wrong.push(case.name.as_str());
        }
    }
    assert_eq!(wrong, [] as [&str; 0], "cases kokeWM gets wrong");
}
