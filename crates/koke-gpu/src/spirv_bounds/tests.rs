// SPDX-License-Identifier: GPL-3.0-or-later
//! The bounds of a user's fragment shader (m7-plan 4.7), on modules written by the tests'
//! assembler and on the committed test shaders.

use std::path::PathBuf;

use super::test_asm::{Fragment, deco, fragment, op, string};
use super::{
    Allowance, BoundsError, Capability, DeviceFeature, ExpandingWeight, Interface,
    MAX_INSTRUCTIONS, MAX_SAMPLES, MAX_WORDS, count, post, pre,
};

fn spv(name: &str) -> Vec<u32> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("shaders/spv")
        .join(name);
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let (words, _) = bytes.as_chunks::<4>();
    words.iter().map(|w| u32::from_le_bytes(*w)).collect()
}

const DISCARD: Allowance = Allowance { demote: true };
const NO_DISCARD: Allowance = Allowance { demote: false };

fn window(vertex: &[u32]) -> Interface<'_> {
    Interface {
        vertex,
        window_image: true,
    }
}

#[track_caller]
fn assert_form(result: Result<impl std::fmt::Debug, BoundsError>, what: &str) {
    assert!(
        matches!(result, Err(BoundsError::Form(_))),
        "{what}: {result:?}"
    );
}

/// A trivial fragment module with `edit` applied to its words before `main`.
fn trivial_with(edit: impl FnOnce(&mut Fragment)) -> Vec<u32> {
    let mut module = fragment(|_, _, _| Vec::new());
    edit(&mut module);
    module.finish_trivial()
}

#[test]
fn a_plain_fragment_module_passes_the_pre_checks() {
    pre(&trivial_with(|_| {}), NO_DISCARD).expect("a plain module");
    pre(&spv("solid.frag.spv"), NO_DISCARD).expect("a committed shader");
}

#[test]
fn sizes_magic_and_versions_past_the_bounds_are_form() {
    let plain = trivial_with(|_| {});
    assert_form(pre(&[], NO_DISCARD), "empty");
    assert_form(pre(&plain[..5], NO_DISCARD), "header only");
    let mut magic = plain.clone();
    magic[0] = 0;
    assert_form(pre(&magic, NO_DISCARD), "bad magic");
    let mut long = plain.clone();
    long.resize(MAX_WORDS + 1, 0x0001_0000);
    assert_form(pre(&long, NO_DISCARD), "past 960 KiB");
    for version in [0x0001_0700, 0x0002_0000, 0x0001_0601] {
        let mut words = trivial_with(|_| {});
        words[1] = version;
        assert_form(pre(&words, NO_DISCARD), &format!("version {version:#x}"));
    }
    let mut v13 = plain.clone();
    v13[1] = 0x0001_0300;
    pre(&v13, NO_DISCARD).expect("SPIR-V 1.3");
}

#[test]
fn capabilities_outside_the_table_are_form_and_demote_needs_the_allowance() {
    let demote = trivial_with(|m| {
        m.asm.inst(op::CAPABILITY, &[5379]);
    });
    assert_form(pre(&demote, NO_DISCARD), "demote without discard");
    pre(&demote, DISCARD).expect("demote with discard");
    for capability in [
        9,  /* Int64 */
        11, /* Geometry */
        39, /* Int16 */
    ] {
        let words = trivial_with(|m| m.asm.inst(op::CAPABILITY, &[capability]));
        assert_form(pre(&words, DISCARD), &format!("capability {capability}"));
    }
}

#[test]
fn the_capability_table_names_the_device_feature_each_needs() {
    for capability in Capability::ALL {
        let feature = capability.device_feature();
        match capability {
            Capability::DemoteToHelperInvocation => {
                assert_eq!(feature, Some(DeviceFeature::ShaderDemoteToHelperInvocation));
            }
            _ => assert_eq!(feature, None, "{capability:?}"),
        }
    }
}

#[test]
fn extensions_and_imports_follow_their_allowlists() {
    let extension = |name: &str| {
        let name = name.to_owned();
        trivial_with(move |m| m.asm.inst(op::EXTENSION, &string(&name)))
    };
    pre(&extension("SPV_KHR_non_semantic_info"), NO_DISCARD).expect("non-semantic info");
    assert_form(
        pre(
            &extension("SPV_EXT_demote_to_helper_invocation"),
            NO_DISCARD,
        ),
        "demote extension without discard",
    );
    pre(&extension("SPV_EXT_demote_to_helper_invocation"), DISCARD).expect("with discard");
    assert_form(
        pre(&extension("SPV_KHR_storage_buffer_storage_class"), DISCARD),
        "other",
    );

    let import = |name: &str| {
        let name = name.to_owned();
        trivial_with(move |m| {
            let id = m.asm.id();
            let mut operands = vec![id];
            operands.extend(string(&name));
            m.asm.inst(op::EXT_INST_IMPORT, &operands);
        })
    };
    pre(&import("NonSemantic.Shader.DebugInfo.100"), NO_DISCARD).expect("non-semantic");
    assert_form(pre(&import("OpenCL.std"), NO_DISCARD), "OpenCL.std");
}

