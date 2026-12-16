// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 of the cursors' looks (m6-plan 4.8, C4): a tree's size, its raster once a scale (its
//! fills, borders and images in the UI's colors and alphas, at whole physical px), the
//! paints it leaves out, and a declared image's picture.

use koke_geom::Scale120;
use koke_policy::contract::DeclareImage;
use koke_policy::contract::ui::{UiContent, UiFill, UiLength, UiNode, UiNodeId, UiStyle, UiText};
use koke_resource::census::Census;

use super::{Look, Picture, TreeLook, byte, raster, raster_whole};
use crate::app::policy::images::{ImageBudget, ImageKey, ImageStore};

fn scale(wire: u32) -> Scale120 {
    Scale120::from_wire(wire).expect("a scale")
}

fn store() -> ImageStore<()> {
    ImageStore::new(
        &Census::default(),
        ImageBudget {
            bytes: 1 << 20,
            unpinned_bytes: 1 << 20,
            images: 16,
        },
    )
}

/// A box of `w` by `h` logical px (`None`: not px) with `style` over it.
fn sized(id: u32, w: Option<f32>, h: Option<f32>, style: UiStyle) -> UiNode {
    UiNode {
        style: Some(UiStyle {
            width: w.map(UiLength::Px),
            height: h.map(UiLength::Px),
            ..style
        }),
        ..UiNode::new(UiNodeId(id))
    }
}

/// The B, G, R, A bytes of `picture` at `(x, y)`.
fn at(picture: &Picture, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * picture.width + x) * 4) as usize;
    picture.pixels[i..i + 4].try_into().expect("4 bytes")
}

/// A tree's size is its root's width and height in px, whole, 1 to 256; without px, 24.
#[test]
fn a_trees_size_is_its_roots_px() {
    let rows = [
        (Some(20.0), Some(10.0), (20, 10)),
        (Some(20.4), Some(9.6), (20, 10)),
        (None, Some(12.0), (24, 12)),
        (Some(1000.0), Some(0.0), (256, 1)),
    ];
    for (w, h, size) in rows {
        let tree = TreeLook::new(&sized(1, w, h, UiStyle::default())).expect("a look");
        assert_eq!(tree.size(), size, "{w:?} x {h:?}");
    }
    let fraction = UiNode {
        style: Some(UiStyle {
            width: Some(UiLength::Fraction(0.5)),
            ..UiStyle::default()
        }),
        ..UiNode::new(UiNodeId(1))
    };
    assert_eq!(TreeLook::new(&fraction).expect("a look").size(), (24, 24));
}

/// The raster at a scale is round(size × scale) px a side, drawn at that scale: an opaque
/// red fill inside a 1 px blue border (inside the box's edge), premultiplied ARGB8888; a
/// child box's fill over its parent's, where the layout puts it.
#[test]
fn a_tree_rasters_its_fills_and_borders_at_the_scale() {
    let mut root = sized(
        1,
        Some(8.0),
        Some(6.0),
        UiStyle {
            fill: Some(UiFill::Solid(0xFF00_00FF)),
            border_width: Some(1.0),
            border_color: Some(0x0000_FFFF),
            padding: None,
            ..UiStyle::default()
        },
    );
    root.children.push(sized(
        2,
        Some(2.0),
        Some(2.0),
        UiStyle {
            fill: Some(UiFill::Solid(0x00FF_00FF)),
            margin: Some(koke_policy::contract::ui::UiEdges {
                top: 2.0,
                right: 0.0,
                bottom: 0.0,
                left: 3.0,
            }),
            ..UiStyle::default()
        },
    ));
    let tree = TreeLook::new(&root).expect("a look");
    let store = store();

    let one = tree.raster(scale(120), &store);
    assert_eq!((one.width, one.height, one.scale120), (8, 6, 120));
    let blue = [255, 0, 0, 255];
    let red = [0, 0, 255, 255];
    let green = [0, 255, 0, 255];
    assert_eq!(at(&one, 0, 0), blue, "the border's corner");
    assert_eq!(at(&one, 7, 5), blue);
    assert_eq!(at(&one, 1, 1), red, "inside the border");
    assert_eq!(at(&one, 3, 2), green, "the child, 3 right and 2 down");
    assert_eq!(at(&one, 4, 3), green);
    assert_eq!(at(&one, 5, 3), red, "right of the child");

    let two = tree.raster(scale(240), &store);
    assert_eq!((two.width, two.height, two.scale120), (16, 12, 240));
    assert_eq!(at(&two, 1, 1), blue, "the border is 2 px at scale 2");
    assert_eq!(at(&two, 2, 2), red);
    assert_eq!(at(&two, 6, 4), green);
    assert_eq!(at(&two, 9, 7), green);
    assert_eq!(at(&two, 10, 8), red);

    let one_half = tree.raster(scale(180), &store);
    assert_eq!((one_half.width, one_half.height), (12, 9));
}

