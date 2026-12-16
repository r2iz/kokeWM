// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: the tier-4 compatibility matrix (m7-plan 6's F; m7-stage4-freeze 6.2's (i), (iv) and
//! (v); CX3-8; J-5570). Each row is a state directory a kokeWM starts on ([`Start`]), each
//! column the policy host that connects ([`Host`]); a cell is what kokeWM does before the
//! host's first batch and after it ([`Seen`]: where the effects come from, how a window
//! opens, what Super+E does, where the simulations come from) and how many times the batch
//! without the default package was warned of. Every fixture is on the product path (the
//! built-ins retired, as a session's backend retires them; config.toml's Wayfire effects).
//!
//! A cell reads `effects open overview simulations ui -> (the same after the batch); WARNs`:
//! `open` is `at-once`, `built-in`, `default` (a default package's effect stands in for the
//! built-in) or `declared` (a policy's own effect); `overview` is `opens` (a declared mode),
//! `opens-built-in` (one of kokeWM's own modes), `warns` (no mode opens; the key's WARN, said
//! once a session) or `nothing` (no mode opens, already warned); `simulations` is the source
//! and, after the colon, how many simulations a move chooses from (0: nothing wobbles); `ui`
//! is how many slots of the policy's UI decorate windows (the M6 copy's, before a host's
//! batch); the WARNs are the batch's NO_DEFAULT then its NO_DEFAULT_MODES (J-6911). The column
//! of no host has no batch: its "after" is a second window and a second press.
//!
//! The cells pin today's behaviour. They follow the user's J-5684 (a host of the third stage
//! alone: the emergency path's at-once transitions and no overview mode, a known difference)
//! and J-5685 (a host of the fourth stage without the default package: the WARN once), and
//! name the unanswered questions they rest on (m7-plan 12; F's scout plan 5): B2 (J-6296,
//! J-6313: a policy without the default package runs on the copy's default tier, its own
//! effects' built-in choices by the built-in code), A10 (the shipped host speaks stages 2 to
//! 4: the third stage's column stands for an M6 SDK's host; the second stage's cells are
//! `tier2`'s) and B1/J-6365 (the writer's race: a batch without the default package within the
//! copy's one-second batching window leaves no default tier; these cells never write within
//! it).

use std::path::Path;

use koke_policy::contract::ui::UiSlotKind;
use koke_policy::contract::{
    Command, GridCell, GroupDecl, GroupId as PolicyGroupId, PolicyOutputId, UiDeclare, UiSlotId,
};

use super::Hosted;
use super::tier4::{sdk_samples, stage3_decoration, whole_default_package, written};
use crate::app::declared_copy::PLACE;
use crate::app::declared_copy::source::BuiltIns;
use crate::app::policy::bridge::policy_window;
use crate::app::policy::remote::RemoteLimits;
use crate::fx::{Started, TransitionDefaults};
use crate::testkit::client::TestClient;
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::{KEY_E, KEY_LEFTMETA};
use crate::testkit::log_capture::capture;
use crate::wm::WindowId;

/// What kokeWM warns once of a fourth stage's batch without the default package's effects.
pub(super) const NO_DEFAULT: &str = "the policy declares no default package and kokeWM's copy \
                                     holds no default tier: without a host, kokeWM's effects \
                                     run at once (declare the default package; warned once)";
/// What it warns once of one without the default package's overview modes (J-6911).
pub(super) const NO_DEFAULT_MODES: &str = "the policy declares no overview mode of the default \
                                           package and kokeWM's copy holds no default tier: \
                                           without a host, no overview mode opens (declare the \
                                           default package; warned once)";

/// The state directory a kokeWM starts on.
#[derive(Copy, Clone, Debug)]
enum Start {
    /// Nothing: the first start.
    Empty,
    /// The M6 copy alone (`ui/last-good.bin`), as the user's M6 build leaves it.
    M6CopyOnly,
    /// A declared copy whose tiers both hold the default package (a stage-4 host of it).
    Healthy,
    /// That copy with its last byte changed (its digest does not match).
    Broken,
    /// A declared copy of a now tier alone (a stage-4 host without the default package).
    NoDefaultTier,
}

/// The policy host that connects to the kokeWM.
#[derive(Copy, Clone, Debug)]
enum Host {
    /// None: FloatingPolicy, kokeWM's own declarations.
    None,
    /// A host of the third stage (an M6 SDK's): its first batch a reset.
    Stage3,
    /// A host of the fourth stage whose first batch is the whole default package.
    Stage4,
    /// A host of the fourth stage built `WithoutDefaultPackage()`: its first batch a reset and
    /// an effect of its own.
    Stage4Without,
}

const HOSTS: [Host; 4] = [Host::None, Host::Stage3, Host::Stage4, Host::Stage4Without];

