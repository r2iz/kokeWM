// SPDX-License-Identifier: GPL-3.0-or-later
//! A source and its mirror, each with the render state and the fake scanout chain of a TTY
//! head, as the TTY drives them but for the GPU: the recording renderer stands for it, and the
//! mirror's image is changed where the source's scene did. An idle source costs its mirror no
//! commit, a change is drawn where it shows, and a locked session shows nothing of the desktop.

use koke_geom::{GlobalLogical, OutputFrame, Point, Rect, Scale120, Size, Transform};
use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::{Format, Fourcc, Modifier};
use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::element::Id;
use smithay::backend::renderer::utils::DamageBag;
use smithay::output::{Mode, Output, PhysicalProperties, Subpixel};
use smithay::utils::{Physical, Rectangle};

use super::{Around, HidesDesktop, Mirror};
use crate::app::capture::Badge;
use crate::elements::effect::SharedSceneKey;
use crate::elements::mirrored::SceneMirrored;
use crate::elements::scene::{OverlayKey, SceneIndicator, SceneOverlay, SceneSnapshot, SceneSolid};
use crate::output::configure::HeadId;
use crate::output::drm::DrmPresenter;
use crate::output::render_state::FrameOutcome;
use crate::output::{OutputRenderState, PlaneFlags};
use crate::testkit::fake_scanout::FakeScanout;
use crate::testkit::fake_scene::FakeOutputScene;
use crate::testkit::memfd::MemfdAllocator;
use crate::testkit::recording::{RecordedOp, RecordingRenderer};
use crate::testkit::tty_journal::{DeviceState, TtyJournal};

type Area = Rectangle<i32, Physical>;
type Screen = OutputRenderState<FakeOutputScene, DrmPresenter<FakeScanout<MemfdAllocator>>>;

/// The source is 4:3; on the mirror its picture is 53 pixels wide, 13 from the left.
const SOURCE: (i32, i32) = (64, 48);
const MIRROR: (i32, i32) = (80, 40);
const PLACE: (i32, i32, i32, i32) = (13, 0, 53, 40);

fn screen((w, h): (i32, i32)) -> Screen {
    let output = Output::new(
        "mirror-test".into(),
        PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "kokeWM".into(),
            model: "test".into(),
            serial_number: String::new(),
        },
    );
    let mode = Mode {
        size: (w, h).into(),
        refresh: 60_000,
    };
    output.change_current_state(Some(mode), None, None, None);
    let size = Size::new(w, h).expect("a size");
    let frame = OutputFrame::new(Point::new(0, 0), size, Scale120::ONE, Transform::Normal)
        .expect("a frame");
    OutputRenderState::new(output, frame, FakeOutputScene::new(size), |output| {
        let formats = FormatSet::from_iter([Format {
            code: Fourcc::Xrgb8888,
            modifier: Modifier::Linear,
        }]);
        DrmPresenter::new(FakeScanout::new(
            output,
            MemfdAllocator::new(),
            formats,
            TtyJournal::new(),
            DeviceState::new(),
        ))
    })
}

/// A scene the source drew: what changed in it, and whether the session was locked.
struct Drawn {
    damage: Vec<Area>,
    locked: bool,
}

struct Picture {
    shown: SceneMirrored,
    locked: bool,
}

impl HidesDesktop for Drawn {
    fn hides_desktop(&self) -> bool {
        self.locked
    }
}

impl HidesDesktop for Picture {
    fn hides_desktop(&self) -> bool {
        self.locked
    }
}

/// Two outputs, the second showing what the first draws.
struct Desk {
    renderer: RecordingRenderer,
    source: Screen,
    screen: Screen,
    mirror: Mirror<Drawn, Picture>,
    changes: DamageBag<i32, Physical>,
    id: Id,
    badge: Id,
    around: Around,
    /// Where the source drew its square last.
    square: Option<i32>,
}

impl Desk {
    fn new() -> Self {
        let mut renderer = RecordingRenderer::new();
        renderer.add_shared_scene(SharedSceneKey(1), SOURCE.into());
        Self {
            renderer,
            source: screen(SOURCE),
            screen: screen(MIRROR),
            mirror: Mirror::of(Some(HeadId(1))),
            changes: DamageBag::default(),
            id: Id::new(),
            badge: Id::new(),
            around: Around::default(),
            square: None,
        }
    }

