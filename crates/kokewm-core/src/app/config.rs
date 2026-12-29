// SPDX-License-Identifier: GPL-3.0-or-later
//! The configuration of the running kokeWM (m2-plan 3.38): the state holds the current one
//! with its bindings, applies a new one only whole, and keeps the last good one; the loop
//! reloads it when its file changes (`source`); `kokewm --check-config` reads it without
//! starting anything.

mod source;

#[cfg(test)]
mod tests;

use std::env;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub(crate) use source::{ConfigChanged, ConfigSource};

use super::State;
use super::corrections;
use super::dirs::Dirs;
use super::effects::Effect;
use super::overview::sky::image;
use super::profiles;
use super::supervisor::{RestartMode, StartupEntry};
use crate::config::{
    BindingsConfig, CONFIG_FILE, Config, ConfigBindings, LoadError, ModContext, SchedulerConfig,
    StartupRestart, SwitcherKeys, load,
};

/// The configuration the state runs with, the Config tier of bindings it makes for the
/// backend's Mod, and where it is read from.
#[derive(Debug)]
pub(crate) struct ConfigSlot {
    current: Config,
    bindings: ConfigBindings,
    /// Whom `bindings` gives the switcher's default keys to.
    switcher_keys: SwitcherKeys,
    mods: ModContext,
    dir: Option<PathBuf>,
    /// A reload asked for the directory's `outputs.toml` too, which the backend that drives
    /// heads reads after the iteration (m2-plan O2b).
    outputs_due: bool,
    /// Whether the renders' starts are predicted (m5a-plan T2): `[scheduler] predictive` at
    /// the start and when a reload changes it, and `kokectl debug scheduler predictive`.
    predictive: bool,
    /// The loads so far (the start's and each reload) and why the latest was refused.
    loads: ConfigLoad,
    /// `--font-dir`: the decorations' fonts come from it alone (`[ui]` names their families).
    font_dir: Option<PathBuf>,
}

/// The configuration's loads as `kokectl events`' `config` tells them (m6-plan 4.7).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ConfigLoad {
    /// How many there were: the start's and each reload.
    pub(crate) count: u64,
    /// Why the latest was refused (the configuration before stays), if it was.
    pub(crate) refused: Option<String>,
}

impl Default for ConfigSlot {
    /// The built-in defaults, as on the TTY, until the backend starts the configuration.
    fn default() -> Self {
        let current = Config::default();
        Self {
            bindings: BindingsConfig::default().table(ModContext::Tty),
            switcher_keys: SwitcherKeys::Switcher,
            current,
            mods: ModContext::Tty,
            dir: None,
            outputs_due: false,
            predictive: SchedulerConfig::default().predictive,
            loads: ConfigLoad::default(),
            font_dir: None,
        }
    }
}

/// Why a reload kept the current configuration.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ReloadError {
    #[error("kokeWM runs without a configuration directory")]
    NoDirectory,
    #[error("{} is gone", .0.display())]
    Missing(PathBuf),
    #[error(transparent)]
    Load(#[from] LoadError),
}

impl State {
    /// The current configuration.
    pub(crate) fn config(&self) -> &Config {
        &self.config.current
    }

    /// The configuration's loads so far.
    pub(crate) fn config_load(&self) -> &ConfigLoad {
        &self.config.loads
    }

    /// Whether the outputs' renders start as predicted (m5a-plan T2; ADR-006 decision 9), or
    /// at once.
    pub(crate) fn predictive(&self) -> bool {
        self.config.predictive
    }

    /// `kokectl debug scheduler predictive on|off`: the renders start as predicted (`on`) or
    /// at once until a reload changes `[scheduler] predictive`.
    pub(crate) fn set_predictive(&mut self, on: bool) {
        if self.config.predictive != on {
            tracing::info!(predictive = on, by = "kokectl", "scheduler predictive");
        }
        self.config.predictive = on;
    }

