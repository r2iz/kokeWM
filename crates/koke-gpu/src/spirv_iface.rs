// SPDX-License-Identifier: GPL-3.0-or-later
//! Checks the interface of SPIR-V modules against the shared pipeline layout. Pure.
//!
//! The shared layout is set 0 (a push descriptor with a combined image sampler at bindings 0
//! and 1) and 256 bytes of push constants; pipelines bind no vertex buffers and render to one
//! color attachment. A module that uses anything else would make a draw undefined behavior,
//! so it is rejected before a pipeline is created. The two stages of a pipeline read one push
//! range, so their push blocks must agree (ADR-014 addendum M4, 3). The check never panics
//! on malformed input.
//!
//! The type walks are bounded (m7-plan 4.7, CX2-1): each type's result is memoized by its
//! id, and a module's walks refuse (as malformed) before expanding past
//! [`MAX_TYPE_VISITS`] type nodes in all, or a push constant member that starts past
//! [`MAX_PUSH_BYTES`]; a module that shares one type many times over cannot make them
//! expand its tree.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use crate::error::ShaderContractError;

/// A shader stage.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ShaderStage {
    Vertex,
    Fragment,
}

/// The bindings of set 0 that hold a combined image sampler: 0, and 1 for a second input.
pub(crate) const SAMPLER_BINDINGS: usize = 2;

/// What a checked shader stage uses of the shared layout.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct ShaderInterface {
    pub(crate) push_bytes: u32,
    /// Whether the stage samples the image sampler of each binding of set 0.
    pub(crate) samples: [bool; SAMPLER_BINDINGS],
}

/// The size of the push constant range of the shared layout.
pub(crate) const MAX_PUSH_BYTES: u32 = 256;

/// Checks one stage: one `main` entry point of `stage`, at most one combined 2D float image
/// sampler at each of set 0 bindings 0 and 1, push constants of at most 256 bytes, no other
/// resource storage class, no vertex inputs but built-ins, no interface block member placed
/// by its own Location or Component, exactly one vec4 float fragment output at location 0
/// that is the first blend input (Index 0), and only allowed capabilities.
pub(crate) fn check(
    words: &[u32],
    stage: ShaderStage,
) -> Result<ShaderInterface, ShaderContractError> {
    check_with(words, stage, &[])
}

/// [`check`], with the capabilities `extra` allowed besides the shared layout's (a user's
/// shader may demote; m7-plan 4.7).
pub(crate) fn check_with(
    words: &[u32],
    stage: ShaderStage,
    extra: &[u32],
) -> Result<ShaderInterface, ShaderContractError> {
    let module = Module::parse(words)?;
    module.check_capabilities(extra)?;
    module.check_entry_point(stage)?;
    let mut interface = ShaderInterface {
        push_bytes: 0,
        samples: [false; SAMPLER_BINDINGS],
    };
    let mut push_blocks = 0;
    let mut fragment_outputs = 0;
    for var in &module.variables {
        match var.storage {
            storage::UNIFORM_CONSTANT => {
                let binding = module.check_sampler(var)?;
                if interface.samples[binding] {
                    return Err(violation("more than one image sampler at one binding"));
                }
                interface.samples[binding] = true;
            }
            storage::PUSH_CONSTANT => {
                push_blocks += 1;
                if push_blocks > 1 {
                    return Err(violation("more than one push constant block"));
                }
                interface.push_bytes = push_block_size(&module.push_block(var)?)?;
            }
            storage::INPUT => {
                if stage == ShaderStage::Vertex && !module.is_builtin(var)? {
                    return Err(violation("vertex inputs other than built-ins"));
                }
                if stage == ShaderStage::Fragment {
                    module.slot(var)?;
                }
            }
            storage::OUTPUT => match stage {
                ShaderStage::Vertex => {
                    module.slot(var)?;
                }
                ShaderStage::Fragment => {
                    fragment_outputs += 1;
                    if fragment_outputs > 1 {
                        return Err(violation("the fragment stage must have exactly one output"));
                    }
                    module.check_fragment_output(var)?;
                }
            },
            storage::PRIVATE | storage::FUNCTION => {}
            _ => {
                return Err(violation(
                    "a resource storage class other than the layout's",
                ));
            }
        }
    }
    if stage == ShaderStage::Fragment && fragment_outputs != 1 {
        return Err(violation("the fragment stage must have exactly one output"));
    }
    Ok(interface)
}

