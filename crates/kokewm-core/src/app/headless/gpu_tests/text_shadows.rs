// SPDX-License-Identifier: GPL-3.0-or-later
//! L3 (m8-plan 3.1's L3 row): a policy's text shadows on the real GPU, in the headless mode,
//! read back by an independent device. The decoration is declared as a host of stage 5
//! declares it (`UiDeclare` of slot 1, checked at version 5) over every server-side-decorated
//! window: a black bar of [`BAR`] px whose one text node is a literal, over the client's white.
//! Three outputs side by side at the scales 1, 1.5 and 2 each show one such window; each test
//! draws the bar's text two ways and compares the two pictures of each output:
//!
//! - a hard text shadow (radius 0, spread 0) of a text drawn transparent is the text itself,
//!   moved by the offset rounded to physical px (±1 code);
//! - a glow (radius [`GLOW`]: σ = radius × scale / 3 stays under 3 physical px, the product's
//!   sampled Gaussian) is the hard shadow blurred by an f64 Gaussian on the CPU, its centre and
//!   its tail (±2 codes);
//! - a color glyph (the bundled Noto Color Emoji's squares) casts its alpha in the shadow's
//!   color, never its own colors;
//! - after injected device losses (ADR-021) the same pictures show again (a white glow under a
//!   red hard shadow), with the same census of `gpu.image.ui_text_shadow` (whether the masks
//!   kept on the CPU were uploaded or rastered again, neither tells: G2-7);
//! - a hard shadow that reaches past the window's frame onto the next output is drawn there
//!   (m8-plan chapter 8's reach row: one window, its title at its bar's right end).
//!
//! A text "drawn transparent" has its color's alpha 0: its raster is asked as the opaque
//! color's and drawn at alpha 0, and the color's alpha is never the shadow's (J-8404).

use std::time::Duration;

use koke_geom::{Point, Rect};
use koke_gpu::census_keys::DEVICES;
use koke_gpu::testing::{GpuTestEnv, SecondDevice};
use koke_policy::contract::ui::{
    UiAlign, UiContent, UiDecoration, UiDirection, UiEdges, UiFill, UiInsets, UiJustify, UiLength,
    UiNode, UiNodeId, UiSlotKind, UiStyle, UiText, UiTextShadow,
};
use koke_policy::contract::{Command, UiDeclare, UiSlotId};
use koke_render::reference::Image8;

use super::Session;
use super::losses::{count, iterate_until, window_ids};
use crate::app::cli::ValidationMode;
use crate::app::headless::bar_pictures::{bar_rows, from, is_moved, rgb, same_bar};
use crate::app::ipc::IpcTarget as _;
use crate::app::policy::bridge::Effect;
use crate::app::recovery::{RealLoss, Recovery, RecoveryLimits, RecoveryPolicy};
use crate::app::ui::text_cache::UI_TEXT_SHADOW_TEXTURES;
use crate::testkit::client::{DecorationMode, ShmContents, TestClient};
use crate::wm::ops::WmOp;

/// The three outputs, left to right, each 480x200 logical: scale 1, 1.5 and 2.
const OUTPUTS: &str = "480x200@60,720x300@60:1.5,960x400@60:2";
/// Their scales, in 120ths, and their logical width.
const SCALES: [u32; 3] = [120, 180, 240];
const WIDTH: f64 = 480.0;
/// The bar's height and the text's size, logical px.
const BAR: f32 = 48.0;
const FONT: f32 = 16.0;
/// Each window's white buffer, and where its frame is placed on its output (logical px).
const CLIENT: (i32, i32) = (360, 60);
const AT: (f64, f64) = (20.0, 20.0);
/// The bar's text.
const TEXT: &str = "kokeWM shadows";
/// The color glyphs' text: a red square and a blue one (the bundled Noto Color Emoji's).
const SQUARES: &str = "🟥🟦";
const BLACK: u32 = 0x0000_00FF;
const WHITE: u32 = 0xFFFF_FFFF;
const RED: u32 = 0xFF00_00FF;
/// A text drawn transparent: white or red of alpha 0.
const UNSEEN: u32 = 0xFFFF_FF00;
const RED_UNSEEN: u32 = 0xFF00_0000;
/// The hard shadow's offset, logical px.
const OFFSET: (f32, f32) = (3.0, 2.0);
/// The glow's radius: σ = 4 × scale / 3 is 1.33, 2 and 2.67 physical px at the three scales.
const GLOW: f32 = 4.0;
/// How many times a test reads an output while it waits for what it is to show.
const TRIES: usize = 300;