    /// The Config tier of the bindings of the current configuration, for the backend's Mod.
    pub(crate) fn config_bindings(&self) -> &ConfigBindings {
        &self.config.bindings
    }

    /// The `[[startup]]` commands of the current configuration, as the supervisor runs
    /// them: `restart = "on-failure"` restarts after each failure, `"never"` never.
    pub(crate) fn startup_entries(&self) -> Vec<StartupEntry> {
        self.config()
            .startup
            .iter()
            .map(|startup| StartupEntry {
                argv: startup.command.clone(),
                restart: match startup.restart {
                    StartupRestart::Never => RestartMode::Never,
                    StartupRestart::OnFailure => RestartMode::Eager,
                },
            })
            .collect()
    }

    /// The decorations' fonts come from `dir` alone from now on (`--font-dir`, before the
    /// configuration starts), or from the system's (`None`).
    pub(crate) fn set_font_dir(&mut self, dir: Option<PathBuf>) {
        self.config.font_dir = dir;
        self.fonts_configured();
    }

    /// The decorations' and the agent controls' fonts follow `[ui]` and `--font-dir` (a
    /// worker that runs loads them at a new epoch: `TextService::set_fonts`).
    fn fonts_configured(&mut self) {
        let fonts = super::ui::text_cache::worker::session_fonts(
            self.config().ui.families(),
            self.config.font_dir.as_deref(),
        );
        self.ui_paint.set_fonts(fonts);
        let consent = super::agent_ui::typography::consent_fonts(
            self.config().ui.families(),
            self.config.font_dir.as_deref(),
        );
        self.agent_ui.typography.set_fonts(consent);
    }

    /// Starts with the configuration in `dir`, whose Mod is read as `mods` says: the
    /// built-in defaults without a `config.toml` (or without `dir`), and with a warning when
    /// it cannot be used.
    pub(crate) fn start_config(&mut self, dir: Option<PathBuf>, mods: ModContext) {
        self.config.mods = mods;
        self.config.dir = dir;
        self.config.loads.refused = None;
        let config = match self.config.dir.as_deref() {
            None => {
                tracing::info!("no configuration directory; using the built-in defaults");
                Config::default()
            }
            Some(dir) => match load(dir) {
                Ok(Some(config)) => {
                    tracing::info!(dir = %dir.display(), "configuration loaded");
                    config
                }
                Ok(None) => {
                    tracing::info!(
                        dir = %dir.display(),
                        "no {CONFIG_FILE}; using the built-in defaults"
                    );
                    Config::default()
                }
                Err(error) => {
                    tracing::warn!(%error, "the configuration is not used; using the built-in defaults");
                    self.config.loads.refused = Some(error.to_string());
                    Config::default()
                }
            },
        };
        self.config.loads.count += 1;
        self.apply_config(config);
    }

    /// Reads the configuration directory again and applies what it holds; keeps the
    /// current configuration, with a warning, when it cannot be used or is gone. The
    /// watcher, the `ReloadConfig` binding and kokectl reload through this. With a
    /// directory, it also asks for its `outputs.toml` to be read again
    /// ([`Self::take_outputs_reload`]).
    pub(crate) fn reload_config(&mut self) -> Result<(), ReloadError> {
        self.config.outputs_due = self.config.dir.is_some();
        let loaded = match &self.config.dir {
            None => Err(ReloadError::NoDirectory),
            Some(dir) => match load(dir) {
                Ok(Some(config)) => Ok(config),
                Ok(None) => Err(ReloadError::Missing(dir.join(CONFIG_FILE))),
                Err(e) => Err(e.into()),
            },
        };
        self.config.loads.count += 1;
        self.config.loads.refused = loaded.as_ref().err().map(ToString::to_string);
        match loaded {
            Ok(config) => {
                tracing::info!("configuration reloaded");
                // The effects the GPU time budget sent back come back (not the quarantined
                // ones; ADR-027 decisions 12, 13), before the bindings are declared: the
                // switcher's keys are its own again.
                self.effects.config_reloaded();
                self.reset_cpu_watch();
                self.apply_config(config);
                Ok(())
            }
            Err(error) => {
                tracing::warn!(%error, "the configuration is not reloaded; the current one stays");
                Err(error)
            }
        }
    }

