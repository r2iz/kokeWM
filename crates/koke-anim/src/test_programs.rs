// SPDX-License-Identifier: GPL-3.0-or-later
//! Test support: the S2 golden's Jelly4 (koke-ir's `testdata/simulation-sdk.txt`, which the
//! translator made of the SDK's sample), a Rust twin of the sample for any side (Jelly8 has
//! no golden; the twin of side 4 is held to the golden bit for bit), and a writer of small
//! hand-built programs.
#![allow(dead_code)]

use std::collections::{BTreeMap, HashMap};

// Through `super`: the crate's own tests, kokewm-core's fx tests and the cost example include
// this file beside the names they import.
use super::{EntryProgram, MeshLayout, SimEntry, SimInput, SimSymbol, SimulationParts};

#[path = "../../koke-ir/tests/support/mod.rs"]
pub(crate) mod kir;

use kir::{Code, F64, I32, Kir};

/// The golden's text.
const GOLDEN: &str = include_str!("../../koke-ir/testdata/simulation-sdk.txt");

/// The S2 golden: the translated Jelly4, its config values and P0-1's scenario with the C#
/// states.
pub(crate) struct Golden {
    pub(crate) f64_slots: u32,
    pub(crate) i32_slots: u32,
    pub(crate) entries: BTreeMap<SimEntry, EntryProgram>,
    pub(crate) config: HashMap<String, f64>,
    /// (entry, the symbols' values, the state after it).
    pub(crate) runs: Vec<(SimEntry, [f64; 12], Vec<f64>)>,
}

fn number(text: &str) -> f64 {
    match text {
        "nan" => f64::NAN,
        "inf" => f64::INFINITY,
        "-inf" => f64::NEG_INFINITY,
        _ => text.parse().expect("a number"),
    }
}

fn entry(name: &str) -> SimEntry {
    SimEntry::ALL
        .into_iter()
        .find(|e| e.name() == name)
        .expect("an entry")
}

fn input(name: &str) -> SimInput {
    match name.strip_prefix("config:") {
        Some(path) => SimInput::Named(path.to_owned()),
        None => SimInput::Symbol(
            SimSymbol::ALL
                .into_iter()
                .find(|s| s.name() == name)
                .expect("a symbol"),
        ),
    }
}

pub(crate) fn golden() -> Golden {
    let mut golden = Golden {
        f64_slots: 0,
        i32_slots: 0,
        entries: BTreeMap::new(),
        config: HashMap::new(),
        runs: Vec::new(),
    };
    let mut pending = None;
    for line in GOLDEN
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
    {
        let words: Vec<&str> = line.split(' ').collect();
        match words[0] {
            "slot" if words[1] == "f64" => golden.f64_slots += 1,
            "slot" => golden.i32_slots += 1,
            "program" => {
                let code = (0..words[2].len())
                    .step_by(2)
                    .map(|i| u8::from_str_radix(&words[2][i..i + 2], 16).expect("hex"))
                    .collect();
                golden.entries.insert(
                    entry(words[1]),
                    EntryProgram {
                        code,
                        inputs: Vec::new(),
                    },
                );
            }
            "inputs" => {
                golden
                    .entries
                    .get_mut(&entry(words[1]))
                    .expect("a program's inputs")
                    .inputs = words[2..].iter().map(|w| input(w)).collect();
            }
            "config" => {
                golden.config.insert(words[1].to_owned(), number(words[2]));
            }
            "run" => {
                let symbols: Vec<f64> = words[2..].iter().map(|w| number(w)).collect();
                pending = Some((entry(words[1]), symbols.try_into().expect("12 symbols")));
            }
            "state" => {
                let (entry, symbols) = pending.take().expect("a state after a run");
                golden.runs.push((
                    entry,
                    symbols,
                    words[1..].iter().map(|w| number(w)).collect(),
                ));
            }
            other => panic!("no line {other}"),
        }
    }
    golden
}

/// A Jelly's mesh: the 4×4 points of a grid of `side` (its rows and columns 0, a third, two
/// thirds and the last, rounded), positions first, then velocities (px per 15 ms).
fn jelly_mesh(side: u32) -> MeshLayout {
    let picks: Vec<u32> = (0..4).map(|i| (i * (side - 1) + 1) / 3).collect();
    let points: Vec<u32> = picks
        .iter()
        .flat_map(|&row| picks.iter().map(move |&col| row * side + col))
        .collect();
    let count = side * side;
    MeshLayout {
        position: points.iter().flat_map(|&p| [2 * p, 2 * p + 1]).collect(),
        velocity: points
            .iter()
            .flat_map(|&p| [2 * count + 2 * p, 2 * count + 2 * p + 1])
            .collect(),
        velocity_unit: 1.0 / 0.015,
    }
}

