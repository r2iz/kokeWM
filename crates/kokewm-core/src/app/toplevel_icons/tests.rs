// SPDX-License-Identifier: GPL-3.0-or-later
use std::sync::Arc;

use smithay::reexports::wayland_server::Resource;
use wayland_client::protocol::wl_shm::Format;

use crate::testkit::fixture::Fixture;

#[test]
fn exhausting_a_clients_snapshot_budget_preserves_the_last_accepted_icon() {
    let mut fixture = Fixture::new().unwrap();
    let mut client = fixture.connect().unwrap();
    let top = fixture.map_toplevel(&mut client).unwrap();
    let buffer = [(1, 1, Format::Xrgb8888, [1, 2, 3, 4])];
    let active = |fixture: &Fixture| {
        let (_, record) = fixture.state().windows.iter().next().unwrap();
        super::committed_icon(record.window().toplevel().unwrap())
    };

    client.set_toplevel_icon(top, None, &buffer).unwrap();
    client.commit(top).unwrap();
    fixture.roundtrip(&mut client).unwrap();
    let initial = active(&fixture).unwrap();

    let state = fixture.state();
    let (_, record) = state.windows.iter().next().unwrap();
    let id = record
        .window()
        .toplevel()
        .unwrap()
        .xdg_toplevel()
        .client()
        .unwrap()
        .id();
    let bytes = 4 * 1024 * 1024 - initial.buffers[0].bitmap.rgba.len() - 3;
    let _reservation = state
        .ui_paint
        .icons
        .protocol_budget()
        .reserve(&id, bytes)
        .unwrap();

    client.set_toplevel_icon(top, Some("new"), &buffer).unwrap();
    client.commit(top).unwrap();
    fixture.roundtrip(&mut client).unwrap();
    assert!(Arc::ptr_eq(&initial, &active(&fixture).unwrap()));

    client.set_toplevel_icon(top, Some("ok"), &[]).unwrap();
    client.set_toplevel_icon(top, Some("new"), &buffer).unwrap();
    client.commit(top).unwrap();
    fixture.roundtrip(&mut client).unwrap();
    assert_eq!(active(&fixture).unwrap().name.as_deref(), Some("ok"));

    client.clear_toplevel_icon(top).unwrap();
    client.commit(top).unwrap();
    fixture.roundtrip(&mut client).unwrap();
    assert!(active(&fixture).is_none());
}

#[test]
fn invalid_candidates_do_not_consume_the_copy_limit_or_remain_in_smithay() {
    let mut fixture = Fixture::new().unwrap();
    let mut client = fixture.connect().unwrap();
    let top = fixture.map_toplevel(&mut client).unwrap();
    let mut buffers: Vec<_> = (1..=16)
        .map(|scale| (257, scale, Format::Xrgb8888, [1, 2, 3, 4]))
        .collect();
    buffers.push((16, 1, Format::Xrgb8888, [1, 2, 3, 4]));
    client
        .set_toplevel_icon(top, Some("demo"), &buffers)
        .unwrap();
    fixture.roundtrip(&mut client).unwrap();

    let toplevel = fixture
        .state()
        .windows
        .iter()
        .next()
        .unwrap()
        .1
        .window()
        .toplevel()
        .unwrap();
    super::with_states(toplevel.wl_surface(), |states| {
        let mut cached = states.cached_state.get::<super::ToplevelIconCachedState>();
        assert!(cached.pending().buffers().is_empty());
        assert!(cached.pending().icon_name().is_none());
    });

    client.commit(top).unwrap();
    fixture.roundtrip(&mut client).unwrap();
    let toplevel = fixture
        .state()
        .windows
        .iter()
        .next()
        .unwrap()
        .1
        .window()
        .toplevel()
        .unwrap();
    let icon = super::committed_icon(toplevel).unwrap();
    assert_eq!(icon.buffers.len(), 1);
}

