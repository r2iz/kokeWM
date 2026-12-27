// SPDX-License-Identifier: GPL-3.0-or-later
//! `[effects]`: how kokeWM's lasting effects look (ADR-027 decision 10; m4-plan 12 の 7):
//! Wayfire's values in the user's configuration by default. Colors are `"#RRGGBB"` or
//! `"#RRGGBBAA"`, not premultiplied, as Wayfire writes them.
//!
//! - `[effects.snap_preview]`: where a move's drop would snap the window, the preview's
//!   `color`, its `border` and the border's width in logical pixels (`border_width`, 0 to
//!   64; Wayfire's move plugin's `preview_base_color`, `preview_base_border` and
//!   `preview_border_width`).
//! - `[effects.wobbly]`: whether a window the pointer moves wobbles (`enabled`), and its
//!   springs (`friction`, `spring_k`, in (0, 50]; Wayfire's wobbly plugin's options of those
//!   names). Wayfire's `grid_resolution` is how finely it draws the mesh; kokeWM draws every
//!   mesh on its own finer grid (m4-plan G4), so there is no such key.
//! - `[effects.annotate]`: the lines annotate draws (m4-plan E19), their `color` and their
//!   width in logical pixels (`line_width`, 0.5 to 64; Wayfire's `stroke_color` and
//!   `line_width`).
//! - `[effects.zoom]`: the screen zoom (m4-plan E18): how much a logical pixel of scroll
//!   magnifies (`speed`, 0.001 to 1), how long it eases there (`smoothing_ms`, 0 to 10000,
//!   on Wayfire's circle), and whether it samples the nearest pixel (`nearest`; Wayfire's
//!   `speed`, `smoothing_duration` and `interpolation_method = 1`).
//! - `[effects.fisheye]`: the fisheye lens (m4-plan E17), its `radius` in logical pixels (1
//!   to 10000) and its `zoom` at its middle (1 to 50).
//! - `[effects.cube]`: the cube (m4-plan E12): how far back it stands beyond where an open
//!   cube stands, in half-heights of the output (`zoom`, −1.5 to 10), whether its faces
//!   darken as they turn away (`light`), how it opens and closes (`opening`: a table of
//!   `duration_ms` and `curve`, as `[animations]` has them), how far a logical pixel of the
//!   pointer turns it about either axis (`speed_spin_horiz`, `speed_spin_vert`, radians,
//!   0.0001 to 1), how far a notch of the wheel moves it (`speed_zoom`, 0.001 to 1), and
//!   the color behind it (`background`); Wayfire's values of the same names, `zoom` read as
//!   our distance (J-1188). Over that color, the sky ([`SkydomeConfig`]): the PNG file
//!   `skydome_texture` names (absolute, or from the home directory with `~/`; none if empty,
//!   as by default), which goes round mirrored or, without `skydome_mirror`, once. How its
//!   faces bend while it is open (`deform`, a [`Deform`]: not at all by default).
//! - `[effects.client_blur]`: the blur clients ask for behind their surfaces
//!   (`protocols::background_effect`): whether it is drawn (`enabled`), the `radius` of its
//!   Gaussian (the deviation, in logical pixels, 0 to 64: none at 0, else an output's glasses
//!   blur by at least 3 of its own) and the `saturation` of what it blurs (0 to 2).

use std::path::PathBuf;
use std::time::Duration;

use garde::Validate;
#[cfg(test)]
use koke_anim::WobblyParams;
use serde::Deserialize;

use super::animations::{Easing, Timing, TimingSettings};
use super::{Problem, validate_section};

/// `[effects]`.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct EffectsConfig {
    pub(crate) snap_preview: SnapPreviewConfig,
    pub(crate) wobbly: WobblyConfig,
    pub(crate) annotate: AnnotateConfig,
    pub(crate) zoom: ZoomConfig,
    pub(crate) fisheye: FisheyeConfig,
    pub(crate) cube: CubeConfig,
    /// The sky behind the cube; none by default.
    pub(crate) skydome: Option<SkydomeConfig>,
    pub(crate) client_blur: ClientBlurConfig,
}

/// `[effects.client_blur]`.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct ClientBlurConfig {
    /// Whether the blurs clients ask for are drawn.
    pub(crate) enabled: bool,
    /// The deviation of the Gaussian, in logical pixels.
    pub(crate) radius: f64,
    /// How saturated the blurred background is: 0 is gray, 1 as it is.
    pub(crate) saturation: f64,
}

