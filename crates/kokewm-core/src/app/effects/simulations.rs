// SPDX-License-Identifier: GPL-3.0-or-later
//! The policy's declared simulations in the app (m7-plan 4.5, 4.8, 4.11; S3, S4): the
//! contract's declarations in koke-anim's terms ([`compile`]), the set a move chooses from
//! ([`State::simulation_declarations`]), kokeWM's revisions of its simulations and fx's
//! checked copies of them ([`Simulations`]), the rule a move picks as it starts
//! ([`State::simulation_choice`], [`State::pick_move`]), and what `kokectl effects status`
//! tells of them.
//!
//! | Where the simulations come from | When |
//! |---|---|
//! | the policy's set (`declared`) | it holds a simulation or a rule, or a host of the fourth stage speaks or declared it (its set: none declared, no wobble). The set the host declared last stays while it is away and restarts, an empty one too (m7-stage4-freeze 3, J-6485; CX8-4) |
//! | the copy's default tier (`default`) | the policy's set holds none and no host of the fourth stage speaks: a host of the second or third stage, none yet, GiveUp, the policy handed over (choice (b), 12 の 15 (a)) |
//! | none (`none`) | neither: no window wobbles |
//!
//! | Rule picking (as a move or a resize starts) | |
//! |---|---|
//! | order | the first rule whose window match holds and whose `enabled_by_config` reads true (config.toml as it is now: a reload holds from the next move) |
//! | a simulation | the set's, as fx took it (kokeWM's revision); none if the set does not hold it, fx could not take it, or the CPU watch or a value not finite stopped it |
//! | a continuing effect | fx's declared effect of kind MOVE (or its fallback) starts on the window ([`State::pick_move`]); the window does not wobble. One fx does not run as a MOVE reads as none (the window's transition under way goes on) |
//! | nothing, or no rule | the window moves without wobbling |
//!
//! A simulation a batch forgets, or holds by another body (a new revision), rests the windows
//! that run it, and a move going on that picked it wobbles no more until it ends; the same
//! body again is the same revision, and its windows go on. When the source switches (GiveUp,
//! the hand-over or back, a host before the fourth stage, a host of the fourth stage
//! welcomed), the windows that run a simulation the new set lacks go on until they rest, and
//! a move going on keeps its pick, the new source's batches after it too: they forget none of
//! them (m7-stage4-freeze 3's row, CX3-5; CX8-3).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use koke_anim::{
    DeclaredSimulation, EntryProgram, MeshLayout, SimEntry, SimInput, SimSymbol, SimulationError,
    SimulationParts,
};
use koke_ipc::reply;
use koke_policy::contract::{
    Command, DeclareSimulation, FromPolicy, IrProgram, IrSymbol, SimulationBody,
    SimulationChoice as RuleChoice, SimulationId, SimulationMesh, SimulationRule, SimulationSymbol,
    WindowRole,
};
use koke_policy::wire::Encoder;
use koke_time::Clock as _;
use sha2::{Digest as _, Sha256};

use crate::app::State;
use crate::app::declared_copy::DeclaredCopy;
use crate::app::policy::declarations::simulations::{SimulationCheck, SimulationSet};
use crate::fx::cpu_watch::Declaration;
use crate::fx::declared::Kind;
use crate::fx::{DeclaredChoice, DeclaredSim, SimulationChoice, TransitionChoice};
use crate::wm::WindowId;