/// Checks that the vertex outputs match the fragment inputs by location, component (0 when
/// undecorated) and type, and that the push blocks of both stages agree
/// ([`push_blocks_match`]).
#[cfg(any(test, feature = "testing"))]
pub(crate) fn check_pair(vertex: &[u32], fragment: &[u32]) -> Result<(), ShaderContractError> {
    check_pair_with(vertex, fragment, &[]).map(|_| ())
}

/// [`check_pair`], with the capabilities `extra` allowed in the fragment stage besides the
/// shared layout's; returns the fragment stage's interface.
pub(crate) fn check_pair_with(
    vertex: &[u32],
    fragment: &[u32],
    extra: &[u32],
) -> Result<ShaderInterface, ShaderContractError> {
    check(vertex, ShaderStage::Vertex)?;
    let interface = check_with(fragment, ShaderStage::Fragment, extra)?;
    let vertex = Module::parse(vertex)?;
    let fragment = Module::parse(fragment)?;
    let outputs = vertex.located(storage::OUTPUT)?;
    for (slot, ty) in fragment.located(storage::INPUT)? {
        match outputs.iter().find(|(s, _)| *s == slot) {
            Some((_, out)) if *out == ty => {}
            Some(_) => {
                return Err(violation(
                    "a fragment input differs in type from the vertex output at its location and component",
                ));
            }
            None => {
                return Err(violation(
                    "a fragment input has no vertex output at its location and component",
                ));
            }
        }
    }
    let (vertex_block, fragment_block) = (vertex.push_block_of()?, fragment.push_block_of()?);
    if !push_blocks_match(vertex_block.as_deref(), fragment_block.as_deref()) {
        return Err(violation("the stages' push constant blocks differ"));
    }
    Ok(interface)
}

/// True if two stages read one push range alike: either has no block, or the top-level
/// members of one are the first members of the other's, at the same offsets with the same
/// [`Layout`]. Member names are not compared.
fn push_blocks_match(a: Option<&[Member]>, b: Option<&[Member]>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => {
            let shared = a.len().min(b.len());
            a[..shared] == b[..shared]
        }
        _ => true,
    }
}

/// The byte size of a push block: the end of its last member. More than [`MAX_PUSH_BYTES`]
/// is a violation.
fn push_block_size(members: &[Member]) -> Result<u32, ShaderContractError> {
    match u32::try_from(end_of(members)) {
        Ok(size) if size <= MAX_PUSH_BYTES => Ok(size),
        _ => Err(violation("the push constant block exceeds 256 bytes")),
    }
}

fn violation(what: &'static str) -> ShaderContractError {
    ShaderContractError::Interface(what)
}

fn malformed(what: &'static str) -> ShaderContractError {
    ShaderContractError::Malformed(what)
}

const MAGIC: u32 = 0x0723_0203;
const HEADER_WORDS: usize = 5;
/// Nesting deeper than this is treated as malformed (it also stops cycles).
const MAX_TYPE_DEPTH: u32 = 16;
/// The most type nodes one module's walks expand in all (m7-plan 4.7, CX2-1: proposed 4,096;
/// the ABI v1 blocks expand to a few dozen).
pub(crate) const MAX_TYPE_VISITS: u32 = 4_096;

mod op {
    pub(super) const ENTRY_POINT: u16 = 15;
    pub(super) const CAPABILITY: u16 = 17;
    pub(super) const TYPE_BOOL: u16 = 20;
    pub(super) const TYPE_INT: u16 = 21;
    pub(super) const TYPE_FLOAT: u16 = 22;
    pub(super) const TYPE_VECTOR: u16 = 23;
    pub(super) const TYPE_MATRIX: u16 = 24;
    pub(super) const TYPE_IMAGE: u16 = 25;
    pub(super) const TYPE_SAMPLER: u16 = 26;
    pub(super) const TYPE_SAMPLED_IMAGE: u16 = 27;
    pub(super) const TYPE_ARRAY: u16 = 28;
    pub(super) const TYPE_RUNTIME_ARRAY: u16 = 29;
    pub(super) const TYPE_STRUCT: u16 = 30;
    pub(super) const TYPE_POINTER: u16 = 32;
    pub(super) const CONSTANT: u16 = 43;
    pub(super) const VARIABLE: u16 = 59;
    pub(super) const DECORATE: u16 = 71;
    pub(super) const MEMBER_DECORATE: u16 = 72;
}

