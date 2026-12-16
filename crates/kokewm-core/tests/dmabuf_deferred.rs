// SPDX-License-Identifier: GPL-3.0-or-later
//! dmabuf import checks deferred out of dispatch, and implicit-sync blockers on commits.

use std::error::Error;
use std::os::fd::OwnedFd;

use kokewm_core::app::census_keys::{CLIENTS, FENCE_WAITS, PENDING_DMABUF_IMPORTS};
use kokewm_core::assert_census_eq;
use kokewm_core::testkit::client::{
    BufferState, ClientError, ClientToplevel, DMABUF_PLANE_LEN, DmabufCreate, TestClient,
};
use kokewm_core::testkit::fixture::{Fixture, FixtureError};
use kokewm_core::wm::WindowId;
use rustix::fs::{MemfdFlags, ftruncate, memfd_create};
use wayland_client::backend::WaylandError;

type TestResult = Result<(), Box<dyn Error>>;

/// Commits of one unready buffer after the first, fewer than the compositor allows while a
/// commit waits for a fence.
const RECOMMITS: usize = 20;

/// A plane that is always readable: its implicit fence has signalled.
fn ready_plane() -> Result<OwnedFd, Box<dyn Error>> {
    let fd = memfd_create("kokewm-test-plane", MemfdFlags::CLOEXEC)?;
    ftruncate(&fd, DMABUF_PLANE_LEN)?;
    Ok(fd)
}

fn only_window(fixture: &Fixture) -> WindowId {
    let ids: Vec<_> = fixture.state().windows().iter().map(|(id, _)| id).collect();
    assert_eq!(ids.len(), 1);
    ids[0]
}

fn configured_toplevel(
    fixture: &mut Fixture,
    client: &mut TestClient,
) -> Result<ClientToplevel, Box<dyn Error>> {
    let toplevel = client.create_toplevel()?;
    fixture.roundtrip(client)?;
    Ok(toplevel)
}

#[test]
fn deferred_import_accept_and_reject() -> TestResult {
    let mut fixture = Fixture::new()?;
    let base = fixture.census();
    let mut client = fixture.connect()?;

    let accepted = client.create_dmabuf(ready_plane()?, DmabufCreate::Async)?;
    fixture.dispatch_requests(&client)?;
    assert_eq!(
        fixture.census().count(PENDING_DMABUF_IMPORTS),
        1,
        "dispatch only defers the import"
    );
    fixture.roundtrip(&mut client)?;
    assert_eq!(fixture.census().count(PENDING_DMABUF_IMPORTS), 0);
    assert_eq!(client.buffer_state(accepted), Some(BufferState::Created));

    let toplevel = configured_toplevel(&mut fixture, &mut client)?;
    let immediate = client.create_dmabuf(ready_plane()?, DmabufCreate::Immediate)?;
    client.ack_configure_and_attach_buffer(toplevel, immediate)?;
    fixture.roundtrip(&mut client)?;
    assert!(fixture.state().is_mapped(only_window(&fixture)));

    fixture.reject_dmabuf_imports(true);
    let rejected = client.create_dmabuf(ready_plane()?, DmabufCreate::Async)?;
    fixture.roundtrip(&mut client)?;
    assert_eq!(client.buffer_state(rejected), Some(BufferState::Failed));
    assert_eq!(fixture.census().count(PENDING_DMABUF_IMPORTS), 0);

    client.create_dmabuf(ready_plane()?, DmabufCreate::Immediate)?;
    let killed = fixture.settle(&mut [&mut client]);
    assert!(
        matches!(
            killed,
            Err(FixtureError::Client(ClientError::Wayland(
                WaylandError::Protocol(_)
            )))
        ),
        "a rejected create_immed is a protocol error: {killed:?}"
    );
    drop(client);
    fixture.settle(&mut [])?;
    assert_census_eq!(base, fixture.census());
    Ok(())
}

