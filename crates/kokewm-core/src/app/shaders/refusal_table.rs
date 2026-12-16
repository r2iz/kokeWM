// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: freeze table 1.5's refusal-path table (m7-plan 4.7, J-5562; CP-M7-5's trust lens),
//! each row driven through the product's pieces to what the host is told under the key it
//! declared: the wire's checks and the store (`DeclarationsRefused`), kokeWM's checker
//! running the checking child's own check on tools of the test's script (`ShaderRejected`
//! from the child's verdict, its own failure, the missing tools), the pipeline maker running a
//! helper of the test's script (`COMPILE_BUDGET`, `DRIVER`), and the trial records'
//! quarantine (`QUARANTINED`). Each row also checks what a resend on the next connection is
//! told (the table's 'remembered' column).

use std::sync::{Arc, Mutex};
use std::time::Duration;

use koke_time::{Clock as _, MonoTime};

use koke_gpu::CacheIdentity;
use koke_policy::contract::{
    self, DeclarationKind, DeclarationRefusal, DeclareShader, ShaderRejected, ShaderRejection,
};
use koke_policy::shader::ShaderKey as WireKey;
use koke_render::{Finished, Requested, UserPipelineKey, ValidatedSpirv};

use super::checker::Checker;
use super::compile_budget::CompileBudget;
use super::declared::{DeclaredShaders, Told};
use super::pipeline_maker::PipelineMaker;
use super::pipeline_run::{HelperFailed, HelperRun, Over};
use super::pipeline_store::PipelineStore;
use super::pipelines::{GenerationTable, MakerFor, Need, ShaderPipelines};
use super::protocol::{Answer, decode_request, encode_answer};
use super::run_child::{ChildFailed, ChildRun};
use super::source::{Sha256Key, ShaderKey};
use super::testdata;
use super::tools::{Tool, ToolRun, Tools};
use crate::app::clock::MonotonicClock;

/// The time since `start` on kokeWM's monotonic clock.
fn since(start: MonoTime) -> Duration {
    MonotonicClock.now().saturating_duration_since(start)
}

/// What a scripted tool does with the words.
#[derive(Copy, Clone, Debug)]
enum Script {
    /// Accepts them (the optimizer writes them back as they are).
    Pass,
    /// Refuses them.
    Refuse,
    /// Runs past its limits.
    OutOfBudget,
    /// Is not there.
    Missing,
    /// Writes more words than a shader may have.
    TooLong,
}

impl Script {
    fn run(self, input: &[u8]) -> ToolRun {
        match self {
            Self::Pass => ToolRun::Done(input.to_vec()),
            Self::Refuse => ToolRun::Refused("the tool refused it".into()),
            Self::OutOfBudget => ToolRun::OutOfBudget("the tool's CPU limit".into()),
            Self::Missing => ToolRun::Missing,
            Self::TooLong => ToolRun::TooLong,
        }
    }
}

#[derive(Copy, Clone, Debug)]
struct ScriptedTools {
    optimizer: Script,
    validator: Script,
}

impl Tools for ScriptedTools {
    fn run(&self, tool: Tool, input: &[u8]) -> ToolRun {
        match tool {
            Tool::Optimizer => self.optimizer.run(input),
            Tool::Validator => self.validator.run(input),
        }
    }
}

/// The checking child's own check (`child::check`), run in this process on scripted tools;
/// or a child that failed on its own.
enum Child {
    Checks(ScriptedTools),
    Fails,
}

impl ChildRun for Child {
    fn run(&self, request: &[u8]) -> Result<Vec<u8>, ChildFailed> {
        let tools = match self {
            Self::Checks(tools) => tools,
            Self::Fails => return Err(ChildFailed::Deadline(Duration::from_secs(2))),
        };
        let request = decode_request(request).expect("kokeWM's request");
        Ok(encode_answer(&Answer {
            verdict: super::child::check(&request, tools),
            peak_kib: 0,
        }))
    }
}

fn checked_by(child: Child) -> DeclaredShaders {
    let child = Mutex::new(Some(child));
    DeclaredShaders::new(Box::new(move |inbox| {
        let child = child.lock().unwrap().take().expect("one checker");
        Box::new(Checker::start(child, inbox))
    }))
}

