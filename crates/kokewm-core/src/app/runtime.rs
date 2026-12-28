// SPDX-License-Identifier: GPL-3.0-or-later
//! The backend-independent part of a running kokeWM: the display and its state, the
//! renderer, the client buffers the GPU may still read (`app::completion`), the clients
//! (the listening socket, the X display, the started processes, the supervised services and
//! every connection), the session's environment and its import (`app::env_import`), the IPC
//! socket (`app::ipc`), the D-Bus faces (`app::portal`: the supervised services start once
//! their names are taken), the census curve (`app::census_curve`: its line every 15 minutes,
//! with the idle maintenance, and at the exit), and the exit.
//!
//! A backend's loop data owns a `Runtime` and composes it with its outputs; the functions
//! that register event sources take an accessor from that loop data to its runtime.

use std::collections::{BTreeMap, HashSet};
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use calloop::generic::Generic;
use calloop::timer::{TimeoutAction, Timer};
use calloop::{Interest, LoopHandle, Mode, PostAction, RegistrationToken};
use koke_dbus::logind::SleepEvent;
use koke_dbus::shortcuts::GlobalShortcuts;
use koke_dbus::{DbusConfig, DbusError, DbusEvent, DbusService};
use koke_gpu::{GpuDevice, GpuError};
use koke_resource::census::Census;
use koke_resource::retire::GpuPoint;
use koke_time::{Clock, MonoTime};
use nix::unistd::Pid;
use smithay::backend::renderer::utils::Buffer;
use smithay::reexports::wayland_server::Display;
use smithay::reexports::wayland_server::backend::{ClientId, DisconnectReason};

use super::agent::Authority;
use super::capture::Offscreens;
use super::capture::redacted::{DrawnAs, RedactedScenes};
use super::census_curve::{CensusCurve, ProcessUsage};
use super::census_keys::CLIENTS;
use super::client::{ClientCaps, ClientSandbox, ClientState};
use super::clock::MonotonicClock;
use super::completion::{CompletionWatch, GpuLost, SettleError};
use super::config::{ConfigChanged, ConfigSource};
use super::control::BackendControl;
use super::defaults;
use super::deferred::{AppData, clean_up_ended, process_deferred};
use super::dirs::Dirs;
use super::entry::{LaunchError, LaunchErrorKind};
use super::env_import::{self, Imported, SessionKind, UserManagers};
use super::fd_pressure::{FdSampler, follow_sample};
use super::ime_service::{self, Busctl};
use super::ipc::{self, IpcTarget};
use super::launch::{ClientEnv, ClientLauncher};
use super::locker::LockReason;
use super::osd::layer::OverlayLayers;
use super::policy::remote::{ConnectionId, POLICY_FD_ENV, host_exit};
use super::policy_host::{SOURCE_DIR, policy_host};
use super::portal::{
    self, BusAddresses, PortalBackend, PortalMessage, SESSION_BUS_ENV, SYSTEM_BUS_ENV,
};
use super::recovery::{Installed, LOST_RETIRE_WAIT, LostGpu, RecoveryError};
use super::screencast::{self, PIPEWIRE_REMOTE_ENV, PipeWireStreams};
use super::security_context;
use super::selfcheck::{CensusCheckFailed, check_clients_gone, check_outputs_gone};
use super::services::{
    ChannelError, ChannelId, ChannelReady, EndingGroups, RestartError, ServiceHost, ServiceLink,
    ServiceLoop, ServiceSpec, Services, plain_exit,
};
use super::supervisor::{RestartMode, ServiceId, StartupEntry};
use super::thumbnails::Thumbnails;
use super::ui::paint::captures::SharePieces;
use super::ui::paint::cards::CardDecorations;
use super::window_layers::WindowLayers;
use super::windows::closing::{ImageFor, SeedFor, decorated};
use super::windows::crossfade::sample_crossfade_layers;
use super::xwayland::{self, X11Sockets, XSocketPlace};
use super::{InsertClientError, State};
use crate::app::effects::OutputGlasses;
use crate::config::{ModContext, PolicyConfig, PolicySource};
use crate::elements::scene::SceneSnapshot;
use crate::input::OutputId;
use crate::vk_smithay::VkRenderer;
use crate::vk_smithay::frame::is_gpu_busy;
use crate::vk_smithay::renderer::snapshots::Snapshot;
use crate::vk_smithay::texture::VkTexture;

mod agent_session;
mod clients;
mod login_session;
mod shots;
mod sockets;
mod virtual_heads;

pub(crate) use self::agent_session::AgentChannel;
use self::clients::TrackedClients;
use self::sockets::{AgentEntrance, ClientSockets, agent_control_forced};
use self::virtual_heads::VirtualHeads;

/// How often the idle maintenance runs: cache sweeps, and retiring when no completion fence
/// could be watched.
const MAINTAIN_INTERVAL: Duration = Duration::from_secs(1);
/// How long the exit waits for the GPU.
const EXIT_GPU_TIMEOUT: Duration = Duration::from_secs(10);
/// How long the configuration file must stay unchanged before it is reloaded.
const CONFIG_QUIET: Duration = Duration::from_millis(50);
/// How long the supervised services wait for the D-Bus faces' names (m3-plan 3 の 17).
const PORTAL_READY_DEADLINE: Duration = Duration::from_secs(2);

/// The captures without what is hidden from them were not drawn.
const REDACTED_NOT_DRAWN: &str = "drawing the captures something is hidden from failed";

/// Gives the loop data's runtime to the event sources the runtime registers.
pub(super) type RuntimeOf<D> = fn(&mut D) -> &mut Runtime;

/// The backend-independent part of a running kokeWM.
pub(crate) struct Runtime {
    display: Display<State>,
    state: State,
    vk: VkRenderer,
    /// The offscreens of the captures of windows and of the cursor's own image (ADR-010
    /// decision 5), of `vk`'s device.
    offscreens: Offscreens,
    /// The scenes the outputs' captures show while something is hidden from them (ADR-045),
    /// of `vk`'s device.
    redacted: RedactedScenes,
    /// The windows' raw layers, of `vk`'s generation (ADR-003's M4 addendum, 4).
    layers: WindowLayers,
    /// The layers each output's latest frame samples as its crossfades' new contents, named
    /// for that frame (`app::windows::crossfade`).
    frame_layers: BTreeMap<OutputId, Vec<Snapshot>>,
    /// The thumbnails of the windows an overview mode shows, of `vk`'s generation
    /// (m4-plan E9, E13).
    thumbnails: Thumbnails,
    /// The pictures of the overlays the policy shows, of `vk`'s generation.
    overlays: OverlayLayers,
    /// What draws the virtual outputs, of `vk`'s device.
    virtual_heads: VirtualHeads,
    completions: CompletionWatch<GpuDevice>,
    census: Census,
    /// When the census is logged (from the runtime's creation, the session's start).
    curve: CensusCurve,
    /// When the open fds are sampled for the fd pressure (`app::fd_pressure`).
    fd_sampler: FdSampler,
    clock: MonotonicClock,
    /// GPU tests: how long making each output's scene takes on top of its work, standing in
    /// for a costly one (an overview's thumbnails, a crossfade's layers).
    #[cfg(all(test, feature = "gpu-tests"))]
    scene_cost: Duration,
    launcher: ClientLauncher,
    /// The supervised services, once the session listens.
    services: Option<Services>,
    /// The services' process groups the exit sent SIGTERM, settled last (B5-03).
    ending: Option<EndingGroups>,
    /// The session stops in order ([`Self::stops_in_order`]).
    in_order: bool,
    /// The session's directories (`start_config`).
    dirs: Dirs,
    /// The X display's sockets, while there is one (`[xwayland]`).
    x_sockets: Option<X11Sockets>,
    /// The session's environment imported into the user's service managers, with the
    /// graphical session it brought up, undone at the exit.
    imported: Option<Imported<UserManagers>>,
    /// The session is on the machine's own seat ([`Self::on_seat`]).
    on_seat: bool,
    /// The channel of an agent's own session, until the session listens.
    agent_channel: Option<AgentChannel>,
    /// What the environment says in place of `[agent] control`, as of the listen.
    agent_control_forced: Option<bool>,
    /// The Wayland and IPC sockets, closed at exit.
    sockets: Option<ClientSockets>,
    /// The D-Bus faces, while they are published (`app::portal`); the exit drops them,
    /// which gives their names back.
    portal: Option<PortalFaces>,
    /// The services that wait for the faces' names: started at [`DbusEvent::Ready`] or
    /// after [`PORTAL_READY_DEADLINE`], whichever comes first.
    waiting_services: Option<WaitingServices>,
    /// The source of the screen casts' PipeWire connection, while it is watched
    /// (`app::screencast`).
    pipewire: Option<RegistrationToken>,
    /// The clients added and not cleaned up yet (as of the latest prune: `TrackedClients`).
    /// The exit dispatches each: a client ended outside dispatch is cleaned up only by a
    /// dispatch of it, and the backend no longer lists it.
    clients: TrackedClients<ClientId>,
    /// The clients of the services' own connections (the input method's), as of the latest
    /// prune: kokeWM's helpers, as are the clients of the socket-activated services.
    service_clients: TrackedClients<ClientId>,
    /// A client connected or was started at some point (not counting the services' own
    /// connections).
    had_clients: bool,
}

/// The published D-Bus faces: koke-dbus's thread and the main loop's sources of its
/// messages and of the services' deadline.
struct PortalFaces {
    service: DbusService,
    messages: RegistrationToken,
    deadline: Option<RegistrationToken>,
}

/// The supervised services to start once the D-Bus faces are ready.
struct WaitingServices {
    startup: Vec<StartupEntry>,
    socket: String,
}

/// What the exit checks found.
#[derive(Debug)]
pub(crate) struct ExitChecks {
    /// Why the GPU did not finish its work at exit, if it did not.
    pub(crate) gpu: Option<SettleError>,
    /// The census checks that failed (acted on only with `--census-check`).
    pub(crate) census: Vec<CensusCheckFailed>,
    /// Validation messages counted by the device, including those of its destruction when
    /// it was destroyed (not when `device_kept`).
    pub(crate) validation_errors: u64,
    /// The started client groups sent SIGTERM.
    pub(crate) clients_terminated: usize,
    /// The GPU device outlived the runtime (a GPU object or handle leaked), so it was not
    /// destroyed and the validation layer's leak reports did not run.
    pub(crate) device_kept: bool,
}

