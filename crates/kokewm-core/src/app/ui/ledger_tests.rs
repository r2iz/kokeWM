// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m6-plan 2.1 の 10, F2; 付録 C の C-22): the UI tree's ledger over a thousand rounds of
//! declarations, patches and rebuilds against the headless fixture and a host of the third
//! stage the test plays. Each round redeclares the slot (a glass frame whose bar springs, holds
//! the title and an image, and whose rebuilds the focus and the title ask for), patches it, maps
//! a window of its own client that the host places, answers every rebuild notice with the
//! window's diff, hovers the new window's bar, changes the kept window's title, and closes the
//! new window by its client's disconnect. After the first ten rounds (the warm-up) the ledger at
//! rest is the baseline; every hundredth round's must be it again: the census's counts and
//! bytes, what the windows' live revisions hold (nodes, regions), the motion, the refusals and
//! the revisions still alive anywhere: every revision the test made, whichever of a round's it
//! is (the windows' at the map, the hover's, the retitle's, the focus's), is counted while it
//! lives ([`RevisionAudit`]).

use std::collections::BTreeMap;
use std::time::Duration;

use koke_policy::contract::ui::{
    UiAnimation, UiBackdrop, UiContent, UiDecoration, UiFill, UiImageFill, UiLength, UiNode,
    UiNodeId, UiOp, UiSetStyle, UiSlotKind, UiSpring, UiStyle, UiStyleState,
};
use koke_policy::contract::{
    Answer, Command, DeclareImage, DecorationMode as PolicyDecoration, Event, FromPolicy,
    ManageReply, PolicyWindowId, Reply, RequestKind, ToPolicy, UiDeclare, UiPatch, UiSlotId,
    UiStateNotice, WindowState,
};

use crate::app::policy::images::ImageKey;
use crate::app::policy::remote::ConnectionId;
use crate::app::ui::revision::{RevisionAudit, UiSceneRevision};
use crate::app::ui::test_support::rebuilt_bar;
use crate::testkit::client::{ClientToplevel, DecorationMode, ShmContents, TestClient};
use crate::testkit::fake_policy::FakePolicy;
use crate::testkit::fixture::Fixture;
use crate::testkit::ledger::{Counts, Ledger, counts};
use crate::wm::WindowId;

/// The rounds, the warm-up among them, and how often the ledger is taken.
const ROUNDS: usize = 1000;
const WARM_UP: usize = 10;
const EVERY: usize = 100;
/// The kept window's rebuilds a round: the slot's declaration, the focus lost, the title
/// changed, the focus back.
const KEPT_REBUILDS: usize = 4;
/// How long the decorations may take to come to rest (the springs land, the fades end).
const REST_TIMEOUT: Duration = Duration::from_secs(5);
const POLL: Duration = Duration::from_millis(10);
/// The bar's height, the slot and the kept window's place.
const TOP: u32 = 30;
const SLOT: u32 = 1;
const KEPT_AT: (f64, f64) = (0.0, 0.0);
/// Where each round's window goes, and a point on its bar and one off every window.
const ROUND_AT: (f64, f64) = (300.0, 200.0);
const ON_ITS_BAR: (f64, f64) = (310.0, 210.0);
const OFF: (f64, f64) = (900.0, 700.0);
/// The node of the bar (the test support's), the image's node and the fills of the bar.
const BAR: UiNodeId = UiNodeId(2);
const BADGE: u32 = 7;
const FILLS: [u32; 2] = [0x2050_C0FF, 0xC050_20FF];
const FOCUSED_FILL: u32 = 0x3A6E_A5FF;
const UNFOCUSED_FILL: u32 = 0x8A98_A8FF;

/// The fixture with a host of the third stage connected that said `Hello` and read the
/// welcome, and that answers every placement and every rebuild notice.
struct Hosted {
    fixture: Fixture,
    host: FakePolicy,
    conn: ConnectionId,
    /// The latest declaration's revision, which the patches and the answers name.
    revision: u32,
    /// The windows placed so far.
    placed: usize,
    /// The rebuild notices answered so far.
    rebuilds: usize,
    /// The kept window (the first placed), as the host knows it.
    kept: Option<PolicyWindowId>,
    /// The rebuild notices of the kept window answered so far.
    kept_rebuilds: usize,
}

