// SPDX-License-Identifier: GPL-3.0-or-later
//! kokeWM's re-check of a child's answer (m7-plan 4.7): the child is trusted only for
//! `spirv-val`'s verdict. The returned words must hash to the SHA-256 the child gave (and,
//! for a copy, to the copy's), and they pass the post checks and their kind's interface
//! again here, as they become a [`ValidatedSpirv`]. A child that failed or answered
//! wrongly refuses the shader as one past the child's budget.

use sha2::{Digest as _, Sha256};

use super::child::words_bytes;
use super::protocol::{Verdict, decode_answer};
use super::reason::{Rejected, Rejection};
use super::run_child::ChildFailed;
use super::source::ShaderKind;
use koke_render::ValidatedSpirv;

/// A shader that passed: its checked words and their SHA-256 (which keys its pipelines and
/// blobs; m7-plan 4.7).
#[derive(Clone, Debug)]
pub(crate) struct CheckedShader {
    pub(crate) shader: ValidatedSpirv,
    pub(crate) output_sha256: [u8; 32],
}

/// What a check came to.
#[derive(Clone, Debug)]
pub(crate) enum Outcome {
    Ready(CheckedShader),
    Rejected(Rejected),
}

impl Outcome {
    /// The refusal, if it is one.
    pub(crate) fn rejected(&self) -> Option<&Rejected> {
        match self {
            Self::Rejected(rejected) => Some(rejected),
            Self::Ready(_) => None,
        }
    }
}

