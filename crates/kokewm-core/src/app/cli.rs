// SPDX-License-Identifier: GPL-3.0-or-later
//! The command line of kokewm. Pure.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::num::NonZeroU32;
use std::ops::RangeInclusive;
use std::path::PathBuf;
use std::time::Duration;

use koke_geom::{Framebuffer, GlobalLogical, OutputLogical, Point, Rect, Scale120, Size};
use koke_gpu::Validation;

use super::config::ConfigCheck;
use super::dirs::{Dirs, InstallLayout};
use super::headless::{HeadlessOutput, MIN_REFRESH_MHZ as MIN_HEADLESS_REFRESH_MHZ};
use super::nested::scale::NestedScalePolicy;
use super::recovery::{RealLoss, RecoveryLimits, RecoveryPolicy};
use super::trial;
use super::tty::color::HdrMode;
use super::tty::hdr_toggle::HdrSchedule;
use super::xwayland::XSocketPlace;
use crate::output::configure::Mode;
use crate::vk_smithay::ModifierPolicy;

/// The logical size of the nested window until the host configures one.
const NESTED_DEFAULT_SIZE: (i32, i32) = (1280, 800);
/// The most outputs `--outputs` makes.
const MAX_HEADLESS_OUTPUTS: usize = 8;
/// The longest side of a headless output's mode (Vulkan's guaranteed image size on the A770).
const MAX_HEADLESS_EDGE: i32 = 16_384;
/// The refresh of a headless output's mode unless `--outputs` gives one, and the highest it
/// may give (mHz). The lowest is the headless pacing's ([`MIN_HEADLESS_REFRESH_MHZ`]).
const HEADLESS_REFRESH_MHZ: u32 = 60_000;
const MAX_HEADLESS_REFRESH_MHZ: u32 = 1_000_000;
/// The longest timed TTY run (`--exit-after`); a longer session ends by its exit binding.
const TTY_MAX_EXIT_AFTER: Duration = Duration::from_secs(600);

/// How many times `--tty-vt-roundtrip` switches away unless it says.
const VT_ROUNDTRIP_SWITCHES: u32 = 3;

/// The longest `--debug-gpu-delay` (koke-render's limit of the delay pass).
const MAX_GPU_DELAY: Duration = Duration::from_millis(40);

/// Flags that take a value, each given at most once.
const VALUE_FLAGS: [&str; 28] = [
    "--backend",
    OUTPUTS,
    CONFIG_DIR,
    STATE_DIR,
    CACHE_DIR,
    DATA_DIR,
    LIB_DIR,
    "--nested-size",
    "--nested-scale",
    "--connector",
    "--tty-scale",
    "--tty-vt-roundtrip",
    "--tty-hdr",
    "--tty-hdr-toggle",
    "--modifiers",
    "--socket",
    "--exit-after",
    "--exit-after-frames",
    "--validation",
    "--stats",
    "--debug-invert",
    "--debug-invert-moving",
    "--debug-gpu-delay",
    "--debug-fail-hdr-first-frame",
    X_DISPLAYS,
    X_SOCKET_DIR,
    FONT_DIR,
    RUN_FLAG,
];
/// The headless backend's outputs.
const OUTPUTS: &str = "--outputs";
/// The only flag that may be repeated.
const RUN_FLAG: &str = "--run";
/// Where the configuration is read (and, from M2 stage 5, `--save` writes).
const CONFIG_DIR: &str = "--config-dir";
/// The session's state, cache, and installed data and libraries (`app::dirs`).
const STATE_DIR: &str = "--state-dir";
const CACHE_DIR: &str = "--cache-dir";
const DATA_DIR: &str = "--data-dir";
const LIB_DIR: &str = "--lib-dir";
/// Checks the configuration instead of running kokeWM.
const CHECK_CONFIG: &str = "--check-config";
/// The X display numbers kokeWM may take.
const X_DISPLAYS: &str = "--x-displays";
/// Where the X display's socket file and lock file go.
const X_SOCKET_DIR: &str = "--x-socket-dir";
/// The directory the decorations' fonts come from, in place of fontconfig's (m6-plan 3 の
/// 37; the e2e's bundled test fonts).
const FONT_DIR: &str = "--font-dir";
/// Allows `kokectl debug gpu-lost` to inject a device loss; refused without it (m3-plan
/// Z2, 3 の 7). Treated like the other `--debug-*` flags: it is a session flag.
const DEBUG_ALLOW_GPU_LOST: &str = "--debug-allow-gpu-lost";
/// Rebuilds the device after a loss the driver reported, not only after an injected one
/// (`RealLoss::Rebuild`). The default since 2026-12-10 (J-12539); the flag stays, always
/// meaning Rebuild, because tty-run.sh's s7-hang run passes it.
const DEBUG_REBUILD_REAL_LOSS: &str = "--debug-rebuild-real-loss";
/// Ends the session (exit code 1) after a loss the driver reported (`RealLoss::Exit`), the
/// default before 2026-12-10 (J-12539): a cautious manual run's way back to it.
const DEBUG_EXIT_ON_REAL_LOSS: &str = "--debug-exit-on-real-loss";
/// Uses the heavy effects without their trial markers (ADR-027 decision 13, J-654): the
/// tests' way past the markers, which a missing state directory never is. Hidden: the
/// usage does not name it.
const DEBUG_NO_TRIAL_MARKERS: &str = "--debug-no-trial-markers";
/// The session is an agent's own, made by `kokectl agent session`, which hands it its agent
/// connections over the socket that is its standard input (`runtime::agent_session`).
/// Hidden: it is of no use to a user, and the user's own session (the TTY) refuses it.
const AGENT_SESSION: &str = "--agent-session";
/// Flags without a value that the usage does not name.
const HIDDEN_SWITCHES: [&str; 2] = [DEBUG_NO_TRIAL_MARKERS, AGENT_SESSION];
/// Flags without a value.
const SWITCHES: [&str; 8] = [
    CHECK_CONFIG,
    "--exit-when-clients-exit",
    "--census-check",
    "--tty-check",
    "--debug-hdr-pattern",
    DEBUG_ALLOW_GPU_LOST,
    DEBUG_REBUILD_REAL_LOSS,
    DEBUG_EXIT_ON_REAL_LOSS,
];
/// What only a session uses, which `--tty-check` does not start (`--tty-hdr on` neither).
const SESSION_FLAGS: [&str; 17] = [
    DEBUG_NO_TRIAL_MARKERS,
    RUN_FLAG,
    X_DISPLAYS,
    X_SOCKET_DIR,
    "--socket",
    "--exit-when-clients-exit",
    "--exit-after-frames",
    "--tty-vt-roundtrip",
    "--tty-hdr-toggle",
    "--debug-invert",
    "--debug-invert-moving",
    "--debug-hdr-pattern",
    "--debug-gpu-delay",
    "--debug-fail-hdr-first-frame",
    DEBUG_ALLOW_GPU_LOST,
    DEBUG_REBUILD_REAL_LOSS,
    DEBUG_EXIT_ON_REAL_LOSS,
];

/// What the command line asks for.
#[derive(Debug)]
pub enum Command {
    /// Run kokeWM.
    Run(Box<LaunchConfig>),
    /// `--check-config [--config-dir DIR]`: read the configuration, report, and exit.
    CheckConfig(ConfigCheck),
}

impl Command {
    /// Parses the arguments, including the program name. A session finds its data and
    /// libraries in `layout`, the binary's own, unless `--data-dir` or `--lib-dir` says.
    pub fn parse(
        args: impl IntoIterator<Item = OsString>,
        layout: InstallLayout,
    ) -> Result<Self, CliError> {
        let mut flags = Flags::collect(args.into_iter().skip(1))?;
        if flags.switch(CHECK_CONFIG) {
            let dir = take_dir(&mut flags, CONFIG_DIR)?;
            flags.ensure_none_left(CHECK_CONFIG)?;
            return Ok(Self::CheckConfig(ConfigCheck::new(dir)));
        }
        LaunchConfig::from_flags(flags, layout).map(|cfg| Self::Run(Box::new(cfg)))
    }
}

/// A parsed command line of a session.
#[derive(Debug)]
pub struct LaunchConfig {
    pub(crate) backend: BackendConfig,
    /// `--config-dir`, `--state-dir`, `--cache-dir`, `--data-dir` and `--lib-dir`;
    /// `app::run` resolves the rest (`Dirs::resolve`).
    pub(crate) dirs: Dirs,
    pub(crate) modifiers: ModifierPolicy,
    pub(crate) socket: Option<String>,
    pub(crate) run: Vec<String>,
    pub(crate) exit_when_clients_exit: bool,
    pub(crate) exit_after: Option<Duration>,
    pub(crate) exit_after_frames: Option<u64>,
    pub(crate) validation: ValidationMode,
    pub(crate) census_check: bool,
    pub(crate) stats: Option<PathBuf>,
    pub(crate) debug: DebugOptions,
    /// `--debug-allow-gpu-lost`: `kokectl debug gpu-lost` injects a device loss only with
    /// this flag; without it the request is refused (m3-plan Z2, 3 の 7).
    pub(crate) debug_allow_gpu_lost: bool,
    /// How a device loss is recovered from: the guard's limits (the debug ones with
    /// `--debug-allow-gpu-lost`) and whether a loss the driver reported is rebuilt (the
    /// default) or ends the session (`--debug-exit-on-real-loss`).
    pub(crate) recovery: RecoveryPolicy,
    /// `--x-displays` and `--x-socket-dir`: where the X display's sockets go.
    pub(crate) x_sockets: XSocketPlace,
    /// `--font-dir`: the decorations' fonts come from this directory alone, not from the
    /// system's fontconfig directories.
    pub(crate) font_dir: Option<PathBuf>,
    /// `--debug-no-trial-markers`: the heavy effects run without their trial markers.
    pub(crate) no_trial_markers: bool,
    /// `--agent-session`: standard input is the channel of an agent's own session.
    pub(crate) agent_session: bool,
    /// The build's ID as it was built (`KOKEWM_BUILD_ID`; [`trial::UNKNOWN`] for a cargo
    /// build): the trial markers keep their proofs per build ([`Self::set_build_id`]).
    pub(crate) build_id: String,
}