/// A text shadow of `color`, `radius` and `offset`, no spread, blended normally.
fn shadow(color: u32, radius: f32, offset: (f32, f32)) -> UiTextShadow {
    UiTextShadow {
        color,
        radius,
        offset_x: offset.0,
        offset_y: offset.1,
        spread: 0.0,
        blend: None,
    }
}

/// The declaration of slot 1 at `revision`: over every server-side-decorated window, a black
/// bar of [`BAR`] px whose text node shows `text` in `color` with `shadows` (present, maybe
/// empty), its left 24 px in, over the client area.
fn declaration(revision: u32, text: &str, color: u32, shadows: Vec<UiTextShadow>) -> Command {
    let black = || Some(UiFill::Solid(BLACK));
    let label = UiNode {
        content: UiContent::Text(UiText::Literal(text.into())),
        style: Some(UiStyle {
            color: Some(color),
            font_size: Some(FONT),
            text_shadows: Some(shadows),
            ..UiStyle::default()
        }),
        ..UiNode::new(UiNodeId(3))
    };
    let bar = UiNode {
        children: vec![label],
        style: Some(UiStyle {
            height: Some(UiLength::Px(BAR)),
            direction: Some(UiDirection::Row),
            align_items: Some(UiAlign::Center),
            padding: Some(UiEdges {
                top: 0.0,
                right: 0.0,
                bottom: 0.0,
                left: 24.0,
            }),
            fill: black(),
            ..UiStyle::default()
        }),
        ..UiNode::new(UiNodeId(2))
    };
    let client = UiNode {
        content: UiContent::ClientArea,
        ..UiNode::new(UiNodeId(4))
    };
    let decoration = UiDecoration {
        window_match: None,
        insets: Some(UiInsets {
            top: BAR as u32,
            right: 0,
            bottom: 0,
            left: 0,
        }),
        root: UiNode {
            children: vec![bar, client],
            style: Some(UiStyle {
                direction: Some(UiDirection::Column),
                fill: black(),
                ..UiStyle::default()
            }),
            ..UiNode::new(UiNodeId(1))
        },
        space: None,
        insets_cases: Vec::new(),
        default_package: false,
        rebuild_on: None,
    };
    Command::UiDeclare(Box::new(UiDeclare {
        slot: UiSlotId(1),
        kind: Some(UiSlotKind::Decoration(decoration)),
        revision,
    }))
}

/// The policy's commands `declaration` as a host of stage 5 sends them.
fn declare(s: &mut Session, declaration: Command) {
    (s.app.runtime.state_mut()).apply_commands(vec![declaration], 5);
}

/// The headless mode on [`OUTPUTS`] (with `--debug-allow-gpu-lost` and losses back to back
/// when `losses`), `first` declared, and a window on each output, its frame at [`AT`]; also
/// their client.
fn session(env: &GpuTestEnv, losses: bool, first: Command) -> (Session, TestClient) {
    let args: &[&str] = if losses {
        &["--debug-allow-gpu-lost"]
    } else {
        &[]
    };
    let mut s = Session::start_with(env, OUTPUTS, ValidationMode::Fatal, args);
    if losses {
        s.app.recovery = Recovery::new(RecoveryPolicy {
            limits: RecoveryLimits {
                window: Duration::from_millis(1),
                ..RecoveryLimits::DEBUG
            },
            real_loss: RealLoss::Exit,
        });
    }
    let mut client = s.connect();
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    declare(&mut s, first);
    for output in 0..SCALES.len() {
        map(&mut s, &mut client, output);
    }
    (s, client)
}