/// Why fx does not take a declared simulation.
#[derive(Debug, thiserror::Error)]
pub(crate) enum CompileError {
    /// koke-anim refused it (its programs, slots or mesh).
    #[error(transparent)]
    Refused(#[from] SimulationError),
    /// An entry's program reads what no simulation reads (koke-policy refuses it first).
    #[error("the {entry} program reads {symbol:?}, which no simulation reads")]
    NotASimulationInput {
        /// The entry.
        entry: &'static str,
        /// What it reads.
        symbol: IrSymbol,
    },
}

/// Declaration `id`'s `body` of `revision` in koke-anim's terms, its programs checked by
/// koke-ir against the entries' interfaces: a velocity unit of 0 (the wire's absence) is 1,
/// and a config path one of the values the caller resolves as a window's simulation starts.
pub(crate) fn compile(
    id: SimulationId,
    revision: u64,
    body: &SimulationBody,
) -> Result<DeclaredSim, CompileError> {
    let entries = [
        (SimEntry::Init, &body.init),
        (SimEntry::Step, &body.step),
        (SimEntry::Grab, &body.grab),
        (SimEntry::Drag, &body.drag),
        (SimEntry::Release, &body.release),
        (SimEntry::Resize, &body.resize),
        (SimEntry::Scale, &body.scale),
        (SimEntry::Jump, &body.jump),
    ]
    .into_iter()
    .filter_map(|(entry, program)| Some((entry, program.as_ref()?)))
    .map(|(entry, program)| Ok((entry, entry_program(entry, program)?)))
    .collect::<Result<BTreeMap<_, _>, CompileError>>()?;
    let mesh = body.mesh.as_ref().map_or_else(
        || MeshLayout {
            position: Vec::new(),
            velocity: Vec::new(),
            velocity_unit: 1.0,
        },
        mesh_layout,
    );
    let parts = SimulationParts {
        f64_slots: body.f64_slots,
        i32_slots: body.i32_slots,
        mesh,
        entries,
        reach: f64::from(body.reach),
        settle_ms: body.settle_ms,
    };
    Ok(DeclaredSim {
        id: id.0,
        revision,
        body: Arc::new(DeclaredSimulation::check(parts)?),
    })
}

fn mesh_layout(mesh: &SimulationMesh) -> MeshLayout {
    MeshLayout {
        position: mesh.position.clone(),
        velocity: mesh.velocity.clone(),
        velocity_unit: if mesh.velocity_unit == 0.0 {
            1.0
        } else {
            mesh.velocity_unit
        },
    }
}

fn entry_program(entry: SimEntry, program: &IrProgram) -> Result<EntryProgram, CompileError> {
    let inputs = program
        .inputs
        .iter()
        .map(|symbol| match symbol {
            IrSymbol::Simulation(s) => Ok(SimInput::Symbol(sim_symbol(*s))),
            IrSymbol::Config(path) => Ok(SimInput::Named(path.clone())),
            other => Err(CompileError::NotASimulationInput {
                entry: entry.name(),
                symbol: other.clone(),
            }),
        })
        .collect::<Result<_, _>>()?;
    Ok(EntryProgram {
        code: program.code.clone(),
        inputs,
    })
}

fn sim_symbol(symbol: SimulationSymbol) -> SimSymbol {
    use SimSymbol as S;
    use SimulationSymbol as C;
    match symbol {
        C::RestLeft => S::RestLeft,
        C::RestTop => S::RestTop,
        C::RestRight => S::RestRight,
        C::RestBottom => S::RestBottom,
        C::AnchorX => S::AnchorX,
        C::AnchorY => S::AnchorY,
        C::PointerX => S::PointerX,
        C::PointerY => S::PointerY,
        C::PointerVelocityX => S::PointerVelocityX,
        C::PointerVelocityY => S::PointerVelocityY,
        C::Dt => S::Dt,
        C::Scale => S::Scale,
    }
}

/// The check of a simulation's body as fx runs it ([`compile`]): the policy's batches, those
/// held while it is handed over and the copy's tiers take only what fx runs (J-6351).
#[derive(Copy, Clone, Debug, Default)]
pub(crate) struct FxSimulates;

impl SimulationCheck for FxSimulates {
    fn check(&self, declare: &DeclareSimulation) -> Result<(), String> {
        let body = declare.body.as_ref().ok_or("no body")?;
        compile(declare.id, 1, body)
            .map(drop)
            .map_err(|error| error.to_string())
    }
}

/// kokeWM's revisions of the declared simulations, and fx's checked copies of the set a move
/// chooses from, by their IDs. The revisions are as the effects' (J-6354, choice (c)): an
/// ID's first body is its revision 1, a body other than the ID's last one its next revision
/// (after a forget too), the same body the same revision; past [`REVISIONS_CAP`] IDs, those
/// seen longest ago that nothing holds, keeps (the copy's default tier) or watches (the CPU
/// watch's stops and windows, the not-finite stops) are forgotten.
#[derive(Debug, Default)]
pub(crate) struct Simulations {
    revisions: BTreeMap<u32, Revision>,
    /// fx's copies of the set's simulations it took.
    held: BTreeMap<u32, DeclaredSim>,
    /// What the set was taken from last.
    followed: Option<Followed>,
    /// The simulations fx took from a source before it switched that windows may still run
    /// (or a move going on picked), less those the set holds: a batch of the source now
    /// forgets none of them, so it leaves them running until they rest (CX8-3).
    carried: BTreeSet<Declaration>,
    /// How many sets were taken.
    sets: u64,
}

/// The generation of the policy's declarations, the set a move chooses from and where it
/// came from, as fx took them.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct Followed {
    generation: u64,
    /// The default tier's address (0: the policy's set, or none).
    key: usize,
    source: SimulationSource,
}

