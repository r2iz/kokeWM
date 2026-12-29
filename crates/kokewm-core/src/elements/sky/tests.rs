// SPDX-License-Identifier: GPL-3.0-or-later
//! Where the sky lies in the scene of a cube, and what changes it.

use std::any::Any;
use std::rc::Rc;

use koke_geom::{OutputFrame, Point, Scale120, Size, Transform};
use koke_render::ops::SkyWrap;
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::{Element as _, Id};
use smithay::backend::renderer::{Color32F, ImportMem as _};
use smithay::utils::{Physical, Rectangle};

use super::{SceneSky, SkyElement, SkyLook};
use crate::elements::overlay::{OverlayCache, output_elements};
use crate::elements::scene::{OutputElement, SceneCover, SceneCube, SceneSnapshot};
use crate::testkit::recording::{RecordingRenderer, RecordingTexture};

fn output() -> OutputFrame {
    OutputFrame::new(
        Point::new(0, 0),
        Size::new(640, 480).expect("a size"),
        Scale120::ONE,
        Transform::Normal,
    )
    .expect("an output")
}

fn image(renderer: &mut RecordingRenderer) -> RecordingTexture {
    renderer
        .import_memory(&[255; 16], Fourcc::Abgr8888, (2, 2).into(), false)
        .expect("a texture")
}

fn sky(texture: impl Any) -> SceneSky {
    SceneSky {
        id: Id::new(),
        texture: Rc::new(texture),
        opaque: true,
        look: SkyLook {
            view: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            wrap: SkyWrap::Mirrored,
            alpha: 1.0,
        },
    }
}

/// The sky lies over the cube's background, which stays; another renderer's image is not
/// drawn.
#[test]
fn the_sky_lies_over_the_background_of_the_cube() {
    let mut renderer = RecordingRenderer::new();
    let texture = image(&mut renderer);
    let mut kinds = |sky: SceneSky| {
        let scene = SceneSnapshot {
            cube: Some(SceneCube {
                background: SceneCover {
                    id: Id::new(),
                    color: Color32F::new(0.1, 0.1, 0.1, 1.0),
                },
                faces: Vec::new(),
            }),
            sky: Some(sky),
            ..SceneSnapshot::default()
        };
        let drawn = output_elements(&mut renderer, &scene, &output(), &mut OverlayCache::new())
            .expect("the elements");
        let kinds = drawn.elements.iter().map(|element| match element {
            OutputElement::Sky(_) => "sky",
            OutputElement::Solid(_) => "background",
            _ => "other",
        });
        kinds.collect::<Vec<_>>()
    };
    assert_eq!(kinds(sky(texture)), ["sky", "background"]);
    assert_eq!(kinds(sky("another renderer's")), ["background"]);
}

/// It covers the output, hides what lies under it only once it is wholly there, and changes
/// with the way it is seen.
#[test]
fn the_sky_covers_the_output_and_changes_with_its_look() {
    let texture = image(&mut RecordingRenderer::new());
    let sky = sky(texture);
    let element = |sky: &SceneSky| {
        SkyElement::<RecordingTexture>::new(sky, &output()).expect("the renderer's own")
    };
    let whole = Rectangle::<i32, Physical>::from_size((640, 480).into());
    assert_eq!(element(&sky).geometry(1.0.into()), whole);
    let hides = |sky: &SceneSky| !element(sky).opaque_regions(1.0.into()).is_empty();
    assert!(hides(&sky));
    let with = |change: &dyn Fn(&mut SceneSky)| {
        let mut sky = sky.clone();
        change(&mut sky);
        sky
    };
    let changed = [
        with(&|sky| sky.look.view[0][2] = 1e-3),
        with(&|sky| sky.look.wrap = SkyWrap::Around),
        with(&|sky| sky.look.alpha = 0.5),
    ];
    assert!(!hides(&changed[2]));
    assert!(!hides(&with(&|sky| sky.opaque = false)));
    let mut commits = vec![element(&sky).current_commit()];
    assert_eq!(commits[0], element(&sky.clone()).current_commit());
    for sky in &changed {
        let commit = element(sky).current_commit();
        assert!(!commits.contains(&commit));
        commits.push(commit);
    }
}