    /// Whether a reload asked for `outputs.toml` to be read again since the last call: the
    /// TTY backend then reloads its outputs' profiles, whatever became of `config.toml`
    /// (m2-plan O2b).
    pub(crate) fn take_outputs_reload(&mut self) -> bool {
        std::mem::take(&mut self.config.outputs_due)
    }

    /// Makes `config` the current configuration, as a reload that read it does.
    #[cfg(test)]
    pub(crate) fn use_config(&mut self, config: Config) {
        self.apply_config(config);
    }

    /// Turns `[capture] virtual_monitor` on or off, as a reload does.
    #[cfg(test)]
    pub(crate) fn allow_virtual_monitors(&mut self, allow: bool) {
        let mut config = self.config().clone();
        config.capture.virtual_monitor = allow;
        self.use_config(config);
    }

    /// Makes `config` the current configuration, with its bindings for the backend's Mod (and
    /// the switcher's default keys for it while it may run).
    fn apply_config(&mut self, config: Config) {
        self.config.switcher_keys = self.switcher_keys();
        self.config.bindings = config
            .bindings
            .table_with(self.config.mods, self.config.switcher_keys);
        let previous = std::mem::replace(&mut self.config.current, config);
        self.config_applied(&previous);
    }

    /// Whom the switcher's default keys are for now: the switcher while the gate of the heavy
    /// effects may let it run, else the policy's cycle (ADR-027 decision 12's table). A
    /// declared mode that the `switcher` action opens takes the switcher's place: its draw
    /// paths' gates and the CPU watch decide (`app::overview::open::chain`; J-5398), whatever
    /// the source of the effects (a policy without effects declares its own switcher too). With
    /// none, today's switcher has them only while kokeWM's built-ins stand in; on the product
    /// path no mode would open, and the policy's cycle has them, on the emergency path too
    /// (m7-plan 4.8).
    fn switcher_keys(&self) -> SwitcherKeys {
        let may_run = self.declared_switcher_may_run().unwrap_or_else(|| {
            self.built_in_modes_stand_in() && self.effects().may_run(Effect::Switcher)
        });
        if may_run {
            SwitcherKeys::Switcher
        } else {
            SwitcherKeys::Policy
        }
    }

    /// Whom the switcher's default keys are for now (the tests').
    #[cfg(test)]
    pub(crate) fn switcher_keys_now(&self) -> SwitcherKeys {
        self.config.switcher_keys
    }

    /// The gate of the heavy effects changed (its markers started, a budget sent an effect
    /// back, a trial failed or a marker could not be written, a reset), or the source of the
    /// effects did (`State::follow_declared_effects`): if that changes whom
    /// the switcher's default keys are for, the configuration's bindings are declared again,
    /// and the policy's on them (a declaration of Alt+Tab that the switcher's key refused is
    /// taken now, and the policy is told).
    pub(in crate::app) fn follow_switcher_keys(&mut self) {
        let keys = self.switcher_keys();
        if keys == self.config.switcher_keys {
            return;
        }
        tracing::info!(?keys, "the switcher's default keys change hands");
        self.config.switcher_keys = keys;
        self.config.bindings = self
            .config
            .current
            .bindings
            .table_with(self.config.mods, keys);
        self.set_binding_base(self.config_bindings().table.clone());
    }