mod decoration {
    pub(super) const ROW_MAJOR: u32 = 4;
    pub(super) const ARRAY_STRIDE: u32 = 6;
    pub(super) const MATRIX_STRIDE: u32 = 7;
    pub(super) const BUILTIN: u32 = 11;
    pub(super) const LOCATION: u32 = 30;
    pub(super) const COMPONENT: u32 = 31;
    pub(super) const INDEX: u32 = 32;
    pub(super) const BINDING: u32 = 33;
    pub(super) const DESCRIPTOR_SET: u32 = 34;
    pub(super) const OFFSET: u32 = 35;
}

mod storage {
    pub(super) const UNIFORM_CONSTANT: u32 = 0;
    pub(super) const INPUT: u32 = 1;
    pub(super) const OUTPUT: u32 = 3;
    pub(super) const PRIVATE: u32 = 6;
    pub(super) const FUNCTION: u32 = 7;
    pub(super) const PUSH_CONSTANT: u32 = 9;
}

/// Matrix, Shader and ImageQuery (`textureSize`). Anything else needs device features or
/// pipeline state that the shared layout does not provide (VUID-VkShaderModuleCreateInfo-pCode-08740).
const ALLOWED_CAPABILITIES: [u32; 3] = [0, 1, 50];
const EXECUTION_MODEL_VERTEX: u32 = 0;
const EXECUTION_MODEL_FRAGMENT: u32 = 4;
const DIM_2D: u32 = 1;

/// A decoration and its first literal (0 if it has none).
type Decoration = (u32, u32);

#[derive(Debug)]
struct EntryPoint {
    model: u32,
    is_main: bool,
}

#[derive(Debug)]
struct Variable {
    id: u32,
    pointer_type: u32,
    storage: u32,
}

/// Where a non-built-in interface variable starts.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct Slot {
    location: u32,
    component: u32,
}

/// The explicit layout of a matrix in a push constant block, from its struct member.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
struct MatrixLayout {
    /// The bytes between columns, or between rows if `row_major`.
    stride: u32,
    row_major: bool,
}

/// The parts of a module that the interface check reads.
#[derive(Debug, Default)]
struct Module {
    capabilities: Vec<u32>,
    entry_points: Vec<EntryPoint>,
    decorations: HashMap<u32, Vec<Decoration>>,
    member_decorations: HashMap<(u32, u32), Vec<Decoration>>,
    /// Type id → (opcode, the operands after the result id).
    types: HashMap<u32, (u16, Vec<u32>)>,
    /// Constant id → its low word.
    constants: HashMap<u32, u32>,
    variables: Vec<Variable>,
    walk: Walk,
}

/// What a type walk found for one type: its value, the type nodes its expansion holds, how
/// deep it nests, and for a push constant type the furthest start of a member in it.
#[derive(Clone, Debug)]
struct Walked<T> {
    value: T,
    nodes: u32,
    height: u32,
    reach: u32,
}

/// A push constant type as its walk is memoized: its id and its member's matrix layout.
type LayoutKey = (u32, Option<MatrixLayout>);

/// The memos and the visit count of one module's type walks (CX2-1).
#[derive(Debug, Default)]
struct Walk {
    visits: Cell<u32>,
    layouts: RefCell<HashMap<LayoutKey, Walked<Layout>>>,
    tys: RefCell<HashMap<u32, Walked<Ty>>>,
    placed: RefCell<HashMap<u32, Walked<bool>>>,
}

impl Walk {
    /// Counts `nodes` more visits: past [`MAX_TYPE_VISITS`] is malformed.
    fn visit(&self, nodes: u32) -> Result<(), ShaderContractError> {
        let visits = self.visits.get().saturating_add(nodes);
        if visits > MAX_TYPE_VISITS {
            return Err(malformed("the types expand to more than 4096 nodes"));
        }
        self.visits.set(visits);
        Ok(())
    }

    /// A memoized result reached at `depth`, counted as the whole expansion it stands for.
    fn reuse<T: Clone>(
        &self,
        walked: &Walked<T>,
        depth: u32,
    ) -> Result<Walked<T>, ShaderContractError> {
        if depth.saturating_add(walked.height) > MAX_TYPE_DEPTH + 1 {
            return Err(malformed("types nest too deeply"));
        }
        self.visit(walked.nodes)?;
        Ok(walked.clone())
    }
}

/// A scalar type of a push constant block.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Scalar {
    Int { width: u32, signed: bool },
    Float { width: u32 },
}

impl Scalar {
    fn bytes(self) -> u64 {
        match self {
            Scalar::Int { width, .. } | Scalar::Float { width } => u64::from(width / 8),
        }
    }
}