/// Mesa destroys the params right after `create_immed`. The error then has no live target,
/// so no wl_display.error reaches the client, but it is killed all the same.
#[test]
fn rejected_create_immed_with_discarded_params_disconnects_client() -> TestResult {
    let mut fixture = Fixture::new()?;
    let base = fixture.census();
    let mut client = fixture.connect()?;

    fixture.reject_dmabuf_imports(true);
    client.create_dmabuf(ready_plane()?, DmabufCreate::ImmediateDiscardingParams)?;
    let killed = (0..3).find_map(|_| fixture.roundtrip(&mut client).err());
    assert!(
        matches!(
            killed,
            Some(FixtureError::Client(ClientError::Wayland(
                WaylandError::Io(_)
            )))
        ),
        "the connection of a client with a rejected create_immed closes: {killed:?}"
    );
    assert_eq!(fixture.census().count(CLIENTS), 0);
    drop(client);
    fixture.settle(&mut [])?;
    assert_census_eq!(base, fixture.census());
    Ok(())
}

#[test]
fn blocker_holds_commit_until_fd_readable() -> TestResult {
    let mut fixture = Fixture::new()?;
    let base = fixture.census();
    let mut client = fixture.connect()?;
    let toplevel = configured_toplevel(&mut fixture, &mut client)?;

    let (read, write) = rustix::pipe::pipe()?;
    let buffer = client.create_dmabuf(read, DmabufCreate::Immediate)?;
    client.ack_configure_and_attach_buffer(toplevel, buffer)?;
    fixture.roundtrip(&mut client)?;
    fixture.settle(&mut [&mut client])?;
    let id = only_window(&fixture);
    assert!(
        !fixture.state().is_mapped(id),
        "the fence has not signalled"
    );
    assert_eq!(fixture.census().count(FENCE_WAITS), 1);

    rustix::io::write(&write, b"x")?;
    fixture.roundtrip(&mut client)?;
    assert!(fixture.state().is_mapped(id));

    drop(client);
    fixture.settle(&mut [])?;
    assert_census_eq!(base, fixture.census());
    Ok(())
}

#[test]
fn already_ready_dmabuf_applies_immediately() -> TestResult {
    let mut fixture = Fixture::new()?;
    let mut client = fixture.connect()?;
    let toplevel = configured_toplevel(&mut fixture, &mut client)?;

    let buffer = client.create_dmabuf(ready_plane()?, DmabufCreate::Immediate)?;
    client.ack_configure_and_attach_buffer(toplevel, buffer)?;
    fixture.dispatch_requests(&client)?;

    assert!(
        fixture.state().is_mapped(only_window(&fixture)),
        "applied in dispatch, without waiting for the loop"
    );
    assert_eq!(fixture.census().count(FENCE_WAITS), 0);
    Ok(())
}

/// Commits of one unready buffer on two surfaces share one wait, and both apply when it ends.
#[test]
fn one_unready_dmabuf_on_two_surfaces_applies_on_both() -> TestResult {
    let mut fixture = Fixture::new()?;
    let base = fixture.census();
    let mut client = fixture.connect()?;
    let first = configured_toplevel(&mut fixture, &mut client)?;
    let second = configured_toplevel(&mut fixture, &mut client)?;

    let (read, write) = rustix::pipe::pipe()?;
    let buffer = client.create_dmabuf(read, DmabufCreate::Immediate)?;
    client.ack_configure_and_attach_buffer(first, buffer)?;
    client.ack_configure_and_attach_buffer(second, buffer)?;
    fixture.roundtrip(&mut client)?;
    fixture.settle(&mut [&mut client])?;
    assert_eq!(mapped(&fixture), [false, false]);
    assert_eq!(
        fixture.census().count(FENCE_WAITS),
        1,
        "one wait per buffer"
    );

    rustix::io::write(&write, b"x")?;
    fixture.roundtrip(&mut client)?;
    fixture.settle(&mut [&mut client])?;
    assert_eq!(mapped(&fixture), [true, true]);

    drop(client);
    fixture.settle(&mut [])?;
    assert_census_eq!(base, fixture.census());
    Ok(())
}