/// The UI's alphas: a fill at half the opacity is premultiplied at half, and so is what is
/// under it through it (source-over).
#[test]
fn a_trees_opacity_premultiplies_its_paints() {
    let root = sized(
        1,
        Some(2.0),
        Some(2.0),
        UiStyle {
            fill: Some(UiFill::Solid(0xFFFF_FFFF)),
            opacity: Some(0.5),
            ..UiStyle::default()
        },
    );
    let picture = TreeLook::new(&root)
        .expect("a look")
        .raster(scale(120), &store());
    assert_eq!(at(&picture, 0, 0), [128, 128, 128, 128]);
}

/// A node's declared image is stretched over its box, premultiplied as declared; its texts
/// (and icons, shadows, gradients) are not drawn: a tree of a text alone is transparent.
#[test]
fn a_tree_draws_its_images_and_leaves_its_texts_out() {
    let rgba: Vec<u8> = [[255, 0, 0, 255], [0, 0, 255, 255]]
        .into_iter()
        .flatten()
        .collect();
    let key = ImageKey::of(2, 1, 120, &rgba);
    let mut store = store();
    store
        .declare(DeclareImage {
            key: key.as_bytes().to_vec(),
            width: 2,
            height: 1,
            scale120: 120,
            rgba,
        })
        .expect("held");
    let mut root = sized(1, Some(4.0), Some(2.0), UiStyle::default());
    root.children.push(UiNode {
        content: UiContent::ImageKey(key.as_bytes().to_vec()),
        ..sized(2, Some(4.0), Some(2.0), UiStyle::default())
    });
    let tree = TreeLook::new(&root).expect("a look");
    assert_eq!(Look::Tree(tree.into()).images(), [key], "pinned with it");
    let tree = TreeLook::new(&root).expect("a look");
    let picture = tree.raster(scale(120), &store);
    assert_eq!(at(&picture, 0, 0), [0, 0, 255, 255], "the red texel");
    assert_eq!(at(&picture, 3, 1), [255, 0, 0, 255], "the blue texel");

    let text = UiNode {
        content: UiContent::Text(UiText::Literal("A".into())),
        ..sized(1, Some(8.0), Some(8.0), UiStyle::default())
    };
    let picture = TreeLook::new(&text)
        .expect("a look")
        .raster(scale(120), &store);
    assert!(picture.pixels.iter().all(|b| *b == 0), "no text drawn");
}

/// A declared image's picture is its pixels as they are, at its own scale, as ARGB8888.
#[test]
fn an_images_picture_is_its_pixels_at_its_scale() {
    let rgba = vec![10, 20, 30, 40];
    let key = ImageKey::of(1, 1, 240, &rgba);
    let mut store = store();
    store
        .declare(DeclareImage {
            key: key.as_bytes().to_vec(),
            width: 1,
            height: 1,
            scale120: 240,
            rgba,
        })
        .expect("held");
    let picture = Picture::of_image(store.image(key.as_bytes()).expect("held"));
    assert_eq!(&picture.pixels[..], [30, 20, 10, 40]);
    assert_eq!(picture.logical_size(), (0.5, 0.5));
}

