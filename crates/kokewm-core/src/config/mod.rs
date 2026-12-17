// SPDX-License-Identifier: GPL-3.0-or-later
//! kokeWM's configuration, `config.toml` (m2-plan 3.38, 4.9, appendix B): what it holds and
//! how a text becomes one (`parse`: every problem with its key path, unknown keys refused,
//! every range checked), how its file is read (`load`; `app::dirs` says where it is), how
//! its bindings become the Config tier of the binding table (`bindings`), and how its file
//! is watched (`watch`). `[vrr]` is `vrr`'s; `[scheduler]` says whether the renders' starts
//! are predicted (m5a-plan T2).
//!
//! A configuration is used whole or not at all: the app starts with the built-in defaults
//! when the file is bad, and keeps the current configuration when a reload is bad.

mod animations;
mod bindings;
mod effects;
mod load;
mod read;
mod vrr;
mod watch;

#[cfg(test)]
mod tests;

use std::fmt;
use std::ops::RangeInclusive;
use std::time::Duration;

use smithay::input::keyboard::{XkbConfig, xkb};

pub(crate) use crate::input::device::AccelProfile;
use crate::input::device::{DeviceConfig, PointerSettings, TouchpadSettings};
use crate::input::repeat::RepeatInfo;
pub(crate) use animations::{AnimationEffect, AnimationsConfig, Easing, Timing, WindowAnimation};
pub(crate) use bindings::{BindingsConfig, ConfigBindings, ModContext, SwitcherKeys};
pub(crate) use effects::{EffectsConfig, Rgba8, SnapPreviewConfig};
pub(crate) use load::{CONFIG_FILE, LoadError, load};
use read::Section;
#[cfg(test)]
pub(crate) use vrr::{NamePattern, VrrRule};
pub(crate) use vrr::{RuleVrr, VrrConfig, VrrImmediatePolicy, VrrPacingTuning};
pub(crate) use watch::{ConfigWatcher, Debounce};

/// A whole configuration (`config.toml`); [`Config::default`] is what kokeWM runs with
/// without one.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Config {
    pub(crate) input: InputConfig,
    pub(crate) bindings: BindingsConfig,
    /// `[[startup]]`: the commands started once the session serves, in this order.
    pub(crate) startup: Vec<StartupCommand>,
    pub(crate) cursor: CursorConfig,
    pub(crate) icons: IconsConfig,
    /// `[scanout]`.
    pub(crate) scanout: ScanoutConfig,
    pub(crate) decoration: DecorationConfig,
    pub(crate) xwayland: XwaylandConfig,
    pub(crate) ime: ImeConfig,
    pub(crate) policy: PolicyConfig,
    pub(crate) selection: SelectionConfig,
    pub(crate) power: PowerConfig,
    pub(crate) session: SessionConfig,
    pub(crate) outputs: OutputsConfig,
    pub(crate) portal: PortalConfig,
    /// `[effects]`.
    pub(crate) effects: EffectsConfig,
    /// `[animations]`.
    pub(crate) animations: AnimationsConfig,
    /// `[vrr]`.
    pub(crate) vrr: VrrConfig,
    /// `[scheduler]`.
    pub(crate) scheduler: SchedulerConfig,
    /// `[capture]`.
    pub(crate) capture: CaptureConfig,
    /// `[ui]`.
    pub(crate) ui: UiConfig,
}

/// `[ui]`: the decorations' fonts (m6-plan 3 の 37): the names the generic families map to
/// (`font_sans`, `font_serif`, `font_mono`), each 1 to 64 bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UiConfig {
    /// `font_sans` (default `"Noto Sans"`): `sans-serif`.
    pub(crate) font_sans: String,
    /// `font_serif` (default `"Noto Serif"`): `serif`.
    pub(crate) font_serif: String,
    /// `font_mono` (default `"Noto Sans Mono"`): `monospace`.
    pub(crate) font_mono: String,
}

