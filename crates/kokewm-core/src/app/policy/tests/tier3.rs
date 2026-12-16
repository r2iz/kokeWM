// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: the app with a policy host of the third stage of the contract (m6-stage3-freeze 2, 3,
//! 6.2): the node cap told at the handshake, the UI's declarations through batches, the
//! welcome of a host of the second stage, a handover and GiveUp, the images and their
//! evictions, the UI's events, and what a taskbar asks of a window (the decision point's
//! table).

use koke_policy::contract::ui::{
    UiContent, UiDecoration, UiInsert, UiNode, UiNodeId, UiOp, UiSlotKind,
};
use koke_policy::contract::{
    Command, DeclarationKind, DeclarationRefusal, DeclareImage, Event, FromPolicy, GridCell,
    GroupDecl, GroupId, PolicyOutputId, Reply, RequestKind, ToPolicy, ToplevelAction, UiDeclare,
    UiEvent, UiLimits, UiPatch, UiSlotId, UiStateNotice,
};
use koke_policy::ui::KnownImages as _;
use koke_policy::ui::limits::MAX_NODES;

use super::{FakePolicy, Hosted, bridge};
use crate::app::activation::Outcome;
use crate::app::policy::images::{ImageBudget, ImageKey, ImageStore};
use crate::app::policy::remote::RemoteLimits;
use crate::app::policy::toplevel::TaskbarAction;
use crate::testkit::client::{ClientToplevel, TestClient};
use crate::testkit::fixture::Fixture;
use crate::wm::WindowId;

fn tier3() -> Hosted {
    Hosted::speaking(
        Fixture::new().expect("a fixture"),
        RemoteLimits::default(),
        3,
    )
}

/// A decoration of a root box that holds the client area.
fn decoration() -> UiDecoration {
    UiDecoration {
        window_match: None,
        insets: None,
        root: UiNode {
            children: vec![UiNode {
                content: UiContent::ClientArea,
                ..UiNode::new(UiNodeId(2))
            }],
            ..UiNode::new(UiNodeId(1))
        },
        space: None,
        insets_cases: Vec::new(),
        default_package: false,
        rebuild_on: None,
    }
}

fn declare(slot: u32, revision: u32) -> Command {
    Command::UiDeclare(Box::new(UiDeclare {
        slot: UiSlotId(slot),
        kind: Some(UiSlotKind::Decoration(decoration())),
        revision,
    }))
}

/// The slots of the policy's UI, with their revisions.
fn slots(hosted: &Hosted) -> Vec<(u32, u32)> {
    hosted
        .fixture
        .state()
        .policy_ui()
        .slots()
        .map(|(slot, revision, _)| (slot.0, revision))
        .collect()
}

/// The events kokeWM sent the host that it has not read.
fn events(hosted: &mut Hosted) -> Vec<Event> {
    hosted
        .host
        .pending()
        .into_iter()
        .filter_map(|msg| match msg {
            ToPolicy::Event(event) => Some(event),
            _ => None,
        })
        .collect()
}

/// The host is replaced by one of `version`.
fn reconnect(hosted: &mut Hosted, version: u32) {
    drop(std::mem::replace(
        &mut hosted.host,
        FakePolicy::pair().expect("a socket pair").1,
    ));
    assert!(!hosted.readable());
    let (ours, host) = FakePolicy::pair().expect("a socket pair");
    hosted.host = host;
    hosted.version = version;
    let _world = hosted.connect(ours);
}

/// The user's answer of 2026-10-23 (CP-M6-1, J-3668): the welcome of a session of version 3
/// tells the host the node cap, the one kokeWM checks and koke-ui lays out; a session of
/// version 2 is told none.
#[test]
fn the_welcome_tells_the_node_cap_to_version_3_alone() {
    for (version, ui_limits) in [(3, Some(UiLimits { max_nodes: 4096 })), (2, None)] {
        let mut fixture = Fixture::new().expect("a fixture");
        let (ours, mut host) = FakePolicy::pair().expect("a socket pair");
        let conn = fixture.state_mut().connect_policy(ours).expect("connected");
        host.hello_in(version);
        assert!(fixture.state_mut().policy_readable(conn));
        let welcome = host.pending().into_iter().next();
        assert_eq!(
            welcome,
            Some(ToPolicy::Welcome {
                protocol_version: version,
                ui_limits,
                declaration_limits: None,
            }),
            "version {version}"
        );
    }
    assert_eq!(
        MAX_NODES,
        koke_ui::limits::MAX_NODES,
        "one cap on both sides"
    );
}

/// A batch's UI declarations are taken, and what is refused is told in version 3's shape.
#[test]
fn a_host_of_version_3_declares_its_ui_and_is_told_the_refusals() {
    let mut hosted = tier3();
    hosted.send(vec![declare(7, 1), declare(8, 0)]);
    assert_eq!(slots(&hosted), [(7, 1)]);
    let refused: Vec<_> = events(&mut hosted)
        .into_iter()
        .filter_map(|event| match event {
            Event::DeclarationsRefused(refused) => Some(refused),
            _ => None,
        })
        .flatten()
        .collect();
    assert_eq!(refused.len(), 1, "{refused:?}");
    assert_eq!(
        (
            refused[0].kind,
            refused[0].index,
            refused[0].reason,
            refused[0].slot
        ),
        (
            DeclarationKind::Ui,
            1,
            Some(DeclarationRefusal::Invalid),
            Some(UiSlotId(8))
        )
    );

    hosted.send(vec![Command::ResetDeclarations]);
    assert_eq!(slots(&hosted), [], "a reset forgets the slots");
}

/// m6-stage3-freeze 2: the welcome of a host of version 2 puts kokeWM's own UI back (that
/// host can neither declare nor reset one); the images stay.
#[test]
fn a_welcome_of_version_2_puts_kokewm_s_own_ui_back_and_keeps_the_images() {
    let mut hosted = tier3();
    let image = image(1);
    hosted.host.send(FromPolicy::DeclareImage(image.clone()));
    assert!(hosted.readable());
    hosted.send(vec![declare(7, 1)]);
    assert_eq!(slots(&hosted), [(7, 1)]);

    reconnect(&mut hosted, 2);
    assert_eq!(slots(&hosted), [], "kokeWM's own");
    assert!(hosted.fixture.state().policy.images().knows(&image.key));

    reconnect(&mut hosted, 3);
    assert_eq!(slots(&hosted), [], "until the host declares again");
    hosted.send(vec![declare(7, 2)]);
    assert_eq!(slots(&hosted), [(7, 2)]);
}

