// SPDX-License-Identifier: GPL-3.0-or-later
//! The checking child, `kokewm --check-spirv` (m7-plan 4.7): kokeWM starts it from
//! `/proc/self/exe` for each shader, hands it one request on its standard input and reads
//! one answer from its standard output ([`super::protocol`]). It sets its own limits before
//! it reads anything, so that no input reaches it unbounded.

use std::io::{Read as _, Write as _};

use sha2::{Digest as _, Sha256};

use super::limits;
use super::protocol::{self, Answer, MAX_REQUEST_BYTES, Mode, Request, Verdict};
use super::reason::{Rejected, Rejection};
use super::source::{ABI_V1, ShaderKind};
use super::tools::{SpawnedTools, Tool, ToolRun, Tools};
use koke_gpu::spirv_bounds::{self, MAX_WORDS};
use koke_render::ValidatedSpirv;

/// The first argument that makes `kokewm` the checking child.
pub const FLAG: &str = "--check-spirv";

/// The checking child's whole run: returns the process's exit status, 0 once it answered.
/// It never logs (no subscriber is set up) and writes nothing but its answer.
/// First it ties its life to kokeWM's (4: kokeWM is gone already; `spawned`).
pub fn main() -> i32 {
    if !super::spawned::die_with_parent() {
        return 4;
    }
    if limits::apply_own(limits::CHILD).is_err() {
        return 3;
    }
    let mut input = Vec::new();
    let read = std::io::stdin()
        .lock()
        .take(MAX_REQUEST_BYTES as u64 + 1)
        .read_to_end(&mut input);
    if read.is_err() {
        return 2;
    }
    let verdict = match protocol::decode_request(&input) {
        Ok(request) => check(
            &request,
            &SpawnedTools {
                limits: Some(limits::TOOL),
            },
        ),
        Err(e) => Verdict::Rejected(Rejected::new(Rejection::Form, e.to_string())),
    };
    let answer = Answer {
        verdict,
        peak_kib: peak_kib(),
    };
    let mut stdout = std::io::stdout().lock();
    match stdout
        .write_all(&protocol::encode_answer(&answer))
        .and_then(|()| stdout.flush())
    {
        Ok(()) => 0,
        Err(_) => 2,
    }
}

/// Checks the shader of `request` with `tools`: the pre checks, R2S (unless the words are a
/// copy's), `spirv-val`, then the post checks on the result, which is accepted only if all
/// pass. R2S's output is used only when `spirv-opt` exits with 0.
pub(super) fn check(request: &Request, tools: &dyn Tools) -> Verdict {
    match checked_words(request, tools) {
        Ok(words) => {
            let sha256 = Sha256::digest(words_bytes(&words)).into();
            Verdict::Accepted { words, sha256 }
        }
        Err(rejected) => Verdict::Rejected(rejected),
    }
}

fn checked_words(request: &Request, tools: &dyn Tools) -> Result<Vec<u32>, Rejected> {
    let kind = ShaderKind::from_number(request.kind)
        .ok_or_else(|| Rejected::new(Rejection::Form, "an unknown kind"))?;
    if request.abi != ABI_V1 {
        return Err(Rejected::new(Rejection::Form, "an ABI other than 1"));
    }
    let allowance = kind.allowance();
    let words = match request.mode {
        Mode::Normalize => {
            spirv_bounds::pre(&request.words, allowance).map_err(bounds)?;
            let output = tool_output(tools.run(Tool::Optimizer, &words_bytes(&request.words)))?;
            words_of(&output)?
        }
        Mode::Reread => request.words.clone(),
    };
    tool_output(tools.run(Tool::Validator, &words_bytes(&words)))?;
    ValidatedSpirv::new(
        words.clone().into(),
        kind.vertex(),
        allowance,
        kind.window_image(),
    )
    .map_err(bounds)?;
    Ok(words)
}

fn bounds(error: koke_gpu::spirv_bounds::BoundsError) -> Rejected {
    Rejected::new(Rejection::from(&error), error.to_string())
}