impl Default for ClientBlurConfig {
    /// The glass of the sample policy `ui-decoration-glass`.
    fn default() -> Self {
        Self {
            enabled: true,
            radius: 20.0,
            saturation: 1.3,
        }
    }
}

/// `[effects.cube]`.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct CubeConfig {
    /// How far back the cube stands beyond where an open cube stands, in half-heights of
    /// the output.
    pub(crate) zoom: f64,
    /// Whether the faces darken as they turn away from the eye.
    pub(crate) light: bool,
    /// How the cube opens (moves back) and closes (turns to a face and comes forward).
    pub(crate) opening: Timing,
    /// Radians a logical pixel of the pointer turns it about its vertical axis.
    pub(crate) speed_spin_horiz: f64,
    /// Radians a logical pixel of the pointer tilts it.
    pub(crate) speed_spin_vert: f64,
    /// How far a notch of the wheel moves it back or forward (as `zoom`).
    pub(crate) speed_zoom: f64,
    /// Behind the cube.
    pub(crate) background: Rgba8,
    pub(crate) deform: Deform,
}

/// How the faces of an open cube bend (Wayfire's `deform`).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(field_identifier, rename_all = "lowercase")]
pub(crate) enum Deform {
    /// Flat faces.
    #[default]
    None,
    /// The faces make one round column.
    Cylinder,
    /// The faces curve inward between the cube's edges.
    Star,
}

impl Default for CubeConfig {
    /// Wayfire's values in the user's configuration (m4-plan E12): `zoom = 0.1`,
    /// `light = true`, `initial_animation = 350ms circle`, `speed_spin_horiz` and
    /// `speed_spin_vert` 0.02, `speed_zoom = 0.07`, `background = #1A1A1AFF`.
    fn default() -> Self {
        Self {
            zoom: 0.1,
            light: true,
            opening: Timing {
                duration: std::time::Duration::from_millis(350),
                curve: Easing::Circle,
            },
            speed_spin_horiz: 0.02,
            speed_spin_vert: 0.02,
            speed_zoom: 0.07,
            background: Rgba8([0x1A, 0x1A, 0x1A, 0xFF]),
            deform: Deform::None,
        }
    }
}

/// `skydome_texture` and `skydome_mirror` of `[effects.cube]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SkydomeConfig {
    /// The image's file as written: an absolute path, or one from the home directory (`~/`).
    pub(crate) texture: PathBuf,
    /// The image covers the half turn ahead and is mirrored behind, else the whole turn.
    pub(crate) mirror: bool,
}

/// `[effects.wobbly]`.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct WobblyConfig {
    pub(crate) enabled: bool,
    pub(crate) friction: f64,
    pub(crate) spring_k: f64,
}

impl Default for WobblyConfig {
    /// Wayfire's values in the user's configuration (m4-plan E5): on, friction 3.0 and
    /// spring_k 8.0.
    fn default() -> Self {
        Self {
            enabled: true,
            friction: 3.0,
            spring_k: 8.0,
        }
    }
}

impl WobblyConfig {
    /// The springs of the reference `koke_anim::Wobbly` for these values; `None`: off (the
    /// product runs the default package's declared Wobbly, which reads them by their paths).
    #[cfg(test)]
    pub(crate) fn params(&self) -> Option<WobblyParams> {
        self.enabled
            .then(|| WobblyParams::new(self.friction, self.spring_k).ok())
            .flatten()
    }
}

/// `[effects.zoom]`.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct ZoomConfig {
    /// How much a logical pixel of scroll magnifies.
    pub(crate) speed: f64,
    /// How long the zoom eases to where the wheel takes it (on Wayfire's circle).
    pub(crate) smoothing: std::time::Duration,
    /// Whether the zoom samples the nearest pixel (else linearly).
    pub(crate) nearest: bool,
}

impl Default for ZoomConfig {
    /// Wayfire's values in the user's configuration (m4-plan E18): `speed = 0.01`,
    /// `smoothing_duration = 300ms circle`, `interpolation_method = 1` (nearest; 推論 from
    /// its option's values, J-1179).
    fn default() -> Self {
        Self {
            speed: 0.01,
            smoothing: std::time::Duration::from_millis(300),
            nearest: true,
        }
    }
}

/// `[effects.fisheye]`.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct FisheyeConfig {
    /// In logical pixels.
    pub(crate) radius: f64,
    /// The magnification at the lens's middle.
    pub(crate) zoom: f64,
}