impl Default for UiConfig {
    fn default() -> Self {
        let families = koke_text::Families::default();
        Self {
            font_sans: families.sans_serif,
            font_serif: families.serif,
            font_mono: families.monospace,
        }
    }
}

impl UiConfig {
    /// The longest family name, in bytes (a declared `font_family`'s bound: m6-plan 4.3).
    const FAMILY_BYTES: usize = 64;

    fn read(s: &mut Section<'_>) -> Self {
        let d = Self::default();
        let family = |value: &toml::Value| {
            let name = read::text(value)?;
            if name.is_empty() || name.len() > Self::FAMILY_BYTES {
                return Err(format!(
                    "a family name is 1 to {} bytes, not {}",
                    Self::FAMILY_BYTES,
                    name.len()
                ));
            }
            Ok(name)
        };
        Self {
            font_sans: s.get("font_sans", family).unwrap_or(d.font_sans),
            font_serif: s.get("font_serif", family).unwrap_or(d.font_serif),
            font_mono: s.get("font_mono", family).unwrap_or(d.font_mono),
        }
    }

    /// The families the decorations' fonts map the generic names to.
    pub(crate) fn families(&self) -> koke_text::Families {
        koke_text::Families {
            sans_serif: self.font_sans.clone(),
            serif: self.font_serif.clone(),
            monospace: self.font_mono.clone(),
        }
    }
}

/// `[capture]`: what the outputs show while anything captures (m6-plan 4.6 and 3 の 41), what
/// a capture gets while a cursor of the policy's shows (judgment-log 140), and what a share of
/// a window shows around it (judgment-log 144).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct CaptureConfig {
    /// Offer PQ monitor streams to compatible PipeWire consumers.
    pub(crate) pipewire_hdr: bool,
    /// `indicator`: `"badge"` (the default) or `"none"`.
    pub(crate) indicator: IndicatorStyle,
    /// `policy_cursor`: `"theme"` (the default), `"embed"` or `"image"`.
    pub(crate) policy_cursor: PolicyCursorCapture,
    /// `window_decoration`: `"frame"` (the default) or `"none"`: what a share of a window
    /// shows around it.
    pub(crate) window_decoration: WindowDecorationCapture,
}

/// What a share of a window (an ext-image-copy toplevel capture, a window's screen cast)
/// shows around the window (`[capture] window_decoration`; judgment-log 144).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum WindowDecorationCapture {
    /// The window's frame: its geometry and the title bar and border kokeWM decorates it with
    /// (no shadow), at the frame's size.
    #[default]
    Frame,
    /// The window's geometry alone.
    None,
}

/// What a capture whose consumer draws the cursor itself (a screen cast's cursor
/// metadata) gets while a cursor of the policy's shows (`[capture] policy_cursor`).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum PolicyCursorCapture {
    /// The plain cursor (the theme's shape or the client's cursor surface), never the
    /// policy's: the policy's cursor is drawn on the outputs alone.
    #[default]
    Theme,
    /// An output's screen cast draws the policy's cursor into its frames, as a cast that
    /// embeds the cursor does, and tells its consumer a cursor that draws nothing; a
    /// window's cast and a cursor session keep the plain cursor.
    Embed,
    /// Every capture whose consumer draws the cursor itself (an output's or a window's
    /// screen cast, a cursor session) gets the policy's cursor's picture as the cursor's
    /// image (one that decorates the plain cursor with the plain cursor in front of it).
    Image,
}

/// How the outputs show that something captures (`[capture] indicator`).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum IndicatorStyle {
    /// A red badge at every output's top-right corner, on its scanout alone: no capture
    /// shows it (`app::capture::indicator`).
    #[default]
    Badge,
    /// Nothing.
    None,
}

/// `[scheduler]`: how the outputs' renders start (m5a-plan T2; ADR-006 decision 9).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct SchedulerConfig {
    /// `predictive` (default true): a render starts as late as the estimate of its cost
    /// lets it make its vblank, rather than at once (`kokectl debug scheduler predictive`
    /// switches it until this changes).
    pub(crate) predictive: bool,
}

