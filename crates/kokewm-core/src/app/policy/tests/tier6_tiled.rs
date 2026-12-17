// SPDX-License-Identifier: GPL-3.0-or-later
//! The tiled edges a host says: a manage reply's go out with the initial configure, and
//! `SetTiled` applies, in a session of the sixth stage alone; below it, kokeWM leaves the
//! reply's out and refuses the command. A decoration whose insets follow the edges sizes the
//! client inside the insets of the edges it is told.

use koke_policy::contract::ui::{
    UiAtom, UiContent, UiDecoration, UiInsets, UiInsetsCase, UiMask, UiNode, UiNodeId, UiSlotKind,
    UiStateAtom, UiStateSpace,
};
use koke_policy::contract::{
    Command, DecorationMode, ManageReply, PolicyWindowId, Rect, Reply, RequestKind, Size,
    TiledEdges, UiDeclare, UiSlotId,
};

use super::{Hosted, placed};
use crate::app::policy::bridge::policy_window;
use crate::app::policy::remote::RemoteLimits;
use crate::app::ui::test_support::node;
use crate::testkit::client::{
    ClientToplevel, DecorationMode as ClientDecoration, ShmContents, TestClient,
};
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
fn a_manage_reply_below_the_sixth_stage_has_no_edges() {
    for version in 2..=5 {
        let (tiled, size, _) = initial_configure(version);
        assert_eq!(tiled, [false; 4], "stage {version}");
        assert_eq!(
            size,
            (640, 800),
            "stage {version}: the rest of the reply applies"
        );
    }
}

#[test]
fn set_tiled_applies_from_the_sixth_stage_alone() {
    for version in 2..=6 {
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
            assert_eq!(told, 0, "stage {version}: refused below the sixth stage");
            assert_eq!(client.tiled(toplevel), [false; 4], "stage {version}");
        }
    }
}

/// A frame 6 px wide at the left and right, none at an edge the window is tiled at.
fn side_frame() -> UiDecoration {
    let sides = |left: u32, right: u32| UiInsets {
        top: 0,
        right,
        bottom: 0,
        left,
    };
    UiDecoration {
        window_match: None,
        insets: Some(sides(6, 6)),
        root: UiNode {
            children: vec![node(2, UiContent::ClientArea)],
            ..UiNode::new(UiNodeId(1))
        },
        space: Some(UiStateSpace {
            atoms: vec![
                UiAtom::State(UiStateAtom::SnappedLeft),
                UiAtom::State(UiStateAtom::SnappedRight),
            ],
        }),
        insets_cases: vec![
            UiInsetsCase {
                when: UiMask::of([1]),
                insets: sides(0, 6),
            },
            UiInsetsCase {
                when: UiMask::of([2]),
                insets: sides(6, 0),
            },
            UiInsetsCase {
                when: UiMask::of([3]),
                insets: sides(0, 0),
            },
        ],
        default_package: false,
        rebuild_on: None,
    }
}

/// A host of the sixth stage that declared [`side_frame`], and a toplevel of its client that
/// asks for server-side decorations, its initial commit made and its placement asked for.
fn decorated_toplevel() -> (Hosted, TestClient, ClientToplevel) {
    let mut hosted = Hosted::speaking(
        Fixture::new().expect("a fixture"),
        RemoteLimits::default(),
        6,
    );
    hosted.send(vec![Command::UiDeclare(Box::new(UiDeclare {
        slot: UiSlotId(1),
        kind: Some(UiSlotKind::Decoration(side_frame())),
        revision: 1,
    }))]);
    let mut client = hosted.fixture.connect().expect("a client");
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client
        .decorate(toplevel, Some(ClientDecoration::Server))
        .expect("a decoration");
    client.commit(toplevel).expect("the initial commit");
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    (hosted, client, toplevel)
}

/// [`decorated_toplevel`] placed at the origin, its frame 640x800, tiled at `tiled`.
fn place_decorated(hosted: &mut Hosted, client: &mut TestClient, tiled: TiledEdges) {
    place_decorated_at(
        hosted,
        client,
        tiled,
        Some(Size {
            width: 640.0,
            height: 800.0,
        }),
    );
}

