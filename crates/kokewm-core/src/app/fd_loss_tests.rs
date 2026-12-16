// SPDX-License-Identifier: GPL-3.0-or-later
//! What becomes of the file descriptors a client sends while kokeWM is at its open-file limit
//! (judgment-log 135, F4). The kernel then delivers a message's bytes and drops the fds it
//! cannot install (MSG_CTRUNC). wayland-backend 0.3.17 did not look: a request whose fd was
//! dropped waited for one, took the fd of the client's next request that carried one, and
//! every later fd stayed shifted by one (Firefox was ended by Smithay's size check of a
//! shifted dmabuf plane). kokeWM's copy (third_party/wayland-backend) ends that client with
//! `wl_display.error(implementation)` at the drop instead, and a complete request without its
//! fd with `invalid_method`; a client whose event fds were dropped gets a connection error.
//!
//! Every test fills its process's fd table (`testkit::fd_table`) after making its sockets and
//! memfds, so each runs alone in a process of its own (`testkit::own_process`). The server is
//! wayland-backend's own (the one Smithay's wayland-server runs on), with a test interface
//! whose `add` carries an fd as `zwp_linux_buffer_params_v1.add` does; its client writes the
//! wire by hand, so that each test decides the bytes and fds of each `sendmsg`.

use std::io::{IoSlice, IoSliceMut};
use std::mem::MaybeUninit;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex, PoisonError};

use rustix::fs::{MemfdFlags, SeekFrom, ftruncate, memfd_create, seek};
use rustix::io::Errno;
use rustix::net::{
    RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, ReturnFlags, SendAncillaryBuffer,
    SendAncillaryMessage, SendFlags, recvmsg, sendmsg,
};
use smithay::reexports::wayland_server::backend::protocol::{
    Argument, ArgumentType, Interface, Message, MessageDesc,
};
use smithay::reexports::wayland_server::backend::{
    Backend, ClientData, ClientId, DisconnectReason, GlobalHandler, GlobalId, Handle, ObjectData,
    ObjectId,
};

use crate::testkit::fd_table::FullFdTable;
use crate::testkit::own_process::run_alone;

/// The plane of Firefox's buffer that a shifted fd failed: 3840 px of 4 bytes, 2097 rows.
const BIG: u64 = 15_360 * 2097;
/// A smaller buffer of the same client.
const SMALL: u64 = 512 * 512 * 4;
/// What kokeWM's copy tells a client whose fds it could not receive (J-10136).
const FDS_LOST: &str = "the compositor could not receive the file descriptors this client \
                        sent (it is out of file descriptors, or more than 28 were sent at once)";
/// What it tells a client whose request came without its fd (J-10136).
const NO_FD: &str = "fd_loss_test@3.add is missing its file descriptor";
/// What it tells a client that sent more fds than its requests take (judgment-log 145, C6-2).
const FDS_PAST: &str = "this client sent more than 1024 file descriptors that no request has \
                        taken";

fn memfd(name: &str, size: u64) -> OwnedFd {
    let fd = memfd_create(name, MemfdFlags::CLOEXEC).expect("a memfd");
    ftruncate(&fd, size).expect("its size");
    fd
}

/// The size of the file behind `fd` (a seek opens no fd).
fn size_of(fd: BorrowedFd<'_>) -> u64 {
    let size = seek(fd, SeekFrom::End(0)).expect("a seekable fd");
    seek(fd, SeekFrom::Start(0)).expect("back to its start");
    size
}

/// Sends `bytes` with `fds` in one `sendmsg`. An error is the server's end closed.
fn send(socket: &UnixStream, bytes: &[u8], fds: &[BorrowedFd<'_>]) -> Result<(), Errno> {
    let iov = [IoSlice::new(bytes)];
    let mut space = vec![MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(fds.len()))];
    let mut control = SendAncillaryBuffer::new(&mut space);
    if !fds.is_empty() {
        assert!(
            control.push(SendAncillaryMessage::ScmRights(fds)),
            "room for the fds"
        );
    }
    let sent = sendmsg(socket, &iov, &mut control, SendFlags::NOSIGNAL)?;
    assert_eq!(sent, bytes.len(), "the whole message at once");
    Ok(())
}