/// ADR-022 decision 15: the host's UI is kept through a handover with what it declares
/// meanwhile (kokeWM's own applies until it is handed back), and GiveUp is kokeWM's own.
#[test]
fn a_handover_keeps_the_host_s_ui_and_give_up_drops_it() {
    let mut hosted = tier3();
    hosted.send(vec![declare(7, 1)]);
    hosted.fixture.state_mut().toggle_policy_fallback();
    assert_eq!(slots(&hosted), [], "kokeWM's own meanwhile");
    hosted.send(vec![declare(9, 1)]);
    assert_eq!(slots(&hosted), []);
    hosted.fixture.state_mut().toggle_policy_fallback();
    assert_eq!(slots(&hosted), [(7, 1), (9, 1)]);

    hosted.fixture.state_mut().policy_given_up();
    assert_eq!(slots(&hosted), []);
}

/// m6-plan 3.45: a host of version 2 welcomed while the policy is handed over cannot reset
/// the UI the earlier host declared either, so the hand-back does not bring that UI back.
#[test]
fn a_welcome_of_version_2_during_a_handover_drops_the_held_ui() {
    let mut hosted = tier3();
    hosted.send(vec![declare(7, 1)]);
    hosted.fixture.state_mut().toggle_policy_fallback();
    reconnect(&mut hosted, 2);
    hosted.fixture.state_mut().toggle_policy_fallback();
    assert_eq!(slots(&hosted), [], "kokeWM's own after the hand-back");
}

/// An image of 32 by 32 pixels of `fill` (4 KiB: its frame fits the socket's buffer, which
/// the test's host fills before kokeWM reads), at scale 1, with its key.
fn image(fill: u8) -> DeclareImage {
    let rgba = vec![fill; 32 * 32 * 4];
    DeclareImage {
        key: ImageKey::of(32, 32, 120, &rgba).as_bytes().to_vec(),
        width: 32,
        height: 32,
        scale120: 120,
        rgba,
    }
}

/// m6-plan 4.10, 4.11: the store takes what the host declares, refuses a key that is not its
/// image's (told), and tells a session of version 3 alone what its trim let go of.
#[test]
fn images_are_kept_refused_and_their_evictions_told_to_version_3() {
    let mut hosted = tier3();
    // The plan's budget in small: 4 images unpinned (16 MiB of 256 by 256 in the plan's).
    let budget = ImageBudget {
        bytes: 64 << 10,
        unpinned_bytes: 16 << 10,
        images: 16,
    };
    let census = hosted.fixture.state().census().clone();
    hosted.fixture.state_mut().policy.images = ImageStore::new(&census, budget);
    let mut wrong = image(0);
    wrong.key = image(1).key;
    hosted.host.send(FromPolicy::DeclareImage(wrong));
    assert!(hosted.readable());
    let refused: Vec<_> = events(&mut hosted)
        .into_iter()
        .filter_map(|event| match event {
            Event::DeclarationsRefused(refused) => Some(refused),
            _ => None,
        })
        .flatten()
        .map(|r| (r.kind, r.reason))
        .collect();
    assert_eq!(
        refused,
        [(DeclarationKind::Image, Some(DeclarationRefusal::Invalid))]
    );

    // 5 images of 4 KiB: one past the 16 KiB of unpinned images.
    for fill in 0..5 {
        hosted.host.send(FromPolicy::DeclareImage(image(fill)));
        assert!(hosted.readable());
    }
    hosted.fixture.state_mut().trim_policy_images();
    let evicted: Vec<_> = events(&mut hosted)
        .into_iter()
        .filter_map(|event| match event {
            Event::ImagesEvicted { keys } => Some(keys),
            _ => None,
        })
        .collect();
    assert_eq!(evicted, [vec![image(0).key]], "the least recently used");

    reconnect(&mut hosted, 2);
    hosted.host.send(FromPolicy::DeclareImage(image(0)));
    assert!(hosted.readable(), "the session goes on");
    assert!(
        !hosted.fixture.state().policy.images().knows(&image(0).key),
        "version 2 has no images"
    );
    hosted
        .fixture
        .state_mut()
        .policy
        .images
        .declare(image(0))
        .expect("taken");
    hosted.fixture.state_mut().trim_policy_images();
    assert!(
        !events(&mut hosted)
            .iter()
            .any(|e| matches!(e, Event::ImagesEvicted { .. })),
        "version 2 is told no eviction"
    );
}

/// C34's verifier (J-4698's half for the UI): the UI kept while the policy is handed over
/// pins its images as the kept cursors do, so the store does not let go of an image only a
/// kept slot names past its unpinned budget meanwhile (the host, told of the eviction, has
/// no reason to name it again: its slot is declared): the slot kept at the hand-over, and
/// one the host declares meanwhile. Handed back, the pins are the windows' again.
#[test]
fn a_kept_slots_image_stays_while_handed_over() {
    let mut hosted = tier3();
    // 4 images unpinned (16 MiB of 256 by 256 in the plan's).
    let budget = ImageBudget {
        bytes: 64 << 10,
        unpinned_bytes: 16 << 10,
        images: 16,
    };
    let census = hosted.fixture.state().census().clone();
    hosted.fixture.state_mut().policy.images = ImageStore::new(&census, budget);
    let naming = |slot: u32, image: &DeclareImage| {
        let mut decoration = decoration();
        decoration.root.children.push(UiNode {
            content: UiContent::ImageKey(image.key.clone()),
            ..UiNode::new(UiNodeId(3))
        });
        Command::UiDeclare(Box::new(UiDeclare {
            slot: UiSlotId(slot),
            kind: Some(UiSlotKind::Decoration(decoration)),
            revision: 1,
        }))
    };
    let flood = |hosted: &mut Hosted, round: u8| {
        for n in 0..5 {
            hosted
                .host
                .send(FromPolicy::DeclareImage(image(round * 10 + n)));
            assert!(hosted.readable());
        }
        hosted.fixture.state_mut().trim_policy_images();
    };
    let knows = |hosted: &Hosted, image: &DeclareImage| {
        hosted.fixture.state().policy.images().knows(&image.key)
    };
    let (kept, meanwhile) = (image(100), image(101));
    hosted.host.send(FromPolicy::DeclareImage(kept.clone()));
    assert!(hosted.readable());
    hosted.send(vec![naming(7, &kept)]);
    assert_eq!(slots(&hosted), [(7, 1)]);

    hosted.fixture.state_mut().toggle_policy_fallback();
    flood(&mut hosted, 0);
    assert!(knows(&hosted, &kept), "the kept slot's image");
    hosted
        .host
        .send(FromPolicy::DeclareImage(meanwhile.clone()));
    assert!(hosted.readable());
    hosted.send(vec![naming(9, &meanwhile)]);
    flood(&mut hosted, 1);
    assert!(knows(&hosted, &kept) && knows(&hosted, &meanwhile), "both");
    hosted.fixture.state_mut().toggle_policy_fallback();
    assert_eq!(slots(&hosted), [(7, 1), (9, 1)], "handed back whole");
}