/// [`place_decorated`] at `size` (`None`: the client chooses).
fn place_decorated_at(
    hosted: &mut Hosted,
    client: &mut TestClient,
    tiled: TiledEdges,
    size: Option<Size>,
) {
    let request = hosted.request();
    assert!(matches!(request.kind, RequestKind::Manage { .. }));
    let Reply::Manage(reply) = placed(0.0, 0.0) else {
        unreachable!("a manage reply")
    };
    hosted.answer(
        &request,
        Reply::Manage(ManageReply {
            size,
            decoration: DecorationMode::Server,
            tiled,
            ..reply
        }),
    );
    hosted.fixture.roundtrip(client).expect("a roundtrip");
}

/// Lets `client` answer its latest configure at its size, and draw.
fn take_latest(hosted: &mut Hosted, client: &mut TestClient, toplevel: ClientToplevel) {
    let (serial, configure) = *client.configures(toplevel).last().expect("a configure");
    let (width, height) = configure.size;
    client.ack_configure(toplevel, serial).expect("acked");
    client
        .attach_shm(toplevel, ShmContents::SizedPattern { width, height })
        .expect("committed");
    hosted.fixture.settle(&mut [client]).expect("settled");
}

/// The initial configure asks for the frame inside the insets of the edges it tells.
#[test]
fn a_manage_replys_edges_size_the_initial_configure_inside_their_insets() {
    for (tiled, width) in [
        (TiledEdges::ALL, 640),
        (LEFT_COLUMN, 634),
        (TiledEdges::NONE, 628),
    ] {
        let (mut hosted, mut client, toplevel) = decorated_toplevel();
        place_decorated(&mut hosted, &mut client, tiled);
        let configures = client.configures(toplevel);
        assert_eq!(configures.len(), 1, "{tiled:?}");
        assert_eq!(configures[0].1.size, (width, 800), "{tiled:?}");
    }
}

/// A mapped decorated window, its frame 640x800 at the origin, not tiled.
fn mapped_decorated() -> (Hosted, TestClient, ClientToplevel, PolicyWindowId) {
    let (mut hosted, mut client, toplevel) = decorated_toplevel();
    place_decorated(&mut hosted, &mut client, TiledEdges::NONE);
    take_latest(&mut hosted, &mut client, toplevel);
    let (id, _) = hosted.corners()[0];
    assert_eq!(
        hosted
            .fixture
            .state()
            .windows()
            .rect(id)
            .map(|r| r.size().w()),
        Some(640.0)
    );
    (hosted, client, toplevel, policy_window(id))
}

/// `SetTiled` alone keeps the window's frame: the client is asked for it inside the insets
/// of the new edges, in the configure that tells them.
#[test]
fn set_tiled_alone_asks_for_the_frame_inside_the_new_insets() {
    let (mut hosted, mut client, toplevel, id) = mapped_decorated();
    let before = client.configures(toplevel).len();

    hosted.send(vec![Command::SetTiled {
        id,
        edges: TiledEdges::ALL,
    }]);
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    let configures = client.configures(toplevel);
    assert_eq!(configures.len(), before + 1, "one configure");
    assert_eq!(configures[before].1.size, (640, 800));
    assert_eq!(client.tiled(toplevel), [true; 4]);
    take_latest(&mut hosted, &mut client, toplevel);
    let (window, _) = hosted.corners()[0];
    assert_eq!(
        hosted
            .fixture
            .state()
            .windows()
            .rect(window)
            .map(|r| r.size().w()),
        Some(640.0),
        "the same frame"
    );

    hosted.send(vec![Command::SetTiled {
        id,
        edges: TiledEdges::NONE,
    }]);
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.configures(toplevel).last().map(|c| c.1.size),
        Some((628, 800))
    );
}

