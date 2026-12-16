// SPDX-License-Identifier: GPL-3.0-or-later
//! Broken input (m7-plan 4.7's "壊れた入力"): arbitrary word streams, and committed modules
//! with words changed, cut or added, never make the bounds' checks panic, and the weighted
//! count stays within what the words can hold.

use proptest::prelude::*;

use super::super::{Allowance, Interface, MAX_INSTRUCTIONS, count, post, pre};
use super::{spv, window};

const MAGIC: u32 = 0x0723_0203;
/// The heaviest instruction's weight (`ExpandingWeight::MatrixInverse`).
const HEAVIEST: u64 = 16;

/// The committed modules the mutations start from (`encode.frag` has a selection, whose
/// branch the flow check reads).
fn bases() -> Vec<Vec<u32>> {
    [
        "solid.frag.spv",
        "texture.frag.spv",
        "heavy.frag.spv",
        "encode.frag.spv",
        "quad.vert.spv",
        "contract/separate_sampler.frag.spv",
    ]
    .map(spv)
    .into()
}

/// Runs every check on `words` as a fragment (with and without `discard`) against the quad's
/// vertex stage, and holds the count to its bound.
fn check_all(words: &[u32], vertex: &[u32]) {
    for allowance in [Allowance { demote: true }, Allowance { demote: false }] {
        let _ = pre(words, allowance);
        let _ = post(words, allowance, &window(vertex));
        let _ = post(
            words,
            allowance,
            &Interface {
                vertex,
                window_image: false,
            },
        );
    }
    if let Ok(counts) = count(words) {
        let instructions = words.len().saturating_sub(5) as u64;
        let weighed = instructions.min(u64::from(MAX_INSTRUCTIONS)) * HEAVIEST;
        assert!(
            u64::from(counts.instructions) <= weighed.max(instructions),
            "{} weighed instructions of {} words",
            counts.instructions,
            words.len()
        );
        assert!(
            u64::from(counts.samples) <= instructions.min(u64::from(MAX_INSTRUCTIONS)),
            "{} samples of {} words",
            counts.samples,
            words.len()
        );
    }
}

/// The first word and the word count of the instruction that holds word `i`, if the words
/// parse as instructions that far.
fn instruction_at(words: &[u32], i: usize) -> Option<(usize, usize)> {
    let mut at = 5;
    while at < words.len() {
        let count = (words[at] >> 16) as usize;
        if count == 0 || at + count > words.len() {
            return None;
        }
        if i < at + count {
            return Some((at, count));
        }
        at += count;
    }
    None
}

/// Every committed module with each one of its instructions taken out, one operand shorter or
/// one operand longer (its word count kept right), never makes the checks panic: each check
/// sees each instruction too short or too long once, which random changes reach only by luck.
#[test]
fn each_instruction_taken_out_shortened_or_lengthened_never_panics() {
    let vertex = spv("quad.vert.spv");
    for base in bases() {
        let mut starts = Vec::new();
        let mut at = 5;
        while let Some((start, count)) = instruction_at(&base, at) {
            starts.push((start, count));
            at = start + count;
        }
        for (start, count) in starts {
            let mut out = base.clone();
            out.drain(start..start + count);
            check_all(&out, &vertex);
            if count > 1 {
                let mut short = base.clone();
                short.remove(start + count - 1);
                short[start] -= 1 << 16;
                check_all(&short, &vertex);
            }
            let mut long = base.clone();
            long.insert(start + count, 0);
            long[start] += 1 << 16;
            check_all(&long, &vertex);
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1000))]

    /// A SPIR-V header and then any words.
    #[test]
    fn arbitrary_words_after_a_header_never_panic(
        version in prop_oneof![Just(0x0001_0000u32), Just(0x0001_0600), any::<u32>()],
        bound in prop_oneof![1u32..4096, any::<u32>()],
        body in prop::collection::vec(any::<u32>(), 0..512),
    ) {
        let vertex = spv("quad.vert.spv");
        let mut words = vec![MAGIC, version, 0, bound, 0];
        words.extend(body);
        check_all(&words, &vertex);
    }

    /// Words with their opcodes and counts drawn from small ranges, so that instructions parse
    /// and the checks walk past the header.
    #[test]
    fn instruction_shaped_words_never_panic(
        body in prop::collection::vec((0u32..400, 1u32..6, prop::collection::vec(any::<u32>(), 5)), 0..256),
    ) {
        let vertex = spv("quad.vert.spv");
        let mut words = vec![MAGIC, 0x0001_0600, 0, 64, 0];
        for (opcode, len, operands) in body {
            words.push(len << 16 | opcode);
            words.extend(operands.iter().take(len as usize - 1));
        }
        check_all(&words, &vertex);
    }

    /// A committed module with words replaced, flipped, cut off or added, or an instruction
    /// given one operand fewer or more with its word count kept right (so that the module still
    /// parses and the later checks see an instruction too short or too long).
    #[test]
    fn mutated_modules_never_panic(
        base in 0usize..6,
        mutations in prop::collection::vec((any::<prop::sample::Index>(), any::<u32>(), 0u8..6), 1..8),
        cut in prop::option::of(any::<prop::sample::Index>()),
    ) {
        let vertex = spv("quad.vert.spv");
        let mut words = bases()[base].clone();
        for (index, value, kind) in mutations {
            let i = index.index(words.len());
            match kind {
                0 => words[i] = value,
                1 => words[i] ^= 1 << (value % 32),
                2 => words[i] = (value % 8) << 16 | (words[i] & 0xffff),
                3 => words.insert(i, value),
                kind => {
                    let Some((at, count)) = instruction_at(&words, i) else {
                        continue;
                    };
                    if kind == 4 && count > 1 {
                        words.remove(at + count - 1);
                        words[at] -= 1 << 16;
                    } else if kind == 5 && count < 0xffff {
                        words.insert(at + count, value);
                        words[at] += 1 << 16;
                    }
                }
            }
        }
        if let Some(cut) = cut {
            words.truncate(cut.index(words.len() + 1));
        }
        check_all(&words, &vertex);
    }
}