impl Default for SchedulerConfig {
    fn default() -> Self {
        Self { predictive: true }
    }
}

/// `[input]`.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct InputConfig {
    pub(crate) keyboard: KeyboardConfig,
    pub(crate) pointer: PointerConfig,
    pub(crate) touchpad: TouchpadConfig,
}

impl InputConfig {
    /// What the input devices are set to.
    pub(crate) fn devices(&self) -> DeviceConfig {
        let PointerConfig {
            accel_profile,
            accel_speed,
            natural_scroll,
        } = self.pointer;
        let TouchpadConfig {
            accel_profile: touchpad_profile,
            accel_speed: touchpad_speed,
            natural_scroll: touchpad_scroll,
            tap,
        } = self.touchpad;
        DeviceConfig {
            pointer: PointerSettings {
                accel_profile,
                accel_speed,
                natural_scroll,
            },
            touchpad: TouchpadSettings {
                accel_profile: touchpad_profile,
                accel_speed: touchpad_speed,
                natural_scroll: touchpad_scroll,
                tap,
            },
        }
    }
}

/// `[input.keyboard]`: the xkb names of the keymap (empty: xkbcommon's default, which
/// `XKB_DEFAULT_*` may set) and the key repeat.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct KeyboardConfig {
    pub(crate) rules: String,
    pub(crate) model: String,
    pub(crate) layout: String,
    pub(crate) variant: String,
    pub(crate) options: String,
    /// `repeat = { delay_ms, rate_hz }`: 1 to 10000 ms, and 0 (no repeat) to 1000 Hz.
    pub(crate) repeat: RepeatInfo,
}

impl KeyboardConfig {
    /// The keymap's names, as the seat's keyboard takes them.
    pub(crate) fn xkb(&self) -> XkbConfig<'_> {
        XkbConfig {
            rules: &self.rules,
            model: &self.model,
            layout: &self.layout,
            variant: &self.variant,
            options: (!self.options.is_empty()).then(|| self.options.clone()),
        }
    }

    /// Whether xkbcommon compiles a keymap from these names (with `XKB_DEFAULT_*` for the
    /// empty ones, as the seat's keyboard does).
    fn compiles(&self) -> bool {
        let names = self.xkb();
        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        xkb::Keymap::new_from_names(
            &context,
            names.rules,
            names.model,
            names.layout,
            names.variant,
            names.options,
            xkb::KEYMAP_COMPILE_NO_FLAGS,
        )
        .is_some()
    }
}

/// `[input.pointer]`: the pointing devices' settings; what is not given is what libinput
/// sets most devices to by default (set on every pointing device all the same).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct PointerConfig {
    pub(crate) accel_profile: AccelProfile,
    /// -1 to 1.
    pub(crate) accel_speed: f64,
    pub(crate) natural_scroll: bool,
}

/// `[input.touchpad]`: the touchpads' settings; what is not given is `[input.pointer]`'s,
/// and the tap libinput's default for the touchpad.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct TouchpadConfig {
    pub(crate) accel_profile: Option<AccelProfile>,
    /// -1 to 1.
    pub(crate) accel_speed: Option<f64>,
    pub(crate) natural_scroll: Option<bool>,
    /// Tapping clicks.
    pub(crate) tap: Option<bool>,
}

/// One `[[startup]]` command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StartupCommand {
    /// The argument vector (not a shell line).
    pub(crate) command: Vec<String>,
    pub(crate) restart: StartupRestart,
}

/// `restart` of a `[[startup]]` command.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum StartupRestart {
    #[default]
    Never,
    /// When it exits unsuccessfully (by the supervisor's limits).
    OnFailure,
}