impl Runtime {
    /// A runtime serving `display` and `state` (which count in `census`, as the device of
    /// `vk` does).
    pub(crate) fn new(
        display: Display<State>,
        state: State,
        vk: VkRenderer,
        census: Census,
    ) -> Self {
        let completions = CompletionWatch::new(vk.gpu().clone(), &census);
        // Where `stat` does not count the fds (Linux before 6.2), the count's directory is
        // opened now, before a client can fill the table (judgment-log 145).
        let _ = super::fd_pressure::open_fds();
        let mut state = state;
        state.offer_capture_dmabuf(vk.main_device(), &vk.render_formats());
        state.set_seed_context(vk.seed_context());
        Self {
            display,
            state,
            vk,
            offscreens: Offscreens::new(&census),
            redacted: RedactedScenes::new(&census),
            layers: WindowLayers::default(),
            frame_layers: BTreeMap::new(),
            thumbnails: Thumbnails::default(),
            overlays: OverlayLayers::default(),
            virtual_heads: VirtualHeads::default(),
            completions,
            census,
            curve: CensusCurve::new(MonotonicClock.now()),
            fd_sampler: FdSampler::default(),
            clock: MonotonicClock,
            #[cfg(all(test, feature = "gpu-tests"))]
            scene_cost: Duration::ZERO,
            launcher: ClientLauncher::default(),
            services: None,
            ending: None,
            in_order: false,
            dirs: Dirs::default(),
            x_sockets: None,
            imported: None,
            on_seat: false,
            agent_channel: None,
            agent_control_forced: None,
            sockets: None,
            portal: None,
            waiting_services: None,
            pipewire: None,
            clients: TrackedClients::default(),
            service_clients: TrackedClients::default(),
            had_clients: false,
        }
    }

    /// The compositor state.
    pub(crate) fn state(&self) -> &State {
        &self.state
    }

    /// The compositor state, to change.
    pub(crate) fn state_mut(&mut self) -> &mut State {
        &mut self.state
    }

    /// The client formats the renderer leaves unchecked (`output status`, J-2859).
    pub(crate) fn unchecked_client_formats(&self) -> Vec<smithay::backend::allocator::Format> {
        self.vk.unchecked_client_formats()
    }

    /// The renderer, which the backend's outputs draw with.
    pub(crate) fn renderer_mut(&mut self) -> &mut VkRenderer {
        &mut self.vk
    }

    /// GPU tests: the decorations' fill redraws queued on the renderer that no submission
    /// drew yet (CXR1-2).
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn pending_ui_fills(&self) -> usize {
        self.state.ui_paint.pending_fills(&self.vk)
    }

