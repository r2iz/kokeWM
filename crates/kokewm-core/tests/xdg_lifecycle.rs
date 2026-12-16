// SPDX-License-Identifier: GPL-3.0-or-later
//! Headless xdg_toplevel lifecycle: every path must bring the census back to its baseline.

use std::collections::VecDeque;
use std::error::Error;

use kokewm_core::app::census_keys::{CLIENTS, SURFACES, TOPLEVELS};
use kokewm_core::assert_census_eq;
use kokewm_core::testkit::fixture::Fixture;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;

type TestResult = Result<(), Box<dyn Error>>;

#[test]
fn toplevel_is_registered_on_creation_and_mapped_after_buffer_commit() -> TestResult {
    let mut fixture = Fixture::new()?;
    let mut client = fixture.connect()?;

    let toplevel = client.create_toplevel()?;
    fixture.roundtrip(&mut client)?;
    let ids: Vec<_> = fixture.state().windows().iter().map(|(id, _)| id).collect();
    assert_eq!(ids.len(), 1);
    assert!(client.is_configured(toplevel));
    assert!(!fixture.state().is_mapped(ids[0]));

    client.ack_configure_and_attach(toplevel)?;
    fixture.roundtrip(&mut client)?;

    assert_eq!(fixture.state().windows().len(), 1);
    assert!(fixture.state().is_mapped(ids[0]));
    let census = fixture.census();
    assert_eq!(census.count(CLIENTS), 1);
    assert_eq!(census.count(SURFACES), 1);
    assert_eq!(census.count(TOPLEVELS), 1);
    Ok(())
}

/// A fullscreen request is answered with the fullscreen state and the output's logical
/// size (the fixture's output is 1280x800 at scale 1); a maximize request with a configure,
/// and an unmaximize request with a configure without the maximized state, as xdg-shell
/// requires even of a window that was not maximized.
#[test]
fn fullscreen_and_maximize_requests_get_a_configure() -> TestResult {
    let mut fixture = Fixture::new()?;
    let mut client = fixture.connect()?;
    let toplevel = fixture.map_toplevel(&mut client)?;
    assert!(
        client.is_activated(toplevel),
        "configured as activated as it maps with the focus"
    );
    client.ack_configure_and_attach(toplevel)?;
    fixture.roundtrip(&mut client)?;
    assert!(!client.is_configured(toplevel), "every configure is acked");

    client.set_fullscreen(toplevel)?;
    fixture.roundtrip(&mut client)?;
    assert!(
        client.is_configured(toplevel),
        "set_fullscreen gets a configure"
    );
    let configure = client.last_configure(toplevel).expect("a configure");
    assert!(configure.fullscreen, "{configure:?}");
    assert_eq!(configure.size, (1280, 800), "the output's logical size");
    client.ack_configure_and_attach(toplevel)?;
    fixture.roundtrip(&mut client)?;

    client.set_maximized(toplevel)?;
    fixture.roundtrip(&mut client)?;
    assert!(
        client.is_configured(toplevel),
        "set_maximized gets a configure"
    );
    client.ack_configure_and_attach(toplevel)?;
    fixture.roundtrip(&mut client)?;

    client.unset_maximized(toplevel)?;
    fixture.roundtrip(&mut client)?;
    assert!(
        client.is_configured(toplevel),
        "unset_maximized gets a configure"
    );
    let configure = client.last_configure(toplevel).expect("a configure");
    assert!(!configure.maximized, "{configure:?}");
    Ok(())
}

#[test]
fn destroying_a_mapped_toplevel_returns_the_census_to_baseline() -> TestResult {
    let mut fixture = Fixture::new()?;
    let mut client = fixture.connect()?;
    let base = fixture.census();

    let toplevel = fixture.map_toplevel(&mut client)?;
    client.destroy_toplevel(toplevel)?;
    fixture.roundtrip(&mut client)?;

    assert!(fixture.state().windows().is_empty());
    assert_census_eq!(base, fixture.census());
    Ok(())
}

#[test]
fn destroying_only_the_toplevel_role_removes_the_window_but_keeps_the_surface() -> TestResult {
    let mut fixture = Fixture::new()?;
    let base = fixture.census();
    let mut client = fixture.connect()?;

    let toplevel = fixture.map_toplevel(&mut client)?;
    client.destroy_role(toplevel)?;
    fixture.roundtrip(&mut client)?;

    assert!(fixture.state().windows().is_empty());
    let census = fixture.census();
    assert_eq!(census.count(TOPLEVELS), 0);
    assert_eq!(census.count(SURFACES), 1);

    drop(client);
    fixture.settle(&mut [])?;
    assert_census_eq!(base, fixture.census());
    Ok(())
}

