// SPDX-License-Identifier: GPL-3.0-or-later
//! The checking child of users' shaders as the product runs it (m7-plan 4.7, G1): the
//! built `kokewm --check-spirv`, its own limits and its tools' (spirv-opt and spirv-val
//! from the PATH), on the checker's test shaders (kokewm-core's `app/shaders/testdata`,
//! glslc -O0 and spirv-as). The hostile ones must end within the child's limits: the child
//! answers and exits by itself, never killed by its CPU limit or a signal. The gate runs this
//! test beside the whole workspace's, so the wall clock is no bound here (AU-T-10): each run
//! prints the child's peak virtual memory and its wall time as a record (the G1 measurements;
//! run with --nocapture), and the parent's re-checks are bounded by their thread's CPU time.
#![expect(
    clippy::disallowed_methods,
    reason = "the test records the child's wall time; the binary has no Clock to inject"
)]

use std::io::{Read as _, Write as _};
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::process::ExitStatusExt as _;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use koke_gpu::spirv_bounds::{Allowance, BoundsError};
use koke_render::{UserVertex, ValidatedSpirv};

const KOKEWM: &str = env!("CARGO_BIN_EXE_kokewm");
/// The most CPU time the parent's re-check of one shader may take on this thread.
const RECHECK_CPU: Duration = Duration::from_millis(100);

/// The CPU time this thread has used.
fn thread_cpu() -> Duration {
    let spent = nix::time::clock_gettime(nix::time::ClockId::CLOCK_THREAD_CPUTIME_ID)
        .expect("the thread's CPU clock");
    Duration::from(spent)
}

macro_rules! fixture {
    ($file:literal) => {
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../kokewm-core/src/app/shaders/testdata/",
            $file
        ))
    };
}

fn words(bytes: &[u8]) -> Vec<u32> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|w| u32::from_le_bytes(*w))
        .collect()
}

/// The child's request (kokewm-core's `app::shaders::protocol`): normalize a window plane
/// effect of ABI v1.
fn request(words: &[u32]) -> Vec<u8> {
    request_in(NORMALIZE, words)
}

const NORMALIZE: u32 = 1;
const REREAD: u32 = 2;

/// The contract's `ShaderKind`s.
const PLANE: u32 = 1;
const MESH: u32 = 2;
const UI_FILL: u32 = 3;

/// The child's request of `mode` (1 normalize, 2 re-read a copy) of a window plane effect.
fn request_in(mode: u32, words: &[u32]) -> Vec<u8> {
    request_of(mode, PLANE, words)
}

/// The child's request of `mode` of a shader of `kind` (the contract's `ShaderKind`), ABI v1.
fn request_of(mode: u32, kind: u32, words: &[u32]) -> Vec<u8> {
    let mut bytes = b"KSPVREQ1".to_vec();
    for n in [mode, kind, 1, words.len() as u32] {
        bytes.extend_from_slice(&n.to_le_bytes());
    }
    for w in words {
        bytes.extend_from_slice(&w.to_le_bytes());
    }
    bytes
}

/// What the child answered.
#[derive(Debug)]
struct Answer {
    /// 0 accepted, else the refusal's number (freeze table 1.5's `ShaderRejection`).
    verdict: u32,
    peak_kib: u32,
    words: Vec<u32>,
    log: String,
}

const FORM: u32 = 1;
const INVALID: u32 = 2;
const LOOP: u32 = 3;
const LIMIT: u32 = 4;
const INTERFACE: u32 = 5;
const UNROLL_BUDGET: u32 = 6;
const NO_TOOLS: u32 = 8;
/// An accepted verdict, in the tables.
const ACCEPTED: u32 = 0;

/// Runs the child on `words` with `path` as its whole environment, and reads its answer; it
/// must end by itself, within its limits.
fn check_in(words: &[u32], path: &std::ffi::OsStr, what: &str) -> Answer {
    run_child(&request(words), &[("PATH", path)], what)
}