/// `[cursor]`: the xcursor theme and size, also given to the clients, and whether the
/// cursor may show on a cursor plane. What it does not give of the theme and size comes from
/// kokeWM's environment (`app::cursor`: `XCURSOR_THEME` and `XCURSOR_SIZE`, else `default`
/// and 24).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CursorConfig {
    /// A theme name (not a path).
    pub(crate) theme: Option<String>,
    /// [`CursorConfig::SIZES`] logical pixels.
    pub(crate) size: Option<u32>,
    /// `plane`: the cursor is offered to its output's cursor plane where the plane policy
    /// lets it (m5a-plan 3 の 4; on by default). Off, it is always composited.
    pub(crate) plane: bool,
    /// `hdr_plane`: opt-in HDR10 hardware cursor plane with PQ/BT.2020 pre-encoded pixels
    /// for binary-alpha cursors on a verified cursor plane (off by default).
    pub(crate) hdr_plane: bool,
}

impl Default for CursorConfig {
    fn default() -> Self {
        Self {
            theme: None,
            size: None,
            plane: true,
            hdr_plane: false,
        }
    }
}

/// `[icons]`: the application icon theme, with hicolor as the fallback.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct IconsConfig {
    /// The Freedesktop theme's directory name. Unset starts the search at hicolor.
    pub(crate) theme: Option<String>,
}

impl IconsConfig {
    fn read(s: &mut Section<'_>) -> Self {
        Self {
            theme: s.get("theme", |value| {
                let name = read::text(value)?;
                if crate::icons::valid_theme_name(&name) {
                    Ok(name)
                } else {
                    Err(
                        "expected a theme name of 1 to 255 bytes without NUL or path components"
                            .into(),
                    )
                }
            }),
        }
    }
}

/// `[scanout]`: whether client buffers may be scanned out directly (m5a-plan 3 の 4; both on
/// by default).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct ScanoutConfig {
    /// `direct`: a client buffer may be scanned out on any plane; off, every frame is
    /// composited (its cursor aside).
    pub(crate) direct: bool,
    /// `overlay`: a window's video may be scanned out on an overlay plane (m5a-plan 12 の 8).
    pub(crate) overlay: bool,
    /// `rgb10`: opt-in 10-bit SDR RGB direct scanout on 10-bit SDR outputs (off by default).
    pub(crate) rgb10: bool,
    /// `hdr10`: trust the client's MaxCLL or mastering peak for PQ/BT.2020 scanout.
    /// Values above the declared peak bypass the compositor's clamp. Off by default.
    pub(crate) hdr10: bool,
}

impl Default for ScanoutConfig {
    fn default() -> Self {
        Self {
            direct: true,
            overlay: true,
            rgb10: false,
            hdr10: false,
        }
    }
}

/// `[decoration]`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DecorationConfig {
    /// Who decorates a window whose client states no preference and whose policy chose
    /// nothing (decision 5).
    pub(crate) preferred: DecorationMode,
    /// `force`: `preferred` wins over the client's wish and the policy's choice, for the
    /// clients that speak a decoration protocol (xdg-decoration or KDE's).
    pub(crate) force: bool,
}

/// Who draws a window's decorations.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum DecorationMode {
    #[default]
    Client,
    Server,
}

/// `[xwayland]`: X11 clients through xwayland-satellite.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct XwaylandConfig {
    pub(crate) enabled: bool,
    pub(crate) command: Vec<String>,
}

impl Default for XwaylandConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            command: vec!["xwayland-satellite".into()],
        }
    }
}

/// `[ime]`: the input method kokeWM starts with its privileges.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ImeConfig {
    pub(crate) enabled: bool,
    pub(crate) command: Vec<String>,
}

impl Default for ImeConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            command: vec!["fcitx5".into()],
        }
    }
}