/// FX5B's review of C34's verifier: a window's diff kept while the policy is handed over pins
/// its image while the window lives; once the window goes (its diff with it), the image is the
/// store's to let go of again.
#[test]
fn a_kept_diff_of_a_window_that_went_lets_go_of_its_image() {
    let mut hosted = tier3();
    let budget = ImageBudget {
        bytes: 64 << 10,
        unpinned_bytes: 16 << 10,
        images: 16,
    };
    let census = hosted.fixture.state().census().clone();
    hosted.fixture.state_mut().policy.images = ImageStore::new(&census, budget);
    let (mut client, toplevel, window) = mapped_toplevel(&mut hosted);
    let diffed = image(100);
    hosted.host.send(FromPolicy::DeclareImage(diffed.clone()));
    assert!(hosted.readable());
    hosted.send(vec![
        declare(7, 1),
        Command::UiPatch(UiPatch {
            slot: UiSlotId(7),
            ops: vec![UiOp::Insert(UiInsert {
                parent: UiNodeId(1),
                index: 9,
                node: UiNode {
                    content: UiContent::ImageKey(diffed.key.clone()),
                    ..UiNode::new(UiNodeId(3))
                },
            })],
            window: Some(bridge::policy_window(window)),
            revision: 1,
            rebuild_id: None,
        }),
    ]);
    let flood = |hosted: &mut Hosted, round: u8| {
        for n in 0..5 {
            hosted
                .host
                .send(FromPolicy::DeclareImage(image(round * 10 + n)));
            assert!(hosted.readable());
        }
        hosted.fixture.state_mut().trim_policy_images();
    };
    let knows = |hosted: &Hosted| hosted.fixture.state().policy.images().knows(&diffed.key);

    hosted.fixture.state_mut().toggle_policy_fallback();
    flood(&mut hosted, 0);
    assert!(
        knows(&hosted),
        "the kept diff's image, while its window lives"
    );
    client.destroy_toplevel(toplevel).expect("destroyed");
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    flood(&mut hosted, 1);
    assert!(!knows(&hosted), "let go of once its window went");
}

/// A window of a client, placed at the origin by the host.
fn mapped(hosted: &mut Hosted) -> (TestClient, WindowId) {
    let (client, _toplevel, id) = mapped_toplevel(hosted);
    (client, id)
}

fn mapped_toplevel(hosted: &mut Hosted) -> (TestClient, ClientToplevel, WindowId) {
    let mut client = hosted.fixture.connect().expect("a client");
    let toplevel = hosted.map_placed(&mut client, 0.0, 0.0);
    let id = hosted.corners()[0].0;
    (client, toplevel, id)
}

/// The UI's ways back (m6-stage3-freeze 1.1, 1.5): a click on a declared slot's node with
/// one of the three buttons, and a rebuild's notice with its own number each time; a session
/// of version 2 is told neither, and what was not sent is not sent later.
#[test]
fn the_ui_s_events_go_to_version_3_alone() {
    let mut hosted = tier3();
    let (_client, window) = mapped(&mut hosted);
    hosted.send(vec![declare(7, 3)]);
    let _ = hosted.host.pending();
    let state = hosted.fixture.state_mut();
    state.tell_ui_click(UiSlotId(7), window, UiNodeId(2), 0x111, 3);
    state.tell_ui_click(UiSlotId(7), window, UiNodeId(2), 0x113, 3);
    state.tell_ui_click(UiSlotId(8), window, UiNodeId(2), 0x110, 3);
    assert_eq!(
        state.tell_ui_state(UiSlotId(7), window, vec![true]),
        Some(1)
    );
    assert_eq!(
        state.tell_ui_state(UiSlotId(7), window, vec![false]),
        Some(2)
    );
    assert_eq!(state.tell_ui_state(UiSlotId(8), window, Vec::new()), None);
    let policy_window = bridge::policy_window(window);
    assert_eq!(
        events(&mut hosted),
        [
            Event::Ui(UiEvent {
                slot: UiSlotId(7),
                window: policy_window,
                node: UiNodeId(2),
                kind: koke_policy::contract::ui::UiEventKind::Click,
                button: 0x111,
                revision: 3,
            }),
            Event::UiState(UiStateNotice {
                slot: UiSlotId(7),
                window: policy_window,
                atoms: vec![true],
                revision: 3,
                rebuild_id: 1,
            }),
            Event::UiState(UiStateNotice {
                slot: UiSlotId(7),
                window: policy_window,
                atoms: vec![false],
                revision: 3,
                rebuild_id: 2,
            }),
        ]
    );

    // While no host is there, nothing waits to be sent: the next host is not told.
    drop(std::mem::replace(
        &mut hosted.host,
        FakePolicy::pair().expect("a socket pair").1,
    ));
    assert!(!hosted.readable());
    hosted
        .fixture
        .state_mut()
        .tell_ui_click(UiSlotId(7), window, UiNodeId(2), 0x110, 3);
    let (ours, host) = FakePolicy::pair().expect("a socket pair");
    hosted.host = host;
    let _world = hosted.connect(ours);
    hosted.send(vec![declare(7, 4)]);
    assert!(
        !events(&mut hosted)
            .iter()
            .any(|e| matches!(e, Event::Ui(_) | Event::UiState(_))),
        "nothing of the earlier session"
    );

    reconnect(&mut hosted, 2);
    let state = hosted.fixture.state_mut();
    state.tell_ui_click(UiSlotId(7), window, UiNodeId(2), 0x110, 4);
    assert!(
        !events(&mut hosted)
            .iter()
            .any(|e| matches!(e, Event::Ui(_) | Event::UiState(_))),
        "version 2 has no UI"
    );
}

/// E2-2 (cp-m6-2-review 10.3; ADR-031 decision 44's CP-M6-0 note): declared (revision 1) →
/// pressed → the slot declared again with the same id (revision 2) → released: the click is
/// told with the revision it was pressed on, 1, and never 2.
#[test]
fn a_click_is_told_with_the_revision_it_was_pressed_on() {
    let mut hosted = tier3();
    let (_client, window) = mapped(&mut hosted);
    hosted.send(vec![declare(7, 1)]);
    let pressed_on = 1;
    hosted.send(vec![declare(7, 2)]);
    let _ = hosted.host.pending();
    hosted
        .fixture
        .state_mut()
        .tell_ui_click(UiSlotId(7), window, UiNodeId(2), 0x110, pressed_on);
    let clicks: Vec<u32> = events(&mut hosted)
        .iter()
        .filter_map(|e| match e {
            Event::Ui(UiEvent { revision, .. }) => Some(*revision),
            _ => None,
        })
        .collect();
    assert_eq!(clicks, [1], "the press's revision, not the current one");
}

