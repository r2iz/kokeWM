// SPDX-License-Identifier: GPL-3.0-or-later
//! The clipboard after its owner ends, the clipboard managers' data control, and the
//! primary selection the configuration kokeWM starts with offers (m2-plan 5, stage 3, D2).

use std::fs;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;

use crate::app::agent::Scope;
use crate::app::client::ClientCaps;
use crate::assert_census_eq;
use crate::config::{CONFIG_FILE, ModContext};
use crate::testkit::client::{ControlledSelection, TestClient};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::KEY_A;
use crate::testkit::log_capture::capture;
use koke_resource::census::CensusSnapshot;

const MIME: &str = "text/plain;charset=utf-8";
const COPIED: &[u8] = b"kokeWM copied this";
const WLR_DATA_CONTROL: &str = "zwlr_data_control_manager_v1";
const EXT_DATA_CONTROL: &str = "ext_data_control_manager_v1";
const PRIMARY: &str = "zwp_primary_selection_device_manager_v1";

/// What the non-blocking `pipe` holds until its writers closed it or it runs dry.
fn read_all(pipe: &OwnedFd) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut chunk = [0; 256];
    loop {
        match rustix::io::read(pipe, &mut chunk) {
            Ok(0) | Err(rustix::io::Errno::AGAIN) => return bytes,
            Ok(n) => bytes.extend_from_slice(&chunk[..n]),
            Err(e) => panic!("reading the selection failed: {e}"),
        }
    }
}

/// Connects a client that holds `caps`, and waits until it has the globals.
fn connect_holding(fixture: &mut Fixture, caps: ClientCaps) -> TestClient {
    let (server_end, client_end) = UnixStream::pair().expect("a socket pair");
    fixture
        .state_mut()
        .insert_client_with(server_end, caps)
        .expect("a client");
    let mut client = TestClient::new(client_end).expect("a client");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
}

/// A fixture that started with `config` as its `config.toml`.
fn configured(config: &str) -> (Fixture, tempfile::TempDir) {
    let mut fixture = Fixture::new().expect("a fixture");
    let dir = tempfile::tempdir().expect("a directory");
    fs::write(dir.path().join(CONFIG_FILE), config).expect("written");
    fixture
        .state_mut()
        .start_config(Some(dir.path().to_owned()), ModContext::Tty);
    (fixture, dir)
}

/// The clipboard of a session: `owner` copied [`COPIED`] in its window at the origin, which
/// has the keyboard; `target` has a window at (32, 32) with a data device; `manager` (a
/// clipboard manager, such as `wl-paste --watch cliphist store`) watches the selection.
struct Clipboard {
    fixture: Fixture,
    /// The census before any client connected.
    base: CensusSnapshot,
    /// Until it ends ([`Self::end_owner`]).
    owner: Option<TestClient>,
    target: TestClient,
    manager: TestClient,
}

impl Clipboard {
    fn new() -> Self {
        let mut fixture = Fixture::new().expect("a fixture");
        let base = fixture.census();
        let mut owner = fixture.connect().expect("a client");
        let mut target = fixture.connect().expect("a client");
        let mut manager = fixture.connect().expect("a client");
        manager
            .create_data_control_device()
            .expect("a data control device");
        owner.create_data_device().expect("a data device");
        target.create_data_device().expect("a data device");
        fixture.map_toplevel(&mut owner).expect("a mapped toplevel");
        fixture
            .map_toplevel(&mut target)
            .expect("a mapped toplevel");
        fixture.click(10.0, 10.0);
        fixture.roundtrip(&mut owner).expect("a roundtrip");
        owner.set_selection(MIME, COPIED).expect("a selection");
        let mut clipboard = Self {
            fixture,
            base,
            owner: Some(owner),
            target,
            manager,
        };
        clipboard.settle();
        clipboard
    }

    fn settle(&mut self) {
        let mut clients = vec![&mut self.target, &mut self.manager];
        clients.extend(self.owner.as_mut());
        self.fixture.settle(&mut clients).expect("settled");
    }

