// SPDX-License-Identifier: GPL-3.0-or-later
//! The recovery at L2 with the decorations (J-4323's (a); J-4429): the rig's device losses,
//! each rebuilt by the recovery and its factory, whose generations carry their UI textures
//! as the renderer's `TextureTable` does (the text cache's fake generation). A window's
//! title and a declared image, drawn by the draw path (`UiPaint`, the real text worker on the
//! bundled test fonts), go up again in each new generation from the CPU copies without
//! asking the worker again; the earlier generations' handles do not resolve, one generation
//! lives, and the ledgers count the new generation's textures alone.

use std::rc::{Rc, Weak};
use std::time::Duration;

use koke_geom::{Point, Scale120};
use koke_policy::contract::DeclareImage;
use koke_resource::census::Census;

use super::{Buffers, LostCause, RecoveryStep, Rig};
use crate::app::policy::images::{ImageBudget, ImageKey, ImageStore};
use crate::app::ui::paint::decorations::{UiPaint, UiShows};
use crate::app::ui::paint::images::{ImageCopy, UI_IMAGE_TEXTURES};
use crate::app::ui::paint::testing::decoration;
use crate::app::ui::text_cache::testing::{FakeGeneration, FakeTexture, library, window};
use crate::app::ui::text_cache::{UI_TEXT_TEXTURES, UiTextureStore};
use crate::elements::ui::{UiOps, UiPiece, UiPlace};
use crate::input::OutputId;
use crate::wm::WindowId;

/// The rebuilds (4.9's hundred losses).
const REBUILDS: u64 = 100;

/// The draw path's side of the decorations, its images and their census.
struct Decorations {
    paint: UiPaint<FakeTexture>,
    images: ImageStore<ImageCopy<FakeTexture>>,
    census: Census,
}

impl Decorations {
    /// `w`'s pieces on an output of scale 1 drawn in `generation`.
    fn pieces(&mut self, w: WindowId, generation: &FakeGeneration) -> Vec<UiPiece<FakeTexture>> {
        let place = UiPlace {
            window: w,
            origin: Point::new(10.0, 20.0),
            scale: Scale120::ONE,
        };
        self.paint
            .pieces(
                w,
                &place,
                OutputId(1),
                generation,
                &mut self.images,
                &mut UiOps::per_frame(),
                None,
            )
            .expect("drawn")
    }