/// `SetTiled` and a place of the frame the window has: one configure, of the size inside the
/// new edges' insets, and the place waits for it.
#[test]
fn set_tiled_with_a_place_of_the_same_frame_asks_for_it_inside_the_new_insets() {
    let (mut hosted, mut client, toplevel, id) = mapped_decorated();
    let before = client.configures(toplevel).len();

    hosted.send(vec![
        Command::Place {
            id,
            rect: Rect {
                x: 10.0,
                y: 0.0,
                width: 640.0,
                height: 800.0,
            },
            transition: None,
        },
        Command::SetTiled {
            id,
            edges: TiledEdges::ALL,
        },
    ]);
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    let configures = client.configures(toplevel);
    assert_eq!(
        configures.len(),
        before + 1,
        "one configure: {configures:?}"
    );
    assert_eq!(configures[before].1.size, (640, 800));
    assert_eq!(client.tiled(toplevel), [true; 4]);

    take_latest(&mut hosted, &mut client, toplevel);
    let (window, corner) = hosted.corners()[0];
    assert_eq!((corner.x(), corner.y()), (10.0, 0.0));
    assert_eq!(
        hosted
            .fixture
            .state()
            .windows()
            .rect(window)
            .map(|r| r.size().w()),
        Some(640.0)
    );
}

/// A window whose client chose its size (628x800 in a 640x800 frame): `SetTiled` alone
/// keeps the frame it has, asking for it inside the new insets.
#[test]
fn set_tiled_alone_keeps_the_frame_of_a_window_its_client_sized() {
    let (mut hosted, mut client, toplevel) = decorated_toplevel();
    place_decorated_at(&mut hosted, &mut client, TiledEdges::NONE, None);
    let (serial, configure) = *client.configures(toplevel).last().expect("a configure");
    assert_eq!(configure.size, (0, 0), "the client chooses");
    client.ack_configure(toplevel, serial).expect("acked");
    client
        .attach_shm(
            toplevel,
            ShmContents::SizedPattern {
                width: 628,
                height: 800,
            },
        )
        .expect("committed");
    hosted.fixture.settle(&mut [&mut client]).expect("settled");
    let (window, _) = hosted.corners()[0];
    let width = |hosted: &Hosted| {
        hosted
            .fixture
            .state()
            .windows()
            .rect(window)
            .map(|r| r.size().w())
    };
    assert_eq!(width(&hosted), Some(640.0));
    let before = client.configures(toplevel).len();

    hosted.send(vec![Command::SetTiled {
        id: policy_window(window),
        edges: TiledEdges::ALL,
    }]);
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    let configures = client.configures(toplevel);
    assert_eq!(configures.len(), before + 1, "one configure");
    assert_eq!(configures[before].1.size, (640, 800), "the frame it has");
    take_latest(&mut hosted, &mut client, toplevel);
    assert_eq!(width(&hosted), Some(640.0));
}

/// How the client of [`two_places_of_the_same_frame`] takes the first batch's configure.
#[derive(Clone, Copy, Debug)]
enum Answer {
    /// Not at all: it answers the latest configure after both batches.
    Late,
    /// It acks it before the second batch, and commits after.
    AckedFirst,
    /// Never: the batches time out.
    Never,
}

/// Two batches of a place of the frame the window has and `SetTiled`, at x = 10 and then
/// x = 30, the client answering as `answer` says: the later batch's place takes the place of
/// the older's, and the window ends where the later batch put it, whichever way; an older
/// batch's place never takes it back from a newer one.
fn two_places_of_the_same_frame(answer: Answer) {
    let (mut hosted, mut client, toplevel, id) = mapped_decorated();
    let batch = |x: f64| {
        vec![
            Command::Place {
                id,
                rect: Rect {
                    x,
                    y: 0.0,
                    width: 640.0,
                    height: 800.0,
                },
                transition: None,
            },
            Command::SetTiled {
                id,
                edges: TiledEdges::ALL,
            },
        ]
    };
    hosted.send(batch(10.0));
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    if let Answer::AckedFirst = answer {
        let (serial, _) = *client.configures(toplevel).last().expect("a configure");
        client.ack_configure(toplevel, serial).expect("acked");
        hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    }
    hosted.send(batch(30.0));
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    let x = |hosted: &Hosted| hosted.corners()[0].1.x();
    match answer {
        Answer::Late => take_latest(&mut hosted, &mut client, toplevel),
        Answer::AckedFirst => {
            client
                .attach_shm(
                    toplevel,
                    ShmContents::SizedPattern {
                        width: 640,
                        height: 800,
                    },
                )
                .expect("committed");
            hosted.fixture.settle(&mut [&mut client]).expect("settled");
            assert_eq!(
                x(&hosted),
                0.0,
                "{answer:?}: the older batch's place gave way to the newer"
            );
            assert!(
                hosted.fixture.state().txn_deadline().is_some(),
                "{answer:?}: the newer batch waits for its configure"
            );
            take_latest(&mut hosted, &mut client, toplevel);
        }
        Answer::Never => {
            while let Some(deadline) = hosted.fixture.state().txn_deadline() {
                hosted.fixture.state_mut().apply_due_batches(deadline);
            }
        }
    }
    assert_eq!(x(&hosted), 30.0, "{answer:?}");
    assert_eq!(
        hosted.fixture.state().txn_deadline(),
        None,
        "{answer:?}: nothing waits"
    );
}

