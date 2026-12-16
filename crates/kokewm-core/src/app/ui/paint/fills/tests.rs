// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: the decorations' fill caches (G6): what a frame draws of a node's fill, the redraws
//! asked for when its content changes (a hover, a size, an animated fill's time), the
//! textures made after the frame, and the caches let go (a window gone, a node unseen, a
//! shader refused, a device rebuilt).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use koke_render::{UserDrawKey, UserFillDraw, UserVertex};
use koke_resource::census::Census;
use koke_time::MonoTime;
use koke_ui::NodeId;

use super::{
    ASK_WAITING, FILL_BYTES, FillStore, FillWant, FillsQueued, UI_FILL_TEXTURES, UNSEEN, UiFills,
};
use crate::input::OutputId;
use crate::wm::WindowId;

/// A renderer's generation as the fills see it: textures are numbers.
#[derive(Default)]
struct Store {
    generation: u32,
    next: u32,
    held: BTreeSet<(u32, u32)>,
    pending: RefCell<Vec<((u32, u32), UserFillDraw)>>,
    cancelled: Vec<(u32, u32)>,
    ready: bool,
    /// Each texture's size.
    sizes: BTreeMap<(u32, u32), (u32, u32)>,
}

impl Store {
    fn ready() -> Self {
        Self {
            ready: true,
            ..Self::default()
        }
    }

    /// The submission of a frame drew every queued redraw.
    fn draw_all(&mut self) -> Vec<UserFillDraw> {
        self.pending
            .borrow_mut()
            .drain(..)
            .map(|(_, d)| d)
            .collect()
    }

    /// The submission of a frame drew the first `budget` queued redraws (the common budget's
    /// user draws of a frame), the others left waiting.
    fn draw_up_to(&mut self, budget: usize) {
        let mut pending = self.pending.borrow_mut();
        let drawn = budget.min(pending.len());
        pending.drain(..drawn);
    }

    /// The submission of a frame drew the queued redraw of `texture` alone.
    fn draw_one(&mut self, texture: (u32, u32)) {
        self.pending.borrow_mut().retain(|(t, _)| *t != texture);
    }

    /// The device was rebuilt: no texture of before draws.
    fn rebuild(&mut self) {
        self.generation += 1;
        self.held.clear();
        self.pending.borrow_mut().clear();
    }
}

impl FillStore for Store {
    type Texture = (u32, u32);

    fn holds_fill(&self, texture: &(u32, u32)) -> bool {
        self.held.contains(texture)
    }
    fn fill_pending(&self, texture: &(u32, u32)) -> bool {
        self.pending.borrow().iter().any(|(t, _)| t == texture)
    }
    fn fill_pipeline_ready(&self, _: &UserDrawKey) -> bool {
        self.ready
    }
    fn create_fill(&mut self, size: (u32, u32)) -> Result<(u32, u32), String> {
        self.next += 1;
        let texture = (self.generation, self.next);
        self.held.insert(texture);
        self.sizes.insert(texture, size);
        Ok(texture)
    }
    fn queue_fill(&mut self, texture: &(u32, u32), draw: UserFillDraw) -> Result<(), String> {
        let mut pending = self.pending.borrow_mut();
        pending.retain(|(t, _)| t != texture);
        pending.push((*texture, draw));
        Ok(())
    }
    fn cancel_fill(&mut self, texture: &(u32, u32)) {
        self.pending.borrow_mut().retain(|(t, _)| t != texture);
        self.cancelled.push(*texture);
    }
}

/// The output the node shows on, and another one.
const OUT: OutputId = OutputId(1);
const OTHER: OutputId = OutputId(2);

fn at(ms: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_millis(ms))
}

fn want(state: u32) -> FillWant {
    FillWant {
        window: WindowId::from_parts(1, 0),
        node: NodeId(7),
        key: [3; 32],
        pipeline: UserDrawKey {
            shader: [9; 32],
            vertex: UserVertex::Plane,
        },
        backdrop: false,
        params: vec![0.5],
        animated: false,
        physical: (40, 20),
        logical: (20.0, 10.0),
        scale: 2.0,
        state,
        now: at(1_000),
        output: OUT,
    }
}