fn tools(optimizer: Script, validator: Script) -> Child {
    Child::Checks(ScriptedTools {
        optimizer,
        validator,
    })
}

fn declaration(words: &[u32], kind: contract::ShaderKind) -> DeclareShader {
    let spirv: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    let key = WireKey::of(1, kind.wire_value(), &spirv, &Sha256Key);
    DeclareShader {
        key: key.as_bytes().to_vec(),
        abi: 1,
        kind: Ok(kind),
        spirv,
    }
}

fn key_of(shader: &DeclareShader) -> ShaderKey {
    ShaderKey(shader.key.clone().try_into().expect("32 bytes"))
}

/// The checks' results, followed until one comes (the checker's workers are threads).
fn told_by_checks(shaders: &mut DeclaredShaders) -> Vec<ShaderRejected> {
    let start = MonotonicClock.now();
    loop {
        let told = shaders.follow();
        if !told.is_empty() {
            return told;
        }
        assert!(since(start) < Duration::from_secs(10), "a result");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// What the host is told of a resend of `shader` on the next connection.
fn resent(shaders: &mut DeclaredShaders, shader: &DeclareShader) -> Option<ShaderRejection> {
    shaders.connection_ended();
    match shaders.declare(shader.clone()) {
        Some(Told::Rejected(told)) => {
            assert_eq!(told.key, shader.key);
            Some(told.reason)
        }
        None => None,
        Some(other) => panic!("{other:?}"),
    }
}

/// A row of the checking child: its name, the child, the words and kind declared, the reason
/// told, and whether a resend on the next connection is told it at once.
type ChildRow = (
    &'static str,
    Child,
    Vec<u32>,
    contract::ShaderKind,
    ShaderRejection,
    bool,
);

/// A row of the pipeline helper: its name, how its run ends, and the reason told.
type HelperRow = (&'static str, fn() -> HelperFailed, ShaderRejection);

/// The rows the checking child answers or fails: the reason the host is told by the key it
/// declared, and whether a resend on the next connection is told it at once (else it is
/// checked again).
#[test]
fn each_refusal_of_the_checking_child_reaches_the_host_by_its_key() {
    use ShaderRejection as R;
    use contract::ShaderKind::{UiFill, WindowPlane};
    let not_spirv = vec![0x0723_0203, 0x0001_0600, 0, 1, 0];
    let (_, looping) = testdata::loops().remove(0);
    let plain = testdata::plain();
    let rows: Vec<ChildRow> = vec![
        (
            "the pre checks",
            tools(Script::Pass, Script::Pass),
            not_spirv,
            WindowPlane,
            R::Form,
            true,
        ),
        (
            "spirv-val",
            tools(Script::Pass, Script::Refuse),
            plain.clone(),
            WindowPlane,
            R::Invalid,
            true,
        ),
        (
            "spirv-opt",
            tools(Script::Refuse, Script::Pass),
            plain.clone(),
            WindowPlane,
            R::Invalid,
            true,
        ),
        (
            "a loop left after R2S",
            tools(Script::Pass, Script::Pass),
            looping,
            WindowPlane,
            R::Loop,
            true,
        ),
        (
            "R2S's output too long",
            tools(Script::TooLong, Script::Pass),
            plain.clone(),
            WindowPlane,
            R::Limit,
            true,
        ),
        (
            "the kind's interface",
            tools(Script::Pass, Script::Pass),
            plain.clone(),
            UiFill,
            R::Interface,
            true,
        ),
        (
            "a tool's limits",
            tools(Script::OutOfBudget, Script::Pass),
            plain.clone(),
            WindowPlane,
            R::UnrollBudget,
            true,
        ),
        (
            "the child's own failure (J-7316: the connection only)",
            Child::Fails,
            plain.clone(),
            WindowPlane,
            R::UnrollBudget,
            false,
        ),
        (
            "no SPIRV-Tools",
            tools(Script::Missing, Script::Pass),
            plain,
            WindowPlane,
            R::NoTools,
            true,
        ),
    ];
    for (row, child, words, kind, reason, remembered) in rows {
        let mut shaders = checked_by(child);
        let sent = declaration(&words, kind);
        assert_eq!(shaders.declare(sent.clone()), None, "{row}: checked");
        let told = told_by_checks(&mut shaders);
        assert_eq!(told.len(), 1, "{row}: {told:?}");
        assert_eq!(told[0].key, sent.key, "{row}: the key the host sent");
        assert_eq!(told[0].reason, reason, "{row}: {}", told[0].log);
        let again = resent(&mut shaders, &sent);
        assert_eq!(again, remembered.then_some(reason), "{row}: a resend");
    }
}

/// A checker that found no tools at its start (J-7223) refuses every shader `NO_TOOLS`.
#[test]
fn a_checker_without_tools_refuses_no_tools_by_the_key() {
    let mut shaders = DeclaredShaders::new(Box::new(|inbox| {
        Box::new(Checker::start(tools(Script::Pass, Script::Pass), inbox).without_tools())
    }));
    let sent = declaration(&testdata::plain(), contract::ShaderKind::WindowPlane);
    shaders.declare(sent.clone());
    let told = told_by_checks(&mut shaders);
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].key, sent.key);
    assert_eq!(told[0].reason, ShaderRejection::NoTools);
}

/// The wire's rows: a wrong form is `DeclarationsRefused(SHADER, INVALID)`, past the
/// connection's store `DeclarationsRefused(SHADER, BUDGET)`, each naming the key, neither
/// remembered.
#[test]
fn the_wires_and_the_stores_refusals_name_the_key() {
    let mut shaders = DeclaredShaders::unanswered();
    let mut wrong = declaration(&testdata::plain(), contract::ShaderKind::WindowPlane);
    wrong.abi = 2;
    let Some(Told::Refused(refused)) = shaders.declare(wrong.clone()) else {
        panic!("refused on the wire");
    };
    assert_eq!(refused.kind, DeclarationKind::Shader);
    assert_eq!(refused.reason, Some(DeclarationRefusal::Invalid));
    assert_eq!(refused.shader, wrong.key);
    for n in 0..koke_policy::limits::MAX_SHADERS as u32 {
        let shader = declaration(
            &[0x0723_0203, 0x0001_0600, n],
            contract::ShaderKind::WindowPlane,
        );
        assert_eq!(shaders.declare(shader), None);
    }
    let over = declaration(
        &[0x0723_0203, 0x0001_0600, 999],
        contract::ShaderKind::WindowPlane,
    );
    let Some(Told::Refused(refused)) = shaders.declare(over.clone()) else {
        panic!("refused for the store");
    };
    assert_eq!(refused.reason, Some(DeclarationRefusal::Budget));
    assert_eq!(refused.shader, over.key);
    shaders.connection_ended();
    assert_eq!(shaders.declare(over), None, "not remembered: checked now");
}

/// A helper of the test's script: each run ends as `ending` says.
struct ScriptedHelper(fn() -> HelperFailed);

impl HelperRun for ScriptedHelper {
    fn run(&self, _: &[u8], _: usize) -> Result<Vec<u8>, HelperFailed> {
        Err((self.0)())
    }
}

/// A generation table that builds nothing (the helper refuses before it is asked).
#[derive(Default)]
struct NoTable;

impl GenerationTable for NoTable {
    fn request(&mut self, _: UserPipelineKey, _: ValidatedSpirv, _: Arc<[u8]>) -> Requested {
        Requested::Queued
    }
    fn poll(&mut self) -> Vec<Finished> {
        Vec::new()
    }
    fn is_ready(&self, _: &UserPipelineKey) -> bool {
        false
    }
    fn forget(&mut self, _: &UserPipelineKey) {}
}

const DRIVER: CacheIdentity = CacheIdentity {
    vendor_id: 0x1002,
    device_id: 0x744c,
    driver_version: 3,
    uuid: [5; 16],
};

/// The pipeline rows: a checked shader whose helper runs past its limits is `COMPILE_BUDGET`
/// (kept on disk by driver: told again at once), one whose helper crashed is `DRIVER` (kept
/// for the session), each told by the key the host declared, through kokeWM's pipeline maker
/// and the pipelines' chain.
#[test]
fn each_refusal_at_pipeline_time_reaches_the_host_by_its_key() {
    let rows: [HelperRow; 3] = [
        (
            "the helper's CPU time",
            || HelperFailed::Over {
                over: Over::Cpu,
                peak_kib: 1,
            },
            ShaderRejection::CompileBudget,
        ),
        (
            "the helper's CPU limit's signal",
            || HelperFailed::Signaled {
                signal: 24,
                log: String::new(),
            },
            ShaderRejection::CompileBudget,
        ),
        (
            "the helper crashed",
            || HelperFailed::Signaled {
                signal: 11,
                log: String::new(),
            },
            ShaderRejection::Driver,
        ),
    ];
    for (row, ending, reason) in rows {
        let mut shaders = checked_by(tools(Script::Pass, Script::Pass));
        let sent = declaration(&testdata::plain(), contract::ShaderKind::WindowPlane);
        let key = key_of(&sent);
        shaders.declare(sent.clone());
        let start = MonotonicClock.now();
        while shaders.drawn(&key, None).is_none() {
            assert!(shaders.follow().is_empty(), "{row}: it passes its checks");
            assert!(since(start) < Duration::from_secs(10), "{row}: ready");
            std::thread::sleep(Duration::from_millis(2));
        }
        let drawn = shaders.drawn(&key, None).expect("ready");
        let mut pipelines = ShaderPipelines::new(Box::new(move |made_for, _, inbox| {
            Box::new(PipelineMaker::start(
                ScriptedHelper(ending),
                Arc::new(Mutex::new(PipelineStore::new(
                    None,
                    made_for.driver,
                    "test",
                ))),
                CompileBudget::new(None),
                made_for.driver,
                inbox,
            ))
        }));
        pipelines.set_wanted([Need {
            key: drawn.key,
            kind: drawn.kind,
            shader: drawn.shader,
        }]);
        let maker = MakerFor {
            driver: DRIVER,
            node: 0,
        };
        let start = MonotonicClock.now();
        let refused = loop {
            let followed = pipelines.follow(&mut NoTable, 0, maker);
            if !followed.refused.is_empty() {
                break followed.refused;
            }
            assert!(since(start) < Duration::from_secs(10), "{row}: refused");
            std::thread::sleep(Duration::from_millis(2));
        };
        let told: Vec<ShaderRejected> = refused
            .into_iter()
            .filter_map(|(key, rejected)| shaders.refuse_pipeline(key, rejected))
            .collect();
        assert_eq!(told.len(), 1, "{row}: {told:?}");
        assert_eq!(told[0].key, sent.key, "{row}: the key the host sent");
        assert_eq!(told[0].reason, reason, "{row}");
        assert!(shaders.drawn(&key, None).is_none(), "{row}: the fallback");
        assert_eq!(resent(&mut shaders, &sent), Some(reason), "{row}: a resend");
    }
}

/// The trial records' row: a key on trial when the device was lost is `QUARANTINED` by its
/// key, at once for a resend, until its release.
#[test]
fn a_quarantined_key_reaches_the_host_by_its_key() {
    let mut shaders = DeclaredShaders::unanswered();
    let sent = declaration(&testdata::plain(), contract::ShaderKind::WindowPlane);
    let key = key_of(&sent);
    shaders.declare(sent.clone());
    let change = shaders.follow_quarantine([key]);
    assert_eq!(change.told.len(), 1);
    assert_eq!(change.told[0].key, sent.key);
    assert_eq!(change.told[0].reason, ShaderRejection::Quarantined);
    assert_eq!(
        resent(&mut shaders, &sent),
        Some(ShaderRejection::Quarantined)
    );
    assert!(shaders.follow_quarantine([]).released);
    assert_eq!(resent(&mut shaders, &sent), None, "checked once released");
}

/// Every refusal of the contract has a row above (a reason with no path is a finding).
#[test]
fn every_refusal_of_the_contract_has_a_path() {
    use super::reason::Rejection;
    let rows = [
        Rejection::Form,
        Rejection::Invalid,
        Rejection::Loop,
        Rejection::Limit,
        Rejection::Interface,
        Rejection::UnrollBudget,
        Rejection::CompileBudget,
        Rejection::NoTools,
        Rejection::Driver,
        Rejection::Quarantined,
    ];
    assert_eq!(rows, Rejection::ALL);
}
