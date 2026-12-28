// SPDX-License-Identifier: GPL-3.0-or-later
//! The TTY mode's input (m2-plan 3.1, 3.2, 3.20; stage 2, B5): libinput's events, translated
//! by `backend::tty::input`, go through `app::input` as the nested host's do. What they ask
//! of the backend (a VT switch, the exit, a program) is carried out right after
//! (`app::actions`), and the input timer wakes the loop for a held binding's repeat.
//! Absolute positions span the layout of every output (M2 B4).
//!
//! Each device is set as the configuration says when it is added, and again when that changes
//! (`devices`).
//!
//! The session's pause releases the keys and the pointer's buttons still held, through
//! Smithay's keyboard and pointer: the clients see the releases while the session is paused,
//! and libinput's own releases are left out. libinput lets the devices go until the
//! activation, which releases what came in between before libinput takes the devices back, so
//! that no key or button is held after it. libinput that cannot take them back ends the
//! session.
//!
//! The keyboards' lock LEDs show the seat keyboard's state (`backend::tty::input::leds`):
//! each keyboard as libinput adds it (at the start, plugged in, after the activation), and
//! every keyboard after the iteration that changed it.

use calloop::LoopHandle;
use koke_geom::{GlobalLogical, Rect};
use smithay::backend::input::InputEvent as BackendEvent;
use smithay::backend::libinput::LibinputInputBackend;

use super::TtyApp;
use super::devices::Devices;
use crate::app::actions;
use crate::app::deadline::DeadlineTimer;
use crate::app::entry::LaunchErrorKind;
use crate::app::input;
use crate::app::input::report::DeviceReports;
use crate::app::stop::Stop;
use crate::backend::tty::color::ConnectorColors;
use crate::backend::tty::input::LibinputSeat;
use crate::backend::tty::input::translate::AbsoluteSpace;
use crate::backend::tty::kms::KmsSession;
use crate::backend::tty::seat::VtSwitch;
use crate::config::InputConfig;
use crate::input::switch::Switch;
use crate::input::{InputEvent, OutputId};
use crate::output::drm::ScanoutChain;

/// The TTY mode's input devices and the input's timer.
pub(super) struct TtyInput<A> {
    /// libinput on the seat; none until `run` attaches it (the tests hand over kokeWM's
    /// events themselves).
    seat: Option<LibinputSeat>,
    /// Wakes the loop for the input's next deadline (a held binding's repeat).
    timer: DeadlineTimer<A>,
    /// The seat's devices, as they are set.
    pub(super) devices: Devices,
}

impl<C: ScanoutChain + 'static, K: KmsSession + ConnectorColors + 'static, V: VtSwitch + 'static>
    TtyInput<TtyApp<C, K, V>>
{
    /// The input without devices, its timer on the app's loop `handle`; the devices are to
    /// be set as `config` says.
    pub(super) fn new(handle: &LoopHandle<'static, TtyApp<C, K, V>>, config: InputConfig) -> Self {
        Self {
            seat: None,
            timer: DeadlineTimer::new(handle.clone(), TtyApp::on_input_timer),
            devices: Devices::new(config),
        }
    }
}

impl<A> TtyInput<A> {
    pub(super) fn is_lid_closed(&self) -> bool {
        self.devices.is_on(Switch::Lid)
    }

    /// Whether there is a lid, and it is open.
    pub(super) fn is_lid_open(&self) -> bool {
        self.devices.has_a_lid() && !self.is_lid_closed()
    }
}

