// SPDX-License-Identifier: GPL-3.0-or-later
//! What a metadata cast's frames tell of the cursor (judgment-log 140): as each frame shows it
//! (the plain cursor beside its pixels, hidden, or embedded in them), the images read back
//! and what the consumer holds. The images are drawn by the fake drawer and read back (no
//! GPU; the fake draws them blank, so an image is told by its size), but for a theme's, told
//! from its own pixels.

use std::rc::Rc;

use koke_geom::{Point, Rect, Scale120, Size};
use koke_pipewire::{CursorBitmap, CursorMeta};
use koke_render::EncodeDamage;

use super::{CastCursor, FrameCursor, Showing};
use crate::app::cursor::CursorCapture;
use crate::elements::scene::{
    CaptureContent, OverlayKey, SceneCursor, SceneCursorDecoration, SceneImage,
};
use crate::testkit::fake_capture::FakeCaptureDrawer;

/// The stream's buffers: the frames after the transparent image that carry the plain one.
const BUFFERS: usize = 4;

/// The theme's arrow: its side in pixels and its hotspot.
const ARROW: (i32, (i32, i32)) = (24, (6, 8));
/// A text cursor (another shape of the plain cursor).
const BEAM: (i32, (i32, i32)) = (16, (8, 8));

/// Where the frames' cursor is when it is on the source.
const AT: Option<(i32, i32)> = Some((100, 50));

/// What a frame tells, for the tables.
#[derive(Debug, PartialEq)]
enum Tells {
    /// The cursor is off the source.
    Off,
    /// Where it is (at [`AT`]), with the hotspot in the image the consumer has.
    Moved((i32, i32)),
    /// Where it is (at [`AT`]), with an image of this side and its hotspot: 1 is the
    /// transparent image, 0 the invisible one.
    Image(u32, (i32, i32)),
}

/// The transparent image, told by a frame that embeds the cursor.
const TRANSPARENT: Tells = Tells::Image(1, (0, 0));

/// A step of a table.
enum Step {
    /// The plain cursor takes this shape (a square image of this side, with its hotspot):
    /// its image is asked for and drawn, not completed yet.
    Shape((i32, (i32, i32))),
    /// The GPU completes the image drawn: it is read back.
    Done,
    /// The plain cursor is hidden (by its client).
    Hide,
    /// The device is lost.
    Lost,
    /// A frame shows the cursor so, at this place: what it tells.
    Frame(Showing, Option<(i32, i32)>, Tells),
}

use Showing::{Embedded, Hidden, Plain};
use Step::{Done, Frame, Hide, Lost, Shape};
use Tells::{Image, Moved, Off};

/// An image of `side` pixels a side, at the offscreen's corner.
fn image(side: i32, pixels: Rc<[u8]>) -> SceneImage {
    SceneImage {
        key: OverlayKey(0),
        pixels,
        size: Size::new(side, side).expect("a valid size"),
        loc: Point::new(0.0, 0.0),
    }
}

/// The plain cursor's image of `side` pixels a side, its hotspot at `hotspot`, one the GPU
/// draws (as a client's surface; here a picture of the policy's, which needs no client).
fn capture((side, hotspot): (i32, (i32, i32))) -> CursorCapture {
    let bytes = usize::try_from(side * side * 4).expect("a small image");
    let picture = image(side, vec![255; bytes].into());
    let extent = Size::new(f64::from(side), f64::from(side)).expect("a valid size");
    CursorCapture {
        size: picture.size,
        hotspot: Point::new(hotspot.0, hotspot.1),
        content: CaptureContent::PolicyCursor {
            picture: SceneCursorDecoration {
                rect: Rect::from_size(extent),
                replaces: true,
                brightness: 1.0,
                picture,
            },
            plain: None,
        },
    }
}

/// The theme's image `image`, its hotspot at `hotspot`, in a capture of its size.
fn theme(image: SceneImage, hotspot: (i32, i32)) -> CursorCapture {
    CursorCapture {
        size: image.size,
        hotspot: Point::new(hotspot.0, hotspot.1),
        content: CaptureContent::Cursor(SceneCursor::Image(image)),
    }
}

/// What `meta` tells, the cursor at `place`.
fn tells(meta: &CursorMeta, place: Option<(i32, i32)>) -> Tells {
    match meta {
        CursorMeta::Off => Off,
        CursorMeta::On {
            position,
            hotspot,
            bitmap,
        } => {
            assert_eq!(Some(*position), place, "told where the frame was drawn");
            match bitmap {
                None => Moved(*hotspot),
                Some(bitmap) => {
                    assert_eq!(bitmap.width, bitmap.height, "a square image");
                    assert!(bitmap.is_carried());
                    if bitmap.width == 1 {
                        assert_eq!(*bitmap, CursorBitmap::transparent());
                    }
                    Image(bitmap.width, *hotspot)
                }
            }
        }
    }
}

