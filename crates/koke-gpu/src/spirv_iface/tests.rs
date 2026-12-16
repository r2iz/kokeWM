// SPDX-License-Identifier: GPL-3.0-or-later
//! The contract checks against shaders compiled by `shaders/compile.sh`: the test shaders of
//! koke-gpu, which follow the contract, and `shaders/contract/`, which break one rule each or
//! sit at the edge of one.

use std::path::PathBuf;

use proptest::prelude::*;

use super::{
    Layout, Member, Scalar, ShaderInterface, ShaderStage, check, check_pair, push_blocks_match,
};
use crate::error::ShaderContractError;

fn spv(name: &str) -> Vec<u32> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("shaders/spv")
        .join(name);
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    ash::util::read_spv(&mut std::io::Cursor::new(bytes))
        .unwrap_or_else(|e| panic!("{name} is not whole words: {e}"))
}

fn contract(name: &str) -> Vec<u32> {
    spv(&format!("contract/{name}"))
}

/// Asserts that `result` breaks exactly the rule `reason`, so that a shader caught by
/// another rule cannot hide the removal of the one it tests.
#[track_caller]
fn assert_interface_violation(
    result: Result<ShaderInterface, ShaderContractError>,
    what: &str,
    reason: &str,
) {
    match result {
        Err(ShaderContractError::Interface(r)) => assert_eq!(r, reason, "{what}"),
        other => panic!("{what}: expected an interface violation, got {other:?}"),
    }
}

/// Asserts that the stage pair breaks exactly the rule `reason`.
#[track_caller]
fn assert_pair_violation(vertex: &[u32], fragment: &[u32], what: &str, reason: &str) {
    match check_pair(vertex, fragment) {
        Err(ShaderContractError::Interface(r)) => assert_eq!(r, reason, "{what}"),
        other => panic!("{what}: expected an interface violation, got {other:?}"),
    }
}

/// A SPIR-V instruction: its opcode and the words after the first.
type Instruction = (u16, Vec<u32>);

/// The instructions of a well-formed `module` after its header: each opcode and the words
/// after the first.
fn instructions(module: &[u32]) -> impl Iterator<Item = (u16, &[u32])> {
    let mut at = 5;
    std::iter::from_fn(move || {
        let first = *module.get(at)?;
        let count = (first >> 16) as usize;
        let operands = &module[at + 1..at + count];
        at += count;
        Some(((first & 0xffff) as u16, operands))
    })
}

/// `module` with each instruction replaced by the instructions `edit` returns for it, for
/// modules that glslc cannot write.
fn rewrite(module: &[u32], edit: impl Fn(u16, &[u32]) -> Vec<Instruction>) -> Vec<u32> {
    let mut words = module[..5].to_vec();
    for (opcode, operands) in instructions(module) {
        for (opcode, operands) in edit(opcode, operands) {
            let count = u32::try_from(operands.len() + 1).expect("a short instruction");
            words.push(count << 16 | u32::from(opcode));
            words.extend(operands);
        }
    }
    words
}

const OP_TYPE_STRUCT: u16 = 30;
const OP_DECORATE: u16 = 71;
const OP_MEMBER_DECORATE: u16 = 72;
const BLOCK: u32 = 2;
const ROW_MAJOR: u32 = 4;
const COL_MAJOR: u32 = 5;
const ARRAY_STRIDE: u32 = 6;
const MATRIX_STRIDE: u32 = 7;
const COMPONENT: u32 = 31;
const INDEX: u32 = 32;

const ONE_OUTPUT: &str = "the fragment stage must have exactly one output";
const BINDING: u32 = 33;

const PUSH_OVER_256: &str = "the push constant block exceeds 256 bytes";
const PUSH_BLOCKS_DIFFER: &str = "the stages' push constant blocks differ";
const NO_OUTPUT: &str = "a fragment input has no vertex output at its location and component";
const PLACED_MEMBER: &str = "an interface block member with its own location or component";
const COMBINED_ONLY: &str = "the only descriptor is a combined image sampler (no storage images, separate images or samplers)";

