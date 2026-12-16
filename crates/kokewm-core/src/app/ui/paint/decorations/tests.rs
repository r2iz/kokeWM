// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m6-plan U4 → U5, 4.9, 4.11, 4.12; J-4140, J-4141, J-4249) of the draw path's side of
//! the decorations, with the real text worker (the bundled test fonts only) and the text
//! cache's fake generation: a published revision's title drawn once a loop took it up, the
//! ids and texts of gone nodes, unmapped windows and gone outputs let go, a declared image
//! drawn once a loop took it up, the emergency frame's share of the draw operations, a
//! layout's estimate asking for its shape and saying to lay out again, a hundred device
//! losses of ten windows on outputs of two scales, and a lost-unproven end.

use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::Duration;

use koke_geom::{Point, Scale120};
use koke_policy::contract::DeclareImage;
use koke_resource::census::Census;
use koke_ui::{
    Combination, FixedAdvance, FontFamily, LayoutInput, PointerState, Selection, TextMeasure,
    TextRun, Tree, WindowFacts, WindowSize, layout,
};

use super::{UiPaint, UiShows};
use crate::app::policy::images::{ImageBudget, ImageKey, ImageStore};
use crate::app::ui::paint::images::{ImageCopy, UI_IMAGE_TEXTURES};
use crate::app::ui::paint::testing::{decoration, decoration_for, decoration_with_font};
use crate::app::ui::revision::UiSceneRevision;
use crate::app::ui::text_cache::testing::{FakeGeneration, FakeTexture, library, window};
use crate::app::ui::text_cache::worker::loop_wake;
use crate::app::ui::text_cache::{TextCacheLimits, UI_TEXT_TEXTURES, UiTextureStore};
use crate::elements::ui::{UiOps, UiPiece, UiPlace};
use crate::input::OutputId;
use crate::wm::WindowId;

type Images = ImageStore<ImageCopy<FakeTexture>>;

fn image(seed: u8) -> DeclareImage {
    let rgba = vec![seed; 4 * 4 * 4];
    DeclareImage {
        key: ImageKey::of(4, 4, 120, &rgba).as_bytes().to_vec(),
        width: 4,
        height: 4,
        scale120: 120,
        rgba,
    }
}

/// The paint, the image store and the census of a test.
struct Rig {
    paint: UiPaint<FakeTexture>,
    images: Images,
    census: Census,
}

impl Rig {
    fn new() -> Self {
        Self::with_text_limits(TextCacheLimits::default())
    }

    fn with_text_limits(limits: TextCacheLimits) -> Self {
        let census = Census::default();
        Self {
            paint: UiPaint::with_text_limits(&census, library(), limits),
            images: ImageStore::new(&census, ImageBudget::PLAN),
            census,
        }
    }

    fn place(w: WindowId, wire: u32) -> UiPlace {
        UiPlace {
            window: w,
            origin: Point::new(10.0, 20.0),
            scale: Scale120::from_wire(wire).expect("a scale"),
        }
    }

    /// `w`'s pieces on output `output` of scale `wire`.
    fn pieces(
        &mut self,
        w: WindowId,
        output: u32,
        wire: u32,
        generation: &FakeGeneration,
    ) -> Vec<UiPiece<FakeTexture>> {
        self.paint
            .pieces(
                w,
                &Self::place(w, wire),
                OutputId(output),
                generation,
                &mut self.images,
                &mut UiOps::per_frame(),
                None,
            )
            .expect("drawn")
    }