/// A frame paints `want`, then the fills queue what it asked: what it drew.
fn frame(
    fills: &mut UiFills<(u32, u32)>,
    store: &mut Store,
    want: &FillWant,
) -> Option<super::FillShown<(u32, u32)>> {
    let shown = fills.shown(want, store);
    fills.queue(want.output, store);
    shown
}

/// A node's first frame draws nothing and asks for the texture; it is made after the frame
/// with its redraw queued (the outputs draw again), and the next frame draws it, its commit
/// fresh while the redraw waits and steady once drawn.
#[test]
fn a_first_frame_makes_the_texture_and_the_next_draws_it() {
    let census = Census::default();
    let mut fills = UiFills::new(&census);
    let mut store = Store::ready();
    assert!(fills.shown(&want(0), &store).is_none());
    let queued = fills.queue(OUT, &mut store);
    assert_eq!(queued.queued, 1);
    assert!(queued.redraw, "a texture was made");
    assert_eq!(census.snapshot().count(UI_FILL_TEXTURES), 1);
    assert_eq!(census.snapshot().bytes(UI_FILL_TEXTURES), 40 * 20 * 8);

    let waiting = frame(&mut fills, &mut store, &want(0)).expect("the texture");
    assert_eq!(waiting.size, (40, 20));
    assert!(waiting.live.is_none());
    let drawn = store.draw_all();
    assert_eq!(drawn.len(), 1);
    assert_eq!(drawn[0].size, [40.0, 20.0, 20.0, 10.0]);
    assert_eq!(
        (drawn[0].scale, drawn[0].time, drawn[0].state),
        (2.0, 0.0, 0)
    );
    assert_eq!(drawn[0].values.get()[0], 0.5);

    let a = frame(&mut fills, &mut store, &want(0)).unwrap();
    let b = frame(&mut fills, &mut store, &want(0)).unwrap();
    assert_ne!(a.commit, waiting.commit, "it was waiting");
    assert_eq!(a.commit, b.commit, "the same content: steady");
    assert!(store.pending.borrow().is_empty(), "nothing asked again");
}

/// A state change (hover: bit 0) asks for the redraw with the new state word and a fresh
/// commit; the texture stays (no new one).
#[test]
fn a_hover_asks_for_a_redraw_of_the_same_texture() {
    let census = Census::default();
    let mut fills = UiFills::new(&census);
    let mut store = Store::ready();
    frame(&mut fills, &mut store, &want(0));
    store.draw_all();
    let before = frame(&mut fills, &mut store, &want(0)).unwrap();
    let hovered = frame(&mut fills, &mut store, &want(1)).unwrap();
    assert_eq!(hovered.texture, before.texture);
    assert_ne!(hovered.commit, before.commit);
    let drawn = store.draw_all();
    assert_eq!(drawn.len(), 1);
    assert_eq!(drawn[0].state, 1);
}

/// A new physical size makes a new texture (the old one shown until it is up); an animated
/// fill asks for a redraw every frame with its time since the node showed, and keeps the
/// outputs drawing.
#[test]
fn a_new_size_makes_a_texture_and_an_animated_fill_moves_its_time() {
    let census = Census::default();
    let mut fills = UiFills::new(&census);
    let mut store = Store::ready();
    frame(&mut fills, &mut store, &want(0));
    store.draw_all();
    let old = frame(&mut fills, &mut store, &want(0)).unwrap();
    let wider = FillWant {
        physical: (60, 20),
        ..want(0)
    };
    let shown = frame(&mut fills, &mut store, &wider).unwrap();
    assert_eq!(
        shown.texture, old.texture,
        "the old one until the new is up"
    );
    let next = frame(&mut fills, &mut store, &wider).unwrap();
    assert_ne!(next.texture, old.texture);
    assert_eq!(next.size, (60, 20));
    assert_eq!(
        census.snapshot().count(UI_FILL_TEXTURES),
        1,
        "the old one let go"
    );

    let animated = |ms| FillWant {
        animated: true,
        now: at(ms),
        ..want(0)
    };
    let mut fills = UiFills::new(&census);
    let mut store = Store::ready();
    fills.shown(&animated(1_000), &store);
    fills.queue(OUT, &mut store);
    store.draw_all();
    fills.shown(&animated(1_500), &store);
    let queued = fills.queue(OUT, &mut store);
    assert!(queued.redraw, "an animated fill keeps the outputs drawing");
    let drawn = store.draw_all();
    assert_eq!(drawn[0].time, 0.5, "seconds since the node showed");
}