    /// Loops (drawing `w` before each) until one draws nothing new and nothing is left to
    /// go up (up to 10 s); what they asked of the worker.
    fn settle(&mut self, w: WindowId, generation: &mut FakeGeneration) -> usize {
        let mut asked = 0;
        for _ in 0..10_000 {
            self.pieces(w, generation);
            let ran = self.paint.run(generation, &mut self.images);
            asked += ran.asked;
            let accounts = self.paint.service().accounts();
            let idle = accounts.is_none_or(|a| a.requests.count == 0 && a.results.count == 0);
            if !ran.drawn && idle && self.paint.texts().usage().uploading == 0 {
                return asked;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("the decorations did not settle");
    }
}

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

fn planes(pieces: &[UiPiece<FakeTexture>]) -> Vec<&FakeTexture> {
    pieces
        .iter()
        .filter_map(|p| match p {
            UiPiece::Plane { texture, .. } => Some(texture),
            _ => None,
        })
        .collect()
}

/// J-4323's (a): a hundred losses rebuilt through the recovery keep one UI generation, the
/// decorations' title and image taken up again in each new one without asking the worker.
#[test]
fn a_hundred_rebuilds_take_the_decorations_up_in_each_new_generation() {
    let mut rig = Rig::new(Buffers::Shm);
    let census = Census::default();
    let mut ui = Decorations {
        paint: UiPaint::new(&census, library()),
        images: ImageStore::new(&census, ImageBudget::PLAN),
        census,
    };
    let declared = image(9);
    ui.images.declare(declared.clone()).expect("declared");
    let w = window(1);
    // The draw path's call as the app's publication makes it (`follow_decoration_fades`:
    // what the window shows, and the revisions it fades from, none here).
    ui.paint.published_over(
        w,
        Some(UiShows::Decoration(decoration(
            "kokeWM",
            Some(&declared.key),
        ))),
        &[],
    );
    ui.settle(w, &mut rig.backend.generation.ui);
    assert_eq!(planes(&ui.pieces(w, &rig.backend.generation.ui)).len(), 2);
    let mut generations: Vec<Weak<()>> = vec![Rc::downgrade(&rig.backend.generation.ui.identity)];

    for n in 1..=REBUILDS {
        rig.backend.generation.gpu.lose();
        assert_eq!(
            rig.lost(LostCause::Injected),
            RecoveryStep::Rebuild,
            "rebuild {n}"
        );
        let old = planes(&ui.pieces(w, &rig.backend.generation.ui))
            .into_iter()
            .cloned()
            .collect::<Vec<_>>();
        assert_eq!(rig.rebuild().devices, 1, "rebuild {n}");
        generations.push(Rc::downgrade(&rig.backend.generation.ui.identity));
        let generation = &mut rig.backend.generation.ui;
        assert!(
            old.iter().all(|t| !generation.holds(t)),
            "rebuild {n}: the earlier handles do not resolve"
        );
        drop(old);
        let asked = ui.settle(w, generation);
        assert_eq!(asked, 0, "rebuild {n}: nothing asked of the worker");
        let pieces = ui.pieces(w, generation);
        let textures = planes(&pieces);
        assert_eq!(textures.len(), 2, "rebuild {n}: the title and the image");
        assert!(
            textures.iter().all(|t| generation.holds(t)),
            "rebuild {n}: of the new generation"
        );
        let alive = generations.iter().filter(|g| g.strong_count() > 0).count();
        assert_eq!(alive, 1, "rebuild {n}: one generation lives");
        let ledger = ui.census.snapshot();
        assert_eq!(
            ledger.count(UI_TEXT_TEXTURES) + ledger.count(UI_IMAGE_TEXTURES),
            generation.live_textures() as u64,
            "rebuild {n}: the ledgers count the new generation's"
        );
    }
}

/// m6-s11 2's s11-edges (the verifier of WS): through the recovery, each rebuild's `gpu
/// recovered` is followed, before the next loss, by the text cache's one line of the title's
/// raster up again in the new generation (the declared image is not counted), as S11's report
/// reads them.
#[test]
fn each_rebuild_is_followed_by_the_texts_up_again_before_the_next() {
    use tracing::Level;

    use crate::testkit::log_capture::capture;
    const RECOVERED: &str = "gpu recovered";
    const UP_AGAIN: &str = "the decorations' text rasters went up again after a device rebuild";
    let mut rig = Rig::new(Buffers::Shm);
    let census = Census::default();
    let mut ui = Decorations {
        paint: UiPaint::new(&census, library()),
        images: ImageStore::new(&census, ImageBudget::PLAN),
        census,
    };
    let declared = image(9);
    ui.images.declare(declared.clone()).expect("declared");
    let w = window(1);
    // The draw path's call as the app's publication makes it (`follow_decoration_fades`:
    // what the window shows, and the revisions it fades from, none here).
    ui.paint.published_over(
        w,
        Some(UiShows::Decoration(decoration(
            "kokeWM",
            Some(&declared.key),
        ))),
        &[],
    );
    ui.settle(w, &mut rig.backend.generation.ui);
    let ((), log) = capture(|| {
        for n in 1..=3 {
            rig.backend.generation.gpu.lose();
            assert_eq!(
                rig.lost(LostCause::Injected),
                RecoveryStep::Rebuild,
                "rebuild {n}"
            );
            rig.rebuild();
            ui.settle(w, &mut rig.backend.generation.ui);
        }
    });
    let told: Vec<(&str, Option<&str>, Option<&str>)> = log
        .at_or_above(Level::INFO)
        .into_iter()
        .filter(|e| e.message == RECOVERED || e.message == UP_AGAIN)
        .map(|e| {
            if e.message == RECOVERED {
                (RECOVERED, None, None)
            } else {
                (UP_AGAIN, e.field("rasters"), e.field("dropped"))
            }
        })
        .collect();
    let rebuilt = [(RECOVERED, None, None), (UP_AGAIN, Some("1"), Some("0"))];
    assert_eq!(told, rebuilt.repeat(3));
}

/// A fill cache's texture in the tests' generations: the generation it was made in, and its
/// number.
#[derive(Clone, Debug)]
struct FillTexture {
    owner: Weak<()>,
    n: u32,
}

impl PartialEq for FillTexture {
    fn eq(&self, other: &Self) -> bool {
        self.n == other.n && Weak::ptr_eq(&self.owner, &other.owner)
    }
}

/// The renderer's side of the decorations' shader fills over the rig's generation (whose
/// identity the recovery's rebuild replaces): textures of it, and the redraws queued for its
/// next frame.
struct FillGeneration<'a> {
    identity: &'a Rc<()>,
    made: &'a mut u32,
    pending: &'a mut Vec<(FillTexture, koke_render::UserFillDraw)>,
}

impl crate::app::ui::paint::fills::FillStore for FillGeneration<'_> {
    type Texture = FillTexture;

    fn holds_fill(&self, texture: &FillTexture) -> bool {
        texture
            .owner
            .upgrade()
            .is_some_and(|owner| Rc::ptr_eq(&owner, self.identity))
    }

    fn fill_pending(&self, texture: &FillTexture) -> bool {
        self.pending.iter().any(|(t, _)| t == texture)
    }

