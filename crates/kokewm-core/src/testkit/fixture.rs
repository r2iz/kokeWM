// SPDX-License-Identifier: GPL-3.0-or-later
//! A headless compositor with in-process test clients, pumped deterministically on one thread.
//!
//! ```
//! use kokewm_core::assert_census_eq;
//! use kokewm_core::testkit::fixture::Fixture;
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let mut fixture = Fixture::new()?;
//! let base = fixture.census();
//! let mut client = fixture.connect()?;
//! fixture.map_toplevel(&mut client)?;
//! drop(client);
//! fixture.settle(&mut [])?;
//! assert_census_eq!(base, fixture.census());
//! # Ok(())
//! # }
//! ```

#[cfg(feature = "gpu-tests")]
use std::cell::RefCell;
use std::io;
use std::os::unix::net::UnixStream;
#[cfg(feature = "gpu-tests")]
use std::rc::Rc;
use std::time::Duration;

use calloop::EventLoop;
use koke_geom::{OutputFrame, Point, Scale120, Size, Transform};
use koke_resource::census::{Census, CensusSnapshot};
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::{Format, Fourcc, Modifier};
use smithay::output::{Output, PhysicalProperties, Subpixel};
use smithay::reexports::wayland_server::Display;
use smithay::reexports::wayland_server::backend::{GlobalId, InitError};

use super::client::{ClientError, ClientToplevel, SeatChoice, ShmContents, TestClient};
#[cfg(test)]
use super::input_codes::BTN_LEFT;
#[cfg(test)]
use crate::app::actions::Launcher;
#[cfg(test)]
use crate::app::census_keys::{CLIENTS, FENCE_WAITS};
use crate::app::dmabuf::rejection::{Rejection, RejectionKind};
#[cfg(test)]
use crate::app::supervisor::ServiceId;
#[cfg(test)]
use crate::app::virtual_outputs::{VirtualId, Wanted};
use crate::app::{
    AppData, DmabufImporter, ImportFailed, InsertClientError, State, clean_up_ended,
    process_deferred, security_context,
};
#[cfg(test)]
use crate::app::{BackendControl, ConfigureMode, ControlError, actions, input};
#[cfg(test)]
use crate::config::Config;
use crate::input::OutputId;
#[cfg(test)]
use crate::input::touch::{FingerAction, FingerChange, TouchFrame};
#[cfg(test)]
use crate::input::{DeviceId, DeviceInfo, InputEvent, KeySource};
use crate::output::configure::HeadId;
#[cfg(test)]
use crate::output::configure::{DesiredColor, KmsStep, Power};
use crate::output::render_state::show_frame;
use koke_gpu::ImportFault;

/// The most pump rounds any wait may take before it gives up.
const MAX_ROUNDS: usize = 64;
/// How many times a wait for what happens outside the compositor and its clients (a process's
/// exec, the GPU's fence) looks again, a millisecond apart (some seconds).
#[cfg(test)]
const TIMED_ATTEMPTS: usize = 5_000;
/// The render node the fixture's dmabuf global names as its main device (226:128).
const DMABUF_MAIN_DEVICE: (u32, u32) = (226, 128);
/// The formats the fixture's dmabuf global advertises.
const DMABUF_FORMATS: [Fourcc; 2] = [Fourcc::Xrgb8888, Fourcc::Argb8888];
/// The output of [`Fixture::new`].
const ONE_OUTPUT: OutputSpec = OutputSpec {
    mode: (1280, 800),
    scale: 120,
};
/// The outputs of [`Fixture::two_outputs`]: 1920x1200 at 1.5 (1280x800 logical), and
/// 1280x800 at 1 right of it.
const TWO_OUTPUTS: [OutputSpec; 2] = [
    OutputSpec {
        mode: (1920, 1200),
        scale: 180,
    },
    ONE_OUTPUT,
];

/// One output of a [`Fixture`]: its mode (width and height in pixels) and its scale. A
/// fixture puts its outputs side by side, left to right in the order given, their tops at
/// y = 0, untransformed. Their wl_output names are `fixture-1`, `fixture-2` and so on.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct OutputSpec {
    /// The mode's width and height in pixels.
    pub mode: (i32, i32),
    /// The output's scale as its wire value, scale × 120 (180 is 1.5).
    pub scale: u32,
}