/// The golden's Jelly4 as a declaration.
pub(crate) fn jelly4_golden() -> SimulationParts {
    let golden = golden();
    SimulationParts {
        f64_slots: golden.f64_slots,
        i32_slots: golden.i32_slots,
        mesh: jelly_mesh(4),
        entries: golden.entries,
        reach: 2048.0,
        settle_ms: None,
    }
}

/// The golden's config values by name (NaN for others).
pub(crate) fn golden_config(name: &str) -> f64 {
    match name {
        "effects.wobbly.spring_k" => 8.0,
        _ => f64::NAN,
    }
}

/// One entry's program being written: KIR1 over a state of `f64s` f64 slots then `i32s`
/// i32 ones, its inputs named as they come.
pub(crate) struct Writer {
    entry: SimEntry,
    kir: Kir,
    code: Code,
    inputs: Vec<SimInput>,
    /// Each value instruction's register, so that one value is computed once (as the
    /// translator's IrBuilder does).
    seen: HashMap<[u16; 5], u16>,
}

impl Writer {
    pub(crate) fn new(entry: SimEntry, f64s: u32, i32s: u32) -> Self {
        let mut slots = vec![F64; f64s as usize];
        slots.extend(std::iter::repeat_n(I32, i32s as usize));
        Writer {
            entry,
            kir: Kir {
                slots,
                ..Kir::default()
            },
            code: Code {
                name: entry.name().into(),
                ins: Vec::new(),
            },
            inputs: Vec::new(),
            seen: HashMap::new(),
        }
    }

    pub(crate) fn f(&mut self, v: f64) -> u16 {
        let at = self.kir.f(v);
        self.typed(kir::CONST, F64, at, 0, 0)
    }

    pub(crate) fn i(&mut self, v: i32) -> u16 {
        let at = self.kir.bits(i64::from(v));
        self.typed(kir::CONST, I32, at, 0, 0)
    }

    /// The register of `input`, read once per program.
    pub(crate) fn input(&mut self, input: SimInput) -> u16 {
        let at = match self.inputs.iter().position(|i| *i == input) {
            Some(at) => at,
            None => {
                self.inputs.push(input);
                self.inputs.len() - 1
            }
        };
        self.typed(kir::INPUT, F64, at as u16, 0, 0)
    }

    pub(crate) fn symbol(&mut self, symbol: SimSymbol) -> u16 {
        self.input(SimInput::Symbol(symbol))
    }

    pub(crate) fn load(&mut self, slot: u32) -> u16 {
        let ty = self.kir.slots[slot as usize];
        self.typed(kir::LOAD, ty, slot as u16, 0, 0)
    }

    pub(crate) fn op(&mut self, op: u8, a: u16, b: u16) -> u16 {
        self.typed(op, F64, a, b, 0)
    }

    pub(crate) fn typed(&mut self, op: u8, ty: u8, a: u16, b: u16, c: u16) -> u16 {
        let key = [u16::from(op), u16::from(ty), a, b, c];
        if let Some(&at) = self.seen.get(&key) {
            return at;
        }
        let at = self.code.op(op, ty, a, b, c);
        self.seen.insert(key, at);
        at
    }

    pub(crate) fn store(&mut self, slot: u32, value: u16) {
        let ty = self.kir.slots[slot as usize];
        self.code.store(ty, slot as u16, value);
    }

    pub(crate) fn done(mut self) -> (SimEntry, EntryProgram) {
        self.kir.inputs = self.inputs.len() as u16;
        self.kir.entries.push(self.code);
        (
            self.entry,
            EntryProgram {
                code: self.kir.bytes(),
                inputs: self.inputs,
            },
        )
    }
}

