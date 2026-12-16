// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: the tier-5 compatibility matrix (m8-plan 5's F and 7; m8-stage5-freeze 6.2's (i) and
//! (iv); J-8443), in `tier4_matrix`'s form. Each row is a state directory a kokeWM starts on
//! ([`Start`]), each column the policy host that connects ([`Host`]); a cell is what kokeWM does
//! before the host's first batch and after it ([`Seen`]) and how many times the batch without
//! the default package was warned of. Every fixture is on the product path (the built-ins
//! retired, as a session's backend retires them; config.toml's Wayfire effects).
//!
//! A cell reads `effects open overview simulations ui shadowed -> (the same after the batch);
//! WARNs`, as `tier4_matrix`'s does, but for the overview and the UI. `overview` is what
//! Super+E (config.toml's `expo`) does and what a window carried from the first workspace's tile
//! to the third's then does: `opens` (a declared mode opens and the carry sends nothing: no
//! drop), `sends` (it sends the window into the third workspace; no host to tell),
//! `sends:told` (the host is told `WindowChanged{INTERACTIVE}` without the mode, a session
//! below version 5), `sends:told+mode` (with the mode, version 5), `opens-built-in`, `warns`
//! or `nothing` (`sends:untold` and `opens:told` would be a send the host is not told of and a
//! tell without a send). `shadowed` is how many of the policy's UI's slots are of the fifth
//! stage (a text shadow). The WARNs are the batch's NO_DEFAULT then its NO_DEFAULT_MODES (J-6911). The
//! column of no host has no batch: its "after" is a second window and a second carry.
//!
//! The cells pin today's behaviour, beside `tier4_matrix`'s (the copies of the fourth stage, a
//! copy without its default tier): the user's J-5684 and J-5685 hold as there, and the answers
//! of the fifth stage's questions (judgment-log 126: Q7–Q9 (a), the default expo's
//! `Drop(0) → SendDragged()`) are what the copy of the fifth stage holds.

use std::path::Path;

use koke_geom::{OutputPhysical, Point};
use koke_policy::contract::ui::{UiSlotKind, UiTextShadow};
use koke_policy::contract::{
    ChangeReason, Command, Event, OverviewAction, OverviewInput, OverviewSend, OverviewSendTarget,
    OverviewSendWindow, OverviewSource, OverviewTrigger, OverviewView, ToPolicy, UiDeclare,
    UiSlotId,
};
use sha2::{Digest as _, Sha256};

use super::Hosted;
use super::tier4::{sdk_samples, stage3_decoration, whole_default_package, written};
use super::tier4_matrix::{NO_DEFAULT, NO_DEFAULT_MODES, Session, copy_of, product};
use super::tier4_overview_open::later;
use crate::app::declared_copy::PLACE;
use crate::app::declared_copy::format::HEADER;
use crate::app::overview::{End, Mode};
use crate::app::policy::bridge::policy_window;
use crate::app::policy::remote::RemoteLimits;
use crate::app::ui::test_support::bar;
use crate::fx::Started;
use crate::testkit::client::TestClient;
use crate::testkit::declared_copy::copy_stage;
use crate::testkit::input_codes::{BTN_LEFT, KEY_E, KEY_LEFTMETA};
use crate::testkit::log_capture::capture;
use crate::wm::WindowId;
use crate::wm::groups::GroupId;

/// The state directory a kokeWM starts on.
#[derive(Copy, Clone, Debug)]
enum Start {
    /// Nothing: the first start.
    Empty,
    /// The M6 copy alone (`ui/last-good.bin`), as the user's M6 build leaves it.
    M6CopyOnly,
    /// A declared copy of the fourth stage whose tiers both hold the default package (a
    /// stage-4 host of it; M7's).
    Stage4,
    /// A declared copy of the fifth stage whose tiers both hold the default package with the
    /// expo's drop (a stage-5 host of it), and the UI copy of a decoration with a text shadow.
    Stage5,
    /// That declared copy with its last byte changed (its digest does not match), no UI copy.
    Broken,
}