    /// How many pictures of overlays it keeps.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn overlay_pictures(&self) -> usize {
        self.overlays.len()
    }

    /// The current time of the session's clock.
    pub(crate) fn now(&self) -> MonoTime {
        self.clock.now()
    }

    /// GPU tests: makes each output's scene take `cost` more (see `scene_cost`).
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn set_scene_cost(&mut self, cost: Duration) {
        self.scene_cost = cost;
    }

    /// Starts with the configuration in the session's configuration directory of `dirs` (the
    /// built-in defaults without one), its Mod read as `mods` says, and reloads it whenever
    /// its file changed and has been quiet for [`CONFIG_QUIET`] (m2-plan 3.38). A directory
    /// that cannot be watched is only logged. The session keeps `dirs` (its services are told
    /// their places from them: the policy host's, H5).
    pub(crate) fn start_config<D: 'static>(
        &mut self,
        handle: &LoopHandle<'static, D>,
        runtime: RuntimeOf<D>,
        dirs: &Dirs,
        mods: ModContext,
    ) -> Result<(), LaunchError> {
        self.dirs = dirs.clone();
        let dir = dirs.config.as_deref();
        // Watched before it is read: a save in between is reloaded.
        let source = dir.and_then(|dir| match ConfigSource::new(dir, CONFIG_QUIET) {
            Ok(source) => Some(source),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                tracing::info!(dir = %dir.display(), "no configuration directory to watch");
                None
            }
            Err(e) => {
                tracing::warn!(dir = %dir.display(), %e, "cannot watch the configuration");
                None
            }
        });
        self.state.start_config(dir.map(Path::to_path_buf), mods);
        self.state.start_session_restore(dirs.state.as_deref());
        if let Some(source) = source {
            handle
                .insert_source(source, move |ConfigChanged, (), data| {
                    // A configuration that is not used is logged, and the current one stays.
                    let _ = runtime(data).state.reload_config();
                })
                .map_err(|e| LaunchErrorKind::EventLoop(e.error))?;
        }
        Ok(())
    }

    /// Dispatches client requests whenever the display's socket is readable.
    pub(crate) fn insert_display_source<D: 'static>(
        &self,
        handle: &LoopHandle<'static, D>,
        runtime: RuntimeOf<D>,
    ) -> Result<(), LaunchError> {
        let fd = self
            .display
            .as_fd()
            .try_clone_to_owned()
            .map_err(LaunchErrorKind::Io)?;
        handle
            .insert_source(
                Generic::new(fd, Interest::READ, Mode::Level),
                move |_, _, data| {
                    let rt = runtime(data);
                    if let Err(e) = rt.display.dispatch_clients(&mut rt.state) {
                        tracing::warn!(%e, "dispatching client requests failed");
                    }
                    // Before any input the loop takes: it goes to what the commits put there.
                    rt.state.settle_pointer();
                    rt.state.settle_live_cursors();
                    Ok(PostAction::Continue)
                },
            )
            .map_err(|e| LaunchErrorKind::EventLoop(e.error))?;
        Ok(())
    }

    /// Makes the session an agent's own, before it listens: agents connect over `channel`
    /// alone, `authority` consents to what they ask, and clients hold no privilege.
    pub(crate) fn dedicate_to_agents(&mut self, channel: AgentChannel, authority: Authority) {
        self.state.agent_dedicate(authority);
        self.agent_channel = Some(channel);
    }

    /// Listens on `name` (in `XDG_RUNTIME_DIR`), or on the first free `wayland-N`, and adds
    /// the clients that connect, and on the IPC socket of that name, whose requests the loop
    /// data answers ([`ipc::answer`]): [`ClientSockets::listen`]. Returns the socket name.
    /// The sources hold a clone of `handle` until the exit removes them.
    pub(crate) fn listen<D: IpcTarget + BackendControl + 'static>(
        &mut self,
        handle: &LoopHandle<'static, D>,
        name: Option<&str>,
        runtime: RuntimeOf<D>,
    ) -> Result<String, LaunchError> {
        let entrance = match self.agent_channel.take() {
            Some(channel) => AgentEntrance::Channel(channel, D::request_exit),
            None => {
                let forced = std::env::var_os("KOKEWM_AGENT_CONTROL");
                self.agent_control_forced = agent_control_forced(forced.as_deref());
                AgentEntrance::Public(self.agent_control())
            }
        };
        let sockets = ClientSockets::listen(
            handle,
            name,
            move |data: &mut D, stream| {
                if let Err(e) = runtime(data).insert_client(stream) {
                    tracing::warn!(%e, "cannot accept a client");
                }
            },
            |data: &mut D, request| ipc::answer(data, request),
            entrance,
        )?;
        // Its target is the runtime's: the scripts and their tests read the line.
        tracing::info!(path = %sockets.ipc_path().display(), "IPC listening");
        // After the socket listens, which fails while a live kokeWM of the display holds it, so
        // that the spool's clear never empties a live kokeWM's spool (judgment-log 149.8).
        match crate::app::screenshot::spool_beside(sockets.ipc_path()) {
            Some(spool) => self.state.open_window_shot_spool(&spool),
            None => tracing::warn!("window shots cannot be taken: the socket names no spool"),
        }
        let name = sockets.name().to_owned();
        self.sockets = Some(sockets);
        Ok(name)
    }

    /// Whether agents may connect.
    fn agent_control(&self) -> bool {
        self.agent_control_forced
            .unwrap_or(self.state.config().agent.control)
    }

    /// Adds a client connected over `stream`; the exit ends it. A client of a service
    /// (kokeWM's helper) does not count as one for `--exit-when-clients-exit`.
    pub(crate) fn insert_client(
        &mut self,
        stream: UnixStream,
    ) -> Result<ClientId, InsertClientError> {
        let caps = if self.sockets.as_ref().is_some_and(ClientSockets::dedicated) {
            ClientCaps::NONE
        } else {
            ClientCaps::listening(self.service_of_peer(&stream) == Some(ServiceId::Satellite))
        };
        if caps.contains(ClientCaps::XWAYLAND) {
            tracing::info!("xwayland-satellite connected");
        }
        let data = ClientState::new(&self.census)?
            .with_caps(caps)
            .of_login(self.is_of_login(&stream));
        let id = self.state.insert_client_data(stream, data)?.id;
        self.track_client(id.clone());
        if !self.is_service_client(id.clone()) {
            self.had_clients = true;
        }
        Ok(id)
    }

    /// Opens the X display at `place` when `[xwayland] enabled` (read at the start): its
    /// sockets listen from now on, its `DISPLAY` goes to the clients started after, and
    /// [`Self::start_services`] adds the satellite that serves it. Without a free display
    /// the session runs without X (logged).
    pub(crate) fn open_x_display(&mut self, place: &XSocketPlace) {
        if !self.state.config().xwayland.enabled {
            return;
        }
        match X11Sockets::open(place) {
            Ok(sockets) => {
                tracing::info!(
                    display = xwayland::display_name(&sockets),
                    "X display listening"
                );
                self.x_sockets = Some(sockets);
            }
            Err(e) => tracing::warn!(%e, "no X display; X clients cannot connect"),
        }
    }

    /// Imports the session's environment, that of the clients of the socket `socket`, into
    /// the user's service managers and brings up the graphical session when `[session]
    /// import_environment` asks (by default on in kokeWM's own session, off nested and
    /// headless) and `session` is kokeWM's own (`app::env_import`); the exit undoes both.
    pub(crate) fn import_environment(&mut self, socket: &str, session: SessionKind) {
        let wanted = self
            .state
            .config()
            .session
            .import_environment
            .unwrap_or(session == SessionKind::Own);
        let vars = self.client_env(socket).session_vars();
        self.imported = env_import::import(wanted, session, &vars, UserManagers);
    }

    /// Records client `id` for the exit.
    fn track_client(&mut self, id: ClientId) {
        let backend = self.display.handle().backend_handle();
        self.clients
            .add(id, |client| backend.get_client_data(client.clone()).is_ok());
    }

    /// Starts each of `commands` (`--run`) as a client of the socket `socket`.
    pub(crate) fn spawn_clients(
        &mut self,
        commands: &[String],
        socket: &str,
    ) -> Result<(), LaunchError> {
        let env = self.client_env(socket);
        for cmd in commands {
            self.launcher.spawn(cmd, &env)?;
            self.had_clients = true;
        }
        Ok(())
    }

    /// The session is on the machine's own seat: where the environment names no system bus,
    /// logind is asked on the standard one (`portal::system_bus`). Only the TTY mode's start on
    /// a real seat says so; without it no session, and no test, finds that bus by itself.
    pub(crate) fn on_seat(&mut self) {
        self.on_seat = true;
    }

    /// Publishes the D-Bus faces of `session` and watches logind (`app::portal`,
    /// `app::sleep`, `app::locker`), then starts the supervised services as clients of the
    /// socket `socket` (see [`Self::start_services_now`]): at once without koke-dbus, else
    /// once the faces' names are taken (or found taken; at once without faces) or after
    /// [`PORTAL_READY_DEADLINE`], so that what the services start finds the names before the
    /// portal is activated (design 6.4). The main loop never waits for D-Bus.
    pub(crate) fn start_services<D: 'static>(
        &mut self,
        handle: &LoopHandle<'static, D>,
        runtime: RuntimeOf<D>,
        startup: &[StartupEntry],
        socket: &str,
        session: SessionKind,
    ) {
        let session_bus = std::env::var_os(SESSION_BUS_ENV);
        let system_bus = portal::system_bus(std::env::var_os(SYSTEM_BUS_ENV), self.on_seat);
        let addresses = BusAddresses {
            session: session_bus.as_deref(),
            system: system_bus.as_deref(),
        };
        let remote = screencast::pipewire_remote(
            std::env::var_os(PIPEWIRE_REMOTE_ENV).as_deref(),
            std::env::var_os("XDG_RUNTIME_DIR").as_deref(),
            session,
        );
        let settings = self.state.config();
        let casts = remote.is_some()
            && settings
                .portal
                .mutter
                .unwrap_or(session == SessionKind::Own);
        if let Some(remote) = remote.filter(|_| casts) {
            self.state.serve_casts(Box::new(PipeWireStreams::new(
                remote,
                koke_pipewire::ClientConfig::Default,
            )));
        }
        let settings = self.state.config();
        let Some(config) = portal::dbus_config(
            &settings.portal,
            settings.power.logind,
            session,
            addresses,
            self.state.serves_casts(),
        ) else {
            self.start_services_now(handle, runtime, startup, socket);
            return;
        };
        self.waiting_services = Some(WaitingServices {
            startup: startup.to_vec(),
            socket: socket.to_owned(),
        });
        if let Err(e) = self.publish_portal(handle, runtime, config) {
            tracing::warn!(%e, "the D-Bus faces are not published");
            self.start_waiting_services(handle, runtime);
        }
    }

    /// Starts koke-dbus with `config`, its messages answered by the main loop, and the
    /// deadline of the services that wait for it.
    fn publish_portal<D: 'static>(
        &mut self,
        handle: &LoopHandle<'static, D>,
        runtime: RuntimeOf<D>,
        config: DbusConfig,
    ) -> Result<(), PortalStartError> {
        let (sender, channel) = calloop::channel::channel();
        let loop_handle = handle.clone();
        let messages = handle
            .insert_source(channel, move |event, _, data| {
                if let calloop::channel::Event::Msg(message) = event {
                    runtime(data).portal_message(&loop_handle, runtime, message);
                }
            })
            .map_err(|e| PortalStartError::EventLoop(e.error))?;
        let events = sender.clone();
        let sleeps = sender.clone();
        let backend = Arc::new(PortalBackend::new(sender));
        let (shortcuts, keys) = GlobalShortcuts::new(Arc::clone(&backend) as Arc<_>);
        let started = DbusService::start_with_shortcuts(
            config,
            backend,
            shortcuts,
            move |event| {
                let _ = events.send(PortalMessage::Event(event));
            },
            move |sleep| {
                let _ = sleeps.send(PortalMessage::Sleep(sleep));
            },
        );
        let (service, mutter) = match started {
            Ok(started) => started,
            Err(e) => {
                handle.remove(messages);
                return Err(PortalStartError::Dbus(e));
            }
        };
        self.state.link_portal(mutter);
        self.state.link_shortcuts(keys);
        let loop_handle = handle.clone();
        let deadline = handle
            .insert_source(
                Timer::from_duration(PORTAL_READY_DEADLINE),
                move |_, _, data| {
                    let rt = runtime(data);
                    if let Some(portal) = &mut rt.portal {
                        portal.deadline = None;
                    }
                    if rt.waiting_services.is_some() {
                        tracing::warn!(
                            deadline = ?PORTAL_READY_DEADLINE,
                            "the D-Bus faces are not ready; the services start"
                        );
                        rt.start_waiting_services(&loop_handle, runtime);
                    }
                    TimeoutAction::Drop
                },
            )
            .map_err(|e| tracing::warn!(error = %e.error, "no deadline for the D-Bus faces"))
            .ok();
        self.portal = Some(PortalFaces {
            service,
            messages,
            deadline,
        });
        Ok(())
    }

    /// Handles a message of the D-Bus thread: answers a question, or starts the services
    /// that waited once the faces are ready.
    fn portal_message<D: 'static>(
        &mut self,
        handle: &LoopHandle<'static, D>,
        runtime: RuntimeOf<D>,
        message: PortalMessage,
    ) {
        match message {
            PortalMessage::Query(query) => {
                self.state.answer_portal(query);
                self.watch_casts(handle, runtime);
                self.watch_ei(handle, runtime);
            }
            PortalMessage::Event(DbusEvent::Ready) => {
                if let Some(token) = self.portal.as_mut().and_then(|p| p.deadline.take()) {
                    handle.remove(token);
                }
                // The portals start again with these faces and this environment (P7).
                if let Some(imported) = &mut self.imported {
                    imported.restart_portals();
                }
                self.start_waiting_services(handle, runtime);
            }
            PortalMessage::Event(DbusEvent::NameLost(name)) => {
                tracing::debug!(name, "a D-Bus face is not published");
            }
            PortalMessage::Event(DbusEvent::LockAsked) => self.state.ask_lock(LockReason::Logind),
            PortalMessage::Event(DbusEvent::UnlockAsked) => self.state.unlock_asked(),
            // Its limits are the idle timer's (`follow_session`).
            PortalMessage::Event(DbusEvent::Panicked) => self.state.end_portal_sessions(),
            PortalMessage::Sleep(SleepEvent::Preparing(delay)) => {
                self.state.prepare_for_sleep(delay);
            }
            PortalMessage::Sleep(SleepEvent::Resumed) => self.state.resumed_from_sleep(),
        }
    }

    /// Watches a new PipeWire connection of the screen casts: when it has work, it runs and
    /// the casts follow their streams; a broken connection is no longer watched.
    fn watch_casts<D: 'static>(&mut self, handle: &LoopHandle<'static, D>, runtime: RuntimeOf<D>) {
        let Some(fd) = self.state.take_cast_watch() else {
            return;
        };
        if let Some(token) = self.pipewire.take() {
            handle.remove(token);
        }
        let source = Generic::new(fd, Interest::READ, Mode::Level);
        let inserted = handle.insert_source(source, move |_, _, data| {
            let rt = runtime(data);
            if rt.state.dispatch_casts() {
                Ok(PostAction::Continue)
            } else {
                rt.pipewire = None;
                Ok(PostAction::Remove)
            }
        });
        match inserted {
            Ok(token) => self.pipewire = Some(token),
            Err(e) => tracing::warn!(error = %e.error, "PipeWire is not watched: no screen cast"),
        }
    }

    /// Watches the new EI connections of the remote desktop and input capture sessions; one
    /// that is over is no longer watched (its session's end shuts its socket down).
    fn watch_ei<D: 'static>(&mut self, handle: &LoopHandle<'static, D>, runtime: RuntimeOf<D>) {
        for (id, fd) in self.state.take_ei_watches() {
            let source = Generic::new(fd, Interest::READ, Mode::Level);
            let inserted = handle.insert_source(source, move |_, _, data| {
                Ok(if runtime(data).state.dispatch_ei(id) {
                    PostAction::Continue
                } else {
                    PostAction::Remove
                })
            });
            if let Err(e) = inserted {
                tracing::warn!(error = %e.error, "an EI connection cannot be watched: its session ends");
                self.state.lose_ei(id);
            }
        }
    }

    /// The backend carried out the outputs' power: `settled` when no output is still turning
    /// off and no flip is pending. A sleep waiting for that may come (`app::sleep`).
    pub(crate) fn settle_sleep(&mut self, settled: bool) {
        self.state.settle_sleep(settled);
    }

    /// Starts the services that waited for the D-Bus faces, if they still wait.
    fn start_waiting_services<D: 'static>(
        &mut self,
        handle: &LoopHandle<'static, D>,
        runtime: RuntimeOf<D>,
    ) {
        if let Some(waiting) = self.waiting_services.take() {
            self.start_services_now(handle, runtime, &waiting.startup, &waiting.socket);
        }
    }

    /// Starts the supervised services as clients of the socket `socket`: the `[[startup]]`
    /// entries of the config (M2 A8), each through the listening socket, the policy host of
    /// `[policy] host` (W2), with its channel as `KOKE_POLICY_FD`, started again after each
    /// failure, the satellite of the X display (D8), started by the first connection to
    /// it, and the input method of `[ime]` (I5), last, once the X display it connects to
    /// at its start is served, unless another process owns fcitx5's bus name. The programs
    /// of bindings ([`Self::start_program`]) go through the same [`ServiceLoop`].
    fn start_services_now<D: 'static>(
        &mut self,
        handle: &LoopHandle<'static, D>,
        runtime: RuntimeOf<D>,
        startup: &[StartupEntry],
        socket: &str,
    ) {
        let env = self.client_env(socket);
        self.services = Some(Services::new(env));
        let services = ServiceLoop::new(handle.clone(), runtime);
        for (n, entry) in startup.iter().enumerate() {
            let spec = ServiceSpec {
                argv: entry.argv.clone(),
                restart: entry.restart,
                link: ServiceLink::Display,
                sockets: Vec::new(),
                check: None,
                vars: Vec::new(),
                restart_vars: Vec::new(),
                exit: plain_exit,
            };
            if let Err(e) = services.add(self, ServiceId::Startup(n), spec) {
                tracing::warn!(%e, "cannot add a startup entry");
            }
        }
        if let Some(spec) =
            Self::policy_host_service(&self.state.config().policy, &self.dirs, socket)
            && let Err(e) = services.add(self, ServiceId::PolicyHost, spec)
        {
            tracing::warn!(%e, "cannot add the policy host");
        }
        let satellite = self.x_sockets.as_ref().map(|sockets| {
            xwayland::satellite_service(&self.state.config().xwayland.command, sockets)
        });
        match satellite {
            Some(Ok(spec)) => {
                if let Err(e) = services.add(self, ServiceId::Satellite, spec) {
                    tracing::warn!(%e, "cannot add the X display's satellite");
                }
            }
            Some(Err(e)) => tracing::warn!(%e, "cannot add the X display's satellite"),
            None => {}
        }
        if let Some(spec) = ime_service::service(&self.state.config().ime, Box::new(Busctl))
            && let Err(e) = services.add(self, ServiceId::InputMethod, spec)
        {
            tracing::warn!(%e, "cannot add the input method");
        }
    }

    /// The policy host of `[policy]` (`app::policy_host`) as a service of the session of the
    /// socket `socket`, with its channel as `KOKE_POLICY_FD` and its places in its
    /// environment; none when the session runs no policy process (said when `[policy]` asks
    /// for one it cannot run). Only a source build without an explicit `[policy] path` gets
    /// the default source copied into `policy/` first (K2's defaults).
    fn policy_host_service(
        config: &PolicyConfig,
        dirs: &Dirs,
        socket: &str,
    ) -> Option<ServiceSpec> {
        let host = match policy_host(config, dirs, socket.as_ref()) {
            Ok(host) => host?,
            Err(e) => {
                tracing::warn!(%e, "no policy process runs; FloatingPolicy decides");
                return None;
            }
        };
        if host.builds_source && config.path.is_none() {
            defaults::copy_defaults(dirs, &[SOURCE_DIR]);
        } else if !host.builds_source && host.source == PolicySource::Directory {
            tracing::info!(
                "the policy host builds no source: the session lacks a configuration, state or cache \
                 directory (--config-dir alone); it runs its built-in policy"
            );
        }
        Some(ServiceSpec {
            argv: host.argv,
            restart: RestartMode::Eager,
            link: ServiceLink::Channel { env: POLICY_FD_ENV },
            sockets: Vec::new(),
            check: None,
            vars: host.vars,
            restart_vars: host.restart_vars,
            exit: host_exit,
        })
    }

    /// The environment of the clients of the socket `socket`: the host's allowed variables,
    /// with the cursor kokeWM draws (`XCURSOR_THEME`, `XCURSOR_SIZE`) and the X display
    /// (`DISPLAY`), if there is one.
    fn client_env(&self, socket: &str) -> ClientEnv {
        let mut env = ClientEnv::from_host(std::env::vars_os(), socket.as_ref());
        let cursor = self.state.cursor_settings();
        env.set("XCURSOR_THEME", &cursor.theme);
        env.set("XCURSOR_SIZE", cursor.size.to_string());
        if let Some(sockets) = &self.x_sockets {
            env.set("DISPLAY", xwayland::display_name(sockets));
        }
        env
    }

    /// Restarts the supervised service `svc`, as the input method's binding (`app::actions`)
    /// and kokectl (`ime restart`, `policy restart`) ask: see [`ServiceLoop::restart`].
    /// Unknown before the session listens, and for a service the session does not run.
    pub(crate) fn restart_service<D: 'static>(
        &mut self,
        handle: &LoopHandle<'static, D>,
        runtime: RuntimeOf<D>,
        svc: ServiceId,
    ) -> Result<(), RestartError> {
        ServiceLoop::new(handle.clone(), runtime).restart(self, svc)
    }

    /// Starts `argv` once as a client of the session, as a binding asks (`app::actions`): see
    /// [`ServiceLoop::start_program`].
    pub(crate) fn start_program<D: 'static>(
        &mut self,
        handle: &LoopHandle<'static, D>,
        runtime: RuntimeOf<D>,
        argv: &[String],
    ) {
        ServiceLoop::new(handle.clone(), runtime).start_program(self, argv);
    }

    /// Starts `argv` as the bell's command: see [`ServiceLoop::start_bell_command`].
    pub(crate) fn start_bell_command<D: 'static>(
        &mut self,
        handle: &LoopHandle<'static, D>,
        runtime: RuntimeOf<D>,
        argv: &[String],
    ) {
        ServiceLoop::new(handle.clone(), runtime).start_bell_command(self, argv);
    }

    /// Reaps the started clients that exited (on SIGCHLD), and the services' processes whose
    /// exits could not be watched ([`Services::reap_unwatched`]).
    pub(crate) fn reap_clients(&mut self) {
        self.launcher.reap();
        if let Some(services) = self.services.as_mut() {
            services.reap_unwatched();
        }
    }

    /// True once a client connected or was started, and now none runs and no Wayland client
    /// is connected but kokeWM's helpers: the supervised services (the input method, the
    /// satellite, the `[[startup]]` entries and the clients they started)
    /// (`--exit-when-clients-exit`).
    pub(crate) fn clients_are_gone(&self) -> bool {
        self.had_clients
            && !self.launcher.has_live_clients()
            && self.census.snapshot().count(CLIENTS) == self.helper_clients()
    }

    /// How many connected Wayland clients are kokeWM's helpers: the services' own
    /// connections (the input method's) and the clients whose processes are the services'
    /// ([`Services::serves`]: their running instances and their process groups).
    fn helper_clients(&self) -> u64 {
        let backend = self.display.handle().backend_handle();
        let own = self
            .service_clients
            .iter()
            .filter(|client| backend.get_client_data((*client).clone()).is_ok())
            .count();
        // The backend is locked while it lists the clients: their credentials are read after.
        let mut connected = Vec::new();
        backend.with_all_clients(|client| connected.push(client));
        let served = connected
            .into_iter()
            .filter(|client| self.is_service_client(client.clone()))
            .count();
        u64::try_from(own + served).unwrap_or(u64::MAX)
    }

    /// The service whose running instance is the peer of `stream`, if one is.
    fn service_of_peer(&self, stream: &UnixStream) -> Option<ServiceId> {
        let services = self.services.as_ref()?;
        let peer = rustix::net::sockopt::socket_peercred(stream).ok()?;
        services.service_of(Pid::from_raw(peer.pid.as_raw_nonzero().get()))
    }

    /// Whether the peer of `stream` is a program the user's session starts with: a process a
    /// service started ([`Services::has_started`]) that connects as the session starts.
    fn is_of_login(&self, stream: &UnixStream) -> bool {
        let peer = rustix::net::sockopt::socket_peercred(stream);
        let services = self.services.as_ref();
        self.state.is_login()
            && services.zip(peer.ok()).is_some_and(|(services, peer)| {
                services.has_started(Pid::from_raw(peer.pid.as_raw_nonzero().get()))
            })
    }

    /// Whether the process of `client` is one of the services' ([`Services::serves`]).
    fn is_service_client(&self, client: ClientId) -> bool {
        let Some(services) = &self.services else {
            return false;
        };
        self.display
            .handle()
            .backend_handle()
            .get_client_credentials(client)
            .is_ok_and(|credentials| services.serves(Pid::from_raw(credentials.pid)))
    }

    /// Handles what dispatch deferred: lets agents connect, or no longer, as `[agent] control`
    /// now says ([`ClientSockets::follow_agent_control`]), tries the dmabuf imports with the
    /// renderer, registers the fence waits (and lets go at once of a client ended as one of its waits
    /// cannot be registered: G1c-sync-7), and serves the sandboxes' listening sockets made
    /// (`app::security_context`); then the decorations' texts and images go up
    /// (`State::run_ui_paint`). Call after every loop iteration. `DeviceLost` if an import
    /// check met a lost device: the check waits for the next device (m5b-plan 4.10), and the
    /// caller takes the device as lost.
    pub(crate) fn process_deferred<D: AppData + 'static>(
        &mut self,
        handle: &LoopHandle<'static, D>,
        runtime: RuntimeOf<D>,
    ) -> Result<(), GpuError> {
        let control = self.agent_control();
        if let Some(sockets) = &mut self.sockets {
            sockets.follow_agent_control(handle, control, &mut self.state);
        }
        let deferred = self.state.take_deferred();
        let processed = process_deferred(deferred, &mut self.vk, &self.display.handle(), handle);
        clean_up_ended(&mut self.display, &mut self.state, processed.ended);
        let lost = !processed.unanswered.is_empty();
        self.state.defer_dmabuf_imports(processed.unanswered);
        self.queue_ghost_snapshots();
        let contexts = self.state.take_security_contexts();
        security_context::serve(contexts, handle, move |data, stream, sandbox| {
            if let Err(e) = runtime(data).insert_sandboxed_client(stream, sandbox) {
                tracing::warn!(%e, "cannot accept a sandboxed client");
            }
        });
        if lost {
            return Err(GpuError::DeviceLost);
        }
        // The decorations' texts and images, once a loop before the frames (m6-plan 4.2).
        self.state.run_ui_paint(&mut self.vk);
        self.state.run_sky(&mut self.vk);
        if self.state.agent_ui.typography.poll() {
            self.state.redraw_scanout();
        }
        self.state.agent_follow_face();
        Ok(())
    }

    /// Adds a client of a sandbox's listening socket (`app::security_context`); the exit
    /// ends it, and it counts as a client for `--exit-when-clients-exit`.
    fn insert_sandboxed_client(
        &mut self,
        stream: UnixStream,
        sandbox: ClientSandbox,
    ) -> Result<(), InsertClientError> {
        let of_login = self.is_of_login(&stream);
        let client = (self.state).insert_sandboxed_client(stream, sandbox, of_login)?;
        self.track_client(client.id);
        self.had_clients = true;
        Ok(())
    }

    /// Queues on the renderer the copies of the snapshots seeded since the last call (the
    /// ghosts', the crossfades'), before any submission (`app::windows::closing`), and gives
    /// fx their snapshots; under the session lock or while every output is dark, cancels
    /// every copy no submission recorded ([`queue_snapshots`]).
    fn queue_ghost_snapshots(&mut self) {
        queue_snapshots(&mut self.state, &mut self.vk);
    }

    /// The scene of output `id`'s frame for `target` (`State::scene_without_captures`), with the
    /// windows' layers its crossfades sample drawn and named for the frame, the layers that its
    /// windows bent as one image sample (m4-plan E5: their raw layers; m6-plan U9: their bent
    /// layers, with their UI decorations), at the output's scale, and the thumbnails of an overview
    /// mode there resolved (`app::thumbnails`: drawn for the frame's submission where their windows
    /// changed; let go once no mode shows), and the windows' UI decorations' pieces made
    /// (`State::paint_ui_decorations`, their glasses drawn with the table `glasses` tells: the
    /// render state that draws the frame, its scene's table at its render epoch, read here so that
    /// no backend passes another; J-5350); then a declared mode's picture gate on the pictures it
    /// resolved (`State::declared_pictures_gate`: a window whose card has none is drawn whole in
    /// place; K6), and last the captures the frame carries, which are not shown what its pictures
    /// show of what is hidden from them (`State::ride_captures`). The names of the outputs that
    /// went go (they would hold their layers' images until a rebuild).
    pub(crate) fn scene_at(
        &mut self,
        id: OutputId,
        target: MonoTime,
        glasses: &(impl OutputGlasses + ?Sized),
    ) -> SceneSnapshot {
        #[cfg(all(test, feature = "gpu-tests"))]
        std::thread::sleep(self.scene_cost);
        // What an earlier output's submission of the loop dropped (a bent window's layer, a
        // thumbnail), before this frame asks for it (judgment-log 144.7).
        self.follow_dropped_draws();
        let state = &self.state;
        self.frame_layers
            .retain(|output, _| state.output_frame(*output).is_some());
        let mut scene = self.state.scene_without_captures(id, target);
        // The cards' pieces too (judgment-log 142), before the fills are queued: review
        // finding 7.
        let cards =
            self.state
                .paint_ui_decorations(id, &self.vk, &mut scene, Some(target), glasses);
        // G6: the shader fills' redraws this frame asked for, before the layers below sample
        // them and the frame's submission draws them.
        self.state.queue_ui_fills(id, &mut self.vk);
        let names = self.frame_layers.entry(id).or_default();
        sample_crossfade_layers(
            &mut self.state,
            &mut self.vk,
            &mut self.layers,
            names,
            id,
            &mut scene,
        );
        if let Some(frame) = self.state.output_frame(id) {
            self.layers.attach_bent(&mut self.vk, &mut scene, &frame);
            self.layers
                .attach(&mut self.vk, &mut scene, frame.scale(), &cards);
            self.state.scene_layers_attached(id, &scene);
        }
        prepare_overview(
            &mut self.state,
            &mut self.vk,
            &mut self.layers,
            &mut self.thumbnails,
            id,
            &mut scene,
            &cards,
        );
        // K6's picture gate on the frame's own pictures (D3 of judgment-log 142.1).
        self.state.declared_pictures_gate(id, &mut scene, target);
        (self.overlays).attach(&mut self.state, &mut self.vk, id, &mut scene, target);
        // Past every other image of the frame: the pool's room is theirs first.
        self.state.draw_ghost_masks(&mut self.vk, &mut scene);
        self.state.ride_captures(id, &mut scene);
        scene
    }

    /// Draws the frames of the captures' offscreens that are due (a toplevel's, from the
    /// window's raw layer, or a share of its frame from its share's decorated layer with the
    /// pieces `State::share_dressing` makes once a loop for each window and scale; the
    /// cursor's own image; ADR-010 decision 5), one submission each, then one waiting window
    /// shot, the State's pick (the shares go first: `shots`; judgment-log 149.8). A layer's draw
    /// that an earlier job's submission dropped is drawn again by the next job that asks for
    /// the layer, and what the shares' and the shots' texts asked goes to the text worker after
    /// them (judgment-log 144.7). First, once a window shot was read back, the pool takes back
    /// what its layer and its capture held (the caches swept, the pool maintained), rather than
    /// at the next idle maintenance. Returns, for each submission, its point and the client
    /// buffers it samples, which the backend keeps alive until the GPU completes it; and those
    /// of the offscreen draws the submissions so far recorded
    /// ([`Runtime::take_offscreen_inputs`]).
    pub(crate) fn draw_offscreen_captures(&mut self) -> Vec<(GpuPoint, Vec<Buffer>)> {
        if self.state.take_window_shot_read_back() {
            self.vk.sweep_caches();
            let now = self.clock.now();
            let maintained =
                maintain_offscreen(&mut self.state, &mut self.vk, &mut self.thumbnails, now);
            if let Err(e) = maintained {
                tracing::warn!(%e, "taking a window shot's offscreen images back failed");
            }
        }
        self.offscreens.sweep();
        self.redacted.sweep(self.clock.now());
        self.offscreens
            .follow_frame_shares(&self.state.frame_shares());
        self.layers.sweep();
        self.follow_dropped_draws();
        // The pieces the shares of windows' frames are dressed in, made once a loop for each
        // window and scale (judgment-log 144.3).
        let mut shares = SharePieces::default();
        let vk = &self.vk;
        let jobs = self.state.offscreen_captures(&mut |state, window, scale| {
            state.share_hides_texts(&mut shares, window, scale, vk)
        });
        let shots = self.state.window_shot_jobs();
        if jobs.is_empty() && shots.is_empty() {
            return self.take_offscreen_inputs();
        }
        let mut holds = Vec::with_capacity(jobs.len());
        let mut skipped = false;
        for job in jobs {
            self.follow_dropped_draws();
            let dressing = job.frame.map(|frame| {
                self.state
                    .share_dressing(&mut shares, frame.window, job.scale, &self.vk)
            });
            let fallback_radii = match (&dressing, &job.frame) {
                (Some(Ok(pieces)), _) => pieces.client_radii(),
                (Some(Err(_)), Some(frame)) => {
                    self.state.share_client_radii(frame.window, job.scale)
                }
                _ => crate::elements::effect::Radii::SQUARE,
            };
            match self.offscreens.draw(
                &mut self.vk,
                &mut self.layers,
                job,
                dressing,
                fallback_radii,
            ) {
                // The first submission records the snapshot copies queued (CP-M4-4 R2-6).
                Ok(Some(work)) => {
                    self.state.effects_snapshots_recorded(work.point, None);
                    holds.push((work.point, work.client_buffers));
                }
                Ok(None) => skipped = true,
                Err(e) => {
                    tracing::warn!(error = %e.error, "drawing a capture's offscreen failed");
                    if let Some(point) = e.hold_point(self.last_submitted()) {
                        holds.push((point, e.client_buffers));
                    }
                }
            }
        }
        if !shots.is_empty() {
            self.draw_window_shots(shots, &mut holds);
        }
        // Imports during an attempt that submitted nothing may have staged uploads, and a
        // window's layer may wait for a submission.
        if skipped {
            self.flush_uploads();
        }
        // What the last job's submission (or the flush) dropped, before the next loop's frames.
        self.follow_dropped_draws();
        // What the shares' and the shots' texts asked after the loop's exchange (no later loop
        // may come for a hidden window's share: judgment-log 144.7).
        self.state.send_ui_text_requests();
        holds.extend(self.take_offscreen_inputs());
        holds
    }

    /// Draws the captures of output `id` that are not shown all of `snapshot`, which the output
    /// drew as `drawn_as` says: once for each audience something is hidden from (ADR-045). No
    /// work at all when there is none. Returns what
    /// [`draw_offscreen_captures`](Self::draw_offscreen_captures) does. The captures of a draw
    /// that failed are drawn again: with the next frame if the GPU was busy, else after a
    /// while.
    pub(crate) fn draw_redacted_captures(
        &mut self,
        id: OutputId,
        drawn_as: DrawnAs,
        snapshot: &SceneSnapshot,
    ) -> Vec<(GpuPoint, Vec<Buffer>)> {
        // The output's frame found the device lost: the recovery comes, and the captures ask
        // again.
        if self.completed().is_err() {
            return Vec::new();
        }
        let mut holds = Vec::with_capacity(snapshot.redacted.len());
        let mut skipped = false;
        for captures in &snapshot.redacted {
            let now = self.clock.now();
            let drawn = (self.redacted).draw(&mut self.vk, (id, drawn_as), snapshot, captures, now);
            if drawn.is_ok() {
                self.state.redacted_captures_drawn(id, captures.audience);
            }
            match drawn {
                Ok(Some(work)) => {
                    self.state.effects_snapshots_recorded(work.point, None);
                    holds.push((work.point, work.client_buffers));
                }
                Ok(None) => skipped = true,
                Err(e) => {
                    let error = e.error.with_causes();
                    if is_gpu_busy(&e.error)
                        || !self.state.redacted_captures_failed(id, captures.audience)
                    {
                        tracing::debug!(%error, "{REDACTED_NOT_DRAWN}");
                    } else {
                        tracing::warn!(%error, "{REDACTED_NOT_DRAWN}");
                    }
                    if let Some(point) = e.hold_point(self.last_submitted()) {
                        holds.push((point, e.client_buffers));
                    }
                }
            }
        }
        // As for the offscreens: imports may have staged uploads without a submission.
        if skipped {
            self.flush_uploads();
        }
        holds
    }

    /// Lets go of the scenes [`draw_redacted_captures`](Self::draw_redacted_captures) keeps:
    /// the next captures that need one draw it anew.
    pub(crate) fn let_go_of_redacted_scenes(&mut self) {
        self.redacted.clear();
    }

    /// The offscreen draws koke-render dropped since the last call (a submission could not
    /// record them, or what they sample): the layers, the ghosts' snapshots and the thumbnails
    /// they drew show nothing known, and are drawn again (or given up) when next asked for.
    fn follow_dropped_draws(&mut self) {
        let dropped = self.vk.take_dropped_draws();
        if dropped.is_empty() {
            return;
        }
        self.layers.dropped(&dropped);
        self.state.offscreen_dropped(&dropped);
        self.thumbnails.dropped(&dropped);
        self.overlays.dropped(&dropped);
    }

    /// Whether it keeps the decorated layer of `window`'s shares at `scale` (judgment-log
    /// 144.3).
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn holds_shared_layer(
        &self,
        window: &smithay::desktop::Window,
        scale: koke_geom::Scale120,
    ) -> bool {
        self.layers.holds_shared(window, scale)
    }

    /// Whether it keeps a layer of a screenshot of `window` at `scale` (judgment-log 149.5:
    /// none outlives its shot's draw step).
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn holds_shot_layer(
        &self,
        window: &smithay::desktop::Window,
        scale: koke_geom::Scale120,
    ) -> bool {
        self.layers.holds_shot(window, scale)
    }

    /// How many layers' contents the window layers count (a shot's while it is drawn).
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn shot_layers_shown(&self) -> usize {
        self.layers.shown_len()
    }

    /// The pool bytes a window shot's admission leaves free for the live window streams.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn shot_stream_reserve(&self) -> u64 {
        self.stream_reserve()
    }

    /// What of `window`'s surfaces the thumbnail of its card at `scale` shows (its decorated
    /// layer's content count), if an overview keeps one.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn card_thumbnail_content(
        &self,
        window: &smithay::desktop::Window,
        scale: koke_geom::Scale120,
    ) -> Option<u64> {
        self.thumbnails.decorated_content(window, scale)
    }

    /// The client buffers that the offscreen draws (layers and snapshots) the submissions
    /// so far recorded read, with the point to hold each until (ADR-003's M4 addendum, 5):
    /// the backend holds them as a frame's, after every submission (an output's frame, a
    /// capture's, a flush), so that none is released before the GPU read it.
    pub(crate) fn take_offscreen_inputs(&mut self) -> Vec<(GpuPoint, Vec<Buffer>)> {
        self.vk.take_submitted_inputs()
    }

    /// Submits the texture uploads that imports staged when no frame follows them (and the
    /// snapshot copies queued, which are that submission's: CP-M4-4 R2-6).
    pub(crate) fn flush_uploads(&mut self) {
        match self.vk.flush_uploads() {
            Ok(Some(point)) => self.state.effects_snapshots_recorded(point, None),
            Ok(None) => {}
            Err(e) => tracing::warn!(%e, "submitting texture uploads failed"),
        }
    }

    /// Sends what is queued for the clients, after giving the pointer to what the commits the
    /// iteration's frames let go put under it (`State::settle_pointer`: before the next
    /// iteration's input), bringing up to date what they are shown of the windows and the
    /// outputs (`State::refresh_published`), letting go of the policy's images past their
    /// budget (once a loop: `State::trim_policy_images`) and telling the policy of the shaders
    /// its checks refused (`State::follow_policy_shaders`).
    pub(crate) fn flush_clients(&mut self) {
        self.state.settle_pointer();
        self.state.follow_policy_shaders();
        self.state.follow_shader_pipelines(&mut self.vk);
        self.state.trim_policy_images();
        self.state
            .probe_hdr_casts(|size| self.vk.supports_hdr_capture(size));
        self.state.refresh_published();
        if let Err(e) = self.display.flush_clients() {
            tracing::debug!(%e, "cannot flush the clients");
        }
    }

    /// Keeps the client buffers of a frame alive until the GPU completes `point`, and lets
    /// go of them once it has. `lost` is called if the GPU fails later; an error now is
    /// returned.
    pub(crate) fn hold_until<D: 'static>(
        &mut self,
        point: GpuPoint,
        buffers: Vec<Buffer>,
        handle: &LoopHandle<'static, D>,
        runtime: RuntimeOf<D>,
        lost: GpuLost<D>,
    ) -> Result<(), GpuError> {
        self.completions.hold_until(
            point,
            buffers,
            handle,
            move |data| &mut runtime(data).completions,
            lost,
        )
    }

    /// The point of the device's latest submission: a render error may come after a
    /// frame's submit, so what it sampled is held until then.
    pub(crate) fn last_submitted(&self) -> GpuPoint {
        self.completions.last_submitted()
    }

    /// The GPU time of each pass of the frame submitted as `point` (m3-plan Z3). Never
    /// blocks.
    pub(crate) fn frame_times(&self, point: GpuPoint) -> koke_render::FrameTimes {
        self.vk.frame_times(point)
    }

    /// The point up to which the device has completed its submissions.
    pub(crate) fn completed(&self) -> Result<GpuPoint, GpuError> {
        self.completions.completed()
    }

    /// When the loop first saw the device complete `point` (J-2201): the frame's GPU time
    /// from its submission, its wait in the queue included, ends there. `None` if not seen
    /// yet (or too long ago).
    pub(crate) fn seen_done(&self, point: GpuPoint) -> Option<MonoTime> {
        self.completions.seen_done(point)
    }

    /// Lets go of the client buffers of completed frames and destroys what the GPU is done
    /// with.
    pub(crate) fn retire(&mut self) -> Result<(), GpuError> {
        self.completions.retire()
    }

    /// Step 1 of a device rebuild (ADR-021, z2-rebuild plan 3.2): marks the device lost and
    /// waits until its work is finished, or proves that the kernel finished or cancelled it
    /// (waiting [`LOST_RETIRE_WAIT`] at most for a loss the driver reported). On an error
    /// nothing was dropped.
    pub(crate) fn begin_rebuild(&mut self) -> Result<LostGpu<GpuDevice>, RecoveryError> {
        let gpu = self.vk.gpu().clone();
        gpu.mark_lost();
        // The captures drawn on the lost device fail, and let go of what they read back; the
        // offscreens are the lost device's (the next frames draw new ones whole). So are the
        // ghosts' snapshots: the ghosts end. The decorations' glasses blur again on the new
        // device by themselves: its backdrops do not hold their blurs (J-4861).
        self.state.capture_device_lost();
        self.state.end_ghosts();
        self.offscreens.clear();
        self.redacted.clear();
        self.layers.new_generation();
        self.frame_layers.clear();
        self.thumbnails.clear();
        self.overlays.clear();
        let outcome = gpu
            .discard_deferred(LOST_RETIRE_WAIT)
            .map_err(RecoveryError::Quiesce)?;
        Ok(LostGpu {
            epoch: gpu.epoch(),
            timeline_from: gpu.last_submitted(),
            outcome,
            submit_failed: gpu.submit_failed(),
            remains: gpu,
        })
    }

    /// Step 2 of a device rebuild: removes the lost device's completion sources from the
    /// loop of `handle`, and drops the frames' holds of client buffers (kokeWM's copies only:
    /// Smithay keeps each surface's current buffer, which the next device samples).
    pub(crate) fn detach_old_timeline<D>(&mut self, handle: &LoopHandle<'static, D>) {
        self.completions.detach_old_timeline(handle);
    }

    /// Whether `new` renders and samples the formats the current renderer does, and its
    /// start-up check of the client formats gave the same table (ADR-029 decision 38): the
    /// dmabuf global, the scanout chains and the host buffers were chosen from them.
    pub(crate) fn keeps_formats(&self, new: &VkRenderer) -> bool {
        new.formats().same_as(self.vk.formats())
    }

    /// Steps 5 and 6 of a device rebuild: installs `new` in place of the lost renderer, which
    /// is retired (its Smithay context with it), watches the new timeline, and requires that
    /// the lost device is gone (`OldDeviceRetained`, with the census logged, if something
    /// still holds it).
    pub(crate) fn finish_rebuild(
        &mut self,
        new: VkRenderer,
        lost: LostGpu<GpuDevice>,
    ) -> Result<Installed, RecoveryError> {
        let timeline = new.gpu().clone();
        std::mem::replace(&mut self.vk, new).retire();
        self.state.set_seed_context(self.vk.seed_context());
        drop(self.completions.replace_timeline(timeline));
        let retained = lost.remains.destroy().is_err();
        let snapshot = self.census.snapshot();
        let devices = snapshot.count(koke_gpu::census_keys::DEVICES);
        if retained {
            let census: Vec<String> = snapshot
                .iter()
                .filter(|(key, _)| {
                    key.name().starts_with("gpu.") || key.name().starts_with("vk_smithay.")
                })
                .map(|(key, tally)| format!("{}={}", key.name(), tally.count))
                .collect();
            tracing::error!(devices, ?census, "the lost GPU device is still held");
            return Err(RecoveryError::OldDeviceRetained { devices });
        }
        self.abandon_virtual_flips();
        Ok(Installed { devices })
    }

    /// The idle maintenance, in this order:
    ///
    /// 1. sweeps the captures' offscreens, the pictures of the overlays that are gone, the
    ///    windows' layers, the overviews' thumbnails and the renderer's caches
    ///    ([`sweep_pictures`]: giving the offscreen images whose handles are gone back to its
    ///    pool; ADR-005's M4 addendum), the client textures' imports no frame used lately, and
    ///    the clients' dmabufs;
    /// 2. samples the open fds for the fd pressure (`app::fd_pressure`) and follows the
    ///    sample: a client the pressure sheds is ended (no_memory) and dispatched, which cleans
    ///    it up at once (C6-3 of judgment-log 145);
    /// 3. paces the trees of the orphaned subsurfaces by the fallback, each once (every live
    ///    orphan is registered), and wakes the fallback if a surface in one asks something of
    ///    it (`State::pace_waiting_orphans`: C6-5b, G1c-fc-c-1, W7C-R2-1);
    /// 4. the GPU's steps, which may fail (the steps above come first: judgment-log 135.7):
    ///    the pool's maintenance, which takes back and lets go of its images, then one frame
    ///    of each output that shows an overview mode if the pool gave back images its
    ///    pictures waited for ([`maintain_offscreen`]: F2b-a-1 of the m8 R2 review); the
    ///    retirement; and what completed told to the heavy effects' trials;
    /// 5. logs the census curve's line when one is due, with the clients holding the most
    ///    dmabufs (`app::dmabuf::holders`), after the sweep, so that what died is not counted.
    ///
    /// It is also what notices completions when neither a completion fence nor a poll could
    /// be set up.
    fn maintain(&mut self) -> Result<(), GpuError> {
        self.offscreens.sweep();
        self.overlays.sweep(&self.state);
        self.redacted.sweep(self.clock.now());
        sweep_pictures(
            &self.state,
            &mut self.vk,
            &mut self.layers,
            &mut self.thumbnails,
        );
        // The client textures' imports no frame used lately, and the dmabufs' census (Note 5
        // of the M6 notes).
        self.vk.maintain_imports(self.clock.now());
        self.state.sweep_dmabuf_buffers(self.clock.now());
        if let Some(sample) = self.fd_sampler.sample(self.clock.now()) {
            follow_sample(&mut self.display, &mut self.state, sample);
        }
        self.state.pace_waiting_orphans();
        maintain_offscreen(
            &mut self.state,
            &mut self.vk,
            &mut self.thumbnails,
            self.clock.now(),
        )?;
        self.completions.retire()?;
        // The heavy effects' trials due are proven (ADR-027 decision 13).
        let completed = self.completions.completed()?;
        self.state.effects_completed(completed, self.clock.now());
        if let Some(point) = self.curve.due(self.clock.now()) {
            point.log(&self.census.snapshot(), ProcessUsage::of_self());
            self.state.log_dmabuf_holders();
        }
        Ok(())
    }

    /// The raw layer of `window` at `scale`, drawn again if it changed (tests only; the
    /// captures ask for it as they draw).
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(super) fn window_layer_for_test(
        &mut self,
        window: &smithay::desktop::Window,
        scale: koke_geom::Scale120,
    ) -> Option<super::window_layers::WindowLayer> {
        self.layers
            .layer(&mut self.vk, window, scale)
            .expect("the window's layer")
    }

    /// How many raw layers the runtime keeps (tests only).
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(super) fn window_layers_kept(&self) -> usize {
        self.layers.len()
    }

    /// The idle maintenance, now.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(super) fn maintain_for_test(&mut self) -> Result<(), GpuError> {
        self.maintain()
    }

    /// The census curve's next line is due now, as in a session up for its interval
    /// (however long the machine has been up).
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(super) fn make_census_line_due(&mut self) {
        let now = self.clock.now();
        self.curve = CensusCurve::due_at(now, now);
    }

    /// Logs the census curve's line at the exit, before anything is closed: the session as
    /// it ended, after the idle maintenance as the interval lines are. A failed maintenance
    /// is the exit's to report (it waits for the GPU).
    fn log_census_at_exit(&mut self) {
        if let Err(e) = self.maintain() {
            tracing::debug!(%e, "the maintenance before the exit's census line failed");
        }
        let point = self.curve.at_exit(self.clock.now());
        point.log(&self.census.snapshot(), ProcessUsage::of_self());
        self.state.log_dmabuf_holders();
    }

    /// Wakes the loop when the decoration workers have answers for `State::run_ui_paint`.
    pub(crate) fn insert_ui_wakes<D: 'static>(
        &mut self,
        handle: &LoopHandle<'static, D>,
    ) -> Result<(), LaunchError> {
        let wake = crate::app::ui::text_cache::worker::loop_wake(handle)
            .map_err(LaunchErrorKind::EventLoop)?;
        self.state.agent_ui.typography.set_wake(wake.clone());
        self.state.set_sky_wake(wake.clone());
        self.state.ui_paint.set_wake(wake);
        let (ping, source) = calloop::ping::make_ping()
            .map_err(|e| LaunchErrorKind::EventLoop(calloop::Error::IoError(e)))?;
        handle
            .insert_source(source, |(), (), _| {})
            .map_err(|e| LaunchErrorKind::EventLoop(e.error))?;
        let theme = self.state.config().icons.theme.clone();
        match crate::icons::worker::IconWorker::spawn(theme, ping.clone()) {
            Ok(worker) => self.state.ui_paint.icons.set_worker(worker, ping),
            Err(error) => tracing::warn!(%error, "cannot start the app icon worker"),
        }
        Ok(())
    }

    /// Wakes the loop of `handle` when a screenshot's writer answered (m6-s11 2.1's
    /// s11-screenshot): a quiet loop ends the pick its picture answered, and logs the
    /// picture, at once (`State::follow_screenshots` at the loop's end), not at the next
    /// input or maintenance.
    pub(crate) fn insert_screenshot_wake<D: 'static>(
        &mut self,
        handle: &LoopHandle<'static, D>,
    ) -> Result<(), LaunchError> {
        let wake = crate::app::ui::text_cache::worker::loop_wake(handle)
            .map_err(LaunchErrorKind::EventLoop)?;
        self.state.set_screenshot_wake(wake);
        Ok(())
    }

    /// Wakes the loop of `handle` when a check of the policy's shaders answered: a quiet loop
    /// tells the host of a refusal at once (`State::follow_policy_shaders` at the loop's
    /// end), not at the next input or maintenance.
    pub(crate) fn insert_shader_wake<D: 'static>(
        &mut self,
        handle: &LoopHandle<'static, D>,
    ) -> Result<(), LaunchError> {
        let wake = crate::app::ui::text_cache::worker::loop_wake(handle)
            .map_err(LaunchErrorKind::EventLoop)?;
        self.state.set_policy_shader_wake(wake);
        Ok(())
    }

    /// Runs the idle maintenance every [`MAINTAIN_INTERVAL`] (the census curve's lines with
    /// it); `lost` is called if the GPU fails.
    pub(crate) fn insert_maintain_timer<D: 'static>(
        handle: &LoopHandle<'static, D>,
        runtime: RuntimeOf<D>,
        lost: GpuLost<D>,
    ) -> Result<(), LaunchError> {
        handle
            .insert_source(
                Timer::from_duration(MAINTAIN_INTERVAL),
                move |_, _, data| {
                    if let Err(e) = runtime(data).maintain() {
                        lost(data, e);
                    }
                    TimeoutAction::ToDuration(MAINTAIN_INTERVAL)
                },
            )
            .map_err(|e| LaunchErrorKind::EventLoop(e.error))?;
        Ok(())
    }

    /// The session stops in order (SIGTERM, SIGINT or SIGHUP, the exit binding: `SessionStop`'s
    /// [`Stop::Requested`](super::stop::Stop::Requested)): once the exit found the GPU done
    /// with every submission, the trials no shown frame used end without quarantining their
    /// effects ([`State::effects_end_in_order`]; J-7562 widened, the user's question B5 as its
    /// recommendation settles it, source A). A crash, a kill or a device loss leaves them.
    pub(crate) fn stops_in_order(&mut self) {
        self.in_order = true;
    }

    /// Ends the session of the loop data `data`, however it stopped, in the order its
    /// checks need:
    ///
    /// 0. runs the idle maintenance (which may end a client the fd pressure sheds) and logs
    ///    the census curve's exit line ([`Self::log_census_at_exit`]);
    /// 1. stops accepting clients and IPC connections (removing the IPC socket and the X
    ///    display's files), sends SIGTERM to the started clients (the `--run` clients, the
    ///    programs and the services, which no longer start again), ends the graphical session
    ///    and undoes the environment's import, and closes and cleans up every Wayland
    ///    connection;
    /// 2. `dispatch_once` runs the loop once (a zero timeout), so that the sources acting
    ///    for the clients (fence waits) see their departure and end;
    /// 3. ends the ghosts and crossfades (the windows the exit closed seeded snapshots no
    ///    frame copies), waits for the GPU and lets go of the client buffers of the frames it
    ///    completed (of them all if it timed out or failed, which is reported and ends the
    ///    waits for it), then checks the client-scoped census;
    /// 4. `into_runtime` takes the runtime out of `data`, dropping the rest: the backend's
    ///    outputs and presenters;
    /// 5. ends the trials no shown frame used when the session stops in order and the GPU
    ///    finished ([`Self::stops_in_order`]), checks the output-scoped census, destroys the
    ///    device and counts the validation messages;
    /// 6. waits for the services' process groups to end, kills what is left once their grace
    ///    is over, and reaps them ([`EndingGroups::settle`], B5-03).
    ///
    /// `handle` is the loop's, which the listening socket's source is removed from.
    pub(crate) fn exit<D>(
        mut data: D,
        runtime: RuntimeOf<D>,
        handle: &LoopHandle<'static, D>,
        dispatch_once: impl FnOnce(&mut D),
        into_runtime: impl FnOnce(D) -> Runtime,
    ) -> ExitChecks {
        runtime(&mut data).log_census_at_exit();
        runtime(&mut data).state.end_session_restore();
        let terminated = runtime(&mut data).close_clients(handle);
        dispatch_once(&mut data);
        let (gpu, clients) = runtime(&mut data).clients_closed();
        into_runtime(data).finish(terminated, gpu, clients)
    }

    /// Exit step 1. Returns how many started client groups were sent SIGTERM.
    fn close_clients<D>(&mut self, handle: &LoopHandle<'static, D>) -> usize {
        if let Some(sockets) = self.sockets.take() {
            sockets.close(handle);
        }
        self.waiting_services = None;
        // First, so that the faces close them.
        self.state.end_portal_sessions();
        if let Some(token) = self.pipewire.take() {
            handle.remove(token);
        }
        if let Some(PortalFaces {
            service,
            messages,
            deadline,
        }) = self.portal.take()
        {
            handle.remove(messages);
            if let Some(token) = deadline {
                handle.remove(token);
            }
            drop(service);
        }
        let ending = self
            .services
            .as_mut()
            .map(|services| services.shut_down(handle));
        let services = ending.as_ref().map_or(0, EndingGroups::sent);
        self.ending = ending;
        let terminated = services + self.launcher.terminate_all();
        self.x_sockets = None;
        if let Some(imported) = self.imported.take()
            && let Err(e) = imported.restore()
        {
            tracing::warn!(%e, "cannot undo the environment's import");
        }
        let backend = self.display.handle().backend_handle();
        let mut connected = Vec::new();
        backend.with_all_clients(|client| connected.push(client));
        for client in &connected {
            backend.kill_client(client.clone(), DisconnectReason::ConnectionClosed);
        }
        // A killed client stays in the display, with its resources, until a dispatch cleans
        // it up; a dispatch of all clients does that only when one has an event, which a
        // quiet client has not. Dispatching each one does it (and fails, as the client is
        // killed), including those killed earlier outside dispatch, which the backend no
        // longer lists.
        let tracked = self.clients.take();
        let known: HashSet<&ClientId> = tracked.iter().collect();
        connected.retain(|client| !known.contains(client));
        for client in tracked.into_iter().chain(connected) {
            let _ = self
                .display
                .backend()
                .dispatch_single_client(&mut self.state, client);
        }
        self.flush_clients();
        terminated
    }

    /// Exit step 3: lets go of the client buffers once the GPU has completed their frames,
    /// then checks that the client-scoped census is zero. Returns, with the check, why the
    /// GPU did not finish, if it did not.
    fn clients_closed(&mut self) -> (Result<(), SettleError>, Result<(), CensusCheckFailed>) {
        // The windows the exit closed seeded ghosts that no frame will copy or draw: their
        // seeds, which read the clients' buffers, go with the ghosts.
        self.state.end_ghosts();
        // The pending offscreen draws are recorded now, or cancelled below if they cannot
        // be: their client buffers are let go before the census (ADR-003's M4 addendum, 5).
        self.flush_uploads();
        let gpu = self
            .completions
            .let_go_at_exit(&self.clock, EXIT_GPU_TIMEOUT);
        // As the frames' holds: the GPU completed them, or is no longer waited for.
        drop(self.vk.take_submitted_inputs());
        self.vk.cancel_offscreen_draws();
        self.layers.clear();
        self.thumbnails.clear();
        self.overlays.clear();
        self.offscreens.sweep();
        self.redacted.clear();
        self.vk.sweep_caches();
        let gpu = gpu.and_then(|()| self.completions.settle(&self.clock, EXIT_GPU_TIMEOUT));
        self.state.let_go_of_client_dmabufs_at_exit();
        (gpu, check_clients_gone(&self.census.snapshot()))
    }

    /// A lost device never completes the work its objects wait for: they are destroyed now,
    /// as the device's destruction would destroy them, so that the exit's census sees the
    /// outputs gone (a loss that ended the session).
    fn discard_lost_work(&self) {
        let gpu = self.vk.gpu();
        gpu.mark_lost();
        match gpu.discard_deferred(LOST_RETIRE_WAIT) {
            Ok(outcome) => tracing::debug!(?outcome, "destroyed what the lost GPU held"),
            Err(e) => tracing::warn!(%e, "cannot destroy what the lost GPU held"),
        }
    }

    /// Exit step 5, with the results of steps 1 and 3.
    fn finish(
        mut self,
        clients_terminated: usize,
        gpu: Result<(), SettleError>,
        clients: Result<(), CensusCheckFailed>,
    ) -> ExitChecks {
        self.drop_virtual_heads();
        self.offscreens.clear();
        self.redacted.clear();
        self.layers.clear();
        self.thumbnails.clear();
        self.overlays.clear();
        self.state.let_go_of_ui_textures();
        self.vk.sweep_caches();
        let gpu = gpu.and_then(|()| self.completions.settle(&self.clock, EXIT_GPU_TIMEOUT));
        if matches!(gpu, Err(SettleError::Failed(GpuError::DeviceLost))) {
            self.discard_lost_work();
        }
        if self.in_order && gpu.is_ok() {
            self.state.effects_end_in_order();
        }
        let outputs = check_outputs_gone(&self.census.snapshot());
        let diagnostics = self.vk.gpu().diagnostics();
        let device = self.vk.gpu().clone();
        let ending = self.ending.take();
        drop(self);
        // The runtime held every other handle: whatever still holds the device leaked.
        let device_kept = device.destroy().is_err();
        // Last: a service that ignores its SIGTERM holds up the end of the process only, once
        // the outputs and the device are let go.
        if let Some(ending) = ending {
            ending.settle();
        }
        ExitChecks {
            gpu: gpu.err(),
            census: clients.err().into_iter().chain(outputs.err()).collect(),
            validation_errors: diagnostics.error_count(),
            clients_terminated,
            device_kept,
        }
    }
}