#[test]
fn execution_modes_other_than_origin_upper_left_are_form() {
    let words = trivial_with(|m| {
        let main = m.main;
        m.asm
            .inst(op::EXECUTION_MODE, &[main, 9 /* EarlyFragmentTests */]);
    });
    assert_form(pre(&words, NO_DISCARD), "EarlyFragmentTests");
}

#[test]
fn spec_constants_and_spec_ids_are_form() {
    let constant = fragment(|asm, float, _| {
        asm.result(op::SPEC_CONSTANT, &[float], &[0]);
        Vec::new()
    })
    .finish_trivial();
    assert_form(pre(&constant, NO_DISCARD), "OpSpecConstant");
    let spec_id = fragment(|asm, float, _| {
        let c = asm.result(op::CONSTANT, &[float], &[0]);
        asm.inst(op::DECORATE, &[c, deco::SPEC_ID, 3]);
        Vec::new()
    })
    .finish_trivial();
    assert_form(pre(&spec_id, NO_DISCARD), "SpecId");
}

#[test]
fn entry_points_other_than_one_fragment_main_are_form() {
    let two = trivial_with(|m| {
        let mut entry = vec![4, m.main];
        entry.extend(string("main"));
        m.asm.inst(op::ENTRY_POINT, &entry);
    });
    assert_form(pre(&two, NO_DISCARD), "two entry points");
    let mut vertex = spv("quad.vert.spv");
    assert_form(pre(&vertex, NO_DISCARD), "a vertex stage");
    vertex.truncate(5);
    assert_form(pre(&vertex, NO_DISCARD), "none");
}

/// A trivial module whose `main` holds `body`, written between its first label and its
/// return (which `body` may take over by returning `false`).
fn with_body(body: impl FnOnce(&mut Fragment, u32) -> bool) -> Vec<u32> {
    let mut module = fragment(|_, _, _| Vec::new());
    let first = module.open_main();
    if body(&mut module, first) {
        module.asm.inst(op::RETURN, &[]);
    }
    module.asm.inst(op::FUNCTION_END, &[]);
    module.asm.finish()
}

#[test]
fn loops_back_edges_and_calls_are_loop() {
    let vertex = spv("quad.vert.spv");
    let loop_merge = with_body(|m, _| {
        let (header, merge) = (m.asm.id(), m.asm.id());
        m.asm.inst(op::BRANCH, &[header]);
        m.asm.inst(op::LABEL, &[header]);
        m.asm.inst(op::LOOP_MERGE, &[merge, header, 0]);
        m.asm.inst(op::BRANCH, &[merge]);
        m.asm.inst(op::LABEL, &[merge]);
        true
    });
    let back_edge = with_body(|m, first| {
        m.asm.inst(op::BRANCH, &[first]);
        false
    });
    let call = with_body(|m, _| {
        let (void, main) = (m.void, m.main);
        m.asm.result(op::FUNCTION_CALL, &[void], &[main]);
        true
    });
    for (what, words) in [
        ("OpLoopMerge", loop_merge),
        ("a branch back", back_edge),
        ("OpFunctionCall", call),
    ] {
        let result = post(&words, NO_DISCARD, &window(&vertex));
        assert!(
            matches!(result, Err(BoundsError::Loop(_))),
            "{what}: {result:?}"
        );
    }
}

#[test]
fn forward_branches_are_no_loop() {
    let vertex = spv("quad.vert.spv");
    let words = with_body(|m, _| {
        let next = m.asm.id();
        m.asm.inst(op::BRANCH, &[next]);
        m.asm.inst(op::LABEL, &[next]);
        true
    });
    post(&words, NO_DISCARD, &window(&vertex)).expect("a forward branch");
}

#[test]
fn instructions_are_counted_with_the_expanding_weights() {
    let plain = count(&trivial_with(|_| {})).expect("counted");
    let products = with_body(|m, _| {
        for _ in 0..3 {
            let id = m.asm.id();
            m.asm.inst(op::MATRIX_TIMES_MATRIX, &[1, id, 1, 1]);
        }
        true
    });
    let counted = count(&products).expect("counted");
    assert_eq!(
        counted.instructions,
        plain.instructions + 3 * ExpandingWeight::MatrixTimesMatrix.weight(),
        "three matrix products"
    );
    let samples = with_body(|m, _| {
        for _ in 0..5 {
            let id = m.asm.id();
            m.asm.inst(op::IMAGE_FETCH, &[1, id, 1, 1]);
        }
        true
    });
    assert_eq!(count(&samples).expect("counted").samples, 5);
}

