// SPDX-License-Identifier: GPL-3.0-or-later
//! A persistent scene buffer repaired with `SceneHistory` and encoded into aged
//! swapchain slots must present exactly what a full redraw of the scene shows.
//!
//! The model follows the caller contract of `koke_render::history`:
//! - Element damage is reported once, to the `begin_frame` that follows it, whatever
//!   becomes of that frame. A frame that is not committed makes the next scene
//!   repair full, so its damage is never needed again.
//! - The scanout history (Smithay's `OutputDamageTracker`) records a frame's damage
//!   when the frame is rendered and forgets everything on a renderer error.
//! - A frame that is rendered but not presented leaves the swapchain ages behind the
//!   scanout history, so the caller resets both (`DrmCompositor::reset_buffer_ages`
//!   and a fresh tracker). The scene buffer stays valid.

use koke_geom::{OutputPhysical, Point, Rect, Size};
use koke_render::history::{DamageRing, Repair, SceneHistory, scanout_encode_damage};
use proptest::prelude::*;

const W: i32 = 16;
const H: i32 = 12;
const ELEMENTS: usize = 4;
const BACKGROUND: u16 = 0;
const GARBAGE: u16 = u16::MAX;
/// Frames of scanout history kept by Smithay's `OutputDamageTracker`.
const SCANOUT_HISTORY: usize = 4;

type PhysRect = Rect<i32, OutputPhysical>;

fn output() -> PhysRect {
    Rect::from_size(Size::new(W, H).unwrap())
}

#[derive(Debug, Clone, Copy)]
struct Element {
    rect: PhysRect,
    color: u16,
}

/// The scene: a fixed stack of element slots, bottom first.
#[derive(Default)]
struct Model {
    elements: [Option<Element>; ELEMENTS],
}

impl Model {
    fn color_at(&self, x: i32, y: i32) -> u16 {
        self.elements
            .iter()
            .rev()
            .flatten()
            .find(|e| e.rect.contains_point(Point::new(x, y)))
            .map_or(BACKGROUND, |e| e.color)
    }

    fn full_redraw(&self) -> Canvas {
        let mut canvas = Canvas::filled(GARBAGE);
        canvas.paint(&[output()], |x, y| self.color_at(x, y));
        canvas
    }

