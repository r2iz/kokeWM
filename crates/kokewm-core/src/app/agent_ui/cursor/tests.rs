// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::Path;
use std::sync::Arc;

use koke_geom::{Framebuffer, Point, Rect, Scale120, Size, Transform};
use koke_text::FontLibrary;
use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::element::Element;

use super::*;
use crate::app::agent_ui::preview;
use crate::app::agent_ui::ring::WHOLE;
use crate::app::agent_ui::samples::NAMES;
use crate::app::agent_ui::typography::Typography;
use crate::app::fontconfig::Fontconfig;
use crate::elements::scanout::ScanoutTexture;
use crate::testkit::scanout_elements::text_raster;
use crate::vk_smithay::scanout_picture::ScanoutPicture;

/// The pointer of an agent without a name.
fn shapes(
    frame: OutputFrame,
    at: Location,
    peer: u64,
    desktop: bool,
    ring: u8,
) -> Option<Vec<SdfShape>> {
    let (shapes, name) = items(frame, at, peer, desktop, ring, None)?;
    assert!(name.is_none());
    Some(shapes)
}

const GRAY: [f32; 4] = [0.5, 0.5, 0.5, 1.];
const SCALES: [u32; 4] = [120, 150, 180, 240];
const INK: Color32F = Color32F::new(0.009, 0.018, 0.034, 1.);
const WHITE: Color32F = Color32F::new(1., 1., 1., 1.);
/// The tip, a wing, the notch and the other wing.
const BODY: [[f64; 2]; 4] = [[3.71, 3.71], [7.21, 19.71], [10.01, 10.01], [19.71, 7.21]];

/// An output of 400 by 240 logical px.
fn frame(scale: u32, origin: (i32, i32)) -> OutputFrame {
    wide_frame(400, scale, origin)
}

fn wide_frame(width: u32, scale: u32, origin: (i32, i32)) -> OutputFrame {
    let px = |v: u32| (v * scale / 120) as i32;
    OutputFrame::new(
        Point::new(origin.0, origin.1),
        Size::new(px(width), px(240)).unwrap(),
        Scale120::from_wire(scale).unwrap(),
        Transform::Normal,
    )
    .unwrap()
}

fn layer(shapes: &[SdfShape]) -> Vec<ScanoutItem> {
    shapes.iter().copied().map(ScanoutItem::Shape).collect()
}

struct Canvas {
    size: (u32, u32),
    bytes: Vec<u8>,
}

impl Canvas {
    fn new(frame: OutputFrame, cursors: &[Vec<SdfShape>], backdrop: [f32; 4]) -> Self {
        let layers: Vec<_> = cursors.iter().map(|shapes| layer(shapes)).collect();
        Self::over(frame, &layers, backdrop, &[])
    }

    fn over(
        frame: OutputFrame,
        layers: &[Vec<ScanoutItem>],
        backdrop: [f32; 4],
        areas: &[(Rect<i32, Framebuffer>, [f32; 4])],
    ) -> Self {
        let mode = frame.mode_size();
        let picture = ScanoutPicture::new((mode.w() as u32, mode.h() as u32), layers).unwrap();
        Self {
            size: picture.size(),
            bytes: picture.paint_over(backdrop, areas),
        }
    }

    fn pixel(&self, x: i32, y: i32) -> [u8; 4] {
        let i = (y as usize * self.size.0 as usize + x as usize) * 4;
        self.bytes[i..i + 4].try_into().unwrap()
    }

    fn count(&self, color: [u8; 4]) -> usize {
        (self.bytes.as_chunks::<4>().0.iter())
            .filter(|&&pixel| near(pixel, color))
            .count()
    }
}

fn near(a: [u8; 4], b: [u8; 4]) -> bool {
    a.iter().zip(b).all(|(&a, b)| a.abs_diff(b) <= 2)
}

fn bytes(color: Color32F) -> [u8; 4] {
    color.components().map(|v| (v * 255.).round() as u8)
}