/// The policy host that connects to the kokeWM.
#[derive(Copy, Clone, Debug)]
enum Host {
    /// None: FloatingPolicy, kokeWM's own declarations.
    None,
    /// A host of the second stage (an M4 to M5b SDK's): its first batch a reset.
    Stage2,
    /// A host of the third stage (an M6 SDK's): its first batch a reset.
    Stage3,
    /// A host of the fourth stage (an M7 SDK's) whose first batch is the whole default package
    /// of the fourth stage.
    Stage4,
    /// A host of the fifth stage whose first batch is the whole default package with the
    /// expo's drop (M8's shipped host).
    Stage5,
    /// A host of the fifth stage built `WithoutDefaultPackage()`: its first batch a reset and
    /// an effect of its own.
    Stage5Without,
}

const HOSTS: [Host; 6] = [
    Host::None,
    Host::Stage2,
    Host::Stage3,
    Host::Stage4,
    Host::Stage5,
    Host::Stage5Without,
];

impl Host {
    /// The version the host speaks; `None`: no host.
    fn version(self) -> Option<u32> {
        match self {
            Self::None => None,
            Self::Stage2 => Some(2),
            Self::Stage3 => Some(3),
            Self::Stage4 => Some(4),
            Self::Stage5 | Self::Stage5Without => Some(5),
        }
    }

    /// The batch it sends first, if it is one.
    fn first_batch(self) -> Option<Vec<Command>> {
        match self {
            Self::None => None,
            Self::Stage2 | Self::Stage3 => Some(vec![Command::ResetDeclarations]),
            Self::Stage4 => Some(whole_default_package()),
            Self::Stage5 => Some(whole_default_package_of_the_fifth_stage()),
            Self::Stage5Without => Some(vec![
                Command::ResetDeclarations,
                sdk_samples().into_iter().nth(1).expect("the fade sample"),
            ]),
        }
    }
}

/// The whole default package as a stage-5 host sends it: [`whole_default_package`] with the
/// expo's drop on its workspaces' tiles, `SendDragged()` (the user's Q7–Q9 (a); J-8675).
fn whole_default_package_of_the_fifth_stage() -> Vec<Command> {
    let mut batch = whole_default_package();
    for command in &mut batch {
        let Command::DeclareOverview(declare) = command else {
            continue;
        };
        let Some(body) = declare.body.as_mut() else {
            continue;
        };
        if body.source != OverviewSource::GroupGrid || body.drag.is_some() {
            continue;
        }
        let tile = (body.nodes.iter())
            .position(|n| n.view == OverviewView::Group && n.for_each)
            .expect("a workspace's tile");
        body.inputs.push(OverviewInput {
            on: OverviewTrigger::Drop(u32::try_from(tile).expect("a place")),
            action: Some(OverviewAction::SendWindow(OverviewSend {
                window: Some(OverviewSendWindow::Dragged),
                to: Some(OverviewSendTarget::UnderPointer),
                follow: false,
            })),
        });
    }
    batch
}

/// A decoration of the fifth stage: [`bar`] whose title bar has a text shadow (no motion or
/// mix of it: what the UI copy keeps, J-8452).
fn shadowed_bar() -> Command {
    let mut decoration = bar(20);
    let title = &mut decoration.root.children[0];
    title.style.as_mut().expect("a style").text_shadows = Some(vec![UiTextShadow {
        color: 0x0000_0066,
        radius: 3.0,
        offset_x: 0.0,
        offset_y: 1.0,
        spread: 0.0,
        blend: None,
    }]);
    Command::UiDeclare(Box::new(UiDeclare {
        slot: UiSlotId(1),
        kind: Some(UiSlotKind::Decoration(decoration)),
        revision: 1,
    }))
}

/// What kokeWM does at one moment of a cell.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct Seen {
    /// `EffectSource`'s name.
    effects: &'static str,
    /// How a new window opens (config.toml zooms it).
    open: &'static str,
    /// What Super+E does, and a carry from the first workspace's tile to the third's.
    overview: &'static str,
    /// Where the simulations come from.
    simulations: &'static str,
    /// How many simulations a move chooses from.
    simulation_count: usize,
    /// How many slots the policy's UI declares.
    ui_slots: usize,
    /// How many of them are of the fifth stage.
    shadowed: usize,
}