/// Runs `steps` on a new cast's cursor, each frame telling what its row says.
fn run(steps: &[Step]) {
    let mut cursor = CastCursor::new(BUFFERS);
    let mut drawer = FakeCaptureDrawer::new();
    let mut changes = 0;
    for (row, step) in steps.iter().enumerate() {
        match step {
            Shape(shape) => {
                changes += 1;
                let job = cursor
                    .job(Some(capture(*shape)), Scale120::ONE, changes)
                    .unwrap_or_else(|| panic!("row {row}: an image is asked for"));
                drawer.frame(EncodeDamage::Full);
                drawer.paint_blank(job.size);
                assert_eq!(drawer.draw(job.captures), 1, "row {row}: drawn");
            }
            Done => {
                drawer.complete();
                assert!(!cursor.follow(), "row {row}: nothing asked again");
            }
            Hide => {
                changes += 1;
                assert!(cursor.job(None, Scale120::ONE, changes).is_none());
            }
            Lost => {
                drawer.lose();
                cursor.device_lost();
            }
            Frame(showing, place, want) => {
                let frame = FrameCursor {
                    place: *place,
                    showing: *showing,
                };
                let meta = cursor.meta(frame);
                cursor.told(frame, &meta);
                assert_eq!(&tells(&meta, *place), want, "row {row}");
            }
        }
    }
}

/// Today's frames (the cursor beside pixels without it; ADR-024 decision 13): an image read
/// back rides the next frame only; a hidden cursor is the invisible image, never the
/// transparent one; off the source the cursor is off.
#[test]
fn a_plain_frame_tells_an_image_read_back_once() {
    run(&[
        Shape(ARROW),
        Done,
        Frame(Plain, AT, Image(24, (6, 8))),
        Frame(Plain, AT, Moved((6, 8))),
        Frame(Plain, None, Off),
        Frame(Plain, AT, Moved((6, 8))),
        Shape(BEAM),
        Done,
        Frame(Plain, AT, Image(16, (8, 8))),
        Frame(Plain, AT, Moved((8, 8))),
        Hide,
        Frame(Hidden, AT, Image(0, (0, 0))),
        Frame(Hidden, AT, Moved((0, 0))),
        Shape(ARROW),
        Done,
        Frame(Plain, AT, Image(24, (6, 8))),
        Frame(Plain, AT, Moved((6, 8))),
    ]);
}

/// Every frame that embeds the cursor tells the transparent image (a consumer that reads
/// only its newest buffer may pass over any one of them), its hotspot the corner; the plain
/// image read back meanwhile is not told. Off the source (the picture poking onto this
/// output from the next one, D21) the cursor is off.
#[test]
fn every_frame_that_embeds_the_cursor_tells_the_transparent_image() {
    run(&[
        Shape(ARROW),
        Done,
        Frame(Embedded, AT, TRANSPARENT),
        Frame(Embedded, AT, TRANSPARENT),
        Shape(BEAM),
        Done,
        Frame(Embedded, AT, TRANSPARENT),
        Frame(Embedded, None, Off),
        Frame(Embedded, AT, TRANSPARENT),
    ]);
}

/// After the transparent image, the plain one told before (a copy kept, never the
/// transparent one) rides the first frames, as many as the stream's buffers, and no later
/// one; frames off the source carry none and do not count.
#[test]
fn the_plain_image_told_before_comes_back_on_as_many_frames_as_buffers() {
    run(&[
        Shape(ARROW),
        Done,
        Frame(Plain, AT, Image(24, (6, 8))),
        Frame(Plain, AT, Moved((6, 8))),
        Frame(Embedded, AT, TRANSPARENT),
        Frame(Embedded, AT, TRANSPARENT),
        Frame(Plain, AT, Image(24, (6, 8))),
        Frame(Plain, None, Off),
        Frame(Plain, AT, Image(24, (6, 8))),
        Frame(Plain, AT, Image(24, (6, 8))),
        Frame(Plain, AT, Image(24, (6, 8))),
        Frame(Plain, AT, Moved((6, 8))),
        Frame(Embedded, AT, TRANSPARENT),
        Frame(Plain, AT, Image(24, (6, 8))),
    ]);
}