fn one(frame: OutputFrame, at: Location, ring: u8) -> Canvas {
    Canvas::new(frame, &[shapes(frame, at, 7, false, ring).unwrap()], GRAY)
}

#[test]
fn the_tip_is_the_hotspot() {
    for scale in SCALES {
        let canvas = one(frame(scale, (0, 0)), Location::new(120., 80.), 0);
        let (x, y) = (scale as i32, (80 * scale / 120) as i32);
        let empty = canvas.pixel(0, 0);
        assert!(!near(canvas.pixel(x, y), empty), "scale {scale}");
        assert_eq!(canvas.pixel(x - 1, y - 1), empty, "scale {scale}");
    }
}

#[test]
fn the_body_has_no_holes_in_the_declared_accent() {
    let accent = PANEL.accents.control.rgba();
    let [tip, left, notch, right] = BODY;
    for scale in SCALES {
        let canvas = one(frame(scale, (0, 0)), Location::new(120., 80.), 0);
        for [a, b, c] in [[tip, left, notch], [tip, notch, right]] {
            for i in 0..=20 {
                for j in 0..=20 - i {
                    let (u, v) = (f64::from(i) / 20., f64::from(j) / 20.);
                    let mix = |a: f64, b: f64, c: f64| a + (b - a) * u + (c - a) * v;
                    let px = |v: f64| (v * f64::from(scale) / 120.).floor() as i32;
                    let (x, y) = (
                        px(120. + mix(a[0], b[0], c[0])),
                        px(80. + mix(a[1], b[1], c[1])),
                    );
                    let pixel = canvas.pixel(x, y);
                    assert!(near(pixel, accent), "scale {scale}, {x} {y}: {pixel:?}");
                }
            }
        }
    }
}

#[test]
fn a_dark_and_a_light_edge_part_it_from_its_own_color() {
    let frame = frame(240, (0, 0));
    for desktop in [false, true] {
        let accent = accent(desktop);
        let cursor = shapes(frame, Location::new(120., 80.), 7, desktop, 0).unwrap();
        let canvas = Canvas::new(frame, &[cursor], accent.components());
        // Inward from the tip.
        for (step, color) in [(0, INK), (2, WHITE), (4, accent)] {
            let pixel = canvas.pixel(240 + step, 160 + step);
            assert!(near(pixel, bytes(color)), "{step}: {pixel:?}");
        }
    }
}

#[test]
fn the_whole_desktop_has_the_other_declared_accent() {
    let frame = frame(120, (0, 0));
    let count = |desktop, color: koke_ui::Color| {
        let cursor = shapes(frame, Location::new(120., 80.), 7, desktop, 0).unwrap();
        Canvas::new(frame, &[cursor], GRAY).count(color.rgba())
    };
    let accents = PANEL.accents;
    assert!(count(false, accents.control) > 50 && count(false, accents.desktop) == 0);
    assert!(count(true, accents.desktop) > 50 && count(true, accents.control) == 0);
}

#[test]
fn a_held_button_rings_the_hotspot() {
    let frame = frame(240, (0, 0));
    let at = Location::new(120., 80.);
    let (free, held) = (one(frame, at, 0), one(frame, at, WHOLE));
    // 9 logical px from the hotspot, away from the body.
    for (x, y) in [(240 - 18, 160), (240, 160 - 18)] {
        assert_eq!(free.pixel(x, y), free.pixel(0, 0));
        assert!(near(held.pixel(x, y), PANEL.accents.control.rgba()));
    }
    // The body stays over the ring.
    assert_eq!(free.pixel(240, 160), held.pixel(240, 160));
}

#[test]
fn a_fading_ring_changes_only_its_opacity() {
    let frame = frame(150, (0, 0));
    let of = |ring| shapes(frame, Location::new(120., 80.), 7, true, ring).unwrap();
    let (free, whole, half) = (of(0), of(WHOLE), of(128));
    let bands = PANEL.cursor.ring.bands.len();
    assert_eq!(whole.len(), free.len() + bands);
    assert_eq!((&whole[bands..], &half[bands..]), (&free[..], &free[..]));
    for (whole, half) in whole[..bands].iter().zip(&half[..bands]) {
        let (
            SdfShape::Border { area, width, color },
            SdfShape::Border {
                area: half_area,
                width: half_width,
                color: half_color,
            },
        ) = (whole, half)
        else {
            panic!("{whole:?} {half:?}");
        };
        assert_eq!((area, width), (half_area, half_width));
        assert_eq!(color.a(), 1.);
        assert!(half_color.a() > 0.49 && half_color.a() < 0.51);
    }
}