    fn fill_pipeline_ready(&self, _: &koke_render::UserDrawKey) -> bool {
        true
    }

    fn create_fill(&mut self, _: (u32, u32)) -> Result<FillTexture, String> {
        *self.made += 1;
        Ok(FillTexture {
            owner: Rc::downgrade(self.identity),
            n: *self.made,
        })
    }

    fn queue_fill(
        &mut self,
        texture: &FillTexture,
        draw: koke_render::UserFillDraw,
    ) -> Result<(), String> {
        self.pending.retain(|(t, _)| t != texture);
        self.pending.push((texture.clone(), draw));
        Ok(())
    }

    fn cancel_fill(&mut self, texture: &FillTexture) {
        self.pending.retain(|(t, _)| t != texture);
    }
}

/// G6 × ADR-021 (F's hundred losses): a hundred losses rebuilt through the recovery; after
/// each, the two shader-filled nodes of a window's decoration find their textures not of the
/// new generation, draw nothing for that frame, have them made again in the new generation
/// with their redraws queued, and draw them from the next frame. The census counts the
/// caches of the new generation alone (two), and one generation lives.
#[test]
fn a_hundred_rebuilds_make_the_fill_caches_again_in_each_new_generation() {
    use crate::app::ui::paint::fills::{FillWant, UI_FILL_TEXTURES, UiFills};
    use koke_render::{UserDrawKey, UserVertex};

    let mut rig = Rig::new(Buffers::Shm);
    let census = Census::default();
    let mut fills: UiFills<FillTexture> = UiFills::new(&census);
    let output = OutputId(1);
    let want = |node: u32| FillWant {
        window: window(1),
        node: koke_ui::NodeId(node),
        key: [3; 32],
        pipeline: UserDrawKey {
            shader: [9; 32],
            vertex: UserVertex::Plane,
        },
        backdrop: false,
        params: vec![0.5],
        animated: false,
        physical: (40, 20),
        logical: (40.0, 20.0),
        scale: 1.0,
        state: 0,
        now: koke_time::MonoTime::from_since_origin(Duration::from_secs(1)),
        output,
    };
    let (mut made, mut pending) = (0, Vec::new());
    // A frame paints both nodes, then the fills queue what it asked; the textures drawn.
    let mut frame = |rig: &mut Rig, made: &mut u32, pending: &mut Vec<_>| {
        let mut store = FillGeneration {
            identity: &rig.backend.generation.ui.identity,
            made,
            pending,
        };
        let shown: Vec<Option<FillTexture>> = [7, 8]
            .into_iter()
            .map(|node| fills.shown(&want(node), &store).map(|s| s.texture))
            .collect();
        let queued = fills.queue(output, &mut store);
        (shown, queued)
    };
    let (shown, queued) = frame(&mut rig, &mut made, &mut pending);
    assert_eq!(shown, [None, None]);
    assert_eq!(queued.queued, 2);
    pending.clear();
    let mut generations: Vec<Weak<()>> = vec![Rc::downgrade(&rig.backend.generation.ui.identity)];
    for n in 1..=REBUILDS {
        rig.backend.generation.gpu.lose();
        assert_eq!(
            rig.lost(LostCause::Injected),
            RecoveryStep::Rebuild,
            "rebuild {n}"
        );
        assert_eq!(rig.rebuild().devices, 1, "rebuild {n}");
        // The redraws queued on the lost generation went with it.
        pending.clear();
        generations.push(Rc::downgrade(&rig.backend.generation.ui.identity));
        let (shown, queued) = frame(&mut rig, &mut made, &mut pending);
        assert_eq!(
            shown,
            [None, None],
            "rebuild {n}: the old textures draw nothing"
        );
        assert_eq!(queued.queued, 2, "rebuild {n}: made and redrawn again");
        assert!(queued.redraw, "rebuild {n}: the outputs draw again");
        let queued_draws = pending.len();
        assert_eq!(queued_draws, 2, "rebuild {n}");
        pending.clear();
        let (shown, queued) = frame(&mut rig, &mut made, &mut pending);
        let identity = &rig.backend.generation.ui.identity;
        assert!(
            shown.iter().all(|t| t
                .as_ref()
                .is_some_and(|t| t.owner.upgrade().is_some_and(|o| Rc::ptr_eq(&o, identity)))),
            "rebuild {n}: drawn from the new generation's textures"
        );
        assert_eq!(queued.queued, 0, "rebuild {n}: nothing asked again");
        assert_eq!(
            census.snapshot().count(UI_FILL_TEXTURES),
            2,
            "rebuild {n}: the new generation's caches alone"
        );
        let alive = generations.iter().filter(|g| g.strong_count() > 0).count();
        assert_eq!(alive, 1, "rebuild {n}: one generation lives");
    }
    assert_eq!(made, 2 * (REBUILDS as u32 + 1));
}