/// A push constant type normalized from its explicit layout decorations, which is what both
/// stages must agree on: the bytes it covers and how they are read. Ids and names are not
/// part of it.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Layout {
    Scalar(Scalar),
    /// A vector of a scalar and its component count.
    Vector(Scalar, u32),
    /// `columns` column vectors of `rows` scalars, laid out by their struct member (`None`
    /// for a matrix nested without a member's MatrixStride).
    Matrix {
        scalar: Scalar,
        rows: u32,
        columns: u32,
        layout: Option<MatrixLayout>,
    },
    /// `length` elements, `stride` bytes apart (the element size without an ArrayStride).
    Array {
        element: Box<Layout>,
        length: u32,
        stride: Option<u32>,
    },
    Struct(Vec<Member>),
}

/// A struct member of a push constant type at its byte offset.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Member {
    offset: u32,
    layout: Layout,
}

impl Layout {
    /// The bytes the type covers. A row-major matrix covers `MatrixStride × (rows − 1)` and
    /// its last row, as spirv-val measures it.
    fn size(&self) -> u64 {
        match self {
            Layout::Scalar(scalar) => scalar.bytes(),
            Layout::Vector(scalar, count) => scalar.bytes().saturating_mul(u64::from(*count)),
            Layout::Matrix {
                scalar,
                rows,
                columns,
                layout,
            } => match layout {
                Some(MatrixLayout {
                    stride,
                    row_major: true,
                }) => u64::from(*stride)
                    .saturating_mul(u64::from(rows.saturating_sub(1)))
                    .saturating_add(scalar.bytes().saturating_mul(u64::from(*columns))),
                Some(MatrixLayout {
                    stride,
                    row_major: false,
                }) => u64::from(*stride).saturating_mul(u64::from(*columns)),
                None => scalar
                    .bytes()
                    .saturating_mul(u64::from(*rows))
                    .saturating_mul(u64::from(*columns)),
            },
            Layout::Array {
                element,
                length,
                stride,
            } => stride
                .map_or_else(|| element.size(), u64::from)
                .saturating_mul(u64::from(*length)),
            Layout::Struct(members) => end_of(members),
        }
    }
}

/// The end of the last of `members`: the size of their struct.
fn end_of(members: &[Member]) -> u64 {
    members
        .iter()
        .map(|m| u64::from(m.offset).saturating_add(m.layout.size()))
        .max()
        .unwrap_or(0)
}

/// An interface type, compared structurally between stages.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Ty {
    Bool,
    Int { width: u32, signed: bool },
    Float { width: u32 },
    Vector(Box<Ty>, u32),
    Matrix(Box<Ty>, u32),
    Array(Box<Ty>, u32),
    Struct(Vec<Ty>),
    Opaque(u16),
}

impl Module {
    fn parse(words: &[u32]) -> Result<Self, ShaderContractError> {
        if words.len() < HEADER_WORDS {
            return Err(malformed("shorter than the SPIR-V header"));
        }
        if words[0] != MAGIC {
            return Err(malformed("not SPIR-V (bad magic number)"));
        }
        let mut module = Self::default();
        let mut at = HEADER_WORDS;
        if at == words.len() {
            return Err(malformed("no instructions"));
        }
        while at < words.len() {
            let count = (words[at] >> 16) as usize;
            let opcode = (words[at] & 0xffff) as u16;
            if count == 0 {
                return Err(malformed("an instruction of zero words"));
            }
            let operands = words
                .get(at + 1..at + count)
                .ok_or(malformed("an instruction runs past the end"))?;
            module.read(opcode, operands)?;
            at += count;
        }
        Ok(module)
    }

    fn read(&mut self, opcode: u16, operands: &[u32]) -> Result<(), ShaderContractError> {
        let operand = |i: usize| {
            operands
                .get(i)
                .copied()
                .ok_or(malformed("an instruction lacks an operand"))
        };
        match opcode {
            op::CAPABILITY => self.capabilities.push(operand(0)?),
            op::ENTRY_POINT => {
                let name = operands.get(2..).unwrap_or_default();
                self.entry_points.push(EntryPoint {
                    model: operand(0)?,
                    is_main: literal_string(name)? == b"main",
                });
            }
            op::DECORATE => {
                self.decorations
                    .entry(operand(0)?)
                    .or_default()
                    .push((operand(1)?, operand(2).unwrap_or(0)));
            }
            op::MEMBER_DECORATE => {
                self.member_decorations
                    .entry((operand(0)?, operand(1)?))
                    .or_default()
                    .push((operand(2)?, operand(3).unwrap_or(0)));
            }
            op::CONSTANT => {
                self.constants.insert(operand(1)?, operand(2)?);
            }
            op::VARIABLE => self.variables.push(Variable {
                pointer_type: operand(0)?,
                id: operand(1)?,
                storage: operand(2)?,
            }),
            op::TYPE_BOOL..=op::TYPE_POINTER => {
                self.types
                    .insert(operand(0)?, (opcode, operands[1..].to_vec()));
            }
            _ => {}
        }
        Ok(())
    }