impl Default for FisheyeConfig {
    /// Wayfire's values in the user's configuration (m4-plan E17): `radius = 450`,
    /// `zoom = 7`.
    fn default() -> Self {
        Self {
            radius: 450.0,
            zoom: 7.0,
        }
    }
}

/// `[effects.annotate]`.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct AnnotateConfig {
    pub(crate) color: Rgba8,
    /// In logical pixels.
    pub(crate) line_width: f64,
}

impl Default for AnnotateConfig {
    /// Wayfire's values in the user's configuration (m4-plan E19): 3 pixels of `#FF0000FF`.
    fn default() -> Self {
        Self {
            color: Rgba8([0xFF, 0x00, 0x00, 0xFF]),
            line_width: 3.0,
        }
    }
}

/// `[effects.snap_preview]`.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct SnapPreviewConfig {
    pub(crate) color: Rgba8,
    pub(crate) border: Rgba8,
    /// In logical pixels.
    pub(crate) border_width: f64,
}

impl Default for SnapPreviewConfig {
    /// Wayfire's values in the user's configuration (m4-plan E10): `#8080FF80`, a border
    /// of `#404080CC` 3 pixels wide.
    fn default() -> Self {
        Self {
            color: Rgba8([0x80, 0x80, 0xFF, 0x80]),
            border: Rgba8([0x40, 0x40, 0x80, 0xCC]),
            border_width: 3.0,
        }
    }
}

/// A color as the configuration writes it: 8-bit red, green, blue and alpha, not
/// premultiplied.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Rgba8(pub(crate) [u8; 4]);

impl Rgba8 {
    /// The color premultiplied by its alpha, each channel in [0, 1].
    pub(crate) fn premultiplied(self) -> [f32; 4] {
        let [r, g, b, a] = self.0.map(|c| f32::from(c) / 255.0);
        [r * a, g * a, b * a, a]
    }
}

/// Persistent visual effects.
#[derive(Default, Deserialize, Validate)]
#[cfg_attr(
    test,
    derive(schemars::JsonSchema),
    schemars(rename = "EffectsSettings")
)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Settings {
    /// Preview of a window's snap target during a move.
    #[garde(dive)]
    #[serde(deserialize_with = "super::wire::table")]
    snap_preview: SnapPreviewSettings,
    /// Spring motion while dragging windows.
    #[garde(dive)]
    #[serde(deserialize_with = "super::wire::table")]
    wobbly: WobblySettings,
    /// Freehand annotation strokes.
    #[garde(dive)]
    #[serde(deserialize_with = "super::wire::table")]
    annotate: AnnotateSettings,
    /// Screen magnification.
    #[garde(dive)]
    #[serde(deserialize_with = "super::wire::table")]
    zoom: ZoomSettings,
    /// Fisheye magnifier.
    #[garde(dive)]
    #[serde(deserialize_with = "super::wire::table")]
    fisheye: FisheyeSettings,
    /// Appearance and movement of the workspace cube.
    #[garde(dive)]
    #[serde(deserialize_with = "super::wire::table")]
    cube: CubeSettings,
    /// Blur of the background that applications ask for behind their windows.
    #[garde(dive)]
    #[serde(deserialize_with = "super::wire::table")]
    client_blur: ClientBlurSettings,
}

#[cfg(test)]
const COLOR_PATTERN: &str = "^#[0-9a-fA-F]{6}([0-9a-fA-F]{2})?$";

/// None, an absolute path, or one from the home directory.
#[cfg(test)]
const SKYDOME_PATTERN: &str = "^(?:$|/|~/)";

#[derive(Default, Deserialize, Validate)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct SnapPreviewSettings {
    /// Fill color in #RRGGBB or #RRGGBBAA.
    #[cfg_attr(test, schemars(pattern(COLOR_PATTERN)))]
    #[garde(skip)]
    color: Option<String>,
    /// Border color in #RRGGBB or #RRGGBBAA.
    #[cfg_attr(test, schemars(pattern(COLOR_PATTERN)))]
    #[garde(skip)]
    border: Option<String>,
    /// Border width in logical pixels. Zero hides the border.
    #[garde(range(min = 0.0, max = 64.0), custom(reject_nan))]
    border_width: Option<f64>,
}