/// The weights that keep G0's envelope an upper estimate (J-7205's measurements, J-7355).
#[test]
fn the_expanding_weights_are_upper_estimates_of_the_measured_cost() {
    let weights = [
        ExpandingWeight::MatrixInverse,
        ExpandingWeight::Determinant,
        ExpandingWeight::MatrixTimesMatrix,
        ExpandingWeight::OuterProduct,
        ExpandingWeight::MatrixTimesVector,
    ]
    .map(ExpandingWeight::weight);
    assert_eq!(weights, [16, 6, 12, 4, 4]);
}

#[test]
fn matrix_inverse_and_determinant_weigh_through_their_import() {
    let inverse = with_body(|m, _| {
        let glsl = 3; // fragment()'s GLSL.std.450 import
        for instruction in [34, 33] {
            let id = m.asm.id();
            m.asm.inst(op::EXT_INST, &[1, id, glsl, instruction, 1]);
        }
        true
    });
    let plain = count(&with_body(|_, _| true)).expect("counted");
    assert_eq!(
        count(&inverse).expect("counted").instructions,
        plain.instructions
            + ExpandingWeight::MatrixInverse.weight()
            + ExpandingWeight::Determinant.weight()
    );
}

#[test]
fn instructions_samples_and_the_id_bound_past_their_limits_are_limit() {
    let vertex = spv("quad.vert.spv");
    let many = with_body(|m, _| {
        for _ in 0..MAX_INSTRUCTIONS {
            let next = m.asm.id();
            m.asm.inst(op::BRANCH, &[next]);
            m.asm.inst(op::LABEL, &[next]);
        }
        true
    });
    let samples = with_body(|m, _| {
        for _ in 0..=MAX_SAMPLES {
            let id = m.asm.id();
            m.asm.inst(op::IMAGE_FETCH, &[1, id, 1, 1]);
        }
        true
    });
    let mut bound = with_body(|_, _| true);
    bound[3] = 65_537;
    for (what, words) in [
        ("instructions", many),
        ("samples", samples),
        ("id bound", bound),
    ] {
        let result = post(&words, NO_DISCARD, &window(&vertex));
        assert!(
            matches!(result, Err(BoundsError::Limit { .. })),
            "{what}: {result:?}"
        );
    }
}

#[test]
fn the_post_checks_refuse_non_semantic_imports_left_after_r2s() {
    let vertex = spv("quad.vert.spv");
    let words = trivial_with(|m| {
        let id = m.asm.id();
        let mut operands = vec![id];
        operands.extend(string("NonSemantic.Shader.DebugInfo.100"));
        m.asm.inst(op::EXT_INST_IMPORT, &operands);
    });
    assert_form(
        post(&words, NO_DISCARD, &window(&vertex)),
        "NonSemantic after R2S",
    );
}

#[test]
fn the_interface_follows_the_kind() {
    let vertex = spv("quad.vert.spv");
    let texture = spv("texture.frag.spv");
    let checked = post(&texture, NO_DISCARD, &window(&vertex)).expect("binding 0 on a window");
    assert_eq!(checked.samples_bindings, [true, false]);
    let ui = Interface {
        vertex: &vertex,
        window_image: false,
    };
    let result = post(&texture, NO_DISCARD, &ui);
    assert!(
        matches!(result, Err(BoundsError::Interface(_))),
        "binding 0 on a UI fill: {result:?}"
    );
}

#[test]
fn separate_images_and_samplers_left_after_r2s_are_interface() {
    let vertex = spv("quad.vert.spv");
    let separate = spv("contract/separate_sampler.frag.spv");
    let result = post(&separate, NO_DISCARD, &window(&vertex));
    assert!(
        matches!(result, Err(BoundsError::Interface(_))),
        "{result:?}"
    );
}

#[test]
fn demote_in_the_post_checks_reports_its_feature() {
    let vertex = spv("quad.vert.spv");
    let words = trivial_with(|m| m.asm.inst(op::CAPABILITY, &[5379]));
    let checked = post(&words, DISCARD, &window(&vertex)).expect("demote");
    assert_eq!(
        checked.features,
        vec![DeviceFeature::ShaderDemoteToHelperInvocation]
    );
}