#[derive(Debug)]
struct Revision {
    count: u64,
    /// The digest of its last body (`None`: one that could not be framed, never the same).
    digest: Option<[u8; 32]>,
    /// fx could not take it (warned once).
    refused: bool,
    /// The latest set it was in.
    seen: u64,
}

/// How many ids' revisions kokeWM remembers at most, past those it holds.
const REVISIONS_CAP: usize = 1024;

impl Simulations {
    /// fx's copy of the simulation `id` of the set taken last, if it took it.
    fn held(&self, id: SimulationId) -> Option<&DeclaredSim> {
        self.held.get(&id.0)
    }

    /// Takes `set` (its simulations compiled once a revision; one fx cannot take warned of
    /// once a revision and left out), keeping the revisions of the ids `keep` keeps.
    fn take(&mut self, set: &SimulationSet, keep: impl Fn(u32) -> bool) {
        self.sets += 1;
        let mut held = BTreeMap::new();
        for declare in set.iter() {
            let Some(body) = &declare.body else {
                continue;
            };
            let id = declare.id.0;
            let (revision, refused) = self.revision_of(id, body);
            if let Some(sim) = self.held.remove(&id).filter(|sim| sim.revision == revision) {
                held.insert(id, sim);
                continue;
            }
            if refused {
                continue;
            }
            match compile(declare.id, revision, body) {
                Ok(sim) => {
                    held.insert(id, sim);
                }
                Err(error) => {
                    tracing::warn!(
                        id,
                        revision,
                        %error,
                        "a declared simulation kokeWM cannot run: the rules that name it read \
                         as none"
                    );
                    if let Some(r) = self.revisions.get_mut(&id) {
                        r.refused = true;
                    }
                }
            }
        }
        self.held = held;
        let over = self.revisions.len().saturating_sub(REVISIONS_CAP);
        if over > 0 {
            let mut oldest: Vec<(u64, u32)> = self
                .revisions
                .iter()
                .filter(|&(&id, _)| !self.held.contains_key(&id) && !keep(id))
                .map(|(&id, r)| (r.seen, id))
                .collect();
            oldest.sort_unstable();
            for (_, id) in oldest.into_iter().take(over) {
                self.revisions.remove(&id);
            }
        }
    }

    /// The revision of `id`'s `body`, and whether fx refused it before.
    fn revision_of(&mut self, id: u32, body: &SimulationBody) -> (u64, bool) {
        let digest = digest(body);
        let seen = self.sets;
        let revision = self.revisions.entry(id).or_insert(Revision {
            count: 0,
            digest: None,
            refused: false,
            seen,
        });
        revision.seen = seen;
        if revision.count == 0 || digest.is_none() || revision.digest != digest {
            revision.count += 1;
            revision.digest = digest;
            revision.refused = false;
        }
        (revision.count, revision.refused)
    }
}

/// The digest of `body` as the wire frames it (`None`: it does not frame).
fn digest(body: &SimulationBody) -> Option<[u8; 32]> {
    let declare = DeclareSimulation {
        id: SimulationId(0),
        body: Some(body.clone()),
        default_package: false,
    };
    let frame = Encoder::default()
        .encode(FromPolicy::Commands(vec![Command::DeclareSimulation(
            Box::new(declare),
        )]))
        .ok()?;
    Some(Sha256::digest(&frame).into())
}

/// Where the simulations a move chooses from come from (the module's first table).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum SimulationSource {
    /// The policy's set.
    Declared,
    /// The copy's default tier.
    Default,
    /// Neither: no wobble.
    None,
}

impl SimulationSource {
    /// Its name, as `kokectl effects status` tells it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Declared => "declared",
            Self::Default => "default",
            Self::None => "none",
        }
    }
}