/// A fill that reads the backdrop is not cached: once its texture is up, every frame draws
/// it now (its piece's draw) with a fresh commit, and nothing is queued.
#[test]
fn a_fill_that_reads_the_backdrop_is_drawn_by_every_frame() {
    let census = Census::default();
    let mut fills = UiFills::new(&census);
    let mut store = Store::ready();
    let live = FillWant {
        backdrop: true,
        ..want(0)
    };
    assert!(frame(&mut fills, &mut store, &live).is_none());
    let a = frame(&mut fills, &mut store, &live).unwrap();
    let b = frame(&mut fills, &mut store, &live).unwrap();
    assert!(a.live.is_some() && b.live.is_some());
    assert_ne!(a.commit, b.commit);
    assert!(store.pending.borrow().is_empty());
}

/// A redraw the budget left waiting keeps the commit fresh and asks for frames while its
/// pipeline is ready; not while it is not (no frames for nothing).
#[test]
fn a_waiting_redraw_asks_for_frames_while_its_pipeline_is_ready() {
    let census = Census::default();
    let mut fills = UiFills::new(&census);
    let mut store = Store::default();
    frame(&mut fills, &mut store, &want(0));
    fills.shown(&want(0), &store);
    assert!(!fills.queue(OUT, &mut store).redraw, "no pipeline yet");
    store.ready = true;
    let a = fills.shown(&want(0), &store).unwrap();
    assert!(fills.queue(OUT, &mut store).redraw);
    let b = fills.shown(&want(0), &store).unwrap();
    assert_ne!(a.commit, b.commit);
}

/// The caches go when their window goes, when a frame finds the shader not drawable, and
/// when no frame painted them for `UNSEEN` frames, their queued redraws taken back; after a
/// device rebuild a node's texture is made again (and redrawn) at its next frame.
#[test]
fn caches_go_with_their_window_unseen_or_refused_and_come_back_after_a_rebuild() {
    let census = Census::default();
    let mut fills = UiFills::new(&census);
    let mut store = Store::ready();
    frame(&mut fills, &mut store, &want(0));
    fills.forget_window(WindowId::from_parts(1, 0));
    assert_eq!(
        (fills.len(), census.snapshot().count(UI_FILL_TEXTURES)),
        (0, 0)
    );
    fills.queue(OUT, &mut store);
    assert_eq!(store.cancelled.len(), 1, "its queued redraw taken back");

    frame(&mut fills, &mut store, &want(0));
    fills.not_shown(WindowId::from_parts(1, 0), NodeId(7));
    assert_eq!(fills.len(), 0);

    frame(&mut fills, &mut store, &want(0));
    for _ in 0..UNSEEN {
        fills.queue(OUT, &mut store);
    }
    assert_eq!(fills.len(), 0, "unseen");

    frame(&mut fills, &mut store, &want(0));
    store.draw_all();
    store.rebuild();
    assert!(fills.shown(&want(0), &store).is_none(), "of the old device");
    let queued = fills.queue(OUT, &mut store);
    assert_eq!(queued.queued, 1, "made and redrawn again");
    assert_eq!(census.snapshot().count(UI_FILL_TEXTURES), 1);
}

/// G6's trial hookup: the shaders the last painted frame drew (their trials learn of the
/// frame's submission), and a shader the trials refuse (quarantined) lets go of every cache
/// that draws it.
#[test]
fn the_painted_shaders_are_told_and_a_refused_one_lets_go_of_its_caches() {
    let census = Census::default();
    let mut fills = UiFills::new(&census);
    let mut store = Store::ready();
    let other = FillWant {
        node: NodeId(8),
        key: [4; 32],
        ..want(0)
    };
    fills.shown(&want(0), &store);
    fills.shown(&other, &store);
    let painted: Vec<[u8; 32]> = fills
        .painted_shaders()
        .into_iter()
        .map(|(k, _)| k)
        .collect();
    assert_eq!(painted, vec![[3; 32], [4; 32]]);
    fills.queue(OUT, &mut store);
    assert!(
        fills.painted_shaders().is_empty(),
        "a new frame painted none yet"
    );
    fills.forget_shader([4; 32]);
    assert_eq!(fills.shaders(), vec![[3; 32]]);
}

