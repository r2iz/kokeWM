// SPDX-License-Identifier: GPL-3.0-or-later
//! m7 dog2 (the homes, J-8149): a batch's world keeps or drops a window's home on each case
//! of `testdata/home-places.txt`, the table kokeWM's `wm::Windows` and the SDK's
//! `Changes.Place` play too.

use crate::contract::{HeadIdentity, Home, OutputInfo, PolicyOutputId, Rect, WindowInfo};
use crate::contract::{PolicyWindowId, WindowState};
use crate::groups;

const TABLE: &str = include_str!("../../testdata/home-places.txt");

struct Case {
    name: String,
    outputs: Vec<(HeadIdentity, Rect)>,
    home: HeadIdentity,
    start: Rect,
    places: Vec<Rect>,
    kept: bool,
}

fn rect(text: &str) -> Rect {
    let n: Vec<f64> = text
        .trim()
        .split(',')
        .map(|n| n.parse().expect("a number"))
        .collect();
    let [x, y, width, height] = n[..] else {
        panic!("a rect: {text}");
    };
    Rect {
        x,
        y,
        width,
        height,
    }
}

fn cases() -> Vec<Case> {
    let mut monitors: Vec<(&str, HeadIdentity, Rect)> = Vec::new();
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
                home: monitor(home).0,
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

#[test]
fn a_batch_s_world_keeps_or_drops_the_home_on_every_case_of_the_shared_table() {
    let cases = cases();
    assert!(cases.len() >= 20, "the table: {}", cases.len());
    let mut wrong = Vec::new();
    for case in &cases {
        let outputs: Vec<OutputInfo> = (1..)
            .zip(&case.outputs)
            .map(|(n, (head, at))| OutputInfo {
                id: PolicyOutputId(n),
                identity: head.clone(),
                rect: *at,
                usable: *at,
                scale: 1.0,
                powered: true,
                active_group: None,
            })
            .collect();
        let mut window = WindowInfo {
            id: PolicyWindowId {
                index: 1,
                generation: 0,
            },
            app_id: String::new(),
            title: String::new(),
            rect: case.start,
            output: groups::output_of(&case.start, None, &outputs),
            state: WindowState::Normal,
            minimized: false,
            hidden_by_policy: false,
            parent: None,
            home: Some(Home {
                head: case.home.clone(),
                rect: case.start,
            }),
            tag: String::new(),
            group: None,
            modal: false,
            toplevel_tag: String::new(),
            toplevel_description: String::new(),
        };
        for place in &case.places {
            super::placed(&mut window, *place, &outputs);
        }
        if window.home.is_some() != case.kept {
            wrong.push(case.name.as_str());
        }
    }
    assert_eq!(wrong, [] as [&str; 0], "cases the batch's world gets wrong");
}