/// `[policy]` (m3-plan 4.5, H5): which policy the session runs, and how its source is built.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PolicyConfig {
    /// `host`: the policy process to start instead of an installed kokeWM's (a development
    /// build), told the same places.
    pub(crate) host: Option<Vec<String>>,
    /// `source`; unset, the build decides (`app::policy_host`): an installed kokeWM's, or a
    /// `host`'s, is [`PolicySource::Directory`], else [`PolicySource::Off`].
    pub(crate) source: Option<PolicySource>,
    /// `watch`: the source is built again at each save (by default).
    pub(crate) watch: bool,
    /// `notify`: each problem of the source is a desktop notification too (decision 9: off by
    /// default).
    pub(crate) notify: bool,
}

impl Default for PolicyConfig {
    fn default() -> Self {
        Self {
            host: None,
            source: None,
            watch: true,
            notify: false,
        }
    }
}

/// `[policy] source`: what policy the session runs.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum PolicySource {
    /// `"policy"`: the C# source in `policy/` of the configuration directory, built by the
    /// policy host.
    Directory,
    /// `"builtin"`: the default policy built into the host, without building any source.
    Builtin,
    /// `"none"`: no policy process; FloatingPolicy decides.
    Off,
}

/// `[selection]`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SelectionConfig {
    /// Offer the primary selection (decision 4: off).
    pub(crate) primary: bool,
}

/// `[power]`: the built-in DPMS.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PowerConfig {
    /// `dpms_timeout` (seconds, 0 to 86400): idle time until the outputs are powered off;
    /// `None` (0) never.
    pub(crate) dpms_timeout: Option<Duration>,
    /// No power-off while a fullscreen window is shown.
    pub(crate) disable_on_fullscreen: bool,
    /// Input powers the outputs on again.
    pub(crate) wake_on_input: bool,
    /// `logind`: hold logind's delay inhibitor and power the outputs off before the machine
    /// sleeps (m3-plan R3; `app::sleep`); `None` leaves it to the session (`app::portal`: on
    /// in a TTY session, off nested). Only the start's value counts.
    pub(crate) logind: Option<bool>,
}

impl Default for PowerConfig {
    fn default() -> Self {
        Self {
            dpms_timeout: Some(Duration::from_secs(2700)),
            disable_on_fullscreen: true,
            wake_on_input: true,
            logind: None,
        }
    }
}

/// `[session]`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SessionConfig {
    /// Import the session's environment into systemd and D-Bus and bring up
    /// `graphical-session.target` (m2-plan 3.37, fix 4); `None` leaves it to the session
    /// (`app::runtime`: on in a TTY session, off nested and headless). Only the start's
    /// value counts.
    pub(crate) import_environment: Option<bool>,
}

/// `[portal]`: the D-Bus faces for the desktop portal (m3-plan 3 の 17, 4.4).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PortalConfig {
    /// `mutter`: publish koke-dbus's faces: the Mutter-compatible ones that
    /// xdg-desktop-portal-gnome uses, and those programs hold the idleness back through
    /// (`org.freedesktop.ScreenSaver`, `org.freedesktop.PowerManagement`); `None` leaves it to
    /// the session (`app::portal`: on in a TTY session, off nested).
    pub(crate) mutter: Option<bool>,
}

/// `[outputs]`: the rules every configuration of the outputs keeps (m2-plan 3.24), whatever
/// KMS would take. What each monitor is driven as is `outputs.toml`'s.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OutputsConfig {
    /// `hdr_max_refresh_hz` (1 to 1000): the fastest refresh HDR is driven at. i915 drives
    /// DP-2's HDR above 60 Hz at a lower depth, which its TEST_ONLY lets through (DSC, M5).
    pub(crate) hdr_max_refresh_hz: f64,
}

impl Default for OutputsConfig {
    fn default() -> Self {
        Self {
            hdr_max_refresh_hz: 60.0,
        }
    }
}

impl OutputsConfig {
    /// The refreshes `hdr_max_refresh_hz` takes, in hertz.
    const REFRESH_HZ: RangeInclusive<f64> = 1.0..=1000.0;