fn header(object: u32, opcode: u16, len: u16) -> Vec<u8> {
    let mut bytes = object.to_ne_bytes().to_vec();
    bytes.extend_from_slice(&((u32::from(len) << 16) | u32::from(opcode)).to_ne_bytes());
    bytes
}

/// The kernel's part (no wayland-backend): what one `recvmsg` as wayland-backend makes it
/// gives back with a full table, a table with one slot free, and room.
#[test]
fn a_kernel_at_the_limit_delivers_the_bytes_and_drops_the_fds_with_ctrunc() {
    run_alone(
        module_path!(),
        "a_kernel_at_the_limit_delivers_the_bytes_and_drops_the_fds_with_ctrunc",
        || {
            /// Bytes, the sizes of the fds that came, and whether the kernel set MSG_CTRUNC,
            /// for one `recvmsg` with room for 28 fds (wayland-backend's).
            fn receive(socket: &UnixStream) -> (usize, Vec<u64>, bool) {
                let mut buffer = [0u8; 4096];
                let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(28))];
                let mut control = RecvAncillaryBuffer::new(&mut space);
                let mut iov = [IoSliceMut::new(&mut buffer)];
                let flags = RecvFlags::DONTWAIT | RecvFlags::CMSG_CLOEXEC;
                let msg = recvmsg(socket, &mut iov, &mut control, flags).expect("a message");
                let sizes = control
                    .drain()
                    .filter_map(|message| match message {
                        RecvAncillaryMessage::ScmRights(fds) => Some(fds),
                        _ => None,
                    })
                    .flatten()
                    .map(|fd| size_of(fd.as_fd()))
                    .collect();
                (msg.bytes, sizes, msg.flags.contains(ReturnFlags::CTRUNC))
            }
            let (client, server) = UnixStream::pair().expect("a socket pair");
            let (big, small) = (memfd("big", BIG), memfd("small", SMALL));
            let mut table = FullFdTable::fill();

            send(&client, b"8 bytes!", &[big.as_fd()]).expect("sent");
            let full = receive(&server);
            table.free(1);
            send(&client, b"8 bytes!", &[big.as_fd(), small.as_fd()]).expect("sent");
            let one_free = receive(&server);
            drop(table);
            send(&client, b"8 bytes!", &[big.as_fd(), small.as_fd()]).expect("sent");
            let room = receive(&server);

            assert_eq!(
                [full, one_free, room],
                [
                    (8, vec![], true),
                    (8, vec![BIG], true),
                    (8, vec![BIG, SMALL], false)
                ],
                "a full table, one slot free, room"
            );
        },
    );
}

static ADD: &[ArgumentType] = &[ArgumentType::Fd, ArgumentType::Uint];
/// The test interface: `add(fd, uint tag)` carries an fd as zwp_linux_buffer_params_v1.add
/// does; `noop` is any request without one.
static FD_LOSS_TEST: Interface = Interface {
    name: "fd_loss_test",
    version: 1,
    requests: &[
        MessageDesc {
            name: "add",
            signature: ADD,
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[],
        },
        MessageDesc {
            name: "noop",
            signature: &[],
            since: 1,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[],
        },
    ],
    events: &[],
    c_ptr: None,
};
/// The id the client binds `fd_loss_test` at (after wl_display 1 and wl_registry 2).
const TEST_OBJECT: u32 = 3;

/// Why the server ended the client.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Ended {
    Closed,
    Error {
        interface: String,
        code: u32,
        message: String,
    },
}

impl Ended {
    fn display_error(code: u32, message: &str) -> Self {
        Self::Error {
            interface: "wl_display".to_owned(),
            code,
            message: message.to_owned(),
        }
    }
}