/// What kokeWM does at one moment of a cell.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct Seen {
    /// `EffectSource`'s name.
    effects: &'static str,
    /// How a new window opens (config.toml zooms it).
    open: &'static str,
    /// What Super+E (config.toml's `expo`) does.
    overview: &'static str,
    /// Where the simulations come from.
    simulations: &'static str,
    /// How many simulations a move chooses from.
    simulation_count: usize,
    /// How many slots the policy's UI declares.
    ui_slots: usize,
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
        } = self;
        write!(
            f,
            "{effects} {open} {overview} {simulations}:{simulation_count} ui:{ui_slots}"
        )
    }
}

/// A kokeWM on the product path on `state`, with or without a host.
pub(super) enum Session {
    Alone(Box<Fixture>),
    Hosted(Box<Hosted>),
}

impl Session {
    pub(super) fn fixture(&mut self) -> &mut Fixture {
        match self {
            Self::Alone(fixture) => fixture.as_mut(),
            Self::Hosted(hosted) => &mut hosted.fixture,
        }
    }

    /// Maps a window of `client` (a host places it): its id.
    pub(super) fn map(&mut self, client: &mut TestClient) -> WindowId {
        let before: Vec<WindowId> = self
            .fixture()
            .state()
            .windows()
            .iter()
            .map(|(id, _)| id)
            .collect();
        match self {
            Self::Alone(fixture) => {
                fixture.map_toplevel(client).expect("a toplevel");
            }
            Self::Hosted(hosted) => {
                let x = 100.0 * before.len() as f64;
                hosted.map_placed(client, x, 0.0);
            }
        }
        (self.fixture().state().windows().iter())
            .map(|(id, _)| id)
            .find(|id| !before.contains(id))
            .expect("a new window")
    }

    /// Four groups on a row of the grid, the first shown with the windows in it, as the
    /// policy declares them (the expo's items; a host's reset forgets them).
    pub(super) fn groups_on_a_row(&mut self) {
        let fixture = self.fixture();
        let output = PolicyOutputId(fixture.output_id().0);
        let groups = (1..=4)
            .map(|n| GroupDecl {
                id: PolicyGroupId(n),
                name: format!("{n}"),
                output: None,
                cell: Some(GridCell {
                    column: n - 1,
                    row: 0,
                }),
            })
            .collect();
        let mut commands = vec![Command::DeclareGroups(groups)];
        commands.extend(
            fixture
                .state()
                .windows()
                .iter()
                .map(|(id, _)| Command::SetGroup {
                    id: policy_window(id),
                    group: Some(PolicyGroupId(1)),
                }),
        );
        commands.push(Command::ActivateGroup {
            output,
            group: PolicyGroupId(1),
            transition: None,
        });
        fixture.state_mut().apply_commands(commands, 2);
    }

    /// What kokeWM does now: a new window of `client` opens and Super+E is pressed.
    fn seen(&mut self, client: &mut TestClient) -> Seen {
        let id = self.map(client);
        let state = self.fixture().state();
        let open = match state.fx().started(id) {
            Started::AtOnce => "at-once",
            Started::BuiltIn => "built-in",
            Started::Declared { effect, .. }
                if state.fx().declared_stands_for(effect).is_some() =>
            {
                "default"
            }
            Started::Declared { .. } => "declared",
        };
        self.groups_on_a_row();
        let ((), log) = capture(|| self.fixture().key_combo(&[KEY_LEFTMETA, KEY_E]));
        let overview = if let Some((mode, _)) = self.fixture().state().overview_shown() {
            (self.fixture().state_mut()).end_overview(crate::app::overview::End::Lock);
            match mode {
                crate::app::overview::Mode::Declared(_) => "opens",
                _ => "opens-built-in",
            }
        } else if (log.at_or_above(tracing::Level::WARN).iter())
            .any(|e| e.message.contains("no overview mode opens"))
        {
            "warns"
        } else {
            "nothing"
        };
        let state = self.fixture().state();
        Seen {
            effects: state.effect_source().name(),
            open,
            overview,
            simulations: state.simulation_source_name(),
            simulation_count: state.simulation_declarations().0.len(),
            ui_slots: state.policy.declarations().ui().slots().count(),
        }
    }
}

/// A fixture on the product path on `state`, as a session's backend starts it.
pub(super) fn product(state: &Path) -> Fixture {
    let mut fixture = Fixture::new().expect("a fixture");
    fixture.bypass_trial_markers();
    let kokewm = fixture.state_mut();
    kokewm.set_transition_defaults(TransitionDefaults::wayfire());
    kokewm.set_built_ins(BuiltIns::Retired);
    kokewm.start_last_good(Some(state));
    fixture
}