    /// Gives the keyboard to `target`'s window.
    fn focus_target(&mut self) {
        self.fixture.click(80.0, 70.0);
        self.settle();
    }

    /// The owner of the selection ends.
    fn end_owner(&mut self) {
        let owner = self.owner.take().expect("the owner runs");
        self.fixture.disconnect(owner).expect("disconnected");
        self.settle();
    }

    /// What the manager reads of the selection.
    fn read_as_manager(&mut self) -> Vec<u8> {
        let pipe = self
            .manager
            .receive_controlled_selection(MIME)
            .expect("a receive");
        self.settle();
        read_all(&pipe)
    }

    /// What `target` pastes.
    fn paste(&mut self) -> Vec<u8> {
        let pipe = self.target.receive_selection(MIME).expect("a receive");
        self.settle();
        read_all(&pipe)
    }
}

/// m2-plan 3.35: data control (cliphist reads the clipboard with it) is a privilege that
/// every client of the listening socket holds; a client kokeWM adds without it does not
/// see either data-control manager.
#[test]
fn data_control_is_listed_only_to_the_clients_that_hold_its_cap() {
    let mut fixture = Fixture::new().expect("a fixture");
    for holder in [
        ClientCaps::NONE,
        ClientCaps::ORDINARY,
        ClientCaps::INPUT_METHOD | ClientCaps::VIRTUAL_KEYBOARD,
        ClientCaps::DATA_CONTROL,
    ] {
        let client = connect_holding(&mut fixture, holder);
        let holds = holder.contains(ClientCaps::DATA_CONTROL);
        for manager in [WLR_DATA_CONTROL, EXT_DATA_CONTROL] {
            assert_eq!(
                client.global_version(manager).is_some(),
                holds,
                "{manager} listed to {holder:?}"
            );
        }
    }
    let ordinary = fixture.connect().expect("a client");
    assert_eq!(ordinary.global_version(WLR_DATA_CONTROL), Some(2));
    assert_eq!(ordinary.global_version(EXT_DATA_CONTROL), Some(1));
}

/// A clipboard manager is told of each selection without the keyboard, and reads it.
#[test]
fn a_clipboard_manager_reads_the_selection_without_the_keyboard() {
    let mut c = Clipboard::new();

    assert_eq!(
        c.manager.controlled_selections().last(),
        Some(&ControlledSelection::Offered(vec![MIME.to_owned()]))
    );
    assert_eq!(c.read_as_manager(), COPIED);
}

/// Row D2: once the client that owns the selection ends, nobody is offered it any more:
/// the client with the keyboard and the clipboard managers are told that there is none.
#[test]
fn the_selection_is_empty_once_its_client_ended() {
    let mut c = Clipboard::new();
    c.focus_target();
    assert_eq!(
        c.target.selection_mime_types(),
        Some(&[MIME.to_owned()][..])
    );
    assert_eq!(c.paste(), COPIED);

    c.end_owner();

    assert_eq!(c.target.selection_mime_types(), None);
    assert_eq!(
        c.manager.controlled_selections().last(),
        Some(&ControlledSelection::Empty)
    );
}

/// Row D2 (and the e2e's wl-copy, exit, cliphist, wl-paste): a clipboard manager that kept
/// the selection of a client that ended sets it again, and the client with the keyboard
/// pastes it. Every resource goes once the clients do.
#[test]
fn a_clipboard_manager_gives_back_the_selection_of_a_client_that_ended() {
    let mut c = Clipboard::new();
    let stored = c.read_as_manager();
    c.end_owner();
    c.focus_target();
    assert_eq!(c.target.selection_mime_types(), None);

    c.manager
        .set_controlled_selection(MIME, &stored)
        .expect("a selection");
    c.settle();

    assert_eq!(
        c.target.selection_mime_types(),
        Some(&[MIME.to_owned()][..])
    );
    assert_eq!(c.paste(), COPIED);
    let Clipboard {
        mut fixture,
        base,
        target,
        manager,
        ..
    } = c;
    fixture.disconnect(target).expect("disconnected");
    fixture.disconnect(manager).expect("disconnected");
    assert_census_eq!(base, fixture.census());
}