/// The shapes as they were before they were declared.
#[test]
fn the_declared_cursor_keeps_its_shapes() {
    let at = Location::new(120., 80.);
    let lines = [(0, 1), (1, 2), (2, 3), (3, 0), (0, 2)];
    for scale in SCALES {
        let frame = frame(scale, (0, 0));
        let accent = accent(false);
        let mut old = Paint::new(frame);
        for (r, width, color) in [(11., 4., INK), (10., 2., accent)] {
            let ring = Area::from_edges(120. - r, 80. - r, 120. + r, 80. + r).unwrap();
            old.border(ring, r, width, color).unwrap();
        }
        let place = |[x, y]: [f64; 2]| Location::new(120. + x, 80. + y);
        for (width, color) in [(10.5, INK), (8.5, WHITE), (5.5, accent)] {
            for (from, to) in lines {
                old.line(place(BODY[from]), place(BODY[to]), width, color);
            }
        }
        let badge = Area::from_edges(133.5, 93.5, 133.5 + 21., 93.5 + 15.).unwrap();
        old.fill(badge, 7.5, INK).unwrap();
        old.border(badge, 7.5, 1.5, accent).unwrap();
        old.dots(Location::new(138.5, 97.5), 1., "12", WHITE)
            .unwrap();
        let now = shapes(frame, at, 12, false, WHOLE).unwrap();
        assert_eq!(now, old.shapes, "scale {scale}");
    }
}

#[test]
fn the_badge_tells_agents_apart() {
    let frame = frame(120, (0, 0));
    let of = |peer| shapes(frame, Location::new(120., 80.), peer, false, 0).unwrap();
    assert_eq!(of(3), of(3));
    assert_ne!(of(3), of(4));
    let width = |peer| {
        let cursor = paint(frame, Location::new(120., 80.), peer, false, 0, None).unwrap();
        cursor.pointer.geometry(1.0.into()).size.w
    };
    assert_eq!(width(12), width(3) + 6);
    assert!(paint(frame, Location::new(120., 80.), u64::MAX, true, WHOLE, None).is_some());
}

#[test]
fn a_label_of_dots_smaller_than_a_pixel_is_drawn() {
    let frame = frame(120, (0, 0));
    for dot in [0.75, 0.5, 0.25] {
        let mut paint = Paint::new(frame);
        let at = Location::new(20., 20.);
        assert!(paint.dots(at, dot, "0123456789", WHITE).is_some(), "{dot}");
        assert!(!paint.shapes.is_empty());
        for shape in &paint.shapes {
            let SdfShape::Fill { area, .. } = shape else {
                panic!("{shape:?}");
            };
            assert!(area.rect.width() > 0. && area.rect.height() > 0., "{dot}");
        }
    }
}

#[test]
fn it_turns_inward_at_every_edge() {
    let accent = PANEL.accents.control.rgba();
    for scale in SCALES {
        let frame = frame(scale, (0, 0));
        let count = |x, y| {
            let cursor = shapes(frame, Location::new(x, y), 1234, false, 0).unwrap();
            Canvas::new(frame, &[cursor], GRAY).count(accent)
        };
        let whole = count(200., 120.);
        for (x, y) in [
            (2., 2.),
            (398., 2.),
            (2., 238.),
            (398., 238.),
            (398., 120.),
            (200., 238.),
        ] {
            let seen = count(x, y);
            assert!(seen * 20 >= whole * 19, "{x} {y}: {seen} of {whole}");
        }
    }
}