impl Hosted {
    fn new() -> Self {
        let mut fixture = Fixture::new().expect("a fixture");
        let (ours, mut host) = FakePolicy::pair().expect("a socket pair");
        let conn = fixture.state_mut().connect_policy(ours).expect("connected");
        host.hello_in(3);
        assert!(fixture.state_mut().policy_readable(conn));
        let _welcome = host.pending();
        Self {
            fixture,
            host,
            conn,
            revision: 0,
            placed: 0,
            rebuilds: 0,
            kept: None,
            kept_rebuilds: 0,
        }
    }

    /// The host sends `message`, and the loop reads it.
    fn send(&mut self, message: FromPolicy) {
        self.host.send(message);
        assert!(self.fixture.state_mut().policy_readable(self.conn));
    }

    /// Settles `clients` and the compositor, answering what kokeWM asked the host meanwhile
    /// (its pings among them: a thousand rounds outlast three), until nothing is left to
    /// answer.
    fn serve(&mut self, clients: &mut [&mut TestClient]) {
        loop {
            self.fixture.settle(clients).expect("settled");
            let asked = self.host.pending();
            if asked.is_empty() {
                return;
            }
            for message in asked {
                match message {
                    ToPolicy::Request(request) => self.answer(request),
                    ToPolicy::Event(Event::UiState(notice)) => self.rebuild(&notice),
                    ToPolicy::Ping { nonce } => self.send(FromPolicy::Pong { nonce }),
                    _ => {}
                }
            }
        }
    }

    /// Places a new window: the kept one at [`KEPT_AT`], the others at [`ROUND_AT`].
    fn answer(&mut self, request: koke_policy::contract::Request) {
        let RequestKind::Manage { id, .. } = request.kind else {
            panic!("only placements are asked: {request:?}");
        };
        self.kept.get_or_insert(id);
        let (x, y) = if self.placed == 0 { KEPT_AT } else { ROUND_AT };
        self.placed += 1;
        self.send(FromPolicy::Answer(Answer {
            seq: request.seq,
            reply: Reply::Manage(ManageReply {
                x,
                y,
                size: None,
                state: WindowState::Normal,
                focus: true,
                decoration: PolicyDecoration::Server,
                open: None,
                group: None,
                tiled: koke_policy::contract::TiledEdges::NONE,
            }),
            along: Vec::new(),
        }));
    }

    /// Answers `notice` with the window's diff: its bar's fill by its focus.
    fn rebuild(&mut self, notice: &UiStateNotice) {
        self.rebuilds += 1;
        if Some(notice.window) == self.kept {
            self.kept_rebuilds += 1;
        }
        let focused = notice.atoms.first().copied().unwrap_or(false);
        let fill = if focused {
            FOCUSED_FILL
        } else {
            UNFOCUSED_FILL
        };
        self.send(FromPolicy::Commands(vec![Command::UiPatch(UiPatch {
            slot: notice.slot,
            ops: vec![set_bar_fill(fill)],
            window: Some(notice.window),
            revision: notice.revision,
            rebuild_id: Some(notice.rebuild_id),
        })]));
    }
}

/// The image of index `n` (4 × 4, one value), as the host declares it.
fn image(n: u8) -> DeclareImage {
    let rgba = vec![n.wrapping_mul(40); 4 * 4 * 4];
    DeclareImage {
        key: ImageKey::of(4, 4, 120, &rgba).as_bytes().to_vec(),
        width: 4,
        height: 4,
        scale120: 120,
        rgba,
    }
}

/// The bar's base style, filled with `fill`.
fn bar_style(fill: u32) -> UiStyle {
    UiStyle {
        height: Some(UiLength::Px(TOP as f32)),
        fill: Some(UiFill::Solid(fill)),
        ..UiStyle::default()
    }
}