#[test]
fn accepts_the_test_shaders_and_reports_their_interface() {
    let cases = [
        ("quad.vert.spv", ShaderStage::Vertex, 48, [false, false]),
        (
            "fullscreen.vert.spv",
            ShaderStage::Vertex,
            0,
            [false, false],
        ),
        ("grid.vert.spv", ShaderStage::Vertex, 64, [false, false]),
        ("solid.frag.spv", ShaderStage::Fragment, 48, [false, false]),
        ("texture.frag.spv", ShaderStage::Fragment, 48, [true, false]),
        ("encode.frag.spv", ShaderStage::Fragment, 48, [true, false]),
        ("heavy.frag.spv", ShaderStage::Fragment, 4, [false, false]),
    ];
    for (name, stage, push_bytes, samples) in cases {
        assert_eq!(
            check(&spv(name), stage).unwrap_or_else(|e| panic!("{name}: {e}")),
            ShaderInterface {
                push_bytes,
                samples
            },
            "{name}"
        );
    }
}

#[test]
fn accepts_matching_stage_pairs() {
    for (vertex, fragment) in [
        ("quad.vert.spv", "solid.frag.spv"),
        ("quad.vert.spv", "texture.frag.spv"),
        ("fullscreen.vert.spv", "encode.frag.spv"),
        ("fullscreen.vert.spv", "heavy.frag.spv"),
        ("grid.vert.spv", "solid.frag.spv"),
    ] {
        check_pair(&spv(vertex), &spv(fragment))
            .unwrap_or_else(|e| panic!("{vertex} + {fragment}: {e}"));
    }
}

/// M4 (ADR-014 addendum M4, 2): the push range is 256 bytes; blocks that M3 refused for
/// passing 128 bytes are accepted with their size.
#[test]
fn accepts_push_blocks_up_to_256_bytes() {
    for (name, bytes) in [
        ("push128.frag.spv", 128),
        ("push144.frag.spv", 144),
        // A row-major mat2x4 at 112 that ends at 144 bytes: its last row has no stride padding.
        ("push_row_major144.frag.spv", 144),
        ("push256.frag.spv", 256),
    ] {
        let interface =
            check(&contract(name), ShaderStage::Fragment).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(interface.push_bytes, bytes, "{name}");
    }
}

#[test]
fn rejects_a_push_block_over_256_bytes() {
    assert_interface_violation(
        check(&contract("push260.frag.spv"), ShaderStage::Fragment),
        "16 vec4 and a float: 260 bytes",
        PUSH_OVER_256,
    );
}

/// M4 (ADR-014 addendum M4, 5): set 0 has a combined image sampler at binding 0 and one at
/// binding 1; a stage samples either, both or none.
#[test]
fn accepts_samplers_at_binding_0_and_1() {
    for (name, samples) in [
        ("texture.frag.spv", [true, false]),
        ("contract/binding1.frag.spv", [false, true]),
        ("contract/binding01.frag.spv", [true, true]),
    ] {
        let interface =
            check(&spv(name), ShaderStage::Fragment).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(interface.samples, samples, "{name}");
    }
    check_pair(&spv("quad.vert.spv"), &contract("binding01.frag.spv"))
        .expect("quad.vert's texture coordinates reach both samplers");
}

#[test]
fn rejects_two_samplers_at_one_binding() {
    let both = contract("binding01.frag.spv");
    let one_binding = rewrite(&both, |opcode, operands| match (opcode, operands) {
        (OP_DECORATE, [target, BINDING, 1]) => vec![(opcode, vec![*target, BINDING, 0])],
        _ => vec![(opcode, operands.to_vec())],
    });
    assert_ne!(one_binding, both);
    assert_interface_violation(
        check(&one_binding, ShaderStage::Fragment),
        "two samplers at binding 0",
        "more than one image sampler at one binding",
    );
}

#[test]
fn rejects_descriptor_outside_set0_binding0_and_1() {
    for name in ["binding2.frag.spv", "set1.frag.spv"] {
        assert_interface_violation(
            check(&contract(name), ShaderStage::Fragment),
            name,
            "the image sampler must be set 0, binding 0 or 1",
        );
    }
}