#[test]
fn it_is_placed_from_the_outputs_origin() {
    let at = |x, y| Location::new(x, y);
    let origin = one(frame(150, (0, 0)), at(120., 80.), WHOLE);
    let offset = one(frame(150, (-400, -240)), at(-280., -160.), WHOLE);
    assert!(origin.bytes == offset.bytes);
}

#[test]
fn only_the_output_under_the_hotspot_shows_it() {
    let frame = frame(120, (-400, 0));
    let shown = |x, y| paint(frame, Location::new(x, y), 7, false, 0, None).is_some();
    assert!(shown(-400., 0.) && shown(-0.5, 239.5));
    assert!(!shown(0., 10.) && !shown(-401., 10.) && !shown(-10., 240.));
    assert!(!shown(f64::NAN, 10.) && !shown(f64::INFINITY, 10.));
}

/// A name as wide as `width`.
fn name(width: f64) -> SetLine {
    SetLine {
        texture: ScanoutTexture::new(text_raster("Name")),
        width,
        height: 15.,
    }
}

/// The boxes of the number and of the name, and where the name's texture is.
fn boxes(shapes: &[SdfShape], behind: &[ScanoutItem]) -> (Physical, Physical, (i32, i32)) {
    let number = shapes.iter().find_map(|shape| match shape {
        SdfShape::Fill { area, .. } => Some(area.rect),
        _ => None,
    });
    let [
        ScanoutItem::Shape(SdfShape::Fill { area, .. }),
        ScanoutItem::Texture { at, .. },
    ] = behind
    else {
        panic!("{behind:?}");
    };
    (number.unwrap(), area.rect, (at.x, at.y))
}

type Physical = Rect<f64, koke_geom::OutputPhysical>;

#[test]
fn a_name_follows_the_whole_number_and_changes_nothing_else() {
    for scale in SCALES {
        let frame = frame(scale, (0, 0));
        let k = f64::from(scale) / 120.;
        let line = name(80.);
        for ring in [0, WHOLE] {
            let at = Location::new(120., 80.);
            let (named, behind) = items(frame, at, 12, false, ring, Some(&line)).unwrap();
            assert_eq!(
                named,
                shapes(frame, at, 12, false, ring).unwrap(),
                "the same pointer"
            );
            let (number, around, text) = boxes(&named, &behind.unwrap());
            assert_eq!(around.intersection(&number), Some(number));
            assert!(f64::from(text.0) > number.right());
            assert!(f64::from(text.0) + 80. * k < around.right());
            assert!(f64::from(text.1) >= around.top().floor());
        }
    }
}

#[test]
fn a_named_pointer_turns_inward_whole_with_its_number_first() {
    let line = name(120.);
    for scale in SCALES {
        let frame = frame(scale, (-400, 100));
        let output = Rect::from_edges(0., 0., 400., 240.).unwrap();
        for x in (0..400).step_by(7) {
            for y in [2., 120., 238.] {
                let at = Location::new(f64::from(x) - 400., 100. + y);
                let (named, behind) = items(frame, at, 1234, true, 0, Some(&line)).unwrap();
                let (number, around, text) = boxes(&named, &behind.expect("there is room"));
                let k = 120. / f64::from(scale);
                let around: Rect<f64, koke_geom::GlobalLogical> = Rect::from_edges(
                    around.left() * k,
                    around.top() * k,
                    around.right() * k,
                    around.bottom() * k,
                )
                .unwrap();
                assert_eq!(around.intersection(&output), Some(around), "{x} {y}");
                assert!(number.right() < f64::from(text.0));
            }
        }
    }
}

#[test]
fn a_name_without_room_on_either_side_leaves_the_number_as_it_was() {
    let frame = OutputFrame::new(
        Point::new(0, 0),
        Size::new(300, 240).unwrap(),
        Scale120::ONE,
        Transform::Normal,
    )
    .unwrap();
    let line = name(PANEL.cursor.name.most);
    let of = |x| {
        let at = Location::new(x, 80.);
        let (named, behind) = items(frame, at, 7, false, 0, Some(&line)).unwrap();
        if behind.is_none() {
            assert_eq!(named, shapes(frame, at, 7, false, 0).unwrap());
        }
        behind.is_some()
    };
    assert!(of(20.) && of(280.));
    assert!(!of(150.));
}