#[test]
fn an_older_batchs_place_never_takes_a_window_back_from_a_newer_one_of_its_frame() {
    for answer in [Answer::Late, Answer::AckedFirst, Answer::Never] {
        two_places_of_the_same_frame(answer);
    }
}

/// [`mapped_decorated`] (window A, 640x800 at the origin) and a window B of the same client,
/// mapped at (700, 0): the host's ids of both and B's toplevel.
fn two_mapped() -> (Hosted, TestClient, [ClientToplevel; 2], [PolicyWindowId; 2]) {
    let (mut hosted, mut client, a_toplevel, a) = mapped_decorated();
    let b_toplevel = hosted.map_placed(&mut client, 700.0, 0.0);
    let b = hosted
        .corners()
        .into_iter()
        .map(|(id, _)| policy_window(id))
        .find(|&id| id != a)
        .expect("window B");
    (hosted, client, [a_toplevel, b_toplevel], [a, b])
}

/// A's place at `x`, of the frame it has, with `SetTiled(ALL)`.
fn place_a(a: PolicyWindowId, x: f64) -> Vec<Command> {
    vec![
        Command::Place {
            id: a,
            rect: Rect {
                x,
                y: 0.0,
                width: 640.0,
                height: 800.0,
            },
            transition: None,
        },
        Command::SetTiled {
            id: a,
            edges: TiledEdges::ALL,
        },
    ]
}

/// B's place with a new size: the batch waits for B too.
fn resize_b(b: PolicyWindowId) -> Command {
    Command::Place {
        id: b,
        rect: Rect {
            x: 700.0,
            y: 0.0,
            width: 500.0,
            height: 400.0,
        },
        transition: None,
    }
}

/// Where window `id`'s frame is now (its x).
fn x_of(hosted: &Hosted, id: PolicyWindowId) -> f64 {
    hosted
        .corners()
        .into_iter()
        .find(|&(w, _)| policy_window(w) == id)
        .map(|(_, at)| at.x())
        .expect("mapped")
}

/// B, which an older batch waits for, ends it: by its commit, or the batch's timeout.
fn end_b(hosted: &mut Hosted, client: &mut TestClient, b: ClientToplevel, commits: bool) {
    if commits {
        take_latest(hosted, client, b);
    } else {
        while let Some(deadline) = hosted.fixture.state().txn_deadline() {
            hosted.fixture.state_mut().apply_due_batches(deadline);
        }
    }
}

/// An older batch that also waits for B holds A's place at x = 10; a newer batch places A at
/// x = 30. A takes its newest configure before B answers: the newer batch applies, and the
/// older one, when B commits or it times out, does not take A back.
#[test]
fn an_older_batch_another_window_holds_up_does_not_take_a_window_back() {
    for b_commits in [true, false] {
        let (mut hosted, mut client, [a_toplevel, b_toplevel], [a, b]) = two_mapped();
        let mut first = place_a(a, 10.0);
        first.push(resize_b(b));
        hosted.send(first);
        hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
        hosted.send(place_a(a, 30.0));
        hosted.fixture.roundtrip(&mut client).expect("a roundtrip");

        take_latest(&mut hosted, &mut client, a_toplevel);
        assert_eq!(x_of(&hosted, a), 30.0, "B commits: {b_commits}");
        end_b(&mut hosted, &mut client, b_toplevel, b_commits);
        assert_eq!(x_of(&hosted, a), 30.0, "B commits: {b_commits}");
        assert_eq!(x_of(&hosted, b), 700.0);
        assert_eq!(hosted.fixture.state().txn_deadline(), None);
    }
}