/// The SDK's Jelly sample (`Samples/Simulations/Jelly4.cs`) of `side` × `side` points, written
/// as the translator writes it: the state is the positions, the velocities (px per 15 ms),
/// the anchor and whether it is held.
pub(crate) fn jelly(side: u32) -> SimulationParts {
    use SimSymbol::*;
    use kir::{ADD, AND, CLAMP, DIV, EQ, HYPOT, LT, MUL, NE, SELECT, SUB};
    const MASS: f64 = 15.0;
    const FRICTION: f64 = 3.0;
    let count = side * side;
    let (f64s, i32s) = (4 * count, 2);
    let (anchor, held) = (4 * count, 4 * count + 1);
    let pos = |p: u32, axis: u32| 2 * p + axis;
    let vel = |p: u32, axis: u32| 2 * count + 2 * p + axis;
    // Rest(p, axis): edge + (column or row) * extent / (side - 1).
    let rest = |w: &mut Writer, p: u32, axis: u32| {
        let (edge, far, place) = if axis == 0 {
            (RestLeft, RestRight, p % side)
        } else {
            (RestTop, RestBottom, p / side)
        };
        let e = w.symbol(edge);
        let f = w.symbol(far);
        let extent = w.op(SUB, f, e);
        let place = w.f(f64::from(place));
        let scaled = w.op(MUL, place, extent);
        let divisor = w.f(f64::from(side - 1));
        let off = w.op(DIV, scaled, divisor);
        let e = w.symbol(edge);
        w.op(ADD, e, off)
    };
    let mut entries = BTreeMap::new();

    let mut w = Writer::new(SimEntry::Init, f64s, i32s);
    let mut stores = Vec::new();
    for p in 0..count {
        for axis in 0..2 {
            let r = rest(&mut w, p, axis);
            stores.push((pos(p, axis), r));
        }
        for axis in 0..2 {
            let zero = w.f(0.0);
            stores.push((vel(p, axis), zero));
        }
    }
    let a = w.i((side + 1) as i32);
    let h = w.i(0);
    for (slot, value) in stores {
        w.store(slot, value);
    }
    w.store(anchor, a);
    w.store(held, h);
    let (entry, program) = w.done();
    entries.insert(entry, program);

    let mut w = Writer::new(SimEntry::Step, f64s, i32s);
    let k = w.input(SimInput::Named("effects.wobbly.spring_k".into()));
    let mut force: Vec<[u16; 2]> = (0..count)
        .map(|_| {
            let z = w.f(0.0);
            [z, z]
        })
        .collect();
    let spring = |w: &mut Writer, force: &mut Vec<[u16; 2]>, a: u32, b: u32| {
        for axis in 0..2 {
            let pb = w.load(pos(b, axis));
            let pa = w.load(pos(a, axis));
            let d = w.op(SUB, pb, pa);
            let rb = rest(w, b, axis);
            let ra = rest(w, a, axis);
            let r = w.op(SUB, rb, ra);
            let stretch = w.op(SUB, d, r);
            let pull = w.op(MUL, k, stretch);
            force[a as usize][axis as usize] = w.op(ADD, force[a as usize][axis as usize], pull);
            let pull = w.op(MUL, k, stretch);
            force[b as usize][axis as usize] = w.op(SUB, force[b as usize][axis as usize], pull);
        }
    };
    for a in 0..count {
        if a % side + 1 < side {
            spring(&mut w, &mut force, a, a + 1);
        }
        if a + side < count {
            spring(&mut w, &mut force, a, a + side);
        }
    }
    let dt = w.symbol(Dt);
    let model = w.f(0.015);
    let h = w.op(DIV, dt, model);
    let held_r = w.load(held);
    let zero_i = w.i(0);
    let is_held = w.typed(NE, kir::BOOL, held_r, zero_i, 0);
    let anchor_r = w.load(anchor);
    let mut stores = Vec::new();
    for p in 0..count {
        let pi = w.i(p as i32);
        let is_anchor = w.typed(EQ, kir::BOOL, pi, anchor_r, 0);
        let pinned = w.typed(AND, kir::BOOL, is_held, is_anchor, 0);
        for axis in 0..2 {
            let v = w.load(vel(p, axis));
            let friction = w.f(FRICTION);
            let fv = w.op(MUL, friction, v);
            let net = w.op(SUB, force[p as usize][axis as usize], fv);
            let hn = w.op(MUL, h, net);
            let mass = w.f(MASS);
            let dv = w.op(DIV, hn, mass);
            let v = w.op(ADD, v, dv);
            let zero = w.f(0.0);
            let new_v = w.typed(SELECT, F64, pinned, zero, v);
            let x = w.load(pos(p, axis));
            let hv = w.op(MUL, h, v);
            let moved = w.op(ADD, x, hv);
            let new_x = w.typed(SELECT, F64, pinned, x, moved);
            stores.push((vel(p, axis), new_v));
            stores.push((pos(p, axis), new_x));
        }
    }
    for (slot, value) in stores {
        w.store(slot, value);
    }
    let (entry, program) = w.done();
    entries.insert(entry, program);

    let mut w = Writer::new(SimEntry::Grab, f64s, i32s);
    let ax = w.symbol(AnchorX);
    let ay = w.symbol(AnchorY);
    let distance = |w: &mut Writer, p: u32| {
        let x = w.load(pos(p, 0));
        let dx = w.op(SUB, x, ax);
        let y = w.load(pos(p, 1));
        let dy = w.op(SUB, y, ay);
        w.op(HYPOT, dx, dy)
    };
    let mut best = distance(&mut w, 0);
    let mut nearest = w.i(0);
    for p in 1..count {
        let d = distance(&mut w, p);
        let closer = w.typed(LT, kir::BOOL, d, best, 0);
        best = w.typed(SELECT, F64, closer, d, best);
        let pi = w.i(p as i32);
        nearest = w.typed(SELECT, I32, closer, pi, nearest);
    }
    let one = w.i(1);
    w.store(anchor, nearest);
    w.store(held, one);
    let (entry, program) = w.done();
    entries.insert(entry, program);

    let mut w = Writer::new(SimEntry::Drag, f64s, i32s);
    let anchor_r = w.load(anchor);
    let mut stores = Vec::new();
    for p in 0..count {
        let pi = w.i(p as i32);
        let is_anchor = w.typed(EQ, kir::BOOL, pi, anchor_r, 0);
        for axis in 0..2 {
            let (pointer, grab) = if axis == 0 {
                (PointerX, AnchorX)
            } else {
                (PointerY, AnchorY)
            };
            let x = w.load(pos(p, axis));
            let pr = w.symbol(pointer);
            let gr = w.symbol(grab);
            let d = w.op(SUB, pr, gr);
            let s = w.symbol(Scale);
            let lo = w.f(0.5);
            let hi = w.f(2.0);
            let c = w.typed(CLAMP, F64, s, lo, hi);
            let dc = w.op(MUL, d, c);
            let s = w.symbol(Scale);
            let q = w.op(DIV, dc, s);
            let moved = w.op(ADD, x, q);
            stores.push((pos(p, axis), w.typed(SELECT, F64, is_anchor, moved, x)));
        }
    }
    for (slot, value) in stores {
        w.store(slot, value);
    }
    let (entry, program) = w.done();
    entries.insert(entry, program);

    let mut w = Writer::new(SimEntry::Release, f64s, i32s);
    let mut stores = Vec::new();
    for p in 0..count {
        for axis in 0..2 {
            let v = w.load(vel(p, axis));
            let pv = w.symbol(if axis == 0 {
                PointerVelocityX
            } else {
                PointerVelocityY
            });
            let dt = w.symbol(Dt);
            let half = w.f(0.5);
            let t = w.op(MUL, dt, half);
            let dv = w.op(MUL, pv, t);
            stores.push((vel(p, axis), w.op(ADD, v, dv)));
        }
    }
    let zero = w.i(0);
    for (slot, value) in stores {
        w.store(slot, value);
    }
    w.store(held, zero);
    let (entry, program) = w.done();
    entries.insert(entry, program);

    SimulationParts {
        f64_slots: f64s,
        i32_slots: i32s,
        mesh: jelly_mesh(side),
        entries,
        reach: 2048.0,
        settle_ms: None,
    }
}