#[test]
fn a_retained_window_clone_does_not_keep_the_toplevel_counted() -> TestResult {
    let mut fixture = Fixture::new()?;
    let mut client = fixture.connect()?;
    let base = fixture.census();

    let toplevel = fixture.map_toplevel(&mut client)?;
    let retained = fixture
        .state()
        .windows()
        .iter()
        .map(|(_, record)| record.window().clone())
        .next()
        .expect("one toplevel is mapped");
    client.destroy_role(toplevel)?;
    fixture.roundtrip(&mut client)?;

    assert!(fixture.state().windows().is_empty());
    let census = fixture.census();
    assert_eq!(census.count(TOPLEVELS), 0);
    assert_eq!(census.count(SURFACES), 1);

    // The clone owns a handle to the wl_surface, which keeps its data alive past destruction.
    client.destroy_toplevel(toplevel)?;
    fixture.roundtrip(&mut client)?;
    let census = fixture.census();
    assert_eq!(census.count(TOPLEVELS), 0);
    assert_eq!(census.count(SURFACES), 1);

    drop(retained);
    assert_census_eq!(base, fixture.census());
    Ok(())
}

#[test]
fn disconnecting_a_client_with_a_mapped_toplevel_returns_the_census_to_baseline() -> TestResult {
    let mut fixture = Fixture::new()?;
    let base = fixture.census();

    let mut client = fixture.connect()?;
    fixture.map_toplevel(&mut client)?;
    drop(client);
    fixture.settle(&mut [])?;

    assert!(fixture.state().windows().is_empty());
    assert_census_eq!(base, fixture.census());
    Ok(())
}

#[test]
fn churn_of_destroys_and_disconnects_returns_the_census_to_baseline() -> TestResult {
    const RESIDENT_WINDOWS: usize = 3;

    let mut fixture = Fixture::new()?;
    let base = fixture.census();
    let mut resident = fixture.connect()?;
    // Mapped toplevels of the resident client, oldest first.
    let mut windows = VecDeque::new();
    // Resident surfaces whose role is destroyed but which are not destroyed yet.
    let mut roleless = VecDeque::new();
    let mut evictions = 0_usize;

    for i in 0..200 {
        match i % 4 {
            0 => {
                windows.push_back(fixture.map_toplevel(&mut resident)?);
                if windows.len() > RESIDENT_WINDOWS {
                    let oldest = windows.pop_front().expect("more windows than the limit");
                    if evictions.is_multiple_of(2) {
                        resident.destroy_toplevel(oldest)?;
                    } else {
                        resident.destroy_role(oldest)?;
                        roleless.push_back(oldest);
                    }
                    evictions += 1;
                }
                fixture.roundtrip(&mut resident)?;
            }
            1 => {
                let mut transient = fixture.connect()?;
                fixture.map_toplevel(&mut transient)?;
                drop(transient);
            }
            2 => {
                let mut transient = fixture.connect()?;
                transient.create_toplevel()?;
                fixture.roundtrip(&mut transient)?;
                drop(transient);
            }
            _ => {
                if let Some(surface) = roleless.pop_front() {
                    resident.destroy_toplevel(surface)?;
                    fixture.roundtrip(&mut resident)?;
                }
            }
        }
        fixture.settle(&mut [&mut resident])?;

        let census = fixture.census();
        let toplevels = windows.len() as u64;
        let surfaces = toplevels + roleless.len() as u64;
        assert_eq!(
            fixture.state().windows().len(),
            windows.len(),
            "windows after iteration {i}"
        );
        assert_eq!(census.count(CLIENTS), 1, "clients after iteration {i}");
        assert_eq!(
            census.count(TOPLEVELS),
            toplevels,
            "toplevels after iteration {i}"
        );
        assert_eq!(
            census.count(SURFACES),
            surfaces,
            "surfaces after iteration {i}"
        );
    }
    assert!(evictions > 2, "both eviction paths ran");
    drop(resident);
    fixture.settle(&mut [])?;

    assert!(fixture.state().windows().is_empty());
    assert_census_eq!(base, fixture.census());
    Ok(())
}

#[test]
fn census_detects_a_retained_surface_until_it_is_released() -> TestResult {
    let mut fixture = Fixture::new()?;
    let base = fixture.census();
    let mut client = fixture.connect()?;
    fixture.map_toplevel(&mut client)?;
    let retained: WlSurface = fixture
        .state()
        .windows()
        .iter()
        .find_map(|(_, record)| record.window().toplevel().map(|t| t.wl_surface().clone()))
        .expect("one toplevel is mapped");

    drop(client);
    fixture.settle(&mut [])?;
    let leaked: Vec<_> = base
        .diff(&fixture.census())
        .changes()
        .iter()
        .map(|change| (change.key, change.after.count))
        .collect();
    assert_eq!(leaked, vec![(SURFACES, 1)]);

    drop(retained);
    assert_census_eq!(base, fixture.census());
    Ok(())
}