    /// The configuration changed from `previous` (at the start, from the defaults): the
    /// one place where what follows the configuration takes it up. The key router gets the
    /// configuration's bindings with the policy's declared again on top; when `cursor`
    /// differs from `previous`'s, the cursor's theme and size follow it; when `[decoration]`
    /// differs, every window is negotiated again (`decoration_configured`); when
    /// `[effects.client_blur]` differs, the clients are told whether their blurs are drawn
    /// and the outputs draw again (`client_blur_configured`); the first
    /// configuration chooses the primary selection (`selection_configured`); when `[ui]`
    /// differs, the decorations' fonts follow it; `[power]` sets
    /// the DPMS timeout (`configure_dpms`, which counts it down again only when it changed)
    /// and `[lock]` the idle lock (`locker_configured`);
    /// and, when `input.keyboard` differs, the seat's keyboard gets its keymap and repeat
    /// (not otherwise: the repeat reaches every client, and the xkb state starts again). When
    /// `capture.policy_cursor` differs, the pictures recorded for `image` are forgotten and the
    /// outputs draw again, so that a running cast takes it at its next frame (judgment-log 140).
    /// When `capture.window_decoration` differs, it is told (INFO) and counted as a change of
    /// what the captures show: the running window shares follow it as a change of their size,
    /// at the next loop (judgment-log 144.3).
    fn config_applied(&mut self, previous: &Config) {
        for refused in &self.config.bindings.refused {
            tracing::warn!(
                keys = %refused.keys,
                reason = %refused.reason,
                "a configured binding is not declared"
            );
        }
        self.set_binding_base(self.config_bindings().table.clone());
        if self.config().cursor != previous.cursor {
            self.cursor_config_changed();
        }
        self.decoration_configured(&previous.decoration);
        self.declared_config_applied();
        self.client_blur_configured(&previous.effects.client_blur);
        if self.config().ui != previous.ui {
            self.fonts_configured();
        }
        self.ui_paint
            .icons
            .reload_theme(self.config.current.icons.theme.clone());
        self.animations_configured();
        self.selection_configured();
        self.session_restore_configured();
        let power = self.config().power.clone();
        self.configure_dpms(&power);
        self.locker_configured(&previous.lock);
        let predictive = self.config().scheduler.predictive;
        if predictive != previous.scheduler.predictive {
            tracing::info!(predictive, by = "configuration", "scheduler predictive");
            self.config.predictive = predictive;
        }
        let policy_cursor = self.config().capture.policy_cursor;
        if policy_cursor != previous.capture.policy_cursor {
            tracing::info!(
                ?policy_cursor,
                by = "configuration",
                "the policy cursor in captures"
            );
            self.policy_cursor_capture_changed();
            self.redraw_scene();
        }
        let window_decoration = self.config().capture.window_decoration;
        if window_decoration != previous.capture.window_decoration {
            tracing::info!(
                ?window_decoration,
                by = "configuration",
                "the window decoration in shares"
            );
            // What the window captures show changed: a frame waiting at the old size is
            // refused, and the next one drawn without waiting for the window to change.
            self.capture_changed();
        }
        let switchable_share = self.config().capture.switchable_share;
        if switchable_share != previous.capture.switchable_share {
            tracing::info!(
                switchable_share,
                by = "configuration",
                "the switchable share in the portal's dialog"
            );
            self.portal_windows_changed();
        }
        let virtual_monitor = self.config().capture.virtual_monitor;
        if virtual_monitor != previous.capture.virtual_monitor {
            tracing::info!(
                virtual_monitor,
                by = "configuration",
                "the virtual monitors of shares"
            );
        }
        if self.config().capture.hide != previous.capture.hide {
            let rules = self.config().capture.hide.len();
            tracing::info!(rules, by = "configuration", "what the captures hide");
            self.capture_rules_changed();
        }
        if self.config().input.keyboard != previous.input.keyboard {
            let keyboard = self.config().input.keyboard.clone();
            // `parse` compiled this keymap; should it fail now, the WARN is set_xkb's and
            // the keymap stays.
            let _ = self.set_xkb(&keyboard);
        }
        self.placed_devices_configured();
    }
}