#[derive(Default, Deserialize, Validate)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct WobblySettings {
    /// Enable wobbling while moving windows.
    #[garde(skip)]
    enabled: Option<bool>,
    /// Damping of the window's springs.
    #[garde(range(min = f64::MIN_POSITIVE, max = 50.0), custom(reject_nan))]
    friction: Option<f64>,
    /// Stiffness of the window's springs.
    #[garde(range(min = f64::MIN_POSITIVE, max = 50.0), custom(reject_nan))]
    spring_k: Option<f64>,
}

#[derive(Default, Deserialize, Validate)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct AnnotateSettings {
    /// Stroke color in #RRGGBB or #RRGGBBAA.
    #[cfg_attr(test, schemars(pattern(COLOR_PATTERN)))]
    #[garde(skip)]
    color: Option<String>,
    /// Stroke width in logical pixels.
    #[garde(range(min = 0.5, max = 64.0), custom(reject_nan))]
    line_width: Option<f64>,
}

#[derive(Default, Deserialize, Validate)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct ZoomSettings {
    /// Magnification per logical pixel of scroll.
    #[garde(range(min = 0.001, max = 1.0), custom(reject_nan))]
    speed: Option<f64>,
    /// Easing duration in milliseconds.
    #[garde(range(max = 10_000))]
    smoothing_ms: Option<u64>,
    /// Sample the nearest pixel instead of interpolating.
    #[garde(skip)]
    nearest: Option<bool>,
}

#[derive(Default, Deserialize, Validate)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct FisheyeSettings {
    /// Lens radius in logical pixels.
    #[garde(range(min = 1.0, max = 10_000.0), custom(reject_nan))]
    radius: Option<f64>,
    /// Magnification at the center of the lens.
    #[garde(range(min = 1.0, max = 50.0), custom(reject_nan))]
    zoom: Option<f64>,
}

#[derive(Default, Deserialize, Validate)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct CubeSettings {
    /// Additional distance from the cube in half-heights of the output.
    #[garde(range(min = -1.5, max = 10.0), custom(reject_nan))]
    zoom: Option<f64>,
    /// Darken faces as they turn away.
    #[garde(skip)]
    light: Option<bool>,
    /// Timing for opening and closing the cube.
    #[garde(dive)]
    #[serde(default, deserialize_with = "super::wire::optional_table")]
    opening: Option<TimingSettings>,
    /// Horizontal rotation in radians per logical pixel.
    #[garde(range(min = 0.0001, max = 1.0), custom(reject_nan))]
    speed_spin_horiz: Option<f64>,
    /// Vertical rotation in radians per logical pixel.
    #[garde(range(min = 0.0001, max = 1.0), custom(reject_nan))]
    speed_spin_vert: Option<f64>,
    /// Change in distance per wheel notch.
    #[garde(range(min = 0.001, max = 1.0), custom(reject_nan))]
    speed_zoom: Option<f64>,
    /// Background color in #RRGGBB or #RRGGBBAA.
    #[cfg_attr(test, schemars(pattern(COLOR_PATTERN)))]
    #[garde(skip)]
    background: Option<String>,
    /// Shape of the open cube's faces: flat ("none"), one round column ("cylinder"), or curved
    /// inward between the edges ("star").
    #[garde(skip)]
    deform: Option<Deform>,
    /// PNG image shown as the sky behind the cube: an absolute path, or one that starts with ~/.
    /// Empty shows only the background color.
    #[cfg_attr(test, schemars(pattern(SKYDOME_PATTERN)))]
    #[garde(skip)]
    skydome_texture: Option<String>,
    /// Mirror the sky's image behind the viewer, so that any image joins. Otherwise the image
    /// goes round once, as a full panorama.
    #[garde(skip)]
    skydome_mirror: Option<bool>,
}

#[derive(Default, Deserialize, Validate)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct ClientBlurSettings {
    /// Draw the blurs that applications ask for.
    #[garde(skip)]
    enabled: Option<bool>,
    /// Deviation of the Gaussian blur in logical pixels. Zero does not blur.
    #[garde(range(min = 0.0, max = 64.0), custom(reject_nan))]
    radius: Option<f64>,
    /// Saturation of the blurred background. One keeps its colors, zero makes it gray.
    #[garde(range(min = 0.0, max = 2.0), custom(reject_nan))]
    saturation: Option<f64>,
}

// NaN compares neither above nor below garde's range bounds.
fn reject_nan(value: &Option<f64>, _: &()) -> garde::Result {
    if value.is_some_and(f64::is_nan) {
        return Err(garde::Error::new("expected a finite number"));
    }
    Ok(())
}