/// Maps a white window in a server-side decoration (the policy's) and places its frame at
/// [`AT`] on output `output`. Its buffer commit is applied before the outputs settle (a round
/// trip after it): once the outputs' screens are known, the commits of a window not shown yet
/// ask no output for a frame (judgment-log 146.5), so the outputs may have settled before the
/// client's commit is read, and the window would be placed before it has its size.
fn map(s: &mut Session, client: &mut TestClient, output: usize) {
    let before = window_ids(s);
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client
        .decorate(toplevel, Some(DecorationMode::Server))
        .expect("a decoration");
    client.commit(toplevel).expect("the initial commit");
    s.until(client, "the toplevel is configured", |_, c| {
        c.is_configured(toplevel)
    });
    let (width, height) = CLIENT;
    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::White { width, height })
        .expect("the buffer commit");
    let applied = client.sync();
    s.until(client, "the buffer commit is applied", |_, c| {
        c.is_synced(applied)
    });
    s.until(client, "the outputs settle", |s, _| s.settled());
    let id = *window_ids(s)
        .iter()
        .find(|id| !before.contains(id))
        .expect("the new window");
    let size = (s.app.runtime.state().windows())
        .rect(id)
        .expect("placed")
        .size();
    let at = Point::new(WIDTH * output as f64 + AT.0, AT.1);
    let frame = Rect::new(at, size).expect("a frame");
    (s.app.runtime.state_mut()).apply_effect(Effect::Wm(WmOp::Place(id, frame)));
    s.until(client, "the outputs settle", |s, _| s.settled());
}

/// What output `output` shows once `ready` holds of it, read whenever the session settled
/// after a few iterations (the text worker's results come in between), up to [`TRIES`]
/// reads; else the last read, for the checks to say what is wrong.
fn shown(
    s: &mut Session,
    client: &mut TestClient,
    second: &SecondDevice,
    output: usize,
    ready: impl Fn(&Image8) -> bool,
) -> Image8 {
    let mut last = None;
    for _ in 0..TRIES {
        for _ in 0..3 {
            s.iterate(Some(client));
        }
        s.until(client, "the outputs settle", |s, _| s.settled());
        let image = s.screen(output, second);
        if ready(&image) {
            return image;
        }
        last = Some(image);
    }
    last.expect("a frame read")
}

/// The pixels of the bar where any channel is above 8.
fn lit(image: &Image8) -> usize {
    let rows = bar_rows(image).unwrap_or(image.height);
    (0..rows)
        .flat_map(|y| (0..image.width).map(move |x| (x, y)))
        .filter(|&(x, y)| rgb(image, x, y).iter().any(|&c| c > 8))
        .count()
}

/// `offset` (logical) at the scale `wire` (120ths), rounded to physical px as kokeWM places
/// a text shadow.
fn physical(offset: (f32, f32), wire: u32) -> (i32, i32) {
    let k = f64::from(wire) / 120.0;
    (
        (f64::from(offset.0) * k).round() as i32,
        (f64::from(offset.1) * k).round() as i32,
    )
}