fn set_bar_fill(fill: u32) -> UiOp {
    UiOp::SetStyle(UiSetStyle {
        id: BAR,
        state: UiStyleState::Base,
        style: Some(bar_style(fill)),
    })
}

/// The round's decoration: the test support's bar whose rebuilds the focus and the title ask
/// for, under a glass root, its bar filled with `fill` on a short spring, lighter while
/// hovered, and holding a badge of the image `key`.
fn glass_bar(fill: u32, key: &[u8]) -> UiDecoration {
    let mut d = rebuilt_bar(TOP);
    let root_style = d.root.style.get_or_insert_with(UiStyle::default);
    root_style.backdrop = Some(UiBackdrop {
        blur_radius: 10.0,
        saturation: None,
        tint: 0x3A6E_A555,
        under_client: None,
    });
    let bar = &mut d.root.children[0];
    bar.style = Some(bar_style(fill));
    bar.hover = Some(UiStyle {
        fill: Some(UiFill::Solid(fill | 0x4040_4000)),
        ..UiStyle::default()
    });
    bar.animation = Some(UiAnimation::Spring(UiSpring {
        response: 0.05,
        damping_fraction: 1.0,
    }));
    bar.children.push(UiNode {
        style: Some(UiStyle {
            width: Some(UiLength::Px(10.0)),
            fill: Some(UiFill::Image(UiImageFill {
                image_key: key.to_vec(),
                anchor: None,
                fit: None,
                opacity: None,
            })),
            ..UiStyle::default()
        }),
        content: UiContent::Box,
        ..UiNode::new(UiNodeId(BADGE))
    });
    d
}

/// A toplevel of `client` that asks for server-side decorations, titled `title`, mapped
/// 64 × 48 once its first configure came.
fn map_ssd(hosted: &mut Hosted, client: &mut TestClient, title: &str) -> ClientToplevel {
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client
        .decorate(toplevel, Some(DecorationMode::Server))
        .expect("a decoration");
    client.set_title(toplevel, title).expect("a title");
    client.commit(toplevel).expect("the initial commit");
    hosted.serve(&mut [client]);
    client
        .ack_configure_and_attach_shm(
            toplevel,
            ShmContents::White {
                width: 64,
                height: 48,
            },
        )
        .expect("mapped");
    hosted.serve(&mut [client]);
    toplevel
}

/// The window that mapped last.
fn newest_window(fixture: &Fixture) -> WindowId {
    fixture
        .state()
        .windows()
        .iter()
        .map(|(id, _)| id)
        .last()
        .expect("a window")
}

/// The ledger's counts now: the census's counts by kind and its bytes in all
/// (`census.bytes`), what the windows' live revisions hold, the motion, the refusals, the
/// draw path's cut pieces, and how many of the revisions `audit` saw made are still alive
/// (`ui.revisions`).
fn ledger_counts(fixture: &Fixture, audit: &RevisionAudit) -> Counts {
    let snapshot = fixture.census();
    let mut all: Counts = counts(&snapshot);
    all.insert(
        "census.bytes".into(),
        snapshot.iter().map(|(_, tally)| tally.bytes).sum(),
    );
    let c = fixture.state().decoration_counts();
    let ui: BTreeMap<&str, u64> = [
        ("ui.nodes", c.windows.held.nodes as u64),
        ("ui.regions", c.windows.held.regions as u64),
        ("ui.refused", c.windows.refused),
        ("ui.diffs_over_cap", c.windows.diffs_over_cap),
        ("ui.moving", c.motion.moving as u64),
        ("ui.tracks", c.motion.tracks as u64),
        ("ui.bindings", c.motion.bindings as u64),
        ("ui.fading", c.motion.fading as u64),
        ("ui.motions_jumped", c.motion.jumped),
        ("ui.tracks_jumped", c.motion.tracks_jumped),
        ("ui.ops_cut", c.cut),
        ("ui.revisions", audit.live_count() as u64),
    ]
    .into_iter()
    .collect();
    all.extend(ui.into_iter().map(|(k, v)| (k.to_owned(), v)));
    all
}