/// A tree's raster is at most 256 px a side (its memory and its time on the loop bounded):
/// past that, it is rasterized at the largest scale (in 120ths) that keeps it within, which
/// its picture names, so that its logical size stays and the tile stretches it.
#[test]
fn a_trees_raster_stays_within_256_px_a_side() {
    let root = sized(
        1,
        Some(200.0),
        Some(100.0),
        UiStyle {
            fill: Some(UiFill::Solid(0xFFFF_FFFF)),
            ..UiStyle::default()
        },
    );
    let tree = TreeLook::new(&root).expect("a look");
    let picture = tree.raster(scale(360), &store());
    assert_eq!(
        (picture.width, picture.height, picture.scale120),
        (255, 127, 153),
        "200 x 100 at 153/120"
    );
    assert_eq!(
        picture.logical_size(),
        (200.0, 100.0),
        "the tree's own size, not 255 x 127 at 153/120 (cp-m6-4-review I2-2)"
    );
    assert_eq!(at(&picture, 254, 126), [255; 4]);
    let small = tree.raster(scale(120), &store());
    assert_eq!((small.width, small.height, small.scale120), (200, 100, 120));
}

/// m8-plan 3.2, J-8434: a live tree's images and whether it draws are its scenes' at rest and
/// pressed together (an image of its pressed style is pinned with it, a tree that paints only
/// while pressed draws); a tree that is not live reads its scene at rest alone, as before.
#[test]
fn a_live_tree_reads_its_scenes_at_rest_and_pressed() {
    let key = ImageKey::of(1, 1, 120, &[9; 4]);
    let pressed_image = UiNode {
        pressed: Some(UiStyle {
            fill: Some(UiFill::Image(koke_policy::contract::ui::UiImageFill {
                image_key: key.as_bytes().to_vec(),
                anchor: None,
                fit: None,
                opacity: None,
            })),
            ..UiStyle::default()
        }),
        ..sized(1, Some(8.0), Some(8.0), UiStyle::default())
    };
    let live = TreeLook::live(&pressed_image).expect("a look");
    assert!(live.draws(), "it paints while pressed");
    assert!(live.live_scenes().is_some());
    assert_eq!(Look::Tree(live.into()).images(), [key]);
    let at_rest = TreeLook::new(&pressed_image).expect("a look");
    assert!(!at_rest.draws());
    assert!(at_rest.live_scenes().is_none());
    assert_eq!(Look::Tree(at_rest.into()).images(), []);

    let both = UiNode {
        style: Some(UiStyle {
            width: Some(UiLength::Px(8.0)),
            height: Some(UiLength::Px(8.0)),
            fill: Some(UiFill::Image(koke_policy::contract::ui::UiImageFill {
                image_key: key.as_bytes().to_vec(),
                anchor: None,
                fit: None,
                opacity: None,
            })),
            ..UiStyle::default()
        }),
        ..pressed_image
    };
    let live = TreeLook::live(&both).expect("a look");
    assert_eq!(
        Look::Tree(live.into()).images(),
        [key],
        "an image of both scenes once"
    );
}

/// The golden's tree (J-8469): a 64 px root, rounded and bordered, over a rounded, bordered box,
/// a declared image of `key` and a small dot, at places and of sizes that are not whole px,
/// each child turned by `turn` degrees and scaled by `scale` about its center, and moved by a
/// fraction of a px.
fn golden(key: &ImageKey, turn: f32, scale: (f32, f32)) -> UiNode {
    use koke_policy::contract::ui::{UiEdges, UiVec2};
    let child = |id: u32, at: (f32, f32), size: (f32, f32), style: UiStyle| UiNode {
        style: Some(UiStyle {
            width: Some(UiLength::Px(size.0)),
            height: Some(UiLength::Px(size.1)),
            margin: Some(UiEdges {
                top: at.1,
                right: 0.0,
                bottom: 0.0,
                left: at.0,
            }),
            rotation: Some(turn),
            scale: Some(UiVec2 {
                x: scale.0,
                y: scale.1,
            }),
            offset: Some(UiVec2 { x: 0.37, y: -0.61 }),
            ..style
        }),
        ..UiNode::new(UiNodeId(id))
    };
    let mut root = sized(
        1,
        Some(64.0),
        Some(64.0),
        UiStyle {
            fill: Some(UiFill::Solid(0x2040_6080)),
            border_width: Some(2.0),
            border_color: Some(0xFFFF_FFFF),
            corner_radius: Some(10.0),
            ..UiStyle::default()
        },
    );
    root.children.push(child(
        2,
        (5.25, 7.5),
        (20.3, 13.7),
        UiStyle {
            fill: Some(UiFill::Solid(0xFF00_00FF)),
            border_width: Some(1.5),
            border_color: Some(0x0000_FFFF),
            corner_radius: Some(4.5),
            ..UiStyle::default()
        },
    ));
    root.children.push(UiNode {
        content: koke_policy::contract::ui::UiContent::ImageKey(key.as_bytes().to_vec()),
        ..child(3, (3.3, 21.1), (9.6, 9.6), UiStyle::default())
    });
    root.children.push(child(
        4,
        (2.7, 30.4),
        (4.2, 4.2),
        UiStyle {
            fill: Some(UiFill::Solid(0x00FF_00FF)),
            corner_radius: Some(2.1),
            opacity: Some(0.7),
            ..UiStyle::default()
        },
    ));
    root
}

