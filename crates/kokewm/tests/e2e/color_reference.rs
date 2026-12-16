// SPDX-License-Identifier: GPL-3.0-or-later
//! What kokewm's SDR output and its captures show of a client's colors, by the CPU reference
//! (m5b-plan 6.1's e2e): koke-color's decode of the surface's color state, the window's
//! adaptation to the SDR target (m5b-plan 4.2 step 3, ADR-029 decisions 9, 10 and 22) and the
//! SDR encode; a capture of the window's own layer encodes the decode alone, clipped or tone
//! mapped toward SDR white (4.11, ADR-029 decision 25). koke-render's reference draws the
//! YCbCr pictures, whose chroma it samples as the shader does. The e2e compares the screen
//! grim captures, and the buffers a capture client gets, against these within a code.

use std::time::Duration;

use koke_color::{
    AdaptKind, AdaptTarget, DisplayLuminance, EncodePlan, ImageDescription, NamedPrimaries, Nits,
    OutputAdapt, OutputColor, ParametricParams, PrimariesParam, SurfaceColorState, SurfaceDecode,
    Tf,
};
use koke_geom::{Rect as GeomRect, Transform};
use koke_gpu::Fourcc;
use koke_render::EncodeDamage;
use koke_render::ops::{DrawOp, Filter, Premultiplied, TextureColor, TextureDraw};
use koke_render::reference::{RefFrame, RefTexture, YcbcrPicture};
use kokewm_core::testkit::client::{PATTERN_OFFSET, PATTERN_STRIDE, pattern_byte};

use crate::artifacts::Artifacts;
use crate::image::{Rect, RgbImage};
use crate::pattern_window::BACKGROUND;
use crate::screen;
use crate::sway::HeadlessSway;

/// The checked parametric description of `tf` on `primaries`, with the defaults of what a
/// client leaves unset (its luminances: st2084_pq's 0.005–10000 cd/m² and reference white
/// 203 cd/m²).
pub(crate) fn described(tf: Tf, primaries: NamedPrimaries) -> ImageDescription {
    ImageDescription::parametric(ParametricParams {
        tf: Some(tf),
        primaries: Some(PrimariesParam::Named(primaries)),
        ..ParametricParams::default()
    })
    .expect("a valid parametric description")
}

/// A window's color as kokewm reads it on an SDR output: each of its surfaces' decodes and
/// the window's one adaptation toward SDR, from the largest headroom of its surfaces (an
/// untagged surface counts as SDR: J-2584).
#[derive(Clone, Debug)]
pub(crate) struct WindowColor {
    decodes: Vec<SurfaceDecode>,
    adapt: OutputAdapt,
}

impl WindowColor {
    /// The color of a window of one surface whose color state is `state`.
    ///
    /// # Panics
    /// If koke-color gives the state no decode (a state kokewm draws untagged).
    pub(crate) fn of(state: &SurfaceColorState) -> Self {
        Self::of_surfaces(std::slice::from_ref(state))
    }

    /// The color of a window whose surfaces' color states are `states`.
    ///
    /// # Panics
    /// If koke-color gives a state no decode.
    pub(crate) fn of_surfaces(states: &[SurfaceColorState]) -> Self {
        let decodes: Vec<SurfaceDecode> = states
            .iter()
            .map(|state| SurfaceDecode::from_state(state).expect("a decode of the state"))
            .collect();
        let adapt = OutputAdapt::for_window(AdaptTarget::sdr(), decodes.iter());
        Self { decodes, adapt }
    }

    /// The decode of the window's first surface.
    pub(crate) fn decode(&self) -> SurfaceDecode {
        self.decodes[0]
    }

    /// The window's adaptation, if it adapts at all.
    pub(crate) fn adapt(&self) -> Option<OutputAdapt> {
        (self.adapt.kind() != AdaptKind::None).then_some(self.adapt)
    }

    /// Whether the window is HDR content to the capture (its adaptation curves it toward SDR
    /// white: J-2931).
    pub(crate) fn is_hdr(&self) -> bool {
        self.adapt.kind() == AdaptKind::Curve
    }

    /// The 8-bit codes the SDR screen shows of a texel of the first surface whose
    /// premultiplied values are `rgba`, drawn over kokeWM's opaque black clear.
    pub(crate) fn shown(&self, rgba: [f64; 4]) -> [u8; 3] {
        self.shown_of(0, rgba)
    }

    /// As [`Self::shown`], of a texel of surface `surface` (in the order of the states).
    pub(crate) fn shown_of(&self, surface: usize, rgba: [f64; 4]) -> [u8; 3] {
        encoded(
            &OutputColor::Sdr.encode_plan(),
            self.adapt.apply(self.decodes[surface].apply(rgba)),
        )
    }

    /// The 8-bit codes a capture of the window's own layer holds of the texel `rgba` of its
    /// first surface: its decode (the layer holds no output's adaptation), encoded by
    /// `capture`.
    pub(crate) fn captured(&self, rgba: [f64; 4], capture: &EncodePlan) -> [u8; 3] {
        encoded(capture, self.decodes[0].apply(rgba))
    }
}