/// The verifier's (G6, J-7426): a node on an output that draws no frame keeps its cache
/// however many frames the other outputs draw, so that its output's next frame draws it at
/// once (no frame without its fill).
#[test]
fn a_node_on_an_idle_output_keeps_its_cache_while_other_outputs_draw() {
    let census = Census::default();
    let mut fills = UiFills::new(&census);
    let mut store = Store::ready();
    frame(&mut fills, &mut store, &want(0));
    store.draw_all();
    frame(&mut fills, &mut store, &want(0));
    for _ in 0..UNSEEN {
        fills.queue(OTHER, &mut store);
    }
    assert!(
        fills.shown(&want(0), &store).is_some(),
        "the cache stays while its output draws nothing"
    );
}

/// The verifier's (G6, J-7427): the node's logical size is an input of the shader
/// (`koke_size.zw`, `v_local`): a new one within the same physical size redraws.
#[test]
fn a_new_logical_size_within_the_same_physical_size_redraws() {
    let census = Census::default();
    let mut fills = UiFills::new(&census);
    let mut store = Store::ready();
    frame(&mut fills, &mut store, &want(0));
    store.draw_all();
    frame(&mut fills, &mut store, &want(0));
    let shifted = FillWant {
        logical: (20.4, 10.0),
        ..want(0)
    };
    frame(&mut fills, &mut store, &shifted);
    let drawn = store.draw_all();
    assert_eq!(drawn.len(), 1, "redrawn");
    assert_eq!(drawn[0].size, [40.0, 20.0, 20.4, 10.0]);
}

/// The verifier's (G6, J-7428): an animated fill's time is the seconds since its node became
/// visible (m7-plan 4.7): a frame of its output without the node, and the time starts again
/// when it shows again.
#[test]
fn an_animated_fill_s_time_restarts_when_its_node_shows_again() {
    let census = Census::default();
    let mut fills = UiFills::new(&census);
    let mut store = Store::ready();
    let animated = |ms| FillWant {
        animated: true,
        now: at(ms),
        ..want(0)
    };
    for ms in [1_000, 1_500] {
        fills.shown(&animated(ms), &store);
        fills.queue(OUT, &mut store);
        store.draw_all();
    }
    fills.queue(OUT, &mut store);
    fills.shown(&animated(3_000), &store);
    fills.queue(OUT, &mut store);
    let drawn = store.draw_all();
    assert_eq!(drawn.len(), 1);
    assert_eq!(drawn[0].time, 0.0, "the node showed again at 3 s");
}

/// J-7430 (CP-M7-5): a node on two outputs of different scales keeps a cache for each scale
/// under its (window, node): once both are drawn, the frames of either output draw their own
/// scale's picture, and neither redraws nor asks for another frame.
#[test]
fn a_node_on_two_outputs_of_different_scales_keeps_a_cache_for_each() {
    let census = Census::default();
    let mut fills = UiFills::new(&census);
    let mut store = Store::ready();
    let two = want(0);
    let one = FillWant {
        physical: (20, 10),
        scale: 1.0,
        output: OTHER,
        ..want(0)
    };
    for _ in 0..2 {
        frame(&mut fills, &mut store, &two);
        frame(&mut fills, &mut store, &one);
        store.draw_all();
    }
    for _ in 0..5 {
        let a = fills.shown(&two, &store).expect("its cache");
        let on_two = fills.queue(OUT, &mut store);
        let b = fills.shown(&one, &store).expect("its cache");
        let on_one = fills.queue(OTHER, &mut store);
        assert_eq!(
            (a.size, b.size),
            ((40, 20), (20, 10)),
            "each its own picture"
        );
        assert_eq!(
            (on_two, on_one),
            (FillsQueued::default(), FillsQueued::default()),
            "no redraw, no frame asked"
        );
    }
    assert_eq!(census.snapshot().count(UI_FILL_TEXTURES), 2);
    fills.not_shown(WindowId::from_parts(1, 0), NodeId(7));
    assert_eq!(fills.len(), 0, "a node not shown lets go of every scale's");
}

