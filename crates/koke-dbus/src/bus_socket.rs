// SPDX-License-Identifier: GPL-3.0-or-later
//! The socket koke-dbus's connections run on (J-6846): a unix stream whose received file
//! descriptors are close-on-exec from the moment they arrive (`MSG_CMSG_CLOEXEC`), so that
//! no process started meanwhile inherits one. zbus's own unix stream receives them without
//! the flag; a child holding logind's delay inhibitor would delay every sleep until it ends.

use std::future::{Future, poll_fn};
use std::io::{self, IoSliceMut};
use std::mem::MaybeUninit;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;

use async_io::Async;
use rustix::net::{RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, recvmsg};
use zbus::connection::socket::{ReadHalf, Socket, Split};
use zbus::fdo::ConnectionCredentials;

/// What a receive gives: the bytes read, and the fds that came with them.
type Received = io::Result<(usize, Vec<OwnedFd>)>;
/// zbus's socket traits are `async_trait`s: their methods return boxed futures.
type Boxed<'f, T> = Pin<Box<dyn Future<Output = T> + Send + 'f>>;

/// The most fds one receive takes, as zbus's own (sd-bus's limit; the spec sets none).
const MAX_FDS: usize = 1024;
/// How long a connect waits for room in the bus's full accept queue before it tries again.
const QUEUE_FULL_RETRY: Duration = Duration::from_millis(10);

/// A connected unix stream for a zbus connection, whose received fds are close-on-exec.
#[derive(Debug)]
pub(crate) struct CloseOnExecStream(Arc<Async<UnixStream>>);

impl CloseOnExecStream {
    /// Connects to the unix socket at `path`. While the bus's accept queue is full it tries
    /// again until there is room, as zbus's blocking connect waits: the caller bounds the wait.
    pub(crate) async fn connect(path: &Path) -> io::Result<Self> {
        loop {
            match Async::<UnixStream>::connect(path).await {
                // async-io takes a full queue's EAGAIN for a connect in progress, then finds
                // the socket not connected.
                Err(e) if e.kind() == io::ErrorKind::NotConnected => {
                    async_io::Timer::after(QUEUE_FULL_RETRY).await;
                }
                connected => return Ok(Self(Arc::new(connected?))),
            }
        }
    }

    /// `stream`, already connected (tests: one end of a pair).
    #[cfg(test)]
    fn new(stream: UnixStream) -> io::Result<Self> {
        Ok(Self(Arc::new(Async::new(stream)?)))
    }
}

impl Socket for CloseOnExecStream {
    type ReadHalf = CloseOnExecRead;
    type WriteHalf = Arc<Async<UnixStream>>;

    fn split(self) -> Split<CloseOnExecRead, Arc<Async<UnixStream>>> {
        Split::new(CloseOnExecRead(Arc::clone(&self.0)), self.0)
    }
}

/// The read half of a [`CloseOnExecStream`].
#[derive(Debug)]
pub(crate) struct CloseOnExecRead(Arc<Async<UnixStream>>);

impl ReadHalf for CloseOnExecRead {
    fn recvmsg<'s, 'b, 'f>(&'s mut self, buf: &'b mut [u8]) -> Boxed<'f, Received>
    where
        's: 'f,
        'b: 'f,
        Self: 'f,
    {
        let stream = &self.0;
        Box::pin(poll_fn(move |cx| {
            loop {
                match receive(stream.as_fd(), &mut *buf) {
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                        match stream.poll_readable(cx) {
                            Poll::Pending => return Poll::Pending,
                            Poll::Ready(Err(e)) => return Poll::Ready(Err(e)),
                            Poll::Ready(Ok(())) => {}
                        }
                    }
                    received => return Poll::Ready(received),
                }
            }
        }))
    }

    fn can_pass_unix_fd(&self) -> bool {
        true
    }

    fn peer_credentials<'s, 'f>(&'s mut self) -> Boxed<'f, io::Result<ConnectionCredentials>>
    where
        's: 'f,
        Self: 'f,
    {
        ReadHalf::peer_credentials(&mut self.0)
    }
}

/// One `recvmsg` on `fd` into `buf`, its fds close-on-exec. Otherwise zbus's own: the peer's
/// end of the stream is a broken pipe, and ancillary data other than fds (and credentials,
/// which are passed over) is refused.
fn receive(fd: BorrowedFd<'_>, buf: &mut [u8]) -> Received {
    let mut iov = [IoSliceMut::new(buf)];
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(MAX_FDS))];
    let mut ancillary = RecvAncillaryBuffer::new(&mut space);
    let received = recvmsg(fd, &mut iov, &mut ancillary, RecvFlags::CMSG_CLOEXEC)?;
    if received.bytes == 0 {
        return Err(io::Error::new(
            io::ErrorKind::BrokenPipe,
            "the bus closed the connection",
        ));
    }
    let mut fds = Vec::new();
    for message in ancillary.drain() {
        match message {
            RecvAncillaryMessage::ScmRights(more) => fds.extend(more),
            RecvAncillaryMessage::ScmCredentials(_) => {}
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "unexpected ancillary data from the bus",
                ));
            }
        }
    }
    Ok((received.bytes, fds))
}