/// Re-checks a child's run for a shader of `kind`; `expected` is the SHA-256 the words must
/// have (a copy's), if any.
pub(crate) fn recheck(
    kind: ShaderKind,
    run: Result<Vec<u8>, ChildFailed>,
    expected: Option<[u8; 32]>,
) -> Outcome {
    // The child's own failures: told as past its budget (the contract has no reason of its
    // own for them), kept for the connection only (J-7188 as choice (d) settled it).
    let budget = |log: String| Outcome::Rejected(Rejected::transient(Rejection::UnrollBudget, log));
    let bytes = match run {
        Ok(bytes) => bytes,
        Err(failed) => return budget(failed.to_string()),
    };
    let answer = match decode_answer(&bytes) {
        Ok(answer) => answer,
        Err(e) => return budget(format!("the checking child's answer: {e}")),
    };
    let (words, sha256) = match answer.verdict {
        Verdict::Rejected(rejected) => return Outcome::Rejected(rejected),
        Verdict::Accepted { words, sha256 } => (words, sha256),
    };
    let actual: [u8; 32] = Sha256::digest(words_bytes(&words)).into();
    if actual != sha256 {
        return budget("the checking child's words do not have the hash it gave".into());
    }
    if expected.is_some_and(|expected| expected != actual) {
        return budget("the checked words are not the copy's".into());
    }
    match ValidatedSpirv::new(
        words.into(),
        kind.vertex(),
        kind.allowance(),
        kind.window_image(),
    ) {
        Ok(shader) => Outcome::Ready(CheckedShader {
            shader,
            output_sha256: actual,
        }),
        Err(e) => Outcome::Rejected(Rejected::new(Rejection::from(&e), e.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use koke_time::Clock as _;
    use sha2::{Digest as _, Sha256};

    use super::{Outcome, recheck};
    use crate::app::clock::MonotonicClock;
    use crate::app::shaders::child::words_bytes;
    use crate::app::shaders::protocol::{Answer, Verdict, encode_answer};
    use crate::app::shaders::reason::{Rejected, Rejection};
    use crate::app::shaders::run_child::ChildFailed;
    use crate::app::shaders::source::ShaderKind;
    use crate::app::shaders::testdata;

    fn accepted(words: Vec<u32>) -> Vec<u8> {
        let sha256 = Sha256::digest(words_bytes(&words)).into();
        encode_answer(&Answer {
            verdict: Verdict::Accepted { words, sha256 },
            peak_kib: 0,
        })
    }

    #[track_caller]
    fn reason(outcome: &Outcome) -> Rejection {
        outcome.rejected().expect("a refusal").reason
    }

    #[test]
    fn words_within_the_bounds_are_ready_with_their_hash() {
        let words = testdata::plain();
        let outcome = recheck(ShaderKind::WindowPlane, Ok(accepted(words.clone())), None);
        let Outcome::Ready(checked) = outcome else {
            panic!("{outcome:?}");
        };
        assert_eq!(checked.shader.words(), &words[..]);
        assert_eq!(
            checked.output_sha256,
            <[u8; 32]>::from(Sha256::digest(words_bytes(&words)))
        );
    }

    #[test]
    fn a_hash_that_does_not_match_the_words_is_refused() {
        let mut bytes = accepted(testdata::plain());
        bytes[20] ^= 1;
        let outcome = recheck(ShaderKind::WindowPlane, Ok(bytes), None);
        assert_eq!(reason(&outcome), Rejection::UnrollBudget);
        let outcome = recheck(
            ShaderKind::WindowPlane,
            Ok(accepted(testdata::plain())),
            Some([0; 32]),
        );
        assert_eq!(
            reason(&outcome),
            Rejection::UnrollBudget,
            "not the copy's words"
        );
    }

    /// The child is trusted only for spirv-val: words it accepted that break the post checks
    /// or the kind's interface are refused here.
    #[test]
    fn the_post_checks_and_the_interface_run_again() {
        let outcome = recheck(ShaderKind::UiFill, Ok(accepted(testdata::plain())), None);
        assert_eq!(reason(&outcome), Rejection::Interface);
        let (_, looping) = testdata::loops().remove(0);
        let outcome = recheck(ShaderKind::WindowPlane, Ok(accepted(looping)), None);
        assert_eq!(reason(&outcome), Rejection::Loop);
    }

    #[test]
    fn a_childs_refusal_and_its_failures_come_through() {
        let refused = encode_answer(&Answer {
            verdict: Verdict::Rejected(Rejected::new(Rejection::Limit, "4097 instructions")),
            peak_kib: 0,
        });
        let outcome = recheck(ShaderKind::WindowMesh, Ok(refused), None);
        assert_eq!(reason(&outcome), Rejection::Limit);
        let outcome = recheck(
            ShaderKind::WindowMesh,
            Err(ChildFailed::Deadline(std::time::Duration::from_secs(2))),
            None,
        );
        assert_eq!(reason(&outcome), Rejection::UnrollBudget);
        let outcome = recheck(ShaderKind::WindowMesh, Ok(b"KSPVANS1".to_vec()), None);
        assert_eq!(reason(&outcome), Rejection::UnrollBudget);
    }

    /// J-7188 as choice (d) settled it: the child's own failures (its deadline, a broken
    /// answer, words that do not hash as it said) are transient; a tool's limit, which the
    /// child answers, is not.
    #[test]
    fn a_childs_own_failures_are_transient_and_a_tools_limit_is_not() {
        let transient = |outcome: Outcome| outcome.rejected().expect("a refusal").transient;
        let deadline = Err(ChildFailed::Deadline(std::time::Duration::from_secs(2)));
        assert!(transient(recheck(ShaderKind::WindowPlane, deadline, None)));
        let broken = Ok(b"KSPVANS1".to_vec());
        assert!(transient(recheck(ShaderKind::WindowPlane, broken, None)));
        let mut lying = accepted(testdata::plain());
        lying[20] ^= 1;
        assert!(transient(recheck(ShaderKind::WindowPlane, Ok(lying), None)));
        let limit = encode_answer(&Answer {
            verdict: Verdict::Rejected(Rejected::new(Rejection::UnrollBudget, "spirv-opt: 9")),
            peak_kib: 0,
        });
        assert!(!transient(recheck(
            ShaderKind::WindowPlane,
            Ok(limit),
            None
        )));
    }

    /// CX2-1's gate, the parent's half: words sharing one struct 16 levels deep, as a child
    /// might return them having vouched for them, are refused (FORM) within the type walks'
    /// caps. The memory of the run is capped by the test's own cap (scripts/capped.sh).
    #[test]
    fn a_shared_type_16_levels_deep_is_refused_by_the_recheck_within_its_caps() {
        for words in [testdata::shared_16(), testdata::shared_16_overlapping()] {
            let start = MonotonicClock.now();
            let outcome = recheck(ShaderKind::WindowPlane, Ok(accepted(words)), None);
            let took = MonotonicClock.now().saturating_duration_since(start);
            assert_eq!(reason(&outcome), Rejection::Form, "{outcome:?}");
            assert!(took.as_millis() < 500, "the re-check took {took:?}");
        }
    }
}