/// J-7429 (CP-M7-5): a fill that reads the backdrop keeps drawing through a continuous resize
/// (no frame without it): its texture has room to grow, and a frame that outgrows it draws as
/// much as it holds (the picture stretched for that frame) while a larger one is made.
#[test]
fn a_backdrop_fill_keeps_drawing_through_a_continuous_resize() {
    let census = Census::default();
    let mut fills = UiFills::new(&census);
    let mut store = Store::ready();
    let live = |w: u32| FillWant {
        backdrop: true,
        physical: (w, 20),
        logical: (w as f32 / 2.0, 10.0),
        ..want(0)
    };
    assert!(
        frame(&mut fills, &mut store, &live(40)).is_none(),
        "no texture yet"
    );
    for w in 41..400 {
        let shown = frame(&mut fills, &mut store, &live(w)).expect("drawn in every frame");
        let draw = shown.live.expect("drawn by its frame");
        let room = store.sizes[&shown.texture];
        let drawn = draw.physical().expect("a size");
        assert_eq!(shown.size, drawn, "it shows what it draws");
        assert!(drawn.0 <= room.0 && drawn.1 <= room.1, "within its texture");
        assert_eq!(
            drawn,
            (w.min(room.0), 20),
            "the new size, or as much as the old texture holds"
        );
    }
    assert!(
        store.next < 20,
        "a texture made now and then, not every frame: {}",
        store.next
    );
}

/// AU-8: the caches' textures take at most [`FILL_BYTES`] together: a new one past it lets go
/// of the texture of a cache no frame painted since (the oldest first); one that still does not
/// fit beside those this frame paints is not made, and its node draws nothing.
#[test]
fn the_caches_textures_stay_within_their_cap() {
    let census = Census::default();
    let mut fills = UiFills::new(&census);
    let mut store = Store::ready();
    let big = |window: u32| FillWant {
        window: WindowId::from_parts(window, 0),
        physical: (6000, 3000),
        logical: (3000.0, 1500.0),
        ..want(0)
    };
    // Two of 6000 x 3000 px (8 bytes each) do not fit together.
    let (a, b) = (big(1), big(2));
    frame(&mut fills, &mut store, &a);
    let a_texture = frame(&mut fills, &mut store, &a)
        .expect("A's cache")
        .texture;
    frame(&mut fills, &mut store, &b);
    assert!(store.cancelled.contains(&a_texture), "A's texture went");
    assert!(frame(&mut fills, &mut store, &b).is_some(), "B's is made");
    assert!(census.snapshot().bytes(UI_FILL_TEXTURES) <= FILL_BYTES);
    // Both in one frame: A's does not fit beside B's, which this frame paints.
    let made = store.next;
    assert!(fills.shown(&a, &store).is_none());
    assert!(fills.shown(&b, &store).is_some());
    fills.queue(OUT, &mut store);
    assert_eq!(store.next, made, "no texture past the cap");
    assert!(census.snapshot().bytes(UI_FILL_TEXTURES) <= FILL_BYTES);
}

/// AU-8 with J-7430 (CP-M7-5 verify, J-7555): the cap never trades the caches two outputs show
/// back and forth. The one each output's frames paint keeps its texture; the one that does not
/// fit beside it is not made. No texture is made, and no frame asked, at every frame.
#[test]
fn the_cap_does_not_trade_the_caches_two_outputs_show() {
    let census = Census::default();
    let mut fills = UiFills::new(&census);
    let mut store = Store::ready();
    let big = |window: u32, output: OutputId| FillWant {
        window: WindowId::from_parts(window, 0),
        physical: (6000, 3000),
        logical: (3000.0, 1500.0),
        output,
        ..want(0)
    };
    let (a, b) = (big(1, OUT), big(2, OTHER));
    for _ in 0..3 {
        frame(&mut fills, &mut store, &a);
        frame(&mut fills, &mut store, &b);
        store.draw_all();
    }
    let made = store.next;
    for _ in 0..10 {
        assert!(fills.shown(&a, &store).is_some(), "A's cache stays");
        let on_a = fills.queue(OUT, &mut store);
        assert!(fills.shown(&b, &store).is_none(), "B's does not fit");
        let on_b = fills.queue(OTHER, &mut store);
        store.draw_all();
        assert_eq!(
            (on_a, on_b),
            (FillsQueued::default(), FillsQueued::default()),
            "no texture made, no frame asked"
        );
    }
    assert_eq!(store.next, made, "no texture made at every frame");
    assert!(census.snapshot().bytes(UI_FILL_TEXTURES) <= FILL_BYTES);
}

