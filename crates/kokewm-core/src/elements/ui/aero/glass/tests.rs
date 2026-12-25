// SPDX-License-Identifier: GPL-3.0-or-later
//! A glass's commits take the bits of what it draws (judgment-log 146.1): its pieces (each
//! piece's blur, its clip and what of a client's region it shows) and, with them, its area,
//! place, read region and backdrops table.

use koke_geom::{OutputPhysical, Rect};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::utils::{Physical, Rectangle};

use super::{Piece, Shown};
use crate::elements::commit::oracle::{Moved, assert_drawn_bits, moved_fields};
use crate::elements::effect::{GlassBlur, RoundedArea, ShapePlace};
use crate::elements::ui::aero::BackdropTable;

impl Moved for Piece {
    fn sample() -> Self {
        Piece {
            blur: GlassBlur::sample(),
            clip: Some(Rect::sample()),
            shows: Some(Shown::sample()),
        }
    }

    fn moved(&self) -> Vec<Self> {
        moved_fields!(self, Piece { blur, clip, shows })
    }
}

#[test]
fn a_glasss_look_feeds_each_pieces_blur_clip_and_region() {
    assert_drawn_bits(&Piece::sample());
    assert_drawn_bits(&Piece {
        clip: None,
        shows: None,
        ..Piece::sample()
    });
    // `look`: its pieces, one, none or two.
    assert_drawn_bits(&vec![Piece::sample()]);
    assert_drawn_bits(&Vec::<Piece>::new());
    assert_drawn_bits(&vec![
        Piece::sample(),
        Piece {
            clip: None::<Rect<f64, OutputPhysical>>,
            ..Piece::sample()
        },
    ]);
}

#[test]
fn a_glasss_commit_feeds_its_area_place_look_reads_and_table() {
    for place in [ShapePlace::sample(), ShapePlace::identity()] {
        assert_drawn_bits(&(
            RoundedArea::sample(),
            place,
            CommitCounter::sample(),
            Rectangle::<i32, Physical>::sample(),
            BackdropTable::sample(),
        ));
    }
}
