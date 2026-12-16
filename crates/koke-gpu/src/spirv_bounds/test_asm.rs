// SPDX-License-Identifier: GPL-3.0-or-later
//! A small SPIR-V writer for the tests of `spirv_bounds` and `spirv_iface`: modules that
//! glslc cannot write (hostile types, unstructured branches, forged headers).

/// Opcodes the tests write.
pub(crate) mod op {
    pub(crate) const EXT_INST_IMPORT: u16 = 11;
    pub(crate) const EXT_INST: u16 = 12;
    pub(crate) const MEMORY_MODEL: u16 = 14;
    pub(crate) const ENTRY_POINT: u16 = 15;
    pub(crate) const EXECUTION_MODE: u16 = 16;
    pub(crate) const CAPABILITY: u16 = 17;
    pub(crate) const EXTENSION: u16 = 10;
    pub(crate) const TYPE_VOID: u16 = 19;
    pub(crate) const TYPE_FLOAT: u16 = 22;
    pub(crate) const TYPE_VECTOR: u16 = 23;
    pub(crate) const TYPE_STRUCT: u16 = 30;
    pub(crate) const TYPE_POINTER: u16 = 32;
    pub(crate) const TYPE_FUNCTION: u16 = 33;
    pub(crate) const CONSTANT: u16 = 43;
    pub(crate) const SPEC_CONSTANT: u16 = 50;
    pub(crate) const FUNCTION: u16 = 54;
    pub(crate) const FUNCTION_END: u16 = 56;
    pub(crate) const FUNCTION_CALL: u16 = 57;
    pub(crate) const VARIABLE: u16 = 59;
    pub(crate) const DECORATE: u16 = 71;
    pub(crate) const MEMBER_DECORATE: u16 = 72;
    pub(crate) const MATRIX_TIMES_MATRIX: u16 = 146;
    pub(crate) const LOOP_MERGE: u16 = 246;
    pub(crate) const LABEL: u16 = 248;
    pub(crate) const BRANCH: u16 = 249;
    pub(crate) const RETURN: u16 = 253;
    pub(crate) const IMAGE_FETCH: u16 = 95;
}

/// Decorations the tests write.
pub(crate) mod deco {
    pub(crate) const SPEC_ID: u32 = 1;
    pub(crate) const BLOCK: u32 = 2;
    pub(crate) const LOCATION: u32 = 30;
    pub(crate) const OFFSET: u32 = 35;
}

/// A module under construction: a header, then instructions, ids handed out from 1.
pub(crate) struct Asm {
    words: Vec<u32>,
    next: u32,
}

impl Asm {
    /// An empty SPIR-V 1.6 module.
    pub(crate) fn new() -> Self {
        Self {
            words: Vec::new(),
            next: 1,
        }
    }

    /// A new id.
    pub(crate) fn id(&mut self) -> u32 {
        let id = self.next;
        self.next += 1;
        id
    }

    /// Appends one instruction.
    pub(crate) fn inst(&mut self, opcode: u16, operands: &[u32]) {
        let count = u32::try_from(operands.len() + 1).expect("a short instruction");
        self.words.push(count << 16 | u32::from(opcode));
        self.words.extend_from_slice(operands);
    }

    /// Appends an instruction whose result is a new id after `before` operands
    /// (`before` is 0 for type-like instructions, 1 when a result type comes first).
    pub(crate) fn result(&mut self, opcode: u16, before: &[u32], after: &[u32]) -> u32 {
        let id = self.id();
        let mut operands = before.to_vec();
        operands.push(id);
        operands.extend_from_slice(after);
        self.inst(opcode, &operands);
        id
    }

    /// The module's words.
    pub(crate) fn finish(&self) -> Vec<u32> {
        let mut words = vec![0x0723_0203, 0x0001_0600, 0, self.next, 0];
        words.extend_from_slice(&self.words);
        words
    }
}

