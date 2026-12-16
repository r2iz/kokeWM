// SPDX-License-Identifier: GPL-3.0-or-later
//! logind's sleep on a nested kokewm (m3-plan R3, 6.2): with `[power] logind = true` and a
//! stand-in for logind on the sandbox's private system bus, kokewm takes a delay inhibitor
//! of sleep at its start, releases it once the machine announced a sleep (its outputs off,
//! within the 2 s limit), and takes a new one after the wake; the session goes on and ends
//! cleanly.

use std::fs;
use std::io::Read;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use kokewm_core::testkit::daemons::{BusKind, PrivateBus};

use crate::artifacts::Artifacts;
use crate::deadline::poll;
use crate::kokewm::Launch;
use crate::nested_session::{Host, NestedSession};
use crate::sway::HostRenderer;
use crate::sway::STILL_ANIMATIONS;

const LOGIND: &str = "org.freedesktop.login1";
const LOGIND_PATH: &str = "/org/freedesktop/login1";
const LOGIND_MANAGER: &str = "org.freedesktop.login1.Manager";
const TIMEOUT: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(20);

/// logind as far as kokewm uses it: `Inhibit` gives one end of a socket pair and keeps the
/// other, which reads end-of-file once the inhibitor is released.
struct FakeLogind {
    kept: Arc<Mutex<Vec<UnixStream>>>,
    asked: mpsc::Sender<String>,
}

#[zbus::interface(name = "org.freedesktop.login1.Manager")]
impl FakeLogind {
    fn inhibit(
        &self,
        what: String,
        who: String,
        _why: String,
        mode: String,
    ) -> zbus::fdo::Result<zbus::zvariant::OwnedFd> {
        let (kept, given) =
            UnixStream::pair().map_err(|e| zbus::fdo::Error::Failed(e.to_string()))?;
        kept.set_nonblocking(true)
            .map_err(|e| zbus::fdo::Error::Failed(e.to_string()))?;
        self.kept.lock().unwrap().push(kept);
        let _ = self.asked.send(format!("Inhibit({what}, {who}, {mode})"));
        Ok(std::os::fd::OwnedFd::from(given).into())
    }
}

/// Whether logind's end `n` of the inhibitors reads end-of-file (released).
fn released(kept: &Mutex<Vec<UnixStream>>, n: usize) -> bool {
    let kept = kept.lock().unwrap();
    let mut end = &kept[n];
    matches!(end.read(&mut [0]), Ok(0))
}

#[test]
fn nested_logind_sleep() {
    let artifacts = Artifacts::new("nested_logind_sleep");
    let host = Host::full_hd(HostRenderer::Gles2, 1.0);
    let sway = NestedSession::start_host(&artifacts, host);
    let system =
        PrivateBus::start(sway.sandbox(), BusKind::System, &[]).expect("the sandbox's system bus");
    let address = system
        .address()
        .to_str()
        .expect("a UTF-8 address")
        .to_owned();
    let kept = Arc::new(Mutex::new(Vec::new()));
    let (asked_tx, asked) = mpsc::channel();
    let logind = zbus::blocking::connection::Builder::address(address.as_str())
        .and_then(|b| b.name(LOGIND))
        .and_then(|b| {
            b.serve_at(
                LOGIND_PATH,
                FakeLogind {
                    kept: Arc::clone(&kept),
                    asked: asked_tx,
                },
            )
        })
        .and_then(|b| b.build())
        .expect("logind's stand-in");

    let config = artifacts.path("config");
    fs::create_dir(&config).expect("kokewm's configuration directory");
    fs::write(
        config.join("config.toml"),
        format!("[ime]\nenabled = false\n\n[power]\nlogind = true\n{STILL_ANIMATIONS}"),
    )
    .expect("kokewm's configuration");
    let config = config.to_str().expect("a UTF-8 path").to_owned();
    let mut s = NestedSession::start_in(
        sway,
        artifacts,
        &["--config-dir", &config],
        Launch::default(),
    );
    assert_eq!(
        asked.recv_timeout(TIMEOUT).as_deref(),
        Ok("Inhibit(sleep, kokeWM, delay)"),
        "taken at the start"
    );

    let prepare = |start: bool| {
        logind
            .emit_signal(
                None::<()>,
                LOGIND_PATH,
                LOGIND_MANAGER,
                "PrepareForSleep",
                &(start,),
            )
            .expect("a signal");
    };
    prepare(true);
    let let_go = poll(TIMEOUT, POLL, || released(&kept, 0).then_some(()));
    assert!(let_go.is_some(), "kokewm lets the machine sleep");
    assert!(
        s.kokewm.log().contains("the machine is about to sleep"),
        "kokewm heard the sleep"
    );

    prepare(false);
    assert_eq!(
        asked.recv_timeout(TIMEOUT).as_deref(),
        Ok("Inhibit(sleep, kokeWM, delay)"),
        "taken again for the next sleep"
    );
    assert!(!released(&kept, 1), "held until the next sleep");
    assert!(s.kokewm.log().contains("the machine woke"));

    s.close_from_host();
    drop(logind);
    drop(system);
}
