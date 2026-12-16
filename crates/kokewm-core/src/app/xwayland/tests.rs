// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 / L1: the satellite's service for an X display of the test's own.

use std::fs;
use std::os::fd::{AsFd as _, BorrowedFd};
use std::path::Path;

use super::{X11Sockets, XSocketPlace, display_name, satellite_service};
use crate::app::services::ServiceLink;
use crate::app::supervisor::RestartMode;

/// An X display in a directory of the test's own under `target/` (the abstract names under
/// it too), removed with the directory.
fn display(test: &str, number: u32) -> (X11Sockets, tempfile::TempDir) {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/xsock");
    fs::create_dir_all(&base).unwrap();
    let dir = tempfile::Builder::new()
        .prefix(test)
        .tempdir_in(base.canonicalize().unwrap())
        .unwrap();
    let place = XSocketPlace {
        dir: dir.path().to_owned(),
        abstract_base: dir.path().to_owned(),
        displays: number..=number,
    };
    (X11Sockets::open(&place).expect("a free display"), dir)
}

#[test]
fn the_display_name_is_colon_and_number() {
    let (sockets, _dir) = display("name", 93);
    assert_eq!(display_name(&sockets), ":93");
}

/// The satellite is started on demand, as `command :<n>` with each listening socket passed
/// at the fd its `-listenfd` names, and connects through the listening socket.
#[test]
fn the_satellite_gets_the_display_and_its_sockets() {
    let (sockets, _dir) = display("satellite", 94);
    let command = ["/usr/bin/xwayland-satellite".to_owned(), "-v".to_owned()];

    let spec = satellite_service(&command, &sockets).expect("a service");

    assert_eq!(
        spec.argv,
        [
            "/usr/bin/xwayland-satellite",
            "-v",
            ":94",
            "-listenfd",
            "4",
            "-listenfd",
            "5"
        ]
    );
    assert_eq!(spec.restart, RestartMode::OnDemand);
    assert_eq!(spec.link, ServiceLink::Display);
    let inode = |fd: BorrowedFd<'_>| rustix::fs::fstat(fd).unwrap().st_ino;
    let passed: Vec<u64> = spec.sockets.iter().map(|fd| inode(fd.as_fd())).collect();
    let listening: Vec<u64> = sockets.listeners().into_iter().map(inode).collect();
    assert_eq!(
        passed, listening,
        "the same sockets, in the -listenfd order"
    );
}