/// The 8-bit codes `encode` gives the premultiplied blend-space `rgba` over opaque black
/// (which leaves the premultiplied color as it is).
pub(crate) fn encoded(encode: &EncodePlan, rgba: [f64; 4]) -> [u8; 3] {
    let [r, g, b, _] = rgba;
    encode.apply([r, g, b]).map(|c| (c * 255.0).round() as u8)
}

/// The encode of a capture of HDR content tone mapped toward SDR white: the default reference
/// white and an HDR10 display of 1000 cd/m², which stand for the window layer's missing output
/// (`output::capture`'s `tone_mapped_capture`, J-2938).
pub(crate) fn tone_mapped_capture() -> EncodePlan {
    let nits = |v: f64| Nits::new(v).expect("a valid luminance");
    OutputColor::SdrToneMapped {
        reference_white: nits(203.0),
        source: DisplayLuminance {
            peak: nits(1000.0),
            max_frame_average: nits(400.0),
            min: nits(0.005),
        },
    }
    .encode_plan()
}

/// How a screen shows `expected` at `at`: its largest difference of a channel there, and the
/// pixels drawn outside it (that are not kokeWM's black clear).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Shows {
    pub(crate) worst: u8,
    pub(crate) outside: usize,
}

impl Shows {
    /// How `screen` shows `expected` at `at`.
    pub(crate) fn of(screen: &RgbImage, expected: &RgbImage, at: (u32, u32)) -> Self {
        let whole = Rect {
            x: 0,
            y: 0,
            w: screen.width(),
            h: screen.height(),
        };
        let window = Rect {
            x: at.0,
            y: at.1,
            w: expected.width(),
            h: expected.height(),
        };
        Self {
            worst: screen.diff_at(expected, at).max,
            outside: screen.count_not(BACKGROUND, whole) - screen.count_not(BACKGROUND, window),
        }
    }

    /// Within `tolerance` codes of `expected`, and nothing drawn beside it.
    pub(crate) fn within(self, tolerance: u8) -> bool {
        self.worst <= tolerance && self.outside == 0
    }
}

/// How long a picture may take to appear on the screen.
const SHOW_TIMEOUT: Duration = Duration::from_secs(10);

/// Waits until the screen of `sway` shows `expected` at the origin within `tolerance` codes
/// and nothing beside it (the `step` of the test), and returns that screen.
///
/// # Panics
/// If it does not within [`SHOW_TIMEOUT`]: the last capture is saved as `<step>.ppm` in
/// `artifacts`, `expected` as `<step>-expected.ppm`.
pub(crate) fn await_shown(
    sway: &HeadlessSway,
    artifacts: &Artifacts,
    step: &str,
    expected: &RgbImage,
    tolerance: u8,
) -> RgbImage {
    match screen::wait_until(sway, SHOW_TIMEOUT, |screen| {
        Shows::of(screen, expected, (0, 0)).within(tolerance)
    }) {
        Ok(screen) => screen,
        Err(last) => {
            let file = step.replace(' ', "-");
            artifacts.write(&format!("{file}.ppm"), last.to_ppm());
            artifacts.write(&format!("{file}-expected.ppm"), expected.to_ppm());
            panic!(
                "{step}: not shown within {tolerance} codes in {SHOW_TIMEOUT:?}: {:?}",
                Shows::of(&last, expected, (0, 0))
            );
        }
    }
}

/// The premultiplied texel at (`x`, `y`) of the opaque pattern buffer
/// (`ShmContents::PatternIn` of XRGB8888): the pattern's color bytes as UNORM, alpha 1.
pub(crate) fn opaque_pattern_texel(x: u32, y: u32) -> [f64; 4] {
    let at = (PATTERN_OFFSET + y as i32 * PATTERN_STRIDE + x as i32 * 4) as usize;
    let unorm = |i: usize| f64::from(pattern_byte(at + i)) / 255.0;
    [unorm(2), unorm(1), unorm(0), 1.0]
}

/// What the SDR screen shows of `picture` in a window of one YCbCr surface in `state`, at the
/// origin 1:1 over kokeWM's black clear: koke-render's reference of `DrawOp::TextureYuv` (the
/// shader path's chroma sampling, the decode and the window's adaptation).
pub(crate) fn ycbcr_shown(picture: &YcbcrPicture, state: &SurfaceColorState) -> RgbImage {
    let window = WindowColor::of(state);
    let (w, h) = picture.size();
    let dst = GeomRect::from_edges(0, 0, w as i32, h as i32).expect("a rect");
    let draw = TextureDraw {
        src: GeomRect::from_edges(0.0, 0.0, f64::from(w), f64::from(h)).expect("a rect"),
        dst,
        uv_transform: Transform::Normal,
        y_invert: false,
        alpha: 1.0,
        filter: Filter::Linear,
        color: TextureColor::decoded(window.decode(), window.adapt()),
        added_rows: 0,
    };
    let mut scene = RefFrame::new(w, h, Fourcc::XRGB8888);
    scene.record(DrawOp::<RefTexture>::Clear {
        color: Premultiplied([0.0, 0.0, 0.0, 1.0]),
        at: vec![dst],
    });
    scene.record_ycbcr(picture, &draw, &[dst], false);
    let image = scene.finish(&EncodeDamage::Full, None);
    RgbImage::from_fn(w, h, |x, y| {
        let [r, g, b, _] = image.rgba(x, y);
        [r, g, b]
    })
}