    /// The source draws its square at `x`, and hands the scene over; whether it committed a
    /// frame.
    fn draw_source(&mut self, x: i32, locked: bool) -> bool {
        let outcome = self
            .source
            .present(&mut self.renderer, &square_at(x), PlaneFlags::COMPOSITE)
            .expect("the source's frame");
        flip(&mut self.source);
        let square = |x| Rectangle::new((x, 8).into(), (4, 4).into());
        let damage = match self.square.replace(x) {
            None => vec![Rectangle::from_size(SOURCE.into())],
            Some(was) if was == x => Vec::new(),
            Some(was) => vec![square(was), square(x)],
        };
        self.mirror.hand_over(Drawn { damage, locked });
        matches!(outcome, FrameOutcome::Queued { .. })
    }

    /// The mirror's next frame: what it drew, or `None` when nothing changed on it.
    fn draw_mirror(&mut self) -> Option<Vec<RecordedOp>> {
        if let Some(drawn) = self.mirror.take_next(self.around.locked) {
            if !drawn.damage.is_empty() {
                self.changes.add(drawn.damage);
            }
            *self.mirror.image_mut() = Some(Picture {
                shown: SceneMirrored {
                    id: self.id.clone(),
                    key: SharedSceneKey(1),
                    view: Rectangle::from_size((f64::from(SOURCE.0), f64::from(SOURCE.1)).into()),
                    damage: self.changes.snapshot(),
                },
                locked: drawn.locked,
            });
            self.mirror.composed();
        }
        let pictured = self.mirror.image(self.around.locked).is_some();
        self.mirror.drew(self.around, pictured);
        let image = self.mirror.image(self.around.locked);
        let scene = SceneSnapshot {
            mirrored: image.map(|picture| picture.shown.clone()),
            indicator: self.around.indicator.map(|_| SceneIndicator {
                id: self.badge.clone(),
                center: Point::new(74.0, 6.0),
                radius: 4.0,
                color: Color32F::new(1.0, 0.0, 0.0, 1.0),
            }),
            ..SceneSnapshot::default()
        };
        let outcome = self
            .screen
            .present(&mut self.renderer, &scene, PlaneFlags::COMPOSITE)
            .expect("the mirror's frame");
        flip(&mut self.screen);
        match outcome {
            FrameOutcome::Queued { .. } => {
                Some(self.renderer.frames().last().expect("a frame").ops.clone())
            }
            FrameOutcome::Skipped => None,
            other => panic!("a frame or none, not {other:?}"),
        }
    }

    /// The frames the mirror committed so far.
    fn commits(&mut self) -> usize {
        let chain = self.screen.presenter_mut().chain_mut();
        chain.queued().len()
    }

    /// Draws both until every buffer of the mirror's chain holds the picture.
    fn warm(&mut self) {
        for x in 1..=6 {
            assert!(self.draw_source(x, false));
            assert!(self.draw_mirror().is_some());
        }
    }

    /// Draws the square at `x` until neither has a change to show: as in Smithay, a buffer
    /// older than the last frame catches up on its damage once.
    fn settle(&mut self, x: i32) {
        for _ in 0..4 {
            let source = self.draw_source(x, false);
            let mirror = self.draw_mirror().is_some();
            if !source && !mirror {
                return;
            }
        }
        panic!("the outputs did not settle");
    }
}

fn flip(screen: &mut Screen) {
    let presenter = screen.presenter_mut();
    if presenter.flip_pending() {
        presenter.flipped().expect("a flip");
    }
}