/// A failure of the fixture.
#[derive(Debug, thiserror::Error)]
pub enum FixtureError {
    /// The Wayland display could not be created.
    #[error("cannot create the Wayland display")]
    Display(#[from] InitError),
    /// Creating the socket pair or serving clients failed.
    #[error("compositor socket I/O failed")]
    Io(#[from] io::Error),
    /// The compositor refused the client connection.
    #[error(transparent)]
    InsertClient(#[from] InsertClientError),
    /// A test client failed, e.g. because the compositor sent it a protocol error.
    #[error("test client failed")]
    Client(#[from] ClientError),
    /// The event loop failed.
    #[error("the event loop failed")]
    EventLoop(#[from] calloop::Error),
    /// The awaited condition did not hold within the round limit.
    #[error("did not converge within {rounds} pump rounds")]
    DidNotConverge {
        /// The number of rounds pumped.
        rounds: usize,
    },
}

/// A headless compositor: a display and its [`State`], its outputs (one unless made with
/// [`with_outputs`](Self::with_outputs); windows are placed on the first) and a dmabuf
/// global, without any backend. Deferred requests go through the runtime's
/// `process_deferred`, with an importer that accepts every dmabuf unless told otherwise, or
/// with a real renderer (`testkit::gpu_fixture`).
pub struct Fixture {
    event_loop: EventLoop<'static, LoopData>,
    display: Display<State>,
    data: LoopData,
    importer: FixtureImporter,
    /// In the order they were added (left to right).
    #[cfg_attr(
        not(any(test, feature = "gpu-tests")),
        expect(dead_code, reason = "read by the in-crate tests")
    )]
    outputs: Vec<FixtureOutput>,
    /// The virtual outputs [`Self::follow_virtual_outputs`] made.
    #[cfg(test)]
    virtual_outputs: Vec<(VirtualId, FixtureOutput)>,
    /// What the injected input asked of the backend.
    #[cfg(test)]
    backend: FixtureBackend,
    /// The time of the latest injected input event, in microseconds.
    #[cfg(test)]
    input_time_us: u64,
}

/// One output of the fixture, as a backend holds it.
struct FixtureOutput {
    #[cfg_attr(
        not(any(test, feature = "gpu-tests")),
        expect(dead_code, reason = "read by the in-crate tests")
    )]
    output: Output,
    #[cfg_attr(
        not(any(test, feature = "gpu-tests")),
        expect(dead_code, reason = "read by the in-crate tests")
    )]
    id: OutputId,
    #[cfg_attr(not(test), expect(dead_code, reason = "read by the in-crate tests"))]
    global: GlobalId,
    /// As the fixture last handed it over.
    #[cfg_attr(not(test), expect(dead_code, reason = "read by the in-crate tests"))]
    frame: OutputFrame,
}

/// The Smithay `Output` of a fixture's monitor named `name`.
fn fixture_monitor(name: String) -> Output {
    Output::new(
        name,
        PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "kokeWM".into(),
            model: "fixture".into(),
            serial_number: String::new(),
        },
    )
}

/// What the input injected into a [`Fixture`] asked of the backend and the launcher, which
/// the fixture does not have: it records the VT switches, the exits and the programs to
/// start, and supports nothing else.
#[cfg(test)]
#[derive(Debug, Default)]
pub(crate) struct FixtureBackend {
    /// The VTs asked for, in order.
    pub(crate) vt_switches: Vec<u32>,
    /// How many times the session was asked to end.
    pub(crate) exits: usize,
    /// The programs asked for (their argument vectors), in order.
    pub(crate) programs: Vec<Vec<String>>,
    /// The services asked to restart, in order.
    pub(crate) restarts: Vec<ServiceId>,
}

#[cfg(test)]
impl Launcher for FixtureBackend {
    fn start_program(&mut self, argv: &[String]) {
        self.programs.push(argv.to_vec());
    }

    fn start_bell_command(&mut self, argv: &[String]) {
        self.programs.push(argv.to_vec());
    }

    fn restart_service(&mut self, svc: ServiceId) {
        self.restarts.push(svc);
    }
}

#[cfg(test)]
impl BackendControl for FixtureBackend {
    fn switch_vt(&mut self, vt: u32) -> Result<(), ControlError> {
        self.vt_switches.push(vt);
        Ok(())
    }

    fn configure_outputs(
        &mut self,
        _mode: ConfigureMode,
        _kms: &[KmsStep],
    ) -> Result<(), ControlError> {
        Err(ControlError::Unsupported)
    }

    fn set_power(&mut self, _head: HeadId, _power: Power) -> Result<(), ControlError> {
        Err(ControlError::Unsupported)
    }

    fn set_color(&mut self, _head: HeadId, _color: DesiredColor) -> Result<(), ControlError> {
        Err(ControlError::Unsupported)
    }

    fn request_exit(&mut self) {
        self.exits += 1;
    }
}

/// The event loop's data.
struct LoopData {
    state: State,
}

impl AppData for LoopData {
    fn state_mut(&mut self) -> &mut State {
        &mut self.state
    }
}