/// J-8469: a raster walks each item's bounding box alone (the box widened by its edge's ramp in
/// its own space, mapped, a pixel more), and its pictures are those of a walk of every pixel,
/// byte for byte: still, turned, scaled unevenly (3 across and 0.3 down, and the other way
/// round), at places that are not whole px, at four scales; and it walks fewer pixels.
#[test]
fn a_bounded_raster_keeps_the_bytes_of_a_walk_of_every_pixel() {
    // Premultiplied: no channel above its alpha.
    let rgba: Vec<u8> = (0..16_u32)
        .flat_map(|i| {
            let a = (i * 37 % 256) as u8;
            [a / 2, a, a / 3, a]
        })
        .collect();
    let key = ImageKey::of(4, 4, 120, &rgba);
    let mut store = store();
    store
        .declare(DeclareImage {
            key: key.as_bytes().to_vec(),
            width: 4,
            height: 4,
            scale120: 120,
            rgba,
        })
        .expect("held");
    let shapes = [
        ("still", 0.0, (1.0, 1.0)),
        ("turned", 33.0, (1.0, 1.0)),
        ("uneven", 0.0, (3.0, 0.3)),
        ("uneven and turned", -71.0, (0.4, 2.5)),
    ];
    for (name, turn, uneven) in shapes {
        let tree = TreeLook::new(&golden(&key, turn, uneven)).expect("a look");
        for wire in [120, 150, 180, 240] {
            let items = tree.scene().items();
            let bounded = raster(items, tree.size(), scale(wire), &store);
            let whole = raster_whole(items, tree.size(), scale(wire), &store);
            assert!(
                bounded.walked() < whole.walked(),
                "{name} at {wire}: it walks fewer ({} of {})",
                bounded.walked(),
                whole.walked()
            );
            let (bounded, whole) = (bounded.into_picture(), whole.into_picture());
            let differ = bounded
                .pixels
                .iter()
                .zip(whole.pixels.iter())
                .filter(|(a, b)| a != b)
                .count();
            assert_eq!(differ, 0, "{name} at {wire}: bytes that differ");
            assert_eq!((bounded.width, bounded.height), (whole.width, whole.height));
        }
    }
}

/// J-8470: a picture's channel is rounded half up exactly as `round` rounds it, around every
/// half step, the f32 just under a half at 0 included (a half added in f32 would make it 1).
#[test]
fn a_pictures_bytes_round_as_round_does() {
    for k in 0..=255_u32 {
        let half = ((k as f32 + 0.5) / 255.0).to_bits();
        for bits in half - 3000..half + 3000 {
            let v = f32::from_bits(bits);
            let rounded = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            assert_eq!(byte(v), rounded, "{v:e}");
        }
    }
    assert_eq!(byte(0.001_960_784_2), 0, "0.49999997 is 0");
    assert_eq!((byte(-1.0), byte(2.0), byte(f32::NAN)), (0, 255, 0));
}