impl Rgba8 {
    fn from_hex(text: &str) -> Option<Self> {
        let hex = text.strip_prefix('#')?;
        if !matches!(hex.len(), 6 | 8) || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let mut channels = [0xff; 4];
        let (pairs, _) = hex.as_bytes().as_chunks::<2>();
        for (channel, pair) in channels.iter_mut().zip(pairs) {
            *channel = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
        }
        Some(Self(channels))
    }
}

impl Settings {
    pub(super) fn into_config(self, problems: &mut Vec<Problem>) -> EffectsConfig {
        let before = problems.len();
        validate_section("effects", &self, problems);
        let mut color = |path: &str, value: Option<String>, default| {
            let Some(text) = value else { return default };
            Rgba8::from_hex(&text).unwrap_or_else(|| {
                problems.push(Problem {
                    path: path.to_owned(),
                    message: format!("{text:?} is not a color \"#RRGGBB\" or \"#RRGGBBAA\""),
                });
                default
            })
        };
        let d = EffectsConfig::default();
        let snap_color = color(
            "effects.snap_preview.color",
            self.snap_preview.color,
            d.snap_preview.color,
        );
        let border = color(
            "effects.snap_preview.border",
            self.snap_preview.border,
            d.snap_preview.border,
        );
        let line_color = color(
            "effects.annotate.color",
            self.annotate.color,
            d.annotate.color,
        );
        let background = color(
            "effects.cube.background",
            self.cube.background,
            d.cube.background,
        );
        let skydome_texture = self.cube.skydome_texture.filter(|path| !path.is_empty());
        if let Some(path) = &skydome_texture
            && !(path.starts_with('/') || path.starts_with("~/"))
        {
            problems.push(Problem {
                path: "effects.cube.skydome_texture".to_owned(),
                message: format!("{path:?} is neither an absolute path nor one from \"~/\""),
            });
        }
        if problems.len() != before {
            return d;
        }

        EffectsConfig {
            snap_preview: SnapPreviewConfig {
                color: snap_color,
                border,
                border_width: self
                    .snap_preview
                    .border_width
                    .unwrap_or(d.snap_preview.border_width),
            },
            wobbly: WobblyConfig {
                enabled: self.wobbly.enabled.unwrap_or(d.wobbly.enabled),
                friction: self.wobbly.friction.unwrap_or(d.wobbly.friction),
                spring_k: self.wobbly.spring_k.unwrap_or(d.wobbly.spring_k),
            },
            annotate: AnnotateConfig {
                color: line_color,
                line_width: self.annotate.line_width.unwrap_or(d.annotate.line_width),
            },
            zoom: ZoomConfig {
                speed: self.zoom.speed.unwrap_or(d.zoom.speed),
                smoothing: self
                    .zoom
                    .smoothing_ms
                    .map_or(d.zoom.smoothing, Duration::from_millis),
                nearest: self.zoom.nearest.unwrap_or(d.zoom.nearest),
            },
            fisheye: FisheyeConfig {
                radius: self.fisheye.radius.unwrap_or(d.fisheye.radius),
                zoom: self.fisheye.zoom.unwrap_or(d.fisheye.zoom),
            },
            cube: CubeConfig {
                zoom: self.cube.zoom.unwrap_or(d.cube.zoom),
                light: self.cube.light.unwrap_or(d.cube.light),
                opening: self.cube.opening.map_or(d.cube.opening, Timing::from),
                speed_spin_horiz: self
                    .cube
                    .speed_spin_horiz
                    .unwrap_or(d.cube.speed_spin_horiz),
                speed_spin_vert: self.cube.speed_spin_vert.unwrap_or(d.cube.speed_spin_vert),
                speed_zoom: self.cube.speed_zoom.unwrap_or(d.cube.speed_zoom),
                background,
                deform: self.cube.deform.unwrap_or(d.cube.deform),
            },
            skydome: skydome_texture.map(|path| SkydomeConfig {
                texture: PathBuf::from(path),
                mirror: self.cube.skydome_mirror.unwrap_or(true),
            }),
            client_blur: ClientBlurConfig {
                enabled: self.client_blur.enabled.unwrap_or(d.client_blur.enabled),
                radius: self.client_blur.radius.unwrap_or(d.client_blur.radius),
                saturation: self
                    .client_blur
                    .saturation
                    .unwrap_or(d.client_blur.saturation),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::super::{ConfigError, parse};
    use super::*;

    fn problem_paths(text: &str) -> BTreeSet<String> {
        match parse(text) {
            Err(ConfigError::Invalid(problems)) => problems.into_iter().map(|p| p.path).collect(),
            other => panic!("{text:?} gave {other:?}"),
        }
    }

    #[test]
    fn invalid_effects_collect_color_range_and_timing_problems_together() {
        let settings: Settings = toml::from_str(
            r##"
            [snap_preview]
            color = "blue"
            border = "#12\u0000345"
            [wobbly]
            friction = nan
            [fisheye]
            radius = inf
            [cube]
            opening = { duration_ms = 10001, curve = "linear" }
            background = "invalid"
            "##,
        )
        .unwrap();
        let mut problems = Vec::new();
        assert_eq!(
            settings.into_config(&mut problems),
            EffectsConfig::default()
        );
        assert_eq!(
            problems
                .iter()
                .map(|p| p.path.as_str())
                .collect::<BTreeSet<_>>(),
            BTreeSet::from([
                "effects.snap_preview.color",
                "effects.snap_preview.border",
                "effects.wobbly.friction",
                "effects.fisheye.radius",
                "effects.cube.opening.duration_ms",
                "effects.cube.background",
            ])
        );
    }

    #[test]
    fn the_snap_preview_is_wayfires_by_default() {
        let config = parse("").expect("an empty configuration");
        assert_eq!(
            config.effects.snap_preview,
            SnapPreviewConfig {
                color: Rgba8([0x80, 0x80, 0xFF, 0x80]),
                border: Rgba8([0x40, 0x40, 0x80, 0xCC]),
                border_width: 3.0,
            }
        );
    }

    #[test]
    fn the_snap_preview_reads_its_colors_and_width() {
        let config = parse(
            "[effects.snap_preview]\n\
             color = \"#11223344\"\n\
             border = \"#a0B0c0\"\n\
             border_width = 1.5\n",
        )
        .expect("a configuration");
        assert_eq!(
            config.effects.snap_preview,
            SnapPreviewConfig {
                color: Rgba8([0x11, 0x22, 0x33, 0x44]),
                border: Rgba8([0xA0, 0xB0, 0xC0, 0xFF]),
                border_width: 1.5,
            }
        );
        let none = parse("[effects.snap_preview]\nborder_width = 0\n").expect("no border");
        assert_eq!(none.effects.snap_preview.border_width, 0.0);
    }

    #[test]
    fn bad_snap_preview_values_are_problems() {
        for (text, path) in [
            ("[effects]\nsnap_preview = 1\n", "effects.snap_preview"),
            ("[effects]\nblur = true\n", "effects.blur"),
            (
                "[effects.snap_preview]\ncolor = \"red\"\n",
                "effects.snap_preview.color",
            ),
            (
                "[effects.snap_preview]\ncolor = \"#12345\"\n",
                "effects.snap_preview.color",
            ),
            (
                "[effects.snap_preview]\ncolor = \"#1234567g\"\n",
                "effects.snap_preview.color",
            ),
            (
                "[effects.snap_preview]\nborder = 3\n",
                "effects.snap_preview.border",
            ),
            (
                "[effects.snap_preview]\nborder_width = -1\n",
                "effects.snap_preview.border_width",
            ),
            (
                "[effects.snap_preview]\nborder_width = 65\n",
                "effects.snap_preview.border_width",
            ),
        ] {
            assert_eq!(
                problem_paths(text),
                BTreeSet::from([path.to_owned()]),
                "{text}"
            );
        }
    }

    /// m4-plan E5: wobbly windows are on with Wayfire's springs (friction 3, spring_k 8) by
    /// default; the configuration turns them off or changes the springs within the range
    /// the integration is stable in.
    #[test]
    fn wobbly_windows_are_wayfires_by_default_and_read_their_springs() {
        let config = parse("").expect("an empty configuration");
        assert_eq!(
            config.effects.wobbly,
            WobblyConfig {
                enabled: true,
                friction: 3.0,
                spring_k: 8.0,
            }
        );
        assert_eq!(
            config.effects.wobbly.params(),
            Some(koke_anim::WobblyParams::WAYFIRE)
        );
        let config = parse(
            "[effects.wobbly]
friction = 2.5
spring_k = 10
",
        )
        .expect("springs");
        assert_eq!(
            config.effects.wobbly.params(),
            Some(koke_anim::WobblyParams::new(2.5, 10.0).expect("valid"))
        );
        let off = parse(
            "[effects.wobbly]
enabled = false
",
        )
        .expect("off");
        assert_eq!(off.effects.wobbly.params(), None);
        for (text, path) in [
            (
                "[effects.wobbly]
friction = 0
",
                "effects.wobbly.friction",
            ),
            (
                "[effects.wobbly]
spring_k = 51
",
                "effects.wobbly.spring_k",
            ),
            (
                "[effects.wobbly]
enabled = 1
",
                "effects.wobbly.enabled",
            ),
            (
                "[effects.wobbly]
grid_resolution = 6
",
                "effects.wobbly.grid_resolution",
            ),
        ] {
            assert_eq!(
                problem_paths(text),
                BTreeSet::from([path.to_owned()]),
                "{text}"
            );
        }
    }

    /// m4-plan E19: annotate's line is Wayfire's by default, and reads its color and width.
    #[test]
    fn annotates_line_is_wayfires_by_default_and_reads_its_values() {
        let config = parse("").expect("an empty configuration");
        assert_eq!(
            config.effects.annotate,
            AnnotateConfig {
                color: Rgba8([0xFF, 0, 0, 0xFF]),
                line_width: 3.0,
            }
        );
        let config = parse("[effects.annotate]\ncolor = \"#00ff0080\"\nline_width = 5\n")
            .expect("a configuration");
        assert_eq!(
            config.effects.annotate,
            AnnotateConfig {
                color: Rgba8([0, 0xFF, 0, 0x80]),
                line_width: 5.0,
            }
        );
        for text in [
            "[effects.annotate]\nline_width = 0\n",
            "[effects.annotate]\ncolor = 1\n",
        ] {
            assert_eq!(problem_paths(text).len(), 1, "{text}");
        }
    }

    /// m4-plan E17, E18: the zoom and the fisheye are Wayfire's by default and read their
    /// values; values out of range are problems.
    #[test]
    fn the_zoom_and_the_fisheye_are_wayfires_by_default_and_read_their_values() {
        let config = parse("").expect("an empty configuration");
        assert_eq!(
            config.effects.zoom,
            ZoomConfig {
                speed: 0.01,
                smoothing: std::time::Duration::from_millis(300),
                nearest: true,
            }
        );
        assert_eq!(
            config.effects.fisheye,
            FisheyeConfig {
                radius: 450.0,
                zoom: 7.0,
            }
        );
        let config = parse(
            "[effects.zoom]\nspeed = 0.02\nsmoothing_ms = 0\nnearest = false\n\
             [effects.fisheye]\nradius = 300\nzoom = 3.5\n",
        )
        .expect("a configuration");
        assert_eq!(config.effects.zoom.speed, 0.02);
        assert_eq!(config.effects.zoom.smoothing, std::time::Duration::ZERO);
        assert!(!config.effects.zoom.nearest);
        assert_eq!(
            config.effects.fisheye,
            FisheyeConfig {
                radius: 300.0,
                zoom: 3.5,
            }
        );
        for text in [
            "[effects.zoom]\nspeed = 0\n",
            "[effects.zoom]\nsmoothing_ms = -1\n",
            "[effects.fisheye]\nzoom = 0.5\n",
            "[effects.fisheye]\nradius = 0\n",
        ] {
            assert_eq!(problem_paths(text).len(), 1, "{text}");
        }
    }

    /// m4-plan E12: the cube is Wayfire's by default (the user's configuration: zoom 0.1,
    /// light, 350 ms circle, spin speeds 0.02, zoom speed 0.07, background #1A1A1AFF), and
    /// reads its values; values out of range are problems.
    #[test]
    fn the_cube_is_wayfires_by_default_and_reads_its_values() {
        let config = parse("").expect("an empty configuration");
        assert_eq!(
            config.effects.cube,
            CubeConfig {
                zoom: 0.1,
                light: true,
                opening: Timing {
                    duration: std::time::Duration::from_millis(350),
                    curve: Easing::Circle,
                },
                speed_spin_horiz: 0.02,
                speed_spin_vert: 0.02,
                speed_zoom: 0.07,
                background: Rgba8([0x1A, 0x1A, 0x1A, 0xFF]),
                deform: Deform::None,
            }
        );
        let config = parse(
            "[effects.cube]\nzoom = 1.5\nlight = false\n\
             opening = { duration_ms = 200, curve = \"linear\" }\n\
             speed_spin_horiz = 0.01\nspeed_spin_vert = 0.03\nspeed_zoom = 0.1\n\
             background = \"#000000\"\ndeform = \"cylinder\"\n",
        )
        .expect("a configuration");
        assert_eq!(
            config.effects.cube,
            CubeConfig {
                zoom: 1.5,
                light: false,
                opening: Timing {
                    duration: std::time::Duration::from_millis(200),
                    curve: Easing::Linear,
                },
                speed_spin_horiz: 0.01,
                speed_spin_vert: 0.03,
                speed_zoom: 0.1,
                background: Rgba8([0, 0, 0, 0xFF]),
                deform: Deform::Cylinder,
            }
        );
        for (name, deform) in [("none", Deform::None), ("star", Deform::Star)] {
            let config = parse(&format!("[effects.cube]\ndeform = \"{name}\"\n"));
            assert_eq!(config.expect("a configuration").effects.cube.deform, deform);
        }
        for text in [
            "[effects.cube]\ndeform = \"sphere\"\n",
            "[effects.cube]\ndeform = 1\n",
            "[effects.cube]\nzoom = -2\n",
            "[effects.cube]\nzoom = 11\n",
            "[effects.cube]\nspeed_spin_horiz = 0\n",
            "[effects.cube]\nspeed_zoom = 2\n",
            "[effects.cube]\nopening = { duration_ms = 200 }\n",
            "[effects.cube]\nlight = 1\n",
        ] {
            assert_eq!(problem_paths(text).len(), 1, "{text}");
        }
    }

    /// The cube has no sky by default; `skydome_texture` names one, mirrored as Wayfire's
    /// unless told otherwise; an empty name is none, a relative one a problem.
    #[test]
    fn a_skydome_is_the_file_that_is_named() {
        assert_eq!(parse("").expect("a configuration").effects.skydome, None);
        let skydome = |text: &str| {
            let text = format!("[effects.cube]\n{text}\n");
            parse(&text).expect("a configuration").effects.skydome
        };
        let named = |texture: &str, mirror| {
            Some(SkydomeConfig {
                texture: texture.into(),
                mirror,
            })
        };
        assert_eq!(skydome("skydome_mirror = false"), None);
        assert_eq!(skydome("skydome_texture = \"\""), None);
        assert_eq!(
            skydome("skydome_texture = \"/srv/sky.png\""),
            named("/srv/sky.png", true)
        );
        assert_eq!(
            skydome("skydome_texture = \"~/sky.png\"\nskydome_mirror = false"),
            named("~/sky.png", false)
        );
        for path in ["sky.png", "~sky.png", "~", "./sky.png"] {
            assert_eq!(
                problem_paths(&format!("[effects.cube]\nskydome_texture = {path:?}\n")),
                BTreeSet::from(["effects.cube.skydome_texture".to_owned()]),
                "{path}"
            );
        }
    }

    #[test]
    fn a_color_premultiplies_its_channels() {
        let [r, g, b, a] = Rgba8([0x80, 0x40, 0xFF, 0x80]).premultiplied();
        let alpha = 128.0 / 255.0;
        assert!((a - alpha).abs() < 1e-7);
        assert!((r - 128.0 / 255.0 * alpha).abs() < 1e-7);
        assert!((g - 64.0 / 255.0 * alpha).abs() < 1e-7);
        assert!((b - alpha).abs() < 1e-7);
        assert_eq!(Rgba8([9, 9, 9, 0]).premultiplied(), [0.0; 4]);
    }

    #[test]
    fn the_client_blur_is_the_sample_glass_by_default_and_reads_its_values() {
        let config = parse("").expect("an empty configuration");
        assert_eq!(
            config.effects.client_blur,
            ClientBlurConfig {
                enabled: true,
                radius: 20.0,
                saturation: 1.3,
            }
        );
        let config = parse("[effects.client_blur]\nenabled = false\nradius = 64\nsaturation = 0\n")
            .expect("a configuration");
        assert_eq!(
            config.effects.client_blur,
            ClientBlurConfig {
                enabled: false,
                radius: 64.0,
                saturation: 0.0,
            }
        );
        for (key, value) in [
            ("enabled", "1"),
            ("radius", "-0.5"),
            ("radius", "64.5"),
            ("radius", "nan"),
            ("saturation", "-0.1"),
            ("saturation", "2.1"),
            ("saturation", "inf"),
            ("noise", "0.1"),
        ] {
            assert_eq!(
                problem_paths(&format!("[effects.client_blur]\n{key} = {value}\n")),
                BTreeSet::from([format!("effects.client_blur.{key}")]),
                "{key} = {value}"
            );
        }
    }
}