    fn read(s: &mut Section<'_>) -> Self {
        let d = Self::default();
        Self {
            hdr_max_refresh_hz: s
                .get("hdr_max_refresh_hz", read::number(Self::REFRESH_HZ))
                .unwrap_or(d.hdr_max_refresh_hz),
        }
    }
}

/// One thing wrong in a configuration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Problem {
    /// Where: the key path, such as `power.dpms_timeout`, `bindings."Mod+Q"` or
    /// `startup[1].command`.
    pub(crate) path: String,
    pub(crate) message: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.path, self.message)
    }
}

/// A configuration that cannot be used.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum ConfigError {
    /// The text is not TOML.
    #[error("line {line}, column {column}: {message}")]
    Syntax {
        line: usize,
        column: usize,
        message: String,
    },
    /// TOML with keys or values that kokeWM does not take: every one of them, by key path.
    #[error("{} problem{}: {}", .0.len(), if .0.len() == 1 { "" } else { "s" }, joined(.0))]
    Invalid(Vec<Problem>),
}

impl ConfigError {
    /// One line per problem.
    pub(crate) fn lines(&self) -> Vec<String> {
        match self {
            Self::Syntax { .. } => vec![self.to_string()],
            Self::Invalid(problems) => problems.iter().map(Problem::to_string).collect(),
        }
    }
}

fn joined(problems: &[Problem]) -> String {
    problems
        .iter()
        .map(Problem::to_string)
        .collect::<Vec<_>>()
        .join("; ")
}

/// Reads a configuration from the text of `config.toml`. Every problem is reported, by
/// key path, in the order of the paths; nothing is used unless there is none.
pub(crate) fn parse(text: &str) -> Result<Config, ConfigError> {
    let table: toml::Table = text.parse().map_err(|e| syntax_error(text, &e))?;
    let mut root = Section::root(&table);
    let config = Config::read(&mut root);
    let mut problems = root.finish();
    if problems.is_empty() {
        return Ok(config);
    }
    problems.sort_by(|a, b| a.path.cmp(&b.path));
    Err(ConfigError::Invalid(problems))
}

/// The syntax error `e` of `text`, at its line and column (both from 1).
fn syntax_error(text: &str, e: &toml::de::Error) -> ConfigError {
    let at = e.span().map_or(0, |span| span.start).min(text.len());
    let before = text.get(..at).unwrap_or(text);
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    ConfigError::Syntax {
        line: before.matches('\n').count() + 1,
        column: before[line_start..].chars().count() + 1,
        message: e.message().trim_end().to_owned(),
    }
}