/// Settles until the decorations are at rest: nothing moves, fades or runs a track, and
/// nothing is left to answer.
#[expect(
    clippy::disallowed_methods,
    reason = "the fixture's loop settles the motion on the monotonic clock: the springs land in \
              wall time"
)]
fn at_rest(hosted: &mut Hosted, kept: &mut TestClient) {
    let mut last = None;
    let deadline = std::time::Instant::now() + REST_TIMEOUT;
    while std::time::Instant::now() < deadline {
        hosted.serve(&mut [kept]);
        let m = hosted.fixture.state().decoration_counts().motion;
        if m.moving == 0 && m.fading == 0 && m.tracks == 0 {
            return;
        }
        last = Some(m);
        std::thread::sleep(POLL);
    }
    panic!("the decorations do not come to rest: {last:?}");
}

/// The hosted fixture with the images and the slot declared, and the kept window mapped:
/// its client, toplevel and id.
fn hosted_with_kept() -> (Hosted, TestClient, ClientToplevel, WindowId) {
    let mut hosted = Hosted::new();
    for n in 1..=2 {
        hosted.send(FromPolicy::DeclareImage(image(n)));
    }
    hosted.revision = 1;
    hosted.send(FromPolicy::Commands(vec![Command::UiDeclare(Box::new(
        UiDeclare {
            slot: UiSlotId(SLOT),
            kind: Some(UiSlotKind::Decoration(glass_bar(FILLS[0], &image(1).key))),
            revision: 1,
        },
    ))]));
    let mut kept = hosted.fixture.connect().expect("the kept window's client");
    let kept_toplevel = map_ssd(&mut hosted, &mut kept, "kept");
    let kept_id = newest_window(&hosted.fixture);
    (hosted, kept, kept_toplevel, kept_id)
}

/// One round (see the module's doc): `n` counts the rounds from 0. A probe's `leak` keeps
/// the kept window's revision of the round's title past the round (a leak the ledger must
/// see).
fn round(
    hosted: &mut Hosted,
    kept: &mut TestClient,
    kept_toplevel: ClientToplevel,
    kept_id: WindowId,
    n: usize,
    leak: Option<&mut Vec<UiSceneRevision>>,
) {
    let images = [image(1), image(2)];
    hosted.revision += 1;
    let revision = hosted.revision;
    let decoration = glass_bar(FILLS[n % 2], &images[n % 2].key);
    hosted.send(FromPolicy::Commands(vec![Command::UiDeclare(Box::new(
        UiDeclare {
            slot: UiSlotId(SLOT),
            kind: Some(UiSlotKind::Decoration(decoration)),
            revision,
        },
    ))]));
    hosted.serve(&mut [kept]);
    hosted.send(FromPolicy::Commands(vec![Command::UiPatch(UiPatch {
        slot: UiSlotId(SLOT),
        ops: vec![set_bar_fill(FILLS[(n + 1) % 2])],
        window: None,
        revision,
        rebuild_id: None,
    })]));
    hosted.serve(&mut [kept]);

    let mut client = hosted.fixture.connect().expect("a client");
    let _toplevel = map_ssd(hosted, &mut client, "round");
    let id = newest_window(&hosted.fixture);
    assert_ne!(id, kept_id, "round {n}: a window of its own");
    let state = hosted.fixture.state();
    for window in [id, kept_id] {
        assert!(
            state.decoration_revision(window).is_some(),
            "round {n}: {window:?} is decorated"
        );
    }

    hosted.fixture.pointer_at(ON_ITS_BAR.0, ON_ITS_BAR.1);
    hosted.serve(&mut [kept, &mut client]);
    hosted.fixture.pointer_at(OFF.0, OFF.1);
    kept.set_title(
        kept_toplevel,
        if n.is_multiple_of(2) { "even" } else { "odd" },
    )
    .expect("a title");
    kept.commit(kept_toplevel).expect("a commit");
    hosted.serve(&mut [kept, &mut client]);
    if let Some(leak) = leak {
        let retitled = hosted
            .fixture
            .state()
            .decoration_revision(kept_id)
            .expect("the kept window is decorated");
        leak.push(retitled.clone());
    }

    hosted.fixture.disconnect(client).expect("disconnected");
    hosted.serve(&mut [kept]);
}