#[test]
fn a_single_icon_stays_within_its_snapshot_byte_limit() {
    let mut fixture = Fixture::new().unwrap();
    let mut client = fixture.connect().unwrap();
    let top = fixture.map_toplevel(&mut client).unwrap();
    let buffers: Vec<_> = (1..=6)
        .map(|scale| (256, scale, Format::Xrgb8888, [1, 2, 3, 4]))
        .collect();
    client.set_toplevel_icon(top, None, &buffers).unwrap();
    client.commit(top).unwrap();
    fixture.roundtrip(&mut client).unwrap();

    let toplevel = fixture
        .state()
        .windows
        .iter()
        .next()
        .unwrap()
        .1
        .window()
        .toplevel()
        .unwrap();
    let icon = super::committed_icon(toplevel).unwrap();
    assert_eq!(icon.buffers.len(), 4);

    client
        .set_toplevel_icon(top, Some(&"a".repeat(252)), &buffers)
        .unwrap();
    client.commit(top).unwrap();
    fixture.roundtrip(&mut client).unwrap();
    let toplevel = fixture
        .state()
        .windows
        .iter()
        .next()
        .unwrap()
        .1
        .window()
        .toplevel()
        .unwrap();
    let icon = super::committed_icon(toplevel).unwrap();
    assert!(icon.name.is_none());
    assert_eq!(icon.buffers.len(), 4);
}

#[test]
fn icon_data_is_owned_at_set_icon_and_applied_at_commit() {
    let mut fixture = Fixture::new().unwrap();
    let mut client = fixture.connect().unwrap();
    let top = fixture.map_toplevel(&mut client).unwrap();
    assert_eq!(client.toplevel_icon_sizes(), [16, 24, 32, 48, 64]);
    let active = |fixture: &Fixture| {
        let state = fixture.state();
        let (_, record) = state.windows.iter().next().unwrap();
        super::committed_icon(record.window().toplevel().unwrap())
    };

    client
        .set_toplevel_icon(
            top,
            Some("example"),
            &[
                (1, 1, Format::Argb8888, [240, 5, 20, 10]),
                (2, 2, Format::Xrgb8888, [3, 4, 5, 0]),
                (3, 3, Format::Argb8888, [9, 8, 7, 0]),
                (257, 1, Format::Xrgb8888, [1, 2, 3, 4]),
            ],
        )
        .unwrap();
    fixture.roundtrip(&mut client).unwrap();
    assert!(active(&fixture).is_none(), "set_icon is double buffered");

    client.commit(top).unwrap();
    fixture.roundtrip(&mut client).unwrap();
    let icon = active(&fixture).expect("the icon survives destruction of the icon and buffers");
    assert_eq!(icon.name.as_deref(), Some("example"));
    assert_eq!(icon.buffers.len(), 3);
    assert_eq!(icon.buffers[0].bitmap.rgba, [10, 5, 10, 10]);
    assert_eq!(icon.buffers[1].bitmap.rgba, [5, 4, 3, 255].repeat(4));
    assert_eq!(icon.buffers[1].scale, 2);
    assert_eq!(icon.buffers[2].bitmap.rgba, [0; 36]);

    let id = fixture.state().windows.iter().next().unwrap().0;
    assert!(fixture.state().ui_paint.icons.follows(id));
    client.unmap(top).unwrap();
    fixture.roundtrip(&mut client).unwrap();
    assert!(!fixture.state().ui_paint.icons.follows(id));
    assert!(
        active(&fixture).is_some(),
        "the committed icon belongs to the role"
    );
    client.ack_configure_and_attach(top).unwrap();
    fixture.roundtrip(&mut client).unwrap();
    assert!(
        fixture.state().ui_paint.icons.follows(id),
        "remap resolves the same committed icon"
    );

    client.set_toplevel_icon(top, None, &[]).unwrap();
    client.commit(top).unwrap();
    fixture.roundtrip(&mut client).unwrap();
    assert!(active(&fixture).is_none(), "an empty icon resets the input");

    client.set_toplevel_icon(top, Some("example"), &[]).unwrap();
    client.commit(top).unwrap();
    fixture.roundtrip(&mut client).unwrap();
    assert!(active(&fixture).is_some());
    client.clear_toplevel_icon(top).unwrap();
    client.commit(top).unwrap();
    fixture.roundtrip(&mut client).unwrap();
    assert!(active(&fixture).is_none(), "a null icon resets the input");
}
