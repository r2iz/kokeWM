// SPDX-License-Identifier: GPL-3.0-or-later
//! The globals kokeWM advertises, as clients see them.

use std::error::Error;

use kokewm_core::testkit::fixture::Fixture;
use smithay::backend::allocator::{Fourcc, Modifier};

type TestResult = Result<(), Box<dyn Error>>;

#[test]
fn globals_satisfy_foot_and_gtk4_requirements() -> TestResult {
    let mut fixture = Fixture::new()?;
    let mut client = fixture.connect()?;

    for (interface, min_version) in [
        ("wl_compositor", 4),
        ("wl_subcompositor", 1),
        ("wl_shm", 1),
        ("xdg_wm_base", 1),
        ("wl_seat", 5),
        ("wl_data_device_manager", 3),
        ("wl_output", 1),
        ("zxdg_output_manager_v1", 1),
        ("zwp_linux_dmabuf_v1", 4),
        ("wp_fractional_scale_manager_v1", 1),
        ("wp_viewporter", 1),
        ("wp_tearing_control_manager_v1", 1),
        ("wp_pointer_warp_v1", 1),
        ("wp_single_pixel_buffer_manager_v1", 1),
        ("xdg_wm_dialog_v1", 1),
        ("xdg_toplevel_tag_manager_v1", 1),
        ("xdg_system_bell_v1", 1),
        ("xdg_toplevel_drag_manager_v1", 1),
        ("ext_background_effect_manager_v1", 1),
        ("org_kde_kwin_blur_manager", 1),
    ] {
        let version = client
            .global_version(interface)
            .ok_or_else(|| format!("{interface} is not advertised"))?;
        assert!(version >= min_version, "{interface} v{version}");
    }
    assert_eq!(
        client.global_version("wl_compositor"),
        Some(6),
        "preferred_buffer_scale and preferred_buffer_transform (m2-plan A13)"
    );

    assert_eq!(
        client.seat_capabilities(),
        Some(3),
        "the seat has a pointer (1) and a keyboard (2)"
    );
    client.create_data_device()?;
    fixture.roundtrip(&mut client)?;
    Ok(())
}

#[test]
fn dmabuf_feedback_has_no_scanout_tranche_and_has_xrgb8888() -> TestResult {
    let mut fixture = Fixture::new()?;
    let mut client = fixture.connect()?;

    client.request_dmabuf_feedback()?;
    fixture.roundtrip(&mut client)?;

    let feedback = client.dmabuf_feedback().ok_or("no dmabuf feedback")?;
    assert_eq!(feedback.main_device, fixture.dmabuf_main_device());
    assert!(!feedback.tranches.is_empty());
    for tranche in &feedback.tranches {
        assert!(!tranche.scanout, "{tranche:?}");
        assert_eq!(tranche.target_device, feedback.main_device);
    }
    let xrgb8888_linear = (Fourcc::Xrgb8888 as u32, u64::from(Modifier::Linear));
    assert!(
        feedback
            .tranches
            .iter()
            .any(|t| t.formats.contains(&xrgb8888_linear)),
        "{feedback:?}"
    );
    Ok(())
}

#[test]
fn tearing_control_v1_request_inventory_matches_the_dispatchers() {
    use smithay::reexports::wayland_server::Resource;
    use wayland_protocols::wp::tearing_control::v1::server::{
        wp_tearing_control_manager_v1::WpTearingControlManagerV1,
        wp_tearing_control_v1::WpTearingControlV1,
    };

    for (interface, requests) in [
        (
            WpTearingControlManagerV1::interface(),
            ["destroy", "get_tearing_control"],
        ),
        (
            WpTearingControlV1::interface(),
            ["set_presentation_hint", "destroy"],
        ),
    ] {
        assert_eq!(interface.version, 1);
        assert!(interface.events.is_empty());
        let names: Vec<_> = interface.requests.iter().map(|r| r.name).collect();
        assert_eq!(names, requests, "{}", interface.name);
    }
}

#[test]
fn the_blur_protocols_request_inventory_matches_the_dispatchers() {
    use smithay::reexports::wayland_server::Resource;
    use wayland_protocols::ext::background_effect::v1::server::{
        ext_background_effect_manager_v1::ExtBackgroundEffectManagerV1,
        ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1,
    };
    use wayland_protocols_plasma::blur::server::{
        org_kde_kwin_blur::OrgKdeKwinBlur, org_kde_kwin_blur_manager::OrgKdeKwinBlurManager,
    };

    let inventory: [(_, &[&str], &[&str]); 4] = [
        (
            ExtBackgroundEffectManagerV1::interface(),
            &["destroy", "get_background_effect"],
            &["capabilities"],
        ),
        (
            ExtBackgroundEffectSurfaceV1::interface(),
            &["destroy", "set_blur_region"],
            &[],
        ),
        (
            OrgKdeKwinBlurManager::interface(),
            &["create", "unset"],
            &[],
        ),
        (
            OrgKdeKwinBlur::interface(),
            &["commit", "set_region", "release"],
            &[],
        ),
    ];
    for (interface, requests, events) in inventory {
        assert_eq!(interface.version, 1);
        let names: Vec<_> = interface.requests.iter().map(|r| r.name).collect();
        assert_eq!(names, requests, "{}", interface.name);
        let names: Vec<_> = interface.events.iter().map(|e| e.name).collect();
        assert_eq!(names, events, "{}", interface.name);
    }
}