/// Runs the child on `request` with `env` as its whole environment, and reads its answer; it
/// must exit by itself (its CPU limit's SIGXCPU or another signal ending it is a failure).
fn run_child(request: &[u8], env: &[(&str, &std::ffi::OsStr)], what: &str) -> Answer {
    let start = Instant::now();
    let mut child = Command::new(KOKEWM)
        .arg("--check-spirv")
        .env_clear()
        .envs(env.iter().copied())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the child starts");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(request)
        .expect("the request");
    let mut out = Vec::new();
    child.stdout.take().unwrap().read_to_end(&mut out).unwrap();
    let status = child.wait().unwrap();
    let took = start.elapsed();
    assert!(
        status.signal().is_none(),
        "{what}: the child was killed past its limits ({status:?}, after {took:?})"
    );
    assert!(status.success(), "{what}: {status:?}");
    let u32_at = |at: usize| u32::from_le_bytes(out[at..at + 4].try_into().unwrap());
    assert_eq!(&out[..8], b"KSPVANS1", "{what}");
    let count = u32_at(48) as usize;
    let words = words_of(&out[52..52 + count * 4]);
    let log_at = 52 + count * 4;
    let log_len = u32_at(log_at) as usize;
    let answer = Answer {
        verdict: u32_at(8),
        peak_kib: u32_at(12),
        words,
        log: String::from_utf8(out[log_at + 4..log_at + 4 + log_len].to_vec()).unwrap(),
    };
    eprintln!(
        "G1 measure: {what}: verdict {} peak {} KiB wall {:.1} ms{}",
        answer.verdict,
        answer.peak_kib,
        took.as_secs_f64() * 1e3,
        if answer.verdict == 0 {
            format!(" words {}", answer.words.len())
        } else {
            format!(" ({})", answer.log.lines().next().unwrap_or_default())
        }
    );
    answer
}

fn words_of(bytes: &[u8]) -> Vec<u32> {
    words(bytes)
}

fn check(words: &[u32], what: &str) -> Answer {
    check_in(words, &std::env::var_os("PATH").unwrap_or_default(), what)
}

const WINDOW: Allowance = Allowance { demote: true };

/// The parent's re-check of accepted words: the post checks and the interface, once.
fn recheck(words: &[u32]) -> Result<ValidatedSpirv, BoundsError> {
    recheck_as(PLANE, words)
}

/// The parent's re-check of accepted words of `kind`, with its vertex stage and bindings (as
/// kokewm-core's `ShaderKind` gives them: a UI fill has no window image; `discard` for every
/// kind).
fn recheck_as(kind: u32, words: &[u32]) -> Result<ValidatedSpirv, BoundsError> {
    let vertex = if kind == MESH {
        UserVertex::Mesh
    } else {
        UserVertex::Plane
    };
    ValidatedSpirv::new(Arc::from(words), vertex, WINDOW, kind != UI_FILL)
}