impl std::fmt::Display for Seen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self {
            effects,
            open,
            overview,
            simulations,
            simulation_count,
            ui_slots,
            shadowed,
        } = self;
        write!(
            f,
            "{effects} {open} {overview} {simulations}:{simulation_count} ui:{ui_slots} \
             shadowed:{shadowed}"
        )
    }
}

/// What kokeWM does now: a new window of `client` opens, Super+E is pressed and the window is
/// carried in the mode that opens, if one does.
fn seen(session: &mut Session, client: &mut TestClient) -> Seen {
    let id = session.map(client);
    let state = session.fixture().state();
    let open = match state.fx().started(id) {
        Started::AtOnce => "at-once",
        Started::BuiltIn => "built-in",
        Started::Declared { effect, .. } if state.fx().declared_stands_for(effect).is_some() => {
            "default"
        }
        Started::Declared { .. } => "declared",
    };
    let overview = overview(session, id);
    let state = session.fixture().state();
    let ui = state.policy.declarations().ui();
    let shadowed = (ui.slots())
        .filter(|(slot, revision, decoration)| {
            let declare = UiDeclare {
                slot: *slot,
                kind: Some(UiSlotKind::Decoration((*decoration).clone())),
                revision: *revision,
            };
            declare.version() >= 5
        })
        .count();
    Seen {
        effects: state.effect_source().name(),
        open,
        overview,
        simulations: state.simulation_source_name(),
        simulation_count: state.simulation_declarations().0.len(),
        ui_slots: ui.slots().count(),
        shadowed,
    }
}

/// Super+E over the groups on a row; in a declared mode that opens, window `id` (in the first
/// group) is pressed in the first workspace's tile, carried to the third's and let go, and the
/// mode is ended; a host's clock then passes the deadline of an activation the release asked
/// (an expo without a drop picks the window: the input waits for the answer, judgment-log
/// 142). What it did, as the module's doc reads it.
fn overview(session: &mut Session, id: WindowId) -> &'static str {
    session.groups_on_a_row();
    let ((), log) = capture(|| session.fixture().key_combo(&[KEY_LEFTMETA, KEY_E]));
    let Some((mode, output)) = session.fixture().state().overview_shown() else {
        let warned = (log.at_or_above(tracing::Level::WARN).iter())
            .any(|e| e.message.contains("no overview mode opens"));
        return if warned { "warns" } else { "nothing" };
    };
    if !matches!(mode, Mode::Declared(_)) {
        session.fixture().state_mut().end_overview(End::Lock);
        return "opens-built-in";
    }
    if let Session::Hosted(hosted) = session {
        hosted.host.pending();
    }
    let fixture = session.fixture();
    fixture.state_mut().overview_due(later(3000));
    let _scene = fixture.state_mut().scene_at(output, later(3000));
    let rect = fixture.state().windows().rect(id).expect("placed");
    let on_tile = |item: usize, x: f64, y: f64| {
        let open = fixture.state().open_declared(output).expect("open");
        let node = (open.frame.as_ref().expect("a frame").draws().iter())
            .find(|n| n.item.is_some_and(|(i, _)| i == item))
            .expect("the item's node");
        let p: Point<f64, OutputPhysical> = node.map.map(Point::new(x, y)).expect("drawn");
        (p.x(), p.y())
    };
    let from = on_tile(
        0,
        rect.left() + rect.width() / 2.0,
        rect.top() + rect.height() / 2.0,
    );
    let to = on_tile(2, 640.0, 400.0);
    fixture.pointer_at(from.0, from.1);
    fixture.button(BTN_LEFT, true);
    fixture.pointer_at(to.0, to.1);
    fixture.button(BTN_LEFT, false);
    let sent = fixture.state().windows().group(id) == Some(GroupId(3));
    if fixture.state().overview_shown().is_some() {
        fixture.state_mut().end_overview(End::Lock);
    }
    let Session::Hosted(hosted) = session else {
        return if sent { "sends" } else { "opens" };
    };
    hosted.advance(150);
    let told = (hosted.host.pending().into_iter()).find_map(|msg| match msg {
        ToPolicy::Event(Event::WindowChanged {
            info,
            reason: ChangeReason::Interactive,
            overview,
            ..
        }) if info.id == policy_window(id) => Some(overview.is_some()),
        _ => None,
    });
    match (sent, told) {
        (false, None) => "opens",
        (true, None) => "sends:untold",
        (true, Some(false)) => "sends:told",
        (true, Some(true)) => "sends:told+mode",
        (false, Some(_)) => "opens:told",
    }
}

