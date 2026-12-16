// SPDX-License-Identifier: GPL-3.0-or-later
//! Requests deferred out of Wayland dispatch: dmabuf import checks, implicit-sync readiness
//! sources (and those of waits that ended before their fences), the clients whose held
//! commits a destroyed surface may let go, and the waits of capture frames for their
//! buffers. `State` depends on neither the loop type nor the renderer; the loop owner
//! processes them after each dispatch.

use std::io;

use calloop::timer::{TimeoutAction, Timer};
use calloop::{LoopHandle, RegistrationToken};
use koke_gpu::ImportFault;
use koke_resource::census::Tracked;
use smithay::backend::allocator::dmabuf::{Dmabuf, WeakDmabuf};
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::{Client, Display, DisplayHandle};
use smithay::wayland::dmabuf::ImportNotifier;

use super::State;
use super::capture::DestWait;
use super::client::{ClientProcess, ClientState};
use super::dmabuf::rejection::{self, DmabufFacts, Rejection};
use super::implicit_sync::FenceWait;

/// Imports a dmabuf on trial (implemented by the renderer and by test fakes).
pub(crate) trait DmabufImporter {
    /// Imports `d`, or rejects it, or says that its device was lost meanwhile.
    fn import(&mut self, d: &Dmabuf) -> Result<(), ImportFailed>;

    /// Forgets every import of `d`, whose wl_buffer was destroyed.
    fn forget(&mut self, d: &WeakDmabuf);
}

/// Gives access to the `State` inside the event loop's data (`NestedApp`, `TtyApp`, the
/// testkit `Fixture`).
pub(crate) trait AppData {
    /// The compositor state.
    fn state_mut(&mut self) -> &mut State;
}

/// Why a dmabuf's import check gave no yes.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ImportFailed {
    /// The importer rejected the dmabuf: whose the failure is, and why.
    #[error("the renderer rejected the dmabuf: {}", .0.error)]
    Rejected(Rejection),
    /// The importer's device was lost during the check, which then says nothing of the
    /// dmabuf: the next device checks it (m5b-plan 4.10).
    #[error("the GPU device was lost during the dmabuf's import check")]
    DeviceLost,
}

/// The requests deferred since the last take.
#[derive(Debug, Default)]
pub(crate) struct Deferred {
    pub(crate) dmabuf_imports: Vec<PendingDmabufImport>,
    /// The dmabufs whose wl_buffers were destroyed, for the importer to forget.
    pub(crate) forgotten_dmabufs: Vec<WeakDmabuf>,
    pub(crate) readiness: Vec<PendingReadiness>,
    /// The clients a destroyed surface of which a fence wait held commits on
    /// (`app::implicit_sync`): once dispatch has let the surface go, its blocker is released,
    /// and their held commits are tried again.
    pub(crate) held_by_destroyed: Vec<ClientId>,
    /// The loop's registrations of the sources of fence waits that ended before their fences
    /// (`app::implicit_sync`: none of the surfaces whose commits waited lives), to remove.
    pub(crate) ended_fence_waits: Vec<RegistrationToken>,
    /// Capture frames waiting for their buffers to be idle (`app::capture`).
    pub(crate) capture_waits: Vec<DestWait>,
}

impl Deferred {
    /// True if nothing was deferred.
    #[cfg(any(test, feature = "testkit"))]
    pub(crate) fn is_empty(&self) -> bool {
        self.dmabuf_imports.is_empty()
            && self.forgotten_dmabufs.is_empty()
            && self.readiness.is_empty()
            && self.held_by_destroyed.is_empty()
            && self.ended_fence_waits.is_empty()
            && self.capture_waits.is_empty()
    }
}

/// A `zwp_linux_buffer_params_v1` create waiting for the import check.
#[derive(Debug)]
pub(crate) struct PendingDmabufImport {
    pub(crate) dmabuf: Dmabuf,
    pub(crate) notifier: ImportNotifier,
    pub(crate) _tracked: Tracked,
}