    fn check_capabilities(&self, extra: &[u32]) -> Result<(), ShaderContractError> {
        if self
            .capabilities
            .iter()
            .all(|c| ALLOWED_CAPABILITIES.contains(c) || extra.contains(c))
        {
            Ok(())
        } else {
            Err(violation("a capability outside the allowed list"))
        }
    }

    fn check_entry_point(&self, stage: ShaderStage) -> Result<(), ShaderContractError> {
        let [entry] = self.entry_points.as_slice() else {
            return Err(violation("the module must have exactly one entry point"));
        };
        if !entry.is_main {
            return Err(violation("the entry point must be named main"));
        }
        let model = match stage {
            ShaderStage::Vertex => EXECUTION_MODEL_VERTEX,
            ShaderStage::Fragment => EXECUTION_MODEL_FRAGMENT,
        };
        if entry.model != model {
            return Err(violation("the execution model differs from the stage"));
        }
        Ok(())
    }

    fn decoration(&self, id: u32, which: u32) -> Option<u32> {
        let decorations = self.decorations.get(&id)?;
        decorations
            .iter()
            .find(|(d, _)| *d == which)
            .map(|&(_, v)| v)
    }

    fn member_decoration(&self, id: u32, member: u32, which: u32) -> Option<u32> {
        let decorations = self.member_decorations.get(&(id, member))?;
        decorations
            .iter()
            .find(|(d, _)| *d == which)
            .map(|&(_, v)| v)
    }

    fn type_def(&self, id: u32) -> Result<(u16, &[u32]), ShaderContractError> {
        self.types
            .get(&id)
            .map(|(opcode, operands)| (*opcode, operands.as_slice()))
            .ok_or(malformed("a reference to an undefined type"))
    }

    /// The type a variable points to.
    fn pointee(&self, var: &Variable) -> Result<u32, ShaderContractError> {
        match self.type_def(var.pointer_type)? {
            (op::TYPE_POINTER, [_, pointee, ..]) => Ok(*pointee),
            _ => Err(malformed("a variable whose type is not a pointer")),
        }
    }

    /// The set 0 binding (0 or 1) of a combined image sampler variable.
    fn check_sampler(&self, var: &Variable) -> Result<usize, ShaderContractError> {
        let image = match self.type_def(self.pointee(var)?)? {
            (op::TYPE_SAMPLED_IMAGE, [image, ..]) => *image,
            (op::TYPE_ARRAY | op::TYPE_RUNTIME_ARRAY, _) => {
                return Err(violation("arrays of image samplers are not allowed"));
            }
            _ => {
                return Err(violation(
                    "the only descriptor is a combined image sampler (no storage images, separate images or samplers)",
                ));
            }
        };
        let (sampled_type, dim, depth, arrayed, multisampled, sampled) =
            match self.type_def(image)? {
                (op::TYPE_IMAGE, [sampled_type, dim, depth, arrayed, ms, sampled, ..]) => {
                    (*sampled_type, *dim, *depth, *arrayed, *ms, *sampled)
                }
                _ => return Err(malformed("a sampled image of a non-image type")),
            };
        if dim != DIM_2D || arrayed != 0 || multisampled != 0 {
            return Err(violation(
                "the image sampler must be a single-sample, non-arrayed 2D image",
            ));
        }
        if depth == 1 || sampled != 1 {
            return Err(violation(
                "the image sampler must be a sampled color image, not a depth comparison",
            ));
        }
        if self.ty(sampled_type, 0)? != (Ty::Float { width: 32 }) {
            return Err(violation("the image sampler must sample floats"));
        }
        let set = self.decoration(var.id, decoration::DESCRIPTOR_SET);
        let binding = self
            .decoration(var.id, decoration::BINDING)
            .and_then(|b| usize::try_from(b).ok())
            .filter(|b| *b < SAMPLER_BINDINGS);
        match (set, binding) {
            (Some(0), Some(binding)) => Ok(binding),
            _ => Err(violation("the image sampler must be set 0, binding 0 or 1")),
        }
    }