/// What the server saw of the client.
#[derive(Default)]
struct Seen {
    /// The `add`s dispatched: their tags, and the sizes of the fds they carried.
    adds: Mutex<Vec<(u32, u64)>>,
    noops: Mutex<usize>,
    ended: Mutex<Option<Ended>>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

struct TestObject(Arc<Seen>);

impl ObjectData<()> for TestObject {
    fn request(
        self: Arc<Self>,
        _: &Handle,
        _: &mut (),
        _: ClientId,
        msg: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData<()>>> {
        match (msg.opcode, &msg.args[..]) {
            (0, [Argument::Fd(fd), Argument::Uint(tag)]) => {
                lock(&self.0.adds).push((*tag, size_of(fd.as_fd())));
            }
            (1, []) => *lock(&self.0.noops) += 1,
            other => panic!("an unknown request {other:?}"),
        }
        None
    }

    fn destroyed(self: Arc<Self>, _: &Handle, _: &mut (), _: ClientId, _: ObjectId) {}
}

struct TestGlobal(Arc<Seen>);

impl GlobalHandler<()> for TestGlobal {
    fn bind(
        self: Arc<Self>,
        _: &Handle,
        _: &mut (),
        _: ClientId,
        _: GlobalId,
        _: ObjectId,
    ) -> Arc<dyn ObjectData<()>> {
        Arc::new(TestObject(self.0.clone()))
    }
}

struct TestClient(Arc<Seen>);

impl ClientData for TestClient {
    fn disconnected(&self, _: ClientId, reason: DisconnectReason) {
        let ended = match reason {
            DisconnectReason::ConnectionClosed => Ended::Closed,
            DisconnectReason::ProtocolError(e) => Ended::Error {
                interface: e.object_interface,
                code: e.code,
                message: e.message,
            },
        };
        *lock(&self.0.ended) = Some(ended);
    }
}

/// A wayland-backend server with the test global, and one client that bound it.
struct Rig {
    backend: Backend<()>,
    seen: Arc<Seen>,
    client: UnixStream,
}

impl Rig {
    fn new() -> Self {
        let (client, server) = UnixStream::pair().expect("a socket pair");
        let seen = Arc::new(Seen::default());
        let backend = Backend::<()>::new().expect("a server");
        let mut handle = backend.handle();
        handle.create_global::<()>(&FD_LOSS_TEST, 1, Arc::new(TestGlobal(seen.clone())));
        handle
            .insert_client(server, Arc::new(TestClient(seen.clone())))
            .expect("the client inserted");
        // wl_display@1.get_registry(new_id 2); wl_registry@2.bind(1, "fd_loss_test", 1, 3).
        let mut bytes = header(1, 1, 12);
        bytes.extend_from_slice(&2u32.to_ne_bytes());
        let name = b"fd_loss_test\0\0\0\0";
        let len = u16::try_from(8 + 4 + 4 + name.len() + 4 + 4).expect("a short request");
        bytes.extend(header(2, 0, len));
        bytes.extend_from_slice(&1u32.to_ne_bytes());
        bytes.extend_from_slice(&13u32.to_ne_bytes());
        bytes.extend_from_slice(name);
        bytes.extend_from_slice(&1u32.to_ne_bytes());
        bytes.extend_from_slice(&TEST_OBJECT.to_ne_bytes());
        send(&client, &bytes, &[]).expect("the bind sent");
        let mut rig = Self {
            backend,
            seen,
            client,
        };
        rig.dispatch();
        assert_eq!(rig.ended(), None, "bound");
        rig
    }

    fn dispatch(&mut self) {
        // A client ended on the way is seen through `ended`.
        let _ = self.backend.dispatch_all_clients(&mut ());
        let _ = self.backend.flush(None);
    }

    fn add(&self, tag: u32, fd: Option<BorrowedFd<'_>>) -> Result<(), Errno> {
        let mut bytes = header(TEST_OBJECT, 0, 12);
        bytes.extend_from_slice(&tag.to_ne_bytes());
        send(&self.client, &bytes, fd.as_slice())
    }