impl ServiceHost for Runtime {
    fn services(&mut self) -> Option<&mut Services> {
        self.services.as_mut()
    }

    fn add_service_client(
        &mut self,
        stream: UnixStream,
        caps: ClientCaps,
    ) -> Result<OwnedFd, InsertClientError> {
        let client = self.state.insert_client_with(stream, caps)?;
        let backend = self.display.handle().backend_handle();
        self.service_clients.add(client.id.clone(), |client| {
            backend.get_client_data(client.clone()).is_ok()
        });
        self.track_client(client.id);
        Ok(client.departure)
    }

    /// The policy host's channel is the policy's connection.
    fn add_service_channel(
        &mut self,
        svc: ServiceId,
        stream: UnixStream,
    ) -> Result<ChannelId, ChannelError> {
        match svc {
            ServiceId::PolicyHost => self
                .state
                .connect_policy(stream)
                .map(|ConnectionId(id)| ChannelId(id))
                .map_err(|e| ChannelError::Refused(Box::new(e))),
            other => Err(ChannelError::NoChannel(other)),
        }
    }

    fn service_channel_ready(
        &mut self,
        svc: ServiceId,
        ChannelId(id): ChannelId,
        ready: ChannelReady,
    ) -> bool {
        if svc != ServiceId::PolicyHost {
            return false;
        }
        match ready {
            ChannelReady::Read => self.state.policy_readable(ConnectionId(id)),
            ChannelReady::Write => self.state.policy_writable(ConnectionId(id)),
        }
    }