impl<C: ScanoutChain + 'static, K: KmsSession + ConnectorColors + 'static, V: VtSwitch + 'static>
    TtyApp<C, K, V>
{
    /// Takes the seat's input devices from libinput's `seat` from now on.
    pub(super) fn attach_libinput(&mut self, seat: LibinputSeat) {
        self.input.seat = Some(seat);
        self.take_device_changes();
    }

    /// Hands on the devices that came and went without an input to tell of them.
    fn take_device_changes(&mut self) {
        let Some(seat) = &mut self.input.seat else {
            return;
        };
        for event in seat.take_device_changes() {
            self.on_libinput(event);
        }
    }

    /// One of libinput's events: a device added is set first, then the event goes on.
    pub(super) fn on_libinput(&mut self, event: BackendEvent<LibinputInputBackend>) {
        let absolute = self.absolute_space();
        let Some(seat) = &mut self.input.seat else {
            return;
        };
        let Some(event) = seat.translate(event, absolute) else {
            return;
        };
        let config = &self.runtime.state().config().input;
        match &event {
            InputEvent::DeviceAdded(info) => self.input.devices.added(info, config, seat),
            InputEvent::DeviceRemoved(id) => self.input.devices.removed(*id),
            InputEvent::Switch(turned) => self.input.devices.turned(*turned),
            _ => {}
        }
        self.on_input(event);
    }

    /// Hands `event` to the input path, then carries out what it asked of the backend.
    pub(super) fn on_input(&mut self, event: InputEvent) {
        input::handle(self.runtime.state_mut(), event);
        self.after_input();
    }

    /// The input timer fired: a held binding may repeat.
    fn on_input_timer(&mut self) {
        self.input.timer.fired();
        let now = self.runtime.now();
        input::repeat(self.runtime.state_mut(), now);
        self.after_input();
    }

    /// Carries out what the input asked of the backend, and arms the input timer.
    pub(super) fn after_input(&mut self) {
        for action in self.runtime.state_mut().take_actions() {
            actions::carry_out(action, self);
        }
        self.arm_input_timer();
    }

    /// Sets the input timer for what the input next waits for.
    pub(super) fn arm_input_timer(&mut self) {
        let deadline = self.runtime.state().input_deadline();
        self.arm(|app| &mut app.input.timer, deadline);
    }

    /// The session paused: the keys and buttons still held go up, and libinput lets the
    /// devices go.
    pub(super) fn input_paused(&mut self) {
        self.on_input(InputEvent::KeyboardReset { held: Vec::new() });
        self.on_input(InputEvent::PointerReset);
        if let Some(seat) = &mut self.input.seat {
            seat.suspend();
        }
        self.take_device_changes();
    }

    /// The session is active again: what was pressed since the pause goes up, and libinput
    /// takes the devices back (or the session ends).
    pub(super) fn input_activated(&mut self) {
        self.on_input(InputEvent::KeyboardReset { held: Vec::new() });
        self.on_input(InputEvent::PointerReset);
        let Some(seat) = &mut self.input.seat else {
            return;
        };
        if let Err(e) = seat.resume() {
            tracing::error!(%e, "libinput cannot take the input devices back");
            self.stop.stop(Stop::Fatal(LaunchErrorKind::Tty(e).into()));
        }
        self.take_device_changes();
    }

    /// Sets the devices again whose settings the configuration changed, once no tool and no
    /// finger touches any.
    pub(super) fn follow_device_config(&mut self) {
        let TtyInput { seat, devices, .. } = &mut self.input;
        let state = self.runtime.state_mut();
        state.follow_placed_devices();
        let is_touched = |id| state.is_touched(id);
        devices.follow(&state.config().input, is_touched, seat.as_mut());
    }

    /// The first `most` of the seat's devices and their settings.
    pub(super) fn device_reports(&self, most: usize) -> DeviceReports {
        self.input.devices.reports(most)
    }

    /// The keyboards show the lock LEDs of the seat keyboard's state, if they changed.
    pub(super) fn follow_keyboard_leds(&mut self) {
        let leds = self.runtime.state().keyboard_leds();
        if let Some(seat) = &mut self.input.seat {
            seat.show_leds(leds);
        }
    }

    /// Where absolute positions go: the layout of the heads' outputs.
    fn absolute_space(&self) -> Option<AbsoluteSpace> {
        let state = self.runtime.state();
        layout_space(
            self.heads
                .iter()
                .filter_map(|(_, h)| Some((h.id, state.output_frame(h.id)?.logical_rect()))),
        )
    }
}

/// The space that spans the layout of `outputs` (each output's id and logical rectangle),
/// relative to the first of them; none without outputs.
fn layout_space(
    mut outputs: impl Iterator<Item = (OutputId, Rect<i32, GlobalLogical>)>,
) -> Option<AbsoluteSpace> {
    let (anchor, first) = outputs.next()?;
    let layout = outputs.fold(first, |layout, (_, rect)| {
        Rect::from_edges(
            layout.left().min(rect.left()),
            layout.top().min(rect.top()),
            layout.right().max(rect.right()),
            layout.bottom().max(rect.bottom()),
        )
        .unwrap_or(layout)
    });
    let area = Rect::from_edges(
        layout.left() - first.left(),
        layout.top() - first.top(),
        layout.right() - first.left(),
        layout.bottom() - first.top(),
    )
    .ok()?;
    Some(AbsoluteSpace {
        output: anchor,
        area,
    })
}

#[cfg(test)]
mod tests {
    use koke_geom::{GlobalLogical, OutputLogical, Rect};

    use super::layout_space;
    use crate::backend::tty::input::translate::AbsoluteSpace;
    use crate::input::OutputId;

    fn rect<S>(left: i32, top: i32, right: i32, bottom: i32) -> Rect<i32, S> {
        Rect::from_edges(left, top, right, bottom).expect("a rectangle")
    }

    /// This machine's layout: HDMI-A-2 at (0, 360), DP-2 at 1.5 to its right and above it.
    #[test]
    fn absolute_positions_span_the_layout_of_every_output() {
        let outputs: [(OutputId, Rect<i32, GlobalLogical>); 2] = [
            (OutputId(4), rect(0, 360, 1920, 1440)),
            (OutputId(5), rect(1920, 0, 4480, 1440)),
        ];

        let space = layout_space(outputs.into_iter());

        let area: Rect<i32, OutputLogical> = rect(0, -360, 4480, 1080);
        assert_eq!(
            space,
            Some(AbsoluteSpace {
                output: OutputId(4),
                area,
            })
        );
        assert_eq!(layout_space(std::iter::empty()), None);
    }
}
