// SPDX-License-Identifier: GPL-3.0-or-later
//! Where a mirror shows its image, and what a change of the image changes there.

use smithay::backend::renderer::element::{Element as _, Id};
use smithay::backend::renderer::utils::DamageBag;
use smithay::utils::{Physical, Rectangle, Size};

use super::{MirroredElement, SceneMirrored, letterbox, magnified};
use crate::elements::effect::SharedSceneKey;
use crate::testkit::recording::{RecordingRenderer, RecordingTexture};

fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Physical> {
    Rectangle::new((x, y).into(), (w, h).into())
}

#[test]
fn the_image_keeps_its_aspect_between_black_bars() {
    let fit = |content: (i32, i32), output: (i32, i32)| letterbox(content.into(), output.into());
    assert_eq!(fit((1920, 1080), (1920, 1080)), rect(0, 0, 1920, 1080));
    assert_eq!(fit((3840, 2160), (1920, 1080)), rect(0, 0, 1920, 1080));
    assert_eq!(
        fit((1920, 1080), (1280, 1024)),
        rect(0, 152, 1280, 720),
        "bars above and below"
    );
    assert_eq!(
        fit((1280, 1024), (1920, 1080)),
        rect(285, 0, 1350, 1080),
        "bars left and right"
    );
    assert_eq!(
        fit((1080, 1920), (1920, 1080)),
        rect(656, 0, 608, 1080),
        "an upright monitor's image on one that lies"
    );
    assert_eq!(fit((10_000, 1), (100, 100)), rect(0, 49, 100, 1), "a pixel");
    assert_eq!(fit((0, 1), (100, 100)), Rectangle::default());
}

#[test]
fn the_image_never_leaves_the_output() {
    for content in [(1, 1), (3, 2), (1366, 768), (3440, 1440), (65_535, 7)] {
        for output in [(1, 1), (799, 601), (1080, 1920), (7680, 4320)] {
            let place = letterbox(content.into(), output.into());
            let whole = Rectangle::from_size(Size::from(output));
            assert!(
                whole.contains_rect(place),
                "{content:?} on {output:?}: {place:?}"
            );
            assert!(
                place.size.w == output.0 || place.size.h == output.1,
                "{content:?} on {output:?}: {place:?} could be larger"
            );
        }
    }
}

#[test]
fn a_zoom_shows_the_part_around_its_center() {
    let size = Size::from((1000, 500));
    let whole = Rectangle::from_size(size.to_f64());
    assert_eq!(magnified(size, (300.0, 100.0).into(), 1.0), whole);
    assert_eq!(magnified(size, (300.0, 100.0).into(), f64::NAN), whole);
    let part = magnified(size, (300.0, 100.0).into(), 2.0);
    assert_eq!((part.loc.x, part.loc.y), (150.0, 50.0));
    assert_eq!((part.size.w, part.size.h), (500.0, 250.0));
    let corner = magnified(size, (1000.0, 500.0).into(), 4.0);
    assert_eq!((corner.loc.x, corner.loc.y), (750.0, 375.0));
}

/// An element of an image of `content` on an output of `output`, once `changes` were made to
/// it after its first commit, and that first commit.
fn element(
    content: (i32, i32),
    output: (i32, i32),
    changes: &[Rectangle<i32, Physical>],
) -> (
    MirroredElement<RecordingTexture>,
    smithay::backend::renderer::utils::CommitCounter,
) {
    let mut renderer = RecordingRenderer::new();
    let key = SharedSceneKey(3);
    renderer.add_shared_scene(key, content.into());
    let mut damage = DamageBag::default();
    damage.add([Rectangle::from_size(content.into())]);
    let first = damage.current_commit();
    for &change in changes {
        damage.add([change]);
    }
    let image = SceneMirrored {
        id: Id::new(),
        key,
        view: Rectangle::from_size(Size::<i32, Physical>::from(content).to_f64()),
        damage: damage.snapshot(),
    };
    let element = MirroredElement::new(&renderer, &image, output.into()).expect("the shared scene");
    (element, first)
}

#[test]
fn an_unchanged_image_damages_nothing() {
    let (element, first) = element((1920, 1080), (1280, 1024), &[]);
    assert!(element.damage_since(1.0.into(), Some(first)).is_empty());
    assert_eq!(
        *element.damage_since(1.0.into(), None),
        [rect(0, 0, 1280, 720)],
        "all of its place when it is new"
    );
}

#[test]
fn a_change_of_the_image_damages_where_it_shows() {
    let (same, first) = element((1920, 1080), (1920, 1080), &[rect(10, 20, 30, 40)]);
    assert_eq!(
        *same.damage_since(1.0.into(), Some(first)),
        [rect(10, 20, 30, 40)],
        "pixel for pixel"
    );

    // Half as large: the samples beside the change read it too.
    let (half, first) = element((3840, 2160), (1920, 1200), &[rect(100, 200, 50, 60)]);
    assert_eq!(half.geometry(1.0.into()), rect(0, 60, 1920, 1080));
    assert_eq!(
        *half.damage_since(1.0.into(), Some(first)),
        [rect(49, 99, 27, 32)],
        "relative to the place"
    );
}

/// Every pixel whose linear samples read a changed pixel is damaged, at any scale.
#[test]
fn the_damage_holds_every_sample_of_the_change() {
    for (content, output) in [(7, 20), (20, 7), (13, 13), (100, 33), (33, 100)] {
        for at in 0..content {
            let (element, first) =
                element((content, content), (output, output), &[rect(at, at, 1, 1)]);
            let damage = element.damage_since(1.0.into(), Some(first));
            let scale = f64::from(content) / f64::from(output);
            for x in 0..output {
                let sample = (f64::from(x) + 0.5) * scale - 0.5;
                let reads = |t: i32| {
                    let weight = 1.0 - (sample - f64::from(t)).abs();
                    weight > 1e-9
                };
                if reads(at) {
                    assert!(
                        damage.iter().any(|d| d.contains((x, x))),
                        "{content} on {output}: pixel {x} reads {at}, damage {damage:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn an_image_of_a_renderer_that_went_is_not_drawn() {
    let renderer = RecordingRenderer::new();
    let image = SceneMirrored {
        id: Id::new(),
        key: SharedSceneKey(3),
        view: Rectangle::from_size((10.0, 10.0).into()),
        damage: DamageBag::default().snapshot(),
    };
    assert!(MirroredElement::new(&renderer, &image, (10, 10).into()).is_none());
}
