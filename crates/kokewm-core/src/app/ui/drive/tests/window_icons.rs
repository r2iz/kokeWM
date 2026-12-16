// SPDX-License-Identifier: GPL-3.0-or-later
use std::time::Duration;

use koke_policy::contract::ui::{
    UiAtom, UiContent, UiDecoration, UiLength, UiMask, UiRebuildInputs, UiStateAtom, UiStateSpace,
    UiStyle,
};
use koke_policy::contract::{Command, UiPatch, UiSlotId};
use koke_time::Clock as _;
use koke_ui::{Paint, StateAtom};
use wayland_client::protocol::wl_shm::Format;

use crate::app::clock::MonotonicClock;
use crate::app::policy::bridge;
use crate::app::ui::test_support::{bar, node};
use crate::config::ModContext;
use crate::icons::worker::IconWorker;
use crate::testkit::client::TestClient;
use crate::testkit::fixture::Fixture;
use crate::wm::WindowId;

use super::{Hosted, declare};

#[derive(Clone, Copy)]
enum Observation {
    Presence,
    Notice,
}

fn icon_bar(observation: Observation) -> UiDecoration {
    let mut decoration = bar(28);
    let has_icon = UiAtom::State(UiStateAtom::HasIcon);
    decoration.space = None;
    match observation {
        Observation::Presence => {
            decoration.space = Some(UiStateSpace {
                atoms: vec![has_icon],
            });
        }
        Observation::Notice => {
            decoration.rebuild_on = Some(UiRebuildInputs {
                atoms: vec![has_icon],
                title: false,
                app_id: false,
            });
        }
    }
    decoration.insets_cases.clear();
    let title = &mut decoration.root.children[0];
    title.present = None;
    let mut icon = node(99, UiContent::WindowAppIcon);
    icon.present = matches!(observation, Observation::Presence).then(|| UiMask::of([1]));
    icon.style = Some(UiStyle {
        width: Some(UiLength::Px(16.0)),
        height: Some(UiLength::Px(16.0)),
        ..UiStyle::default()
    });
    title.children.push(icon);
    decoration
}

fn settle_icon(
    hosted: &mut Hosted,
    client: &mut TestClient,
    id: WindowId,
    expected: bool,
    observation: Observation,
) {
    let deadline = MonotonicClock
        .now()
        .checked_add(Duration::from_secs(5))
        .unwrap();
    let notice = loop {
        hosted.fixture.state_mut().poll_window_icons();
        hosted.fixture.settle(&mut [client]).unwrap();
        let state = hosted.fixture.state();
        if state
            .decoration_atoms(id)
            .unwrap()
            .contains(StateAtom::HasIcon)
            == expected
        {
            match observation {
                Observation::Presence => {
                    if !state.shows_emergency_frame(id)
                        && let Some(revision) = state.decoration_revision(id)
                        && revision
                            .scene()
                            .items()
                            .iter()
                            .any(|item| item.paint == Paint::WindowAppIcon)
                            == expected
                    {
                        break None;
                    }
                }
                Observation::Notice => {
                    if let Some(notice) = hosted.notices().into_iter().last() {
                        assert_eq!(notice.atoms, [expected]);
                        break Some(notice);
                    }
                }
            }
        }
        assert!(
            MonotonicClock.now() < deadline,
            "icon availability and its policy consequences were published"
        );
        std::thread::sleep(Duration::from_millis(1));
    };
    if let Some(notice) = notice {
        hosted.send(vec![Command::UiPatch(UiPatch {
            slot: UiSlotId(1),
            ops: Vec::new(),
            window: Some(bridge::policy_window(id)),
            revision: 1,
            rebuild_id: Some(notice.rebuild_id),
        })]);
        hosted.fixture.settle(&mut [client]).unwrap();
    }
}

#[test]
fn async_icon_results_publish_has_icon_and_toggle_a_present_node() {
    icon_transitions(Observation::Presence);
}