#[cfg(test)]
mod tests {
    use std::io::{IoSlice, Read};
    use std::os::fd::AsRawFd;
    use std::process::Command;

    use rustix::io::{FdFlags, fcntl_getfd};
    use rustix::net::{SendAncillaryBuffer, SendAncillaryMessage, SendFlags, sendmsg};

    use super::*;

    /// Sends one byte and `fd` on `stream`, as a bus sends a message that carries an fd.
    fn send_with(stream: &UnixStream, fd: BorrowedFd<'_>) {
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
        let mut ancillary = SendAncillaryBuffer::new(&mut space);
        let fds = [fd];
        assert!(ancillary.push(SendAncillaryMessage::ScmRights(&fds)));
        let sent = sendmsg(
            stream,
            &[IoSlice::new(b"x")],
            &mut ancillary,
            SendFlags::empty(),
        );
        assert_eq!(sent.expect("sendmsg"), 1);
    }

    /// What `/proc/<pid>/fd/<fd>` names (`socket:[inode]` for a socket).
    fn link(pid: &str, fd: i32) -> String {
        let path = format!("/proc/{pid}/fd/{fd}");
        std::fs::read_link(&path)
            .unwrap_or_else(|e| panic!("{path}: {e}"))
            .display()
            .to_string()
    }

    /// Whether process `pid`, just started, holds an fd that names `target`. The spawn returns
    /// a moment before the exec is over, until when its fds may not be read (1 000 tries a
    /// millisecond apart).
    fn holds(pid: u32, target: &str) -> bool {
        let fds = (0..1_000).find_map(|_| {
            let fds = std::fs::read_dir(format!("/proc/{pid}/fd"));
            if matches!(&fds, Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied) {
                std::thread::sleep(Duration::from_millis(1));
                return None;
            }
            Some(fds)
        });
        fds.expect("the child's exec ends")
            .expect("the child's fds")
            .filter_map(|entry| std::fs::read_link(entry.ok()?.path()).ok())
            .any(|named| named.display().to_string() == target)
    }

    /// The bus's accept queue is full for a moment (a burst of clients at login): the
    /// connect waits for room, as zbus's own blocking connect did, instead of failing.
    #[test]
    fn a_connect_waits_while_the_bus_accept_queue_is_full() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        use rustix::net::{
            AddressFamily, SocketAddrUnix, SocketFlags, SocketType, accept, bind, listen,
            socket_with,
        };

        let name = format!("\0koke-dbus-test-queue-{}", std::process::id());
        let path = Path::new(OsStr::from_bytes(name.as_bytes()));
        let address = SocketAddrUnix::new_abstract_name(&name.as_bytes()[1..]).expect("a name");
        let bus = socket_with(
            AddressFamily::UNIX,
            SocketType::STREAM,
            SocketFlags::CLOEXEC,
            None,
        )
        .expect("a socket");
        bind(&bus, &address).expect("bound");
        listen(&bus, 0).expect("listening");
        let first = async_io::block_on(CloseOnExecStream::connect(path)).expect("queued");
        let accepting = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            let accepted = accept(&bus).expect("accepted");
            (bus, accepted)
        });

        let second = async_io::block_on(CloseOnExecStream::connect(path));
        let _bus = accepting.join().expect("the accepting thread");
        assert!(second.is_ok(), "{second:?}");
        drop(first);
    }

    /// J-6846: an fd that comes with a message is close-on-exec as it is received, so that a
    /// process started while it is held does not inherit it; once it is dropped, nothing
    /// holds the sender's socket open.
    #[test]
    fn a_received_fd_is_close_on_exec_and_a_child_does_not_inherit_it() {
        let (ours, bus) = UnixStream::pair().expect("a pair");
        let (logind, given) = UnixStream::pair().expect("a pair");
        send_with(&bus, given.as_fd());
        drop(given);
        let (mut read, _write) = CloseOnExecStream::new(ours).expect("async").split().take();

        let (bytes, fds) = async_io::block_on(read.recvmsg(&mut [0; 8])).expect("a receive");
        assert_eq!(bytes, 1);
        let [fd] = <[OwnedFd; 1]>::try_from(fds).expect("one fd");
        let cloexec = fcntl_getfd(&fd)
            .expect("its flags")
            .contains(FdFlags::CLOEXEC);
        let target = link("self", fd.as_raw_fd());
        let mut child = Command::new("sleep").arg("30").spawn().expect("a child");
        let inherited = holds(child.id(), &target);
        child.kill().expect("the child stopped");
        child.wait().expect("the child reaped");
        assert_eq!(
            (cloexec, inherited),
            (true, false),
            "(received close-on-exec, the child holds {target})"
        );

        drop(fd);
        logind.set_nonblocking(true).expect("nonblocking");
        // A process another test starts holds a copy of every fd from its fork to its exec:
        // the release is awaited (10 000 tries a millisecond apart: 10 s at least).
        let released = (0..10_000).any(|_| {
            let eof = matches!((&logind).read(&mut [0]), Ok(0));
            if !eof {
                std::thread::sleep(Duration::from_millis(1));
            }
            eof
        });
        assert!(released, "released: nothing else holds it");
    }
}
