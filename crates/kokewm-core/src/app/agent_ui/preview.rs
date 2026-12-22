// SPDX-License-Identifier: GPL-3.0-or-later
//! Pictures of the consent controls as they are painted, for a look at them without a GPU or
//! a session: the real panels and system fonts, through the scanout's own conversion onto
//! koke-render's CPU reference. Run by hand; it writes `target/panel-preview/*.png`.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use koke_geom::{Framebuffer, OutputFrame, Rect, Scale120};
use koke_gpu::Fourcc;
use koke_render::EncodeDamage;
use koke_render::ops::{DrawOp, Filter, Premultiplied, ScanoutOp, TextureColor, TextureDraw};
use koke_render::reference::{Image8, RefFrame, RefTexture};
use koke_text::FontLibrary;
use smithay::utils::{Physical, Rectangle, Transform};

use super::View;
use super::rich::Rich;
use super::samples::samples;
use super::typography::{BitmapReason, SetLine, TextSet, Typeset, Typography};
use crate::elements::scanout::ScanoutItem;
use crate::input::OutputId;
use crate::vk_smithay::frame_ops::FrameSpace;

const BACKDROP: [f32; 4] = [0.42, 0.45, 0.50, 1.];
const WINDOW: [f32; 4] = [0.74, 0.76, 0.79, 1.];

/// A picture to paint on any thread.
struct Picture {
    path: PathBuf,
    size: (u32, u32),
    windows: Vec<Rect<i32, Framebuffer>>,
    ops: Vec<ScanoutOp<RefTexture>>,
}

#[test]
#[ignore = "writes pictures in the system's fonts to look at"]
fn preview() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/panel-preview");
    std::fs::create_dir_all(&dir).unwrap();
    let mut text = Typography::default();
    text.set_fonts(FontLibrary::system("ja_JP.UTF-8"));
    let (mut pictures, mut problems) = (Vec::new(), Vec::new());
    for (scale, name) in [(120, "1"), (150, "1.25"), (180, "1.5"), (240, "2")] {
        for sample in samples(Scale120::from_wire(scale).unwrap()) {
            let name = format!("{}-{name}", sample.name);
            let Some(rich) = Rich::new(&sample.view, sample.language) else {
                eprintln!("{name}: does not fit, the bitmap panel is shown");
                continue;
            };
            let lines = match set(&mut text, rich.set()) {
                Ok(lines) => lines,
                Err(problem) => {
                    problems.push(format!("{name}: {problem}"));
                    continue;
                }
            };
            let frame = sample.view.frame;
            match (rich.items(frame, &lines)).and_then(|layers| scanout_ops(frame, &layers)) {
                Some(ops) => pictures.push(Picture {
                    path: dir.join(format!("{name}.png")),
                    size: size(frame),
                    windows: windows(&sample.view),
                    ops,
                }),
                None => problems.push(format!("{name}: cannot be painted")),
            }
        }
    }
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(6));
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                while let Some(picture) = pictures.get(next.fetch_add(1, Ordering::Relaxed)) {
                    picture.write();
                }
            });
        }
    });
    eprintln!("{} pictures in {}", pictures.len(), dir.display());
    assert!(problems.is_empty(), "{problems:#?}");
    assert!(!pictures.is_empty());
}

/// `set` in fonts, or why not and for which of its lines.
fn set(text: &mut Typography, set: &TextSet) -> Result<Vec<Rc<SetLine>>, String> {
    let reason = match settled(text, set) {
        Typeset::Fonts(lines) => return Ok(lines),
        Typeset::Bitmap(reason) => reason,
    };
    let refused: Vec<_> = (set.lines.iter())
        .filter(|&line| {
            let alone = TextSet {
                scale: set.scale,
                lines: vec![line.clone()],
            };
            matches!(settled(text, &alone), Typeset::Bitmap(_))
        })
        .collect();
    Err(format!("{reason:?}: {refused:#?}"))
}