    /// The members of the push constant block `var` points to.
    fn push_block(&self, var: &Variable) -> Result<Vec<Member>, ShaderContractError> {
        match self.layout_of(self.pointee(var)?, None, 0, 0)?.value {
            Layout::Struct(members) => Ok(members),
            _ => Err(malformed("a push constant block that is not a struct")),
        }
    }

    /// The members of the module's push constant block, if it has one.
    fn push_block_of(&self) -> Result<Option<Vec<Member>>, ShaderContractError> {
        self.variables
            .iter()
            .find(|v| v.storage == storage::PUSH_CONSTANT)
            .map(|var| self.push_block(var))
            .transpose()
    }

    /// The normalized layout of a push constant type, from its explicit layout decorations;
    /// `matrix` is the layout of the struct member it belongs to, `base` the offset it
    /// starts at in the block.
    fn layout_of(
        &self,
        id: u32,
        matrix: Option<MatrixLayout>,
        base: u32,
        depth: u32,
    ) -> Result<Walked<Layout>, ShaderContractError> {
        if depth > MAX_TYPE_DEPTH {
            return Err(malformed("types nest too deeply"));
        }
        if let Some(walked) = self.walk.layouts.borrow().get(&(id, matrix)) {
            let walked = self.walk.reuse(walked, depth)?;
            starts_within_push_range(base, walked.reach)?;
            return Ok(walked);
        }
        self.walk.visit(1)?;
        let depth = depth + 1;
        let leaf = |value| Walked {
            value,
            nodes: 1,
            height: 1,
            reach: 0,
        };
        let walked = match self.type_def(id)? {
            (op::TYPE_INT, [width, signed, ..]) => leaf(Layout::Scalar(Scalar::Int {
                width: *width,
                signed: *signed != 0,
            })),
            (op::TYPE_FLOAT, [width, ..]) => leaf(Layout::Scalar(Scalar::Float { width: *width })),
            (op::TYPE_VECTOR, [component, count, ..]) => {
                let component = self.layout_of(*component, None, base, depth)?;
                let Layout::Scalar(scalar) = component.value else {
                    return Err(malformed("a vector of a type that is not a scalar"));
                };
                component.above(Layout::Vector(scalar, *count))
            }
            (op::TYPE_MATRIX, [column, columns, ..]) => {
                let column = self.layout_of(*column, None, base, depth)?;
                let Layout::Vector(scalar, rows) = column.value else {
                    return Err(malformed("a matrix column that is not a vector"));
                };
                if rows == 0 {
                    return Err(malformed("a matrix column without components"));
                }
                column.above(Layout::Matrix {
                    scalar,
                    rows,
                    columns: *columns,
                    layout: matrix,
                })
            }
            (op::TYPE_ARRAY, [element, length, ..]) => {
                let length = *self
                    .constants
                    .get(length)
                    .ok_or(malformed("an array length that is not a constant"))?;
                let element = self.layout_of(*element, matrix, base, depth)?;
                let stride = self.decoration(id, decoration::ARRAY_STRIDE);
                let reach = element.reach;
                let mut array = element.map(|element| Layout::Array {
                    element: Box::new(element),
                    length,
                    stride,
                });
                array.reach = reach;
                array
            }
            (op::TYPE_STRUCT, members) => {
                let mut placed = Vec::with_capacity(members.len());
                let (mut nodes, mut height, mut reach) = (1_u32, 0_u32, 0_u32);
                for (member, &ty) in (0u32..).zip(members) {
                    let offset = self
                        .member_decoration(id, member, decoration::OFFSET)
                        .ok_or(violation("a push constant member without an offset"))?;
                    starts_within_push_range(base, offset)?;
                    let matrix = self
                        .member_decoration(id, member, decoration::MATRIX_STRIDE)
                        .map(|stride| MatrixLayout {
                            stride,
                            row_major: self
                                .member_decoration(id, member, decoration::ROW_MAJOR)
                                .is_some(),
                        });
                    let layout = self.layout_of(ty, matrix, base + offset, depth)?;
                    nodes = nodes.saturating_add(layout.nodes);
                    height = height.max(layout.height);
                    reach = reach.max(offset.saturating_add(layout.reach));
                    placed.push(Member {
                        offset,
                        layout: layout.value,
                    });
                }
                Walked {
                    value: Layout::Struct(placed),
                    nodes,
                    height: height + 1,
                    reach,
                }
            }
            _ => return Err(violation("an unsupported push constant type")),
        };
        self.walk
            .layouts
            .borrow_mut()
            .insert((id, matrix), walked.clone());
        Ok(walked)
    }