impl State {
    /// The set a move chooses from now, and where it comes from (the module's first table).
    pub(crate) fn simulation_declarations(&self) -> (&SimulationSet, SimulationSource) {
        let policy = self.policy.declarations().simulations();
        let speaks_fourth = self
            .policy_host_version()
            .is_some_and(|version| version >= 4);
        let declared = self
            .policy
            .declarations()
            .fourth_stage_declared_simulations();
        if !policy.is_empty() || speaks_fourth || declared {
            return (policy, SimulationSource::Declared);
        }
        match self
            .policy
            .declared_copy
            .as_ref()
            .and_then(DeclaredCopy::default_tier)
            .filter(|tier| !tier.simulations.is_empty())
        {
            Some(tier) => (&tier.simulations, SimulationSource::Default),
            None => (policy, SimulationSource::None),
        }
    }

    /// Where the simulations a move chooses from come from now: `declared`, `default` or
    /// `none`.
    pub(crate) fn simulation_source_name(&self) -> &'static str {
        self.simulation_declarations().1.name()
    }

    /// The declared simulations a move chooses from, if they changed since fx took them last
    /// (a batch, a hand-over or hand-back, a give-up, a welcome, the copy read at the start,
    /// a new default tier): kokeWM counts their revisions and fx takes the new ones. Within
    /// one source, the windows that run one the set no longer holds (forgotten, or of another
    /// body) rest; across a switch of source they go on until they rest (the module's last
    /// paragraph).
    pub(crate) fn follow_declared_simulations(&mut self) {
        let generation = self.policy.declarations().generation();
        let (set, source) = self.simulation_declarations();
        let key = match source {
            SimulationSource::Default => std::ptr::from_ref(set).addr(),
            SimulationSource::Declared | SimulationSource::None => 0,
        };
        let followed = Followed {
            generation,
            key,
            source,
        };
        let before = self.declared_simulations.followed;
        if before == Some(followed) {
            return;
        }
        let switched = before.is_some_and(|before| before.source != source);
        let set = set.clone();
        // The default tier's ids are fx's again once no host speaks; a stopped, watched or
        // running simulation keeps its revision (J-6354).
        let mut kept: BTreeSet<u32> = self
            .policy
            .declared_copy
            .as_ref()
            .and_then(DeclaredCopy::default_tier)
            .map(|tier| tier.simulations.iter().map(|s| s.id.0).collect())
            .unwrap_or_default();
        let watched = self.fx.watched_simulations();
        kept.extend(watched.iter().copied());
        let simulations = &mut self.declared_simulations;
        simulations.followed = Some(followed);
        let before: BTreeSet<_> = simulations
            .held
            .values()
            .map(DeclaredSim::declaration)
            .collect();
        simulations.take(&set, |id| kept.contains(&id));
        let held: BTreeSet<_> = simulations
            .held
            .values()
            .map(DeclaredSim::declaration)
            .collect();
        if switched {
            simulations.carried.extend(before);
        }
        // What no window runs any more is carried no further; what the set holds is its own.
        simulations
            .carried
            .retain(|d| watched.contains(&d.id) && !held.contains(d));
        if switched {
            return;
        }
        let mut running = held;
        running.extend(simulations.carried.iter().copied());
        self.fx.keep_simulations(&running);
        self.interactive.keep_picked(&running);
    }

    /// The rule a move of window `id` follows now (the module's second table), if one matches.
    fn simulation_rule(&self, id: WindowId) -> Option<&SimulationRule> {
        #[cfg(test)]
        if !self.animate_as_configured {
            return None;
        }
        let facts = self.windows.facts(id)?;
        let role = if facts.parent.is_some() {
            WindowRole::Dialog
        } else {
            WindowRole::Normal
        };
        let app_id = koke_policy::check::clipped(&facts.app_id, koke_policy::check::MAX_APP_ID);
        let (set, _) = self.simulation_declarations();
        set.rules().iter().find(|rule| {
            self.config_lets(rule)
                && rule.window_match.as_ref().is_none_or(|m| {
                    (m.app_id.is_empty() || m.app_id == app_id)
                        && (m.roles.is_empty() || m.roles.contains(&role))
                })
        })
    }

    /// Whether config.toml as it is now lets `rule` hold: its `enabled_by_config` value, if it
    /// names one, reads true.
    fn config_lets(&self, rule: &SimulationRule) -> bool {
        rule.enabled_by_config.as_deref().is_none_or(|path| {
            let value = self.fx.config_number(path);
            value.is_finite() && value != 0.0
        })
    }

    /// The config.toml value that turns off every rule of the set that names simulation `id`
    /// (the first such rule's); `None` while one of them holds, or none names it.
    fn off_by_config(&self, set: &SimulationSet, id: SimulationId) -> Option<String> {
        let naming: Vec<&SimulationRule> = set
            .rules()
            .iter()
            .filter(|rule| matches!(&rule.choice, RuleChoice::Simulation(s) if *s == id))
            .collect();
        let first = naming.first()?;
        if naming.iter().any(|rule| self.config_lets(rule)) {
            return None;
        }
        first.enabled_by_config.clone()
    }

    /// What window `id` does while the pointer moves or resizes it, as its rule picks (the
    /// module's second table): a declared simulation fx runs and has not stopped, else none.
    pub(crate) fn simulation_choice(&self, id: WindowId) -> SimulationChoice {
        let Some(RuleChoice::Simulation(simulation)) = self.simulation_rule(id).map(|r| &r.choice)
        else {
            return SimulationChoice::None;
        };
        match self.declared_simulations.held(*simulation) {
            Some(sim) if !self.fx.simulation_stopped(sim.id, sim.revision) => {
                SimulationChoice::Declared(sim.clone())
            }
            _ => SimulationChoice::None,
        }
    }

    /// A move or resize of window `id` starts: its rule's pick. A continuing effect starts
    /// on the window now if fx runs that declared effect (or its fallback) as a MOVE (its
    /// bindings follow the interaction) and the gate admits its heavy paths (each writing its
    /// trial marker on its first use, as a transition's: `app::windows::visual`), else it
    /// reads as none (the window's transition under way goes on); a simulation is the
    /// window's choice for the move.
    pub(crate) fn pick_move(&mut self, id: WindowId) -> SimulationChoice {
        if let Some(RuleChoice::Effect(effect)) = self.simulation_rule(id).map(|r| &r.choice) {
            if !(self.fx).starts_declared(effect.0, Kind::Move, &self.shaders_off(effect.0)) {
                return SimulationChoice::None;
            }
            let choice = TransitionChoice::Declared(DeclaredChoice {
                effect: effect.0,
                otherwise: Box::new(TransitionChoice::AtOnce),
                timing: None,
                context: None,
            });
            let choice = self.admitted(self.with_kind_context(id, Kind::Move, true, choice));
            if matches!(choice, TransitionChoice::AtOnce) {
                return SimulationChoice::None;
            }
            let now = self.clock.now();
            self.fx.show(id, &choice, now);
            return SimulationChoice::None;
        }
        self.simulation_choice(id)
    }

    /// The declared simulations kokeWM holds now, as `kokectl effects status` tells them.
    pub(crate) fn simulations_status(&self) -> Vec<reply::SimulationState> {
        let (set, _) = self.simulation_declarations();
        set.iter()
            .filter_map(|declare| {
                let sim = self.declared_simulations.held(declare.id)?;
                Some(reply::SimulationState {
                    id: sim.id,
                    revision: sim.revision,
                    default_package: declare.default_package,
                    stopped: self
                        .fx
                        .simulation_stop_reason(sim.id, sim.revision)
                        .map(Into::into),
                    off_by_config: self.off_by_config(set, declare.id),
                })
            })
            .collect()
    }

    /// How many declared windows the simulations' catch-up cap jumped to rest in the session,
    /// as `kokectl effects status` tells it.
    pub(crate) fn simulation_forced_rests(&self) -> u64 {
        self.fx.forced_rests()
    }

    /// fx's declared meshes take their catch-up in the windows' stacking, front to back
    /// (m7-plan 4.11): told before each frame while one wobbles.
    pub(crate) fn follow_stacking(&mut self) {
        if self.fx.has_declared_meshes() {
            let front_to_back = self.windows.stacked().map(|(id, ..)| id).collect();
            self.fx.set_stacking(front_to_back);
        }
    }
}

#[cfg(test)]
pub(crate) mod default_wobbly;
#[cfg(test)]
mod parity_tests;
#[cfg(all(test, feature = "testkit"))]
mod resize_tests;
#[cfg(all(test, feature = "testkit"))]
mod tests;