/// AU-8 (CP-M7-5 verify, J-7556): a texture larger than the cap alone is never made, and its
/// ask lets go of no other cache's texture.
#[test]
fn a_texture_past_the_cap_alone_lets_go_of_nothing() {
    let census = Census::default();
    let mut fills = UiFills::new(&census);
    let mut store = Store::ready();
    let small = want(0);
    frame(&mut fills, &mut store, &small);
    let texture = frame(&mut fills, &mut store, &small)
        .expect("its cache")
        .texture;
    let huge = FillWant {
        window: WindowId::from_parts(2, 0),
        physical: (8000, 6000),
        logical: (4000.0, 3000.0),
        ..want(0)
    };
    let made = store.next;
    for _ in 0..3 {
        assert!(frame(&mut fills, &mut store, &huge).is_none());
    }
    assert_eq!(store.next, made, "never made");
    assert!(
        !store.cancelled.contains(&texture),
        "the other cache keeps its texture"
    );
}

/// A change of the node's params (a reload's, or the policy's new values) is a change of its
/// content: a redraw of the same texture with the new values and a fresh commit; no texture
/// is made.
#[test]
fn a_params_change_redraws_into_the_same_texture() {
    let census = Census::default();
    let mut fills = UiFills::new(&census);
    let mut store = Store::ready();
    frame(&mut fills, &mut store, &want(0));
    store.draw_all();
    let before = frame(&mut fills, &mut store, &want(0)).unwrap();
    let changed = FillWant {
        params: vec![0.75, 0.125],
        ..want(0)
    };
    let after = frame(&mut fills, &mut store, &changed).unwrap();
    assert_eq!(after.texture, before.texture, "the same texture");
    assert_ne!(after.commit, before.commit, "composited again");
    let drawn = store.draw_all();
    assert_eq!(drawn.len(), 1);
    assert_eq!(drawn[0].values.get()[..2], [0.75, 0.125]);
    assert_eq!(census.snapshot().count(UI_FILL_TEXTURES), 1, "none made");
    let steady = frame(&mut fills, &mut store, &changed).unwrap();
    assert!(store.pending.borrow().is_empty(), "nothing asked again");
    assert_ne!(steady.commit, after.commit, "it was waiting");
}

/// Two nodes of one window a shader fills keep their own caches: a texture each, a hover of
/// one redraws that one alone, and one node gone lets go of its cache only.
#[test]
fn two_nodes_of_a_window_keep_their_own_caches() {
    let census = Census::default();
    let mut fills = UiFills::new(&census);
    let mut store = Store::ready();
    let second = |state| FillWant {
        node: NodeId(8),
        physical: (30, 10),
        logical: (15.0, 5.0),
        ..want(state)
    };
    let paint = |fills: &mut UiFills<(u32, u32)>, store: &mut Store, a: u32, b: u32| {
        let first = fills.shown(&want(a), store);
        let other = fills.shown(&second(b), store);
        fills.queue(OUT, store);
        (first, other)
    };
    paint(&mut fills, &mut store, 0, 0);
    assert_eq!(census.snapshot().count(UI_FILL_TEXTURES), 2, "one each");
    assert_eq!(store.draw_all().len(), 2);
    let (first, other) = paint(&mut fills, &mut store, 0, 0);
    let (first, other) = (first.unwrap(), other.unwrap());
    assert_ne!(first.texture, other.texture);
    assert_eq!((first.size, other.size), ((40, 20), (30, 10)));
    let (hovered, still) = paint(&mut fills, &mut store, 1, 0);
    let (hovered, still) = (hovered.unwrap(), still.unwrap());
    assert_ne!(hovered.commit, first.commit);
    assert_eq!(still.commit, other.commit, "the other is steady");
    let drawn = store.draw_all();
    assert_eq!(drawn.len(), 1, "the hovered node alone");
    assert_eq!((drawn[0].state, drawn[0].size[0]), (1, 40.0));
    fills.not_shown(WindowId::from_parts(1, 0), NodeId(8));
    assert_eq!(fills.len(), 1);
    assert_eq!(census.snapshot().count(UI_FILL_TEXTURES), 1);
    let kept = frame(&mut fills, &mut store, &want(1)).unwrap();
    assert_eq!(kept.texture, first.texture, "the first keeps its own");
}