/// The f64 slots of a hand-built simulation: 32 positions, 32 velocities, then eight more
/// (what an echo writes).
pub(crate) const HAND_F64: u32 = 72;
/// Its i32 slot: a count of steps (`init` sets it to 0).
pub(crate) const COUNT: u32 = HAND_F64;
/// The first slot an echo writes its inputs to.
pub(crate) const ECHO: u32 = 64;

/// A hand-built simulation of `entries` (each written by a [`Writer`] over [`HAND_F64`] f64
/// slots and one i32), its mesh the first 32 slots and its velocities the next 32 in units
/// of `velocity_unit` px/s.
pub(crate) fn hand(
    entries: impl IntoIterator<Item = (SimEntry, EntryProgram)>,
    velocity_unit: f64,
) -> SimulationParts {
    let entries = entries.into_iter().collect();
    SimulationParts {
        f64_slots: HAND_F64,
        i32_slots: 1,
        mesh: MeshLayout {
            position: (0..32).collect(),
            velocity: (32..64).collect(),
            velocity_unit,
        },
        entries,
        reach: 2048.0,
        settle_ms: None,
    }
}

/// A writer of a hand-built simulation's entry.
pub(crate) fn writer(entry: SimEntry) -> Writer {
    Writer::new(entry, HAND_F64, 1)
}

/// `init`: the mesh on the rest rectangle's thirds, still, and the count 0; `extra` adds
/// stores (slot, value) to the other f64 slots.
pub(crate) fn init_at_rest(extra: &[(u32, f64)]) -> (SimEntry, EntryProgram) {
    init_at_rest_as(SimEntry::Init, extra)
}