    fn adds(&self) -> Vec<(u32, u64)> {
        lock(&self.seen.adds).clone()
    }

    fn noops(&self) -> usize {
        *lock(&self.seen.noops)
    }

    fn ended(&self) -> Option<Ended> {
        lock(&self.seen.ended).clone()
    }
}

/// J-10136: an `add` whose fd the kernel dropped ends its client at once with
/// `implementation`, and no request ever gets another's fd (0.3.17's `add` 0 waited and took
/// `add` 1's).
#[test]
fn an_add_whose_fd_was_dropped_ends_its_client_and_takes_no_other_fd() {
    run_alone(
        module_path!(),
        "an_add_whose_fd_was_dropped_ends_its_client_and_takes_no_other_fd",
        || {
            let mut rig = Rig::new();
            let (big, small) = (memfd("big", BIG), memfd("small", SMALL));
            let table = FullFdTable::fill();
            rig.add(0, Some(big.as_fd())).expect("sent");
            rig.dispatch();
            let at_the_drop = (rig.adds(), rig.ended());
            drop(table);
            // The server's end is closed by now when the client was ended.
            let _ = rig.add(1, Some(small.as_fd()));
            rig.dispatch();

            assert_eq!(
                (at_the_drop, rig.adds()),
                ((vec![], Some(Ended::display_error(3, FDS_LOST))), vec![]),
                "(at the drop: adds, ended), the adds after"
            );
        },
    );
}

/// J-10136: a complete `add` that came without an fd ends its client with `invalid_method`
/// (0.3.17 waited, and gave it the next `add`'s fd).
#[test]
fn an_add_sent_without_its_fd_ends_its_client_with_invalid_method() {
    run_alone(
        module_path!(),
        "an_add_sent_without_its_fd_ends_its_client_with_invalid_method",
        || {
            let mut rig = Rig::new();
            let small = memfd("small", SMALL);
            rig.add(0, None).expect("sent");
            rig.dispatch();
            let at_once = (rig.adds(), rig.ended());
            let _ = rig.add(1, Some(small.as_fd()));
            rig.dispatch();

            assert_eq!(
                (at_once, rig.adds()),
                ((vec![], Some(Ended::display_error(1, NO_FD))), vec![]),
                "(at once: adds, ended), the adds after"
            );
        },
    );
}

/// J-10136: a client whose fd was dropped is told why at the drop; it is not left waiting
/// until 4 KiB more fill the server's buffer and end it as a closed connection (0.3.17's
/// silent end of 2026-11-16).
#[test]
fn a_client_whose_fd_was_dropped_is_told_at_the_drop() {
    run_alone(
        module_path!(),
        "a_client_whose_fd_was_dropped_is_told_at_the_drop",
        || {
            let mut rig = Rig::new();
            let big = memfd("big", BIG);
            let table = FullFdTable::fill();
            rig.add(0, Some(big.as_fd())).expect("sent");
            rig.dispatch();
            let at_the_drop = rig.ended();
            drop(table);
            let noops: Vec<u8> = (0..600).flat_map(|_| header(TEST_OBJECT, 1, 8)).collect();
            let _ = send(&rig.client, &noops, &[]);
            rig.dispatch();

            let told = Some(Ended::display_error(3, FDS_LOST));
            assert_eq!(
                (at_the_drop, rig.noops(), rig.ended()),
                (told.clone(), 0, told),
                "(ended at the drop, noops dispatched, ended after 4.7 KiB more)"
            );
        },
    );
}

/// Raises the soft open-file limit to `n` fds (the hard one if lower), for a test run alone
/// that receives more fds than a default soft limit holds.
fn room_for(n: u64) {
    use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};
    let limit = getrlimit(Resource::Nofile);
    let soft = limit.maximum.map_or(n, |hard| hard.min(n));
    setrlimit(
        Resource::Nofile,
        Rlimit {
            current: Some(soft),
            maximum: limit.maximum,
        },
    )
    .expect("the soft open-file limit raised");
    assert!(soft >= 2048, "room for the test's fds: {limit:?}");
}

/// C6-2 (judgment-log 145): a client whose sendmsgs carry fds that no request takes (1 byte
/// and 28 fds each, here the bytes of 5 `noop`s) is ended with `no_memory` once more than
/// 1024 of them wait, and they are closed then: the server's fd table does not keep them
/// (0.3.17 queued them without a bound, so one client could fill the compositor's table).
#[test]
fn a_client_whose_fds_no_request_takes_is_ended_past_1024() {
    run_alone(
        module_path!(),
        "a_client_whose_fds_no_request_takes_is_ended_past_1024",
        || {
            room_for(4096);
            let mut rig = Rig::new();
            let small = memfd("small", SMALL);
            let before = crate::app::fd_pressure::open_fds().expect("a count");
            let noops: Vec<u8> = (0..5).flat_map(|_| header(TEST_OBJECT, 1, 8)).collect();
            let fds = [small.as_fd(); 28];
            for byte in noops {
                // The server's end is closed once the client was ended.
                if send(&rig.client, &[byte], &fds).is_err() {
                    break;
                }
                rig.dispatch();
            }
            let after = crate::app::fd_pressure::open_fds().expect("a count");

            // G1c-fd-4 (W8): one fewer exactly, the client's socket: no fd it sent is kept.
            assert_eq!(
                (rig.ended(), rig.noops(), after + 1),
                (Some(Ended::display_error(2, FDS_PAST)), 4, before),
                "(ended, noops dispatched, the server's fds and the client's socket: {before} \
                 -> {after})"
            );
        },
    );
}

/// W4's review (Codex W4C-13): the bound is 1024 exactly: a client whose fds that no request
/// takes reach 1024 (36 sendmsgs of 28 and one of 16) stays, and one fd more ends it.
#[test]
fn a_client_whose_fds_no_request_takes_reach_1024_stays_until_one_more() {
    run_alone(
        module_path!(),
        "a_client_whose_fds_no_request_takes_reach_1024_stays_until_one_more",
        || {
            room_for(4096);
            let mut rig = Rig::new();
            let small = memfd("small", SMALL);
            let mut noops = (0..5).flat_map(|_| header(TEST_OBJECT, 1, 8));
            let mut fds_sent = vec![28; 36];
            fds_sent.extend([16, 1]);
            let mut ended = Vec::new();
            for n in fds_sent {
                let byte = noops.next().expect("a byte of a noop");
                send(&rig.client, &[byte], &vec![small.as_fd(); n]).expect("sent");
                rig.dispatch();
                ended.push(rig.ended());
            }

            assert_eq!(
                (ended[36].clone(), ended[37].clone()),
                (None, Some(Ended::display_error(2, FDS_PAST))),
                "(at 1024, at 1025)"
            );
        },
    );
}

/// G1c-fd-4 (W8): the fd that did arrive with a message the kernel cut (one slot free, an
/// `add` sent with two fds: MSG_CTRUNC) is closed by kokeWM's copy: the client is ended at
/// the cut, no request got an fd, and the table has its free slot back with the client's
/// socket's.
#[test]
fn the_fd_that_arrived_with_a_cut_message_is_closed() {
    run_alone(
        module_path!(),
        "the_fd_that_arrived_with_a_cut_message_is_closed",
        || {
            let mut rig = Rig::new();
            let (big, small) = (memfd("big", BIG), memfd("small", SMALL));
            let mut add = header(TEST_OBJECT, 0, 12);
            add.extend_from_slice(&0u32.to_ne_bytes());
            let mut table = FullFdTable::fill();
            table.free(1);

            send(&rig.client, &add, &[big.as_fd(), small.as_fd()]).expect("sent");
            rig.dispatch();
            let free = crate::app::fd_pressure::soft_limit().expect("a limit")
                - crate::app::fd_pressure::open_fds().expect("a count");
            drop(table);

            assert_eq!(
                (rig.adds(), rig.ended(), free),
                (vec![], Some(Ended::display_error(3, FDS_LOST)), 2),
                "(adds, ended, free slots after the cut)"
            );
        },
    );
}

/// A pin of what stays: with room in the fd table, each `add` gets its own fd.
#[test]
fn with_room_each_add_gets_its_own_fd() {
    run_alone(module_path!(), "with_room_each_add_gets_its_own_fd", || {
        let mut rig = Rig::new();
        let (big, small) = (memfd("big", BIG), memfd("small", SMALL));
        rig.add(0, Some(big.as_fd())).expect("sent");
        rig.add(1, Some(small.as_fd())).expect("sent");
        rig.dispatch();

        assert_eq!(
            (rig.adds(), rig.ended()),
            (vec![(0, BIG), (1, SMALL)], None)
        );
    });
}

/// The client's side (kokeWM's nested backend and the test clients run wayland-backend's rs
/// client): a client whose event fd the kernel dropped gets a connection error, and no event
/// takes another's fd (0.3.17 waited, and gave `wl_keyboard.keymap` the next one's fd). Not
/// with libwayland's client (`wsi-client`).
#[cfg(not(feature = "wsi-client"))]
mod client_side {
    use std::os::fd::AsFd;
    use std::os::unix::net::UnixStream;