impl Config {
    fn read(s: &mut Section<'_>) -> Self {
        Self {
            input: s.section("input", |s| InputConfig {
                keyboard: s.section("keyboard", KeyboardConfig::read),
                pointer: s.section("pointer", PointerConfig::read),
                touchpad: s.section("touchpad", TouchpadConfig::read),
            }),
            bindings: s.section("bindings", BindingsConfig::read),
            startup: s
                .tables("startup", StartupCommand::read)
                .into_iter()
                .flatten()
                .collect(),
            cursor: s.section("cursor", CursorConfig::read),
            icons: s.section("icons", IconsConfig::read),
            scanout: s.section("scanout", ScanoutConfig::read),
            decoration: s.section("decoration", |s| DecorationConfig {
                preferred: s
                    .get(
                        "preferred",
                        read::word(&[
                            ("client", DecorationMode::Client),
                            ("server", DecorationMode::Server),
                        ]),
                    )
                    .unwrap_or_default(),
                force: s.get("force", read::boolean).unwrap_or_default(),
            }),
            xwayland: s.section("xwayland", |s| {
                let d = XwaylandConfig::default();
                XwaylandConfig {
                    enabled: s.get("enabled", read::boolean).unwrap_or(d.enabled),
                    command: s.get("command", read::command).unwrap_or(d.command),
                }
            }),
            ime: s.section("ime", |s| {
                let d = ImeConfig::default();
                ImeConfig {
                    enabled: s.get("enabled", read::boolean).unwrap_or(d.enabled),
                    command: s.get("command", read::command).unwrap_or(d.command),
                }
            }),
            policy: s.section("policy", |s| {
                let d = PolicyConfig::default();
                PolicyConfig {
                    host: s.get("host", read::command),
                    source: s.get(
                        "source",
                        read::word(&[
                            ("policy", PolicySource::Directory),
                            ("builtin", PolicySource::Builtin),
                            ("none", PolicySource::Off),
                        ]),
                    ),
                    watch: s.get("watch", read::boolean).unwrap_or(d.watch),
                    notify: s.get("notify", read::boolean).unwrap_or(d.notify),
                }
            }),
            selection: s.section("selection", |s| SelectionConfig {
                primary: s.get("primary", read::boolean).unwrap_or_default(),
            }),
            power: s.section("power", PowerConfig::read),
            session: s.section("session", |s| SessionConfig {
                import_environment: s.get("import_environment", read::boolean),
            }),
            outputs: s.section("outputs", OutputsConfig::read),
            portal: s.section("portal", |s| PortalConfig {
                mutter: s.get("mutter", read::boolean),
            }),
            effects: s.section("effects", EffectsConfig::read),
            animations: s.section("animations", AnimationsConfig::read),
            vrr: s.section("vrr", VrrConfig::read),
            scheduler: s.section("scheduler", |s| SchedulerConfig {
                predictive: s
                    .get("predictive", read::boolean)
                    .unwrap_or(SchedulerConfig::default().predictive),
            }),
            capture: s.section("capture", |s| CaptureConfig {
                pipewire_hdr: s.get("pipewire_hdr", read::boolean).unwrap_or_default(),
                indicator: s
                    .get(
                        "indicator",
                        read::word(&[
                            ("badge", IndicatorStyle::Badge),
                            ("none", IndicatorStyle::None),
                        ]),
                    )
                    .unwrap_or_default(),
                policy_cursor: s
                    .get(
                        "policy_cursor",
                        read::word(&[
                            ("theme", PolicyCursorCapture::Theme),
                            ("embed", PolicyCursorCapture::Embed),
                            ("image", PolicyCursorCapture::Image),
                        ]),
                    )
                    .unwrap_or_default(),
                window_decoration: s
                    .get(
                        "window_decoration",
                        read::word(&[
                            ("frame", WindowDecorationCapture::Frame),
                            ("none", WindowDecorationCapture::None),
                        ]),
                    )
                    .unwrap_or_default(),
            }),
            ui: s.section("ui", UiConfig::read),
        }
    }
}

impl KeyboardConfig {
    fn read(s: &mut Section<'_>) -> Self {
        let d = Self::default();
        let before = s.problem_count();
        let keyboard = Self {
            rules: s.get("rules", read::text).unwrap_or(d.rules),
            model: s.get("model", read::text).unwrap_or(d.model),
            layout: s.get("layout", read::text).unwrap_or(d.layout),
            variant: s.get("variant", read::text).unwrap_or(d.variant),
            options: s.get("options", read::text).unwrap_or(d.options),
            repeat: s.section("repeat", |s| {
                let delay_ms = s.get("delay_ms", read::integer(1..=10_000_u64));
                let rate_hz = s.get("rate_hz", read::integer(0..=1_000_u32));
                RepeatInfo {
                    delay: delay_ms.map_or(d.repeat.delay, Duration::from_millis),
                    rate_hz: rate_hz.unwrap_or(d.repeat.rate_hz),
                }
            }),
        };
        if s.problem_count() == before && !keyboard.compiles() {
            s.problem(format!(
                "xkb cannot compile a keymap of rules {:?}, model {:?}, layout {:?}, \
                 variant {:?} and options {:?}",
                keyboard.rules, keyboard.model, keyboard.layout, keyboard.variant, keyboard.options
            ));
        }
        keyboard
    }
}