/// The import check of the fixture: accept or reject every dmabuf, or ask a renderer.
enum FixtureImporter {
    Fake {
        /// Whose fault the rejection of every dmabuf is, if they are rejected.
        reject: Option<ImportFault>,
        /// The checks still to fail as a lost device's.
        lose: u32,
    },
    #[cfg(feature = "gpu-tests")]
    Shared(Rc<RefCell<dyn DmabufImporter>>),
}

impl DmabufImporter for FixtureImporter {
    fn import(&mut self, _dmabuf: &Dmabuf) -> Result<(), ImportFailed> {
        match self {
            Self::Fake { lose, .. } if *lose > 0 => {
                *lose -= 1;
                Err(ImportFailed::DeviceLost)
            }
            Self::Fake { reject: None, .. } => Ok(()),
            Self::Fake {
                reject: Some(fault),
                ..
            } => Err(ImportFailed::Rejected(Rejection {
                fault: *fault,
                kind: match fault {
                    ImportFault::Client => RejectionKind::Malformed,
                    ImportFault::Unusable => RejectionKind::Extent,
                    ImportFault::Transient => RejectionKind::Resources,
                },
                error: "rejected by the fixture".into(),
            })),
            #[cfg(feature = "gpu-tests")]
            Self::Shared(importer) => importer.borrow_mut().import(_dmabuf),
        }
    }

    fn forget(&mut self, _dmabuf: &smithay::backend::allocator::dmabuf::WeakDmabuf) {
        match self {
            Self::Fake { .. } => {}
            #[cfg(feature = "gpu-tests")]
            Self::Shared(importer) => importer.borrow_mut().forget(_dmabuf),
        }
    }
}

impl Fixture {
    /// A compositor with one output (1280x800 at scale 1 at the global origin), no clients
    /// and a fresh census. Its clients may pass any fd as a dmabuf plane (a pipe, a memfd):
    /// its readability stands in for the implicit fence.
    pub fn new() -> Result<Self, FixtureError> {
        Self::with_outputs(&[ONE_OUTPUT])
    }

    /// Like [`new`](Self::new), with two outputs side by side: 1920x1200 at 1.5 (1280x800
    /// logical) at the origin, and 1280x800 at 1 right of it.
    pub fn two_outputs() -> Result<Self, FixtureError> {
        Self::with_outputs(&TWO_OUTPUTS)
    }

    /// Like [`new`](Self::new), with the outputs of `specs` side by side (see
    /// [`OutputSpec`]).
    ///
    /// # Panics
    ///
    /// If `specs` is empty, or a mode or scale is not valid.
    pub fn with_outputs(specs: &[OutputSpec]) -> Result<Self, FixtureError> {
        let mut fixture = Self::with_importer(
            FixtureImporter::Fake {
                reject: None,
                lose: 0,
            },
            specs,
        )?;
        // The fake importer's clients pass pipes and memfds as dmabuf planes.
        fixture.data.state.fence_any_plane_fd();
        Ok(fixture)
    }

    /// A compositor with one output whose dmabuf imports are checked by `importer` (the GPU
    /// fixture's renderer, which the test also draws with).
    #[cfg(feature = "gpu-tests")]
    pub(crate) fn with_renderer_importer(
        importer: Rc<RefCell<dyn DmabufImporter>>,
    ) -> Result<Self, FixtureError> {
        Self::with_importer(FixtureImporter::Shared(importer), &[ONE_OUTPUT])
    }

    fn with_importer(
        importer: FixtureImporter,
        specs: &[OutputSpec],
    ) -> Result<Self, FixtureError> {
        assert!(!specs.is_empty(), "a fixture has an output");
        let event_loop = EventLoop::try_new()?;
        let display = Display::new()?;
        let dh = display.handle();
        let mut state = State::new(&dh, Census::default());
        // The CPU watch's lines are a release build's: on a loaded machine an evaluation of a
        // debug build passes them, and the watch would end the effect a test looks at.
        #[cfg(all(test, debug_assertions))]
        state.leave_cpu_watch_out();
        let formats: FormatSet = DMABUF_FORMATS
            .into_iter()
            .map(|code| Format {
                code,
                modifier: Modifier::Linear,
            })
            .collect();
        let (major, minor) = DMABUF_MAIN_DEVICE;
        state.advertise_dmabuf(rustix::fs::makedev(major, minor), &formats)?;

        let mut outputs = Vec::with_capacity(specs.len());
        let mut left = 0;
        for (head, spec) in (0..).zip(specs) {
            let output = fixture_monitor(format!("fixture-{}", head + 1));
            let (w, h) = spec.mode;
            let frame = OutputFrame::new(
                Point::new(left, 0),
                Size::new(w, h).expect("a valid size"),
                Scale120::from_wire(spec.scale).expect("a valid scale"),
                Transform::Normal,
            )
            .expect("the fixture's output makes an output frame");
            left = frame.logical_rect().right();
            show_frame(&output, &frame);
            let global = output.create_global::<State>(&dh);
            let id = state.add_output(output.clone(), frame, HeadId(head));
            outputs.push(FixtureOutput {
                output,
                id,
                global,
                frame,
            });
        }

        Ok(Self {
            event_loop,
            display,
            data: LoopData { state },
            importer,
            outputs,
            #[cfg(test)]
            virtual_outputs: Vec::new(),
            #[cfg(test)]
            backend: FixtureBackend::default(),
            #[cfg(test)]
            input_time_us: 0,
        })
    }