    use wayland_client::backend::WaylandError;
    use wayland_client::protocol::{wl_keyboard, wl_registry, wl_seat};
    use wayland_client::{Connection, Dispatch, QueueHandle};

    use super::{BIG, SMALL, header, memfd, send, size_of};
    use crate::testkit::fd_table::FullFdTable;
    use crate::testkit::own_process::run_alone;

    /// The connection's error when the kernel dropped fds it was sent (kokeWM's copy).
    const FDS_LOST_HERE: &str = "the kernel dropped file descriptors of a message (MSG_CTRUNC): \
                                 the receiver is out of file descriptors, or more than 28 were \
                                 sent at once";

    /// The keymaps dispatched: the size each said, and the size of the fd it came with.
    #[derive(Default)]
    struct Keymaps(Vec<(u32, u64)>);

    impl Dispatch<wl_registry::WlRegistry, ()> for Keymaps {
        fn event(
            _: &mut Self,
            _: &wl_registry::WlRegistry,
            _: wl_registry::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }

    impl Dispatch<wl_seat::WlSeat, ()> for Keymaps {
        fn event(
            _: &mut Self,
            _: &wl_seat::WlSeat,
            _: wl_seat::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }

    impl Dispatch<wl_keyboard::WlKeyboard, ()> for Keymaps {
        fn event(
            keymaps: &mut Self,
            _: &wl_keyboard::WlKeyboard,
            event: wl_keyboard::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            if let wl_keyboard::Event::Keymap { fd, size, .. } = event {
                keymaps.0.push((size, size_of(fd.as_fd())));
            }
        }
    }