/// A host of `version` sends `batch` on `state`, until the declared copy is written.
fn run(state: &Path, version: u32, batch: Vec<Command>) -> Hosted {
    let mut hosted = Hosted::speaking(product(state), RemoteLimits::default(), version);
    hosted.send(batch);
    assert!(written(&mut hosted, 1), "the declared copy written");
    hosted
}

/// Waits (the host's pings not missed) until the UI copy is in `state`.
fn ui_copy_written(hosted: &mut Hosted, state: &Path) {
    let file = state.join("ui").join("last-good.bin");
    for _ in 0..400 {
        if file.exists() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
        hosted.fixture.settle(&mut []).expect("settled");
    }
    panic!("the UI copy written");
}

/// A state directory of `start`.
fn template(start: Start) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("a state directory");
    let state = dir.path();
    let declared = state.join(PLACE.dir);
    let ui = state.join("ui");
    match start {
        Start::Empty => {}
        Start::M6CopyOnly => {
            let mut hosted = Hosted::speaking(product(state), RemoteLimits::default(), 3);
            hosted.send(vec![Command::UiDeclare(Box::new(UiDeclare {
                slot: UiSlotId(1),
                kind: Some(UiSlotKind::Decoration(stage3_decoration())),
                revision: 1,
            }))]);
            ui_copy_written(&mut hosted, state);
            drop(hosted);
            let _ = std::fs::remove_dir_all(&declared);
        }
        Start::Stage4 => {
            drop(run(state, 4, whole_default_package()));
            assert_eq!(copy_stage(state), Some(4));
            std::fs::remove_dir_all(&ui).expect("the UI copy's directory removed");
        }
        Start::Stage5 | Start::Broken => {
            let mut batch = whole_default_package_of_the_fifth_stage();
            batch.push(shadowed_bar());
            let mut hosted = run(state, 5, batch);
            ui_copy_written(&mut hosted, state);
            drop(hosted);
            assert_eq!(copy_stage(state), Some(5));
            if matches!(start, Start::Broken) {
                std::fs::remove_dir_all(&ui).expect("the UI copy's directory removed");
                let file = declared.join(PLACE.name);
                let mut bytes = std::fs::read(&file).expect("the declared copy");
                let last = bytes.len() - 1;
                bytes[last] ^= 1;
                // Not through `copy_stage`: it reads with the product's checks (J-8853).
                assert_ne!(
                    Sha256::digest(&bytes[HEADER..]).as_slice(),
                    &bytes[HEADER - 32..HEADER],
                    "the copy's digest does not match its body"
                );
                std::fs::write(&file, bytes).expect("written");
            }
        }
    }
    dir
}