#[test]
fn rejects_storage_buffer() {
    let other_class = "a resource storage class other than the layout's";
    for (name, reason) in [
        ("storage_buffer.frag.spv", other_class),
        ("uniform_buffer.frag.spv", other_class),
        ("storage_image.frag.spv", COMBINED_ONLY),
        ("separate_sampler.frag.spv", COMBINED_ONLY),
    ] {
        assert_interface_violation(check(&contract(name), ShaderStage::Fragment), name, reason);
    }
}

#[test]
fn row_major_matrix_push_bytes_cover_every_row() {
    let row_major = contract("push_row_major32.frag.spv");
    let interface = check(&row_major, ShaderStage::Fragment).expect("32 bytes fit");
    assert_eq!(interface.push_bytes, 32, "4 rows 8 bytes apart");
    // The same matrix column-major: 2 columns 16 bytes apart.
    let column_major = rewrite(&row_major, |opcode, operands| match (opcode, operands) {
        (OP_MEMBER_DECORATE, [s, m, ROW_MAJOR]) => vec![(opcode, vec![*s, *m, COL_MAJOR])],
        (OP_MEMBER_DECORATE, [s, m, MATRIX_STRIDE, 8]) => {
            vec![(opcode, vec![*s, *m, MATRIX_STRIDE, 16])]
        }
        _ => vec![(opcode, operands.to_vec())],
    });
    assert_ne!(column_major, row_major);
    let interface = check(&column_major, ShaderStage::Fragment).expect("32 bytes fit");
    assert_eq!(interface.push_bytes, 32, "2 columns 16 bytes apart");
}

#[test]
fn row_major_matrix_arrays_keep_the_member_layout() {
    let array = contract("push_row_major_array.frag.spv");
    let interface = check(&array, ShaderStage::Fragment).expect("64 bytes fit");
    assert_eq!(interface.push_bytes, 64, "ArrayStride 32");
    // Without ArrayStride (which spirv-val requires) the elements are measured, with the
    // member's RowMajor and MatrixStride.
    let unstrided = rewrite(&array, |opcode, operands| match (opcode, operands) {
        (OP_DECORATE, [_, ARRAY_STRIDE, _]) => Vec::new(),
        _ => vec![(opcode, operands.to_vec())],
    });
    assert_ne!(unstrided, array);
    let interface = check(&unstrided, ShaderStage::Fragment).expect("64 bytes fit");
    assert_eq!(interface.push_bytes, 64, "2 row-major mat2x4");
}

#[test]
fn rejects_missing_main() {
    assert_interface_violation(
        check(&contract("entry_not_main.frag.spv"), ShaderStage::Fragment),
        "entry point named entry",
        "the entry point must be named main",
    );
}

#[test]
fn rejects_a_stage_that_differs_from_the_execution_model() {
    assert_interface_violation(
        check(&spv("solid.frag.spv"), ShaderStage::Vertex),
        "a fragment shader as the vertex stage",
        "the execution model differs from the stage",
    );
    assert_interface_violation(
        check(&spv("quad.vert.spv"), ShaderStage::Fragment),
        "a vertex shader as the fragment stage",
        "the execution model differs from the stage",
    );
}

#[test]
fn rejects_sampler_array() {
    assert_interface_violation(
        check(&contract("sampler_array.frag.spv"), ShaderStage::Fragment),
        "sampler2D[2]",
        "arrays of image samplers are not allowed",
    );
}

#[test]
fn rejects_3d_or_int_sampler() {
    for (name, reason) in [
        (
            "sampler3d.frag.spv",
            "the image sampler must be a single-sample, non-arrayed 2D image",
        ),
        ("isampler.frag.spv", "the image sampler must sample floats"),
    ] {
        assert_interface_violation(check(&contract(name), ShaderStage::Fragment), name, reason);
    }
}

#[test]
fn rejects_vertex_input_attribute() {
    assert_interface_violation(
        check(&contract("vertex_input.vert.spv"), ShaderStage::Vertex),
        "a vertex attribute",
        "vertex inputs other than built-ins",
    );
}