    /// `wl_keyboard@4.keymap(xkb_v1, fd, size)` without its fd (that goes beside it).
    fn keymap(size: u64) -> Vec<u8> {
        let mut bytes = header(4, 0, 16);
        bytes.extend_from_slice(&1u32.to_ne_bytes());
        bytes.extend_from_slice(&u32::try_from(size).expect("a keymap's size").to_ne_bytes());
        bytes
    }

    /// One read of the connection, its io error as text.
    fn read(connection: &Connection) -> Result<usize, String> {
        connection
            .prepare_read()
            .expect("nothing queued inside")
            .read()
            .map_err(|e| match e {
                WaylandError::Io(e) => e.to_string(),
                WaylandError::Protocol(e) => format!("a protocol error: {e}"),
            })
    }

    #[test]
    fn a_client_whose_event_fd_was_dropped_gets_a_connection_error() {
        run_alone(
            module_path!(),
            "a_client_whose_event_fd_was_dropped_gets_a_connection_error",
            || {
                let (client_end, server_end) = UnixStream::pair().expect("a socket pair");
                let connection = Connection::from_socket(client_end).expect("a connection");
                let mut queue = connection.new_event_queue::<Keymaps>();
                let qh = queue.handle();
                // wl_registry 2, wl_seat 3, wl_keyboard 4: the server end only writes.
                let registry = connection.display().get_registry(&qh, ());
                let seat = registry.bind::<wl_seat::WlSeat, _, _>(1, 1, &qh, ());
                let _keyboard = seat.get_keyboard(&qh, ());
                connection.flush().expect("the requests sent");
                let (big, small) = (memfd("big", BIG), memfd("small", SMALL));
                let mut keymaps = Keymaps::default();
                let table = FullFdTable::fill();

                send(&server_end, &keymap(BIG), &[big.as_fd()]).expect("sent");
                let at_the_drop = read(&connection);
                drop(table);
                send(&server_end, &keymap(SMALL), &[small.as_fd()]).expect("sent");
                let _ = read(&connection);
                let _ = queue.dispatch_pending(&mut keymaps);

                assert_eq!(
                    (at_the_drop, keymaps.0),
                    (Err(FDS_LOST_HERE.to_owned()), vec![]),
                    "(the read at the drop, the keymaps dispatched)"
                );
            },
        );
    }
}

/// Through a compositor (L2).
#[cfg(feature = "testkit")]
mod fixture_tests {
    use wayland_client::backend::WaylandError;