/// An image read back while the frames embed the cursor waits, and comes back before the
/// copy of the one told earlier; one read back during the return starts it again (it rides
/// as many frames as buffers).
#[test]
fn the_newest_image_read_back_comes_back_before_the_kept_one() {
    run(&[
        Shape(ARROW),
        Done,
        Frame(Plain, AT, Image(24, (6, 8))),
        Frame(Embedded, AT, TRANSPARENT),
        Shape(BEAM),
        Done,
        Frame(Embedded, AT, TRANSPARENT),
        Frame(Plain, AT, Image(16, (8, 8))),
        Frame(Plain, AT, Image(16, (8, 8))),
        Shape(ARROW),
        Done,
        Frame(Plain, AT, Image(24, (6, 8))),
        Frame(Plain, AT, Image(24, (6, 8))),
        Frame(Plain, AT, Image(24, (6, 8))),
        Frame(Plain, AT, Image(24, (6, 8))),
        Frame(Plain, AT, Moved((6, 8))),
    ]);
}

/// The plain cursor takes another shape as the frames stop embedding (a grab's), its image
/// still on the GPU at the first frame of the return, which carries the copy: once read
/// back, the newest image rides as many frames as buffers, so that a consumer that reads
/// only its newest buffer ends on it, not on the copy (judgment-log 140, the fixup).
#[test]
fn an_image_read_back_during_the_return_rides_as_many_frames_as_buffers() {
    run(&[
        Shape(ARROW),
        Done,
        Frame(Plain, AT, Image(24, (6, 8))),
        Frame(Embedded, AT, TRANSPARENT),
        Shape(BEAM),
        Frame(Plain, AT, Image(24, (6, 8))),
        Done,
        Frame(Plain, AT, Image(16, (8, 8))),
        Frame(Plain, AT, Image(16, (8, 8))),
        Frame(Plain, AT, Image(16, (8, 8))),
        Frame(Plain, AT, Image(16, (8, 8))),
        Frame(Plain, AT, Moved((8, 8))),
    ]);
}

/// Over the transparent image the invisible one is never told (the consumer draws nothing
/// already, and may pass over an empty image): neither the one a hide left waiting when the
/// cursor shows again with its image still on the GPU, nor a copy kept of an invisible one
/// told before; the return starts with the first image that shows (judgment-log 140, the
/// fixup).
#[test]
fn the_invisible_image_is_not_told_over_the_transparent_one() {
    run(&[
        Frame(Embedded, AT, TRANSPARENT),
        Hide,
        Frame(Hidden, AT, Moved((0, 0))),
        Shape(ARROW),
        Frame(Plain, AT, Moved((0, 0))),
        Done,
        Frame(Plain, AT, Image(24, (6, 8))),
        Frame(Plain, AT, Image(24, (6, 8))),
        Frame(Plain, AT, Image(24, (6, 8))),
        Frame(Plain, AT, Image(24, (6, 8))),
        Frame(Plain, AT, Moved((6, 8))),
    ]);
    run(&[
        Shape(ARROW),
        Done,
        Frame(Plain, AT, Image(24, (6, 8))),
        Hide,
        Frame(Hidden, AT, Image(0, (0, 0))),
        Shape(BEAM),
        Frame(Embedded, AT, TRANSPARENT),
        Frame(Plain, AT, Moved((0, 0))),
        Done,
        Frame(Plain, AT, Image(16, (8, 8))),
        Frame(Plain, AT, Image(16, (8, 8))),
        Frame(Plain, AT, Image(16, (8, 8))),
        Frame(Plain, AT, Image(16, (8, 8))),
        Frame(Plain, AT, Moved((8, 8))),
    ]);
}

/// Frames off the source keep what the consumer holds: back on it still embedding, the
/// transparent image again; back without embedding, the plain image again. A cast whose
/// frames embedded the cursor only off the source (D21) never told the transparent image:
/// its consumer still holds the plain one.
#[test]
fn frames_off_the_source_keep_what_the_consumer_holds() {
    run(&[
        Shape(ARROW),
        Done,
        Frame(Plain, AT, Image(24, (6, 8))),
        Frame(Embedded, AT, TRANSPARENT),
        Frame(Embedded, None, Off),
        Frame(Embedded, AT, TRANSPARENT),
        Frame(Plain, None, Off),
        Frame(Plain, None, Off),
        Frame(Plain, AT, Image(24, (6, 8))),
    ]);
    run(&[
        Shape(ARROW),
        Done,
        Frame(Plain, AT, Image(24, (6, 8))),
        Frame(Embedded, None, Off),
        Frame(Embedded, None, Off),
        Frame(Plain, AT, Moved((6, 8))),
    ]);
}