    /// The compositor state, for queries.
    pub fn state(&self) -> &State {
        &self.data.state
    }

    /// The compositor state.
    #[cfg(any(test, feature = "gpu-tests"))]
    pub(crate) fn state_mut(&mut self) -> &mut State {
        &mut self.data.state
    }

    /// The heavy effects run without trial markers from now on, as
    /// `--debug-no-trial-markers` runs them (the fixture has no state directory, which keeps
    /// them off).
    #[cfg(test)]
    pub(crate) fn bypass_trial_markers(&mut self) {
        self.data.state.bypass_trial_markers();
    }

    /// The first output, which windows are placed on (1280x800 at scale 1 at the global
    /// origin unless a test changes it).
    #[cfg(feature = "gpu-tests")]
    pub(crate) fn output(&self) -> &Output {
        &self.first_output().output
    }

    /// The id of the first output, which windows are placed on.
    #[cfg(any(test, feature = "gpu-tests"))]
    pub(crate) fn output_id(&self) -> OutputId {
        self.first_output().id
    }

    /// The ids of the outputs, left to right.
    #[cfg(test)]
    pub(crate) fn output_ids(&self) -> Vec<OutputId> {
        self.outputs.iter().map(|o| o.id).collect()
    }

    /// Changes the first output to `frame` (see [`change_output_of`](Self::change_output_of)).
    #[cfg(test)]
    pub(crate) fn change_output(&mut self, frame: OutputFrame) {
        self.change_output_of(self.output_id(), frame);
    }

    /// Changes output `id` to `frame` as a backend does: shows it on the Smithay `Output`
    /// (what `wl_output` clients are told) and hands it to the compositor state.
    ///
    /// # Panics
    ///
    /// If the fixture has no output `id`.
    #[cfg(test)]
    pub(crate) fn change_output_of(&mut self, id: OutputId, frame: OutputFrame) {
        self.change_outputs(&[(id, frame)]);
    }

    /// Changes the outputs of `frames` together, as a backend lays its outputs out again:
    /// shows each frame on its Smithay `Output`, then hands them all to the compositor state
    /// as one change.
    ///
    /// # Panics
    ///
    /// If the fixture has no output of one of `frames`.
    #[cfg(test)]
    pub(crate) fn change_outputs(&mut self, frames: &[(OutputId, OutputFrame)]) {
        for &(id, frame) in frames {
            let output = self
                .outputs
                .iter_mut()
                .find(|o| o.id == id)
                .expect("an output");
            show_frame(&output.output, &frame);
            output.frame = frame;
        }
        self.data.state.outputs_changed(frames);
    }

    /// Removes output `id` as a backend does when its monitor goes: the compositor state
    /// stops showing windows on it, then its global goes.
    ///
    /// # Panics
    ///
    /// If the fixture has no output `id`, or it is the last one.
    #[cfg(test)]
    pub(crate) fn remove_output(&mut self, id: OutputId) {
        assert!(self.outputs.len() > 1, "a fixture keeps an output");
        let at = self
            .outputs
            .iter()
            .position(|o| o.id == id)
            .expect("an output");
        let removed = self.outputs.remove(at);
        assert!(self.data.state.remove_output(id), "the state showed it");
        self.display.handle().remove_global::<State>(removed.global);
    }

    /// Adds an output named `name` of `head`, shown in `frame`, as the TTY backend adds a
    /// head when its monitor comes: the compositor state shows windows on it, then its global
    /// is made (every bind of it finds it in the outputs table). Returns its new id.
    #[cfg(test)]
    pub(crate) fn plug_output(&mut self, name: &str, frame: OutputFrame, head: HeadId) -> OutputId {
        let output = fixture_monitor(name.to_owned());
        show_frame(&output, &frame);
        let id = self.data.state.add_output(output.clone(), frame, head);
        let global = output.create_global::<State>(&self.display.handle());
        self.outputs.push(FixtureOutput {
            output,
            id,
            global,
            frame,
        });
        id
    }