#[test]
fn rejects_secondary_blend_output() {
    let index1 = contract("output_index1.frag.spv");
    assert_interface_violation(
        check(&index1, ShaderStage::Fragment),
        "Index 1",
        "the fragment output must be the first blend input (Index 0)",
    );
    let index0 = rewrite(&index1, |opcode, operands| match (opcode, operands) {
        (OP_DECORATE, [target, INDEX, 1]) => vec![(opcode, vec![*target, INDEX, 0])],
        _ => vec![(opcode, operands.to_vec())],
    });
    assert_ne!(index0, index1);
    check(&index0, ShaderStage::Fragment).expect("Index 0 is the first blend input");
}

#[test]
fn rejects_extra_fragment_output() {
    for (name, reason) in [
        ("two_outputs.frag.spv", ONE_OUTPUT),
        (
            "output_location1.frag.spv",
            "the fragment output must be at location 0",
        ),
        (
            "output_ivec4.frag.spv",
            "the fragment output must be a float vec4",
        ),
        // gl_FragDepth is a second output next to the color.
        ("frag_depth.frag.spv", ONE_OUTPUT),
    ] {
        assert_interface_violation(check(&contract(name), ShaderStage::Fragment), name, reason);
    }
}

#[test]
fn rejects_unlisted_capability() {
    assert_interface_violation(
        check(&contract("clip_distance.vert.spv"), ShaderStage::Vertex),
        "ClipDistance",
        "a capability outside the allowed list",
    );
}

#[test]
fn rejects_stage_interface_mismatch() {
    let quad = spv("quad.vert.spv");
    for (name, reason) in [
        (
            "input_vec4.frag.spv",
            "a fragment input differs in type from the vertex output at its location and component",
        ),
        ("input_location1.frag.spv", NO_OUTPUT),
    ] {
        assert_pair_violation(&quad, &contract(name), name, reason);
    }
}

#[test]
fn rejects_a_fragment_input_at_another_component() {
    assert_pair_violation(
        &spv("quad.vert.spv"),
        &contract("input_component2.frag.spv"),
        "components 2-3 of location 0",
        NO_OUTPUT,
    );
}

#[test]
fn accepts_a_fragment_input_at_its_vertex_output_component() {
    check_pair(
        &contract("output_component2.vert.spv"),
        &contract("input_component2.frag.spv"),
    )
    .expect("both stages use components 2-3 of location 0");
}

#[test]
fn accepts_an_explicit_component_0() {
    check_pair(
        &spv("quad.vert.spv"),
        &contract("input_component0.frag.spv"),
    )
    .expect("component 0 is the default");
}

#[test]
fn rejects_an_interface_block_member_with_its_own_location() {
    let block_out = contract("block_out.vert.spv");
    let block_in = contract("block_in.frag.spv");
    check_pair(&block_out, &block_in).expect("the same block at the same location");
    // spirv-val accepts a member Component next to the block's Location; glslc cannot write it.
    let component2 = rewrite(&block_in, |opcode, operands| match (opcode, operands) {
        (OP_DECORATE, [block, BLOCK]) => vec![
            (opcode, operands.to_vec()),
            (OP_MEMBER_DECORATE, vec![*block, 0, COMPONENT, 2]),
        ],
        _ => vec![(opcode, operands.to_vec())],
    });
    assert_pair_violation(
        &block_out,
        &component2,
        "a member at component 2",
        PLACED_MEMBER,
    );
    // glslc puts a Location on every member of a block that places one, and none on the block.
    assert_pair_violation(
        &block_out,
        &contract("block_member_location1.frag.spv"),
        "a member at location 1",
        PLACED_MEMBER,
    );
}