/// A module whose `main` holds `nops` OpNops and `inverses` MatrixInverse instructions.
fn weighted(nops: u32, inverses: u32) -> Vec<u32> {
    with_body(|m, _| {
        for _ in 0..nops {
            m.asm.inst(0, &[]);
        }
        for _ in 0..inverses {
            let id = m.asm.id();
            m.asm.inst(op::EXT_INST, &[1, id, 3, 34, 1]);
        }
        true
    })
}

/// The limits hold at their values and refuse one past: 4,096 weighted instructions (one
/// of them a MatrixInverse) and 16 samples pass, 4,097 and 17 are LIMIT.
#[test]
fn the_instruction_and_sample_limits_hold_at_their_values() {
    let vertex = spv("quad.vert.spv");
    let base = count(&weighted(0, 0)).expect("counted").instructions;
    let inverse = ExpandingWeight::MatrixInverse.weight();
    // base + nops + 16 with one inverse.
    let at = MAX_INSTRUCTIONS - base - inverse;
    for (nops, inverses, within) in [
        (MAX_INSTRUCTIONS - base, 0, true),
        (MAX_INSTRUCTIONS - base + 1, 0, false),
        (at, 1, true),
        (at + 1, 1, false),
    ] {
        let words = weighted(nops, inverses);
        assert_eq!(
            count(&words).expect("counted").instructions,
            MAX_INSTRUCTIONS + u32::from(!within)
        );
        let result = post(&words, NO_DISCARD, &window(&vertex));
        assert_eq!(
            result.is_ok(),
            within,
            "{nops} nops and {inverses} inverses: {result:?}"
        );
        if !within {
            assert!(
                matches!(result, Err(BoundsError::Limit { .. })),
                "{result:?}"
            );
        }
    }
    for (n, within) in [(MAX_SAMPLES, true), (MAX_SAMPLES + 1, false)] {
        let words = with_body(|m, _| {
            for _ in 0..n {
                let id = m.asm.id();
                m.asm.inst(op::IMAGE_FETCH, &[1, id, 1, 1]);
            }
            true
        });
        let result = post(&words, NO_DISCARD, &window(&vertex));
        assert_eq!(result.is_ok(), within, "{n} samples: {result:?}");
    }
}

/// The flow check is linear in the module: a chain of forward branches as long as the id
/// bound allows (words a lying child could return) is refused in well under a second.
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test times the pure check, which has no clock to inject"
)]
fn a_long_chain_of_forward_branches_is_checked_in_linear_time() {
    let vertex = spv("quad.vert.spv");
    let words = with_body(|m, _| {
        for _ in 0..60_000 {
            let next = m.asm.id();
            m.asm.inst(op::BRANCH, &[next]);
            m.asm.inst(op::LABEL, &[next]);
        }
        true
    });
    let start = std::time::Instant::now();
    let result = post(&words, NO_DISCARD, &window(&vertex));
    let took = start.elapsed();
    assert!(
        matches!(result, Err(BoundsError::Limit { .. })),
        "{result:?}"
    );
    assert!(
        took < std::time::Duration::from_millis(500),
        "the post checks took {took:?}"
    );
    let mut past_bound = words;
    past_bound[3] = 100;
    assert_form(
        post(&past_bound, NO_DISCARD, &window(&vertex)),
        "a label past the bound",
    );
}

/// The count is bounded before it weighs anything (CX14-4): 20,000 GLSL.std.450 imports and
/// 20,000 MatrixInverse instructions on the last of them (words a lying child could return,
/// within 960 KiB) are LIMIT in well under the time a quadratic count would take.
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test times the pure check, which has no clock to inject"
)]
fn many_imports_and_inverses_are_limit_without_a_quadratic_count() {
    let vertex = spv("quad.vert.spv");
    let words = with_body(|m, _| {
        let name = string("GLSL.std.450");
        let mut last = 0;
        for _ in 0..20_000 {
            last = m.asm.id();
            let mut operands = vec![last];
            operands.extend(&name);
            m.asm.inst(op::EXT_INST_IMPORT, &operands);
        }
        for _ in 0..20_000 {
            let id = m.asm.id();
            m.asm.inst(op::EXT_INST, &[1, id, last, 34, 1]);
        }
        true
    });
    assert!(words.len() <= MAX_WORDS, "{} words", words.len());
    let start = std::time::Instant::now();
    let result = post(&words, NO_DISCARD, &window(&vertex));
    let took = start.elapsed();
    assert!(
        matches!(
            result,
            Err(BoundsError::Limit {
                what: "instructions",
                ..
            })
        ),
        "{result:?}"
    );
    assert!(
        took < std::time::Duration::from_millis(50),
        "the post checks took {took:?}"
    );
}

mod broken;