    /// The virtual outputs that are wanted no more go, and those that are wanted come or change
    /// their mode, as the runtime's virtual heads do it, but nothing draws them. Returns the
    /// ids of those there are, the first wanted first.
    #[cfg(test)]
    pub(crate) fn follow_virtual_outputs(&mut self) -> Vec<OutputId> {
        let state = &mut self.data.state;
        let handle = self.display.handle();
        let wanted: Vec<(VirtualId, Wanted)> = (state.virtual_outputs().iter())
            .map(|(of, wanted)| (of, wanted.clone()))
            .collect();
        self.virtual_outputs.retain(|(of, head)| {
            let stays = wanted.iter().any(|(wanted, _)| wanted == of);
            if !stays {
                assert!(state.remove_output(head.id), "the state showed it");
                handle.remove_global::<State>(head.global.clone());
            }
            stays
        });
        for (of, wanted) in wanted {
            let there = (self.virtual_outputs.iter_mut()).find(|(there, _)| *there == of);
            let id = there.as_ref().map(|(_, head)| head.id);
            let frame = (state.virtual_frame(wanted.mode.size, id)).expect("a place");
            match there {
                Some((_, head)) if head.frame != frame => {
                    show_frame(&head.output, &frame);
                    head.frame = frame;
                    state.output_changed(head.id, frame);
                }
                Some(_) => {}
                None => {
                    let output = wanted.output();
                    show_frame(&output, &frame);
                    let id = state.add_virtual_output(of.get(), output.clone(), frame);
                    let global = output.create_global::<State>(&handle);
                    let head = FixtureOutput {
                        output,
                        id,
                        global,
                        frame,
                    };
                    self.virtual_outputs.push((of, head));
                }
            }
        }
        self.virtual_outputs.iter().map(|(_, o)| o.id).collect()
    }

    /// Hands `event` to the compositor as a backend's input does, then carries out what
    /// it asked of the backend (which the fixture records: [`Self::backend`]). The clients
    /// see what it did after a [`roundtrip`](Self::roundtrip).
    #[cfg(test)]
    pub(crate) fn inject(&mut self, event: InputEvent) {
        input::handle(&mut self.data.state, event);
        for action in self.data.state.take_actions() {
            actions::carry_out(action, &mut self.backend);
        }
        self.data.state.follow_placed_devices();
    }

    /// Uses `config` as a reload does, to the end of its loop iteration.
    #[cfg(test)]
    pub(crate) fn use_config(&mut self, config: Config) {
        self.data.state.use_config(config);
        self.data.state.follow_placed_devices();
    }

    /// Presses or releases the key of evdev code `key` (see `testkit::input_codes`).
    #[cfg(test)]
    pub(crate) fn key(&mut self, key: u32, pressed: bool) {
        let time_us = self.next_input_time();
        self.inject(InputEvent::Key {
            code: smithay::input::keyboard::Keycode::new(key + 8),
            pressed,
            time_us,
            source: KeySource::Physical,
        });
    }

    /// Presses `keys` (evdev codes) in order, then releases them the other way round.
    #[cfg(test)]
    pub(crate) fn key_combo(&mut self, keys: &[u32]) {
        for &key in keys {
            self.key(key, true);
        }
        for &key in keys.iter().rev() {
            self.key(key, false);
        }
    }

    /// Moves the pointer to (`x`, `y`) on the desktop, as an absolute motion on the output
    /// there.
    ///
    /// # Panics
    ///
    /// If no output has the point.
    #[cfg(test)]
    pub(crate) fn pointer_at(&mut self, x: f64, y: f64) {
        let at = Point::new(x, y);
        let output = self
            .outputs
            .iter()
            .find(|o| o.frame.logical_rect().to_f64().contains_point(at))
            .expect("an output has the point");
        let origin = output.frame.origin().to_f64();
        let event = InputEvent::PointerMotionAbsolute {
            output: output.id,
            at: Point::new(x - origin.x(), y - origin.y()),
            time_us: self.next_input_time(),
        };
        self.inject(event);
    }

    /// Moves the pointer by (`dx`, `dy`), as a mouse does (a relative motion, unaccelerated).
    #[cfg(test)]
    pub(crate) fn pointer_by(&mut self, dx: f64, dy: f64) {
        let delta = Point::new(dx, dy);
        let time_us = self.next_input_time();
        self.inject(InputEvent::PointerMotion {
            delta,
            unaccel: delta,
            time_us,
        });
    }