/// The bar of `hard` (a white hard shadow over black: the coverage) blurred by a Gaussian of
/// `sigma` physical px, cut at ceil(3σ) each side and normalized, in f64: each pixel's code.
fn blurred(hard: &Image8, rows: u32, sigma: f64) -> Vec<f64> {
    let taps = (3.0 * sigma).ceil() as i64;
    let mut weights: Vec<f64> = (-taps..=taps)
        .map(|i| (-((i * i) as f64) / (2.0 * sigma * sigma)).exp())
        .collect();
    let sum: f64 = weights.iter().sum();
    weights.iter_mut().for_each(|w| *w /= sum);
    let (w, h) = (i64::from(hard.width), i64::from(rows));
    let at = |x: i64, y: i64| (y * w + x) as usize;
    let coverage: Vec<f64> = (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .map(|(x, y)| f64::from(rgb(hard, x as u32, y as u32)[0]))
        .collect();
    let pass = |from: &[f64], step: (i64, i64)| -> Vec<f64> {
        let mut to = vec![0.0; from.len()];
        for y in 0..h {
            for x in 0..w {
                to[at(x, y)] = (-taps..=taps)
                    .zip(&weights)
                    .map(|(i, wt)| {
                        let (sx, sy) = (x + i * step.0, y + i * step.1);
                        if (0..w).contains(&sx) && (0..h).contains(&sy) {
                            from[at(sx, sy)] * wt
                        } else {
                            0.0
                        }
                    })
                    .sum();
            }
        }
        to
    };
    pass(&pass(&coverage, (1, 0)), (0, 1))
}

/// Whether `glow`'s bar is `hard`'s blurred by a Gaussian of `sigma` physical px (the CPU's
/// reference) within `codes`, grey, with a tail (glowing pixels where the hard shadow has
/// none); else the first pixel that is not, or why the bars cannot be compared
/// ([`same_bar`]).
fn is_blurred(hard: &Image8, glow: &Image8, sigma: f64, codes: f64) -> Result<(), String> {
    let rows = same_bar(hard, glow)?;
    let reference = blurred(hard, rows, sigma);
    let mut tail = 0;
    for y in 0..rows {
        for x in 0..glow.width {
            let got = rgb(glow, x, y);
            let want = reference[(y * glow.width + x) as usize];
            if got.iter().any(|&c| (f64::from(c) - want).abs() > codes) {
                return Err(format!("({x}, {y}): {got:?}, the reference's {want:.2}"));
            }
            if rgb(hard, x, y) == [0; 3] && got[0] >= 3 {
                tail += 1;
            }
        }
    }
    if tail < lit(hard) / 2 {
        return Err(format!(
            "a tail of {tail} pixels for {} lit by the hard shadow",
            lit(hard)
        ));
    }
    Ok(())
}

/// Whether `cast`'s bar is the alpha of `glyphs`'s color glyphs (drawn alone over black)
/// moved by `by`, in white: grey everywhere, at least as bright as the glyphs' brightest
/// channel (a premultiplied color is at most its alpha), dark where they are, and full white
/// under their opaque colors; else the first pixel that is not, or why the bars cannot be
/// compared ([`same_bar`]). Gives how many opaque colored pixels it saw.
fn casts_alpha(glyphs: &Image8, cast: &Image8, by: (i32, i32)) -> Result<usize, String> {
    let rows = same_bar(glyphs, cast)?;
    let mut opaque = 0;
    for y in 0..rows {
        for x in 0..cast.width {
            let got = rgb(cast, x, y);
            let (low, high) = (got.iter().min().copied(), got.iter().max().copied());
            let (low, high) = (low.unwrap_or(0), high.unwrap_or(0));
            if high - low > 2 {
                return Err(format!("({x}, {y}): {got:?} is not grey"));
            }
            let want =
                from(x, y, by, glyphs.width, rows).map_or([0; 3], |(fx, fy)| rgb(glyphs, fx, fy));
            let brightest = want.iter().max().copied().unwrap_or(0);
            let colored = brightest - want.iter().min().copied().unwrap_or(0) >= 100;
            if brightest > high.saturating_add(2) {
                return Err(format!("({x}, {y}): {got:?} under the glyphs' {want:?}"));
            }
            if brightest == 0 && high > 3 {
                return Err(format!("({x}, {y}): {got:?} where the glyphs are not"));
            }
            if colored && low >= 250 {
                opaque += 1;
            }
        }
    }
    Ok(opaque)
}

/// The bar's pixels where red is well above green (the red hard shadow over the white glow).
fn reddish(image: &Image8) -> usize {
    let rows = bar_rows(image).unwrap_or(image.height);
    (0..rows)
        .flat_map(|y| (0..image.width).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let [r, g, _] = rgb(image, x, y);
            r > g.saturating_add(60)
        })
        .count()
}