/// `kokewm --check-config`: reads the configuration that kokeWM would start with.
#[derive(Debug, PartialEq, Eq)]
pub struct ConfigCheck {
    /// `--config-dir`.
    dir: Option<PathBuf>,
}

impl ConfigCheck {
    pub(crate) fn new(dir: Option<PathBuf>) -> Self {
        Self { dir }
    }

    /// Reads `config.toml` of the directory given, or of the default one (`Dirs::resolve`),
    /// and reports what it found: to `out` if kokeWM can use it (or there is none: the
    /// defaults apply), else to `err` with one line per problem. The directory's
    /// `outputs.toml`, if there is one, is read too. Returns the exit code: 0 if both are
    /// usable, 1 if not. A file that `outputs.toml` corrects an output's colors with and that
    /// cannot be used is reported to `err` and is no failure: kokeWM starts, and shows the
    /// output uncorrected.
    pub fn run(&self, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
        let given = Dirs {
            config: self.dir.clone(),
            ..Dirs::default()
        };
        let Some(dir) = given.resolve(|name| env::var_os(name)).config else {
            let _ = writeln!(
                out,
                "kokewm: no configuration directory (neither XDG_CONFIG_HOME nor HOME is \
                 set): the built-in defaults apply"
            );
            return 0;
        };
        check_config_file(&dir, out, err).max(check_outputs_file(&dir, out, err))
    }
}

/// `config.toml` of `dir` for [`ConfigCheck::run`]: its exit code.
fn check_config_file(dir: &Path, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let path = dir.join(CONFIG_FILE);
    match load(dir) {
        Ok(Some(config)) => {
            let _ = writeln!(out, "kokewm: {}: ok", path.display());
            check_skydome(&path, &config, err);
            0
        }
        Ok(None) => {
            let _ = writeln!(
                out,
                "kokewm: there is no {}: the built-in defaults apply",
                path.display()
            );
            0
        }
        Err(LoadError::Invalid { path, error }) => {
            for line in error.lines() {
                let _ = writeln!(err, "kokewm: {}: {line}", path.display());
            }
            1
        }
        Err(e @ LoadError::Read { .. }) => {
            let _ = writeln!(err, "kokewm: {e}");
            1
        }
    }
}

/// Tells `err` why the image behind the cube that `config`, of the file `path`, names will not
/// show; kokeWM runs with the configuration all the same.
fn check_skydome(path: &Path, config: &Config, err: &mut dyn Write) {
    if let Some(skydome) = &config.effects.skydome
        && let Err(error) = image::read(skydome)
    {
        let _ = writeln!(
            err,
            "kokewm: {}: effects.cube.skydome_texture: {}: {error}: the cube keeps its plain \
             background",
            path.display(),
            skydome.texture.display()
        );
    }
}

/// How long [`ConfigCheck::run`] waits for the files that correct the outputs' colors: a login
/// waits for it, and one of them may be on a network mount that does not answer.
const COLOR_FILES_PATIENCE: Duration = Duration::from_secs(5);

/// `outputs.toml` of `dir`, if there is one, for [`ConfigCheck::run`]: its exit code.
fn check_outputs_file(dir: &Path, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    match profiles::file::load(dir) {
        Ok(Some(profiles)) => {
            let path = dir.join(profiles::file::FILE_NAME);
            let _ = writeln!(out, "kokewm: {}: ok", path.display());
            let files = profiles.outputs.iter().map(|profile| &profile.correction);
            let problems = corrections::check(dir, files, COLOR_FILES_PATIENCE);
            for (problem, number) in problems.into_iter().zip(1..) {
                if let Some(e) = problem {
                    let _ = writeln!(
                        err,
                        "kokewm: outputs.toml, [[output]] {number}: its colors will not be \
                         corrected: {e}"
                    );
                }
            }
            0
        }
        Ok(None) => 0,
        Err(e) => {
            let _ = writeln!(err, "kokewm: {e}");
            1
        }
    }
}