/// A gray desktop with a 4x4 square that starts at (`x`, 8).
fn square_at(x: i32) -> SceneSnapshot {
    let solid = |key, (x, y, w, h): (f64, f64, f64, f64), light| {
        let rect: Rect<f64, GlobalLogical> =
            Rect::new(Point::new(x, y), Size::new(w, h).expect("a size")).expect("a rect");
        SceneOverlay::Solid(SceneSolid {
            key: OverlayKey(key),
            rect,
            color: Color32F::new(light, light, light, 1.0),
        })
    };
    SceneSnapshot {
        overlays: vec![
            solid(1, (f64::from(x), 8.0, 4.0, 4.0), 1.0),
            solid(2, (0.0, 0.0, 64.0, 48.0), 0.5),
        ],
        ..SceneSnapshot::default()
    }
}

/// Where a frame drew the picture, and which parts of the output it drew of it.
fn picture(ops: &[RecordedOp]) -> Option<(Area, Vec<Area>)> {
    ops.iter().find_map(|op| match op {
        RecordedOp::Texture { dst, damage, .. } => Some((*dst, damage.clone())),
        _ => None,
    })
}

fn place() -> Area {
    let (x, y, w, h) = PLACE;
    Rectangle::new((x, y).into(), (w, h).into())
}

#[test]
fn an_idle_source_costs_its_mirror_no_commit() {
    let mut desk = Desk::new();
    assert!(desk.draw_source(0, false));
    let first = desk.draw_mirror().expect("the first frame");
    assert_eq!(picture(&first).expect("the picture").0, place());
    desk.warm();
    desk.settle(6);
    let commits = desk.commits();

    // A frame of the source that changed nothing, and frames of the mirror for no reason.
    assert!(!desk.draw_source(6, false), "nothing changed");
    assert_eq!(desk.draw_mirror(), None);
    assert!(!desk.mirror.is_behind(desk.around));
    assert_eq!(desk.draw_mirror(), None);
    assert_eq!(desk.commits(), commits);

    assert!(desk.draw_source(20, false));
    assert!(desk.draw_mirror().is_some());
    assert_eq!(desk.commits(), commits + 1);
}

/// A small change of the source draws a small part of the mirror: where the change shows.
#[test]
fn a_change_is_drawn_where_it_shows_on_the_mirror() {
    let mut desk = Desk::new();
    desk.warm();
    // The buffer of the chain catches up with the square, which was at 3 or more.
    desk.draw_source(7, false);
    let ops = desk.draw_mirror().expect("a frame");

    let (dst, damage) = picture(&ops).expect("the picture");
    assert_eq!(dst, place());
    // Columns 3..11 and rows 8..12 of the source, at 53/64 and 40/48 and a sample around.
    let near = Rectangle::new((0, 5).into(), (10, 6).into());
    assert!(!damage.is_empty());
    for part in damage {
        assert!(near.contains_rect(part), "{part:?} is not in {near:?}");
    }
}

/// The badge is drawn on the mirror by itself: its source draws nothing for it, and the
/// picture under it is drawn only there.
#[test]
fn the_badge_comes_and_goes_without_the_source() {
    let mut desk = Desk::new();
    desk.warm();
    let source_frames = desk.source.presenter_mut().chain_mut().queued().len();

    for shown in [true, false] {
        desk.around.indicator = shown.then_some(Badge::Captured);
        assert!(desk.mirror.is_behind(desk.around), "a frame to draw");
        assert!(desk.draw_mirror().is_some(), "the badge: {shown}");
        assert!(!desk.mirror.is_behind(desk.around));
    }

    let frames = desk.source.presenter_mut().chain_mut().queued().len();
    assert_eq!(frames, source_frames);
}

/// ADR-041 decision 4: from the lock on no frame of the mirror draws the picture, until the
/// source drew a locked scene; a scene of the desktop drawn just before the lock is not shown.
#[test]
fn a_locked_mirror_draws_no_picture_of_the_desktop() {
    let mut desk = Desk::new();
    desk.warm();
    desk.draw_source(30, false);

    desk.around.locked = true;
    assert!(
        desk.mirror.is_behind(desk.around),
        "a frame to draw at once"
    );
    let ops = desk.draw_mirror().expect("a black frame");
    assert_eq!(picture(&ops), None, "{ops:?}");

    desk.draw_source(40, true);
    let ops = desk.draw_mirror().expect("the lock screen");
    assert_eq!(picture(&ops).expect("the picture").0, place());
}