    /// Replaces the element in `slot` and returns the element damage: its old and new bounds.
    fn set(&mut self, slot: usize, element: Option<Element>) -> Vec<PhysRect> {
        let old = std::mem::replace(&mut self.elements[slot], element);
        [old, element]
            .into_iter()
            .flatten()
            .map(|e| e.rect)
            .filter(|r| !r.is_empty())
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Canvas(Vec<u16>);

impl Canvas {
    fn filled(value: u16) -> Self {
        Self(vec![value; (W * H) as usize])
    }

    fn index(x: i32, y: i32) -> usize {
        usize::try_from(y * W + x).unwrap()
    }

    fn paint(&mut self, rects: &[PhysRect], color_at: impl Fn(i32, i32) -> u16) {
        for rect in rects {
            assert!(
                rect.left() >= 0 && rect.top() >= 0 && rect.right() <= W && rect.bottom() <= H,
                "repair rect {rect:?} lies outside the output"
            );
            for y in rect.top()..rect.bottom() {
                for x in rect.left()..rect.right() {
                    self.0[Self::index(x, y)] = color_at(x, y);
                }
            }
        }
    }
}

/// A swapchain whose slots are used round-robin. A slot's age is the number of
/// presents since it was last presented, or 0 if its contents are unknown.
struct Swapchain {
    slots: Vec<(Canvas, Option<u64>)>,
    next: usize,
    presents: u64,
}

impl Swapchain {
    fn new(len: usize) -> Self {
        Self {
            slots: (0..len).map(|_| (Canvas::filled(GARBAGE), None)).collect(),
            next: 0,
            presents: 0,
        }
    }

    fn acquire(&mut self) -> usize {
        let slot = self.next;
        self.next = (self.next + 1) % self.slots.len();
        slot
    }

    fn age(&self, slot: usize) -> usize {
        self.slots[slot]
            .1
            .map_or(0, |at| usize::try_from(self.presents - at).unwrap())
    }

    fn encode(&mut self, slot: usize, scene: &Canvas, rects: &[PhysRect]) {
        self.slots[slot]
            .0
            .paint(rects, |x, y| scene.0[Canvas::index(x, y)]);
    }

    fn present(&mut self, slot: usize) -> &Canvas {
        self.slots[slot].1 = Some(self.presents);
        self.presents += 1;
        &self.slots[slot].0
    }

    /// Returns an acquired slot without drawing into it: it keeps its contents and age
    /// and is acquired again next.
    fn release_unused(&mut self, slot: usize) {
        self.next = slot;
    }

    fn discard(&mut self, slot: usize) {
        self.slots[slot] = (Canvas::filled(GARBAGE), None);
    }

    fn reset_ages(&mut self) {
        for slot in &mut self.slots {
            slot.1 = None;
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum Outcome {
    /// Drawn, finished and presented.
    Presented,
    /// The frame is dropped before `finish`: its display list never runs and
    /// its ticket is dropped. The slot is treated as garbage.
    Discarded,
    /// The frame is abandoned after acquiring a slot but before the scene frame
    /// begins: the slot goes back to the swapchain with its contents and age, and the
    /// element damage is reported to the next `begin_frame`.
    Unused,
    /// `finish` fails after part of the scene was drawn; the app invalidates the
    /// scene and the scanout history is reset.
    FinishFailed,
    /// Drawn and finished, so the scene is committed, but the scanout buffer is
    /// never presented; the app resets the scanout ages.
    DrawnNotPresented,
    /// Presented, but the scene is invalidated before `commit_drawn` is called.
    InvalidatedBeforeCommit,
}

#[derive(Debug, Clone)]
struct FrameStep {
    changes: Vec<(usize, Option<Element>)>,
    invalidate: bool,
    outcome: Outcome,
}

fn element() -> impl Strategy<Value = Element> {
    (-4..W, -4..H, 0..8i32, 0..8i32, 1u16..200).prop_map(|(x, y, w, h, color)| Element {
        rect: Rect::new(Point::new(x, y), Size::new(w, h).unwrap()).unwrap(),
        color,
    })
}

fn outcome() -> impl Strategy<Value = Outcome> {
    prop_oneof![
        6 => Just(Outcome::Presented),
        1 => Just(Outcome::Discarded),
        1 => Just(Outcome::Unused),
        1 => Just(Outcome::FinishFailed),
        1 => Just(Outcome::DrawnNotPresented),
        1 => Just(Outcome::InvalidatedBeforeCommit),
    ]
}

fn frame_step() -> impl Strategy<Value = FrameStep> {
    (
        prop::collection::vec((0..ELEMENTS, prop::option::of(element())), 0..3),
        prop::bool::weighted(0.1),
        outcome(),
    )
        .prop_map(|(changes, invalidate, outcome)| FrameStep {
            changes,
            invalidate,
            outcome,
        })
}

fn run(slot_count: usize, steps: Vec<FrameStep>) -> Result<(), TestCaseError> {
    let full = output();
    let mut model = Model::default();
    let mut scene = Canvas::filled(GARBAGE);
    let mut history = SceneHistory::new();
    let mut swapchain = Swapchain::new(slot_count);
    let mut scanout_history = DamageRing::new(SCANOUT_HISTORY);
    // Whether the scene buffer's contents are unknown, so the next repair must be full.
    let mut scene_unknown = true;
    // Element damage not yet reported to a `begin_frame`.
    let mut pending_damage: Vec<PhysRect> = Vec::new();

    for step in steps {
        for (slot, element) in step.changes {
            pending_damage.extend(model.set(slot, element));
        }
        if step.invalidate {
            history.invalidate();
            scene = Canvas::filled(GARBAGE);
            scene_unknown = true;
        }

        let slot = swapchain.acquire();
        if matches!(step.outcome, Outcome::Unused) {
            swapchain.release_unused(slot);
            continue;
        }

        let element_damage = std::mem::take(&mut pending_damage);
        let (ticket, scene_repair) = history.begin_frame(&element_damage, full);
        if scene_unknown {
            prop_assert_eq!(&scene_repair, &Repair::Full(full));
        }
        // Until the ticket is committed, the scene buffer is not known to hold this frame.
        scene_unknown = true;
        let age_repair = scanout_history.repair(&element_damage, swapchain.age(slot), full);
        let encode = scanout_encode_damage(&scene_repair, &age_repair, full);

        match step.outcome {
            Outcome::Discarded => {
                drop(ticket);
                swapchain.discard(slot);
            }
            Outcome::Unused => unreachable!("an unused frame never begins"),
            Outcome::FinishFailed => {
                scene.paint(scene_repair.rects(), |_, _| GARBAGE);
                drop(ticket);
                swapchain.discard(slot);
                history.invalidate();
                scanout_history.clear();
            }
            Outcome::DrawnNotPresented => {
                scene.paint(scene_repair.rects(), |x, y| model.color_at(x, y));
                swapchain.encode(slot, &scene, encode.rects());
                scanout_history.push(scene_repair);
                history.commit_drawn(ticket);
                scene_unknown = false;
                swapchain.reset_ages();
                scanout_history.clear();
            }
            Outcome::Presented | Outcome::InvalidatedBeforeCommit => {
                scene.paint(scene_repair.rects(), |x, y| model.color_at(x, y));
                swapchain.encode(slot, &scene, encode.rects());
                scanout_history.push(scene_repair);
                let presented = swapchain.present(slot).clone();
                prop_assert_eq!(presented, model.full_redraw());
                if matches!(step.outcome, Outcome::InvalidatedBeforeCommit) {
                    history.invalidate();
                    scene = Canvas::filled(GARBAGE);
                } else {
                    scene_unknown = false;
                }
                history.commit_drawn(ticket);
            }
        }
    }
    Ok(())
}

proptest! {
    #[test]
    fn persistent_scene_plus_age_matches_full_redraw(
        slot_count in 1usize..=6,
        steps in prop::collection::vec(frame_step(), 1..40),
    ) {
        run(slot_count, steps)?;
    }
}