/// The words of a nul-terminated literal string.
pub(crate) fn string(text: &str) -> Vec<u32> {
    let mut bytes = text.as_bytes().to_vec();
    bytes.push(0);
    while !bytes.len().is_multiple_of(4) {
        bytes.push(0);
    }
    bytes
        .chunks(4)
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

/// What the start of a fragment module declared: the ids the rest of a test needs.
pub(crate) struct Fragment {
    pub(crate) asm: Asm,
    pub(crate) void: u32,
    pub(crate) void_fn: u32,
    pub(crate) main: u32,
}

/// A fragment module up to its types: `Shader`, GLSL.std.450, `main` with `OriginUpperLeft`
/// and a vec4 output at location 0, plus `extra` interface variables the caller declares
/// through `declare` (which gets the module and the float and vec4 types, and returns the
/// variables' ids).
pub(crate) fn fragment(declare: impl FnOnce(&mut Asm, u32, u32) -> Vec<u32>) -> Fragment {
    let mut asm = Asm::new();
    let main = asm.id();
    let output = asm.id();
    asm.inst(op::CAPABILITY, &[1]);
    let glsl = asm.id();
    let mut import = vec![glsl];
    import.extend(string("GLSL.std.450"));
    asm.inst(op::EXT_INST_IMPORT, &import);
    asm.inst(op::MEMORY_MODEL, &[0, 1]);
    // The entry point, its mode and the output's decoration come first; the types and the
    // extra variables are declared after them, so the entry point's list is patched.
    let entry_at = asm.words.len();
    let mut entry = vec![4, main];
    entry.extend(string("main"));
    entry.push(output);
    asm.inst(op::ENTRY_POINT, &entry);
    asm.inst(op::EXECUTION_MODE, &[main, 7]);
    asm.inst(op::DECORATE, &[output, deco::LOCATION, 0]);
    let decorations_at = asm.words.len();
    let void = asm.result(op::TYPE_VOID, &[], &[]);
    let void_fn = asm.result(op::TYPE_FUNCTION, &[], &[void]);
    let float = asm.result(op::TYPE_FLOAT, &[], &[32]);
    let vec4 = asm.result(op::TYPE_VECTOR, &[], &[float, 4]);
    let out_ptr = asm.result(op::TYPE_POINTER, &[], &[3, vec4]);
    asm.inst(op::VARIABLE, &[out_ptr, output, 3]);
    let tail_start = asm.words.len();
    let extra = declare(&mut asm, float, vec4);
    // Move decorations the caller wrote among its types up to the annotation section.
    let tail = asm.words.split_off(tail_start);
    let (mut annotations, mut rest) = (Vec::new(), Vec::new());
    let mut at = 0;
    while at < tail.len() {
        let count = (tail[at] >> 16) as usize;
        let opcode = (tail[at] & 0xffff) as u16;
        let target = if matches!(opcode, op::DECORATE | op::MEMBER_DECORATE) {
            &mut annotations
        } else {
            &mut rest
        };
        target.extend_from_slice(&tail[at..at + count]);
        at += count;
    }
    asm.words.extend(rest);
    asm.words
        .splice(decorations_at..decorations_at, annotations);
    if !extra.is_empty() {
        let count = (asm.words[entry_at] >> 16) as usize;
        let end = entry_at + count;
        asm.words.splice(end..end, extra.iter().copied());
        let count = u32::try_from(count + extra.len()).expect("a short entry point");
        asm.words[entry_at] = count << 16 | u32::from(op::ENTRY_POINT);
    }
    Fragment {
        asm,
        void,
        void_fn,
        main,
    }
}

impl Fragment {
    /// Opens `main` and its first block; returns the block's label.
    pub(crate) fn open_main(&mut self) -> u32 {
        let (void, void_fn, main) = (self.void, self.void_fn, self.main);
        self.asm.inst(op::FUNCTION, &[void, main, 0, void_fn]);
        self.asm.result(op::LABEL, &[], &[])
    }

    /// Returns and closes the function.
    pub(crate) fn close_main(&mut self) {
        self.asm.inst(op::RETURN, &[]);
        self.asm.inst(op::FUNCTION_END, &[]);
    }

    /// A whole module: `main` stores nothing and returns.
    pub(crate) fn finish_trivial(mut self) -> Vec<u32> {
        self.open_main();
        self.close_main();
        self.asm.finish()
    }
}