/// The batch `host` sends first, if it is one.
fn first_batch(host: Host) -> Option<Vec<Command>> {
    match host {
        Host::None => None,
        Host::Stage3 => Some(vec![Command::ResetDeclarations]),
        Host::Stage4 => Some(whole_default_package()),
        Host::Stage4Without => Some(vec![
            Command::ResetDeclarations,
            sdk_samples().into_iter().nth(1).expect("the fade sample"),
        ]),
    }
}

/// A stage-4 host of `batch` on `state`, until the declared copy is written.
fn stage4_run(state: &Path, batch: Vec<Command>) {
    let mut hosted = Hosted::speaking(product(state), RemoteLimits::default(), 4);
    hosted.send(batch);
    assert!(written(&mut hosted, 1), "the declared copy written");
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
            let file = ui.join("last-good.bin");
            let mut hosted = Hosted::speaking(product(state), RemoteLimits::default(), 3);
            hosted.send(vec![Command::UiDeclare(Box::new(UiDeclare {
                slot: UiSlotId(1),
                kind: Some(UiSlotKind::Decoration(stage3_decoration())),
                revision: 1,
            }))]);
            for _ in 0..400 {
                if file.exists() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
                hosted.fixture.settle(&mut []).expect("settled");
            }
            assert!(file.exists(), "the M6 copy written");
            drop(hosted);
            let _ = std::fs::remove_dir_all(&declared);
        }
        Start::Healthy | Start::Broken => {
            stage4_run(state, whole_default_package());
            std::fs::remove_dir_all(&ui).expect("the M6 copy's directory removed");
            if matches!(start, Start::Broken) {
                let file = declared.join(PLACE.name);
                let mut bytes = std::fs::read(&file).expect("the declared copy");
                let last = bytes.len() - 1;
                bytes[last] ^= 1;
                std::fs::write(&file, bytes).expect("written");
            }
        }
        Start::NoDefaultTier => {
            stage4_run(state, first_batch(Host::Stage4Without).expect("a batch"));
            std::fs::remove_dir_all(&ui).expect("the M6 copy's directory removed");
        }
    }
    dir
}

/// A copy of the state directory `from` (its files, a level of directories deep).
pub(super) fn copy_of(from: &Path) -> tempfile::TempDir {
    let to = tempfile::tempdir().expect("a state directory");
    for entry in std::fs::read_dir(from).expect("a directory") {
        let entry = entry.expect("an entry");
        let target = to.path().join(entry.file_name());
        if entry.file_type().expect("a type").is_dir() {
            std::fs::create_dir_all(&target).expect("made");
            for file in std::fs::read_dir(entry.path()).expect("a directory") {
                let file = file.expect("an entry");
                if file.file_type().expect("a type").is_file() {
                    std::fs::copy(file.path(), target.join(file.file_name())).expect("copied");
                }
            }
        } else {
            std::fs::copy(entry.path(), &target).expect("copied");
        }
    }
    to
}