#[test]
fn rejects_a_member_component_nested_in_an_arrayed_block() {
    let arrayed = contract("block_array_in.frag.spv");
    check(&arrayed, ShaderStage::Fragment).expect("an arrayed block with a struct member");
    let block = instructions(&arrayed)
        .find_map(|i| match i {
            (OP_DECORATE, [block, BLOCK]) => Some(*block),
            _ => None,
        })
        .expect("a Block");
    let nested = instructions(&arrayed)
        .find_map(|i| match i {
            (OP_TYPE_STRUCT, [id, member]) if *id == block => Some(*member),
            _ => None,
        })
        .expect("the Block's struct member");
    // spirv-val accepts a Component on a member of the nested struct; glslc cannot write it.
    let component2 = rewrite(&arrayed, |opcode, operands| match (opcode, operands) {
        (OP_DECORATE, [_, BLOCK]) => vec![
            (opcode, operands.to_vec()),
            (OP_MEMBER_DECORATE, vec![nested, 0, COMPONENT, 2]),
        ],
        _ => vec![(opcode, operands.to_vec())],
    });
    assert_interface_violation(
        check(&component2, ShaderStage::Fragment),
        "a nested member at component 2",
        PLACED_MEMBER,
    );
}

/// M4 (ADR-014 addendum M4, 3): both stages read one push range, so their blocks must agree
/// where both declare members; one stage may declare only the first members, or no block.
#[test]
fn accepts_push_blocks_that_agree() {
    for (vertex, fragment) in [
        ("quad.vert.spv", "solid.frag.spv"),
        ("contract/push_prefix.vert.spv", "solid.frag.spv"),
        ("contract/push_prefix.vert.spv", "texture.frag.spv"),
        ("grid.vert.spv", "solid.frag.spv"),
        ("fullscreen.vert.spv", "heavy.frag.spv"),
        ("contract/push_mat.vert.spv", "contract/push_mat.frag.spv"),
    ] {
        check_pair(&spv(vertex), &spv(fragment))
            .unwrap_or_else(|e| panic!("{vertex} + {fragment}: {e}"));
    }
}

#[test]
fn rejects_push_blocks_that_differ() {
    for (vertex, fragment, what) in [
        ("quad.vert.spv", "push_ivec4.frag.spv", "vec4 and ivec4"),
        (
            "contract/push_mat.vert.spv",
            "push_mat_row_major.frag.spv",
            "column-major and row-major",
        ),
        (
            "contract/push_array.vert.spv",
            "push_array_std140.frag.spv",
            "array strides 4 and 16",
        ),
        (
            "contract/push_nested.vert.spv",
            "push_nested_std140.frag.spv",
            "a nested member at offsets 4 and 16",
        ),
    ] {
        assert_pair_violation(&spv(vertex), &contract(fragment), what, PUSH_BLOCKS_DIFFER);
    }
    assert_pair_violation(
        &contract("push_offset16.vert.spv"),
        &spv("solid.frag.spv"),
        "the first member at offsets 16 and 0",
        PUSH_BLOCKS_DIFFER,
    );
}

#[test]
fn rejects_push_blocks_whose_matrix_strides_differ() {
    let fragment = contract("push_mat.frag.spv");
    let wide = rewrite(&fragment, |opcode, operands| match (opcode, operands) {
        (OP_MEMBER_DECORATE, [s, m, MATRIX_STRIDE, 16]) => {
            vec![(opcode, vec![*s, *m, MATRIX_STRIDE, 32])]
        }
        _ => vec![(opcode, operands.to_vec())],
    });
    assert_ne!(wide, fragment);
    assert_pair_violation(
        &contract("push_mat.vert.spv"),
        &wide,
        "matrix strides 16 and 32",
        PUSH_BLOCKS_DIFFER,
    );
}