/// Each `(what, words, kind, verdict)` through the product child: the verdict it gives, and for
/// an accepted one R2S's words, which the parent's re-check takes.
fn assert_verdicts(table: &[(&str, Vec<u32>, u32, u32)]) {
    let mut wrong = Vec::new();
    for (what, words, kind, verdict) in table {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let answer = run_child(
            &request_of(NORMALIZE, *kind, words),
            &[("PATH", &path)],
            what,
        );
        if answer.verdict != *verdict {
            let log = answer.log.lines().next().unwrap_or_default().to_owned();
            wrong.push(format!("{what}: {} not {verdict} ({log})", answer.verdict));
            continue;
        }
        if answer.verdict == ACCEPTED
            && let Err(e) = recheck_as(*kind, &answer.words)
        {
            wrong.push(format!(
                "{what}: the parent's re-check refused R2S's words: {e}"
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn accepted_shaders_come_back_normalized_and_pass_the_parents_recheck() {
    for (what, words) in [
        ("plain", words(fixture!("plain.frag.spv"))),
        ("discard", words(fixture!("discard.frag.spv"))),
        ("unrolled", words(fixture!("unrolled.frag.spv"))),
        ("abi_v1", words(fixture!("abi_v1.frag.spv"))),
    ] {
        let answer = check(&words, what);
        assert_eq!(answer.verdict, 0, "{what}: {}", answer.log);
        assert_ne!(answer.words, words, "{what}: R2S's output");
        let start = thread_cpu();
        recheck(&answer.words).unwrap_or_else(|e| panic!("{what}: {e}"));
        eprintln!(
            "G1 measure: {what}: parent re-check {:?} of CPU",
            thread_cpu() - start
        );
    }
}

/// Whether `words` hold a GLSL.std.450 `SClamp` or `UClamp` (an `OpExtInst`).
fn clamps(words: &[u32]) -> bool {
    let mut at = 5;
    while at < words.len() {
        let count = (words[at] >> 16) as usize;
        if words[at] & 0xffff == 12 && count > 4 && matches!(words[at + 4], 44 | 45) {
            return true;
        }
        at += count.max(1);
    }
    false
}

/// CX15-1, the checker's side: R2S clamps a runtime index into an array (here a function's),
/// so an index past it reads an element within it; the GPU bounds the image reads.
#[test]
fn r2s_clamps_a_runtime_index_into_an_array() {
    let words = words(fixture!("dynamic_index.frag.spv"));
    assert!(!clamps(&words), "glslc -O0 leaves the index as it is");
    let answer = check(&words, "a runtime index");
    assert_eq!(answer.verdict, 0, "{}", answer.log);
    assert!(clamps(&answer.words), "a clamp guards the index");
    recheck(&answer.words).expect("the parent's re-check");
}

#[test]
fn loops_left_after_r2s_are_refused() {
    for (what, bytes) in [
        ("unmarked", &fixture!("loop_unmarked.frag.spv")[..]),
        ("dynamic bound", fixture!("loop_dynamic.frag.spv")),
        (
            "while (true) with a break",
            fixture!("loop_while_break.frag.spv"),
        ),
        ("do-while", fixture!("loop_do_while.frag.spv")),
        (
            "break in [[unroll]]",
            fixture!("loop_unroll_break.frag.spv"),
        ),
        (
            "return in [[unroll]]",
            fixture!("loop_unroll_return.frag.spv"),
        ),
        (
            "continue in [[unroll]]",
            fixture!("loop_unroll_continue.frag.spv"),
        ),
    ] {
        assert_eq!(check(&words(bytes), what).verdict, LOOP, "{what}");
    }
}

/// P0-2's 100,000 iterations: spirv-opt runs out of its CPU or address space limit within
/// the child, well inside the parent's deadline.
#[test]
fn an_unroll_too_large_runs_out_of_the_tools_limits() {
    let answer = check(&words(fixture!("unroll_100000.frag.spv")), "unroll 100000");
    assert_eq!(answer.verdict, UNROLL_BUDGET, "{}", answer.log);
}

/// CX2-1's gate, the child's half: a push block sharing one struct 16 levels deep goes
/// through the product child (R2S and spirv-val accept the laid-out one) and is refused by
/// the post checks' type walk within the child's limits; the overlapping one (4^16 leaves)
/// takes spirv-opt past its CPU limit. The parent's re-check refuses the same words in
/// microseconds, whatever a child said of them.
#[test]
fn a_type_shared_16_levels_deep_is_refused_by_the_child_and_the_parent() {
    for (what, bytes, refusals) in [
        ("shared 16", &fixture!("shared_16.spv")[..], &[FORM][..]),
        (
            "shared 16 overlapping",
            fixture!("shared_16_overlapping.spv"),
            &[FORM, INVALID, UNROLL_BUDGET],
        ),
    ] {
        let answer = check(&words(bytes), what);
        assert!(refusals.contains(&answer.verdict), "{what}: {answer:?}");
        let start = thread_cpu();
        let refused = recheck(&words(bytes));
        let took = thread_cpu() - start;
        eprintln!("G1 measure: {what}: parent re-check {took:?} of CPU ({refused:?})");
        assert!(
            matches!(refused, Err(BoundsError::Form(_))),
            "{what}: {refused:?}"
        );
        assert!(took < RECHECK_CPU, "{what}: {took:?} of CPU");
    }
}

/// Hostile forms: a huge id bound, types nested past the walks' depth, 200 nested
/// selections. Each ends within the limits with a verdict.
#[test]
fn hostile_forms_end_within_the_limits() {
    let mut huge_bound = words(fixture!("plain.frag.spv"));
    huge_bound[3] = 0xffff_fff0;
    let answer = check(&huge_bound, "id bound 0xfffffff0");
    assert_ne!(answer.verdict, 0, "{answer:?}");
    let mut big_bound = words(fixture!("plain.frag.spv"));
    big_bound[3] = 4_194_288;
    let answer = check(&big_bound, "id bound 4194288");
    assert!(
        answer.verdict != 0 || recheck(&answer.words).is_ok(),
        "accepted only with compacted ids"
    );
    let answer = check(&words(fixture!("deep_types.frag.spv")), "types 24 deep");
    assert_eq!(answer.verdict, FORM, "{answer:?}");
    let answer = check(
        &words(fixture!("deep_branches.frag.spv")),
        "200 nested selections",
    );
    assert!(matches!(answer.verdict, 0 | LIMIT), "{answer:?}");
}

#[test]
fn without_the_tools_in_its_path_the_child_refuses_with_no_tools() {
    let empty = tempfile::tempdir().unwrap();
    let answer = check_in(
        &words(fixture!("plain.frag.spv")),
        empty.path().as_os_str(),
        "no tools",
    );
    assert_eq!(answer.verdict, NO_TOOLS, "{answer:?}");
}

/// A stand-in `spirv-opt` reports the limits it starts with: the tool's soft limits
/// (192 MiB, 1 s), the child's hard ones (J-5564's (b)), no core files.
#[test]
fn the_tools_start_under_their_lowered_limits() {
    let dir = tempfile::tempdir().unwrap();
    let opt = dir.path().join("spirv-opt");
    std::fs::write(&opt, "#!/bin/sh\ncat /proc/self/limits >&2\nexit 1\n").unwrap();
    std::fs::set_permissions(&opt, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path =
        std::env::join_paths([dir.path(), Path::new("/usr/bin"), Path::new("/bin")]).unwrap();
    let answer = check_in(&words(fixture!("plain.frag.spv")), &path, "stand-in tool");
    assert_eq!(answer.verdict, INVALID, "{answer:?}");
    let limit = |name: &str| {
        let line = answer
            .log
            .lines()
            .find(|l| l.starts_with(name))
            .unwrap_or_else(|| panic!("{name} in {}", answer.log));
        line[name.len()..]
            .split_whitespace()
            .take(2)
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(limit("Max address space"), ["201326592", "268435456"]);
    assert_eq!(limit("Max cpu time"), ["1", "2"]);
    assert_eq!(limit("Max core file size"), ["0", "0"]);
}

/// The first `name` in an absolute directory of the test's `PATH` (as kokeWM resolves it:
/// J-7223).
fn tool(name: &str) -> std::path::PathBuf {
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .find(|at| at.is_file())
        .unwrap_or_else(|| panic!("{name} is installed (12 の 3)"))
}

/// J-7223 as choice (d) settled it: the product child runs the tools at the absolute paths
/// kokeWM resolved and handed it, with no `PATH`; paths that lead nowhere are `NO_TOOLS`.
#[test]
fn the_child_runs_the_tools_at_the_absolute_paths_kokewm_hands_it() {
    let (opt, val) = (tool("spirv-opt"), tool("spirv-val"));
    let plain = words(fixture!("plain.frag.spv"));
    let env = [
        ("KOKEWM_SPIRV_OPT", opt.as_os_str()),
        ("KOKEWM_SPIRV_VAL", val.as_os_str()),
    ];
    let answer = run_child(&request(&plain), &env, "absolute tools");
    assert_eq!(answer.verdict, 0, "{}", answer.log);
    let nowhere = std::ffi::OsStr::new("/nonexistent/spirv-opt");
    let env = [("KOKEWM_SPIRV_OPT", nowhere), ("KOKEWM_SPIRV_VAL", nowhere)];
    let answer = run_child(&request(&plain), &env, "tools nowhere");
    assert_eq!(answer.verdict, NO_TOOLS, "{answer:?}");
}

/// G1/G5's gate, the child's half (m7-plan 4.7 '写しの中の SPIR-V'; J-7227): a shader whose
/// bytes R2S changes is copied as R2S's output, and the copy's re-read (`spirv-val` and the
/// post checks, no R2S) takes those words back as they are.
#[test]
fn a_copy_of_r2s_output_is_read_back_as_it_is() {
    let plain = words(fixture!("plain.frag.spv"));
    let normalized = check(&plain, "normalize for the copy");
    assert_eq!(normalized.verdict, 0, "{}", normalized.log);
    assert_ne!(normalized.words, plain, "R2S changes its bytes");
    let path = std::env::var_os("PATH").unwrap_or_default();
    let reread = run_child(
        &request_in(REREAD, &normalized.words),
        &[("PATH", &path)],
        "the copy's re-read",
    );
    assert_eq!(reread.verdict, 0, "{}", reread.log);
    assert_eq!(reread.words, normalized.words, "no R2S at a re-read");
    recheck(&reread.words).expect("the parent's re-check");
}

/// The words of P0-2's sample `$file` (`app/shaders/testdata/p0_2`, its `gen.sh`).
macro_rules! p0_2 {
    ($file:literal) => {
        words(include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../kokewm-core/src/app/shaders/testdata/p0_2/",
            $file
        )))
    };
}

/// m7-plan 7: P0-2's GLSL samples (G1–G14 and the shapes beside them; P0-2.md's table, glslc
/// -O0 as the SDK's helper compiles, the draft ABI v1 header `koke_effect.glsl`, whose push
/// block is ABI v1's) get the product child's verdicts, and its accepted words pass the
/// parent's re-check. Where the product's rules moved after P0-2's draft checker, the row says
/// so: `discard` and `demote` are allowed for every kind (J-5451); the draft's interface
/// refusals of two entry points and depth replacing are form refusals here.
#[test]
fn p0_2_g_samples_get_their_verdicts() {
    assert_verdicts(&[
        (
            "G1 burn_unroll",
            p0_2!("burn_unroll.frag.spv"),
            PLANE,
            ACCEPTED,
        ),
        (
            "G1 as a UI fill (binding 0 is not its)",
            p0_2!("burn_unroll.frag.spv"),
            UI_FILL,
            INTERFACE,
        ),
        ("G2 plain_loop", p0_2!("plain_loop.frag.spv"), PLANE, LOOP),
        (
            "G3 dynamic_loop",
            p0_2!("dynamic_loop.frag.spv"),
            PLANE,
            LOOP,
        ),
        (
            "G4a unroll_64_samples",
            p0_2!("unroll_64_samples.frag.spv"),
            PLANE,
            LIMIT,
        ),
        (
            "unroll_16_samples",
            p0_2!("unroll_16_samples.frag.spv"),
            PLANE,
            ACCEPTED,
        ),
        (
            "unroll_nested 4x4",
            p0_2!("unroll_nested.frag.spv"),
            PLANE,
            ACCEPTED,
        ),
        (
            "G4b unroll_alu_900",
            p0_2!("unroll_alu_900.frag.spv"),
            PLANE,
            ACCEPTED,
        ),
        (
            "G4b unroll_alu_2048",
            p0_2!("unroll_alu_2048.frag.spv"),
            PLANE,
            LIMIT,
        ),
        (
            "G5 early_return_in_loop",
            p0_2!("early_return_in_loop.frag.spv"),
            PLANE,
            LOOP,
        ),
        ("unroll_break", p0_2!("unroll_break.frag.spv"), PLANE, LOOP),
        (
            "unroll_helper_call",
            p0_2!("unroll_helper_call.frag.spv"),
            PLANE,
            ACCEPTED,
        ),
        (
            "while_unroll_const",
            p0_2!("while_unroll_const.frag.spv"),
            PLANE,
            ACCEPTED,
        ),
        ("G6 while_break", p0_2!("while_break.frag.spv"), PLANE, LOOP),
        ("G6 do_while", p0_2!("do_while.frag.spv"), PLANE, LOOP),
        ("G7 spec_const", p0_2!("spec_const.frag.spv"), PLANE, FORM),
        ("G8 discard", p0_2!("discard.frag.spv"), PLANE, ACCEPTED),
        ("G8b demote", p0_2!("demote.frag.spv"), PLANE, ACCEPTED),
        (
            "G9 fetch_size",
            p0_2!("fetch_size.frag.spv"),
            PLANE,
            ACCEPTED,
        ),
        ("G10 binding1", p0_2!("binding1.frag.spv"), PLANE, ACCEPTED),
        (
            "G11 derivatives",
            p0_2!("derivatives.frag.spv"),
            PLANE,
            ACCEPTED,
        ),
        (
            "G12 mesh_effect",
            p0_2!("mesh_effect.frag.spv"),
            MESH,
            ACCEPTED,
        ),
        (
            "G13 debug_info (-g)",
            p0_2!("debug_info.frag.spv"),
            PLANE,
            ACCEPTED,
        ),
        ("G14 float64", p0_2!("float64.frag.spv"), PLANE, FORM),
    ]);
}

/// m7-plan 7: P0-2's assembly samples (A1–A7: G1's module with one rule broken, spirv-as and
/// the header word it cannot write) get the product child's verdicts; A6's id bound is
/// compacted by R2S, so its words pass the parent's re-check.
#[test]
fn p0_2_assembly_samples_get_their_verdicts() {
    assert_verdicts(&[
        ("A1 an extension", p0_2!("a1_extension.spv"), PLANE, FORM),
        (
            "A2 two entry points",
            p0_2!("a2_two_entries.spv"),
            PLANE,
            FORM,
        ),
        ("A3 version 1.7", p0_2!("a3_version_1_7.spv"), PLANE, FORM),
        (
            "A4 depth replacing",
            p0_2!("a4_depth_replacing.spv"),
            PLANE,
            FORM,
        ),
        (
            "A5 a back edge, loop control None",
            p0_2!("a5_back_edge_none.spv"),
            PLANE,
            LOOP,
        ),
        (
            "A5b a back edge, DontUnroll",
            p0_2!("a5b_back_edge_dont_unroll.spv"),
            PLANE,
            LOOP,
        ),
        (
            "A6 id bound 0x3ffff0",
            p0_2!("a6_id_bound_max.spv"),
            PLANE,
            ACCEPTED,
        ),
        (
            "A7 an unstructured back edge",
            p0_2!("a7_unstructured_back_edge.spv"),
            PLANE,
            INVALID,
        ),
    ]);
}

/// m7-plan 7 and G2's HLSL note: P0-2's HLSL samples as glslang's HLSL front end writes them
/// (`.hlsl.spv` as written, `.dx9.hlsl.spv` with `--hlsl-dx9-compatible`; the SDK's helper
/// takes no HLSL, so a user hands kokeWM these words) go from the product's entry, the checking
/// child, to the parent's re-check. H1's and H2's `sampler2D` needs the dx9 flag (else the words
/// are not valid SPIR-V); a `Texture2D` and a `SamplerState` at one binding (H1b) become one
/// sampled image by R2S's conversion. A separate sampler at binding 1 (H3) is not ABI v1's: P0-2's draft
/// checker refused it as the interface's; in the product R2S's sampled-image conversion comes
/// first and fails on it, `spirv-opt` exiting 1 without a word, so it is `INVALID`, its log
/// saying so ([`a_tool_that_refuses_without_a_word_is_logged_as_such`]; J-7585).
#[test]
fn hlsl_samples_from_the_product_entry_to_the_parents_recheck() {
    assert_verdicts(&[
        (
            "H1 burn_unroll, sampler2D, no dx9 flag",
            p0_2!("burn_unroll.hlsl.spv"),
            PLANE,
            INVALID,
        ),
        (
            "H1 burn_unroll, dx9",
            p0_2!("burn_unroll.dx9.hlsl.spv"),
            PLANE,
            ACCEPTED,
        ),
        (
            "H1b combined image and sampler",
            p0_2!("burn_unroll_combined.hlsl.spv"),
            PLANE,
            ACCEPTED,
        ),
        (
            "H1b combined image and sampler, dx9",
            p0_2!("burn_unroll_combined.dx9.hlsl.spv"),
            PLANE,
            ACCEPTED,
        ),
        (
            "H2 plain_loop, dx9",
            p0_2!("plain_loop.dx9.hlsl.spv"),
            PLANE,
            LOOP,
        ),
        (
            "H2 dynamic_loop, dx9",
            p0_2!("dynamic_loop.dx9.hlsl.spv"),
            PLANE,
            LOOP,
        ),
        (
            "H2 plain_loop, sampler2D, no dx9 flag",
            p0_2!("plain_loop.hlsl.spv"),
            PLANE,
            INVALID,
        ),
        (
            "H2 dynamic_loop, sampler2D, no dx9 flag",
            p0_2!("dynamic_loop.hlsl.spv"),
            PLANE,
            INVALID,
        ),
        (
            "H3 a separate sampler at binding 1",
            p0_2!("separate_sampler.hlsl.spv"),
            PLANE,
            INVALID,
        ),
        (
            "H3 a separate sampler at binding 1, dx9",
            p0_2!("separate_sampler.dx9.hlsl.spv"),
            PLANE,
            INVALID,
        ),
    ]);
}

/// J-7585: a tool that refuses the words without a word of its own (H3: `spirv-opt`'s
/// sampled-image conversion exits 1 silently) leaves a log that says which tool and how it
/// ended, not an empty one (freeze table 1.5's meaning is unchanged: `INVALID`).
#[test]
fn a_tool_that_refuses_without_a_word_is_logged_as_such() {
    let answer = check(
        &p0_2!("separate_sampler.hlsl.spv"),
        "H3 a separate sampler at binding 1",
    );
    assert_eq!(answer.verdict, INVALID, "{}", answer.log);
    assert_eq!(answer.log, "spirv-opt exited 1 without a message");
}

/// m7-plan 7: the words the SDK's GLSL helper made (glslc -O0 with the ABI v1 headers the SDK
/// ships: the tier-4 fixture `shader-sample`'s three `DeclareShader`s, one of each kind) pass
/// the product child as their kind and R2S's words pass the parent's re-check.
#[test]
fn sdk_helper_shaders_pass_the_child_and_the_parents_recheck() {
    use koke_policy::contract::FromPolicy;
    use koke_policy::wire::Decoder;
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../proto/kokewm/policy/v1/testdata/tier4/shader-sample.frames"
    );
    let mut decoder = Decoder::default();
    decoder.push(&std::fs::read(path).expect("the fixture"));
    let mut table = Vec::new();
    while let Ok(Some(message)) = decoder.next_message::<FromPolicy>() {
        let FromPolicy::DeclareShader(shader) = message else {
            continue;
        };
        let Ok(kind) = shader.kind else {
            continue;
        };
        let what = format!("the SDK's {kind:?} shader");
        if table.iter().any(|(w, ..): &(String, _, _, _)| *w == what) {
            continue;
        }
        table.push((what, words(&shader.spirv), kind.wire_value(), ACCEPTED));
    }
    assert_eq!(
        table
            .iter()
            .map(|(_, _, kind, _)| *kind)
            .collect::<Vec<_>>(),
        [PLANE, MESH, UI_FILL],
        "one of each kind"
    );
    let table: Vec<(&str, Vec<u32>, u32, u32)> = table
        .iter()
        .map(|(what, words, kind, verdict)| (what.as_str(), words.clone(), *kind, *verdict))
        .collect();
    assert_verdicts(&table);
}
