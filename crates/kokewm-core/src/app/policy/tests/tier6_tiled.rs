// SPDX-License-Identifier: GPL-3.0-or-later
//! The tiled edges a host says: a manage reply's go out with the initial configure, and
//! `SetTiled` applies, in a session of the sixth stage alone; below it, kokeWM leaves the
//! reply's out and refuses the command.

use koke_policy::contract::{Command, ManageReply, Reply, RequestKind, Size, TiledEdges};

use super::{Hosted, placed};
use crate::app::policy::remote::RemoteLimits;
use crate::testkit::fixture::Fixture;

const LEFT_COLUMN: TiledEdges = TiledEdges {
    top: true,
    bottom: true,
    left: true,
    right: false,
};

/// A new window placed with `LEFT_COLUMN` at 640x800 by a host of `version`: what its
/// initial configure tells ([left, right, top, bottom]) and its size.
fn initial_configure(version: u32) -> ([bool; 4], (i32, i32), Hosted) {
    let mut hosted = Hosted::speaking(
        Fixture::new().expect("a fixture"),
        RemoteLimits::default(),
        version,
    );
    let mut client = hosted.fixture.connect().expect("a client");
    let toplevel = client.create_toplevel().expect("a toplevel");
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    let request = hosted.request();
    assert!(matches!(request.kind, RequestKind::Manage { .. }));
    let Reply::Manage(reply) = placed(0.0, 0.0) else {
        unreachable!("a manage reply")
    };
    hosted.answer(
        &request,
        Reply::Manage(ManageReply {
            size: Some(Size {
                width: 640.0,
                height: 800.0,
            }),
            tiled: LEFT_COLUMN,
            ..reply
        }),
    );
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.configures(toplevel).len(),
        1,
        "one initial configure"
    );
    let size = client.configures(toplevel)[0].1.size;
    (client.tiled(toplevel), size, hosted)
}

#[test]
fn the_initial_configure_tells_a_stage_six_manage_replys_edges() {
    let (tiled, size, _) = initial_configure(6);
    assert_eq!(tiled, [true, false, true, true]);
    assert_eq!(size, (640, 800));
}

#[test]
fn a_stage_five_manage_reply_has_no_edges() {
    let (tiled, size, _) = initial_configure(5);
    assert_eq!(tiled, [false; 4]);
    assert_eq!(size, (640, 800), "the rest of the reply applies");
}

#[test]
fn set_tiled_applies_from_the_sixth_stage_alone() {
    for version in [5, 6] {
        let mut hosted = Hosted::speaking(
            Fixture::new().expect("a fixture"),
            RemoteLimits::default(),
            version,
        );
        let mut client = hosted.fixture.connect().expect("a client");
        let toplevel = hosted.map_placed(&mut client, 0.0, 0.0);
        let id = hosted.corners()[0].0;
        let before = client.configures(toplevel).len();

        hosted.send(vec![Command::SetTiled {
            id: crate::app::policy::bridge::policy_window(id),
            edges: TiledEdges::ALL,
        }]);
        hosted.fixture.roundtrip(&mut client).expect("a roundtrip");

        let told = client.configures(toplevel).len() - before;
        if version == 6 {
            assert_eq!(told, 1);
            assert_eq!(client.tiled(toplevel), [true; 4]);
        } else {
            assert_eq!(told, 0, "refused below the sixth stage");
            assert_eq!(client.tiled(toplevel), [false; 4]);
        }
    }
}