    fn close_service_channel(&mut self, svc: ServiceId, ChannelId(id): ChannelId) {
        if svc == ServiceId::PolicyHost {
            self.state.close_policy(ConnectionId(id));
        }
    }

    /// The policy's declarations go back to kokeWM's own once the policy host is given up
    /// on (ADR-022 decision 15).
    fn service_given_up(&mut self, svc: ServiceId) {
        if svc == ServiceId::PolicyHost {
            self.state.policy_given_up();
        }
    }
}

/// Why the D-Bus faces could not be published.
#[derive(Debug, thiserror::Error)]
enum PortalStartError {
    #[error("cannot add the D-Bus thread's messages to the event loop")]
    EventLoop(#[source] calloop::Error),
    #[error(transparent)]
    Dbus(DbusError),
}

/// Queues on `vk` the copies of the snapshots `state` seeded since the last call, before any
/// submission (`app::windows::closing`), and gives `state` their snapshots; a closing window's
/// ghost dressed in its decoration gets its image composed from its snapshot and the
/// decoration, drawn after every copy of the loop is queued (a composition does not take a
/// later copy's room), with the decoration's glasses; or the snapshot with them if the
/// decoration draws nothing in an image, or alone if the image cannot be had (judgment-log 139:
/// `decorated::seeds_imaged`). Under
/// the session lock (no snapshot pass runs under the lock, m4-plan 4.8) or while every output
/// is dark (no frame would record them, CP-M4-3 Q3-1), the ghosts and crossfades end and every
/// copy no submission recorded is cancelled, letting go of the client buffers it read.
pub(crate) fn queue_snapshots(state: &mut State, vk: &mut VkRenderer) {
    let seeds = state.take_snapshot_seeds();
    if !state.may_snapshot() {
        state.end_ghosts();
        vk.cancel_snapshots();
        return;
    }
    let told = &*state;
    let images = decorated::seeds_imaged(
        vk,
        seeds,
        |vk, what, seed| match vk.queue_snapshot(seed) {
            Ok(Some(snapshot)) => Some(snapshot),
            Ok(None) => {
                told.seed_lost(what);
                None
            }
            Err(e) => {
                tracing::warn!(%e, "cannot copy a window's or panel's last contents");
                None
            }
        },
        decorated::draw,
    );
    for image in images {
        // A crossfade's seed holds its window's client box only to be drawn through its
        // corners (a declared effect's: a user's shader may draw it, UB4-2's rest).
        let SeedFor { image: what, of } = image.what;
        let (what, snapshot, clip) = match (what, image.image, image.clip) {
            (ImageFor::Crossfade(crossfade, src), Some(snapshot), Some(clip)) => {
                let old = decorated::masked_old_contents(snapshot, src, clip, |s, c| {
                    decorated::masked(vk, s, c)
                });
                (
                    ImageFor::Crossfade(crossfade, old.src),
                    Some(old.image),
                    old.clip,
                )
            }
            (what, snapshot, clip) => (what, snapshot, clip),
        };
        let what = SeedFor { image: what, of };
        state.give_snapshot(what, snapshot, image.glasses, clip);
    }
}

/// The idle maintenance's sweep of the pictures the frames keep, then of `vk`'s caches, which
/// gives the pool back the offscreen images whose handles are gone: the windows' layers of gone
/// windows and those not asked for during the period (`WindowLayers::sweep`,
/// `WindowLayers::forget_unused`), and the overviews' thumbnails while no mode shows on any
/// output of `state` (`Thumbnails::maintain`: no frame lets go of them once the last output went
/// with its mode, F2b-a-6 of the m8 R2 review).
pub(crate) fn sweep_pictures(
    state: &State,
    vk: &mut VkRenderer,
    layers: &mut WindowLayers,
    thumbnails: &mut Thumbnails,
) {
    layers.sweep();
    layers.forget_unused();
    thumbnails.maintain(state.overview_modes_show());
    vk.sweep_caches();
}

/// The offscreen pool's maintenance at `now` (`VkRenderer::maintain_offscreen`), and then, if
/// the pool took back images that an overview's pictures waited for since the pool refused them
/// (`Thumbnails::take_pool_wait`), one frame of each output that shows an overview mode
/// (F2b-a-1 of the m8 R2 review): a frame the pool refused asks for none, so that a still
/// overview would show its cards without pictures until something else drew it. A refusal that
/// goes on still spins no frames (J-10798): only images taken back, other than those the
/// overview's own refused turns let go, wake the overview, once (W7C-R3-1); the pool counts
/// those it took in since this last asked, whatever new returns came with them (W7C-R3-2).
/// The caller sweeps the caches first, which gives back every image whose handles are gone, so
/// that the pool's maintenance takes them in.
pub(crate) fn maintain_offscreen(
    state: &mut State,
    vk: &mut VkRenderer,
    thumbnails: &mut Thumbnails,
    now: MonoTime,
) -> Result<(), GpuError> {
    vk.maintain_offscreen(now)?;
    if thumbnails.take_pool_wait(vk.take_offscreen_returned()) {
        state.redraw_overviews();
    }
    Ok(())
}

/// Resolves the thumbnails of the overview mode in `snapshot`, the scene of output `id` of
/// `state` (`app::thumbnails`; a declared mode's too: `app::overview_draw`), the decorated
/// windows' with their cards' pieces in `cards` (`State::paint_ui_decorations` made them for
/// the frame), and tells `state` what it did (the passes of those it drew are the mode's;
/// those still to draw ask for frames); lets go of them all once no mode shows on any output.
pub(crate) fn prepare_overview(
    state: &mut State,
    vk: &mut VkRenderer,
    layers: &mut WindowLayers,
    thumbnails: &mut Thumbnails,
    id: OutputId,
    snapshot: &mut SceneSnapshot,
    cards: &CardDecorations<VkTexture>,
) {
    if let (Some(declared), Some(frame)) = (&mut snapshot.declared, state.output_frame(id)) {
        let resolved = thumbnails.resolve_declared(vk, layers, declared, cards, &frame);
        state.declared_thumbnails_resolved(id, resolved);
        return;
    }
    match (&mut snapshot.overview, state.output_frame(id)) {
        (Some(overview), Some(frame)) => {
            let area = frame.logical_rect().to_f64();
            let resolved = thumbnails.resolve(vk, layers, overview, cards, frame.scale(), &area);
            state.overview_thumbnails_resolved(id, resolved);
        }
        _ if !state.overview_modes_show() => thumbnails.clear(),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{Dirs, Runtime};
    use crate::app::dirs::InstallLayout;
    use crate::config;
    use crate::testkit::log_capture::capture;

    #[test]
    fn only_an_omitted_policy_path_copies_the_default_source() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("config");
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let dirs = Dirs {
            config: Some(dir.clone()),
            state: Some(root.path().join("state")),
            cache: Some(root.path().join("cache")),
            layout: InstallLayout::new(Some(data), Some(root.path().join("lib"))),
            ..Dirs::default()
        };
        let external = root.path().join("external");
        for path in [external.to_str().unwrap(), "custom", "policy"] {
            let config =
                config::parse(&format!("[policy]\nsource = 'policy'\npath = '{path}'")).unwrap();
            let (service, log) =
                capture(|| Runtime::policy_host_service(&config.policy, &dirs, "wayland-1"));
            assert!(service.is_some());
            assert!(log.at_or_above(tracing::Level::INFO).is_empty(), "{log:?}");
            assert!(!dir.exists());
            assert!(!external.exists());
        }

        let config = config::parse("[policy]").unwrap();
        assert!(Runtime::policy_host_service(&config.policy, &dirs, "wayland-1").is_some());
        assert!(dir.join("policy/Default.cs").is_file());
    }
}