/// [`init_at_rest`]'s program as `entry`.
pub(crate) fn init_at_rest_as(entry: SimEntry, extra: &[(u32, f64)]) -> (SimEntry, EntryProgram) {
    use kir::{ADD, DIV, MUL, SUB};
    let mut w = writer(entry);
    let mut stores = Vec::new();
    for p in 0..16u32 {
        for axis in 0..2 {
            let (edge, far, place) = if axis == 0 {
                (SimSymbol::RestLeft, SimSymbol::RestRight, p % 4)
            } else {
                (SimSymbol::RestTop, SimSymbol::RestBottom, p / 4)
            };
            let e = w.symbol(edge);
            let f = w.symbol(far);
            let extent = w.op(SUB, f, e);
            let place = w.f(f64::from(place));
            let scaled = w.op(MUL, place, extent);
            let three = w.f(3.0);
            let off = w.op(DIV, scaled, three);
            stores.push((2 * p + axis, w.op(ADD, e, off)));
        }
    }
    let zero = w.f(0.0);
    for slot in 32..64 {
        stores.push((slot, zero));
    }
    for &(slot, value) in extra {
        let v = w.f(value);
        stores.push((slot, v));
    }
    let count = w.i(0);
    for (slot, value) in stores {
        w.store(slot, value);
    }
    w.store(COUNT, count);
    w.done()
}

/// An entry that does nothing.
pub(crate) fn nothing(entry: SimEntry) -> (SimEntry, EntryProgram) {
    writer(entry).done()
}

/// An entry that adds 1 to the count, `dx` to every position's x and stores `velocity` in
/// every velocity slot's x (`None`: leaves them).
pub(crate) fn mover(entry: SimEntry, dx: f64, velocity: Option<f64>) -> (SimEntry, EntryProgram) {
    use kir::ADD;
    let mut w = writer(entry);
    let mut stores = Vec::new();
    if dx != 0.0 {
        let d = w.f(dx);
        for p in 0..16u32 {
            let x = w.load(2 * p);
            stores.push((2 * p, w.op(ADD, x, d)));
        }
    }
    if let Some(v) = velocity {
        let v = w.f(v);
        for p in 0..16u32 {
            stores.push((32 + 2 * p, v));
        }
    }
    let count = w.load(COUNT);
    let one = w.i(1);
    let next = w.typed(ADD, I32, count, one, 0);
    for (slot, value) in stores {
        w.store(slot, value);
    }
    w.store(COUNT, next);
    w.done()
}

/// An entry that stores every symbol's value in the slots from [`ECHO`] on (`rest_left` …
/// `pointer_velocity_y`, then `scale` in the last), and adds 1 to the count.
pub(crate) fn echo(entry: SimEntry) -> (SimEntry, EntryProgram) {
    use kir::ADD;
    let mut w = writer(entry);
    let picks = [
        SimSymbol::RestLeft,
        SimSymbol::AnchorX,
        SimSymbol::AnchorY,
        SimSymbol::PointerX,
        SimSymbol::PointerY,
        SimSymbol::PointerVelocityX,
        SimSymbol::PointerVelocityY,
        SimSymbol::Scale,
    ];
    let values: Vec<u16> = picks.iter().map(|&s| w.symbol(s)).collect();
    let count = w.load(COUNT);
    let one = w.i(1);
    let next = w.typed(ADD, I32, count, one, 0);
    for (i, value) in values.into_iter().enumerate() {
        w.store(ECHO + i as u32, value);
    }
    w.store(COUNT, next);
    w.done()
}

/// An entry that stores 0/0 in the first slot.
pub(crate) fn not_finite(entry: SimEntry) -> (SimEntry, EntryProgram) {
    let mut w = writer(entry);
    let zero = w.f(0.0);
    let nan = w.op(kir::DIV, zero, zero);
    w.store(0, nan);
    w.done()
}

/// An entry of `units` units of koke-ir's cost: loads, adds and a store.
pub(crate) fn costing(entry: SimEntry, units: u32) -> (SimEntry, EntryProgram) {
    let mut w = writer(entry);
    let mut x = w.load(0);
    for _ in 0..units - 2 {
        x = w.code.op(kir::ADD, F64, x, x, 0);
    }
    w.store(0, x);
    w.done()
}

/// The four required entries: `init` at rest, the others doing nothing.
pub(crate) fn still() -> [(SimEntry, EntryProgram); 4] {
    [
        init_at_rest(&[]),
        nothing(SimEntry::Step),
        nothing(SimEntry::Grab),
        nothing(SimEntry::Release),
    ]
}