#[test]
fn a_name_is_asked_for_as_someone_elses_text_in_a_line_of_its_own() {
    let name = AgentName::parse("調査 {Peer}").unwrap();
    let text = name_text(frame(150, (0, 0)), &name);
    let [line] = &text.lines[..] else {
        panic!("{text:?}");
    };
    assert_eq!(line.phrase, Phrase::outside("調査 {Peer}"));
    assert_eq!(
        (line.fit, line.room),
        (Fit::Ellipsis, PANEL.cursor.name.most)
    );
    assert_eq!(text.scale.as_f64(), 1.25);
}

/// Run by hand; it writes `target/agent-cursor-preview/*.png`: pointers of agents without a
/// name, and in `named-*.png` with each of the panel's sample names.
#[test]
#[ignore = "writes pictures in the system's fonts to look at"]
fn preview() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/agent-cursor-preview");
    std::fs::create_dir_all(&dir).unwrap();
    let mut text = Typography::default();
    text.set_fonts(FontLibrary::matched(Arc::new(Fontconfig), "ja_JP.UTF-8"));
    let backdrops = [
        [0.02, 0.03, 0.05, 1.],
        GRAY,
        [1., 1., 1., 1.],
        accent(false).components(),
        accent(true).components(),
    ];
    for (scale, name) in SCALES.into_iter().zip(["1", "1.25", "1.5", "2"]) {
        let frame = frame(scale, (0, 0));
        let px = |v: i32| v * scale as i32 / 120;
        let areas: Vec<_> = (0..)
            .zip(backdrops)
            .map(|(i, color)| {
                let area = Rect::from_edges(px(i * 80), 0, px((i + 1) * 80), px(240));
                (area.unwrap(), color)
            })
            .collect();
        let mut cursors = Vec::new();
        for column in 0..5 {
            let x = f64::from(column) * 80. + 24.;
            for (y, peer, desktop, ring) in [
                (24., 1, false, 0),
                (76., 2, false, WHOLE),
                (128., 12, true, 0),
                (180., 345, true, WHOLE),
            ] {
                cursors.push(shapes(frame, Location::new(x, y), peer, desktop, ring).unwrap());
            }
        }
        for (x, y) in [(398., 2.), (2., 238.), (398., 238.)] {
            cursors.push(shapes(frame, Location::new(x, y), 8, false, 0).unwrap());
        }
        let cursors: Vec<_> = cursors.iter().map(|shapes| layer(shapes)).collect();
        write(
            &dir.join(format!("{name}.png")),
            &Canvas::over(frame, &cursors, GRAY, &areas),
        );

        // The columns are pointers in the open, then at the right edge.
        let frame = wide_frame(480, scale, (0, 0));
        let (mut pointers, mut behind) = (Vec::new(), Vec::new());
        let all = NAMES.iter().zip([1, 23, 345, 6789]).zip(0..);
        for (((_, name), peer), row) in all {
            let set = name_text(frame, &AgentName::parse(name).unwrap());
            let line = preview::set(&mut text, &set).unwrap().remove(0);
            let y = 12. + 56. * f64::from(row);
            for (x, desktop, ring) in [(12., false, 0), (478., true, WHOLE)] {
                let at = Location::new(x, y);
                let painted = items(frame, at, peer, desktop, ring, Some(&line)).unwrap();
                pointers.push(layer(&painted.0));
                behind.extend(painted.1);
            }
        }
        behind.extend(pointers);
        write(
            &dir.join(format!("named-{name}.png")),
            &Canvas::over(frame, &behind, GRAY, &areas),
        );
    }
}

fn write(path: &Path, canvas: &Canvas) {
    let file = std::fs::File::create(path).unwrap();
    let mut encoder = png::Encoder::new(file, canvas.size.0, canvas.size.1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&canvas.bytes).unwrap();
    writer.finish().unwrap();
}