/// A cast whose first frames embed the cursor tells the plain image read back meanwhile
/// when they stop; with no image read back yet, its consumer keeps the transparent one
/// until one is.
#[test]
fn a_cast_that_starts_embedding_tells_the_plain_image_when_it_stops() {
    run(&[
        Shape(ARROW),
        Done,
        Frame(Embedded, AT, TRANSPARENT),
        Frame(Embedded, AT, TRANSPARENT),
        Frame(Plain, AT, Image(24, (6, 8))),
        Frame(Plain, AT, Image(24, (6, 8))),
        Frame(Plain, AT, Image(24, (6, 8))),
        Frame(Plain, AT, Image(24, (6, 8))),
        Frame(Plain, AT, Moved((6, 8))),
    ]);
    run(&[
        Frame(Embedded, AT, TRANSPARENT),
        Shape(ARROW),
        Frame(Plain, AT, Moved((0, 0))),
        Done,
        Frame(Plain, AT, Image(24, (6, 8))),
        Frame(Plain, AT, Image(24, (6, 8))),
        Frame(Plain, AT, Image(24, (6, 8))),
        Frame(Plain, AT, Image(24, (6, 8))),
        Frame(Plain, AT, Moved((6, 8))),
    ]);
}

/// The plain cursor hidden when the frames stop embedding (a game hid it): the consumer
/// keeps the transparent image, also when an image asked for before the cursor hid is read
/// back after; the plain image comes back once the cursor shows again.
#[test]
fn a_hidden_cursor_keeps_the_transparent_image() {
    run(&[
        Shape(ARROW),
        Done,
        Frame(Plain, AT, Image(24, (6, 8))),
        Frame(Embedded, AT, TRANSPARENT),
        Shape(BEAM),
        Hide,
        Frame(Hidden, AT, Moved((0, 0))),
        Done,
        Frame(Hidden, AT, Moved((0, 0))),
        Hide,
        Frame(Hidden, AT, Moved((0, 0))),
        Frame(Hidden, AT, Moved((0, 0))),
        Shape(ARROW),
        Done,
        Frame(Plain, AT, Image(24, (6, 8))),
        Frame(Plain, AT, Image(24, (6, 8))),
        Frame(Plain, AT, Image(24, (6, 8))),
        Frame(Plain, AT, Image(24, (6, 8))),
        Frame(Plain, AT, Moved((6, 8))),
    ]);
}

/// A device lost while the frames embed the cursor keeps what the consumer holds: the
/// frames still tell the transparent image, and after them the plain image comes back from
/// the copy, before any image is drawn on the new device (the one drawn there then starts
/// the return again).
#[test]
fn a_device_lost_while_embedding_keeps_what_the_consumer_holds() {
    run(&[
        Shape(ARROW),
        Done,
        Frame(Plain, AT, Image(24, (6, 8))),
        Frame(Embedded, AT, TRANSPARENT),
        Shape(BEAM),
        Lost,
        Frame(Embedded, AT, TRANSPARENT),
        Frame(Plain, AT, Image(24, (6, 8))),
        Shape(BEAM),
        Done,
        Frame(Plain, AT, Image(16, (8, 8))),
        Frame(Plain, AT, Image(16, (8, 8))),
        Frame(Plain, AT, Image(16, (8, 8))),
        Frame(Plain, AT, Image(16, (8, 8))),
        Frame(Plain, AT, Moved((8, 8))),
    ]);
}

/// A plain frame's image, told at [`AT`].
fn plain_bitmap(cursor: &mut CastCursor) -> Option<(CursorBitmap, (i32, i32))> {
    let frame = FrameCursor {
        place: AT,
        showing: Plain,
    };
    let meta = cursor.meta(frame);
    cursor.told(frame, &meta);
    match meta {
        CursorMeta::On {
            bitmap: Some(bitmap),
            hotspot,
            ..
        } => Some((bitmap, hotspot)),
        _ => None,
    }
}