impl PointerConfig {
    fn read(s: &mut Section<'_>) -> Self {
        Self {
            accel_profile: s.get("accel_profile", accel_profile).unwrap_or_default(),
            accel_speed: s.get("accel_speed", accel_speed).unwrap_or_default(),
            natural_scroll: s.get("natural_scroll", read::boolean).unwrap_or_default(),
        }
    }
}

impl TouchpadConfig {
    fn read(s: &mut Section<'_>) -> Self {
        Self {
            accel_profile: s.get("accel_profile", accel_profile),
            accel_speed: s.get("accel_speed", accel_speed),
            natural_scroll: s.get("natural_scroll", read::boolean),
            tap: s.get("tap", read::boolean),
        }
    }
}

/// `accel_profile`: `"adaptive"` or `"flat"`.
fn accel_profile(value: &toml::Value) -> Result<AccelProfile, String> {
    read::word(&[
        ("adaptive", AccelProfile::Adaptive),
        ("flat", AccelProfile::Flat),
    ])(value)
}

/// `accel_speed`: -1 to 1.
fn accel_speed(value: &toml::Value) -> Result<f64, String> {
    read::number(-1.0..=1.0)(value)
}

impl StartupCommand {
    /// One `[[startup]]` table; `None` without a usable command.
    fn read(s: &mut Section<'_>) -> Option<Self> {
        let restart = s
            .get(
                "restart",
                read::word(&[
                    ("never", StartupRestart::Never),
                    ("on-failure", StartupRestart::OnFailure),
                ]),
            )
            .unwrap_or_default();
        if !s.has("command") {
            s.problem_at("command", "missing");
        }
        let command = s.get("command", read::command)?;
        Some(Self { command, restart })
    }
}

impl CursorConfig {
    /// The cursor sizes kokeWM takes, in logical pixels.
    pub(crate) const SIZES: RangeInclusive<u32> = 8..=256;

    fn read(s: &mut Section<'_>) -> Self {
        let d = Self::default();
        Self {
            theme: s.get("theme", |value| cursor_theme_name(read::text(value)?)),
            size: s.get("size", read::integer(Self::SIZES)),
            plane: s.get("plane", read::boolean).unwrap_or(d.plane),
            hdr_plane: s.get("hdr_plane", read::boolean).unwrap_or(d.hdr_plane),
        }
    }
}

impl ScanoutConfig {
    fn read(s: &mut Section<'_>) -> Self {
        let d = Self::default();
        Self {
            direct: s.get("direct", read::boolean).unwrap_or(d.direct),
            overlay: s.get("overlay", read::boolean).unwrap_or(d.overlay),
            rgb10: s.get("rgb10", read::boolean).unwrap_or(d.rgb10),
            hdr10: s.get("hdr10", read::boolean).unwrap_or(d.hdr10),
        }
    }
}

/// `name` if it can name an xcursor theme: not empty, and not a path.
pub(crate) fn cursor_theme_name(name: String) -> Result<String, String> {
    if name.is_empty() {
        Err("the theme name is empty".into())
    } else if name.contains('/') {
        Err(format!("{name:?} is a path, not a theme name"))
    } else {
        Ok(name)
    }
}

impl PowerConfig {
    fn read(s: &mut Section<'_>) -> Self {
        let d = Self::default();
        Self {
            dpms_timeout: s
                .get("dpms_timeout", read::integer(0..=86_400_u64))
                .map_or(d.dpms_timeout, |secs| {
                    (secs > 0).then(|| Duration::from_secs(secs))
                }),
            disable_on_fullscreen: s
                .get("disable_on_fullscreen", read::boolean)
                .unwrap_or(d.disable_on_fullscreen),
            wake_on_input: s
                .get("wake_on_input", read::boolean)
                .unwrap_or(d.wake_on_input),
            logind: s.get("logind", read::boolean),
        }
    }
}