    /// Presses or releases the pointer's `button` (an evdev code) where the pointer is.
    #[cfg(test)]
    pub(crate) fn button(&mut self, button: u32, pressed: bool) {
        let time_us = self.next_input_time();
        self.inject(InputEvent::PointerButton {
            button,
            pressed,
            time_us,
        });
    }

    /// Moves the pointer to (`x`, `y`) and clicks the left button there.
    #[cfg(test)]
    pub(crate) fn click(&mut self, x: f64, y: f64) {
        self.pointer_at(x, y);
        self.button(BTN_LEFT, true);
        self.button(BTN_LEFT, false);
    }

    /// Presses the left button at `from`, moves the pointer to `to` and releases it there.
    #[cfg(test)]
    pub(crate) fn drag(&mut self, from: (f64, f64), to: (f64, f64)) {
        self.pointer_at(from.0, from.1);
        self.button(BTN_LEFT, true);
        self.pointer_at(to.0, to.1);
        self.button(BTN_LEFT, false);
    }

    /// What the injected input asked of the backend.
    #[cfg(test)]
    pub(crate) fn backend(&self) -> &FixtureBackend {
        &self.backend
    }

    /// Plugs in a touch screen, `id`: the configuration says which outputs it spans.
    #[cfg(test)]
    pub(crate) fn plug_touch_screen(&mut self, id: DeviceId) {
        self.inject(InputEvent::DeviceAdded(DeviceInfo {
            touch: true,
            ..DeviceInfo::new(id, "a touch screen")
        }));
    }

    /// The one finger on touch screen `screen` does `action`.
    #[cfg(test)]
    pub(crate) fn finger(&mut self, screen: DeviceId, action: FingerAction) {
        let time_us = self.next_input_time();
        self.inject(InputEvent::Touch(TouchFrame {
            screen,
            changes: vec![FingerChange { slot: 0, action }],
            time_us,
        }));
    }

    /// A millisecond after the latest injected event.
    #[cfg(test)]
    fn next_input_time(&mut self) -> u64 {
        self.input_time_us += 1_000;
        self.input_time_us
    }

    #[cfg(any(test, feature = "gpu-tests"))]
    fn first_output(&self) -> &FixtureOutput {
        self.outputs.first().expect("a fixture has an output")
    }

    /// Advertises the dmabuf global again, with `formats` on `main_device`.
    #[cfg(any(test, feature = "gpu-tests"))]
    pub(crate) fn advertise_dmabuf(
        &mut self,
        main_device: u64,
        formats: &FormatSet,
    ) -> Result<(), FixtureError> {
        Ok(self.data.state.advertise_dmabuf(main_device, formats)?)
    }

    /// The current resource counts.
    pub fn census(&self) -> CensusSnapshot {
        self.data.state.census().snapshot()
    }

    /// The main device (`dev_t`) of the dmabuf global.
    pub fn dmabuf_main_device(&self) -> u64 {
        let (major, minor) = DMABUF_MAIN_DEVICE;
        rustix::fs::makedev(major, minor)
    }

    /// Makes the import check reject (or again accept) every dmabuf from now on, as the
    /// client's fault: a malformed buffer.
    ///
    /// # Panics
    /// With a renderer as the importer.
    pub fn reject_dmabuf_imports(&mut self, reject: bool) {
        self.reject_dmabuf_imports_as(reject.then_some(ImportFault::Client));
    }

    /// Makes the import check reject every dmabuf from now on as `fault`'s, or (`None`)
    /// accept them again.
    ///
    /// # Panics
    /// With a renderer as the importer.
    pub(crate) fn reject_dmabuf_imports_as(&mut self, fault: Option<ImportFault>) {
        match &mut self.importer {
            FixtureImporter::Fake { reject, .. } => *reject = fault,
            #[cfg(feature = "gpu-tests")]
            FixtureImporter::Shared(_) => panic!("a renderer decides the imports"),
        }
    }

    /// Makes the next `n` import checks meet a lost device, as the renderer's do while its
    /// device is lost (m5b-plan 4.10).
    ///
    /// # Panics
    /// With a renderer as the importer.
    #[cfg(test)]
    pub(crate) fn lose_dmabuf_imports(&mut self, n: u32) {
        match &mut self.importer {
            FixtureImporter::Fake { lose, .. } => *lose = n,
            #[cfg(feature = "gpu-tests")]
            FixtureImporter::Shared(_) => panic!("a renderer decides the imports"),
        }
    }

    /// Connects a new client and waits until it has bound the globals it needs.
    pub fn connect(&mut self) -> Result<TestClient, FixtureError> {
        self.connect_with_seat_version(5)
    }