/// A commit blocked until the client's dmabuf is readable.
#[derive(Debug)]
pub(crate) struct PendingReadiness {
    pub(crate) source: FenceWait,
    /// Tests: the loop refuses to register it, as when kokeWM is out of epoll watches.
    #[cfg(test)]
    pub(crate) refused: bool,
}

impl PendingReadiness {
    /// Registers the wait's source with the loop of `handle`, whose callback releases the
    /// commits it holds; or gives the wait back, with why the loop refused it.
    fn register<D: AppData + 'static>(
        self,
        handle: &LoopHandle<'static, D>,
    ) -> Result<RegistrationToken, (FenceWait, io::Error)> {
        #[cfg(test)]
        if self.refused {
            return Err((self.source, io::Error::from(rustix::io::Errno::NOSPC)));
        }
        handle
            .insert_source(self.source, |release, (), data: &mut D| {
                release.release(data.state_mut());
            })
            .map_err(|e| (e.inserted, io::Error::from(e.error)))
    }
}

impl State {
    /// Takes the deferred requests.
    pub(crate) fn take_deferred(&mut self) -> Deferred {
        std::mem::take(&mut self.deferred)
    }

    /// Defers `imports` again, for the next processing to check (with the next device, after
    /// a loss).
    pub(crate) fn defer_dmabuf_imports(&mut self, imports: Vec<PendingDmabufImport>) {
        self.deferred.dmabuf_imports.extend(imports);
    }

    /// The exit, once every client is closed: the imports still waiting for a device (their
    /// check met a lost one that was not rebuilt) are answered as failed (to clients that are
    /// gone: W8-R1#7), and the clients' dmabufs gone since the last sweep leave the census
    /// before its check (one whose import was rejected had no wl_buffer; G1c-sync-12).
    pub(crate) fn let_go_of_client_dmabufs_at_exit(&mut self) {
        for pending in std::mem::take(&mut self.deferred.dmabuf_imports) {
            pending.notifier.failed();
        }
        self.forget_gone_dmabufs();
    }
}

/// What processing the deferred requests leaves to the loop owner.
#[derive(Debug)]
#[must_use = "the imports a lost device could not check wait for the next device, and the \
              clients ended are to be let go"]
pub(crate) struct Processed {
    /// The imports whose check met a lost device, unanswered: neither the client's creation
    /// fails nor its `create_immed` ends it for a loss of the GPU (m5b-plan 4.10). The loop
    /// owner defers them again ([`State::defer_dmabuf_imports`]) for the next device to
    /// check, and takes the device as lost.
    pub(crate) unanswered: Vec<PendingDmabufImport>,
    /// The clients ended outside dispatch as a fence wait of theirs could not be registered
    /// with the loop: the loop owner lets them go at once ([`clean_up_ended`]).
    pub(crate) ended: Vec<ClientId>,
}