/// J-7561: a redraw the common budget always refuses (the store never draws it) asks for
/// [`ASK_WAITING`] frames, then for none on its own; it asks again when its content changes
/// (a hover), when its pipeline comes back (not ready, then ready: a reload), and when another
/// waiting redraw draws (room in the budget).
#[test]
fn a_redraw_the_budget_always_refuses_stops_asking_for_frames() {
    let census = Census::default();
    let mut fills = UiFills::new(&census);
    let mut store = Store::ready();
    let asks = |fills: &mut UiFills<(u32, u32)>, store: &mut Store, want: &FillWant| {
        fills.shown(want, store);
        fills.queue(want.output, store).redraw
    };
    assert!(frame(&mut fills, &mut store, &want(0)).is_none());
    for n in 1..=ASK_WAITING {
        assert!(asks(&mut fills, &mut store, &want(0)), "frame {n} asks");
    }
    for n in 0..10 {
        assert!(
            !asks(&mut fills, &mut store, &want(0)),
            "frame {n} past the asks"
        );
    }
    assert_eq!(store.pending.borrow().len(), 1, "the redraw still waits");

    // Its content changes: the new redraw is queued and asks for a frame (CXR1-1), then waits
    // and asks again.
    assert!(
        asks(&mut fills, &mut store, &want(1)),
        "the new redraw queued"
    );
    assert!(asks(&mut fills, &mut store, &want(1)));
    for _ in 0..ASK_WAITING {
        asks(&mut fills, &mut store, &want(1));
    }
    assert!(!asks(&mut fills, &mut store, &want(1)));

    // A reload: the pipeline is not ready, then ready again.
    store.ready = false;
    assert!(!asks(&mut fills, &mut store, &want(1)));
    store.ready = true;
    assert!(
        asks(&mut fills, &mut store, &want(1)),
        "the pipeline is back"
    );
    for _ in 0..ASK_WAITING {
        asks(&mut fills, &mut store, &want(1));
    }
    assert!(!asks(&mut fills, &mut store, &want(1)));

    // Another node's waiting redraw draws: room in the budget.
    let other = FillWant {
        node: NodeId(8),
        ..want(1)
    };
    let both = |fills: &mut UiFills<(u32, u32)>, store: &mut Store| {
        fills.shown(&want(1), store);
        fills.shown(&other, store);
        fills.queue(OUT, store).redraw
    };
    both(&mut fills, &mut store);
    for _ in 0..=ASK_WAITING {
        both(&mut fills, &mut store);
    }
    assert!(!both(&mut fills, &mut store), "both past their asks");
    let other_texture = store
        .pending
        .borrow()
        .iter()
        .map(|(t, _)| *t)
        .max()
        .expect("the other's redraw waits");
    store.draw_one(other_texture);
    assert!(both(&mut fills, &mut store), "room: the first asks again");
}

/// CXR1-1: more cached fills change their content in one frame than its submission draws (the
/// common budget's 8): each queued change asks for a frame, so that the frames the fills ask
/// for alone draw every one of them.
#[test]
fn more_content_changes_than_a_submission_draws_are_all_drawn_by_the_frames_they_ask_for() {
    const BUDGET: usize = 8;
    const NODES: u32 = 9;
    let census = Census::default();
    let mut fills = UiFills::new(&census);
    let mut store = Store::ready();
    let paint = |fills: &mut UiFills<(u32, u32)>, store: &mut Store, state: u32| {
        for n in 0..NODES {
            let want = FillWant {
                node: NodeId(10 + n),
                ..want(state)
            };
            fills.shown(&want, store);
        }
        fills.queue(OUT, store).redraw
    };
    paint(&mut fills, &mut store, 0);
    store.draw_all();
    assert!(!paint(&mut fills, &mut store, 0), "steady");
    assert!(store.pending.borrow().is_empty());

    let mut asks = paint(&mut fills, &mut store, 1);
    store.draw_up_to(BUDGET);
    let mut frames = 0;
    while asks {
        frames += 1;
        assert!(frames < 10, "the frames asked for end");
        asks = paint(&mut fills, &mut store, 1);
        store.draw_up_to(BUDGET);
    }
    assert_eq!(
        store.pending.borrow().len(),
        0,
        "every changed fill drew by the frames it asked for"
    );
}