    /// Connects a client that takes the seats by `choice`, now and later.
    #[cfg(test)]
    pub(crate) fn connect_choosing(
        &mut self,
        choice: SeatChoice,
    ) -> Result<TestClient, FixtureError> {
        self.connect_with(5, choice)
    }

    /// Connects a client that binds the seat up to the requested version.
    pub(crate) fn connect_with_seat_version(
        &mut self,
        version: u32,
    ) -> Result<TestClient, FixtureError> {
        self.connect_with(version, SeatChoice::First)
    }

    fn connect_with(
        &mut self,
        seat_version: u32,
        choice: SeatChoice,
    ) -> Result<TestClient, FixtureError> {
        let (server_end, client_end) = UnixStream::pair()?;
        self.data.state.insert_client(server_end)?;
        let mut client = TestClient::new_with_seat_version(client_end, seat_version)?;
        client.choose_seats(choice);
        // The first round trip delivers the globals, the second the binds they trigger.
        self.roundtrip(&mut client)?;
        self.roundtrip(&mut client)?;
        if !client.has_globals() {
            return Err(ClientError::MissingGlobal("wl_compositor, wl_shm or xdg_wm_base").into());
        }
        Ok(client)
    }

    /// Creates a toplevel on `client` and maps it: initial commit, configure, ack, buffer commit.
    pub fn map_toplevel(
        &mut self,
        client: &mut TestClient,
    ) -> Result<ClientToplevel, FixtureError> {
        self.map_toplevel_with(client, ShmContents::Zero, |_, _| Ok(()))
    }

    /// Like [`map_toplevel`](Self::map_toplevel), with a buffer holding `contents`;
    /// `before_map` runs on the client just before the buffer commit (e.g. to set the
    /// opaque region that commit applies).
    pub fn map_toplevel_with(
        &mut self,
        client: &mut TestClient,
        contents: ShmContents,
        before_map: impl FnOnce(&mut TestClient, ClientToplevel) -> Result<(), ClientError>,
    ) -> Result<ClientToplevel, FixtureError> {
        let toplevel = client.create_toplevel()?;
        self.roundtrip(client)?;
        before_map(client, toplevel)?;
        client.ack_configure_and_attach_shm(toplevel, contents)?;
        self.roundtrip(client)?;
        Ok(toplevel)
    }

    /// Pumps until the compositor has processed every request `client` sent so far
    /// and `client` has received every event sent in response.
    pub fn roundtrip(&mut self, client: &mut TestClient) -> Result<(), FixtureError> {
        let token = client.sync();
        self.pump_until(&mut [client], |_, clients| clients[0].is_synced(token))
    }