    /// True for a built-in variable or a block of built-ins (`gl_PerVertex`).
    fn is_builtin(&self, var: &Variable) -> Result<bool, ShaderContractError> {
        if self.decoration(var.id, decoration::BUILTIN).is_some() {
            return Ok(true);
        }
        let pointee = self.pointee(var)?;
        Ok(matches!(self.type_def(pointee)?, (op::TYPE_STRUCT, _))
            && self
                .member_decoration(pointee, 0, decoration::BUILTIN)
                .is_some())
    }

    /// The slot of a non-built-in interface variable; `None` for a built-in.
    fn slot(&self, var: &Variable) -> Result<Option<Slot>, ShaderContractError> {
        if self.is_builtin(var)? {
            return Ok(None);
        }
        if self.places_members(self.pointee(var)?, 0)? {
            return Err(violation(
                "an interface block member with its own location or component",
            ));
        }
        let location = self
            .decoration(var.id, decoration::LOCATION)
            .ok_or(violation("an interface variable without a location"))?;
        let component = self.decoration(var.id, decoration::COMPONENT).unwrap_or(0);
        Ok(Some(Slot {
            location,
            component,
        }))
    }

    /// True if a struct in `id` (through arrays and nested structs) has a member decorated
    /// with a Location or Component, which `Ty` and `Slot` cannot express.
    fn places_members(&self, id: u32, depth: u32) -> Result<bool, ShaderContractError> {
        Ok(self.placed_in(id, depth)?.value)
    }

    /// [`Self::places_members`] as a walk: a memoized answer costs one visit, as the work it
    /// saves expands nothing.
    fn placed_in(&self, id: u32, depth: u32) -> Result<Walked<bool>, ShaderContractError> {
        if depth > MAX_TYPE_DEPTH {
            return Err(malformed("types nest too deeply"));
        }
        if let Some(walked) = self.walk.placed.borrow().get(&id) {
            return self.walk.reuse(walked, depth);
        }
        self.walk.visit(1)?;
        let depth = depth + 1;
        let (placed, height) = match self.type_def(id)? {
            (op::TYPE_ARRAY, [element, ..]) => {
                let element = self.placed_in(*element, depth)?;
                (element.value, element.height + 1)
            }
            (op::TYPE_STRUCT, members) => {
                let (mut placed, mut height) = (false, 0);
                for (member, &ty) in (0u32..).zip(members) {
                    let own = [decoration::LOCATION, decoration::COMPONENT]
                        .into_iter()
                        .any(|which| self.member_decoration(id, member, which).is_some());
                    let inner = self.placed_in(ty, depth)?;
                    height = height.max(inner.height);
                    if own || inner.value {
                        placed = true;
                        break;
                    }
                }
                (placed, height + 1)
            }
            _ => (false, 1),
        };
        let walked = Walked {
            value: placed,
            nodes: 1,
            height,
            reach: 0,
        };
        self.walk.placed.borrow_mut().insert(id, walked.clone());
        Ok(walked)
    }

    fn check_fragment_output(&self, var: &Variable) -> Result<(), ShaderContractError> {
        if self.is_builtin(var)? {
            return Err(violation(
                "the fragment stage must not write built-in outputs",
            ));
        }
        let first = Slot {
            location: 0,
            component: 0,
        };
        if self.slot(var)? != Some(first) {
            return Err(violation("the fragment output must be at location 0"));
        }
        if self.decoration(var.id, decoration::INDEX).unwrap_or(0) != 0 {
            return Err(violation(
                "the fragment output must be the first blend input (Index 0)",
            ));
        }
        let vec4 = Ty::Vector(Box::new(Ty::Float { width: 32 }), 4);
        if self.ty(self.pointee(var)?, 0)? != vec4 {
            return Err(violation("the fragment output must be a float vec4"));
        }
        Ok(())
    }

    /// The non-built-in variables of `storage` by slot, with their types.
    fn located(&self, storage: u32) -> Result<Vec<(Slot, Ty)>, ShaderContractError> {
        let mut located = Vec::new();
        for var in self.variables.iter().filter(|v| v.storage == storage) {
            if let Some(slot) = self.slot(var)? {
                located.push((slot, self.ty(self.pointee(var)?, 0)?));
            }
        }
        Ok(located)
    }