/// The backend and its options.
#[derive(Debug)]
pub(crate) enum BackendConfig {
    /// `--backend nested`.
    Nested {
        size: Size<i32, OutputLogical>,
        scale: NestedScalePolicy,
    },
    /// `--backend headless`: offscreen outputs, laid out left to right in this order (m3-plan
    /// R2).
    Headless { outputs: Vec<HeadlessOutput> },
    /// `--backend tty` (`--exit-after`, if given, is at most 600 s; the exit binding ends a
    /// session without it).
    Tty {
        /// `--connector`: the one head to drive (the one to check with `--tty-check`); every
        /// connected head as `outputs.toml` asks if `None` (the first connected one is
        /// checked).
        connector: Option<String>,
        /// `--tty-scale`: every head's scale for this session, over `outputs.toml`.
        scale: Option<Scale120>,
        /// `--tty-vt-roundtrip VT:AFTER[:N]`: AFTER into each active period, switch to VT, up
        /// to N times (3 unless given); stop AFTER after the Nth return.
        vt_roundtrip: Option<(u32, Duration, u32)>,
        /// `--tty-check`: check the seat, the GPU, the KMS output and the scanout format,
        /// then exit without changing the screen (no session).
        check: bool,
        color: TtyColor,
    },
}

/// The color options of the TTY output.
#[derive(Debug)]
pub(crate) struct TtyColor {
    /// `--tty-hdr` (off unless given) and `--tty-hdr-toggle`: the HDR mode asked from the
    /// start on.
    pub(crate) hdr: HdrSchedule,
    pub(crate) manual_hdr: bool,
    /// `--debug-fail-hdr-first-frame N`: the display refuses the first frame of the Nth
    /// switch, and its retry after `reset_state`.
    pub(crate) fail_first_frame: Option<NonZeroU32>,
}

/// The `--debug-*` drawing options of both backends (M1b's debug scene; M2 replaces them).
#[derive(Debug, Default)]
pub(crate) struct DebugOptions {
    /// `--debug-invert X,Y,W,H`: what is under this rectangle is inverted.
    pub(crate) invert: Option<Rect<i32, GlobalLogical>>,
    /// `--debug-invert-moving W,H`: what is under a rectangle of this size, moving on the
    /// cursor's path, is inverted.
    pub(crate) invert_moving: Option<Size<i32, GlobalLogical>>,
    /// `--debug-hdr-pattern`: PQ steps, BT.709 and BT.2020 patches, a gray ramp and the
    /// blend comparison band.
    pub(crate) hdr_pattern: bool,
    /// `--debug-gpu-delay MS`: GPU work added to every frame, 1 to 40 ms.
    pub(crate) gpu_delay: Option<Duration>,
}

/// `--validation`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ValidationMode {
    Off,
    On,
    Fatal,
}

impl ValidationMode {
    /// The validation the GPU device runs with: none for `off`, core and synchronization
    /// validation for `on` and `fatal` (which differ in what the exit makes of the messages).
    pub(crate) fn device_validation(self) -> Validation {
        match self {
            Self::Off => Validation::Off,
            Self::On | Self::Fatal => Validation::CoreAndSync,
        }
    }
}

/// The command line is invalid.
#[derive(Debug, thiserror::Error)]
pub enum CliError {
    /// An unknown flag or a missing value.
    #[error("{0}")]
    Usage(String),
    /// A flag has an invalid value.
    #[error("invalid value {value:?} for {flag}")]
    Invalid {
        /// The flag.
        flag: &'static str,
        /// The rejected value.
        value: String,
    },
}

