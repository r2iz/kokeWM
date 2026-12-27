// SPDX-License-Identifier: GPL-3.0-or-later
//! What a key binding asks of the loop, carried out after the dispatch (m2-plan 3.20):
//! switching the VT and ending the session go through `BackendControl`, starting a program
//! and restarting the input method through the session's [`Launcher`]; the rest is logged
//! until the item that does it.

use super::control::{BackendControl, ControlError};
use super::supervisor::ServiceId;
use crate::input::binding::{Action, EmergencyAction};

/// Starts the programs that bindings ask for (`Action::Spawn`) and restarts the services
/// they name: the loop data, which holds the session's services.
pub(crate) trait Launcher {
    /// Starts `argv` (the program searched in `PATH`, and its arguments) once, as a client
    /// of the session. A program that cannot be started is only logged.
    fn start_program(&mut self, argv: &[String]);

    /// Starts `argv`, the bell's command, as a program, unless the last one still runs.
    fn start_bell_command(&mut self, argv: &[String]);

    /// Restarts the supervised service `svc` (`app::services`). A restart that cannot be
    /// done (no such service, or its start check refuses) is only logged.
    fn restart_service(&mut self, svc: ServiceId);
}

/// Carries out `action` with `backend`.
pub(crate) fn carry_out(action: Action, backend: &mut (impl BackendControl + Launcher)) {
    match action {
        Action::Emergency(EmergencyAction::SwitchVt(vt)) => match backend.switch_vt(vt) {
            Ok(()) => tracing::info!(vt, "switching the VT"),
            Err(ControlError::Unsupported) => tracing::debug!(vt, "this backend has no VTs"),
            Err(e) => tracing::warn!(vt, %e, "cannot switch the VT"),
        },
        Action::Emergency(EmergencyAction::ToggleShortcutsInhibit) => {
            tracing::warn!("the state toggles the shortcuts inhibitor, not the loop");
        }
        Action::Emergency(EmergencyAction::TogglePolicyFallback) => {
            tracing::warn!("the state hands the policy over, not the loop");
        }
        Action::Emergency(EmergencyAction::BypassIme) => {
            tracing::warn!("the state bypasses the input method, not the loop");
        }
        Action::Emergency(EmergencyAction::RestartIme) => {
            tracing::info!("restarting the input method on a binding");
            backend.restart_service(ServiceId::InputMethod);
        }
        Action::Exit => {
            tracing::info!("exiting on a binding");
            backend.request_exit();
        }
        Action::Lock => {
            tracing::info!("a lock client locks the screen: bind it to spawn one (swaylock)");
        }
        Action::ReloadConfig => {
            tracing::warn!("the state reloads the configuration, not the loop");
        }
        Action::Spawn(argv) => backend.start_program(&argv),
        Action::BellCommand(argv) => backend.start_bell_command(&argv),
        Action::FastSwitcher { .. } | Action::Switcher { .. } | Action::Expo => {
            tracing::warn!("the state's overview modes switch windows, not the loop");
        }
        Action::Straighten { .. } => {
            tracing::warn!("the state straightens windows, not the loop");
        }
        Action::ClearAnnotations => {
            tracing::warn!("the state clears annotate's lines, not the loop");
        }
        Action::ToggleFisheye => {
            tracing::warn!("the state puts the fisheye on, not the loop");
        }
        Action::Share(_) => {
            tracing::warn!("the state switches the shares, not the loop");
        }
        Action::Cross(_) => {
            tracing::warn!("the state moves the windows and the pointer, not the loop");
        }
        Action::Policy(id) => {
            tracing::warn!(
                ?id,
                "the state carries out the policy's bindings, not the loop"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Launcher, carry_out};
    use crate::app::control::{BackendControl, ConfigureMode, ControlError};
    use crate::app::supervisor::ServiceId;
    use crate::input::binding::{Action, EmergencyAction, PolicyBindingId};
    use crate::output::configure::{DesiredColor, HeadId, KmsStep, Power};

    /// Records what it was asked; refuses VT `refused`.
    #[derive(Default)]
    struct Recorder {
        vts: Vec<u32>,
        exits: usize,
        refused: Option<u32>,
        programs: Vec<Vec<String>>,
        restarts: Vec<ServiceId>,
    }

    impl Launcher for Recorder {
        fn start_program(&mut self, argv: &[String]) {
            self.programs.push(argv.to_vec());
        }

        fn start_bell_command(&mut self, _argv: &[String]) {
            panic!("no binding rings the bell")
        }

        fn restart_service(&mut self, svc: ServiceId) {
            self.restarts.push(svc);
        }
    }

    impl BackendControl for Recorder {
        fn switch_vt(&mut self, vt: u32) -> Result<(), ControlError> {
            self.vts.push(vt);
            if self.refused == Some(vt) {
                return Err(ControlError::Refused("busy".into()));
            }
            Ok(())
        }

        fn configure_outputs(
            &mut self,
            _mode: ConfigureMode,
            _kms: &[KmsStep],
        ) -> Result<(), ControlError> {
            panic!("no binding configures the outputs")
        }

        fn set_power(&mut self, _head: HeadId, _power: Power) -> Result<(), ControlError> {
            panic!("no binding powers an output")
        }

        fn set_color(&mut self, _head: HeadId, _color: DesiredColor) -> Result<(), ControlError> {
            panic!("no binding sets a color")
        }

        fn request_exit(&mut self) {
            self.exits += 1;
        }
    }

    #[test]
    fn the_vt_switch_and_the_exit_reach_the_backend() {
        let mut backend = Recorder {
            refused: Some(3),
            ..Recorder::default()
        };
        for action in [
            Action::Emergency(EmergencyAction::SwitchVt(2)),
            Action::Emergency(EmergencyAction::SwitchVt(3)),
            Action::Exit,
        ] {
            carry_out(action, &mut backend);
        }
        assert_eq!(backend.vts, [2, 3], "a refusal is only logged");
        assert_eq!(backend.exits, 1);
        assert!(backend.programs.is_empty());
    }

    #[test]
    fn a_spawn_starts_its_program_once() {
        let mut backend = Recorder::default();
        let argv: Vec<String> = ["foot", "-e", "sh"].map(String::from).into();

        carry_out(Action::Spawn(argv.clone()), &mut backend);

        assert_eq!(backend.programs, [argv]);
        assert!(backend.vts.is_empty());
        assert_eq!(backend.exits, 0);
    }

    /// I5: appendix A's Mod+Ctrl+Shift+R restarts the input method's service.
    #[test]
    fn the_input_methods_binding_restarts_its_service() {
        let mut backend = Recorder::default();

        carry_out(Action::Emergency(EmergencyAction::RestartIme), &mut backend);

        assert_eq!(backend.restarts, [ServiceId::InputMethod]);
        assert!(backend.programs.is_empty());
    }

    #[test]
    fn the_actions_of_later_items_ask_nothing_of_the_backend() {
        let mut backend = Recorder::default();
        for action in [
            Action::Emergency(EmergencyAction::ToggleShortcutsInhibit),
            Action::Emergency(EmergencyAction::TogglePolicyFallback),
            Action::Emergency(EmergencyAction::BypassIme),
            Action::Lock,
            Action::ReloadConfig,
            Action::Policy(PolicyBindingId(0)),
        ] {
            carry_out(action, &mut backend);
        }
        assert!(backend.vts.is_empty());
        assert_eq!(backend.exits, 0);
        assert!(backend.programs.is_empty());
        assert!(backend.restarts.is_empty());
    }
}