    /// Loops (drawing `w` on each output of `outputs` before each) until a loop draws
    /// nothing new and nothing is asked or waited for (up to 10 s).
    fn settle(&mut self, w: &[WindowId], outputs: &[(u32, u32)], generation: &mut FakeGeneration) {
        for _ in 0..10_000 {
            for &window in w {
                for &(output, wire) in outputs {
                    self.pieces(window, output, wire, generation);
                }
            }
            let ran = self.paint.run(generation, &mut self.images);
            let accounts = self.paint.service().accounts();
            let idle = accounts.is_none_or(|a| a.requests.count == 0 && a.results.count == 0);
            if !ran.drawn && ran.asked == 0 && idle && self.paint.texts().usage().uploading == 0 {
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("the decorations did not settle");
    }
}

fn planes(pieces: &[UiPiece<FakeTexture>]) -> Vec<&FakeTexture> {
    pieces
        .iter()
        .filter_map(|p| match p {
            UiPiece::Plane { texture, .. } => Some(texture),
            _ => None,
        })
        .collect()
}

#[test]
fn a_published_revision_draws_its_title_once_a_loop_took_it_up() {
    let mut rig = Rig::new();
    let mut generation = FakeGeneration::default();
    let w = window(1);
    assert!(
        rig.paint
            .pieces(
                w,
                &Rig::place(w, 120),
                OutputId(1),
                &generation,
                &mut rig.images,
                &mut UiOps::per_frame(),
                None,
            )
            .is_none(),
        "nothing published"
    );
    rig.paint
        .published(w, Some(UiShows::Decoration(decoration("kokeWM", None))));
    assert_eq!(rig.paint.insets(w).map(|i| i.top), Some(28));
    let first = rig.pieces(w, 1, 120, &generation);
    assert!(planes(&first).is_empty(), "the title is not up yet");
    assert!(!first.is_empty(), "the bar is drawn at once");
    assert!(
        !rig.paint.service().started(),
        "the worker starts at the loop"
    );
    let ran = rig.paint.run(&mut generation, &mut rig.images);
    assert_eq!(ran.asked, 1, "the title is asked for");
    rig.settle(&[w], &[(1, 120)], &mut generation);
    let drawn = rig.pieces(w, 1, 120, &generation);
    assert_eq!(planes(&drawn).len(), 1, "the title's band");
    assert!(planes(&drawn).iter().all(|t| generation.holds(t)));
    assert_eq!(rig.census.snapshot().count(UI_TEXT_TEXTURES), 1);
}

/// A loop that took a raster up says so (the outputs draw again); one that took nothing up
/// does not.
#[test]
fn a_loop_says_when_something_new_can_be_drawn() {
    let mut rig = Rig::new();
    let mut generation = FakeGeneration::default();
    let w = window(1);
    rig.paint
        .published(w, Some(UiShows::Decoration(decoration("kokeWM", None))));
    rig.pieces(w, 1, 120, &generation);
    let mut drawn = false;
    for _ in 0..10_000 {
        rig.pieces(w, 1, 120, &generation);
        if rig.paint.run(&mut generation, &mut rig.images).drawn {
            drawn = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(drawn, "the title's raster went up");
    rig.pieces(w, 1, 120, &generation);
    assert!(!rig.paint.run(&mut generation, &mut rig.images).drawn);
}

/// 4.12 (J-4147, J-4249): a new revision keeps the ids and texts of the nodes it keeps, and
/// lets go of those of the nodes it no longer has; an unmap lets go of all of the window's
/// (another window's stay), and so does publishing nothing (a window now bare).
#[test]
fn gone_nodes_and_windows_let_go_of_their_ids_and_texts() {
    let mut rig = Rig::new();
    let mut generation = FakeGeneration::default();
    let (one, two) = (window(1), window(2));
    for w in [one, two] {
        rig.paint
            .published(w, Some(UiShows::Decoration(decoration("kokeWM", None))));
    }
    rig.settle(&[one, two], &[(1, 120)], &mut generation);
    let ids = rig.paint.ids_len();
    assert_eq!(rig.paint.texts().usage().holders, 2);

    let without_title = {
        let revision = decoration("kokeWM", None);
        let mut decoration = revision.tree().decoration().clone();
        let bar = &mut decoration.root.children[0];
        bar.children.clear();
        let tree = Arc::new(Tree::new(decoration).expect("a tree"));
        let selection = Selection::new(&tree, Combination(0), &PointerState::default());
        let facts = WindowFacts::default();
        let input = LayoutInput::new(
            &tree,
            &selection,
            &facts,
            WindowSize {
                width: 300,
                height: 100,
            },
            &FixedAdvance::default(),
        );
        let laid = layout(&input);
        UiSceneRevision::new(tree, selection, laid, &facts)
    };
    rig.paint
        .published(one, Some(UiShows::Decoration(without_title)));
    assert_eq!(
        rig.paint.texts().usage().holders,
        1,
        "window 1's title went"
    );
    assert!(rig.paint.ids_len() < ids, "and its ids");
    let kept = rig.paint.ids_len();

    rig.paint.forget_window(two);
    assert_eq!(rig.paint.texts().usage().holders, 0);
    assert!(rig.paint.ids_len() < kept);
    assert!(rig.paint.insets(two).is_none());
    rig.paint.published(one, None);
    assert_eq!(rig.paint.ids_len(), 0);
    assert!(rig.paint.insets(one).is_none());
}

/// A window gone from the table without its unmap's call (`follow_windows`, the loop's net)
/// lets go of all of it, as the unmap would; the others stay.
#[test]
fn a_window_gone_from_the_table_lets_go_of_everything() {
    let mut rig = Rig::new();
    let mut generation = FakeGeneration::default();
    let (one, two) = (window(1), window(2));
    for w in [one, two] {
        rig.paint
            .published(w, Some(UiShows::Decoration(decoration("kokeWM", None))));
    }
    rig.settle(&[one, two], &[(1, 120)], &mut generation);
    rig.paint.follow_windows([two]);
    assert!(rig.paint.insets(one).is_none());
    assert!(rig.paint.insets(two).is_some());
    assert_eq!(rig.paint.texts().usage().holders, 1);
}

/// What the draw path draws of a window's current: a decoration's revision, the emergency
/// frame's when it has one, nothing for a bare window.
#[test]
fn a_shown_decoration_is_drawn_as_its_revision() {
    use crate::app::ui::entity::Shown;
    let revision = decoration("kokeWM", None);
    let decorated = Shown::Decorated {
        revision: revision.clone(),
        declared: None,
    };
    assert!(matches!(
        UiShows::of(&decorated, None),
        Some(UiShows::Decoration(r)) if r.id() == revision.id()
    ));
    assert!(UiShows::of(&Shown::Bare, Some(&revision)).is_none());
    assert!(UiShows::of(&Shown::Emergency, None).is_none());
    assert!(matches!(
        UiShows::of(&Shown::Emergency, Some(&revision)),
        Some(UiShows::Emergency(_))
    ));
}

/// An output that went lets go of the texts held on it; the other output's stay.
#[test]
fn an_output_that_went_lets_go_of_its_texts() {
    let mut rig = Rig::new();
    let mut generation = FakeGeneration::default();
    let w = window(1);
    rig.paint
        .published(w, Some(UiShows::Decoration(decoration("kokeWM", None))));
    rig.paint
        .follow_outputs([(OutputId(1), true), (OutputId(2), true)]);
    rig.settle(&[w], &[(1, 120), (2, 180)], &mut generation);
    assert_eq!(rig.paint.texts().usage().holders, 2);
    rig.paint.follow_outputs([(OutputId(1), true)]);
    assert_eq!(rig.paint.texts().usage().holders, 1);
    assert_eq!(planes(&rig.pieces(w, 1, 120, &generation)).len(), 1);
}

/// m6-plan 4.10, 4.11: a declared image is drawn once a loop took it up within the loop's
/// budget (drawing never uploads), and counted as the decorations' image copy.
#[test]
fn a_declared_image_is_drawn_once_a_loop_took_it_up() {
    let mut rig = Rig::new();
    let mut generation = FakeGeneration::default();
    let declared = image(5);
    rig.images.declare(declared.clone()).expect("declared");
    let w = window(1);
    rig.paint.published(
        w,
        Some(UiShows::Decoration(decoration("", Some(&declared.key)))),
    );
    let first = rig.pieces(w, 1, 120, &generation);
    assert!(planes(&first).is_empty(), "not up yet");
    assert!(
        generation.take_uploads().is_empty(),
        "drawing never uploads"
    );
    let ran = rig.paint.run(&mut generation, &mut rig.images);
    assert!(ran.drawn, "the image went up");
    assert_eq!(generation.take_uploads(), [64]);
    let drawn = rig.pieces(w, 1, 120, &generation);
    assert_eq!(planes(&drawn).len(), 1, "the image");
    assert_eq!(rig.census.snapshot().count(UI_IMAGE_TEXTURES), 1);
    assert!(!rig.paint.run(&mut generation, &mut rig.images).drawn);
    assert!(generation.take_uploads().is_empty(), "once");
}

/// m6-plan 4.11 (J-4141): the emergency frame draws from its own share of a frame's draw
/// operations, whatever the decorations in front of it took; the pieces left out are
/// counted.
#[test]
fn the_emergency_frame_draws_from_its_share() {
    let mut rig = Rig::new();
    let generation = FakeGeneration::default();
    let (front, emergency) = (window(1), window(2));
    rig.paint
        .published(front, Some(UiShows::Decoration(decoration("", None))));
    rig.paint
        .published(emergency, Some(UiShows::Emergency(decoration("", None))));
    let mut ops = UiOps::new(3, 2);
    let drawn = |rig: &mut Rig, w: WindowId, ops: &mut UiOps| {
        rig.paint
            .pieces(
                w,
                &Rig::place(w, 120),
                OutputId(1),
                &generation,
                &mut rig.images,
                ops,
                None,
            )
            .expect("drawn")
            .len()
    };
    let all = drawn(&mut rig, front, &mut UiOps::per_frame());
    assert_eq!(all, 1, "the bar's fill (no title, no text)");
    let in_front = drawn(&mut rig, front, &mut ops);
    assert_eq!(in_front, 1);
    assert_eq!(
        drawn(&mut rig, front, &mut ops),
        0,
        "the shared ones are taken"
    );
    assert_eq!(drawn(&mut rig, emergency, &mut ops), 1, "from its share");
    assert_eq!(rig.paint.cut(), 1);
}

/// J-3768, J-4249 (the layout made again): a layout that estimated a run lists it; its shape
/// is asked for at the next loop, which says to lay out again once it came; the layout made
/// again is exact.
#[test]
fn a_layout_estimate_asks_its_shape_and_says_to_lay_out_again() {
    let mut rig = Rig::new();
    let mut generation = FakeGeneration::default();
    let family = FontFamily::default();
    let run = TextRun {
        text: "kokeWM",
        family: &family,
        size: 20.0,
        weight: 400,
    };
    let inexact = {
        let measure = rig.paint.measure();
        assert_eq!(measure.measure(&run).width, 0.0, "an estimate");
        measure.into_inexact()
    };
    assert_eq!(inexact.len(), 1);
    // A measure alone starts no worker (the loop measures every window's layout: the
    // worker starts once a run is asked for; wave 3b's integration).
    assert!(
        !rig.paint.service().started(),
        "a measure alone starts none"
    );
    rig.paint.estimated(inexact);
    let mut remeasure = false;
    for _ in 0..10_000 {
        if rig.paint.run(&mut generation, &mut rig.images).remeasure {
            remeasure = true;
            let measure = rig.paint.measure();
            if measure.measure(&run).width > 0.0 && measure.into_inexact().is_empty() {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(remeasure, "the loop says to lay out again");
    assert!(
        rig.paint.service().started(),
        "the estimate's shape started it"
    );
    assert!(rig.paint.take_remeasure(), "kept until taken");
    assert!(!rig.paint.take_remeasure());
    let measure = rig.paint.measure();
    assert!(measure.measure(&run).width > 0.0);
    assert!(measure.into_inexact().is_empty(), "exact now");
}

/// 4.9's L2 of a hundred losses through the draw path (J-4140): ten decorated windows with
/// titles and an image, on outputs of two scales; after each loss, the next loop takes every
/// title and the image up again in the new generation from the CPU copies, nothing is asked
/// of the worker, every piece samples the new generation, one generation lives (the fake's
/// `gpu.devices == 1`), and the ledgers count the new generation's textures only.
#[test]
fn a_hundred_losses_keep_one_generation_without_asking_the_worker_again() {
    let mut rig = Rig::new();
    let declared = image(5);
    rig.images.declare(declared.clone()).expect("declared");
    let windows: Vec<WindowId> = (1..=10).map(window).collect();
    for (i, &w) in windows.iter().enumerate() {
        let key = (i == 0).then_some(declared.key.as_slice());
        rig.paint.published(
            w,
            Some(UiShows::Decoration(decoration(&format!("window {i}"), key))),
        );
    }
    let outputs = [(1, 120), (2, 180)];
    let mut generation = FakeGeneration::default();
    rig.settle(&windows, &outputs, &mut generation);
    let cpu = rig.paint.texts().usage().cpu;
    let held = rig.paint.texts().usage().gpu_in_use.count;
    assert_eq!(held, 20, "a title a window and an output");
    let mut generations: Vec<Weak<()>> = vec![Rc::downgrade(&generation.identity)];
    for loss in 0..100 {
        generation = FakeGeneration::default();
        generations.push(Rc::downgrade(&generation.identity));
        let mut asked = 0;
        for _ in 0..100 {
            for &w in &windows {
                for &(output, wire) in &outputs {
                    rig.pieces(w, output, wire, &generation);
                }
            }
            let ran = rig.paint.run(&mut generation, &mut rig.images);
            asked += ran.asked;
            if !ran.drawn && rig.paint.texts().usage().uploading == 0 {
                break;
            }
        }
        assert_eq!(asked, 0, "loss {loss}: nothing asked of the worker");
        for &w in &windows {
            for &(output, wire) in &outputs {
                let pieces = rig.pieces(w, output, wire, &generation);
                let textures = planes(&pieces);
                let expected = if w == windows[0] && wire == 120 { 2 } else { 1 };
                assert!(textures.len() >= expected, "loss {loss}: {w:?} drawn");
                assert!(
                    textures.iter().all(|t| generation.holds(t)),
                    "loss {loss}: of the new generation"
                );
            }
        }
        let alive = generations.iter().filter(|g| g.strong_count() > 0).count();
        assert_eq!(alive, 1, "loss {loss}: one generation lives");
        assert_eq!(
            rig.paint.texts().usage().cpu,
            cpu,
            "loss {loss}: CPU reused"
        );
        let census = rig.census.snapshot();
        assert_eq!(
            census.count(UI_TEXT_TEXTURES) + census.count(UI_IMAGE_TEXTURES),
            generation.live_textures() as u64,
            "loss {loss}: the ledgers count the new generation's"
        );
    }
}

/// 4.9's `LostUnproven`: the session ends without a rebuild (ADR-021): until its exit the
/// decorations let go of no texture and retire nothing (the lost generation keeps all it
/// had), uploads that fail meanwhile leave what was drawn, and nothing panics. The exit's
/// let-go is [`a_lost_unproven_end_lets_go_of_every_ui_texture_at_the_exit`].
#[test]
fn a_lost_unproven_end_lets_go_of_no_ui_texture() {
    let mut rig = Rig::new();
    let declared = image(5);
    rig.images.declare(declared.clone()).expect("declared");
    let w = window(1);
    rig.paint.published(
        w,
        Some(UiShows::Decoration(decoration(
            "kokeWM",
            Some(&declared.key),
        ))),
    );
    let mut generation = FakeGeneration::default();
    rig.settle(&[w], &[(1, 120)], &mut generation);
    let live = generation.live_textures();
    let census = rig.census.snapshot();
    assert_eq!(live, 2);
    generation.fail.set(true);
    rig.paint.published(
        window(2),
        Some(UiShows::Decoration(decoration("another", None))),
    );
    for _ in 0..50 {
        rig.pieces(w, 1, 120, &generation);
        rig.pieces(window(2), 1, 120, &generation);
        rig.paint.run(&mut generation, &mut rig.images);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(generation.live_textures(), live, "nothing let go");
    assert_eq!(planes(&rig.pieces(w, 1, 120, &generation)).len(), 2);
    let after = rig.census.snapshot();
    assert_eq!(
        after.count(UI_TEXT_TEXTURES),
        census.count(UI_TEXT_TEXTURES)
    );
    assert_eq!(
        after.count(UI_IMAGE_TEXTURES),
        census.count(UI_IMAGE_TEXTURES)
    );
}

/// CP-M6-3 G3-6 with J-4430: a `LostUnproven` end goes on to the exit (`Runtime::finish`'s
/// `State::let_go_of_ui_textures`, after the outputs): the decorations hold the lost
/// generation's textures until then, failing uploads meanwhile, and the exit lets go of every
/// one (the texts' and the images' ledgers at 0, no handle left of the lost generation), so
/// that the outputs' census sees them gone.
#[test]
fn a_lost_unproven_end_lets_go_of_every_ui_texture_at_the_exit() {
    let mut rig = Rig::new();
    let declared = image(6);
    rig.images.declare(declared.clone()).expect("declared");
    let w = window(1);
    rig.paint.published(
        w,
        Some(UiShows::Decoration(decoration(
            "kokeWM",
            Some(&declared.key),
        ))),
    );
    let mut generation = FakeGeneration::default();
    rig.settle(&[w], &[(1, 120)], &mut generation);
    let live = generation.live_textures();
    assert_eq!(live, 2, "the title and the image");
    generation.fail.set(true);
    for _ in 0..20 {
        rig.pieces(w, 1, 120, &generation);
        rig.paint.run(&mut generation, &mut rig.images);
    }
    assert_eq!(generation.live_textures(), live, "held until the exit");
    rig.paint.let_go_of_textures();
    rig.images.let_go_of_textures();
    let census = rig.census.snapshot();
    assert_eq!(census.count(UI_TEXT_TEXTURES), 0, "{census:?}");
    assert_eq!(census.count(UI_IMAGE_TEXTURES), 0, "{census:?}");
    assert_eq!(
        generation.live_textures(),
        0,
        "no handle of the lost generation"
    );
}

/// The exit (wave 3b's integration; judgment-log 77.7): once the outputs are gone, the
/// decorations' textures go before the outputs' census is checked (they are the compositor's
/// own textures): the texts' rasters, the ones an unmapped window left in the cache too, and
/// the images' GPU copies.
#[test]
fn the_exit_lets_go_of_every_texture() {
    let mut rig = Rig::new();
    let mut generation = FakeGeneration::default();
    let declared = image(7);
    rig.images.declare(declared.clone()).expect("declared");
    let (shown, gone) = (window(1), window(2));
    for w in [shown, gone] {
        rig.paint.published(
            w,
            Some(UiShows::Decoration(decoration(
                "kokeWM",
                Some(declared.key.as_slice()),
            ))),
        );
    }
    rig.settle(&[shown, gone], &[(1, 120)], &mut generation);
    rig.paint.forget_window(gone);
    let census = rig.census.snapshot();
    assert!(census.count(UI_TEXT_TEXTURES) > 0, "{census:?}");
    assert_eq!(census.count(UI_IMAGE_TEXTURES), 1);
    rig.paint.let_go_of_textures();
    rig.images.let_go_of_textures();
    let census = rig.census.snapshot();
    assert_eq!(census.count(UI_TEXT_TEXTURES), 0, "{census:?}");
    assert_eq!(census.count(UI_IMAGE_TEXTURES), 0);
    assert_eq!(generation.live_textures(), 0, "no handle is held");
}

/// A title of 200 px on a bar 1000 px wide: at scale 240, a raster of several bands of a
/// loop's budget (1 MiB) each.
fn big_title() -> UiSceneRevision {
    decoration_with_font("WWWWWW", (1000, 300), 200.0)
}

/// CP-M6-3 G3-2: a loop that leaves a raster's bands to go up says so (the loop comes again
/// soon, not at the next input or the maintenance's second); once all of it is up it does
/// not.
#[test]
fn a_loop_says_when_bands_are_left_to_go_up() {
    let mut rig = Rig::new();
    let mut generation = FakeGeneration::default();
    let w = window(1);
    rig.paint
        .published(w, Some(UiShows::Decoration(big_title())));
    let (mut left, mut whole) = (0, false);
    for _ in 0..10_000 {
        rig.pieces(w, 1, 240, &generation);
        let ran = rig.paint.run(&mut generation, &mut rig.images);
        assert_eq!(rig.paint.uploads_left(), ran.uploads_left);
        let bands = planes(&rig.pieces(w, 1, 240, &generation)).len();
        if bands > 0 {
            assert!(bands >= 3, "a raster of {bands} bands");
            assert!(!ran.uploads_left, "all of it is up");
            whole = true;
            break;
        }
        if ran.uploads_left {
            left += 1;
        } else {
            assert_eq!(
                rig.paint.texts().usage().uploading,
                0,
                "nothing going up is left without the loop coming again"
            );
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(whole, "the title went up");
    assert!(
        left >= 2,
        "the bands left brought the loop back ({left} loops)"
    );
    let ran = rig.paint.run(&mut generation, &mut rig.images);
    assert!(!ran.uploads_left && !rig.paint.uploads_left());
}

/// CP-M6-3 G3-2: a raster held back by the referenced GPU rasters' bound waits for a
/// release, not for the next loop: no loop is due for it.
#[test]
fn a_raster_held_back_by_the_gpu_bound_leaves_no_loop_due() {
    let mut rig = Rig::with_text_limits(TextCacheLimits {
        gpu_in_use_bytes: 1,
        ..TextCacheLimits::default()
    });
    let mut generation = FakeGeneration::default();
    let (first, second) = (window(1), window(2));
    rig.paint
        .published(first, Some(UiShows::Decoration(decoration("first", None))));
    rig.settle(&[first], &[(1, 120)], &mut generation);
    rig.paint.published(
        second,
        Some(UiShows::Decoration(decoration("second", None))),
    );
    let mut held = false;
    for _ in 0..10_000 {
        for w in [first, second] {
            rig.pieces(w, 1, 120, &generation);
        }
        let ran = rig.paint.run(&mut generation, &mut rig.images);
        if rig.paint.texts().usage().uploading == 1 {
            assert!(!ran.uploads_left, "held back by the bound: {ran:?}");
            held = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(held, "the second title waits for the bound");
}

/// CP-M6-3 G3-2: a loop that no input and no maintenance timer wakes still goes on to the
/// title drawn whole and the layouts laid out again: the worker's answers wake it (its
/// ping), and the bands left bring it back soon.
#[test]
#[allow(
    clippy::disallowed_methods,
    reason = "the loop's wait is wall time in calloop's poll; there is no Clock to inject"
)]
fn the_worker_wakes_a_quiet_loop_until_every_band_is_up() {
    let mut event_loop: calloop::EventLoop<'static, ()> =
        calloop::EventLoop::try_new().expect("a loop");
    let wake = loop_wake(&event_loop.handle()).expect("the wake");
    let mut rig = Rig::new();
    rig.paint.set_wake(wake);
    let mut generation = FakeGeneration::default();
    let w = window(1);
    rig.paint
        .published(w, Some(UiShows::Decoration(big_title())));
    let family = FontFamily::default();
    let run = TextRun {
        text: "kokeWM",
        family: &family,
        size: 20.0,
        weight: 400,
    };
    let inexact = {
        let measure = rig.paint.measure();
        measure.measure(&run);
        measure.into_inexact()
    };
    rig.paint.estimated(inexact);
    let (mut remeasured, mut whole) = (false, false);
    for _ in 0..1_000 {
        let pieces = rig.pieces(w, 1, 240, &generation);
        whole = !planes(&pieces).is_empty();
        if whole && remeasured {
            break;
        }
        let ran = rig.paint.run(&mut generation, &mut rig.images);
        remeasured |= ran.remeasure;
        // The loop's wait: soon while uploads are left (`State::decorations_deadline`) or
        // the outputs draw again, else nothing of the test's but the worker's wake.
        let wait = if ran.uploads_left || ran.drawn {
            Duration::from_millis(4)
        } else {
            Duration::from_secs(30)
        };
        let since = std::time::Instant::now();
        event_loop
            .dispatch(Some(wait), &mut ())
            .expect("a dispatch");
        assert!(
            since.elapsed() < Duration::from_secs(20),
            "nothing woke the loop (whole {whole}, remeasured {remeasured})"
        );
    }
    assert!(
        whole && remeasured,
        "whole {whole}, remeasured {remeasured}"
    );
}

/// CP-M6-3 G3-3: a title's box that shrank draws the previous raster (until its own is up)
/// cut at the box: nothing past the whole px of its edges, the texture's part sampled as
/// wide as what is drawn (cut, not squeezed).
#[test]
fn a_shrunk_title_box_cuts_the_previous_raster_at_its_edges() {
    let mut rig = Rig::new();
    let mut generation = FakeGeneration::default();
    let w = window(1);
    let title = "kokeWM terminal with a rather long title";
    rig.paint.published(
        w,
        Some(UiShows::Decoration(decoration_for(title, None, (300, 100)))),
    );
    rig.settle(&[w], &[(1, 120)], &mut generation);
    let narrow = decoration_for(title, None, (100, 100));
    let frame = narrow
        .scene()
        .items()
        .iter()
        .find(|item| matches!(item.paint, koke_ui::Paint::Text(_)))
        .expect("the title")
        .frame;
    rig.paint.published(w, Some(UiShows::Decoration(narrow)));
    let pieces = rig.pieces(w, 1, 120, &generation);
    let boxed = Rig::place(w, 120).rect(frame);
    let drawn: Vec<_> = pieces
        .iter()
        .filter_map(|piece| match piece {
            UiPiece::Plane { src, effect, .. } => Some((*src, effect.area.rect)),
            _ => None,
        })
        .collect();
    assert!(
        !drawn.is_empty(),
        "the previous raster, until the new one is up"
    );
    for (src, rect) in drawn {
        assert!(
            rect.left() >= boxed.left().floor() && rect.right() <= boxed.right().ceil(),
            "{rect:?} past the whole px of the box {boxed:?}"
        );
        assert!(
            (src.size.w - rect.width()).abs() < 1e-9 && (src.size.h - rect.height()).abs() < 1e-9,
            "{src:?} sampled for {rect:?}"
        );
    }
}

/// `revision`'s tree laid out for a window `width` wide: another revision of the same tree.
fn relaid(revision: &UiSceneRevision, width: u32) -> UiSceneRevision {
    let tree = Arc::clone(revision.tree_arc());
    let selection = Selection::new(&tree, Combination(0), &PointerState::default());
    let facts = WindowFacts::default();
    let laid = layout(&LayoutInput::new(
        &tree,
        &selection,
        &facts,
        WindowSize { width, height: 100 },
        &FixedAdvance::default(),
    ));
    UiSceneRevision::new(tree, selection, laid, &facts)
}

/// m7-plan C16-5: a publication of the tree a window shows (a resize, a hover), with the same
/// revisions fading, looks for no node gone; one of another tree, or whose fades changed,
/// does.
#[test]
fn a_publication_of_the_same_tree_looks_for_no_gone_node() {
    let mut rig = Rig::new();
    let w = window(1);
    let a = decoration("kokeWM", None);
    rig.paint.published(w, Some(UiShows::Decoration(a.clone())));
    let walks = rig.paint.published_walks();
    rig.paint
        .published(w, Some(UiShows::Decoration(relaid(&a, 400))));
    assert_eq!(rig.paint.published_walks(), walks, "the same tree");
    let other = decoration("kokeWM", None);
    rig.paint
        .published_over(w, Some(UiShows::Decoration(relaid(&a, 500))), &[&other]);
    assert_eq!(rig.paint.published_walks(), walks + 1, "a fade began");
    rig.paint
        .published_over(w, Some(UiShows::Decoration(relaid(&a, 600))), &[&other]);
    assert_eq!(rig.paint.published_walks(), walks + 1, "the same fade");
    rig.paint
        .published(w, Some(UiShows::Decoration(relaid(&a, 600))));
    assert_eq!(rig.paint.published_walks(), walks + 2, "the fade ended");
    rig.paint.published(w, Some(UiShows::Decoration(other)));
    assert_eq!(rig.paint.published_walks(), walks + 3, "another tree");
}

mod shadows;