/// What a tool wrote when it accepted the words, or the refusal its end means.
fn tool_output(run: ToolRun) -> Result<Vec<u8>, Rejected> {
    match run {
        ToolRun::Done(output) => Ok(output),
        ToolRun::Refused(log) => Err(Rejected::new(Rejection::Invalid, log)),
        ToolRun::OutOfBudget(log) => Err(Rejected::new(Rejection::UnrollBudget, log)),
        ToolRun::Missing => Err(Rejected::new(
            Rejection::NoTools,
            "spirv-opt or spirv-val is not in the PATH",
        )),
        ToolRun::TooLong => Err(too_long()),
    }
}

fn too_long() -> Rejected {
    Rejected::new(Rejection::Limit, "R2S's output is longer than 960 KiB")
}

/// The words of R2S's output.
fn words_of(bytes: &[u8]) -> Result<Vec<u32>, Rejected> {
    if bytes.len() > MAX_WORDS * 4 {
        return Err(too_long());
    }
    if !bytes.len().is_multiple_of(4) {
        return Err(Rejected::new(
            Rejection::Invalid,
            "spirv-opt wrote no whole words",
        ));
    }
    Ok(bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|w| u32::from_le_bytes(*w))
        .collect())
}

/// The little-endian bytes of `words`.
pub(crate) fn words_bytes(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// The process's peak virtual memory (`VmPeak`), in KiB; 0 if it cannot be read.
fn peak_kib() -> u32 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|status| {
            status
                .lines()
                .find_map(|l| l.strip_prefix("VmPeak:"))
                .and_then(|v| v.trim().trim_end_matches("kB").trim().parse().ok())
        })
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::check;
    use crate::app::shaders::protocol::{Mode, Request, Verdict};
    use crate::app::shaders::reason::Rejection;
    use crate::app::shaders::testdata;
    use crate::app::shaders::tools::{SpawnedTools, Tool, ToolRun, Tools};

    fn request(mode: Mode, kind: u32, words: &[u32]) -> Request {
        Request {
            mode,
            kind,
            abi: 1,
            words: words.to_vec(),
        }
    }

    /// The installed tools under the test's own limits (lowering a test process's limits
    /// would starve its other threads; the real child's limits are the kokewm crate's test).
    const TOOLS: SpawnedTools = SpawnedTools { limits: None };

    #[track_caller]
    fn rejected(verdict: &Verdict) -> Rejection {
        match verdict {
            Verdict::Rejected(r) => r.reason,
            Verdict::Accepted { .. } => panic!("accepted"),
        }
    }

    #[test]
    fn a_plain_shader_is_normalized_and_accepted_with_its_hash() {
        let verdict = check(&request(Mode::Normalize, 1, &testdata::plain()), &TOOLS);
        let Verdict::Accepted { words, sha256 } = verdict else {
            panic!("{verdict:?}");
        };
        assert_ne!(words, testdata::plain(), "R2S changed the words");
        let again = check(&request(Mode::Reread, 1, &words), &TOOLS);
        assert_eq!(
            again,
            Verdict::Accepted {
                words: words.clone(),
                sha256
            },
            "a copy's words are accepted as they are"
        );
    }

    #[test]
    fn discard_is_accepted_with_the_demote_capability() {
        let verdict = check(&request(Mode::Normalize, 1, &testdata::discard()), &TOOLS);
        let Verdict::Accepted { words, .. } = verdict else {
            panic!("{verdict:?}");
        };
        assert!(
            words.windows(2).any(|w| w == [0x0002_0011, 5379]),
            "OpCapability DemoteToHelperInvocation"
        );
    }

    #[test]
    fn an_unknown_kind_or_abi_is_form() {
        let words = testdata::plain();
        assert_eq!(
            rejected(&check(&request(Mode::Normalize, 4, &words), &TOOLS)),
            Rejection::Form
        );
        let mut abi2 = request(Mode::Normalize, 1, &words);
        abi2.abi = 2;
        assert_eq!(rejected(&check(&abi2, &TOOLS)), Rejection::Form);
    }

    #[test]
    fn each_kind_takes_the_shaders_of_its_interface() {
        for (kind, words) in [
            (1, testdata::abi_v1()),
            (2, testdata::plain()),
            (3, testdata::ui_fill()),
        ] {
            let verdict = check(&request(Mode::Normalize, kind, &words), &TOOLS);
            assert!(
                matches!(verdict, Verdict::Accepted { .. }),
                "kind {kind}: {verdict:?}"
            );
        }
    }

    #[test]
    fn a_ui_fill_that_samples_binding_0_is_interface() {
        let verdict = check(&request(Mode::Normalize, 3, &testdata::plain()), &TOOLS);
        assert_eq!(rejected(&verdict), Rejection::Interface);
    }

    #[test]
    fn loops_left_after_r2s_are_loop() {
        for (name, words) in testdata::loops() {
            let verdict = check(&request(Mode::Normalize, 1, &words), &TOOLS);
            assert_eq!(rejected(&verdict), Rejection::Loop, "{name}");
        }
    }

    #[test]
    fn an_unrolled_loop_is_accepted() {
        let verdict = check(&request(Mode::Normalize, 1, &testdata::unrolled()), &TOOLS);
        assert!(matches!(verdict, Verdict::Accepted { .. }), "{verdict:?}");
    }

    /// Tools that answer as told, recording what they were asked.
    struct Scripted {
        optimizer: ToolRun,
        validator: ToolRun,
        asked: RefCell<Vec<Tool>>,
    }

    impl Tools for Scripted {
        fn run(&self, tool: Tool, _: &[u8]) -> ToolRun {
            self.asked.borrow_mut().push(tool);
            match tool {
                Tool::Optimizer => self.optimizer.clone(),
                Tool::Validator => self.validator.clone(),
            }
        }
    }

    fn scripted(optimizer: ToolRun, validator: ToolRun) -> Scripted {
        Scripted {
            optimizer,
            validator,
            asked: RefCell::default(),
        }
    }

    #[test]
    fn each_end_of_a_tool_is_its_refusal() {
        let words = testdata::plain();
        let done = ToolRun::Done(super::words_bytes(&words));
        for (optimizer, validator, reason) in [
            (
                ToolRun::Refused("bad".into()),
                done.clone(),
                Rejection::Invalid,
            ),
            (
                ToolRun::OutOfBudget("SIGXCPU".into()),
                done.clone(),
                Rejection::UnrollBudget,
            ),
            (ToolRun::Missing, done.clone(), Rejection::NoTools),
            (ToolRun::TooLong, done.clone(), Rejection::Limit),
            (
                ToolRun::Done(vec![1, 2, 3]),
                done.clone(),
                Rejection::Invalid,
            ),
            (
                done.clone(),
                ToolRun::Refused("bad".into()),
                Rejection::Invalid,
            ),
            (done.clone(), ToolRun::Missing, Rejection::NoTools),
            (
                done.clone(),
                ToolRun::OutOfBudget("SIGKILL".into()),
                Rejection::UnrollBudget,
            ),
        ] {
            let tools = scripted(optimizer.clone(), validator.clone());
            let verdict = check(&request(Mode::Normalize, 1, &words), &tools);
            assert_eq!(
                rejected(&verdict),
                reason,
                "{optimizer:?} then {validator:?}"
            );
        }
    }

    #[test]
    fn the_pre_checks_refuse_before_any_tool() {
        let tools = scripted(ToolRun::Missing, ToolRun::Missing);
        let verdict = check(
            &request(Mode::Normalize, 1, &[0x0723_0203, 0, 0, 0, 0]),
            &tools,
        );
        assert_eq!(rejected(&verdict), Rejection::Form);
        assert!(tools.asked.borrow().is_empty());
    }

    #[test]
    fn a_copy_is_validated_but_not_normalized_again() {
        let words = testdata::plain();
        let tools = scripted(ToolRun::Missing, ToolRun::Done(Vec::new()));
        let _ = check(&request(Mode::Reread, 1, &words), &tools);
        assert_eq!(*tools.asked.borrow(), vec![Tool::Validator]);
    }
}