impl LaunchConfig {
    /// The command line synopsis, for error messages.
    pub const USAGE: &str = "\
usage: kokewm --backend nested [--nested-size WxH] [--nested-scale follow|SCALE] [OPTIONS]
       kokewm --backend headless [--outputs WxH[@HZ][:SCALE],...] [OPTIONS]
       kokewm --backend tty [--connector NAME] [--tty-scale SCALE]
              [--tty-vt-roundtrip VT:DUR[:N]] [--tty-hdr on|off] [--tty-hdr-toggle DUR,...]
              [--debug-fail-hdr-first-frame N] [OPTIONS]
       kokewm --backend tty --tty-check [--connector NAME] [--tty-scale SCALE]
              [--modifiers ...] [--validation ...] [--census-check] [--stats FILE]
       kokewm --check-config [--config-dir DIR]
       kokewm --version
options: [--config-dir DIR] [--state-dir DIR] [--cache-dir DIR] [--data-dir DIR]
         [--lib-dir DIR] [--modifiers linear|tiled|ccs|all] [--socket NAME] [--run CMD]...
         [--exit-when-clients-exit] [--exit-after DUR] [--exit-after-frames N]
         [--validation off|on|fatal] [--census-check] [--stats FILE]
         [--debug-invert X,Y,W,H] [--debug-invert-moving W,H] [--debug-hdr-pattern]
         [--debug-gpu-delay MS] [--debug-allow-gpu-lost] [--debug-rebuild-real-loss]
         [--debug-exit-on-real-loss] [--x-displays N-M] [--x-socket-dir DIR]
         [--font-dir DIR]
--config-dir DIR holds config.toml and outputs.toml ($XDG_CONFIG_HOME/kokewm, else
  ~/.config/kokewm, unless given); --check-config reads them, prints every problem and exits
  0 if kokeWM can use them, 1 if not
--state-dir DIR holds what kokeWM keeps between sessions, --cache-dir DIR what it can
  make again ($XDG_STATE_HOME/kokewm and $XDG_CACHE_HOME/kokewm, else ~/.local/state/kokewm
  and ~/.cache/kokewm; with --config-dir, none unless given); --data-dir DIR and --lib-dir
  DIR hold an installed kokeWM's data and libraries (as it was built, unless given); each
  DIR is an absolute path
DUR is a whole number with an optional unit: 500ms, 60s (the default unit), 2m; the TTY's
  --exit-after is at most 600s (its session also ends on Mod+Shift+E pressed twice)
SCALE is a multiple of 1/120 such as 1, 1.25 or 1.5
--outputs lists the headless backend's offscreen outputs, left to right (up to 8): each
  WxH pixels (at most 16384 a side), refreshing at HZ (60 unless given; 2 to 1000, to the
  millihertz such as 59.94) at SCALE (1 unless given); one 1920x1080@60 unless given
--connector NAME drives only that head of the TTY; --tty-scale SCALE scales every head; both
  win over outputs.toml (in --config-dir) for the session
--tty-vt-roundtrip VT:DUR[:N] switches to VT after DUR of each active period, N times (3
  unless given), and stops DUR after the Nth return
--tty-check checks the seat, the GPU, the KMS output and the scanout format, then exits
  without changing the screen
--tty-hdr on shows HDR10 from the start; --tty-hdr-toggle toggles between SDR and HDR10
  at each DUR from the start (increasing, before --exit-after); both on the heads that can
  show HDR, with outputs.toml's sdr_white (203 cd/m2 unless given)
--x-displays N-M are the X display numbers kokeWM may take (0-32 unless given), and
  --x-socket-dir DIR holds their .X11-unix socket directory and lock files (/tmp unless
  given); tests point both away from the desktop's
--font-dir DIR (an absolute path) holds the only fonts the decorations' texts take, in place
  of fontconfig's directories; [ui] in config.toml names their families
--debug-fail-hdr-first-frame N makes the display refuse the first frame of the Nth switch
--debug-invert and --debug-invert-moving invert what is under a rectangle (logical
  pixels; the moving one follows the cursor's path); --debug-gpu-delay MS, 1 to 40, adds
  GPU work to every frame
--debug-allow-gpu-lost lets `kokectl debug gpu-lost` inject a device loss (refused without it),
  and gives up after 3 losses in 2 s instead of 60 s
--debug-rebuild-real-loss rebuilds the GPU device after a loss the driver reported too, not
  only after an injected one (the default; tty-run.sh's s7-hang run still passes it);
  --debug-exit-on-real-loss ends the session (exit code 1) after such a loss instead, as
  before 2026-12-10";

    /// The session is of the build `id`, as the binary was built (`KOKEWM_BUILD_ID`, or
    /// `unknown`): the heavy effects' trial markers keep their proofs and quarantines per
    /// build (ADR-027 decision 13).
    pub fn set_build_id(&mut self, id: &str) {
        self.build_id = id.into();
    }

    /// Parses the arguments of a session, including the program name. Its data and
    /// libraries are only where `--data-dir` and `--lib-dir` say.
    pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Self, CliError> {
        let flags = Flags::collect(args.into_iter().skip(1))?;
        flags.refuse(&[CHECK_CONFIG], "a session")?;
        Self::from_flags(flags, InstallLayout::default())
    }

    fn from_flags(mut flags: Flags, layout: InstallLayout) -> Result<Self, CliError> {
        let exit_after = flags
            .take("--exit-after")
            .map(|v| parse_duration("--exit-after", v))
            .transpose()?;
        let backend = match flags.take("--backend") {
            Some(v) if v == "nested" => BackendConfig::Nested {
                size: flags
                    .take("--nested-size")
                    .map(|v| parse_size("--nested-size", v))
                    .transpose()?
                    .unwrap_or_else(|| {
                        let (w, h) = NESTED_DEFAULT_SIZE;
                        Size::new(w, h).expect("the default size is valid")
                    }),
                scale: flags
                    .take("--nested-scale")
                    .map(parse_scale_policy)
                    .transpose()?
                    .unwrap_or(NestedScalePolicy::FollowHost),
            },
            Some(v) if v == "tty" => {
                flags.refuse(&[AGENT_SESSION], "--backend tty")?;
                let check = flags.switch("--tty-check");
                if check {
                    flags.refuse(&SESSION_FLAGS, "--tty-check")?;
                }
                BackendConfig::Tty {
                    connector: flags.take("--connector"),
                    scale: flags
                        .take("--tty-scale")
                        .map(|v| parse_scale("--tty-scale", v))
                        .transpose()?,
                    vt_roundtrip: flags
                        .take("--tty-vt-roundtrip")
                        .map(parse_vt_roundtrip)
                        .transpose()?,
                    color: tty_color(&mut flags, check, exit_after)?,
                    check,
                }
            }
            Some(v) if v == "headless" => BackendConfig::Headless {
                outputs: flags
                    .take(OUTPUTS)
                    .map(parse_outputs)
                    .transpose()?
                    .unwrap_or_else(|| vec![HeadlessOutput::full_hd()]),
            },
            Some(value) => {
                return Err(CliError::Invalid {
                    flag: "--backend",
                    value,
                });
            }
            None => {
                return Err(CliError::Usage(
                    "--backend nested|headless|tty is required".into(),
                ));
            }
        };
        if let BackendConfig::Tty { .. } = backend
            && let Some(d) = exit_after
            && d > TTY_MAX_EXIT_AFTER
        {
            return Err(CliError::Invalid {
                flag: "--exit-after",
                value: format!("{}ms (more than 600s)", d.as_millis()),
            });
        }
        let debug_allow_gpu_lost = flags.switch(DEBUG_ALLOW_GPU_LOST);
        let config = Self {
            dirs: dirs(&mut flags, layout)?,
            modifiers: flags
                .take("--modifiers")
                .map(parse_modifiers)
                .transpose()?
                .unwrap_or(ModifierPolicy::CcsCc),
            socket: flags.take("--socket"),
            run: flags.take_all(RUN_FLAG),
            exit_when_clients_exit: flags.switch("--exit-when-clients-exit"),
            exit_after,
            exit_after_frames: flags
                .take("--exit-after-frames")
                .map(parse_frame_count)
                .transpose()?,
            validation: flags
                .take("--validation")
                .map(parse_validation)
                .transpose()?
                .unwrap_or(ValidationMode::Off),
            census_check: flags.switch("--census-check"),
            stats: flags.take("--stats").map(PathBuf::from),
            debug: debug_options(&mut flags)?,
            debug_allow_gpu_lost,
            recovery: RecoveryPolicy {
                limits: if debug_allow_gpu_lost {
                    RecoveryLimits::DEBUG
                } else {
                    RecoveryLimits::PRODUCTION
                },
                real_loss: if flags.switch(DEBUG_EXIT_ON_REAL_LOSS) {
                    flags.refuse(&[DEBUG_REBUILD_REAL_LOSS], DEBUG_EXIT_ON_REAL_LOSS)?;
                    RealLoss::Exit
                } else if flags.switch(DEBUG_REBUILD_REAL_LOSS) {
                    RealLoss::Rebuild
                } else {
                    RealLoss::default()
                },
            },
            x_sockets: x_sockets(&mut flags)?,
            font_dir: take_dir(&mut flags, FONT_DIR)?,
            no_trial_markers: flags.switch(DEBUG_NO_TRIAL_MARKERS),
            agent_session: flags.switch(AGENT_SESSION),
            build_id: trial::UNKNOWN.into(),
            backend,
        };
        flags.ensure_all_used()?;
        Ok(config)
    }
}

/// The flags as given, before they are interpreted.
#[derive(Default)]
struct Flags {
    values: BTreeMap<&'static str, Vec<String>>,
    switches: BTreeSet<&'static str>,
}

impl Flags {
    fn collect(args: impl Iterator<Item = OsString>) -> Result<Self, CliError> {
        let mut flags = Self::default();
        let mut args = args.map(|arg| {
            arg.into_string()
                .map_err(|arg| CliError::Usage(format!("argument {arg:?} is not UTF-8")))
        });
        while let Some(arg) = args.next().transpose()? {
            let (name, inline) = match arg.split_once('=') {
                Some((name, value)) => (name, Some(value.to_owned())),
                None => (arg.as_str(), None),
            };
            if let Some(&flag) = SWITCHES
                .iter()
                .chain(&HIDDEN_SWITCHES)
                .find(|&&s| s == name)
            {
                if inline.is_some() {
                    return Err(CliError::Usage(format!("{flag} takes no value")));
                }
                if !flags.switches.insert(flag) {
                    return Err(CliError::Usage(format!("{flag} is given twice")));
                }
            } else if let Some(&flag) = VALUE_FLAGS.iter().find(|&&f| f == name) {
                let value = match inline {
                    Some(v) => v,
                    None => args
                        .next()
                        .transpose()?
                        .ok_or_else(|| CliError::Usage(format!("{flag} needs a value")))?,
                };
                let values = flags.values.entry(flag).or_default();
                if flag != RUN_FLAG && !values.is_empty() {
                    return Err(CliError::Usage(format!("{flag} is given twice")));
                }
                values.push(value);
            } else {
                return Err(CliError::Usage(format!("unknown argument {arg:?}")));
            }
        }
        Ok(flags)
    }

    fn take(&mut self, flag: &'static str) -> Option<String> {
        self.take_all(flag).pop()
    }

    fn take_all(&mut self, flag: &'static str) -> Vec<String> {
        self.values.remove(flag).unwrap_or_default()
    }

    fn switch(&mut self, flag: &'static str) -> bool {
        self.switches.remove(flag)
    }

    /// Fails if one of `flags` is given: none applies with `with`.
    fn refuse(&self, flags: &[&'static str], with: &str) -> Result<(), CliError> {
        let given = flags
            .iter()
            .find(|&&flag| self.values.contains_key(flag) || self.switches.contains(flag));
        match given {
            Some(flag) => Err(CliError::Usage(format!(
                "{flag} does not apply with {with}"
            ))),
            None => Ok(()),
        }
    }

    /// Fails on any flag left: none applies with `with`.
    fn ensure_none_left(&self, with: &str) -> Result<(), CliError> {
        match self.values.keys().chain(&self.switches).next() {
            Some(flag) => Err(CliError::Usage(format!(
                "{flag} does not apply with {with}"
            ))),
            None => Ok(()),
        }
    }

    /// Fails on a flag that the chosen backend does not use.
    fn ensure_all_used(&self) -> Result<(), CliError> {
        match self.values.keys().chain(&self.switches).next() {
            Some(flag) => Err(CliError::Usage(format!(
                "{flag} does not apply to the chosen backend"
            ))),
            None => Ok(()),
        }
    }
}

/// The TTY's color flags. `--tty-hdr on` does not apply with `--tty-check`, every toggle
/// comes before `--exit-after`, and `--debug-fail-hdr-first-frame N` needs N toggles.
fn tty_color(
    flags: &mut Flags,
    check: bool,
    exit_after: Option<Duration>,
) -> Result<TtyColor, CliError> {
    const TOGGLE: &str = "--tty-hdr-toggle";
    const FAIL: &str = "--debug-fail-hdr-first-frame";
    let explicit = flags.take("--tty-hdr").map(parse_hdr_mode).transpose()?;
    let initial = explicit.unwrap_or(HdrMode::Off);
    if check && initial == HdrMode::On {
        return Err(CliError::Usage(
            "--tty-hdr on does not apply with --tty-check".into(),
        ));
    }

    let toggle_value = flags.take(TOGGLE);
    let toggles = toggle_value
        .as_deref()
        .map(parse_toggle_times)
        .transpose()?
        .unwrap_or_default();
    let (count, last) = (toggles.len(), toggles.last().copied());
    let hdr = HdrSchedule::new(initial, toggles).map_err(|_| CliError::Invalid {
        flag: TOGGLE,
        value: toggle_value.unwrap_or_default(),
    })?;
    if let (Some(last), Some(exit_after)) = (last, exit_after)
        && last >= exit_after
    {
        return Err(CliError::Usage(format!(
            "every {TOGGLE} time must come before --exit-after"
        )));
    }

    let fail_first_frame = flags
        .take(FAIL)
        .map(|value| {
            value
                .parse::<NonZeroU32>()
                .map_err(|_| CliError::Invalid { flag: FAIL, value })
        })
        .transpose()?;
    if let Some(n) = fail_first_frame
        && usize::try_from(n.get()).unwrap_or(usize::MAX) > count
    {
        return Err(CliError::Usage(format!(
            "{FAIL} {n} needs at least {n} {TOGGLE} times"
        )));
    }

    Ok(TtyColor {
        manual_hdr: explicit.is_some() || count > 0,
        hdr,
        fail_first_frame,
    })
}

/// The `--debug-*` drawing flags.
fn debug_options(flags: &mut Flags) -> Result<DebugOptions, CliError> {
    Ok(DebugOptions {
        invert: flags
            .take("--debug-invert")
            .map(parse_invert_rect)
            .transpose()?,
        invert_moving: flags
            .take("--debug-invert-moving")
            .map(parse_invert_size)
            .transpose()?,
        hdr_pattern: flags.switch("--debug-hdr-pattern"),
        gpu_delay: flags
            .take("--debug-gpu-delay")
            .map(parse_gpu_delay)
            .transpose()?,
    })
}

/// `--x-displays FIRST-LAST` (or one number) and `--x-socket-dir DIR`; the rest of the
/// place is X's.
fn x_sockets(flags: &mut Flags) -> Result<XSocketPlace, CliError> {
    let mut place = XSocketPlace::default();
    if let Some(value) = flags.take(X_DISPLAYS) {
        place.displays = parse_x_displays(&value).ok_or(CliError::Invalid {
            flag: X_DISPLAYS,
            value,
        })?;
    }
    if let Some(value) = flags.take(X_SOCKET_DIR) {
        if value.is_empty() {
            return Err(CliError::Invalid {
                flag: X_SOCKET_DIR,
                value,
            });
        }
        place.dir = PathBuf::from(value);
    }
    Ok(place)
}

/// `FIRST-LAST`, increasing, or one number.
fn parse_x_displays(value: &str) -> Option<RangeInclusive<u32>> {
    let (first, last) = value.split_once('-').unwrap_or((value, value));
    let (first, last) = (first.parse().ok()?, last.parse().ok()?);
    (first <= last).then_some(first..=last)
}

/// The session's directories as given: `--data-dir` and `--lib-dir` over `layout`.
fn dirs(flags: &mut Flags, layout: InstallLayout) -> Result<Dirs, CliError> {
    Ok(Dirs {
        config: take_dir(flags, CONFIG_DIR)?,
        state: take_dir(flags, STATE_DIR)?,
        cache: take_dir(flags, CACHE_DIR)?,
        runtime: None,
        layout: InstallLayout::new(
            take_dir(flags, DATA_DIR)?.or(layout.data),
            take_dir(flags, LIB_DIR)?.or(layout.lib),
        ),
    })
}

/// The directory of `flag`, if given: an absolute path.
fn take_dir(flags: &mut Flags, flag: &'static str) -> Result<Option<PathBuf>, CliError> {
    flags
        .take(flag)
        .map(|value| {
            let dir = PathBuf::from(&value);
            if dir.is_absolute() {
                Ok(dir)
            } else {
                Err(CliError::Invalid { flag, value })
            }
        })
        .transpose()
}

/// `on` or `off`.
fn parse_hdr_mode(value: String) -> Result<HdrMode, CliError> {
    match value.as_str() {
        "on" => Ok(HdrMode::On),
        "off" => Ok(HdrMode::Off),
        _ => Err(CliError::Invalid {
            flag: "--tty-hdr",
            value,
        }),
    }
}

/// `T1,T2,...`: durations ([`parse_duration`]).
fn parse_toggle_times(value: &str) -> Result<Vec<Duration>, CliError> {
    value
        .split(',')
        .map(|at| parse_duration("--tty-hdr-toggle", at.to_owned()))
        .collect()
}

/// `X,Y,W,H`: a rectangle of positive width and height.
fn parse_invert_rect(value: String) -> Result<Rect<i32, GlobalLogical>, CliError> {
    let rect = comma_integers::<4>(&value)
        .filter(|&[_, _, w, h]| w > 0 && h > 0)
        .and_then(|[x, y, w, h]| Rect::new(Point::new(x, y), Size::new(w, h).ok()?).ok());
    rect.ok_or(CliError::Invalid {
        flag: "--debug-invert",
        value,
    })
}

/// `W,H`, both positive.
fn parse_invert_size(value: String) -> Result<Size<i32, GlobalLogical>, CliError> {
    let size = comma_integers::<2>(&value)
        .filter(|&[w, h]| w > 0 && h > 0)
        .and_then(|[w, h]| Size::new(w, h).ok());
    size.ok_or(CliError::Invalid {
        flag: "--debug-invert-moving",
        value,
    })
}

/// Exactly `N` integers, separated by commas.
fn comma_integers<const N: usize>(value: &str) -> Option<[i32; N]> {
    let integers: Vec<i32> = value
        .split(',')
        .map(|n| n.parse().ok())
        .collect::<Option<_>>()?;
    integers.try_into().ok()
}

/// Whole milliseconds, 1 to [`MAX_GPU_DELAY`].
fn parse_gpu_delay(value: String) -> Result<Duration, CliError> {
    let delay = value
        .parse::<u64>()
        .ok()
        .map(Duration::from_millis)
        .filter(|delay| (Duration::from_millis(1)..=MAX_GPU_DELAY).contains(delay));
    delay.ok_or(CliError::Invalid {
        flag: "--debug-gpu-delay",
        value,
    })
}

/// `WxH`, both edges positive.
fn parse_size(flag: &'static str, value: String) -> Result<Size<i32, OutputLogical>, CliError> {
    let size = value
        .split_once('x')
        .and_then(|(w, h)| Some((w.parse::<i32>().ok()?, h.parse::<i32>().ok()?)))
        .filter(|&(w, h)| w > 0 && h > 0)
        .and_then(|(w, h)| Size::new(w, h).ok());
    size.ok_or(CliError::Invalid { flag, value })
}

/// `follow`, or a scale ([`parse_scale`]).
fn parse_scale_policy(value: String) -> Result<NestedScalePolicy, CliError> {
    if value == "follow" {
        return Ok(NestedScalePolicy::FollowHost);
    }
    parse_scale("--nested-scale", value).map(NestedScalePolicy::Fixed)
}

/// A positive decimal scale that is a multiple of 1/120.
fn parse_scale(flag: &'static str, value: String) -> Result<Scale120, CliError> {
    let scale = value
        .parse::<f64>()
        .ok()
        .map(|scale| scale * 120.0)
        .filter(|wire| wire.is_finite() && (wire - wire.round()).abs() < 1e-6)
        .map(f64::round)
        .filter(|&wire| wire >= 1.0 && wire <= f64::from(Scale120::MAX_WIRE))
        .and_then(|wire| Scale120::from_wire(wire as u32).ok());
    scale.ok_or(CliError::Invalid { flag, value })
}

/// `--outputs`: up to [`MAX_HEADLESS_OUTPUTS`] comma-separated `WxH[@HZ][:SCALE]`.
fn parse_outputs(value: String) -> Result<Vec<HeadlessOutput>, CliError> {
    let outputs: Option<Vec<HeadlessOutput>> = value.split(',').map(parse_output).collect();
    match outputs {
        Some(outputs) if (1..=MAX_HEADLESS_OUTPUTS).contains(&outputs.len()) => Ok(outputs),
        _ => Err(CliError::Invalid {
            flag: OUTPUTS,
            value,
        }),
    }
}

/// One output of `--outputs`: `WxH` (each side 1 to [`MAX_HEADLESS_EDGE`]), then `@HZ` and
/// `:SCALE` if given.
fn parse_output(output: &str) -> Option<HeadlessOutput> {
    let (rest, scale) = match output.split_once(':') {
        Some((rest, scale)) => (rest, parse_scale(OUTPUTS, scale.to_owned()).ok()?),
        None => (output, Scale120::ONE),
    };
    let (size, refresh_mhz) = match rest.split_once('@') {
        Some((size, hz)) => (size, parse_millihertz(hz)?),
        None => (rest, HEADLESS_REFRESH_MHZ),
    };
    let (w, h) = size.split_once('x')?;
    let edge = |v: &str| {
        v.parse::<i32>()
            .ok()
            .filter(|v| (1..=MAX_HEADLESS_EDGE).contains(v))
    };
    let size: Size<i32, Framebuffer> = Size::new(edge(w)?, edge(h)?).ok()?;
    Some(HeadlessOutput {
        mode: Mode { size, refresh_mhz },
        scale,
    })
}

/// A refresh in Hz with up to three decimals, from 2 to 1000, in mHz.
fn parse_millihertz(hz: &str) -> Option<u32> {
    let (whole, fraction) = hz.split_once('.').unwrap_or((hz, ""));
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(whole) || !(fraction.is_empty() || digits(fraction)) || fraction.len() > 3 {
        return None;
    }
    let fraction = format!("{fraction:0<3}");
    let mhz = whole
        .parse::<u32>()
        .ok()?
        .checked_mul(1000)?
        .checked_add(fraction.parse::<u32>().ok()?)?;
    (MIN_HEADLESS_REFRESH_MHZ..=MAX_HEADLESS_REFRESH_MHZ)
        .contains(&mhz)
        .then_some(mhz)
}

/// A positive whole number of milliseconds (`ms`), seconds (`s` or no suffix) or minutes (`m`).
fn parse_duration(flag: &'static str, value: String) -> Result<Duration, CliError> {
    let digits = value.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let unit = &value[digits.len()..];
    let duration = digits
        .parse::<u64>()
        .ok()
        .filter(|&n| n > 0)
        .and_then(|n| match unit {
            "ms" => Some(Duration::from_millis(n)),
            "" | "s" => Some(Duration::from_secs(n)),
            "m" => n.checked_mul(60).map(Duration::from_secs),
            _ => None,
        });
    duration.ok_or(CliError::Invalid { flag, value })
}

/// `VT:AFTER[:N]`: a virtual terminal (1 or more), a duration and how many times to switch
/// (1 or more; [`VT_ROUNDTRIP_SWITCHES`] without it).
fn parse_vt_roundtrip(value: String) -> Result<(u32, Duration, u32), CliError> {
    const FLAG: &str = "--tty-vt-roundtrip";
    let mut parts = value.split(':');
    let (Some(vt), Some(after), switches, None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(CliError::Invalid { flag: FLAG, value });
    };
    let after = parse_duration(FLAG, after.to_owned())?;
    let switches = match switches.map(str::parse::<u32>) {
        None => Ok(VT_ROUNDTRIP_SWITCHES),
        Some(Ok(n)) if n > 0 => Ok(n),
        Some(_) => Err(()),
    };
    match (vt.parse::<u32>(), switches) {
        (Ok(vt), Ok(switches)) if vt > 0 => Ok((vt, after, switches)),
        _ => Err(CliError::Invalid { flag: FLAG, value }),
    }
}

/// `linear`, `tiled`, `ccs` or `all`.
fn parse_modifiers(value: String) -> Result<ModifierPolicy, CliError> {
    match value.as_str() {
        "linear" => Ok(ModifierPolicy::Linear),
        "tiled" => Ok(ModifierPolicy::Tiled),
        "ccs" => Ok(ModifierPolicy::Ccs),
        "all" => Ok(ModifierPolicy::CcsCc),
        _ => Err(CliError::Invalid {
            flag: "--modifiers",
            value,
        }),
    }
}

/// `off`, `on` or `fatal`.
fn parse_validation(value: String) -> Result<ValidationMode, CliError> {
    match value.as_str() {
        "off" => Ok(ValidationMode::Off),
        "on" => Ok(ValidationMode::On),
        "fatal" => Ok(ValidationMode::Fatal),
        _ => Err(CliError::Invalid {
            flag: "--validation",
            value,
        }),
    }
}

/// A positive frame count.
fn parse_frame_count(value: String) -> Result<u64, CliError> {
    match value.parse::<u64>() {
        Ok(n) if n > 0 => Ok(n),
        _ => Err(CliError::Invalid {
            flag: "--exit-after-frames",
            value,
        }),
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::path::PathBuf;
    use std::time::Duration;

    use koke_geom::{Scale120, Size};

    use super::{
        BackendConfig, CliError, Command, DebugOptions, LaunchConfig, TtyColor, ValidationMode,
    };
    use crate::app::config::ConfigCheck;
    use crate::app::dirs::{Dirs, InstallLayout};
    use crate::app::headless::HeadlessOutput;
    use crate::app::nested::scale::NestedScalePolicy;
    use crate::app::recovery::{RealLoss, RecoveryLimits};
    use crate::app::tty::color::HdrMode;
    use crate::app::xwayland::XSocketPlace;
    use crate::output::configure::Mode;
    use crate::vk_smithay::ModifierPolicy;

    fn parse(args: &[&str]) -> Result<LaunchConfig, CliError> {
        LaunchConfig::parse(
            std::iter::once("kokewm")
                .chain(args.iter().copied())
                .map(OsString::from),
        )
    }

    fn rejects(args: &[&str]) {
        assert!(parse(args).is_err(), "accepted {args:?}");
    }

    #[test]
    fn cli_parses_all_flags_and_bounds_the_ttys_exit_after() {
        let cfg = parse(&[
            "--backend",
            "nested",
            "--nested-size",
            "1920x1080",
            "--nested-scale=1.5",
            "--modifiers",
            "linear",
            "--socket",
            "kokewm-test",
            "--run",
            "foot",
            "--run",
            "GTK_A11Y=none gtk4-demo",
            "--exit-when-clients-exit",
            "--exit-after",
            "60s",
            "--exit-after-frames",
            "100",
            "--validation",
            "fatal",
            "--census-check",
            "--stats",
            "/x/stats.log",
        ])
        .unwrap();
        let BackendConfig::Nested { size, scale } = cfg.backend else {
            panic!("{:?}", cfg.backend);
        };
        assert_eq!(size, Size::new(1920, 1080).unwrap());
        assert_eq!(
            scale,
            NestedScalePolicy::Fixed(Scale120::from_wire(180).unwrap())
        );
        assert_eq!(cfg.modifiers, ModifierPolicy::Linear);
        assert_eq!(cfg.socket.as_deref(), Some("kokewm-test"));
        assert_eq!(cfg.run, ["foot", "GTK_A11Y=none gtk4-demo"]);
        assert!(cfg.exit_when_clients_exit);
        assert_eq!(cfg.exit_after, Some(Duration::from_secs(60)));
        assert_eq!(cfg.exit_after_frames, Some(100));
        assert_eq!(cfg.validation, ValidationMode::Fatal);
        assert!(cfg.census_check);
        assert_eq!(cfg.stats, Some(PathBuf::from("/x/stats.log")));

        let tty = parse(&[
            "--backend",
            "tty",
            "--exit-after",
            "600s",
            "--connector",
            "DP-1",
            "--tty-vt-roundtrip",
            "2:10s",
        ])
        .unwrap();
        let BackendConfig::Tty {
            connector,
            scale,
            vt_roundtrip,
            check,
            ..
        } = tty.backend
        else {
            panic!("{:?}", tty.backend);
        };
        assert_eq!(connector.as_deref(), Some("DP-1"));
        assert_eq!(scale, None);
        assert_eq!(vt_roundtrip, Some((2, Duration::from_secs(10), 3)));
        assert!(!check);
        assert_eq!(tty.exit_after, Some(Duration::from_secs(600)));

        let unbounded = parse(&["--backend", "tty"]).expect("ends by its exit binding");
        assert_eq!(unbounded.exit_after, None);
        let check = parse(&["--backend", "tty", "--tty-check"]).expect("ends by itself");
        assert_eq!(check.exit_after, None);
        rejects(&["--backend", "tty", "--exit-after", "601s"]);
        rejects(&["--backend", "tty", "--exit-after", "11m"]);
        assert!(parse(&["--backend", "tty", "--exit-after", "10m"]).is_ok());
    }

    #[test]
    fn defaults() {
        let cfg = parse(&["--backend", "nested"]).unwrap();
        let BackendConfig::Nested { size, scale } = cfg.backend else {
            panic!("{:?}", cfg.backend);
        };
        assert_eq!(size, Size::new(1280, 800).unwrap());
        assert_eq!(scale, NestedScalePolicy::FollowHost);
        assert_eq!(cfg.modifiers, ModifierPolicy::CcsCc);
        assert_eq!(cfg.socket, None);
        assert!(cfg.run.is_empty());
        assert!(!cfg.exit_when_clients_exit);
        assert_eq!(cfg.exit_after, None);
        assert_eq!(cfg.exit_after_frames, None);
        assert_eq!(cfg.validation, ValidationMode::Off);
        assert!(!cfg.census_check);
        assert_eq!(cfg.stats, None);

        let tty = parse(&["--backend", "tty", "--exit-after", "5s"]).unwrap();
        assert!(matches!(
            tty.backend,
            BackendConfig::Tty {
                connector: None,
                scale: None,
                vt_roundtrip: None,
                check: false,
                ..
            }
        ));
    }

    #[test]
    fn an_agents_own_session_is_never_the_users() {
        for backend in ["headless", "nested"] {
            let plain = parse(&["--backend", backend]).unwrap();
            assert!(!plain.agent_session);
            let asked = parse(&["--backend", backend, "--agent-session"]).unwrap();
            assert!(asked.agent_session);
        }
        rejects(&["--backend", "tty", "--agent-session"]);
        rejects(&["--backend", "tty", "--tty-check", "--agent-session"]);
        assert!(!LaunchConfig::USAGE.contains("--agent-session"));
    }

    #[test]
    fn value_syntax() {
        let exit_after =
            |v: &str| parse(&["--backend", "nested", "--exit-after", v]).map(|c| c.exit_after);
        assert_eq!(exit_after("10").unwrap(), Some(Duration::from_secs(10)));
        assert_eq!(
            exit_after("500ms").unwrap(),
            Some(Duration::from_millis(500))
        );
        assert_eq!(exit_after("2m").unwrap(), Some(Duration::from_secs(120)));
        assert!(exit_after("0s").is_err());
        assert!(exit_after("1.5s").is_err());
        assert!(exit_after("s").is_err());

        let scale = |v: &str| {
            parse(&["--backend", "nested", "--nested-scale", v]).map(|c| match c.backend {
                BackendConfig::Nested { scale, .. } => scale,
                _ => unreachable!(),
            })
        };
        assert_eq!(scale("follow").unwrap(), NestedScalePolicy::FollowHost);
        assert_eq!(scale("1").unwrap(), NestedScalePolicy::Fixed(Scale120::ONE));
        assert_eq!(
            scale("1.25").unwrap(),
            NestedScalePolicy::Fixed(Scale120::from_wire(150).unwrap())
        );
        assert!(scale("0").is_err());
        assert!(scale("1.333").is_err(), "not a multiple of 1/120");
        assert!(scale("17").is_err());
        assert!(scale("-1").is_err());
        assert!(scale("NaN").is_err());

        for (value, policy) in [
            ("linear", ModifierPolicy::Linear),
            ("tiled", ModifierPolicy::Tiled),
            ("ccs", ModifierPolicy::Ccs),
            ("all", ModifierPolicy::CcsCc),
        ] {
            let cfg = parse(&["--backend", "nested", "--modifiers", value]).unwrap();
            assert_eq!(cfg.modifiers, policy);
        }
        for (value, mode) in [
            ("off", ValidationMode::Off),
            ("on", ValidationMode::On),
            ("fatal", ValidationMode::Fatal),
        ] {
            let cfg = parse(&["--backend", "nested", "--validation", value]).unwrap();
            assert_eq!(cfg.validation, mode);
        }

        rejects(&["--backend", "nested", "--nested-size", "0x800"]);
        rejects(&["--backend", "nested", "--nested-size", "1280"]);
        rejects(&["--backend", "nested", "--nested-size", "-1x800"]);
        rejects(&["--backend", "nested", "--modifiers", "mc_ccs"]);
        rejects(&["--backend", "nested", "--validation", "maybe"]);
        rejects(&["--backend", "nested", "--exit-after-frames", "0"]);
        rejects(&[
            "--backend",
            "tty",
            "--exit-after",
            "5s",
            "--tty-vt-roundtrip",
            "0:1s",
        ]);
        rejects(&[
            "--backend",
            "tty",
            "--exit-after",
            "5s",
            "--tty-vt-roundtrip",
            "2",
        ]);
        let roundtrip = |v: &str| {
            parse(&["--backend", "tty", "--tty-vt-roundtrip", v]).map(|c| match c.backend {
                BackendConfig::Tty { vt_roundtrip, .. } => vt_roundtrip,
                _ => unreachable!(),
            })
        };
        assert_eq!(
            roundtrip("2:20s:10").unwrap(),
            Some((2, Duration::from_secs(20), 10)),
            "S6a's ten round trips"
        );
        assert_eq!(
            roundtrip("3:500ms").unwrap(),
            Some((3, Duration::from_millis(500), 3)),
            "three unless given"
        );
        for refused in ["2:20s:0", "2:20s:x", "2:20s:10:1", "2:20s:", "2::10"] {
            assert!(roundtrip(refused).is_err(), "{refused}");
        }
    }

    #[test]
    fn usage_errors() {
        rejects(&[]);
        rejects(&["--backend", "x11"]);
        rejects(&["--backend"]);
        rejects(&["--backend", "nested", "--frobnicate"]);
        rejects(&["--backend", "nested", "stray"]);
        rejects(&["--backend", "nested", "--census-check=yes"]);
        rejects(&["--backend", "nested", "--socket", "a", "--socket", "b"]);
        rejects(&["--backend", "nested", "--connector", "DP-1"]);
        rejects(&["--backend", "nested", "--tty-vt-roundtrip", "2:1s"]);
        rejects(&[
            "--backend",
            "tty",
            "--exit-after",
            "5s",
            "--nested-size",
            "10x10",
        ]);
        rejects(&[
            "--backend",
            "tty",
            "--exit-after",
            "5s",
            "--nested-scale",
            "follow",
        ]);
        assert!(matches!(
            parse(&["--backend", "nested", "--frobnicate"]),
            Err(CliError::Usage(_))
        ));
        assert!(matches!(
            parse(&["--backend", "nested", "--modifiers", "mc_ccs"]),
            Err(CliError::Invalid {
                flag: "--modifiers",
                ..
            })
        ));
    }

    fn headless(outputs: &str) -> Result<Vec<HeadlessOutput>, CliError> {
        match parse(&["--backend", "headless", "--outputs", outputs])?.backend {
            BackendConfig::Headless { outputs } => Ok(outputs),
            other => panic!("{other:?}"),
        }
    }

    fn headless_output(w: i32, h: i32, refresh_mhz: u32, scale_wire: u32) -> HeadlessOutput {
        HeadlessOutput {
            mode: Mode {
                size: Size::new(w, h).unwrap(),
                refresh_mhz,
            },
            scale: Scale120::from_wire(scale_wire).unwrap(),
        }
    }

    /// `--outputs` lists the headless outputs, left to right: each `WxH`, its refresh in Hz
    /// after `@` (60 unless given, 2 to 1000, to the millihertz), and its scale after `:` (1
    /// unless given). Without it, one 1920x1080 output at 60 Hz. Below 2 Hz a frame would be
    /// late, and below about 0.08 Hz lost, before its vblank (Codex's D3-04).
    #[test]
    fn headless_outputs() {
        assert_eq!(
            headless("1920x1080@60,3840x2160@143.998:1.5,640x480").unwrap(),
            [
                headless_output(1920, 1080, 60_000, 120),
                headless_output(3840, 2160, 143_998, 180),
                headless_output(640, 480, 60_000, 120),
            ]
        );
        assert_eq!(
            headless("1280x720:2").unwrap(),
            [headless_output(1280, 720, 60_000, 240)]
        );
        assert_eq!(
            headless("800x600@59.94").unwrap(),
            [headless_output(800, 600, 59_940, 120)]
        );
        assert_eq!(
            headless("640x480@2,640x480@1000").unwrap(),
            [
                headless_output(640, 480, 2_000, 120),
                headless_output(640, 480, 1_000_000, 120),
            ],
            "the slowest and the fastest refresh"
        );
        let cfg = parse(&["--backend", "headless", "--exit-after", "10m"]).unwrap();
        let BackendConfig::Headless { outputs } = cfg.backend else {
            panic!("{:?}", cfg.backend);
        };
        assert_eq!(outputs, [headless_output(1920, 1080, 60_000, 120)]);
        assert_eq!(cfg.exit_after, Some(Duration::from_secs(600)));

        let nine = ["64x64"; 9].join(",");
        for invalid in [
            "",
            "1920",
            "0x1080",
            "1920x0",
            "-1x10",
            "16385x16",
            "1920x1080@0",
            "1920x1080@0.05",
            "1920x1080@0.999",
            "1920x1080@1",
            "1920x1080@1.999",
            "1920x1080@1000.001",
            "1920x1080@1001",
            "1920x1080@60.0001",
            "1920x1080@x",
            "1920x1080@",
            "1920x1080:1.333",
            "1920x1080:0",
            "1920x1080:",
            "1920x1080@60:1.5:2",
            "1920x1080,,640x480",
            "1920x1080,",
            nine.as_str(),
        ] {
            assert!(
                is_invalid(&headless(invalid), "--outputs"),
                "{invalid:?}: {:?}",
                headless(invalid)
            );
        }
        assert!(headless(&["64x64"; 8].join(",")).is_ok(), "eight");
        rejects(&["--backend", "nested", "--outputs", "1920x1080"]);
        rejects(&["--backend", "tty", "--outputs", "1920x1080"]);
        rejects(&["--backend", "headless", "--nested-size", "1920x1080"]);
        rejects(&["--backend", "headless", "--connector", "DP-1"]);
        rejects(&["--backend", "headless", "--tty-check"]);
    }

    fn tty(args: &[&str]) -> Result<BackendConfig, CliError> {
        let args = [&["--backend", "tty", "--exit-after", "10s"], args].concat();
        parse(&args).map(|cfg| cfg.backend)
    }

    /// `--tty-scale` takes the scales `--nested-scale` takes (not `follow`); the TTY's is 1
    /// unless given.
    #[test]
    fn tty_scale_is_a_multiple_of_1_120() {
        let scale = |v: &str| match tty(&["--tty-scale", v])? {
            BackendConfig::Tty { scale, .. } => Ok(scale),
            _ => unreachable!(),
        };
        assert_eq!(scale("1").unwrap(), Some(Scale120::ONE));
        assert_eq!(scale("1.5").unwrap(), Scale120::from_wire(180).ok());
        assert_eq!(scale("2").unwrap(), Scale120::from_wire(240).ok());
        for invalid in ["follow", "0", "1.333", "17", "-1", "NaN"] {
            assert!(
                matches!(
                    scale(invalid),
                    Err(CliError::Invalid {
                        flag: "--tty-scale",
                        ..
                    })
                ),
                "{invalid}"
            );
        }
        rejects(&["--backend", "nested", "--tty-scale", "1.5"]);
    }

    /// `--tty-check` checks the display path without a session: it still needs
    /// `--exit-after`, and refuses what only a session uses.
    #[test]
    fn tty_check_refuses_what_only_a_session_uses() {
        let check = tty(&[
            "--tty-check",
            "--connector",
            "DP-2",
            "--tty-scale",
            "1.5",
            "--modifiers",
            "linear",
            "--validation",
            "on",
            "--census-check",
            "--stats",
            "/x/stats.log",
        ])
        .unwrap();
        assert!(matches!(check, BackendConfig::Tty { check: true, .. }));

        for session_only in [
            &["--run", "foot"][..],
            &["--socket", "kokewm-9"],
            &["--exit-when-clients-exit"],
            &["--exit-after-frames", "10"],
            &["--tty-vt-roundtrip", "2:20s"],
            &["--debug-exit-on-real-loss"],
        ] {
            let refused = tty(&[&["--tty-check"], session_only].concat());
            assert!(
                matches!(&refused, Err(CliError::Usage(m)) if m.contains("--tty-check")),
                "{session_only:?}: {refused:?}"
            );
        }
        rejects(&["--backend", "nested", "--tty-check"]);
    }

    fn tty_color(args: &[&str]) -> Result<TtyColor, CliError> {
        match tty(args)? {
            BackendConfig::Tty { color, .. } => Ok(color),
            _ => unreachable!(),
        }
    }

    fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }

    fn is_usage_naming<T>(result: &Result<T, CliError>, flag: &str) -> bool {
        matches!(&result, Err(CliError::Usage(m)) if m.contains(flag))
    }

    fn is_invalid<T>(result: &Result<T, CliError>, flag: &str) -> bool {
        matches!(&result, Err(CliError::Invalid { flag: f, .. }) if *f == flag)
    }

    /// The TTY color of a session of 80 s (S4's `hdr-toggle`).
    fn tty_color_80s(args: &[&str]) -> Result<TtyColor, CliError> {
        let args = [&["--backend", "tty", "--exit-after", "80s"], args].concat();
        match parse(&args)?.backend {
            BackendConfig::Tty { color, .. } => Ok(color),
            _ => unreachable!(),
        }
    }

    /// S4's `hdr-toggle` and `hdr-rollback` (M1b 7), with HDR at the start.
    #[test]
    fn tty_color_flags() {
        let color = tty_color_80s(&[
            "--tty-hdr",
            "on",
            "--tty-hdr-toggle",
            "20,40s,60",
            "--debug-fail-hdr-first-frame",
            "2",
        ])
        .unwrap();
        assert_eq!(color.hdr.initial(), HdrMode::On);
        assert_eq!(color.hdr.mode_at(secs(20)), HdrMode::Off);
        assert_eq!(color.hdr.mode_at(secs(40)), HdrMode::On);
        assert_eq!(color.hdr.mode_at(secs(60)), HdrMode::Off);
        assert_eq!(color.hdr.next_toggle(secs(60)), None);
        assert_eq!(color.fail_first_frame.map(|n| n.get()), Some(2));

        let toggle = tty_color_80s(&["--tty-hdr-toggle=500ms,1m"]).unwrap();
        assert_eq!(toggle.hdr.initial(), HdrMode::Off);
        assert_eq!(
            toggle.hdr.next_toggle(Duration::ZERO),
            Some(Duration::from_millis(500))
        );
        assert_eq!(toggle.hdr.next_toggle(secs(1)), Some(secs(60)));

        let off = tty_color(&["--tty-hdr", "off"]).unwrap();
        assert_eq!(off.hdr.initial(), HdrMode::Off);
        assert!(off.manual_hdr);
    }

    #[test]
    fn tty_color_defaults() {
        let color = tty_color(&[]).unwrap();
        assert!(!color.manual_hdr);
        assert_eq!(color.hdr.initial(), HdrMode::Off);
        assert_eq!(color.hdr.next_toggle(Duration::ZERO), None);
        assert_eq!(color.fail_first_frame, None);

        let hdr = tty_color(&["--tty-hdr", "on"]).unwrap();
        assert_eq!(hdr.hdr.initial(), HdrMode::On);
        assert_eq!(hdr.hdr.mode_at(secs(600)), HdrMode::On);
    }

    /// `--tty-check` writes no color (M1b 4.5): it refuses `--tty-hdr on` and every color
    /// and debug flag a session uses, and takes `--tty-hdr off`, which writes nothing.
    #[test]
    fn tty_check_refuses_hdr_and_the_debug_flags() {
        assert!(is_usage_naming(
            &tty(&["--tty-check", "--tty-hdr", "on"]),
            "--tty-check"
        ));
        assert!(matches!(
            tty(&["--tty-check", "--tty-hdr", "off"]),
            Ok(BackendConfig::Tty { check: true, .. })
        ));
        for session_only in [
            &["--tty-hdr-toggle", "20"][..],
            &["--debug-fail-hdr-first-frame", "1"],
            &["--debug-invert", "0,0,10,10"],
            &["--debug-invert-moving", "10,10"],
            &["--debug-hdr-pattern"],
            &["--debug-gpu-delay", "25"],
            &["--debug-allow-gpu-lost"],
        ] {
            let refused = tty(&[&["--tty-check"], session_only].concat());
            assert!(
                is_usage_naming(&refused, "--tty-check"),
                "{session_only:?}: {refused:?}"
            );
        }
    }

    #[test]
    fn tty_hdr_takes_on_or_off() {
        for invalid in ["yes", "ON", "1", ""] {
            assert!(
                is_invalid(&tty(&["--tty-hdr", invalid]), "--tty-hdr"),
                "{invalid}"
            );
        }
    }

    /// Toggle times are durations from the start, increasing, and before `--exit-after`
    /// (`tty` gives 10 s).
    #[test]
    fn tty_hdr_toggle_limits() {
        assert!(tty_color(&["--tty-hdr-toggle", "9"]).is_ok());
        assert!(tty_color(&["--tty-hdr-toggle", "9999ms"]).is_ok());
        for invalid in [
            "", "0", "0,5", "5,5", "5,3", "5,,8", "1.5", "-5", "5;8", "5,x",
        ] {
            assert!(
                is_invalid(&tty(&["--tty-hdr-toggle", invalid]), "--tty-hdr-toggle"),
                "{invalid}"
            );
        }
        for late in ["10", "5,10s", "11", "10m"] {
            assert!(
                is_usage_naming(&tty(&["--tty-hdr-toggle", late]), "--exit-after"),
                "{late}"
            );
        }
    }

    /// The Nth switch must be one the toggles make: N is 1 to the number of toggles.
    #[test]
    fn debug_fail_hdr_first_frame_limits() {
        let fail = |toggles: &str, n: &str| {
            tty_color(&[
                "--tty-hdr-toggle",
                toggles,
                "--debug-fail-hdr-first-frame",
                n,
            ])
            .map(|c| c.fail_first_frame.map(|n| n.get()))
        };
        assert_eq!(fail("5,8", "1").unwrap(), Some(1));
        assert_eq!(fail("5,8", "2").unwrap(), Some(2));
        assert!(is_usage_naming(&fail("5,8", "3"), "--tty-hdr-toggle"));
        for invalid in ["0", "-1", "x", "1.5", ""] {
            assert!(
                is_invalid(&fail("5,8", invalid), "--debug-fail-hdr-first-frame"),
                "{invalid}"
            );
        }
        for no_toggles in [&[][..], &["--tty-hdr", "on"]] {
            let refused = tty(&[no_toggles, &["--debug-fail-hdr-first-frame", "1"]].concat());
            assert!(
                is_usage_naming(&refused, "--tty-hdr-toggle"),
                "{no_toggles:?}"
            );
        }
    }

    #[test]
    fn tty_color_flags_do_not_apply_to_nested() {
        for tty_only in [
            &["--tty-hdr", "on"][..],
            &["--tty-hdr", "off"],
            &["--tty-hdr-toggle", "5"],
            &["--debug-fail-hdr-first-frame", "1"],
        ] {
            let refused = parse(&[&["--backend", "nested"], tty_only].concat());
            assert!(
                matches!(&refused, Err(CliError::Usage(m)) if m.contains("chosen backend")),
                "{tty_only:?}: {refused:?}"
            );
        }
    }

    fn debug(args: &[&str]) -> Result<DebugOptions, CliError> {
        parse(&[&["--backend", "nested"], args].concat()).map(|cfg| cfg.debug)
    }

    /// The debug flags apply to both backends (S4's `split` and `delay`, M1b 7).
    #[test]
    fn debug_flags() {
        let flags = [
            "--debug-invert",
            "100,-20,300,400",
            "--debug-invert-moving",
            "64,48",
            "--debug-hdr-pattern",
            "--debug-gpu-delay",
            "25",
        ];
        let nested = debug(&flags).unwrap();
        let tty = parse(&[&["--backend", "tty", "--exit-after", "60s"][..], &flags].concat())
            .unwrap()
            .debug;
        for options in [nested, tty] {
            let invert = options.invert.unwrap();
            assert_eq!(
                (invert.left(), invert.top(), invert.width(), invert.height()),
                (100, -20, 300, 400)
            );
            assert_eq!(options.invert_moving, Some(Size::new(64, 48).unwrap()));
            assert!(options.hdr_pattern);
            assert_eq!(options.gpu_delay, Some(Duration::from_millis(25)));
        }

        let none = debug(&[]).unwrap();
        assert_eq!(none.invert, None);
        assert_eq!(none.invert_moving, None);
        assert!(!none.hdr_pattern);
        assert_eq!(none.gpu_delay, None);
    }

    /// `--debug-allow-gpu-lost` is off by default and set when given, on either backend
    /// (m3-plan Z2, 3 の 7).
    #[test]
    fn debug_allow_gpu_lost_flag() {
        assert!(
            !parse(&["--backend", "nested"])
                .unwrap()
                .debug_allow_gpu_lost
        );
        assert!(
            parse(&["--backend", "nested", "--debug-allow-gpu-lost"])
                .unwrap()
                .debug_allow_gpu_lost
        );
        assert!(
            parse(&[
                "--backend",
                "tty",
                "--exit-after",
                "60s",
                "--debug-allow-gpu-lost"
            ])
            .unwrap()
            .debug_allow_gpu_lost
        );
    }

    /// B3 (Q4, Q6), J-12539: `--debug-allow-gpu-lost` selects the debug guard limits (a 2 s
    /// window, so that e2e and S7a can inject again and again); a loss the driver reported
    /// is rebuilt by default (`RealLoss::Rebuild`, which `--debug-rebuild-real-loss` still
    /// names), and `--debug-exit-on-real-loss` ends the session on it instead
    /// (`RealLoss::Exit`). Without the debug flag, the production limits.
    #[test]
    fn the_debug_flags_select_the_debug_limits_and_the_real_loss_policy() {
        let recovery = |args: &[&str]| parse(args).expect("a session").recovery;

        let plain = recovery(&["--backend", "nested"]);
        assert_eq!(plain.limits, RecoveryLimits::PRODUCTION);
        assert_eq!(plain.real_loss, RealLoss::Rebuild);

        let debug = recovery(&["--backend", "nested", "--debug-allow-gpu-lost"]);
        assert_eq!(debug.limits, RecoveryLimits::DEBUG);
        assert_eq!(debug.real_loss, RealLoss::Rebuild);

        let exit = recovery(&["--backend", "nested", "--debug-exit-on-real-loss"]);
        assert_eq!(exit.limits, RecoveryLimits::PRODUCTION);
        assert_eq!(exit.real_loss, RealLoss::Exit);

        let debug_exit = recovery(&[
            "--backend",
            "tty",
            "--exit-after",
            "60s",
            "--debug-allow-gpu-lost",
            "--debug-exit-on-real-loss",
        ]);
        assert_eq!(debug_exit.limits, RecoveryLimits::DEBUG);
        assert_eq!(debug_exit.real_loss, RealLoss::Exit);

        let real = recovery(&[
            "--backend",
            "tty",
            "--exit-after",
            "60s",
            "--debug-rebuild-real-loss",
        ]);
        assert_eq!(real.limits, RecoveryLimits::PRODUCTION);
        assert_eq!(real.real_loss, RealLoss::Rebuild);

        let both = recovery(&[
            "--backend",
            "nested",
            "--debug-allow-gpu-lost",
            "--debug-rebuild-real-loss",
        ]);
        assert_eq!(both.limits, RecoveryLimits::DEBUG);
        assert_eq!(both.real_loss, RealLoss::Rebuild);
    }

    /// J-12539: the two real-loss flags ask for opposite policies; given together, the
    /// command line is refused.
    #[test]
    fn the_real_loss_flags_contradict() {
        let r = parse(&[
            "--backend",
            "nested",
            "--debug-rebuild-real-loss",
            "--debug-exit-on-real-loss",
        ]);
        assert!(
            matches!(&r, Err(CliError::Usage(m))
                if m == "--debug-rebuild-real-loss does not apply with --debug-exit-on-real-loss"),
            "{r:?}"
        );
    }

    #[test]
    fn debug_flag_limits() {
        let delay = |v: &str| debug(&["--debug-gpu-delay", v]).map(|d| d.gpu_delay);
        assert_eq!(delay("1").unwrap(), Some(Duration::from_millis(1)));
        assert_eq!(delay("40").unwrap(), Some(Duration::from_millis(40)));
        for invalid in ["0", "41", "-1", "1.5", "25ms", ""] {
            assert!(
                is_invalid(&delay(invalid), "--debug-gpu-delay"),
                "{invalid}"
            );
        }

        for invalid in [
            "1,2,3",
            "1,2,3,4,5",
            "0,0,0,10",
            "0,0,10,0",
            "0,0,-10,10",
            "0,0,10x10",
            "2147483600,0,100,100",
            "a,b,c,d",
            "",
        ] {
            assert!(
                is_invalid(&debug(&["--debug-invert", invalid]), "--debug-invert"),
                "{invalid}"
            );
        }
        for invalid in ["0,10", "10,0", "-10,10", "10", "10,10,10", "10x10", ""] {
            assert!(
                is_invalid(
                    &debug(&["--debug-invert-moving", invalid]),
                    "--debug-invert-moving"
                ),
                "{invalid}"
            );
        }
        rejects(&[
            "--backend",
            "nested",
            "--debug-hdr-pattern",
            "--debug-hdr-pattern",
        ]);
        rejects(&["--backend", "nested", "--debug-hdr-pattern=yes"]);
    }

    /// M2 O8 (A12's list): `--debug-cursor` (the real cursor, A6, replaces it) and
    /// `--tty-sdr-white` (`outputs.toml`'s `sdr_white` and kokectl's `--sdr-white` replace it)
    /// are gone: unknown arguments, which the usage no longer names.
    #[test]
    fn the_removed_flags_are_unknown() {
        for (backend, removed) in [
            ("nested", &["--debug-cursor"][..]),
            ("tty", &["--debug-cursor"]),
            ("tty", &["--tty-hdr", "on", "--tty-sdr-white", "203"]),
        ] {
            let args = [&["--backend", backend, "--exit-after", "60s"][..], removed].concat();
            let refused = parse(&args);
            assert!(
                matches!(&refused, Err(CliError::Usage(m)) if m.contains("unknown argument")),
                "{removed:?}: {refused:?}"
            );
        }
        for removed in ["--debug-cursor", "--tty-sdr-white"] {
            assert!(!LaunchConfig::USAGE.contains(removed), "{removed}");
        }
    }

    #[test]
    fn usage_names_every_flag() {
        for flag in super::VALUE_FLAGS.iter().chain(&super::SWITCHES) {
            assert!(LaunchConfig::USAGE.contains(flag), "{flag}");
        }
        for flag in super::HIDDEN_SWITCHES {
            assert!(!LaunchConfig::USAGE.contains(flag), "{flag}");
        }
    }

    /// G8: `--debug-no-trial-markers` is a hidden session switch, off by default; the build
    /// is `unknown` until the binary says.
    #[test]
    fn the_trial_markers_flag_is_a_hidden_session_switch() {
        let plain = parse(&["--backend", "headless"]).unwrap();
        assert!(!plain.no_trial_markers);
        assert_eq!(plain.build_id, "unknown");
        let mut bypassed = parse(&["--backend", "headless", "--debug-no-trial-markers"]).unwrap();
        assert!(bypassed.no_trial_markers);
        bypassed.set_build_id("a1b2c3d4e5f6-0-0");
        assert_eq!(bypassed.build_id, "a1b2c3d4e5f6-0-0");
        assert!(matches!(
            parse(&["--backend", "headless", "--debug-no-trial-markers=yes"]),
            Err(CliError::Usage(_))
        ));
        assert!(matches!(
            parse(&["--backend", "tty", "--tty-check", "--debug-no-trial-markers"]),
            Err(CliError::Usage(m)) if m.contains("--debug-no-trial-markers")
        ));
    }

    fn command(args: &[&str]) -> Result<Command, CliError> {
        Command::parse(
            std::iter::once("kokewm")
                .chain(args.iter().copied())
                .map(OsString::from),
            InstallLayout::default(),
        )
    }

    #[test]
    fn config_dir_is_where_both_backends_read_the_configuration() {
        let cfg = parse(&["--backend", "nested", "--config-dir", "/x/kokewm"]).unwrap();
        assert_eq!(cfg.dirs.config, Some(PathBuf::from("/x/kokewm")));
        assert_eq!(
            parse(&["--backend", "nested"]).unwrap().dirs,
            Dirs::default()
        );
        for tty in [
            &[
                "--backend",
                "tty",
                "--exit-after",
                "5s",
                "--config-dir=/x/dir",
            ][..],
            &[
                "--backend",
                "tty",
                "--exit-after",
                "5s",
                "--tty-check",
                "--config-dir",
                "/x/dir",
            ],
        ] {
            assert_eq!(
                parse(tty).unwrap().dirs.config,
                Some(PathBuf::from("/x/dir")),
                "{tty:?}"
            );
        }
        rejects(&[
            "--backend",
            "nested",
            "--config-dir",
            "/a",
            "--config-dir",
            "/b",
        ]);
    }

    /// m3-plan 4.6: the session's directories, as the command line gives them (`app::dirs`
    /// fills in the rest), on both backends and with `--tty-check`. Each is an absolute
    /// path: the children it is handed to (the policy host, from M3) start elsewhere.
    #[test]
    fn the_directories_of_a_session() {
        let all = [
            "--config-dir",
            "/s/config",
            "--state-dir",
            "/s/state",
            "--cache-dir=/s/cache",
            "--data-dir",
            "/s/share",
            "--lib-dir=/s/lib",
        ];
        let given = Dirs {
            config: Some("/s/config".into()),
            state: Some("/s/state".into()),
            cache: Some("/s/cache".into()),
            runtime: None,
            layout: InstallLayout::new(Some("/s/share".into()), Some("/s/lib".into())),
        };
        assert_eq!(
            parse(&[&["--backend", "nested"][..], &all].concat())
                .unwrap()
                .dirs,
            given
        );
        let check = [&["--backend", "tty", "--tty-check"][..], &all].concat();
        assert_eq!(parse(&check).unwrap().dirs, given);

        for flag in [
            "--config-dir",
            "--state-dir",
            "--cache-dir",
            "--data-dir",
            "--lib-dir",
        ] {
            for refused in ["", "rel/dir", "./dir", "~/dir"] {
                let result = parse(&["--backend", "nested", flag, refused]);
                assert!(is_invalid(&result, flag), "{flag} {refused:?}: {result:?}");
            }
            rejects(&["--backend", "nested", flag, "/a", flag, "/b"]);
        }
    }

    /// The binary's built-in layout (m3-plan 3 の 38) is the session's unless `--data-dir` or
    /// `--lib-dir` overrides it; a session parsed alone has none.
    #[test]
    fn the_data_and_lib_dirs_override_the_built_in_layout() {
        let built_in = InstallLayout::new(
            Some("/usr/share/kokewm".into()),
            Some("/usr/lib/kokewm".into()),
        );
        let layout = |args: &[&str]| {
            let args = [&["kokewm", "--backend", "nested"][..], args].concat();
            match Command::parse(args.iter().copied().map(OsString::from), built_in.clone()) {
                Ok(Command::Run(cfg)) => cfg.dirs.layout,
                other => panic!("{args:?}: {other:?}"),
            }
        };
        assert_eq!(layout(&[]), built_in);
        assert_eq!(
            layout(&["--data-dir", "/s/share"]),
            InstallLayout::new(Some("/s/share".into()), Some("/usr/lib/kokewm".into()))
        );
        assert_eq!(
            layout(&["--lib-dir", "/s/lib"]),
            InstallLayout::new(Some("/usr/share/kokewm".into()), Some("/s/lib".into()))
        );
        assert_eq!(
            parse(&["--backend", "nested"]).unwrap().dirs.layout,
            InstallLayout::default()
        );
    }

    #[test]
    fn check_config_takes_only_the_config_dir() {
        assert!(matches!(
            command(&["--check-config"]),
            Ok(Command::CheckConfig(check)) if check == ConfigCheck::new(None)
        ));
        assert!(matches!(
            command(&["--config-dir", "/x", "--check-config"]),
            Ok(Command::CheckConfig(check)) if check == ConfigCheck::new(Some("/x".into()))
        ));
        for other in [
            &["--check-config", "--backend", "nested"][..],
            &["--check-config", "--census-check"],
            &["--check-config", "--socket", "x"],
            &["--check-config", "--state-dir", "/x"],
            &["--check-config", "--data-dir", "/x"],
        ] {
            let result = command(other);
            assert!(
                is_usage_naming(&result, "--check-config"),
                "{other:?}: {result:?}"
            );
        }
        for refused in ["--config-dir=", "--config-dir=rel/dir"] {
            assert!(
                is_invalid(&command(&["--check-config", refused]), "--config-dir"),
                "{refused}"
            );
        }
        rejects(&["--check-config", "--check-config"]);
    }

    #[test]
    fn a_command_without_check_config_runs_kokewm() {
        let Ok(Command::Run(cfg)) = command(&["--backend", "nested", "--config-dir", "/x"]) else {
            panic!("a session");
        };
        assert_eq!(cfg.dirs.config, Some(PathBuf::from("/x")));
        assert!(matches!(command(&[]), Err(CliError::Usage(_))));
        assert!(
            parse(&["--backend", "nested", "--check-config"]).is_err(),
            "a session's command line does not check"
        );
    }

    #[test]
    fn validation_modes_choose_the_device_validation() {
        use koke_gpu::Validation;
        assert_eq!(ValidationMode::Off.device_validation(), Validation::Off);
        assert_eq!(
            ValidationMode::On.device_validation(),
            Validation::CoreAndSync
        );
        assert_eq!(
            ValidationMode::Fatal.device_validation(),
            Validation::CoreAndSync
        );
    }

    /// m6-plan 3 の 37: `--font-dir DIR` (absolute) is where the decorations' fonts come
    /// from alone; without it, fontconfig's directories.
    #[test]
    fn the_font_dir_is_an_absolute_directory() {
        let cfg = parse(&["--backend", "nested", "--font-dir", "/fonts/test"]).unwrap();
        assert_eq!(cfg.font_dir, Some(PathBuf::from("/fonts/test")));
        assert_eq!(parse(&["--backend", "nested"]).unwrap().font_dir, None);
        for bad in ["", "fonts"] {
            let refused = parse(&["--backend", "nested", "--font-dir", bad]);
            assert!(is_invalid(&refused, "--font-dir"), "{bad}: {refused:?}");
        }
    }

    /// D8: tests point the X display away from the desktop's: the numbers kokeWM may take
    /// and the directory of its socket file and lock file (the abstract names stay where X
    /// clients look).
    #[test]
    fn x_displays_and_the_x_socket_dir() {
        let cfg = parse(&[
            "--backend",
            "nested",
            "--x-displays",
            "90-99",
            "--x-socket-dir",
            "/x/run",
        ])
        .unwrap();
        assert_eq!(
            cfg.x_sockets,
            XSocketPlace {
                dir: "/x/run".into(),
                abstract_base: "/tmp".into(),
                displays: 90..=99,
            }
        );
        assert_eq!(
            parse(&["--backend", "nested"]).unwrap().x_sockets,
            XSocketPlace::default()
        );
        let one = parse(&["--backend", "nested", "--x-displays", "95"]).unwrap();
        assert_eq!(one.x_sockets.displays, 95..=95);
        for bad in ["", "9-", "-9", "99-90", "a-b", "1-2-3", "4294967296"] {
            let refused = parse(&["--backend", "nested", "--x-displays", bad]);
            assert!(is_invalid(&refused, "--x-displays"), "{bad}: {refused:?}");
        }
        let empty = parse(&["--backend", "nested", "--x-socket-dir", ""]);
        assert!(is_invalid(&empty, "--x-socket-dir"), "{empty:?}");
        for session_only in [&["--x-displays", "90-99"][..], &["--x-socket-dir", "/x"]] {
            let refused = tty(&[&["--tty-check"], session_only].concat());
            assert!(
                is_usage_naming(&refused, "--tty-check"),
                "{session_only:?}: {refused:?}"
            );
        }
    }
}