/// The cell of `host` on a copy of `template`, as its row's table reads it.
fn cell(template: &Path, host: Host) -> String {
    let state = copy_of(template);
    let (mut session, start_log) = capture(|| {
        let fixture = product(state.path());
        match host {
            Host::None => Session::Alone(Box::new(fixture)),
            Host::Stage3 => Session::Hosted(Box::new(Hosted::speaking(
                fixture,
                RemoteLimits::default(),
                3,
            ))),
            Host::Stage4 | Host::Stage4Without => Session::Hosted(Box::new(Hosted::speaking(
                fixture,
                RemoteLimits::default(),
                4,
            ))),
        }
    });
    let mut client = session.fixture().connect().expect("a client");
    let before = session.seen(&mut client);
    let batch_log = first_batch(host).map(|batch| {
        let Session::Hosted(hosted) = &mut session else {
            unreachable!("a host's batch");
        };
        capture(|| hosted.send(batch)).1
    });
    let after = session.seen(&mut client);
    let count = |message: &str| {
        start_log.lines(message).len() + batch_log.as_ref().map_or(0, |l| l.lines(message).len())
    };
    let m6 = Path::new("ui").join("last-good.bin");
    match std::fs::read(state.path().join(&m6)) {
        Ok(bytes) => assert!(
            crate::app::ui::last_good::format::stages(&bytes).is_ok(),
            "{host:?}: the M6 copy stays one an M6 build reads"
        ),
        Err(_) => assert!(
            !template.join(&m6).exists(),
            "{host:?}: the M6 copy is kept"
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

/// (iv), (v) and (i) on the first start: nothing copied. With no host, and with a host of the
/// third stage (J-5684's (a)), kokeWM stays on the emergency path: at-once opens, no overview
/// mode (the key warned once a session), no wobble. A stage-4 host's welcome alone moves the
/// simulations to its set (none: no wobble) and nothing else; its batch of the default package
/// moves every part to its declarations. One without the default package (J-5685; B2's
/// J-6296) is warned of once (NO_DEFAULT; its modes' WARN is the same one, J-6911), and its
/// windows open by the built-in zoom's code: its set holds no default effect to stand in for
/// it, and the emergency path's at-once is for no source at all.
#[test]
fn the_matrix_on_an_empty_state_directory() {
    assert_eq!(
        row(Start::Empty),
        [
            "None: emergency at-once warns none:0 ui:0 -> emergency at-once nothing none:0 ui:0; 0 0",
            "Stage3: emergency at-once warns none:0 ui:0 -> emergency at-once nothing none:0 ui:0; 0 0",
            "Stage4: emergency at-once warns declared:0 ui:0 -> declared default opens declared:1 ui:0; 0 0",
            "Stage4Without: emergency at-once warns declared:0 ui:0 -> declared built-in nothing declared:0 ui:0; 1 0",
        ]
    );
}

/// The user's move from M6 (the M6 copy alone): the effects, the modes and the simulations are
/// the first start's, and the M6 copy's decoration (its one slot) is the policy's UI from the
/// start, with or without a host, until a host's batch (its reset; a host declares its UI
/// again in it). The M6 copy stays one an M6 build reads. J-5684 and J-5685 as on the first
/// start.
#[test]
fn the_matrix_on_the_m6_copy_alone() {
    assert_eq!(
        row(Start::M6CopyOnly),
        [
            "None: emergency at-once warns none:0 ui:1 -> emergency at-once nothing none:0 ui:1; 0 0",
            "Stage3: emergency at-once warns none:0 ui:1 -> emergency at-once nothing none:0 ui:0; 0 0",
            "Stage4: emergency at-once warns declared:0 ui:1 -> declared default opens declared:1 ui:0; 0 0",
            "Stage4Without: emergency at-once warns declared:0 ui:1 -> declared built-in nothing declared:0 ui:0; 1 0",
        ]
    );
}

/// A healthy stage-4 copy: its now tier is the policy's from the start (`declared`: the
/// default package's zoom opens, the expo opens, the Wobbly is the policy's). A host of the
/// third stage, welcomed, leaves kokeWM's own declarations, the copy's default tier (J-6260,
/// J-6293): its rules (none) with the default effects standing in for the built-ins, the
/// default modes and Wobbly. A stage-4 host without the default package that declares an
/// effect of its own (J-5685; B2's J-6296, J-6313) is not warned of (the copy holds a default
/// tier), its windows open by the built-in zoom's code, no overview mode opens (its set holds
/// none: the key warns) and nothing wobbles: while a stage-4 host speaks, its set is the
/// source of each part.
#[test]
fn the_matrix_on_a_healthy_stage_4_copy() {
    assert_eq!(
        row(Start::Healthy),
        [
            "None: declared default opens declared:1 ui:0 -> declared default opens declared:1 ui:0; 0 0",
            "Stage3: default default opens default:1 ui:0 -> default default opens default:1 ui:0; 0 0",
            "Stage4: declared default opens declared:1 ui:0 -> declared default opens declared:1 ui:0; 0 0",
            "Stage4Without: declared default opens declared:1 ui:0 -> declared built-in warns declared:0 ui:0; 0 0",
        ]
    );
}

/// A broken stage-4 copy is not read (WARN): every cell is the first start's.
#[test]
fn the_matrix_on_a_broken_stage_4_copy() {
    assert_eq!(row(Start::Broken), row(Start::Empty));
}

/// A stage-4 copy without its default tier (a host without the default package wrote it): its
/// now tier is the policy's at the start (its own effect: the windows open by the built-in
/// zoom's code, no mode opens). A host of the third stage leaves kokeWM's own declarations
/// and, with no default tier, the emergency path (J-5684). A stage-4 host keeps the now tier
/// until its batch; the default package's batch moves every part to it, and one without the
/// default package again is warned of once (J-5685; B1/J-6365 is the race of that batch with
/// the copy's write, which these cells never meet).
#[test]
fn the_matrix_on_a_stage_4_copy_without_its_default_tier() {
    assert_eq!(
        row(Start::NoDefaultTier),
        [
            "None: declared built-in warns none:0 ui:0 -> declared built-in nothing none:0 ui:0; 0 0",
            "Stage3: emergency at-once warns none:0 ui:0 -> emergency at-once nothing none:0 ui:0; 0 0",
            "Stage4: declared built-in warns declared:0 ui:0 -> declared default opens declared:1 ui:0; 0 0",
            "Stage4Without: declared built-in warns declared:0 ui:0 -> declared built-in nothing declared:0 ui:0; 1 0",
        ]
    );
}