/// The bar's red pixels (the red text's over black).
fn red(image: &Image8) -> usize {
    let rows = bar_rows(image).unwrap_or(image.height);
    (0..rows)
        .flat_map(|y| (0..image.width).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let [r, g, b] = rgb(image, x, y);
            r > 100 && g < 8 && b < 8
        })
        .count()
}

/// m8-plan 3.1's L3: a hard text shadow (radius 0, spread 0) of a red text drawn transparent
/// is the red text moved by its offset rounded to physical px, at the scales 1, 1.5 and 2
/// (±1 code).
#[test]
fn a_hard_text_shadow_is_its_text_moved_at_three_scales() {
    let env = GpuTestEnv::new("a_hard_text_shadow_is_its_text_moved_at_three_scales");
    let second = env.second_device();
    let (mut s, mut client) = session(&env, false, declaration(1, TEXT, RED, Vec::new()));
    let texts: Vec<Image8> = (0..SCALES.len())
        .map(|i| shown(&mut s, &mut client, &second, i, |image| red(image) > 100))
        .collect();
    for (text, wire) in texts.iter().zip(SCALES) {
        assert!(red(text) > 100, "scale {wire}: the red text is drawn");
    }
    let hard = vec![shadow(RED, 0.0, OFFSET)];
    declare(&mut s, declaration(2, TEXT, RED_UNSEEN, hard));
    for (i, (text, wire)) in texts.iter().zip(SCALES).enumerate() {
        let by = physical(OFFSET, wire);
        let moved = shown(&mut s, &mut client, &second, i, |image| {
            is_moved(text, image, by, 1).is_ok()
        });
        is_moved(text, &moved, by, 1).unwrap_or_else(|e| panic!("scale {wire}: {e}"));
    }
    assert!(
        count(&mut s, UI_TEXT_SHADOW_TEXTURES) >= 3,
        "a mask an output"
    );
    drop(client);
    s.end();
    drop(second);
    env.finish();
}

/// m8-plan 3.1's L3: a white glow of radius [`GLOW`] is the white hard shadow blurred by the
/// CPU's f64 Gaussian of σ = radius × scale / 3, its centre and its tail, at the scales 1, 1.5
/// and 2 (±2 codes).
#[test]
fn a_glow_is_its_hard_shadow_blurred_at_three_scales() {
    let env = GpuTestEnv::new("a_glow_is_its_hard_shadow_blurred_at_three_scales");
    let second = env.second_device();
    let hard = vec![shadow(WHITE, 0.0, (0.0, 0.0))];
    let (mut s, mut client) = session(&env, false, declaration(1, TEXT, UNSEEN, hard));
    let hards: Vec<Image8> = (0..SCALES.len())
        .map(|i| shown(&mut s, &mut client, &second, i, |image| lit(image) > 100))
        .collect();
    let glow = vec![shadow(WHITE, GLOW, (0.0, 0.0))];
    declare(&mut s, declaration(2, TEXT, UNSEEN, glow));
    for (i, (hard, wire)) in hards.iter().zip(SCALES).enumerate() {
        assert!(lit(hard) > 100, "scale {wire}: the hard shadow is drawn");
        let sigma = f64::from(GLOW) * f64::from(wire) / 120.0 / 3.0;
        let glowing = shown(&mut s, &mut client, &second, i, |image| {
            is_blurred(hard, image, sigma, 2.0).is_ok()
        });
        is_blurred(hard, &glowing, sigma, 2.0).unwrap_or_else(|e| panic!("scale {wire}: {e}"));
    }
    drop(client);
    s.end();
    drop(second);
    env.finish();
}