    use super::FDS_LOST;
    use crate::app::census_keys::{CLIENTS, DMABUF_BUFFERS};
    use crate::testkit::client::{ClientError, DMABUF_PLANE_LEN, DmabufCreate};
    use crate::testkit::fd_table::FullFdTable;
    use crate::testkit::fixture::{Fixture, FixtureError};
    use crate::testkit::own_process::run_alone;

    /// J-10136: a client's `zwp_linux_buffer_params_v1.add` whose plane fd the kernel dropped
    /// at kokeWM's limit ends that client alone, told why on its wl_display; another client
    /// goes on, and no dmabuf was made.
    #[test]
    fn a_dmabuf_plane_dropped_at_the_limit_ends_that_client_alone() {
        run_alone(
            module_path!(),
            "a_dmabuf_plane_dropped_at_the_limit_ends_that_client_alone",
            || {
                let mut fixture = Fixture::new().expect("a fixture");
                let mut dropped = fixture.connect().expect("a client");
                let mut other = fixture.connect().expect("a client");
                let plane = rustix::fs::memfd_create("plane", rustix::fs::MemfdFlags::CLOEXEC)
                    .expect("a memfd");
                rustix::fs::ftruncate(&plane, DMABUF_PLANE_LEN).expect("its size");
                dropped
                    .create_dmabuf(plane, DmabufCreate::Immediate)
                    .expect("its requests queued");
                // Sent before the fill: the client's copy of the plane's fd closes at the send,
                // which would give the compositor a slot. The kernel holds the fd in flight.
                dropped.flush().expect("its requests sent");
                let table = FullFdTable::fill();
                let dispatched = fixture.dispatch_requests(&dropped);
                drop(table);
                dispatched.expect("its requests sent and dispatched");

                // A settle sends nothing (a roundtrip's sync would meet the closed end first).
                let ended = match fixture.settle(&mut [&mut dropped]) {
                    Err(FixtureError::Client(ClientError::Wayland(WaylandError::Protocol(e)))) => {
                        Ok((e.object_interface, e.code, e.message))
                    }
                    other => Err(format!("{other:?}")),
                };
                assert_eq!(ended, Ok(("wl_display".to_owned(), 3, FDS_LOST.to_owned())));
                fixture
                    .roundtrip(&mut other)
                    .expect("the other client goes on");
                assert_eq!(fixture.census().count(CLIENTS), 1, "the other alone");
                assert_eq!(fixture.census().count(DMABUF_BUFFERS), 0, "no dmabuf made");
            },
        );
    }
}