// --- What a taskbar asks (m6-stage3-freeze 3). ---

fn minimized(hosted: &Hosted, id: WindowId) -> bool {
    hosted
        .fixture
        .state()
        .windows()
        .world()
        .windows
        .iter()
        .find(|w| w.id == id)
        .is_some_and(|w| w.minimized)
}

fn tag_of(hosted: &Hosted, id: WindowId) -> String {
    hosted
        .fixture
        .state()
        .windows()
        .world()
        .windows
        .iter()
        .find(|w| w.id == id)
        .map(|w| w.tag.clone())
        .unwrap_or_default()
}

fn tag(id: WindowId, tag: &str) -> Command {
    Command::SetTag {
        id: bridge::policy_window(id),
        tag: tag.into(),
    }
}

/// The taskbar's requests the host was sent and has not read.
fn taskbar_requests(hosted: &mut Hosted) -> Vec<(u64, ToplevelAction)> {
    hosted
        .host
        .pending()
        .into_iter()
        .filter_map(|msg| match msg {
            ToPolicy::Request(request) => match request.kind {
                RequestKind::Toplevel(toplevel) => Some((request.seq, toplevel.action)),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// Asks `action` of `window` as a taskbar does, and returns the request the host was sent.
fn ask(
    hosted: &mut Hosted,
    window: WindowId,
    action: TaskbarAction,
) -> koke_policy::contract::Request {
    hosted.fixture.state_mut().ask_taskbar(window, action);
    hosted.request()
}

/// Rows 1 and 2: an allowed request is done after the commands along it; a refused one
/// applies them alone.
#[test]
fn allowed_after_its_commands_and_denied_applies_its_commands() {
    let mut hosted = tier3();
    let (_client, window) = mapped(&mut hosted);
    let request = ask(&mut hosted, window, TaskbarAction::SetMinimized(true));
    assert!(matches!(
        request.kind,
        RequestKind::Toplevel(t) if t.action == ToplevelAction::SetMinimized(true)
            && t.id == bridge::policy_window(window)
    ));
    hosted.answer_along(&request, Reply::Allow(false), vec![tag(window, "refused")]);
    assert_eq!(tag_of(&hosted, window), "refused");
    assert!(!minimized(&hosted, window));

    let request = ask(&mut hosted, window, TaskbarAction::SetMinimized(true));
    hosted.answer_along(&request, Reply::Allow(true), vec![tag(window, "allowed")]);
    assert_eq!(tag_of(&hosted, window), "allowed");
    assert!(minimized(&hosted, window));
    assert!(hosted.fixture.state().taskbar_settled());
    assert_eq!(hosted.dropped(), Vec::<u64>::new());
}

/// Row 0c: a request that changes nothing asks nobody; row 1: commands that close the
/// window drop the answer.
#[test]
fn a_request_that_changes_nothing_is_not_asked_and_one_closed_along_is_dropped() {
    let mut hosted = tier3();
    let (_client, window) = mapped(&mut hosted);
    let _ = hosted.host.pending();
    hosted
        .fixture
        .state_mut()
        .ask_taskbar(window, TaskbarAction::SetMinimized(false));
    hosted
        .fixture
        .state_mut()
        .ask_taskbar(window, TaskbarAction::SetMaximized(false));
    assert_eq!(taskbar_requests(&mut hosted), []);

    let request = ask(&mut hosted, window, TaskbarAction::SetMinimized(true));
    let close = Command::Close {
        id: bridge::policy_window(window),
    };
    hosted.answer_along(&request, Reply::Allow(true), vec![close]);
    assert!(!minimized(&hosted, window), "not done");
    assert_eq!(hosted.dropped(), [request.seq]);
}

/// Rows 3 and 4: FloatingPolicy allows in the host's stead when its answer is late (the late
/// one is dropped) or of another kind (dropped too).
#[test]
fn late_answer_and_an_answer_of_another_kind_are_dropped() {
    let mut hosted = tier3();
    let (_client, window) = mapped(&mut hosted);
    let request = ask(&mut hosted, window, TaskbarAction::SetMinimized(true));
    hosted.advance(100);
    assert!(minimized(&hosted, window), "FloatingPolicy allows");
    hosted.advance(1);
    hosted.answer(&request, Reply::Allow(false));
    assert_eq!(hosted.dropped(), [request.seq]);

    let request = ask(&mut hosted, window, TaskbarAction::SetMinimized(false));
    hosted.answer(&request, Reply::Commands(Vec::new()));
    assert!(
        !minimized(&hosted, window),
        "FloatingPolicy's answer applies"
    );
    assert_eq!(hosted.dropped(), [request.seq]);
}

/// Rows 5 and 6: an answer for a window that went is dropped; a newer request of the same
/// kind wins over the earlier one, whose answer is dropped.
#[test]
fn a_newer_request_of_the_same_kind_wins_and_the_window_went_before_the_answer() {
    let mut hosted = tier3();
    let (mut client, toplevel, window) = mapped_toplevel(&mut hosted);
    let first = ask(&mut hosted, window, TaskbarAction::SetMaximized(true));
    let second = ask(&mut hosted, window, TaskbarAction::SetMaximized(true));
    hosted.answer(&first, Reply::Allow(true));
    assert_eq!(hosted.dropped(), [first.seq]);
    let close = ask(&mut hosted, window, TaskbarAction::Close);

    client.destroy_toplevel(toplevel).expect("destroyed");
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    hosted.answer(&second, Reply::Allow(true));
    hosted.answer(&close, Reply::Allow(true));
    let mut dropped = hosted.dropped();
    dropped.sort_unstable();
    assert_eq!(dropped, [second.seq, close.seq]);
    assert!(hosted.fixture.state().taskbar_settled());
}

/// Rows 0e, 8: a session of version 2 is not asked, nor is FloatingPolicy's in a cut host's
/// stead: FloatingPolicy allows at once.
#[test]
fn a_session_of_version_2_is_not_asked_and_a_cut_host_leaves_floating_the_answer() {
    let mut hosted = Hosted::tier2();
    let (_client, window) = mapped(&mut hosted);
    let _ = hosted.host.pending();
    hosted
        .fixture
        .state_mut()
        .ask_taskbar(window, TaskbarAction::SetMinimized(true));
    assert!(minimized(&hosted, window), "at once");
    assert_eq!(taskbar_requests(&mut hosted), []);

    let mut hosted = tier3();
    let (_client, window) = mapped(&mut hosted);
    let _request = ask(&mut hosted, window, TaskbarAction::SetMinimized(true));
    let conn = hosted.conn;
    hosted.fixture.state_mut().close_policy(conn);
    assert!(
        minimized(&hosted, window),
        "FloatingPolicy's answer at once"
    );
    hosted
        .fixture
        .state_mut()
        .ask_taskbar(window, TaskbarAction::SetMinimized(false));
    assert!(!minimized(&hosted, window), "FloatingPolicy decides");
}

/// Rows 0f and 9: an activation waits for the unlock unasked; one allowed while locked waits
/// with its commands, which apply with it then.
#[test]
fn an_activate_while_locked_waits_for_the_unlock_with_its_commands() {
    let mut hosted = tier3();
    let (_client, window) = mapped(&mut hosted);
    let _ = hosted.host.pending();
    hosted.fixture.state_mut().activation_lock_changed(true);
    hosted
        .fixture
        .state_mut()
        .ask_taskbar(window, TaskbarAction::Activate);
    assert_eq!(taskbar_requests(&mut hosted), [], "not asked while locked");
    hosted.fixture.state_mut().activation_lock_changed(false);
    let request = hosted.request();
    assert!(matches!(
        request.kind,
        RequestKind::Toplevel(t) if t.action == ToplevelAction::Activate
    ));

    hosted.fixture.state_mut().activation_lock_changed(true);
    hosted.answer_along(&request, Reply::Allow(true), vec![tag(window, "along")]);
    assert_eq!(tag_of(&hosted, window), "", "it waits");
    hosted.fixture.state_mut().activation_lock_changed(false);
    assert_eq!(tag_of(&hosted, window), "along");
    assert_eq!(hosted.fixture.state().window_focus(), Some(window));
    assert!(hosted.fixture.state().taskbar_settled());
}

/// Rows 0c and 6 (CP-M6-2, E2-1): a newer request of the same kind that changes nothing is
/// not asked, but it still wins: the pending one's answer is dropped with its commands.
#[test]
fn a_newer_request_that_changes_nothing_cancels_the_pending_one() {
    let mut hosted = tier3();
    let (_client, window) = mapped(&mut hosted);
    let first = ask(&mut hosted, window, TaskbarAction::SetMinimized(true));
    hosted
        .fixture
        .state_mut()
        .ask_taskbar(window, TaskbarAction::SetMinimized(false));
    assert_eq!(taskbar_requests(&mut hosted), [], "not asked");
    hosted.answer_along(&first, Reply::Allow(true), vec![tag(window, "first")]);
    assert!(!minimized(&hosted, window), "the newer request won");
    assert_eq!(tag_of(&hosted, window), "", "its commands are dropped");
    assert_eq!(hosted.dropped(), [first.seq]);
    assert!(hosted.fixture.state().taskbar_settled());
}

/// Rows 0c, 3 and 6 (CP-M6-2, E2-1): a request cancelled by a newer one that changes nothing
/// is not answered in the host's stead when it times out.
#[test]
fn a_cancelled_request_is_not_allowed_when_it_times_out() {
    let mut hosted = tier3();
    let (_client, window) = mapped(&mut hosted);
    let first = ask(&mut hosted, window, TaskbarAction::SetMinimized(true));
    hosted
        .fixture
        .state_mut()
        .ask_taskbar(window, TaskbarAction::SetMinimized(false));
    hosted.advance(100);
    assert!(
        !minimized(&hosted, window),
        "FloatingPolicy does not allow it"
    );
    hosted.advance(1);
    hosted.answer(&first, Reply::Allow(true));
    assert!(!minimized(&hosted, window));
    assert_eq!(hosted.dropped(), [first.seq]);
    assert!(hosted.fixture.state().taskbar_settled());
}

/// Rows 0f and 6 (CP-M6-2, E2-1): an activation while locked cancels the pending one of the
/// same window, whose answer is dropped with its commands; the newer one is asked at the
/// unlock.
#[test]
fn an_activate_while_locked_cancels_the_pending_one() {
    let mut hosted = tier3();
    let (_client, window) = mapped(&mut hosted);
    let first = ask(&mut hosted, window, TaskbarAction::Activate);
    hosted.fixture.state_mut().activation_lock_changed(true);
    hosted
        .fixture
        .state_mut()
        .ask_taskbar(window, TaskbarAction::Activate);
    assert_eq!(taskbar_requests(&mut hosted), [], "not asked while locked");
    hosted.answer_along(&first, Reply::Allow(true), vec![tag(window, "first")]);
    assert_eq!(hosted.dropped(), [first.seq]);
    hosted.fixture.state_mut().activation_lock_changed(false);
    let asked = taskbar_requests(&mut hosted);
    assert!(
        matches!(asked[..], [(seq, ToplevelAction::Activate)] if seq != first.seq),
        "asked anew at the unlock: {asked:?}"
    );
    assert_eq!(
        tag_of(&hosted, window),
        "",
        "the first one's commands are dropped"
    );
}

/// CP-M6-2 E2-3 (row 1, J-3840): an allowed maximize or fullscreen goes the client's way
/// after the commands along the answer, its transition chosen by the rules of trigger
/// `STATE` as those commands left them: rules declared along it (with a tag) choose it, and
/// a reset along it takes the rules away, so the configuration does.
#[test]
fn the_commands_along_an_allowed_state_change_choose_its_transition() {
    use crate::app::transitions::{TransitionChoice, TransitionTarget};
    use koke_policy::contract::{AnimationRule, AnimationSpec, AnimationTrigger, Effect};
    let mut hosted = tier3();
    let (_client, window) = mapped(&mut hosted);
    let at_once = AnimationRule {
        trigger: AnimationTrigger::State,
        window_match: None,
        spec: AnimationSpec {
            effect: Effect::None,
            duration_ms: 0,
            curve: None,
            params: None,
            user_effect: None,
        },
    };
    let last_taken = |hosted: &Hosted| hosted.fixture.state().transitions.taken().last().cloned();

    let request = ask(&mut hosted, window, TaskbarAction::SetMaximized(true));
    let along = vec![
        Command::SetAnimationRules(vec![at_once]),
        tag(window, "along"),
    ];
    hosted.answer_along(&request, Reply::Allow(true), along);
    assert_eq!(tag_of(&hosted, window), "along");
    assert_eq!(
        last_taken(&hosted),
        Some((TransitionTarget::Resize(window), TransitionChoice::AtOnce)),
        "the rule declared along it"
    );

    let fullscreen = TaskbarAction::SetFullscreen {
        fullscreen: true,
        output: None,
    };
    let request = ask(&mut hosted, window, fullscreen);
    hosted.answer_along(
        &request,
        Reply::Allow(true),
        vec![Command::ResetDeclarations],
    );
    assert_eq!(
        last_taken(&hosted),
        Some((
            TransitionTarget::Resize(window),
            TransitionChoice::Configured
        )),
        "the rules the reset along it left: none"
    );
    assert_eq!(hosted.dropped(), Vec::<u64>::new());
}

// --- An allowed restore goes the activate way (judgment-log 148, KW1). ---

/// Two windows of their clients placed by the host: the first at the origin, then the
/// second at (600, 0), which has the focus.
fn two_mapped(
    hosted: &mut Hosted,
) -> (
    (TestClient, ClientToplevel, WindowId),
    (TestClient, WindowId),
) {
    let first = mapped_toplevel(hosted);
    let mut client = hosted.fixture.connect().expect("a client");
    hosted.map_placed(&mut client, 600.0, 0.0);
    let second = (hosted.corners().into_iter())
        .map(|(id, _)| id)
        .find(|&id| id != first.2)
        .expect("the second window");
    (first, (client, second))
}

/// The host allows the bar's minimize of `window`.
fn minimize(hosted: &mut Hosted, window: WindowId) {
    let request = ask(hosted, window, TaskbarAction::SetMinimized(true));
    hosted.answer(&request, Reply::Allow(true));
    assert!(minimized(hosted, window));
}

fn outcomes(hosted: &Hosted) -> Vec<Outcome> {
    (hosted.fixture.state().activation_outcomes().iter())
        .map(|&(_, outcome)| outcome)
        .collect()
}

fn focus(hosted: &Hosted) -> Option<WindowId> {
    hosted.fixture.state().window_focus()
}

/// `client`'s `toplevel` maps again; whether its window is minimized then.
fn remapped_minimized(
    hosted: &mut Hosted,
    client: &mut TestClient,
    toplevel: ClientToplevel,
    window: WindowId,
) -> bool {
    client
        .ack_configure_and_attach(toplevel)
        .expect("mapped again");
    hosted.fixture.roundtrip(client).expect("a roundtrip");
    assert!(hosted.fixture.state().windows().is_mapped(window));
    minimized(hosted, window)
}

/// Row 1 (judgment-log 148): the host allows a restore with a tag along: the tag first, then
/// the window is restored, raised and focused, as an allowed activate is, and nothing is
/// dropped.
#[test]
fn an_allowed_restore_is_an_activation_after_its_commands() {
    let mut hosted = tier3();
    let ((_client, _toplevel, window), (_c, other)) = two_mapped(&mut hosted);
    minimize(&mut hosted, window);
    assert_eq!(focus(&hosted), Some(other));

    let request = ask(&mut hosted, window, TaskbarAction::SetMinimized(false));
    assert!(matches!(
        request.kind,
        RequestKind::Toplevel(t) if t.action == ToplevelAction::SetMinimized(false)
    ));
    hosted.answer_along(&request, Reply::Allow(true), vec![tag(window, "along")]);

    assert_eq!(focus(&hosted), Some(window));
    assert_eq!(outcomes(&hosted).last(), Some(&Outcome::Activated));
    assert_eq!(tag_of(&hosted, window), "along");
    assert!(!minimized(&hosted, window));
    assert_eq!(hosted.fixture.state().windows().world().stack[0], window);
    assert!(hosted.fixture.state().taskbar_settled());
    assert_eq!(hosted.dropped(), Vec::<u64>::new());
}

/// D3 (judgment-log 148): the host decided on a minimized window; restored meanwhile by the
/// host's own command, the window is still raised and focused at the answer, as a late
/// answer to an activate is.
#[test]
fn a_restore_answered_after_the_window_was_restored_still_activates_it() {
    let mut hosted = tier3();
    let ((_client, _toplevel, window), (_c, other)) = two_mapped(&mut hosted);
    minimize(&mut hosted, window);
    let request = ask(&mut hosted, window, TaskbarAction::SetMinimized(false));
    hosted.send(vec![Command::SetMinimized {
        id: bridge::policy_window(window),
        minimized: false,
        transition: None,
    }]);
    assert!(!minimized(&hosted, window));
    assert_eq!(focus(&hosted), Some(other));

    hosted.answer(&request, Reply::Allow(true));

    assert_eq!(focus(&hosted), Some(window));
    assert_eq!(outcomes(&hosted).last(), Some(&Outcome::Activated));
}

/// Row 9 (judgment-log 148): a restore allowed while the session is locked waits for the
/// unlock with its commands, and is an activation then.
#[test]
fn an_allowed_restore_while_locked_waits_for_the_unlock_with_its_commands() {
    let mut hosted = tier3();
    let ((_client, _toplevel, window), (_c, other)) = two_mapped(&mut hosted);
    minimize(&mut hosted, window);
    let request = ask(&mut hosted, window, TaskbarAction::SetMinimized(false));
    hosted.fixture.state_mut().activation_lock_changed(true);

    hosted.answer_along(&request, Reply::Allow(true), vec![tag(window, "along")]);
    assert_eq!(
        (minimized(&hosted, window), tag_of(&hosted, window)),
        (true, String::new()),
        "it waits"
    );
    assert_eq!(focus(&hosted), Some(other));

    hosted.fixture.state_mut().activation_lock_changed(false);
    assert_eq!(tag_of(&hosted, window), "along");
    assert!(!minimized(&hosted, window));
    assert_eq!(focus(&hosted), Some(window));
    assert!(hosted.fixture.state().taskbar_settled());
    assert_eq!(hosted.dropped(), Vec::<u64>::new());
}

/// Row 2: a refused restore applies its commands alone.
#[test]
fn a_refused_restore_applies_its_commands_alone() {
    let mut hosted = tier3();
    let ((_client, _toplevel, window), (_c, other)) = two_mapped(&mut hosted);
    minimize(&mut hosted, window);
    let request = ask(&mut hosted, window, TaskbarAction::SetMinimized(false));

    hosted.answer_along(&request, Reply::Allow(false), vec![tag(window, "refused")]);

    assert_eq!(tag_of(&hosted, window), "refused");
    assert!(minimized(&hosted, window));
    assert_eq!(focus(&hosted), Some(other));
    assert!(!outcomes(&hosted).contains(&Outcome::Activated));
}

/// D3 (judgment-log 148): a window its client unmapped before the answer (an application
/// hiding in its tray) is only restored: its next map shows it, and nothing is activated.
#[test]
fn an_allowed_restore_answered_after_its_window_unmapped_restores_it_without_the_focus() {
    let mut hosted = tier3();
    let ((mut client, toplevel, window), _other) = two_mapped(&mut hosted);
    minimize(&mut hosted, window);
    let request = ask(&mut hosted, window, TaskbarAction::SetMinimized(false));
    client.unmap(toplevel).expect("unmapped");
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(!hosted.fixture.state().windows().is_mapped(window));

    hosted.answer(&request, Reply::Allow(true));

    assert!(!outcomes(&hosted).contains(&Outcome::Activated));
    assert!(!remapped_minimized(
        &mut hosted,
        &mut client,
        toplevel,
        window
    ));
}

/// FOCUS#8 (chapter 151): the restore of a window its client unmapped before the answer gives
/// that window no focus, but a workspace switch along it moves the focus as any switch does:
/// off the focused window it hides, to the most recently focused window still shown, on any
/// output (two outputs: the next test).
#[test]
fn an_unmapped_windows_restore_leaves_the_focus_to_the_switch_along_it() {
    let mut hosted = tier3();
    let ((mut client, toplevel, restored), (_c, focused)) = two_mapped(&mut hosted);
    let mut client_c = hosted.fixture.connect().expect("a client");
    hosted.map_placed(&mut client_c, 300.0, 300.0);
    let shown_later = (hosted.corners().into_iter())
        .map(|(id, _)| id)
        .find(|&id| id != restored && id != focused)
        .expect("the third window");
    let output = PolicyOutputId(hosted.fixture.output_id().0);
    let show = |group: u32| Command::ActivateGroup {
        output,
        group: GroupId(group),
        transition: None,
    };
    let put = |id: WindowId, group: u32| Command::SetGroup {
        id: bridge::policy_window(id),
        group: Some(GroupId(group)),
    };
    let focus_on = |id: WindowId| Command::Focus {
        id: bridge::policy_window(id),
    };
    let groups = (1..=2)
        .map(|n| GroupDecl {
            id: GroupId(n),
            name: format!("{n}"),
            output: None,
            cell: Some(GridCell {
                column: n - 1,
                row: 0,
            }),
        })
        .collect();
    hosted.send(vec![
        Command::ResetDeclarations,
        Command::DeclareGroups(groups),
        put(restored, 2),
        put(focused, 1),
        put(shown_later, 2),
        show(2),
        focus_on(shown_later),
    ]);
    minimize(&mut hosted, restored);
    hosted.send(vec![show(1), focus_on(focused)]);
    assert_eq!(focus(&hosted), Some(focused));
    let request = ask(&mut hosted, restored, TaskbarAction::SetMinimized(false));
    client.unmap(toplevel).expect("unmapped");
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(!hosted.fixture.state().windows().is_mapped(restored));

    hosted.answer_along(&request, Reply::Allow(true), vec![show(2)]);

    assert_eq!(
        focus(&hosted),
        Some(shown_later),
        "the switch moves the focus off the window it hides"
    );
    assert!(!outcomes(&hosted).contains(&Outcome::Activated));
    assert!(!remapped_minimized(
        &mut hosted,
        &mut client,
        toplevel,
        restored
    ));
}

/// PN-2 of chapter 151's CP3 review (FOCUS#8 on two outputs): the switch along the restore of
/// a window its client unmapped hands the focus off the window it hides to the most recently
/// focused window still shown, on any output: `x` on the other output, focused after `b` of
/// the ワークスペース the switch shows.
#[test]
fn an_unmapped_windows_restore_hands_the_focus_to_the_latest_window_on_any_output() {
    let mut hosted = Hosted::speaking(
        Fixture::two_outputs().expect("a fixture"),
        RemoteLimits::default(),
        3,
    );
    let ((mut client, toplevel, restored), (_c, focused)) = two_mapped(&mut hosted);
    let mut client_b = hosted.fixture.connect().expect("a client");
    hosted.map_placed(&mut client_b, 300.0, 300.0);
    let mut client_x = hosted.fixture.connect().expect("a client");
    hosted.map_placed(&mut client_x, 1600.0, 100.0);
    let others: Vec<_> = (hosted.corners().into_iter())
        .filter(|&(id, _)| id != restored && id != focused)
        .collect();
    let (Some(&(x, _)), Some(&(b, _))) = (
        others.iter().find(|(_, at)| at.x() >= 1280.0),
        others.iter().find(|(_, at)| at.x() < 1280.0),
    ) else {
        panic!("a window on each output: {others:?}");
    };
    let [left, right] = hosted.fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    let show = |output: crate::input::OutputId, group: u32| Command::ActivateGroup {
        output: PolicyOutputId(output.0),
        group: GroupId(group),
        transition: None,
    };
    let put = |id: WindowId, group: u32| Command::SetGroup {
        id: bridge::policy_window(id),
        group: Some(GroupId(group)),
    };
    let focus_on = |id: WindowId| Command::Focus {
        id: bridge::policy_window(id),
    };
    let groups = (1..=3)
        .map(|n| GroupDecl {
            id: GroupId(n),
            name: format!("{n}"),
            output: None,
            cell: Some(GridCell {
                column: n - 1,
                row: 0,
            }),
        })
        .collect();
    hosted.send(vec![
        Command::ResetDeclarations,
        Command::DeclareGroups(groups),
        put(restored, 2),
        put(b, 2),
        put(focused, 1),
        put(x, 3),
        show(left, 2),
        show(right, 3),
        focus_on(b),
    ]);
    minimize(&mut hosted, restored);
    hosted.send(vec![focus_on(x)]);
    hosted.send(vec![show(left, 1), focus_on(focused)]);
    assert_eq!(focus(&hosted), Some(focused));
    let request = ask(&mut hosted, restored, TaskbarAction::SetMinimized(false));
    client.unmap(toplevel).expect("unmapped");
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(!hosted.fixture.state().windows().is_mapped(restored));

    hosted.answer_along(&request, Reply::Allow(true), vec![show(left, 2)]);

    assert!(
        hosted.fixture.state().windows().is_shown(b),
        "the premise: the switch shows `b`"
    );
    assert_eq!(
        focus(&hosted),
        Some(x),
        "the most recently focused window still shown, on the other output"
    );
}

/// D3 and D4 (judgment-log 148): a restore that waited for the unlock is replayed with its own
/// action: its window, unmapped meanwhile, is only restored, and nothing is activated.
#[test]
fn a_restore_that_waited_for_the_unlock_of_a_window_that_unmapped_restores_it_without_the_focus() {
    let mut hosted = tier3();
    let ((mut client, toplevel, window), _other) = two_mapped(&mut hosted);
    minimize(&mut hosted, window);
    let request = ask(&mut hosted, window, TaskbarAction::SetMinimized(false));
    hosted.fixture.state_mut().activation_lock_changed(true);
    hosted.answer(&request, Reply::Allow(true));
    client.unmap(toplevel).expect("unmapped");
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");

    hosted.fixture.state_mut().activation_lock_changed(false);

    assert!(!outcomes(&hosted).contains(&Outcome::Activated));
    assert!(hosted.fixture.state().taskbar_settled());
    assert!(!remapped_minimized(
        &mut hosted,
        &mut client,
        toplevel,
        window
    ));
}

/// An allowed activate of a window unmapped before the answer goes on as before
/// (judgment-log 148's review B1: no panic); it is recorded not focused (FOCUS#3 of chapter
/// 151: it was recorded activated).
#[test]
fn an_allowed_activate_answered_after_its_window_unmapped_goes_on_as_before() {
    let mut hosted = tier3();
    let ((mut client, toplevel, window), _other) = two_mapped(&mut hosted);
    let request = ask(&mut hosted, window, TaskbarAction::Activate);
    client.unmap(toplevel).expect("unmapped");
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");

    hosted.answer(&request, Reply::Allow(true));

    assert_eq!(outcomes(&hosted).last(), Some(&Outcome::NotFocused));
    assert!(hosted.fixture.state().taskbar_settled());
}

/// An allowed activate that waited for the unlock, of a window unmapped meanwhile, goes on
/// as before at the unlock (judgment-log 148's review B1); it is recorded not focused
/// (FOCUS#3 of chapter 151).
#[test]
fn an_allowed_activate_replayed_at_the_unlock_after_an_unmap_goes_on_as_before() {
    let mut hosted = tier3();
    let ((mut client, toplevel, window), _other) = two_mapped(&mut hosted);
    let request = ask(&mut hosted, window, TaskbarAction::Activate);
    hosted.fixture.state_mut().activation_lock_changed(true);
    hosted.answer(&request, Reply::Allow(true));
    client.unmap(toplevel).expect("unmapped");
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");

    hosted.fixture.state_mut().activation_lock_changed(false);

    assert_eq!(outcomes(&hosted).last(), Some(&Outcome::NotFocused));
    assert!(hosted.fixture.state().taskbar_settled());
}

/// Row 6 for a restore that waits for the unlock (judgment-log 148's review M5): the bar's
/// minimize of the still minimized window changes nothing and is not asked (row 0c), but it
/// wins: at the unlock the window stays minimized, and the restore's answer is dropped with
/// its commands.
#[test]
fn a_minimize_while_a_restore_waits_for_the_unlock_cancels_it() {
    let mut hosted = tier3();
    let ((_client, _toplevel, window), (_c, other)) = two_mapped(&mut hosted);
    minimize(&mut hosted, window);
    let request = ask(&mut hosted, window, TaskbarAction::SetMinimized(false));
    hosted.fixture.state_mut().activation_lock_changed(true);
    hosted.answer_along(&request, Reply::Allow(true), vec![tag(window, "along")]);
    assert!(minimized(&hosted, window), "it waits");

    hosted
        .fixture
        .state_mut()
        .ask_taskbar(window, TaskbarAction::SetMinimized(true));
    let told = hosted.host.pending();
    assert!(
        !told.iter().any(|msg| matches!(msg, ToPolicy::Request(_))),
        "not asked: {told:?}"
    );
    hosted.fixture.state_mut().activation_lock_changed(false);

    assert_eq!(
        (minimized(&hosted, window), focus(&hosted)),
        (true, Some(other))
    );
    assert_eq!(tag_of(&hosted, window), "", "its commands are dropped");
    let dropped = ToPolicy::Event(Event::AnswerDropped { seq: request.seq });
    assert!(told.contains(&dropped), "{told:?}");
    assert_eq!(hosted.dropped(), Vec::<u64>::new());
    assert!(hosted.fixture.state().taskbar_settled());
}

/// FOCUS#3: an allowed restore whose commands along hide the window and focus another one
/// (an answer that contradicts itself) leaves the focus where they put it, and is recorded
/// as not focused, not as an activation.
#[test]
fn an_allowed_restore_whose_along_moves_the_focus_records_no_activation() {
    let mut hosted = tier3();
    let ((_client, _toplevel, window), (_c, other)) = two_mapped(&mut hosted);
    minimize(&mut hosted, window);
    let request = ask(&mut hosted, window, TaskbarAction::SetMinimized(false));

    let along = vec![
        Command::SetVisible {
            id: bridge::policy_window(window),
            visible: false,
        },
        Command::Focus {
            id: bridge::policy_window(other),
        },
    ];
    hosted.answer_along(&request, Reply::Allow(true), along);

    assert_eq!(focus(&hosted), Some(other));
    assert_eq!(outcomes(&hosted).last(), Some(&Outcome::NotFocused));
}

/// FOCUS#4 (J-12272: each window's latest waits, in the order the requests came): a
/// restore asked before a taskbar's activation of the window, both while the session is
/// locked, is answered after it: the answer does not replace the activation that waits; it
/// is dropped with its commands, and the activation is asked at the unlock.
#[test]
fn a_late_restore_answer_does_not_replace_a_newer_taskbar_request() {
    let mut hosted = tier3();
    let ((_client, _toplevel, window), (_c, other)) = two_mapped(&mut hosted);
    minimize(&mut hosted, window);
    hosted.fixture.state_mut().activation_lock_changed(true);
    let restore = ask(&mut hosted, window, TaskbarAction::SetMinimized(false));
    hosted
        .fixture
        .state_mut()
        .ask_taskbar(window, TaskbarAction::Activate);
    assert_eq!(taskbar_requests(&mut hosted), [], "it waits unasked");

    hosted.answer_along(&restore, Reply::Allow(true), vec![tag(window, "along")]);
    let mut told = hosted.host.pending();
    hosted.fixture.state_mut().activation_lock_changed(false);
    told.extend(hosted.host.pending());

    let dropped = ToPolicy::Event(Event::AnswerDropped { seq: restore.seq });
    assert_eq!(
        told.iter().filter(|msg| **msg == dropped).count(),
        1,
        "the restore's answer is dropped: {told:?}"
    );
    assert_eq!(tag_of(&hosted, window), "", "with its commands");
    let activates: Vec<_> = told
        .iter()
        .filter_map(|msg| match msg {
            ToPolicy::Request(request) => Some(request.clone()),
            _ => None,
        })
        .filter(|request| {
            matches!(&request.kind, RequestKind::Toplevel(t) if t.action == ToplevelAction::Activate)
        })
        .collect();
    assert_eq!(activates.len(), 1, "the activation is asked: {told:?}");
    hosted.answer(&activates[0], Reply::Allow(false));
    assert_eq!(
        (minimized(&hosted, window), focus(&hosted)),
        (true, Some(other))
    );
    assert!(hosted.fixture.state().taskbar_settled());
}