/// m8-plan 3.1's L3: color glyphs (a red and a blue square) cast their alpha: a white hard
/// shadow of them drawn transparent is grey everywhere, covers their colors, and is full white
/// under their opaque colors, at the scales 1, 1.5 and 2.
#[test]
fn color_glyphs_cast_their_alpha_at_three_scales() {
    let env = GpuTestEnv::new("color_glyphs_cast_their_alpha_at_three_scales");
    let second = env.second_device();
    let (mut s, mut client) = session(&env, false, declaration(1, SQUARES, WHITE, Vec::new()));
    let glyphs: Vec<Image8> = (0..SCALES.len())
        .map(|i| shown(&mut s, &mut client, &second, i, |image| lit(image) > 100))
        .collect();
    let hard = vec![shadow(WHITE, 0.0, OFFSET)];
    declare(&mut s, declaration(2, SQUARES, UNSEEN, hard));
    for (i, (glyph, wire)) in glyphs.iter().zip(SCALES).enumerate() {
        let by = physical(OFFSET, wire);
        // At least a 5 px square a scale's px of opaque color.
        let least = 25 * (wire as usize * wire as usize) / (120 * 120);
        let cast = shown(&mut s, &mut client, &second, i, |image| {
            casts_alpha(glyph, image, by).is_ok_and(|opaque| opaque >= least)
        });
        let opaque = casts_alpha(glyph, &cast, by).unwrap_or_else(|e| panic!("scale {wire}: {e}"));
        assert!(opaque >= least, "scale {wire}: {opaque} opaque pixels");
    }
    drop(client);
    s.end();
    drop(second);
    env.finish();
}

/// m8-plan 3.1's L3 (ADR-021): three device losses while a red text's hard shadow and a white
/// glow show: after each rebuild every output shows the same picture again (±1 code), and the
/// census of the shadows' textures is what it was (the masks the CPU kept are not told apart
/// from masks rastered again: G2-7).
#[test]
fn text_shadow_masks_are_uploaded_again_after_device_losses() {
    let env = GpuTestEnv::new("text_shadow_masks_are_uploaded_again_after_device_losses");
    let second = env.second_device();
    let shadows = vec![shadow(WHITE, GLOW, (0.0, 0.0)), shadow(RED, 0.0, OFFSET)];
    let (mut s, mut client) = session(&env, true, declaration(1, TEXT, UNSEEN, shadows));
    iterate_until(&mut s, &mut client, "two masks an output are up", |s| {
        count(s, UI_TEXT_SHADOW_TEXTURES) >= 6
    });
    let masks = count(&mut s, UI_TEXT_SHADOW_TEXTURES);
    // What each output shows with both masks drawn: the same picture read twice.
    let before: Vec<Image8> = (0..SCALES.len())
        .map(|i| {
            let first = shown(&mut s, &mut client, &second, i, |image| lit(image) > 100);
            shown(&mut s, &mut client, &second, i, |image| {
                is_moved(&first, image, (0, 0), 0).is_ok()
            })
        })
        .collect();
    for (image, wire) in before.iter().zip(SCALES) {
        assert!(reddish(image) > 50, "scale {wire}: the red shadow is drawn");
    }
    for n in 1..=3 {
        let rebuilds = s.app.recovery.rebuilds();
        s.app.inject_gpu_lost();
        s.until(&mut client, "the device is rebuilt", |s, _| {
            s.app.recovery.rebuilds() > rebuilds || s.app.stop.is_stopping()
        });
        assert!(
            !s.app.stop.is_stopping(),
            "loss {n}: {:?}",
            s.app.stop.reason()
        );
        s.until(&mut client, "a frame of the new device flips", |s, _| {
            s.app.recovery.deadline().is_none()
        });
        assert_eq!(count(&mut s, DEVICES), 1, "loss {n}: one device");
        for (i, (image, wire)) in before.iter().zip(SCALES).enumerate() {
            let again = shown(&mut s, &mut client, &second, i, |now| {
                is_moved(image, now, (0, 0), 1).is_ok()
            });
            is_moved(image, &again, (0, 0), 1)
                .unwrap_or_else(|e| panic!("loss {n}, scale {wire}: {e}"));
        }
        assert_eq!(
            count(&mut s, UI_TEXT_SHADOW_TEXTURES),
            masks,
            "loss {n}: the masks uploaded again"
        );
    }
    drop(client);
    s.end();
    drop(second);
    env.finish();
}