/// A takes the older batch's configure while it still waits for B; then a newer batch places
/// A at x = 30 and applies; the older batch's place of A never applies after it.
#[test]
fn a_batch_after_a_window_took_an_older_one_still_waiting_for_another_wins() {
    for b_commits in [true, false] {
        let (mut hosted, mut client, [a_toplevel, b_toplevel], [a, b]) = two_mapped();
        let mut first = place_a(a, 10.0);
        first.push(resize_b(b));
        hosted.send(first);
        hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
        take_latest(&mut hosted, &mut client, a_toplevel);
        let taken = client.configures(a_toplevel).len();

        hosted.send(place_a(a, 30.0));
        hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
        if client.configures(a_toplevel).len() > taken {
            take_latest(&mut hosted, &mut client, a_toplevel);
        }
        assert_eq!(x_of(&hosted, a), 30.0, "B commits: {b_commits}");
        end_b(&mut hosted, &mut client, b_toplevel, b_commits);
        assert_eq!(x_of(&hosted, a), 30.0, "B commits: {b_commits}");
        assert_eq!(hosted.fixture.state().txn_deadline(), None);
    }
}

/// Two places of A in one batch: the later wins, in one configure, and nothing of the
/// earlier applies.
#[test]
fn the_later_of_two_places_in_a_batch_wins() {
    let (mut hosted, mut client, toplevel, a) = mapped_decorated();
    let before = client.configures(toplevel).len();
    let mut commands = place_a(a, 10.0);
    commands.extend(place_a(a, 30.0));
    hosted.send(commands);
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.configures(toplevel).len(),
        before + 1,
        "one configure"
    );
    assert_eq!(x_of(&hosted, a), 0.0, "the places wait for the size");

    take_latest(&mut hosted, &mut client, toplevel);
    assert_eq!(x_of(&hosted, a), 30.0);
    assert_eq!(hosted.fixture.state().txn_deadline(), None);
}

/// Codex's re-review of dfb8ac37: `SetTiled` and two places of a 64x48 window in one batch,
/// the first of another size: the later's size is asked for (the earlier's was asked first),
/// and the window ends at the later's place and size.
#[test]
fn the_later_of_two_places_of_other_sizes_in_a_batch_asks_for_its_size() {
    let mut hosted = Hosted::speaking(
        Fixture::new().expect("a fixture"),
        RemoteLimits::default(),
        6,
    );
    let mut client = hosted.fixture.connect().expect("a client");
    let toplevel = hosted.map_placed(&mut client, 0.0, 0.0);
    let (id, _) = hosted.corners()[0];
    let a = policy_window(id);
    let place = |x: f64, width: f64, height: f64| Command::Place {
        id: a,
        rect: Rect {
            x,
            y: 0.0,
            width,
            height,
        },
        transition: None,
    };
    hosted.send(vec![
        Command::SetTiled {
            id: a,
            edges: TiledEdges {
                left: true,
                ..TiledEdges::NONE
            },
        },
        place(10.0, 320.0, 240.0),
        place(30.0, 64.0, 48.0),
    ]);
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    let (_, configure) = *client.configures(toplevel).last().expect("a configure");
    assert_eq!(configure.size, (64, 48));

    take_latest(&mut hosted, &mut client, toplevel);
    let rect = hosted.fixture.state().windows().rect(id).expect("placed");
    assert_eq!(
        (rect.left(), rect.top(), rect.width(), rect.height()),
        (30.0, 0.0, 64.0, 48.0)
    );
    assert_eq!(hosted.fixture.state().txn_deadline(), None);
}