#[test]
fn async_icon_results_send_policy_state_notices() {
    icon_transitions(Observation::Notice);
}

fn icon_transitions(observation: Observation) {
    let mut hosted = Hosted::speaking(Fixture::new().unwrap(), 5);
    hosted.send(vec![declare(1, 1, icon_bar(observation))]);
    let (ping, _source) = calloop::ping::make_ping().unwrap();
    hosted
        .fixture
        .state_mut()
        .ui_paint
        .icons
        .set_worker(IconWorker::spawn(None, ping.clone()).unwrap(), ping);
    let mut client = hosted.fixture.connect().unwrap();
    let (top, id) = hosted.map_ssd(&mut client, "icon test");
    settle_icon(&mut hosted, &mut client, id, false, observation);

    client
        .set_toplevel_icon(top, None, &[(24, 1, Format::Argb8888, [0, 0, 40, 255])])
        .unwrap();
    hosted.fixture.roundtrip(&mut client).unwrap();
    assert!(
        !hosted
            .fixture
            .state()
            .decoration_atoms(id)
            .unwrap()
            .contains(StateAtom::HasIcon)
    );
    client.commit(top).unwrap();
    hosted.fixture.roundtrip(&mut client).unwrap();
    settle_icon(&mut hosted, &mut client, id, true, observation);

    client.set_toplevel_icon(top, None, &[]).unwrap();
    client.commit(top).unwrap();
    hosted.fixture.roundtrip(&mut client).unwrap();
    settle_icon(&mut hosted, &mut client, id, false, observation);
}

#[test]
fn reloading_config_resolves_icons_added_to_the_current_theme() {
    let dir = tempfile::tempdir().unwrap();
    let themes = dir.path().join("icons");
    let app_icons = themes.join("local/24/apps");
    std::fs::create_dir_all(&app_icons).unwrap();
    std::fs::write(
        themes.join("local/index.theme"),
        "[Icon Theme]\nDirectories=24/apps\n[24/apps]\nSize=24\nType=Fixed\n",
    )
    .unwrap();
    let config = dir.path().join("config.toml");
    std::fs::write(&config, "[icons]\ntheme = \"local\"\n").unwrap();
    let (ping, _source) = calloop::ping::make_ping().unwrap();
    let mut fixture = Fixture::new().unwrap();
    fixture.state_mut().ui_paint.icons.set_worker(
        IconWorker::spawn_for_test(themes, ping.clone()).unwrap(),
        ping,
    );
    fixture
        .state_mut()
        .start_config(Some(dir.path().to_path_buf()), ModContext::Tty);
    let mut hosted = Hosted::speaking(fixture, 5);
    let observation = Observation::Presence;
    hosted.send(vec![declare(1, 1, icon_bar(observation))]);
    let mut client = hosted.fixture.connect().unwrap();
    let (top, id) = hosted.map_ssd(&mut client, "themed icon test");
    settle_icon(&mut hosted, &mut client, id, false, observation);
    client.set_app_id(top, "kokewm-w4-theme-test").unwrap();
    hosted.fixture.roundtrip(&mut client).unwrap();
    let deadline = MonotonicClock
        .now()
        .checked_add(Duration::from_secs(5))
        .unwrap();
    while !hosted.fixture.state_mut().poll_window_icons() {
        assert!(MonotonicClock.now() < deadline);
        std::thread::yield_now();
    }
    settle_icon(&mut hosted, &mut client, id, false, observation);

    let png = std::fs::File::create(app_icons.join("kokewm-w4-theme-test.png")).unwrap();
    let mut encoder = png::Encoder::new(png, 1, 1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&[50, 100, 200, 255])
        .unwrap();
    hosted.fixture.state_mut().reload_config().unwrap();
    settle_icon(&mut hosted, &mut client, id, true, observation);

    std::fs::write(&config, "[icons]\ntheme = \"missing\"\n").unwrap();
    hosted.fixture.state_mut().reload_config().unwrap();
    settle_icon(&mut hosted, &mut client, id, false, observation);
}