/// The cell of `host` on a copy of `template`, as its row's table reads it.
fn cell(template: &Path, host: Host) -> String {
    let state = copy_of(template);
    let (mut session, start_log) = capture(|| {
        let fixture = product(state.path());
        match host.version() {
            None => Session::Alone(Box::new(fixture)),
            Some(version) => Session::Hosted(Box::new(Hosted::speaking(
                fixture,
                RemoteLimits::default(),
                version,
            ))),
        }
    });
    let mut client = session.fixture().connect().expect("a client");
    let before = seen(&mut session, &mut client);
    let batch_log = host.first_batch().map(|batch| {
        let Session::Hosted(hosted) = &mut session else {
            unreachable!("a host's batch");
        };
        capture(|| hosted.send(batch)).1
    });
    let after = seen(&mut session, &mut client);
    let count = |message: &str| {
        start_log.lines(message).len() + batch_log.as_ref().map_or(0, |l| l.lines(message).len())
    };
    let m6 = Path::new("ui").join("last-good.bin");
    match std::fs::read(state.path().join(&m6)) {
        Ok(bytes) => assert!(
            crate::app::ui::last_good::format::stages(&bytes).is_ok(),
            "{host:?}: the UI copy stays one an M6 build reads"
        ),
        Err(_) => assert!(
            !template.join(&m6).exists(),
            "{host:?}: the UI copy is kept"
        ),
    }
    format!(
        "{before} -> {after}; {} {}",
        count(NO_DEFAULT),
        count(NO_DEFAULT_MODES)
    )
}

/// The row of `start`: its cell for each host, in [`HOSTS`]' order.
fn row(start: Start) -> Vec<String> {
    let template = template(start);
    HOSTS
        .iter()
        .map(|host| format!("{host:?}: {}", cell(template.path(), *host)))
        .collect()
}

/// (i), (iv) and the hosts of M8 on the first start: nothing copied. With no host, and with a
/// host of the second or third stage (J-5684's (a)), kokeWM stays on the emergency path:
/// at-once opens, no overview mode (the key warned once a session), no wobble. A stage-4
/// host's batch of its default package moves every part to its declarations, and its expo
/// sends nothing (no drop); a stage-5 host's (M8's shipped one) sends the carried window and
/// tells the host with the mode. One of the fifth stage without the default package is warned
/// of once, as `tier4_matrix`'s of the fourth (J-5685).
#[test]
fn the_matrix_on_an_empty_state_directory() {
    assert_eq!(
        row(Start::Empty),
        [
            "None: emergency at-once warns none:0 ui:0 shadowed:0 -> emergency at-once nothing none:0 ui:0 shadowed:0; 0 0",
            "Stage2: emergency at-once warns none:0 ui:0 shadowed:0 -> emergency at-once nothing none:0 ui:0 shadowed:0; 0 0",
            "Stage3: emergency at-once warns none:0 ui:0 shadowed:0 -> emergency at-once nothing none:0 ui:0 shadowed:0; 0 0",
            "Stage4: emergency at-once warns declared:0 ui:0 shadowed:0 -> declared default opens declared:1 ui:0 shadowed:0; 0 0",
            "Stage5: emergency at-once warns declared:0 ui:0 shadowed:0 -> declared default sends:told+mode declared:1 ui:0 shadowed:0; 0 0",
            "Stage5Without: emergency at-once warns declared:0 ui:0 shadowed:0 -> declared built-in nothing declared:0 ui:0 shadowed:0; 1 0",
        ]
    );
}

/// The user's move from M6 (the M6 copy alone): the first start's cells, and the M6 copy's
/// decoration (its one slot, of the third stage) is the policy's UI from the start until a
/// host's batch, but while a host of the second stage speaks: that host can neither declare a
/// UI nor reset one, so kokeWM's own UI applies from its welcome (m6-stage3-freeze 2). The UI
/// copy stays one an M6 build reads.
#[test]
fn the_matrix_on_the_m6_copy_alone() {
    assert_eq!(
        row(Start::M6CopyOnly),
        [
            "None: emergency at-once warns none:0 ui:1 shadowed:0 -> emergency at-once nothing none:0 ui:1 shadowed:0; 0 0",
            "Stage2: emergency at-once warns none:0 ui:0 shadowed:0 -> emergency at-once nothing none:0 ui:0 shadowed:0; 0 0",
            "Stage3: emergency at-once warns none:0 ui:1 shadowed:0 -> emergency at-once nothing none:0 ui:0 shadowed:0; 0 0",
            "Stage4: emergency at-once warns declared:0 ui:1 shadowed:0 -> declared default opens declared:1 ui:0 shadowed:0; 0 0",
            "Stage5: emergency at-once warns declared:0 ui:1 shadowed:0 -> declared default sends:told+mode declared:1 ui:0 shadowed:0; 0 0",
            "Stage5Without: emergency at-once warns declared:0 ui:1 shadowed:0 -> declared built-in nothing declared:0 ui:0 shadowed:0; 1 0",
        ]
    );
}