    fn ty(&self, id: u32, depth: u32) -> Result<Ty, ShaderContractError> {
        Ok(self.walk_ty(id, depth)?.value)
    }

    /// [`Self::ty`] as a walk, memoized by id and counted as the nodes it expands.
    fn walk_ty(&self, id: u32, depth: u32) -> Result<Walked<Ty>, ShaderContractError> {
        if depth > MAX_TYPE_DEPTH {
            return Err(malformed("types nest too deeply"));
        }
        if let Some(walked) = self.walk.tys.borrow().get(&id) {
            return self.walk.reuse(walked, depth);
        }
        self.walk.visit(1)?;
        let depth = depth + 1;
        let leaf = |value| Walked {
            value,
            nodes: 1,
            height: 1,
            reach: 0,
        };
        let walked = match self.type_def(id)? {
            (op::TYPE_BOOL, _) => leaf(Ty::Bool),
            (op::TYPE_INT, [width, signed, ..]) => leaf(Ty::Int {
                width: *width,
                signed: *signed != 0,
            }),
            (op::TYPE_FLOAT, [width, ..]) => leaf(Ty::Float { width: *width }),
            (op::TYPE_VECTOR, [component, count, ..]) => self
                .walk_ty(*component, depth)?
                .map(|c| Ty::Vector(Box::new(c), *count)),
            (op::TYPE_MATRIX, [column, count, ..]) => self
                .walk_ty(*column, depth)?
                .map(|c| Ty::Matrix(Box::new(c), *count)),
            (op::TYPE_ARRAY, [element, length, ..]) => {
                let length = *self
                    .constants
                    .get(length)
                    .ok_or(malformed("an array length that is not a constant"))?;
                self.walk_ty(*element, depth)?
                    .map(|e| Ty::Array(Box::new(e), length))
            }
            (op::TYPE_STRUCT, members) => {
                let mut tys = Vec::with_capacity(members.len());
                let (mut nodes, mut height) = (1_u32, 0_u32);
                for &member in members {
                    let walked = self.walk_ty(member, depth)?;
                    nodes = nodes.saturating_add(walked.nodes);
                    height = height.max(walked.height);
                    tys.push(walked.value);
                }
                Walked {
                    value: Ty::Struct(tys),
                    nodes,
                    height: height + 1,
                    reach: 0,
                }
            }
            (
                opcode @ (op::TYPE_IMAGE
                | op::TYPE_SAMPLER
                | op::TYPE_SAMPLED_IMAGE
                | op::TYPE_RUNTIME_ARRAY
                | op::TYPE_POINTER),
                _,
            ) => leaf(Ty::Opaque(opcode)),
            _ => return Err(malformed("a type instruction lacks operands")),
        };
        self.walk.tys.borrow_mut().insert(id, walked.clone());
        Ok(walked)
    }
}

impl<T> Walked<T> {
    /// The walk of a type with this one as its only child: one node more, one level higher.
    fn above<U>(self, value: U) -> Walked<U> {
        Walked {
            value,
            nodes: self.nodes.saturating_add(1),
            height: self.height + 1,
            reach: 0,
        }
    }

    /// [`Self::above`], the value made from this one's.
    fn map<U>(self, f: impl FnOnce(T) -> U) -> Walked<U> {
        let (nodes, height) = (self.nodes, self.height);
        Walked {
            value: f(self.value),
            nodes: nodes.saturating_add(1),
            height: height + 1,
            reach: 0,
        }
    }
}

/// A push constant member at `offset` past `base`: one that starts past [`MAX_PUSH_BYTES`]
/// is refused before its type is walked (CX2-1).
fn starts_within_push_range(base: u32, offset: u32) -> Result<(), ShaderContractError> {
    match base.checked_add(offset) {
        Some(start) if start <= MAX_PUSH_BYTES => Ok(()),
        _ => Err(malformed("a push constant member starts past 256 bytes")),
    }
}

/// The bytes of a nul-terminated literal string packed in words (little-endian).
fn literal_string(words: &[u32]) -> Result<Vec<u8>, ShaderContractError> {
    let mut bytes = Vec::new();
    for word in words {
        for byte in word.to_le_bytes() {
            if byte == 0 {
                return Ok(bytes);
            }
            bytes.push(byte);
        }
    }
    Err(malformed("an unterminated literal string"))
}

#[cfg(test)]
mod shared_types;
#[cfg(test)]
mod tests;
