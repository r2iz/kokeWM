// SPDX-License-Identifier: GPL-3.0-or-later
//! The open-file limit's raise and record (judgment-log 135, F1). The raise itself runs only
//! in a test run alone in a process of its own (`testkit::own_process`): the shared test
//! process keeps its limit.

use std::ffi::{CStr, CString, OsStr, OsString};
use std::io;
use std::os::fd::RawFd;
use std::os::unix::ffi::OsStrExt as _;

use nix::errno::Errno;
use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};

use super::{
    ChildOpenFiles, TEST_TRAMPOLINE_ARGS, child_open_files, exec_first, exec_with_open_files,
    raise_for_session, raised,
};
use crate::testkit::own_process::run_alone;

/// The trampoline of the tests run alone that start processes (`record_test_trampoline`'s
/// script runs this test binary as it): kokeWM's trampoline on the arguments in the file
/// [`TEST_TRAMPOLINE_ARGS`] names, with the standard output the script kept (the test
/// binary's report went to /dev/null) given back first. Anywhere else it does nothing.
#[test]
#[ignore = "the trampoline of the tests that start processes, which run it"]
fn test_trampoline() {
    let Some(file) = std::env::var_os(TEST_TRAMPOLINE_ARGS) else {
        return;
    };
    let bytes = std::fs::read(file).expect("the trampoline's arguments");
    let ended = bytes.strip_suffix(b"\0").unwrap_or(&bytes);
    let mut fields = ended
        .split(|&b| b == 0)
        .map(|arg| OsStr::from_bytes(arg).to_owned());
    let kept: RawFd = fields
        .next()
        .and_then(|fd| fd.to_str()?.parse().ok())
        .expect("the fd of the standard output");
    // Opened again for appending: the standard output may be a file the test's own report
    // shares (a pipe or a terminal reopens as itself).
    if let Ok(stdout) = std::fs::OpenOptions::new()
        .append(true)
        .open(format!("/proc/self/fd/{kept}"))
    {
        rustix::stdio::dup2_stdout(&stdout).expect("the standard output given back");
    }
    let _ = nix::unistd::close(kept);
    let args = std::iter::once(OsString::from("kokewm")).chain(fields);
    std::process::exit(exec_with_open_files(args));
}

/// M8 R's C6-7: the trampoline tries the paths as `posix_spawnp` tries the candidates of
/// `PATH`: past one that is not there or may not be run, stopped by another answer, and it
/// gives EACCES when one was denied and none ran, else the last answer.
#[test]
fn the_trampoline_tries_the_paths_as_posix_spawnp_does() {
    let tried = |answers: &[Errno]| {
        let paths: Vec<OsString> = (0..answers.len()).map(|n| format!("/{n}").into()).collect();
        let mut calls = Vec::new();
        let errno = exec_first(&paths, |path| {
            calls.push(path.to_owned());
            io::Error::from(answers[calls.len() - 1])
        });
        (errno, calls.len())
    };
    assert_eq!(
        tried(&[Errno::ENOENT, Errno::ELOOP, Errno::ENOENT]),
        (Errno::ELOOP, 2),
        "past the missing one, stopped by the loop"
    );
    assert_eq!(
        tried(&[Errno::EACCES, Errno::ENOENT]),
        (Errno::EACCES, 2),
        "one denied"
    );
    assert_eq!(
        tried(&[
            Errno::ENOENT,
            Errno::ENOTDIR,
            Errno::ESTALE,
            Errno::ENODEV,
            Errno::ETIMEDOUT
        ]),
        (Errno::ETIMEDOUT, 5),
        "none there: the last"
    );
    assert_eq!(tried(&[Errno::ENOEXEC]), (Errno::ENOEXEC, 1));
}

fn limit(soft: Option<u64>, hard: Option<u64>) -> Rlimit {
    Rlimit {
        current: soft,
        maximum: hard,
    }
}

/// J-10118: a raise goes to the hard limit, and there is none when the soft limit is at it
/// (or unlimited).
#[test]
fn a_raise_goes_to_the_hard_limit() {
    assert_eq!(raised(limit(Some(20_000), Some(524_288))), Some(524_288));
    assert_eq!(raised(limit(Some(1024), Some(4096))), Some(4096));
    assert_eq!(raised(limit(Some(524_288), Some(524_288))), None);
    assert_eq!(raised(limit(None, None)), None);
    assert_eq!(raised(limit(Some(1024), None)), None);
}

/// J-10114, M8 R's C6-7: the trampoline's arguments carry the limit, the fd of its status,
/// how many paths follow and the paths, the program's own name and its arguments, in that
/// order.
#[test]
fn the_trampolines_arguments_carry_the_limit_the_status_the_paths_and_the_name() {
    let open_files = ChildOpenFiles {
        soft: 20_000,
        trampoline: c"/proc/self/exe".to_owned(),
    };
    let args = [c"sh", c"-c", c"true"];
    let paths = [c"/usr/local/bin/sh".to_owned(), c"/usr/bin/sh".to_owned()];

    let argv = open_files.argv(9, &paths, &args);

    let expected: Vec<CString> = [
        c"kokewm",
        c"--exec-with-open-files",
        c"20000",
        c"9",
        c"2",
        c"/usr/local/bin/sh",
        c"/usr/bin/sh",
        c"sh",
        c"-c",
        c"true",
    ]
    .map(CStr::to_owned)
    .into();
    assert_eq!(argv, expected);
    let nameless: [&CStr; 0] = [];
    assert_eq!(
        open_files.argv(9, &[c"/bin/true".to_owned()], &nameless)[5..],
        [c"/bin/true".to_owned(), c"/bin/true".to_owned()],
        "without a name the first path is the name"
    );
}

/// J-10114, J-10117, J-10118: the session's raise sets the soft limit to the hard one and
/// records the one it had, with this build as the trampoline. Run alone: it lowers and raises
/// its process's limit.
#[test]
fn the_session_raises_its_soft_limit_and_records_the_one_it_had() {
    run_alone(
        module_path!(),
        "the_session_raises_its_soft_limit_and_records_the_one_it_had",
        || {
            let hard = getrlimit(Resource::Nofile)
                .maximum
                .expect("a finite hard open-file limit");
            assert!(hard > 1024, "the premise: room above 1024 (hard {hard})");
            setrlimit(Resource::Nofile, limit(Some(1024), Some(hard))).expect("lowered");

            raise_for_session();

            assert_eq!(getrlimit(Resource::Nofile), limit(Some(hard), Some(hard)));
            assert_eq!(
                child_open_files(),
                Some(&ChildOpenFiles {
                    soft: 1024,
                    trampoline: c"/proc/self/exe".to_owned(),
                })
            );
        },
    );
}

/// J-10118: a limit at its hard one already is not raised and records nothing: processes
/// start directly. Run alone: it sets its process's limit.
#[test]
fn a_limit_at_its_hard_one_records_nothing() {
    run_alone(
        module_path!(),
        "a_limit_at_its_hard_one_records_nothing",
        || {
            let hard = getrlimit(Resource::Nofile)
                .maximum
                .expect("a finite hard open-file limit");
            setrlimit(Resource::Nofile, limit(Some(hard), Some(hard))).expect("at the hard one");

            raise_for_session();

            assert_eq!(getrlimit(Resource::Nofile), limit(Some(hard), Some(hard)));
            assert_eq!(child_open_files(), None);
        },
    );
}