/// A copy of the fourth stage (M7 wrote it, or M8 with a host of the fourth stage):
/// `tier4_matrix`'s healthy row, a host of the second stage as one of the third (the copy's
/// default tier: J-6260, J-6293). Its expo has no drop: a carry sends nothing, whatever host
/// speaks, until a stage-5 host's batch of the default package of the fifth stage, whose expo
/// sends and tells the mode. A stage-5 host without the default package is not warned of (the
/// copy holds a default tier) and, after its batch, opens no mode (its set holds none).
#[test]
fn the_matrix_on_a_stage_4_copy() {
    assert_eq!(
        row(Start::Stage4),
        [
            "None: declared default opens declared:1 ui:0 shadowed:0 -> declared default opens declared:1 ui:0 shadowed:0; 0 0",
            "Stage2: default default opens default:1 ui:0 shadowed:0 -> default default opens default:1 ui:0 shadowed:0; 0 0",
            "Stage3: default default opens default:1 ui:0 shadowed:0 -> default default opens default:1 ui:0 shadowed:0; 0 0",
            "Stage4: declared default opens declared:1 ui:0 shadowed:0 -> declared default opens declared:1 ui:0 shadowed:0; 0 0",
            "Stage5: declared default opens declared:1 ui:0 shadowed:0 -> declared default sends:told+mode declared:1 ui:0 shadowed:0; 0 0",
            "Stage5Without: declared default opens declared:1 ui:0 shadowed:0 -> declared built-in warns declared:0 ui:0 shadowed:0; 0 0",
        ]
    );
}

/// A copy of the fifth stage (a stage-5 host of the default package with the expo's drop and
/// a decoration with a text shadow wrote it): its now tier is the policy's from the start, and
/// its expo sends the carried window with no host. A host of the second or third stage leaves
/// kokeWM's own declarations, the copy's default tier, whose expo sends too (J-8413): the host
/// is told without the mode (version 5's). A stage-4 host (an M7 SDK's) is told without the
/// mode while the copy's tier stands, and its batch of the fourth stage's default package takes
/// the drop away (6.2's (i): no send). The UI copy's decoration holds its text shadow until a
/// host's batch (none of them declares a UI), but while a host of the second stage speaks
/// (kokeWM's own UI). A stage-5 host without the default package is not warned of and, after
/// its batch, opens no mode.
#[test]
fn the_matrix_on_a_stage_5_copy() {
    assert_eq!(
        row(Start::Stage5),
        [
            "None: declared default sends declared:1 ui:1 shadowed:1 -> declared default sends declared:1 ui:1 shadowed:1; 0 0",
            "Stage2: default default sends:told default:1 ui:0 shadowed:0 -> default default sends:told default:1 ui:0 shadowed:0; 0 0",
            "Stage3: default default sends:told default:1 ui:1 shadowed:1 -> default default sends:told default:1 ui:0 shadowed:0; 0 0",
            "Stage4: declared default sends:told declared:1 ui:1 shadowed:1 -> declared default opens declared:1 ui:0 shadowed:0; 0 0",
            "Stage5: declared default sends:told+mode declared:1 ui:1 shadowed:1 -> declared default sends:told+mode declared:1 ui:0 shadowed:0; 0 0",
            "Stage5Without: declared default sends:told+mode declared:1 ui:1 shadowed:1 -> declared built-in warns declared:0 ui:0 shadowed:0; 0 0",
        ]
    );
}

/// A broken copy of the fifth stage (its UI copy gone too) is not read (WARN): every cell is
/// the first start's.
#[test]
fn the_matrix_on_a_broken_stage_5_copy() {
    assert_eq!(row(Start::Broken), row(Start::Empty));
}