/// The only processing of deferred requests: removes the sources of the fence waits that
/// ended before their fences, forgets the imports of destroyed dmabufs, tries the imports and
/// answers their notifiers, and registers the readiness sources with the loop (their callback
/// clears the blocker). A rejected import is answered by whose fault it
/// is (dog3): the client's (a plane that is not a dma-buf, planes that are not the
/// modifier's) fails its creation, which ends a `create_immed` client (its dmabuf leaves the
/// census at the loop's next idle; the processing wakes the loop once after the batch, however
/// many imports failed: V-OS-2 of chapter 151's CP2 verification); any other (a buffer the renderer cannot use, or cannot
/// import for now) creates the wl_buffer all the same, which the renderer then does not draw
/// or tries again when drawn. Each rejection writes a WARN line once per client and kind
/// (`app::dmabuf::rejection`), with the pid of the client on `display`. A source that cannot
/// be registered ends its client at once and never clears its blocker; the client's other
/// waits go with it at once (those registered are removed, those after it in this processing
/// are not registered), and it is ended once (W8-R1#6). The held commits of
/// the clients a destroyed surface may let go are tried again at the loop's next idle, once
/// dispatch has let the surfaces go. The waits of capture frames are registered too (their
/// callback lets the frame ride); one whose frame is gone already is dropped, and one that
/// cannot be registered fails its frame (at an idle of its own, with a wake of its own: the
/// one wake above is the rejected imports' only).
pub(crate) fn process_deferred<D: AppData + 'static>(
    d: Deferred,
    importer: &mut impl DmabufImporter,
    display: &DisplayHandle,
    handle: &LoopHandle<'static, D>,
) -> Processed {
    for source in d.ended_fence_waits {
        handle.remove(source);
    }
    for d in &d.forgotten_dmabufs {
        importer.forget(d);
    }
    let mut unanswered = Vec::new();
    let mut rejected_by_fault = false;
    for pending in d.dmabuf_imports {
        match importer.import(&pending.dmabuf) {
            Ok(()) => {
                if pending.notifier.successful::<State>().is_err() {
                    tracing::debug!("the client left before its dmabuf import was answered");
                }
            }
            Err(ImportFailed::DeviceLost) => {
                tracing::debug!("a dmabuf import check met a lost device; it waits for the next");
                unanswered.push(pending);
            }
            Err(ImportFailed::Rejected(rejection)) => {
                let client = pending.notifier.client();
                tell(&rejection, &pending.dmabuf, client.as_ref(), display);
                match rejection.fault {
                    ImportFault::Client => {
                        pending.notifier.failed();
                        // Its dmabuf, gone now, made no wl_buffer: the census forgets it.
                        handle.insert_idle(|data| data.state_mut().forget_gone_dmabufs());
                        rejected_by_fault = true;
                    }
                    ImportFault::Unusable | ImportFault::Transient => {
                        if pending.notifier.successful::<State>().is_err() {
                            tracing::debug!("the client left before its dmabuf was answered");
                        }
                    }
                }
            }
        }
    }
    if rejected_by_fault {
        wake(handle);
    }
    let mut ended: Vec<ClientId> = Vec::new();
    for pending in d.readiness {
        let Some(key) = pending.source.key() else {
            continue;
        };
        if ended.contains(key.client()) || !key.pending(display) {
            // A wait that ended before its registration is dropped with its fds unregistered,
            // so a refused registration cannot end its client (CP2's review, CP2R-C1).
            continue;
        }
        match pending.register(handle) {
            Ok(source) => {
                if !key.registered(display, source) {
                    // Its wait ended before it was registered: nothing waits for its fence. A
                    // fallback: the check above already drops such a wait (CP2R-C1).
                    handle.remove(source);
                }
            }
            Err((wait, e)) => {
                for source in key.take_client_sources(display) {
                    handle.remove(source);
                }
                ended.extend(wait.abandon(display, e));
            }
        }
    }
    if !d.held_by_destroyed.is_empty() {
        let clients = d.held_by_destroyed;
        handle.insert_idle(move |data| data.state_mut().retry_held_commits(clients));
        wake(handle);
    }
    for wait in d.capture_waits {
        if wait.is_given_up() {
            continue;
        }
        let id = wait.id();
        let registered = handle.insert_source(wait, |id, (), data: &mut D| {
            data.state_mut().capture_dest_ready(id);
        });
        if let Err(e) = registered {
            tracing::warn!(error = %e.error, "a capture frame cannot wait for its buffer");
            handle.insert_idle(move |data| data.state_mut().capture_dest_unwaitable(id));
            wake(handle);
        }
    }
    Processed { unanswered, ended }
}

/// Lets go at once of each client in `ended`, ended outside dispatch ([`Processed::ended`]):
/// a dispatch of it fails, as it is killed, and cleans it up, with its connection, surfaces,
/// buffers and held commits (G1c-sync-7). A dispatch of all clients reaches a client only on
/// an event of its own, which an ended client that sends nothing never has
/// (`app::fd_pressure::follow_sample` does the same, judgment-log 145, C6-3).
pub(crate) fn clean_up_ended(
    display: &mut Display<State>,
    state: &mut State,
    ended: Vec<ClientId>,
) {
    for client in ended {
        // The client is killed: its dispatch fails, and cleans it up.
        let _ = display.backend().dispatch_single_client(state, client);
    }
}

