// SPDX-License-Identifier: GPL-3.0-or-later

use crate::testkit::client::{ClientToplevel, ConstraintLifetime, ShmContents, TestClient};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::BTN_LEFT;

fn entered() -> (Fixture, TestClient, ClientToplevel, u32) {
    let mut f = Fixture::new().unwrap();
    let mut c = f.connect().unwrap();
    assert_eq!(c.global_version("wp_pointer_warp_v1"), Some(1));
    let top = f.map_toplevel(&mut c).unwrap();
    c.create_relative_pointer().unwrap();
    f.pointer_at(10.0, 10.0);
    f.roundtrip(&mut c).unwrap();
    let serial = c.pointer_enter_serial().unwrap();
    (f, c, top, serial)
}

fn location(f: &Fixture) -> (f64, f64) {
    let p = f.state().pointer_location();
    (p.x(), p.y())
}

#[test]
fn a_warp_delivers_fractional_local_motion_without_relative_input() {
    let (mut f, mut c, _, _) = entered();
    let second = f.map_toplevel(&mut c).unwrap();
    f.pointer_at(50.0, 50.0);
    f.roundtrip(&mut c).unwrap();
    let serial = c.pointer_enter_serial().unwrap();
    c.warp_pointer(second, 10.25, 12.5, serial);
    f.roundtrip(&mut c).unwrap();
    assert_eq!(location(&f), (42.25, 44.5));
    assert_eq!(c.pointer_position(), Some((Some(second), (10.25, 12.5))));
    assert!(c.relative_motions().is_empty());
}

#[test]
fn invalid_warps_do_not_clamp_or_send_motion() {
    let (mut f, mut c, top, old) = entered();
    c.set_input_region(top, [0, 0, 64, 48], &[[20, 20, 10, 10]])
        .unwrap();
    c.commit(top).unwrap();
    f.pointer_at(90.0, 70.0);
    f.pointer_at(10.0, 10.0);
    f.roundtrip(&mut c).unwrap();
    let serial = c.pointer_enter_serial().unwrap();
    assert_ne!(serial, old);
    let before = c.seat_events().len();
    c.warp_pointer(top, 15.0, 12.0, old);
    for (x, y) in [(-0.25, 4.0), (64.0, 4.0), (1.0, 48.0), (21.0, 21.0)] {
        c.warp_pointer(top, x, y, serial);
    }
    f.roundtrip(&mut c).unwrap();
    assert_eq!(location(&f), (10.0, 10.0));
    assert_eq!(c.seat_events().len(), before);
}

#[test]
fn even_the_current_serial_does_not_authorize_another_client() {
    let (mut f, mut c, top, _) = entered();
    let mut other = f.connect().unwrap();
    f.map_toplevel(&mut other).unwrap();
    f.pointer_at(50.0, 50.0);
    f.roundtrip(&mut other).unwrap();
    c.warp_pointer(top, 5.0, 5.0, other.pointer_enter_serial().unwrap());
    f.roundtrip(&mut c).unwrap();
    assert_eq!(location(&f), (50.0, 50.0));
}

#[test]
fn an_enter_authorizes_a_visible_child_but_not_the_covered_parent() {
    let (mut f, mut c, top, serial) = entered();
    let child = c.create_subsurface(top, (20, 16)).unwrap();
    c.attach_subsurface_shm(child, ShmContents::Zero).unwrap();
    c.commit(top).unwrap();
    c.warp_pointer(top, 24.0, 20.0, serial);
    f.roundtrip(&mut c).unwrap();
    assert_eq!(location(&f), (10.0, 10.0));
    c.warp_pointer(child, 4.5, 6.0, serial);
    f.roundtrip(&mut c).unwrap();
    assert_eq!(location(&f), (24.5, 22.0));
    assert_eq!(c.pointer_focus(), Some(child.into()));
    assert_eq!(c.pointer_position(), Some((None, (4.5, 6.0))));
}

#[test]
fn a_tilted_surface_warps_to_the_displayed_point() {
    let (mut f, mut c, top, _) = entered();
    let id = f.state().windows().focus().unwrap();
    let tilt = crate::fx::Tilt::default().rotated(0.8, -0.3);
    f.state_mut().fx_mut().set_tilt(id, tilt);
    f.pointer_at(32.0, 24.0);
    f.roundtrip(&mut c).unwrap();
    let serial = c.pointer_enter_serial().unwrap();
    let output = f.output_id();
    let scene = f.state_mut().scene_for(output);
    let plane = scene.windows[0].visual.as_ref().unwrap().projection();
    let expected = plane.map(koke_geom::Point::new(12.5, 14.0)).unwrap();
    c.warp_pointer(top, 12.5, 14.0, serial);
    f.roundtrip(&mut c).unwrap();
    assert_eq!(location(&f), (expected.x(), expected.y()));
    let (_, (x, y)) = c.pointer_position().unwrap();
    assert!((x - 12.5).abs() <= 1.0 / 256.0 && (y - 14.0).abs() <= 1.0 / 256.0);
}

#[test]
fn a_warp_to_a_turned_child_round_trips_through_the_frame_center() {
    let (mut f, mut c, top, serial) = entered();
    let id = f.state().windows().focus().unwrap();
    f.state_mut()
        .fx_mut()
        .set_rotation(id, std::f64::consts::FRAC_PI_2);
    let child = c.create_subsurface(top, (20, 16)).unwrap();
    // Keep the child inside the frame so its commit does not change the pivot.
    c.attach_subsurface_shm(
        child,
        ShmContents::White {
            width: 16,
            height: 16,
        },
    )
    .unwrap();
    c.commit(top).unwrap();
    f.roundtrip(&mut c).unwrap();
    assert_eq!(c.pointer_enter_serial().unwrap(), serial);
    c.warp_pointer(child, 4.5, 6.0, serial);
    f.roundtrip(&mut c).unwrap();
    assert_eq!(location(&f), (34.0, 16.5));
    assert_eq!(c.pointer_focus(), Some(child.into()));
    assert_eq!(c.pointer_position(), Some((None, (4.5, 6.0))));
}

#[test]
fn a_click_grab_can_return_from_outside_only_to_its_own_surface() {
    let (mut f, mut c, top, _) = entered();
    let second = f.map_toplevel(&mut c).unwrap();
    f.button(BTN_LEFT, true);
    f.pointer_at(100.0, 80.0);
    f.roundtrip(&mut c).unwrap();
    let serial = c.pointer_enter_serial().unwrap();
    c.warp_pointer(second, 30.0, 30.0, serial);
    f.roundtrip(&mut c).unwrap();
    assert_eq!(location(&f), (100.0, 80.0));
    c.warp_pointer(top, 8.0, 9.0, serial);
    f.roundtrip(&mut c).unwrap();
    assert_eq!(location(&f), (8.0, 9.0));
    f.button(BTN_LEFT, false);
}

#[test]
fn a_warp_cannot_escape_a_lock_or_confinement() {
    for lock in [true, false] {
        let (mut f, mut c, top, serial) = entered();
        if lock {
            c.lock_pointer(top, None, ConstraintLifetime::Persistent)
                .unwrap();
        } else {
            c.confine_pointer(top, Some([0, 0, 16, 16]), ConstraintLifetime::Persistent)
                .unwrap();
        }
        f.roundtrip(&mut c).unwrap();
        f.pointer_by(1.0, 0.0);
        let before = location(&f);
        c.warp_pointer(top, 40.0, 40.0, serial);
        f.roundtrip(&mut c).unwrap();
        assert_eq!(location(&f), before);
    }
}
