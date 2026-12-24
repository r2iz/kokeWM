// SPDX-License-Identifier: GPL-3.0-or-later
//! What the app makes of the clients' blurs: a region alone asks for a frame, and
//! `[effects.client_blur]` switches them at a reload.

use std::fs;

use crate::app::redraw::DamageCause::{Commit, Scene};
use crate::app::redraw::DamageCauses;
use crate::config::{CONFIG_FILE, ClientBlurConfig, ModContext};
use crate::testkit::client::{ClientSurface, ClientToplevel, TestClient};
use crate::testkit::fixture::Fixture;

const KDE: &str = "org_kde_kwin_blur_manager";

fn mapped() -> (Fixture, TestClient, ClientToplevel) {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    (fixture, client, toplevel)
}

/// A commit whose only change is the blur region (no buffer, no damage) asks the output that
/// shows its surface for a frame, of a window and of its subsurface alike.
#[test]
fn a_commit_of_a_blur_region_alone_asks_for_a_frame() {
    let (mut fixture, mut client, toplevel) = mapped();
    let child = client
        .create_subsurface(toplevel, (0, 0))
        .expect("a subsurface");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let output = fixture.output_id();
    type Change = fn(&mut TestClient, ClientSurface);
    let changes: [Change; 4] = [
        |client, surface| {
            client
                .set_blur_region(surface, Some(&[(0, 0, 4, 4)]))
                .expect("asked");
        },
        |client, surface| client.set_blur_region(surface, None).expect("asked"),
        |client, surface| {
            client.kde_blur(surface, None).expect("asked");
        },
        |client, surface| client.kde_unset_blur(surface).expect("unset"),
    ];
    for surface in [toplevel.into(), ClientSurface::Subsurface(child)] {
        for (n, change) in changes.iter().enumerate() {
            fixture.state_mut().take_redraw();
            change(&mut client, surface);
            fixture.roundtrip(&mut client).expect("a roundtrip");
            assert!(
                !fixture.state().redraw_pending(),
                "{surface:?} {n}: not committed"
            );
            match surface {
                ClientSurface::Subsurface(child) => client.commit_subsurface(child),
                _ => client.commit(toplevel),
            }
            .expect("a commit");
            fixture.roundtrip(&mut client).expect("a roundtrip");
            assert!(fixture.state().redraw_pending(), "{surface:?} {n}");
            let requests = fixture.state_mut().take_redraw();
            assert_eq!(requests.causes(), DamageCauses::from([Commit]));
            let now = koke_time::MonoTime::from_since_origin(std::time::Duration::ZERO);
            let handed = requests.hand_out([output], false, now);
            assert!(handed.since_of(output).is_some(), "{surface:?} {n}");
        }
    }
}

/// The renderer is told how to draw the blurs once a client asked for one, and while they
/// are on.
#[test]
fn the_settings_wait_for_a_client_that_asks() {
    let (mut fixture, mut client, toplevel) = mapped();
    assert_eq!(fixture.state().client_blur_settings(), None);
    client
        .set_blur_region(toplevel, Some(&[(0, 0, 4, 4)]))
        .expect("asked");
    client.commit(toplevel).expect("a commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        fixture.state().client_blur_settings(),
        Some(ClientBlurConfig::default())
    );
    let mut config = fixture.state().config().clone();
    config.effects.client_blur.enabled = false;
    fixture.state_mut().use_config(config);
    assert_eq!(fixture.state().client_blur_settings(), None);
}

#[test]
fn a_reload_switches_the_blurs_and_draws_again() {
    let dir = tempfile::tempdir().expect("a directory");
    let save = |text: &str| fs::write(dir.path().join(CONFIG_FILE), text).expect("written");
    save("[effects.client_blur]\nenabled = false\n");
    let mut fixture = Fixture::new().expect("a fixture");
    fixture
        .state_mut()
        .start_config(Some(dir.path().to_owned()), ModContext::Tty);
    let mut client = fixture.connect().expect("a client");
    assert_eq!(client.global_version(KDE), None);
    let manager = client.bind_background_effects().expect("a manager");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.blur_capabilities(manager), [0]);
    fixture.state_mut().take_redraw();

    let steps: [(&str, &[u32], bool); 5] = [
        ("[effects.client_blur]\nradius = 8\n", &[0, 1], true),
        (
            "[effects.client_blur]\nradius = 8\n[effects.zoom]\nspeed = 0.5\n",
            &[0, 1],
            false,
        ),
        (
            "[effects.client_blur]\nradius = 8\nsaturation = 2\n",
            &[0, 1],
            true,
        ),
        ("[effects.client_blur]\nradius = 65\n", &[0, 1], false),
        ("[effects.client_blur]\nenabled = false\n", &[0, 1, 0], true),
    ];
    for (text, told, drawn) in steps {
        save(text);
        let _refused = fixture.state_mut().reload_config();
        let causes = fixture.state_mut().take_redraw().causes();
        assert_eq!(causes.contains(Scene), drawn, "{text}: {causes:?}");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(client.blur_capabilities(manager), told, "{text}");
    }
    assert_eq!(client.announced_globals(KDE), 1, "while it was on");
}