/// How far left of the second output's left edge the reaching window's frame ends, and how far
/// right of its title the title's hard shadow is, logical px: the shadow reaches 16 px past
/// the edge.
const SHORT: f64 = 8.0;
const REACH: f32 = 24.0;
/// How many of the shadow's red pixels the second output shows at the least (about a hundred
/// at its scale 1.5).
const PAST_THE_EDGE: usize = 10;

/// [`declaration`] of the red [`TEXT`] with `shadows`, the text at its bar's right end.
fn at_the_bar_s_end(revision: u32, shadows: Vec<UiTextShadow>) -> Command {
    let mut command = declaration(revision, TEXT, RED, shadows);
    let Command::UiDeclare(declare) = &mut command else {
        unreachable!("a declaration of the UI")
    };
    let Some(UiSlotKind::Decoration(decoration)) = &mut declare.kind else {
        unreachable!("a decoration")
    };
    let bar = (decoration.root.children[0].style.as_mut()).expect("the bar's style");
    bar.justify_content = Some(UiJustify::End);
    bar.padding = None;
    command
}

/// m8-plan chapter 8's reach row (J-8430, J-8738; the L2 is
/// `app::ui::drive::tests::text_shadow_reach`): a window on the first output whose red title is
/// at its bar's right end, its frame [`SHORT`] logical px left of the second output (scale
/// 1.5), shows nothing there; given a red hard shadow [`REACH`] px to the right of the title,
/// which alone reaches past the frame, the second output draws the window for it and shows
/// the shadow's red.
#[test]
fn a_text_shadow_past_its_frame_is_drawn_on_the_next_output() {
    let env = GpuTestEnv::new("a_text_shadow_past_its_frame_is_drawn_on_the_next_output");
    let second = env.second_device();
    let mut s = Session::start_with(&env, OUTPUTS, ValidationMode::Fatal, &[]);
    let mut client = s.connect();
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    declare(&mut s, at_the_bar_s_end(1, Vec::new()));
    map(&mut s, &mut client, 0);
    let id = *window_ids(&s).first().expect("the window");
    let size = (s.app.runtime.state().windows())
        .rect(id)
        .expect("placed")
        .size();
    let at = Point::new(WIDTH - SHORT - size.w(), AT.1);
    let frame = Rect::new(at, size).expect("a frame");
    (s.app.runtime.state_mut()).apply_effect(Effect::Wm(WmOp::Place(id, frame)));
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    let titled = shown(&mut s, &mut client, &second, 0, |image| red(image) > 100);
    assert!(red(&titled) > 100, "the red title is drawn on its output");
    let before = s.screen(1, &second);
    assert_eq!(
        red(&before),
        0,
        "nothing of the window on the second output"
    );

    let hard = vec![shadow(RED, 0.0, (REACH, 0.0))];
    declare(&mut s, at_the_bar_s_end(2, hard));
    let past = shown(&mut s, &mut client, &second, 1, |image| {
        red(image) >= PAST_THE_EDGE
    });
    assert!(
        red(&past) >= PAST_THE_EDGE,
        "the second output draws the shadow past the frame: {} red pixels",
        red(&past)
    );
    drop(client);
    s.end();
    drop(second);
    env.finish();
}