#[test]
fn unready_dmabuf_committed_twice_on_one_surface_applies_both_commits() -> TestResult {
    let mut fixture = Fixture::new()?;
    let base = fixture.census();
    let mut client = fixture.connect()?;
    let toplevel = configured_toplevel(&mut fixture, &mut client)?;

    let (read, write) = rustix::pipe::pipe()?;
    let buffer = client.create_dmabuf(read, DmabufCreate::Immediate)?;
    client.ack_configure_and_attach_buffer(toplevel, buffer)?;
    client.attach_buffer(toplevel, buffer)?;
    fixture.roundtrip(&mut client)?;
    fixture.settle(&mut [&mut client])?;
    assert_eq!(
        fixture.census().count(FENCE_WAITS),
        1,
        "one wait per buffer"
    );

    rustix::io::write(&write, b"x")?;
    fixture.roundtrip(&mut client)?;
    fixture.settle(&mut [&mut client])?;
    let id = only_window(&fixture);
    assert!(fixture.state().is_mapped(id));
    assert_eq!(fixture.census().count(FENCE_WAITS), 0);

    client.unmap(toplevel)?;
    fixture.roundtrip(&mut client)?;
    assert!(
        !fixture.state().is_mapped(id),
        "later commits are not queued behind a stuck one"
    );

    drop(client);
    fixture.settle(&mut [])?;
    assert_census_eq!(base, fixture.census());
    Ok(())
}

/// Every later commit of a buffer whose fence is pending shares its wait: the waits and the
/// fds the compositor holds do not grow with the commits.
#[test]
fn recommitting_an_unready_dmabuf_shares_its_wait_and_takes_no_fds() -> TestResult {
    let mut fixture = Fixture::new()?;
    let base = fixture.census();
    let mut client = fixture.connect()?;
    let toplevel = configured_toplevel(&mut fixture, &mut client)?;

    let (read, write) = rustix::pipe::pipe()?;
    let buffer = client.create_dmabuf(read, DmabufCreate::Immediate)?;
    client.ack_configure_and_attach_buffer(toplevel, buffer)?;
    fixture.roundtrip(&mut client)?;
    let fds = fds_open_on_pipe(&write)?;
    for _ in 0..RECOMMITS {
        client.attach_buffer(toplevel, buffer)?;
    }
    fixture.roundtrip(&mut client)?;
    assert_eq!(fixture.census().count(FENCE_WAITS), 1);
    assert_eq!(fds_open_on_pipe(&write)?, fds, "no fd per commit");

    rustix::io::write(&write, b"x")?;
    fixture.roundtrip(&mut client)?;
    fixture.settle(&mut [&mut client])?;
    assert!(fixture.state().is_mapped(only_window(&fixture)));
    assert_eq!(fixture.census().count(FENCE_WAITS), 0);

    drop(client);
    fixture.settle(&mut [])?;
    assert_census_eq!(base, fixture.census());
    Ok(())
}

/// How many fds of this process refer to the pipe that `end` belongs to (both ends share
/// its inode). Other tests running meanwhile never open this pipe.
fn fds_open_on_pipe(end: &OwnedFd) -> Result<usize, Box<dyn Error>> {
    let target = format!("pipe:[{}]", rustix::fs::fstat(end)?.st_ino);
    let mut count = 0;
    for entry in std::fs::read_dir("/proc/self/fd")? {
        // An fd closed since the directory was read has no link any more.
        if std::fs::read_link(entry?.path()).is_ok_and(|link| link.as_os_str() == target.as_str()) {
            count += 1;
        }
    }
    Ok(count)
}

/// A fence that never signals must not keep a disconnected client's state or waits alive.
#[test]
fn fence_waits_end_when_client_disconnects() -> TestResult {
    let mut fixture = Fixture::new()?;
    let base = fixture.census();
    let mut client = fixture.connect()?;
    let toplevel = configured_toplevel(&mut fixture, &mut client)?;

    let (read, _never_written) = rustix::pipe::pipe()?;
    let buffer = client.create_dmabuf(read, DmabufCreate::Immediate)?;
    client.ack_configure_and_attach_buffer(toplevel, buffer)?;
    fixture.roundtrip(&mut client)?;
    assert_eq!(fixture.census().count(FENCE_WAITS), 1);

    drop(client);
    fixture.settle(&mut [])?;
    assert_census_eq!(base, fixture.census());
    Ok(())
}

fn mapped(fixture: &Fixture) -> Vec<bool> {
    let state = fixture.state();
    state
        .windows()
        .iter()
        .map(|(id, _)| state.is_mapped(id))
        .collect()
}