/// Writes the WARN line of `rejection` of `dmabuf` from `client`, unless the client was told
/// of a rejection of its kind already.
fn tell(rejection: &Rejection, dmabuf: &Dmabuf, client: Option<&Client>, display: &DisplayHandle) {
    let first = client
        .and_then(|c| c.get_data::<ClientState>())
        .is_none_or(|state| state.first_dmabuf_rejection(rejection.kind));
    if first {
        let pid = ClientProcess::of(client, display).pid;
        rejection::warn(rejection, &DmabufFacts::of(dmabuf), pid);
    }
}

#[cfg(test)]
thread_local! {
    /// How many times [`wake`] ran on this thread.
    static WAKES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Makes the loop's next dispatch return at once, so that it runs its idle callbacks: this
/// runs outside dispatch, and the loop would otherwise sleep until its next event.
fn wake<D>(handle: &LoopHandle<'static, D>) {
    #[cfg(test)]
    WAKES.with(|wakes| wakes.set(wakes.get() + 1));
    let timer = handle.insert_source(Timer::immediate(), |_, _, _| TimeoutAction::Drop);
    if let Err(e) = timer {
        tracing::warn!(error = %e.error, "cannot wake the loop; its idle work waits for its next event");
    }
}

#[cfg(all(test, feature = "testkit"))]
mod tests {
    use std::os::fd::AsFd;
    use std::time::Duration;

    use calloop::EventLoop;
    use smithay::backend::allocator::Fourcc;
    use smithay::backend::allocator::dmabuf::Dmabuf;

    use super::{AppData, DmabufImporter, ImportFailed, process_deferred};
    use crate::app::State;
    use crate::app::census_keys::{CLIENTS, FENCE_WAITS};
    use crate::assert_census_eq;
    use crate::testkit::client::{DmabufCreate, DmabufSpec, DmabufSpecPlane, TestClient};
    use crate::testkit::fixture::{Fixture, FixtureError};

    /// The data of a loop of the test's own around a fixture's compositor.
    struct LoopData {
        fixture: Fixture,
    }

    impl AppData for LoopData {
        fn state_mut(&mut self) -> &mut State {
            self.fixture.state_mut()
        }
    }

    struct AcceptAll;

    impl DmabufImporter for AcceptAll {
        fn import(&mut self, _: &Dmabuf) -> Result<(), ImportFailed> {
            Ok(())
        }

        fn forget(&mut self, _: &smithay::backend::allocator::dmabuf::WeakDmabuf) {}
    }

    /// m5b-plan E2 (4.10's YCbCr import stage, at the import check of a client's dmabuf): a
    /// check that meets a lost device says nothing of the buffer, so neither creation fails
    /// (no `failed`, no protocol error for `create_immed`): each is checked again, by the
    /// next device, and answered then.
    #[test]
    fn an_import_check_that_meets_a_lost_device_waits_for_the_next_one() {
        use crate::app::census_keys::PENDING_DMABUF_IMPORTS;
        use crate::testkit::client::BufferState;

        let mut fixture = Fixture::new().expect("a fixture");
        let base = fixture.census();
        let mut client = fixture.connect().expect("a client");
        fixture.lose_dmabuf_imports(2);
        let plane = || {
            let fd = rustix::fs::memfd_create("lost-check", rustix::fs::MemfdFlags::CLOEXEC)
                .expect("a memfd");
            rustix::fs::ftruncate(&fd, crate::testkit::client::DMABUF_PLANE_LEN).expect("its size");
            fd
        };
        let immediate = client
            .create_dmabuf(plane(), DmabufCreate::Immediate)
            .expect("an immediate dmabuf");
        let created = client
            .create_dmabuf(plane(), DmabufCreate::Async)
            .expect("a dmabuf");

        fixture
            .pump_until(&mut [&mut client], |f, clients| {
                clients[0].buffer_state(created) != Some(BufferState::Pending)
                    && f.census().count(PENDING_DMABUF_IMPORTS) == 0
            })
            .expect("no protocol error");

        assert_eq!(client.buffer_state(created), Some(BufferState::Created));
        assert_eq!(client.buffer_state(immediate), Some(BufferState::Created));
        fixture.roundtrip(&mut client).expect("the client is alive");
        fixture.disconnect(client).expect("the client goes");
        fixture.settle(&mut []).expect("settled");
        assert_census_eq!(base, fixture.census());
    }

    /// W8-R1#7 (G1c-sync-12): an import whose check met a lost device waits for the next
    /// device, holding its dmabuf. When the session ends instead (a loss that is not rebuilt),
    /// its client gone, the exit's sweep of the clients' dmabufs (`Runtime::clients_closed`'s)
    /// answers it as failed, so that its dmabuf leaves the census with it.
    #[test]
    fn imports_held_over_a_lost_device_leave_the_exit_census() {
        use crate::app::census_keys::{
            DMABUF_BUFFERS, DMABUF_NEVER_ATTACHED, PENDING_DMABUF_IMPORTS,
        };
        use crate::testkit::client::BufferState;

        let mut fixture = Fixture::new().expect("a fixture");
        let base = fixture.census();
        let mut client = fixture.connect().expect("a client");
        // Every check from now on meets the lost device: no device comes back.
        fixture.lose_dmabuf_imports(u32::MAX);
        let created = client
            .create_dmabuf(memfd_plane("lost-at-exit"), DmabufCreate::Async)
            .expect("a dmabuf");
        fixture
            .pump_until(&mut [&mut client], |f, _| {
                f.census().count(PENDING_DMABUF_IMPORTS) == 1
            })
            .expect("the import waits");
        fixture.roundtrip(&mut client).expect("the client is alive");
        assert_eq!(client.buffer_state(created), Some(BufferState::Pending));
        drop(client);
        // As `Fixture::disconnect` does, a millisecond apart, as a process another test spawns
        // may hold the client's socket until it execs; but pumping until the client is gone,
        // as the import that waits for a device keeps every round busy (no settle ends).
        let gone =
            |f: &Fixture, _: &[&mut TestClient]| f.census().count(CLIENTS) == base.count(CLIENTS);
        let mut attempts = 0;
        loop {
            match fixture.pump_until(&mut [], gone) {
                Ok(()) => break,
                Err(FixtureError::DidNotConverge { .. }) => {}
                Err(e) => panic!("pumping until the client is gone: {e}"),
            }
            attempts += 1;
            assert!(attempts < 5_000, "the client is gone");
            std::thread::sleep(Duration::from_millis(1));
        }
        let held = |f: &Fixture| {
            let census = f.census();
            [
                PENDING_DMABUF_IMPORTS,
                DMABUF_BUFFERS,
                DMABUF_NEVER_ATTACHED,
            ]
            .map(|k| census.count(k))
        };
        assert_eq!(
            held(&fixture),
            [1, 1, 1],
            "the premise: the import still waits"
        );

        fixture.state_mut().let_go_of_client_dmabufs_at_exit();

        assert_eq!(
            held(&fixture),
            [0, 0, 0],
            "the exit let go of the waiting import"
        );
    }

    fn memfd_plane(name: &str) -> rustix::fd::OwnedFd {
        let fd = rustix::fs::memfd_create(name, rustix::fs::MemfdFlags::CLOEXEC).expect("a memfd");
        rustix::fs::ftruncate(&fd, crate::testkit::client::DMABUF_PLANE_LEN).expect("its size");
        fd
    }

    /// dog3 (Google Meet's odd-sized frames ended Firefox): a dmabuf the renderer cannot use,
    /// or cannot import for now, is not the client's fault. Its `create_immed` leaves the
    /// client connected and its `create` makes a wl_buffer, both counted as live buffers.
    #[test]
    fn a_buffer_the_renderer_cannot_use_leaves_its_client_connected() {
        use crate::app::census_keys::DMABUF_BUFFERS;
        use crate::testkit::client::BufferState;
        use koke_gpu::ImportFault;

        for fault in [ImportFault::Unusable, ImportFault::Transient] {
            let mut fixture = Fixture::new().expect("a fixture");
            let base = fixture.census();
            let mut client = fixture.connect().expect("a client");
            fixture.reject_dmabuf_imports_as(Some(fault));
            let immediate = client
                .create_dmabuf(memfd_plane("unusable"), DmabufCreate::Immediate)
                .expect("an immediate dmabuf");
            let created = client
                .create_dmabuf(memfd_plane("unusable"), DmabufCreate::Async)
                .expect("a dmabuf");
            fixture
                .pump_until(&mut [&mut client], |f, clients| {
                    clients[0].buffer_state(created) != Some(BufferState::Pending)
                        && f.census()
                            .count(crate::app::census_keys::PENDING_DMABUF_IMPORTS)
                            == 0
                })
                .unwrap_or_else(|e| panic!("{fault:?}: no protocol error: {e}"));
            fixture.roundtrip(&mut client).expect("the client is alive");

            assert_eq!(
                client.buffer_state(immediate),
                Some(BufferState::Created),
                "{fault:?}"
            );
            assert_eq!(
                client.buffer_state(created),
                Some(BufferState::Created),
                "{fault:?}"
            );
            assert_eq!(fixture.census().count(DMABUF_BUFFERS), 2, "{fault:?}");
            fixture.disconnect(client).expect("the client goes");
            fixture.settle(&mut []).expect("settled");
            assert_census_eq!(base, fixture.census());
        }
    }

    /// A malformed buffer (a plane that is not a dma-buf, planes that are not the
    /// modifier's) is still the client's fault: its `create_immed` ends the client (the
    /// pipe-fd guard of m1a-plan F29), with its WARN line written first.
    #[test]
    fn a_malformed_create_immed_buffer_still_ends_its_client() {
        use crate::testkit::log_capture::capture;
        use koke_gpu::ImportFault;

        let mut fixture = Fixture::new().expect("a fixture");
        let base = fixture.census();
        let mut client = fixture.connect().expect("a client");
        fixture.reject_dmabuf_imports_as(Some(ImportFault::Client));
        client
            .create_dmabuf(memfd_plane("malformed"), DmabufCreate::Immediate)
            .expect("an immediate dmabuf");
        let (ended, log) = capture(|| fixture.settle(&mut [&mut client]));
        assert!(
            matches!(
                ended,
                Err(crate::testkit::fixture::FixtureError::Client(
                    crate::testkit::client::ClientError::Wayland(
                        wayland_client::backend::WaylandError::Protocol(ref e)
                    )
                )) if e.code == 7
            ),
            "invalid_wl_buffer: {ended:?}"
        );
        let lines = log.lines("dmabuf import rejected");
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert_eq!(lines[0].level, tracing::Level::WARN);
        assert_eq!(lines[0].field("fault"), Some("client"));
        drop(client);
        fixture.settle(&mut []).expect("settled");
        assert_census_eq!(base, fixture.census());
    }

    /// Each rejection writes one WARN line per client and kind: the buffer's format,
    /// modifier, size, planes and BOs, the renderer's error and the client's pid, never its
    /// title or app id. The first rejection of a kind writes it at once, the next ones of
    /// that kind from that client write nothing; another kind, or another client, writes its
    /// own line.
    #[test]
    fn a_rejection_is_logged_once_per_client_and_kind() {
        use crate::testkit::log_capture::capture;
        use koke_gpu::ImportFault;

        let mut fixture = Fixture::new().expect("a fixture");
        let mut first = fixture.connect().expect("a client");
        let mut second = fixture.connect().expect("another client");
        let mut lines = Vec::new();
        let mut told = Vec::new();
        let steps = [
            (0, ImportFault::Unusable, DmabufCreate::Immediate),
            (0, ImportFault::Unusable, DmabufCreate::Immediate),
            (0, ImportFault::Unusable, DmabufCreate::Immediate),
            (1, ImportFault::Unusable, DmabufCreate::Immediate),
            (0, ImportFault::Transient, DmabufCreate::Async),
            (0, ImportFault::Transient, DmabufCreate::Async),
            (1, ImportFault::Unusable, DmabufCreate::Async),
        ];
        for (who, fault, how) in steps {
            let client = if who == 0 { &mut first } else { &mut second };
            let ((), log) = capture(|| {
                fixture.reject_dmabuf_imports_as(Some(fault));
                client
                    .create_dmabuf(memfd_plane("logged"), how)
                    .expect("a dmabuf");
                fixture.roundtrip(client).expect("alive");
            });
            let step = log.lines("dmabuf import rejected");
            told.push(
                step.iter()
                    .map(|l| {
                        (
                            l.field("fault").map(str::to_owned),
                            l.field("kind").map(str::to_owned),
                        )
                    })
                    .collect::<Vec<_>>(),
            );
            lines.extend(step.into_iter().cloned());
        }
        let line = |fault: &str, kind: &str| vec![(Some(fault.to_owned()), Some(kind.to_owned()))];
        assert_eq!(
            told,
            [
                line("unusable", "extent"),
                vec![],
                vec![],
                line("unusable", "extent"),
                line("transient", "resources"),
                vec![],
                vec![],
            ],
            "{lines:#?}"
        );
        let own = std::process::id().to_string();
        for line in &lines {
            assert_eq!(line.level, tracing::Level::WARN);
            assert_eq!(line.field("pid"), Some(own.as_str()), "{line:?}");
            assert_eq!(line.field("fourcc"), Some("XR24"));
            assert_eq!(line.field("planes"), Some("1"));
            assert_eq!(line.field("bos"), Some("1"));
            assert_eq!(line.field("error"), Some("rejected by the fixture"));
            let names: Vec<&str> = line.fields.iter().map(|(name, _)| *name).collect();
            assert_eq!(
                names,
                [
                    "pid", "fault", "kind", "answer", "fourcc", "modifier", "size", "planes",
                    "bos", "error"
                ],
                "no title, app id or path"
            );
        }
        drop((first, second));
        fixture.settle(&mut []).expect("settled");
    }

    /// V-OS-2 of chapter 151's CP2 verification: the rejections of a processing that are
    /// their clients' fault wake the loop once, not once each; the census forgets their
    /// dmabufs at the loop's next dispatch, which the wake (an immediate timer) makes return
    /// at once.
    #[test]
    fn client_fault_rejections_wake_the_loop_once() {
        use crate::app::census_keys::DMABUF_BUFFERS;
        use koke_gpu::ImportFault;

        let mut event_loop: EventLoop<'static, LoopData> =
            EventLoop::try_new().expect("an event loop");
        let mut data = LoopData {
            fixture: Fixture::new().expect("a fixture"),
        };
        let base = data.fixture.census().count(DMABUF_BUFFERS);
        let mut client = data.fixture.connect().expect("a client");
        for name in ["first-malformed", "second-malformed"] {
            client
                .create_dmabuf(memfd_plane(name), DmabufCreate::Async)
                .expect("a dmabuf");
        }
        data.fixture
            .dispatch_requests(&client)
            .expect("the creates are dispatched");
        let deferred = data.fixture.state_mut().take_deferred();
        assert_eq!(deferred.dmabuf_imports.len(), 2, "the premise: two checks");
        let display = data.fixture.state().display.clone();
        let before = super::WAKES.with(std::cell::Cell::get);

        let processed = process_deferred(
            deferred,
            &mut RejectAs(ImportFault::Client),
            &display,
            &event_loop.handle(),
        );

        assert!(processed.unanswered.is_empty() && processed.ended.is_empty());
        let woke = super::WAKES.with(std::cell::Cell::get) - before;
        assert_eq!(woke, 1, "one wake for the processing");
        assert_eq!(
            data.fixture.census().count(DMABUF_BUFFERS),
            base + 2,
            "the premise: the census still counts them"
        );
        // No timeout: only the wake makes this dispatch return.
        event_loop
            .dispatch(None, &mut data)
            .expect("the loop dispatches");
        assert_eq!(
            data.fixture.census().count(DMABUF_BUFFERS),
            base,
            "the census forgot them"
        );
        drop(client);
        data.fixture.settle(&mut []).expect("settled");
    }

    /// Rejects every dmabuf as `ImportFault`'s.
    struct RejectAs(koke_gpu::ImportFault);

    impl DmabufImporter for RejectAs {
        fn import(&mut self, _: &Dmabuf) -> Result<(), ImportFailed> {
            Err(ImportFailed::Rejected(
                crate::app::dmabuf::rejection::Rejection {
                    fault: self.0,
                    kind: crate::app::dmabuf::rejection::RejectionKind::Malformed,
                    error: "rejected by the test".into(),
                },
            ))
        }

        fn forget(&mut self, _: &smithay::backend::allocator::dmabuf::WeakDmabuf) {}
    }

    /// A commit whose fence wait cannot be registered is never applied (its buffer may
    /// not be ready), and its client is ended at once by the processing, which hands it to
    /// the loop owner to let go (`clean_up_ended`), not at whatever event wakes the loop
    /// next (the 1 s maintenance timer on an idle session).
    #[test]
    fn a_commit_whose_fence_wait_cannot_be_registered_is_never_applied_and_its_client_is_cut() {
        let mut event_loop: EventLoop<'static, LoopData> =
            EventLoop::try_new().expect("an event loop");
        let mut data = LoopData {
            fixture: Fixture::new().expect("a fixture"),
        };
        let base = data.fixture.census();
        let mut client = data.fixture.connect().expect("a client");
        let toplevel = client.create_toplevel().expect("a toplevel");
        data.fixture.roundtrip(&mut client).expect("a roundtrip");
        // epoll refuses to watch itself, and the loop's epoll is not readable while no
        // source is ready: a plane the wait cannot register. Smithay checks the size of
        // the first plane only when the fd has one (a pipe has none), and a second plane's
        // stride may be 0, which fits the epoll's size of 0.
        let (first, _writer) = rustix::pipe::pipe().expect("a pipe");
        let unwatchable = event_loop
            .as_fd()
            .try_clone_to_owned()
            .expect("a duplicate of the loop's fd");
        let spec = DmabufSpec {
            width: 64,
            height: 48,
            fourcc: Fourcc::Xrgb8888 as u32,
            modifier: 0,
            planes: vec![
                DmabufSpecPlane {
                    fd: first,
                    offset: 0,
                    stride: 256,
                },
                DmabufSpecPlane {
                    fd: unwatchable,
                    offset: 0,
                    stride: 0,
                },
            ],
        };
        let buffer = client
            .create_dmabuf_with(spec, DmabufCreate::Immediate)
            .expect("a dmabuf");
        data.fixture.roundtrip(&mut client).expect("a roundtrip");
        client
            .ack_configure_and_attach_buffer(toplevel, buffer)
            .expect("the buffer commit");
        data.fixture
            .dispatch_requests(&client)
            .expect("the commit is dispatched");
        let deferred = data.fixture.state_mut().take_deferred();
        assert_eq!(
            deferred.readiness.len(),
            1,
            "the commit waits for its plane"
        );
        let (window, _) = data
            .fixture
            .state()
            .windows()
            .iter()
            .next()
            .expect("the toplevel");
        assert!(!data.fixture.state().is_mapped(window));

        let display = data.fixture.state().display.clone();
        let processed = process_deferred(deferred, &mut AcceptAll, &display, &event_loop.handle());
        assert!(processed.unanswered.is_empty());
        assert_eq!(processed.ended.len(), 1, "its client is ended at once");
        event_loop
            .dispatch(Some(Duration::ZERO), &mut data)
            .expect("the loop dispatches");

        assert!(
            !data.fixture.state().is_mapped(window),
            "the commit is not applied"
        );
        assert_eq!(
            data.fixture.census().count(FENCE_WAITS),
            0,
            "the wait is given up"
        );
        // The display lets a killed client go at its next request (a loop owner lets it go
        // at once: `clean_up_ended`).
        client.commit(toplevel).expect("a request");
        data.fixture
            .dispatch_requests(&client)
            .expect("the request is dispatched");
        assert_eq!(
            data.fixture.census().count(CLIENTS),
            0,
            "the client is disconnected"
        );
        drop(client);
        data.fixture.settle(&mut []).expect("settled");
        assert_census_eq!(base, data.fixture.census());
    }
}
