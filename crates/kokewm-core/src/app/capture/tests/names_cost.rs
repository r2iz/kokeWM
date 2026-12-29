// SPDX-License-Identifier: GPL-3.0-or-later
//! What it costs to ask the rules about the texts of a decoration made of many: 1,024 texts, all
//! under the 64 titles the window was called while its policy did not answer, alike but for
//! their ends.

use std::hint::black_box;
use std::sync::Arc;

use koke_geom::Homography;
use koke_render::ops::TextureColor;
use smithay::backend::renderer::element::Id;
use smithay::utils::Rectangle;

use super::*;
use crate::capture::{HideFrom, Names, SharedNames, TextUnder};
use crate::elements::effect::{PlaneEffect, Radii, RoundedArea};
use crate::elements::ui::{UiPiece, text_names};

const TEXTS: usize = 1_024;
const TITLES: usize = 64;

/// [`TEXTS`] pieces, each a text under the same `names`.
fn texts(names: &SharedNames) -> Vec<UiPiece<()>> {
    let effect = PlaneEffect {
        area: RoundedArea {
            rect: Rect::from_edges(0.0, 0.0, 8.0, 8.0).expect("a rect"),
            radii: Radii::SQUARE,
        },
        transform: Homography::identity(),
        tint: [1.0; 4],
        color: TextureColor::BLEND_SPACE,
    };
    let piece = || UiPiece::Plane {
        id: Id::new(),
        content: 0,
        texture: (),
        src: Rectangle::from_size((8.0, 8.0).into()),
        effect: Box::new(effect),
        under: Some(TextUnder {
            made: Arc::clone(names),
            former: None,
        }),
    };
    std::iter::repeat_with(piece).take(TEXTS).collect()
}

fn titles() -> SharedNames {
    let start = "x".repeat(400);
    (0..TITLES)
        .map(|n| Arc::new(Names::new("app", format!("{start} {n}"))))
        .collect()
}

/// How long a round of `asks` takes: the median of 200.
fn median(mut asks: impl FnMut()) -> Duration {
    let mut took: Vec<Duration> = (0..200)
        .map(|_| {
            let started = MonotonicClock.now();
            asks();
            MonotonicClock.now().saturating_duration_since(started)
        })
        .collect();
    took.sort();
    took[took.len() / 2]
}

#[test]
#[ignore = "a measurement: run in an optimized build"]
fn the_names_of_many_texts_are_measured() {
    let pieces = texts(&titles());
    let mut fixture = Fixture::new().expect("a fixture");
    let dir = tempfile::tempdir().expect("a directory");
    let rule = "[[capture.hide]]\ntitle = \"Bank\"\n";
    std::fs::write(dir.path().join("config.toml"), rule).expect("a file");
    let state = fixture.state_mut();
    let none = state.config().capture.clone();
    assert_eq!(none.hide.len(), 0);
    state.start_config(Some(dir.path().to_owned()), crate::config::ModContext::Tty);
    let one = state.config().capture.clone();
    assert_eq!(one.hide.len(), 1);
    let kept = median(|| {
        black_box(text_names(black_box(&pieces)));
    });
    let asked = |hide: &crate::config::CaptureConfig| {
        median(|| {
            let names = text_names(black_box(&pieces));
            assert_eq!(
                black_box(hide.hides_contents(names.iter())),
                None::<HideFrom>
            );
        })
    };
    let (asked, without) = (asked(&one), asked(&none));
    println!(
        "{TEXTS} texts under {TITLES} titles: kept with a picture {kept:?}, asked {asked:?}, \
         without a rule {without:?}"
    );
}