    /// Disconnects `client` and pumps until the compositor has let it go. A process that
    /// another test of the binary spawns at that moment may hold the client's socket until
    /// it execs (the copy of the fd table), so this settles again, a millisecond apart,
    /// [`TIMED_ATTEMPTS`] times at most.
    #[cfg(test)]
    pub(crate) fn disconnect(&mut self, client: TestClient) -> Result<(), FixtureError> {
        let connected = self.census().count(CLIENTS);
        drop(client);
        for _ in 0..TIMED_ATTEMPTS {
            self.settle(&mut [])?;
            if self.census().count(CLIENTS) < connected {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        Err(FixtureError::DidNotConverge { rounds: MAX_ROUNDS })
    }

    /// Pumps until no commit of `client` waits for its buffer's fence. The GPU signals one in its
    /// own time, which [`Self::pump_until`]'s rounds, with no wait between them, do not give it:
    /// this looks again, a millisecond apart, [`TIMED_ATTEMPTS`] times at most.
    #[cfg(test)]
    pub(crate) fn await_fences(&mut self, client: &mut TestClient) -> Result<(), FixtureError> {
        for _ in 0..TIMED_ATTEMPTS {
            self.roundtrip(client)?;
            if self.census().count(FENCE_WAITS) == 0 {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        Err(FixtureError::DidNotConverge {
            rounds: TIMED_ATTEMPTS,
        })
    }

    /// Pumps until a round passes in which neither the compositor nor any of
    /// `clients` had anything to process. Disconnected clients are cleaned up on the way.
    pub fn settle(&mut self, clients: &mut [&mut TestClient]) -> Result<(), FixtureError> {
        for _ in 0..MAX_ROUNDS {
            if !self.pump_round(clients)? {
                return Ok(());
            }
        }
        Err(FixtureError::DidNotConverge { rounds: MAX_ROUNDS })
    }

    /// Pumps `clients` and the compositor until `done` holds.
    ///
    /// Each round flushes the clients, dispatches and flushes the compositor, then
    /// reads and dispatches on the clients without blocking.
    pub fn pump_until(
        &mut self,
        clients: &mut [&mut TestClient],
        mut done: impl FnMut(&Fixture, &[&mut TestClient]) -> bool,
    ) -> Result<(), FixtureError> {
        for _ in 0..MAX_ROUNDS {
            if done(self, clients) {
                return Ok(());
            }
            self.pump_round(clients)?;
        }
        if done(self, clients) {
            return Ok(());
        }
        Err(FixtureError::DidNotConverge { rounds: MAX_ROUNDS })
    }

    /// kokeWM's open fds were sampled as `sample`, followed as the runtime's idle maintenance
    /// follows one (`app::fd_pressure::follow_sample`).
    #[cfg(test)]
    pub(crate) fn sample_fds(&mut self, sample: crate::app::fd_pressure::FdSample) {
        crate::app::fd_pressure::follow_sample(&mut self.display, &mut self.data.state, sample);
    }

    /// Only the first step of a pump round: flushes `client` and dispatches the requests
    /// the compositor has received, without running loop sources or idles, processing
    /// deferred requests or answering the client. For observing what dispatch alone does.
    pub fn dispatch_requests(&mut self, client: &TestClient) -> Result<(), FixtureError> {
        client.flush()?;
        self.display.dispatch_clients(&mut self.data.state)?;
        Ok(())
    }

    /// Processes `deferred` (taken from the state by the test) as a pump round does after its
    /// loop dispatch, and lets go of the clients that ended, without running the loop's
    /// sources or idles: for observing what the processing alone does, or for running a loop
    /// iteration's steps by hand. Returns the clients it ended.
    #[cfg(test)]
    pub(crate) fn process_deferred_alone(
        &mut self,
        deferred: crate::app::Deferred,
    ) -> Vec<smithay::reexports::wayland_server::backend::ClientId> {
        let processed = process_deferred(
            deferred,
            &mut self.importer,
            &self.display.handle(),
            &self.event_loop.handle(),
        );
        let ended = processed.ended.clone();
        clean_up_ended(&mut self.display, &mut self.data.state, processed.ended);
        self.data.state.defer_dmabuf_imports(processed.unanswered);
        ended
    }

    /// One pump round. Returns whether anything was processed.
    ///
    /// The compositor's part is what a runtime's loop iteration does, in its order (calloop's
    /// `run`): dispatch the clients (the display's source) and run the ready loop sources,
    /// then the idles; then what the loop owner runs after the dispatch: process the deferred
    /// requests, the decorations, flush. An idle that the processing inserts runs in the next
    /// round, as in the runtime's next iteration.
    fn pump_round(&mut self, clients: &mut [&mut TestClient]) -> Result<bool, FixtureError> {
        for client in clients.iter() {
            client.flush()?;
        }
        let mut progressed = self.display.dispatch_clients(&mut self.data.state)? > 0;
        self.data.state.settle_live_cursors();
        self.event_loop
            .dispatch(Some(Duration::ZERO), &mut self.data)?;
        let deferred = self.data.state.take_deferred();
        progressed |= !deferred.is_empty();
        let processed = process_deferred(
            deferred,
            &mut self.importer,
            &self.display.handle(),
            &self.event_loop.handle(),
        );
        clean_up_ended(&mut self.display, &mut self.data.state, processed.ended);
        self.data.state.defer_dmabuf_imports(processed.unanswered);
        let contexts = self.data.state.take_security_contexts();
        progressed |= !contexts.is_empty();
        security_context::serve(
            contexts,
            &self.event_loop.handle(),
            |data: &mut LoopData, stream, sandbox| {
                if let Err(e) = data.state.insert_sandboxed_client(stream, sandbox, false) {
                    tracing::warn!(%e, "cannot add a sandboxed client");
                }
            },
        );
        self.data.state.follow_restored_windows();
        // What a runtime's loop iteration runs before its frames (`app::ui::drive`).
        // The fixture has no draw path: the decorations' texts are measured by an estimate.
        self.data
            .state
            .run_decorations_with(&koke_ui::FixedAdvance::default());
        self.data.state.refresh_published();
        self.display.flush_clients()?;
        for client in clients.iter_mut() {
            progressed |= client.read_and_dispatch()? > 0;
        }
        Ok(progressed)
    }
}

/// Asserts that two [`CensusSnapshot`]s are equal, printing only the kinds that differ.
#[macro_export]
macro_rules! assert_census_eq {
    ($base:expr, $now:expr $(,)?) => {{
        let diff = $base.diff(&$now);
        assert!(
            diff.is_empty(),
            "census differs from {} to {}:\n{}",
            stringify!($base),
            stringify!($now),
            diff
        );
    }};
}