/// The normalized comparison: names never count, one block may be a prefix of the other's
/// top-level members, and a nested struct must agree whole.
#[test]
fn push_block_comparison_table() {
    let float = Layout::Scalar(Scalar::Float { width: 32 });
    let vec4 = Layout::Vector(Scalar::Float { width: 32 }, 4);
    let int4 = |signed| Layout::Vector(Scalar::Int { width: 32, signed }, 4);
    let member = |offset, layout: &Layout| Member {
        offset,
        layout: layout.clone(),
    };
    let quad = [member(0, &vec4), member(16, &vec4), member(32, &vec4)];
    let nested = |inner_offset| {
        Layout::Struct(vec![
            member(0, &float),
            member(inner_offset, &Layout::Struct(vec![member(0, &float)])),
        ])
    };
    let array = |stride| Layout::Array {
        element: Box::new(float.clone()),
        length: 4,
        stride: Some(stride),
    };
    let ivec4 = [member(0, &int4(true))];
    let uvec4 = [member(0, &int4(false))];
    let strided4 = [member(0, &array(4))];
    let strided16 = [member(0, &array(16))];
    let nested4 = [member(0, &nested(4))];
    let nested16 = [member(0, &nested(16))];
    let nested_prefix = [member(0, &Layout::Struct(vec![member(0, &float)]))];
    type Case<'a> = (&'a str, Option<&'a [Member]>, Option<&'a [Member]>, bool);
    let cases: [Case<'_>; 11] = [
        ("the same block", Some(&quad), Some(&quad), true),
        ("no block in one stage", None, Some(&quad), true),
        ("no block in either stage", None, None, true),
        ("the first two members", Some(&quad[..2]), Some(&quad), true),
        ("the first member", Some(&quad), Some(&quad[..1]), true),
        ("vec4 and ivec4", Some(&quad), Some(&ivec4), false),
        ("signed and unsigned", Some(&ivec4), Some(&uvec4), false),
        (
            "a member at another offset",
            Some(&quad[1..2]),
            Some(&quad),
            false,
        ),
        ("array strides", Some(&strided4), Some(&strided16), false),
        ("nested offsets", Some(&nested4), Some(&nested16), false),
        (
            "a nested prefix",
            Some(&nested_prefix),
            Some(&nested4),
            false,
        ),
    ];
    for (what, a, b, agree) in cases {
        assert_eq!(push_blocks_match(a, b), agree, "{what}");
        assert_eq!(push_blocks_match(b, a), agree, "{what}, swapped");
    }
}

#[test]
fn rejects_malformed_modules() {
    let solid = spv("solid.frag.spv");
    let mut bad_magic = solid.clone();
    bad_magic[0] = 0x0302_2307;
    let mut zero_count = solid.clone();
    zero_count[5] = 0x0000_0011;
    let mut overlong = solid.clone();
    let last = overlong.len() - 1;
    overlong[last] = 0xffff_0038;
    for (what, words) in [
        ("empty", Vec::new()),
        ("header only", solid[..5].to_vec()),
        ("bad magic", bad_magic),
        ("zero word count", zero_count),
        ("instruction past the end", overlong),
    ] {
        match check(&words, ShaderStage::Fragment) {
            Err(ShaderContractError::Malformed(_)) => {}
            other => panic!("{what}: expected Malformed, got {other:?}"),
        }
    }
}

fn base_modules() -> Vec<Vec<u32>> {
    [
        "quad.vert.spv",
        "fullscreen.vert.spv",
        "solid.frag.spv",
        "texture.frag.spv",
        "encode.frag.spv",
        "heavy.frag.spv",
    ]
    .into_iter()
    .map(spv)
    .chain(
        [
            "push128.frag.spv",
            "sampler_array.frag.spv",
            "push_row_major144.frag.spv",
            "block_in.frag.spv",
            "push_nested_std140.frag.spv",
            "binding01.frag.spv",
        ]
        .map(contract),
    )
    .collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    #[test]
    fn mutated_words_never_panic(
        base in 0usize..12,
        mutations in prop::collection::vec((any::<prop::sample::Index>(), any::<u32>(), 0u8..3), 1..6),
    ) {
        let modules = base_modules();
        let mut words = modules[base].clone();
        for (index, value, kind) in mutations {
            let i = index.index(words.len());
            words[i] = match kind {
                0 => value,
                1 => words[i] ^ (1 << (value % 32)),
                _ => value % 64,
            };
        }
        for stage in [ShaderStage::Vertex, ShaderStage::Fragment] {
            let _ = check(&words, stage);
        }
        let _ = check_pair(&words, &modules[base]);
        let _ = check_pair(&modules[base], &words);
    }
}