/// m6-plan 2.1 の 10 (付録 C の C-22): after the warm-up, every hundredth of a thousand rounds
/// of declarations, patches, rebuilds and windows opened and closed leaves the ledger at rest
/// as the baseline: no node, region, motion, revision, image, texture, client object or byte
/// more or fewer.
#[test]
fn ui_thousand_declarations_census() {
    let audit = RevisionAudit::begin();
    let (mut hosted, mut kept, kept_toplevel, kept_id) = hosted_with_kept();
    let mut ledger = None;
    let mut checked = 0;
    for n in 0..ROUNDS {
        round(&mut hosted, &mut kept, kept_toplevel, kept_id, n, None);
        let done = n + 1;
        if done == WARM_UP {
            at_rest(&mut hosted, &mut kept);
            ledger = Some(Ledger::new(ledger_counts(&hosted.fixture, &audit)));
        } else if done > WARM_UP && done % EVERY == 0 {
            at_rest(&mut hosted, &mut kept);
            let ledger = ledger.as_ref().expect("the baseline");
            let now = ledger_counts(&hosted.fixture, &audit);
            let changes = ledger.changes(&now);
            assert!(
                changes.is_empty(),
                "after round {done}, the ledger is not the baseline's: {}",
                changes
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            checked += 1;
        }
    }
    assert_eq!(checked, ROUNDS / EVERY, "every hundredth round was checked");
    let baseline = ledger.expect("the baseline");
    let baseline = baseline.baseline();
    assert!(
        baseline["ui.nodes"] > 0,
        "the baseline holds the kept window's decoration: {baseline:?}"
    );
    assert_eq!(baseline["ui.refused"], 0, "nothing was refused");
    assert!(
        baseline["ui.revisions"] >= 1,
        "the audit counts the kept window's revision (the fixture makes its revisions on the \
         test's thread): {baseline:?}"
    );
    assert!(
        audit.made() >= KEPT_REBUILDS * ROUNDS,
        "the audit saw {} revisions made in {ROUNDS} rounds, fewer than the kept window's \
         rebuilds: they are made where it does not look",
        audit.made()
    );
    // Each round redeclares the slot, moves the kept window's focus away and back and
    // retitles it: four rebuilds of its own (the new windows' notices do not count toward it,
    // and without the title's, three a round would pass a bound of three).
    assert!(
        hosted.kept_rebuilds >= KEPT_REBUILDS * ROUNDS,
        "every round rebuilds the kept window {KEPT_REBUILDS} times: {} of its notices ({} in \
         all) in {ROUNDS} rounds",
        hosted.kept_rebuilds,
        hosted.rebuilds
    );
}

/// The ledger counts every revision still alive, whichever of a round's it is: a round that
/// keeps the kept window's revision of its title (made after the round's windows were
/// looked at) past the round is not the baseline.
#[test]
fn the_ledger_sees_a_revision_of_a_retitle_kept_past_its_round() {
    let audit = RevisionAudit::begin();
    let (mut hosted, mut kept, kept_toplevel, kept_id) = hosted_with_kept();
    for n in 0..WARM_UP {
        round(&mut hosted, &mut kept, kept_toplevel, kept_id, n, None);
    }
    at_rest(&mut hosted, &mut kept);
    let ledger = Ledger::new(ledger_counts(&hosted.fixture, &audit));
    let mut leaked = Vec::new();
    round(
        &mut hosted,
        &mut kept,
        kept_toplevel,
        kept_id,
        WARM_UP,
        Some(&mut leaked),
    );
    at_rest(&mut hosted, &mut kept);
    let changes = ledger.changes(&ledger_counts(&hosted.fixture, &audit));
    assert!(
        changes
            .iter()
            .any(|c| c.kind == "ui.revisions" && c.now == c.baseline + 1),
        "the kept revision is one more alive: {}",
        changes
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", ")
    );
    drop(leaked);
}