/// m2-plan decision 4: there is no primary selection unless the configuration asks for it.
#[test]
fn there_is_no_primary_selection_by_default() {
    let mut fixture = Fixture::new().expect("a fixture");
    assert_eq!(
        fixture.connect().expect("a client").global_version(PRIMARY),
        None
    );

    let (mut configured, _dir) = configured("[cursor]\nsize = 32\n");
    assert_eq!(
        configured
            .connect()
            .expect("a client")
            .global_version(PRIMARY),
        None
    );
}

/// `[selection] primary = true`: the primary selection passes from the client that
/// selected to the client with the keyboard, as the clipboard does.
#[test]
fn the_configured_primary_selection_passes_between_clients() {
    let (mut fixture, _dir) = configured("[selection]\nprimary = true\n");
    let mut source = fixture.connect().expect("a client");
    let mut target = fixture.connect().expect("a client");
    assert_eq!(source.global_version(PRIMARY), Some(1));
    source
        .create_primary_selection_device()
        .expect("a primary device");
    target
        .create_primary_selection_device()
        .expect("a primary device");
    fixture
        .map_toplevel(&mut source)
        .expect("a mapped toplevel");
    fixture
        .map_toplevel(&mut target)
        .expect("a mapped toplevel");
    fixture.click(10.0, 10.0);
    fixture.roundtrip(&mut source).expect("a roundtrip");
    source
        .set_primary_selection(MIME, COPIED)
        .expect("a selection");
    fixture.roundtrip(&mut source).expect("a roundtrip");

    fixture.click(80.0, 70.0);
    fixture
        .settle(&mut [&mut source, &mut target])
        .expect("settled");

    assert_eq!(
        target.primary_selection_mime_types(),
        Some(&[MIME.to_owned()][..])
    );
    let pipe = target.receive_primary_selection(MIME).expect("a receive");
    fixture
        .settle(&mut [&mut source, &mut target])
        .expect("settled");
    assert_eq!(read_all(&pipe), COPIED);
}

/// The primary selection is chosen when kokeWM starts: a reload that changes it keeps the
/// choice (with an INFO), since the clients bound what they were offered.
#[test]
fn a_reload_keeps_the_primary_selection_kokewm_started_with() {
    let (mut fixture, dir) = configured("[selection]\nprimary = false\n");
    fs::write(
        dir.path().join(CONFIG_FILE),
        "[selection]\nprimary = true\n",
    )
    .expect("written");

    let (reloaded, log) = capture(|| fixture.state_mut().reload_config());

    assert!(reloaded.is_ok());
    assert_eq!(
        log.lines("the primary selection changes when kokeWM starts again")
            .len(),
        1,
        "{log:?}"
    );
    assert_eq!(
        fixture.connect().expect("a client").global_version(PRIMARY),
        None
    );
}

/// Clients that use one seat take the first they are told of (Chromium). An agent's seat, made
/// long after the start, comes after the user's whatever the configuration removed.
#[test]
fn no_seat_comes_before_the_users_whatever_the_primary_selection_is() {
    for primary in [false, true] {
        let (mut fixture, _dir) = configured(&format!("[selection]\nprimary = {primary}\n"));
        let mut target = fixture.connect().expect("a client");
        fixture
            .map_toplevel(&mut target)
            .expect("a mapped toplevel");
        for grant in 1..=3 {
            let state = fixture.state_mut();
            let window = state.windows.world().stack[0];
            state
                .agent_prepare(grant, Scope::Window(window))
                .expect("a seat of its own");
        }
        let mut late = fixture.connect().expect("a client");
        assert_eq!(late.announced_globals("wl_seat"), 4);
        fixture.map_toplevel(&mut late).expect("a mapped toplevel");
        fixture.key(KEY_A, true);
        fixture.key(KEY_A, false);
        fixture.roundtrip(&mut late).expect("a roundtrip");
        assert_eq!(late.keys(), [(KEY_A, true), (KEY_A, false)], "{primary}");
    }
}