/// A theme's image is told from its own pixels, its red and blue in the metadata's order, with
/// no capture; not again while the theme gives the same pixels, and anew once the cursor hid,
/// another image was told, or the policy was reloaded.
#[test]
fn a_themes_image_is_told_without_a_capture() {
    let mut cursor = CastCursor::new(BUFFERS);
    let mut changes = 0;
    let mut show = |cursor: &mut CastCursor, capture: Option<CursorCapture>| {
        changes += 1;
        cursor.job(capture, Scale120::ONE, changes)
    };
    let one: Rc<[u8]> = vec![10, 20, 30, 40].into();
    let arrow = || Some(theme(image(1, Rc::clone(&one)), (3, 4)));
    let expected = CursorBitmap {
        width: 1,
        height: 1,
        pixels: vec![30, 20, 10, 40].into(),
    };

    assert!(show(&mut cursor, arrow()).is_none(), "no capture");
    assert!(!cursor.follow());
    let (first, hotspot) = plain_bitmap(&mut cursor).expect("told at once");
    assert_eq!((&first, hotspot), (&expected, (3, 4)));
    assert!(show(&mut cursor, arrow()).is_none());
    assert_eq!(plain_bitmap(&mut cursor), None, "the consumer has it");

    let beam = Some(theme(image(1, vec![1, 2, 3, 4].into()), (0, 0)));
    assert!(show(&mut cursor, beam).is_none());
    let (beam, _) = plain_bitmap(&mut cursor).expect("another image");
    assert_eq!(*beam.pixels, [3, 2, 1, 4]);

    assert!(show(&mut cursor, arrow()).is_none());
    assert_eq!(plain_bitmap(&mut cursor), Some((expected.clone(), (3, 4))));
    assert!(show(&mut cursor, None).is_none(), "hidden");
    let (hidden, _) = plain_bitmap(&mut cursor).expect("the invisible image");
    assert_eq!(hidden, CursorBitmap::invisible());
    assert!(show(&mut cursor, None).is_none());
    assert_eq!(plain_bitmap(&mut cursor), None, "the consumer has it");
    cursor.forget_image();
    assert!(show(&mut cursor, None).is_none());
    let (hidden, _) = plain_bitmap(&mut cursor).expect("its frame may have been taken back");
    assert_eq!(hidden, CursorBitmap::invisible());
    assert!(show(&mut cursor, arrow()).is_none());
    assert_eq!(plain_bitmap(&mut cursor), Some((expected.clone(), (3, 4))));
    cursor.forget_image();
    assert!(show(&mut cursor, arrow()).is_none());
    assert_eq!(plain_bitmap(&mut cursor), Some((expected.clone(), (3, 4))));

    // An image of the GPU's is drawn whole after one of the theme's, and the reverse is told.
    let mut drawer = FakeCaptureDrawer::new();
    let job = show(&mut cursor, Some(capture(ARROW))).expect("a capture");
    assert!(job.captures[0].force && job.captures[0].since.is_none());
    drawer.paint_blank(job.size);
    assert_eq!(drawer.draw(job.captures), 1);
    drawer.complete();
    assert!(!cursor.follow());
    let (drawn, _) = plain_bitmap(&mut cursor).expect("the one drawn");
    assert_eq!(drawn.width, 24);
    assert!(show(&mut cursor, arrow()).is_none());
    assert_eq!(plain_bitmap(&mut cursor), Some((expected, (3, 4))));
}

/// The image's clones share its pixels: a frame that carries it again copies none.
#[test]
fn the_frames_that_carry_an_image_share_its_pixels() {
    let mut cursor = CastCursor::new(BUFFERS);
    let arrow = theme(image(1, vec![1, 2, 3, 4].into()), (0, 0));
    assert!(cursor.job(Some(arrow), Scale120::ONE, 1).is_none());
    let (first, _) = plain_bitmap(&mut cursor).expect("told");
    let frame = |showing| FrameCursor { place: AT, showing };
    let embedded = cursor.meta(frame(Embedded));
    cursor.told(frame(Embedded), &embedded);
    let (again, _) = plain_bitmap(&mut cursor).expect("told after the transparent image");
    assert!(std::sync::Arc::ptr_eq(&first.pixels, &again.pixels));
}

/// A theme's image that does not fill the capture pixel for pixel is drawn by the GPU.
#[test]
fn a_themes_image_that_does_not_fill_its_capture_is_drawn() {
    let whole = || image(2, vec![9; 16].into());
    let larger = CursorCapture {
        size: Size::new(4, 4).expect("a size"),
        ..theme(whole(), (0, 0))
    };
    let moved = SceneImage {
        loc: Point::new(1.0, 0.0),
        ..whole()
    };
    let short = image(2, vec![9; 15].into());
    for (what, capture) in [
        ("larger", larger),
        ("moved", theme(moved, (0, 0))),
        ("short", theme(short, (0, 0))),
    ] {
        let mut cursor = CastCursor::new(BUFFERS);
        assert!(
            cursor.job(Some(capture), Scale120::ONE, 1).is_some(),
            "{what}: a capture"
        );
    }
}