fn settled(text: &mut Typography, set: &TextSet) -> Typeset {
    let mut typeset = text.typeset(OutputId(0), set);
    for _ in 0..10_000 {
        if text.poll() {
            typeset = text.typeset(OutputId(0), set);
        }
        if !matches!(typeset, Typeset::Bitmap(BitmapReason::Loading)) {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    typeset
}

fn size(frame: OutputFrame) -> (u32, u32) {
    let size = frame.mode_size();
    (size.w() as u32, size.h() as u32)
}

fn windows(view: &View) -> Vec<Rect<i32, Framebuffer>> {
    let origin = view.frame.origin();
    let scale = view.frame.scale().as_f64();
    let px = |v: f64, origin: i32| ((v - f64::from(origin)) * scale).round() as i32;
    (view.windows.values())
        .filter_map(|(_, area)| *area)
        .filter_map(|r| {
            Rect::from_edges(
                px(r.left(), origin.x()),
                px(r.top(), origin.y()),
                px(r.right(), origin.x()),
                px(r.bottom(), origin.y()),
            )
            .ok()
        })
        .collect()
}

/// What the scanout is asked to draw for `layers` on an upright output; `None` if an item
/// draws nothing.
fn scanout_ops(
    frame: OutputFrame,
    layers: &[Vec<ScanoutItem>],
) -> Option<Vec<ScanoutOp<RefTexture>>> {
    let (w, h) = size(frame);
    let output = Rectangle::<i32, Physical>::from_size((w as i32, h as i32).into());
    let space = FrameSpace {
        output_size: output.size,
        render_transform: Transform::Normal,
    };
    let op = |item: &ScanoutItem| match item {
        ScanoutItem::Shape(shape) => space.shape_on_scanout(shape, output, &[output]),
        ScanoutItem::Texture { texture, at, tint } => {
            let raster = texture.raster();
            let (width, height) = raster.size_px();
            let place = Rectangle::new(*at, (width as i32, height as i32).into());
            let image = Image8 {
                width,
                height,
                stride: width * 4,
                format: Fourcc::ABGR8888,
                bytes: raster.pixels().to_vec(),
            };
            space.texture_on_scanout(RefTexture { image }, place, *tint, output, &[output])
        }
    };
    layers.iter().flatten().map(op).collect()
}

impl Picture {
    fn write(&self) {
        let (width, height) = self.size;
        let whole = Rect::from_edges(0, 0, width as i32, height as i32).unwrap();
        let mut frame = RefFrame::new(width, height, Fourcc::ABGR8888);
        frame.record(DrawOp::Clear {
            color: Premultiplied(BACKDROP),
            at: vec![whole],
        });
        for &dst in &self.windows {
            frame.record(DrawOp::Solid {
                dst,
                damage: vec![whole],
                color: Premultiplied(WINDOW),
            });
        }
        for op in &self.ops {
            frame.record(on_scene(op.clone()));
        }
        let image = frame.finish(&EncodeDamage::Full, None);
        let file = std::fs::File::create(&self.path).unwrap();
        let mut encoder = png::Encoder::new(file, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&image.bytes).unwrap();
        writer.finish().unwrap();
    }
}

/// `op` as the same draw on the scene, which an SDR encode leaves alone.
fn on_scene(op: ScanoutOp<RefTexture>) -> DrawOp<RefTexture> {
    match op {
        ScanoutOp::Shape {
            shape,
            map,
            clip,
            damage,
        } => DrawOp::Sdf {
            shape,
            map,
            clip,
            damage,
        },
        ScanoutOp::Texture {
            mut tex,
            dst,
            uv_transform,
            tint,
            damage,
        } => {
            // The scene's texture draw has an opacity only.
            for pixel in tex.image.bytes.as_chunks_mut::<4>().0 {
                for (value, tint) in pixel.iter_mut().zip(tint.0) {
                    *value = (f32::from(*value) * tint).round() as u8;
                }
            }
            let (w, h) = (tex.image.width.into(), tex.image.height.into());
            DrawOp::Texture {
                draw: TextureDraw {
                    src: Rect::from_edges(0., 0., w, h).unwrap(),
                    dst,
                    uv_transform,
                    y_invert: false,
                    added_rows: 0,
                    alpha: 1.,
                    filter: Filter::Nearest,
                    color: TextureColor::BLEND_SPACE,
                },
                tex,
                damage,
                blend: true,
            }
        }
    }
}
