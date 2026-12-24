// SPDX-License-Identifier: GPL-3.0-or-later
//! `ei` against `reis`'s client side, both ends on this thread (ADR-042).

use std::io::Read as _;
use std::os::fd::AsFd;

use koke_geom::{Point, Rect};
use reis::ei::connection::DisconnectReason;
use reis::enumflags2::BitFlags;
use reis::event::{Device, DeviceCapability, EiEvent};

use super::sender::{EiInput, EiSender};
use super::{Desk, EiGone, EiKeymap, Kinds, Modifiers, Region, Scroll};
use crate::testkit::ei_client::EiClient;

const BOTH: Kinds = Kinds {
    keyboard: true,
    pointer: true,
};
const KEYMAP: &str = "xkb_keymap { /* a test's */ };";

fn region(mapping_id: &str, x: i32, y: i32, scale: f64) -> Region {
    Region {
        mapping_id: mapping_id.into(),
        area: Rect::from_edges(x, y, x + 1920, y + 1080).expect("a rectangle"),
        scale,
    }
}

fn desk() -> Desk {
    Desk {
        regions: vec![region("DP-1", 0, 0, 1.0), region("DP-2", -1920, 200, 1.5)],
        keymap: Some(EiKeymap::new(KEYMAP).expect("a keymap file")),
        modifiers: Modifiers::default(),
    }
}

/// What the client did since the last call.
fn did(sender: &mut EiSender) -> Vec<EiInput> {
    let mut did = Vec::new();
    sender.read(&mut did).expect("a client that is there");
    did
}

/// What `sender` lets go as it follows the desktop to `desk`.
fn follow(sender: &mut EiSender, desk: Desk) -> Vec<EiInput> {
    let mut did = Vec::new();
    sender
        .follow(desk, &mut did)
        .expect("a client that is there");
    did
}

/// Both ends, after the handshake, the seat and its devices.
fn connected(kinds: Kinds, desk: Desk) -> (EiSender, EiClient) {
    let (mut sender, socket) = EiSender::open(kinds, desk).expect("a connection");
    let mut client = EiClient::sender(socket);
    for _ in 0..4 {
        client.pump();
        assert_eq!(did(&mut sender), []);
    }
    client.pump();
    (sender, client)
}

#[test]
fn a_client_is_offered_a_pointer_an_absolute_one_and_a_keyboard() {
    let (_sender, client) = connected(BOTH, desk());
    assert_eq!(client.devices().len(), 3);
    let absolute = client
        .device(DeviceCapability::PointerAbsolute)
        .expect("an absolute pointer");
    let regions: Vec<_> = absolute
        .regions()
        .iter()
        .map(|r| {
            (
                r.mapping_id.as_deref(),
                r.x,
                r.y,
                r.width,
                r.height,
                r.scale,
            )
        })
        .collect();
    // The layout begins at (-1920, 0): EI has it at (0, 0).
    assert_eq!(
        regions,
        [
            (Some("DP-1"), 1920, 0, 1920, 1080, 1.0),
            (Some("DP-2"), 0, 200, 1920, 1080, 1.5),
        ]
    );
    let keyboard = client
        .device(DeviceCapability::Keyboard)
        .expect("a keyboard");
    let keymap = keyboard.keymap().expect("a keymap");
    assert_eq!(keymap.size as usize, KEYMAP.len());
    assert_eq!(read_on(keyboard), KEYMAP);
}

/// The keymap `keyboard` came with, read from where its descriptor stands.
fn read_on(keyboard: &Device) -> String {
    let keymap = keyboard.keymap().expect("a keymap");
    let mut file = std::fs::File::from(keymap.fd.as_fd().try_clone_to_owned().unwrap());
    let mut text = String::new();
    file.read_to_string(&mut text).unwrap();
    let text = text.strip_suffix('\0');
    text.expect("a NUL after the text").to_owned()
}

/// Clients share kokeWM's keymap, not the place where they read it.
#[test]
fn each_client_reads_the_keymap_from_its_start() {
    let desk = desk();
    let ends = [(); 2].map(|()| connected(BOTH, desk.clone()));
    for (_, client) in &ends {
        let keyboard = client.device(DeviceCapability::Keyboard).unwrap();
        assert_eq!(read_on(keyboard), KEYMAP);
    }
}

#[test]
fn only_the_kinds_the_user_let_are_offered() {
    let keyboard = Kinds {
        keyboard: true,
        pointer: false,
    };
    let (_sender, client) = connected(keyboard, desk());
    let [device] = client.devices() else {
        panic!("one device: {:?}", client.devices());
    };
    assert!(device.has_capability(DeviceCapability::Keyboard));
}

#[test]
fn what_an_emulating_device_does_comes_out_in_the_desktops_coordinates() {
    let (mut sender, mut client) = connected(BOTH, desk());
    client.key(30, true);
    assert_eq!(did(&mut sender), [], "it does not emulate yet");
    for capability in [
        DeviceCapability::Keyboard,
        DeviceCapability::Pointer,
        DeviceCapability::PointerAbsolute,
    ] {
        client.start(capability);
    }
    client.key(30, true);
    client.key(30, true);
    client.key(30, false);
    client.key(30, false);
    client.motion(1.5, -2.0);
    client.motion_absolute(10.0, 250.0);
    client.motion_absolute(10.0, 100.0);
    client.button(DeviceCapability::Pointer, 0x110, true);
    let key = |pressed| EiInput::Key { code: 30, pressed };
    assert_eq!(
        did(&mut sender),
        [
            key(true),
            key(false),
            EiInput::Motion { dx: 1.5, dy: -2.0 },
            // On DP-2, whose corner is (-1920, 200); (10, 100) is over it, in no output.
            EiInput::MotionAbsolute(Point::new(-1910.0, 250.0)),
            EiInput::Button {
                code: 0x110,
                pressed: true
            },
        ]
    );
}

#[test]
fn a_frames_scrolls_are_one_scroll() {
    let (mut sender, mut client) = connected(BOTH, desk());
    client.start(DeviceCapability::Pointer);
    client.scroll(|scroll| {
        scroll.scroll(0.0, 15.0);
        scroll.scroll_discrete(0, 120);
    });
    client.scroll(|scroll| scroll.scroll_stop(0, 1, 0));
    assert_eq!(
        did(&mut sender),
        [
            EiInput::Scroll(Scroll {
                smooth: [0.0, 15.0],
                v120: [0, 120],
                stop: [false; 2],
            }),
            EiInput::Scroll(Scroll {
                stop: [false, true],
                ..Scroll::default()
            }),
        ]
    );
}

#[test]
fn a_stopped_device_keeps_its_keys_down_and_a_replaced_one_lets_them_go() {
    let (mut sender, mut client) = connected(BOTH, desk());
    client.start(DeviceCapability::Keyboard);
    client.key(42, true);
    client.stop(DeviceCapability::Keyboard);
    let held = EiInput::Key {
        code: 42,
        pressed: true,
    };
    assert_eq!(did(&mut sender), [held]);
    let desk = Desk {
        keymap: Some(EiKeymap::new("xkb_keymap { /* another */ };").unwrap()),
        ..desk()
    };
    let up = EiInput::Key {
        code: 42,
        pressed: false,
    };
    assert_eq!(follow(&mut sender, desk), [up]);
    client.pump();
    let keyboard = client
        .device(DeviceCapability::Keyboard)
        .expect("a new one");
    assert_ne!(keyboard.keymap().unwrap().size as usize, KEYMAP.len());
    assert_eq!(client.devices().len(), 3);
}

#[test]
fn new_outputs_replace_only_the_absolute_pointer() {
    let (mut sender, mut client) = connected(BOTH, desk());
    client.take_events();
    let one = Desk {
        regions: vec![region("DP-1", 0, 0, 1.0)],
        ..desk()
    };
    assert_eq!(follow(&mut sender, one.clone()), []);
    client.pump();
    let changed: Vec<_> = client
        .take_events()
        .iter()
        .filter_map(|event| match event {
            EiEvent::DeviceAdded(e) => Some((true, e.device.name()?.to_owned())),
            EiEvent::DeviceRemoved(e) => Some((false, e.device.name()?.to_owned())),
            _ => None,
        })
        .collect();
    let absolute = "kokeWM virtual absolute pointer".to_owned();
    assert_eq!(changed, [(false, absolute.clone()), (true, absolute)]);
    let none = Desk {
        regions: Vec::new(),
        ..one
    };
    follow(&mut sender, none);
    client.pump();
    assert!(client.device(DeviceCapability::PointerAbsolute).is_none());
}

#[test]
fn the_seats_modifiers_are_told_when_they_change() {
    let (mut sender, mut client) = connected(BOTH, desk());
    client.take_events();
    let modifiers = Modifiers {
        depressed: 1,
        latched: 0,
        locked: 2,
        group: 1,
    };
    let desk = Desk {
        modifiers,
        ..desk()
    };
    follow(&mut sender, desk.clone());
    follow(&mut sender, desk);
    client.pump();
    let events = client.take_events();
    let [EiEvent::KeyboardModifiers(told)] = &events[..] else {
        panic!("the modifiers once: {events:?}");
    };
    assert_eq!(
        (told.depressed, told.latched, told.locked, told.group),
        (1, 0, 2, 1)
    );
}

/// The server greets a client before it says anything: some wait for that.
#[test]
fn a_new_client_is_greeted_first() {
    let (_sender, socket) = EiSender::open(BOTH, desk()).unwrap();
    let mut socket = std::os::unix::net::UnixStream::from(socket);
    socket.set_nonblocking(true).unwrap();
    assert!(socket.read(&mut [0; 64]).expect("a greeting") > 0);
}

/// A client that asks when what it sent was done hears so after what came of it: the devices
/// it bound, and the modifiers its key made.
#[test]
fn a_sync_is_answered_after_what_came_before_it() {
    const KEY_LEFTSHIFT: u32 = 42;
    let mut desk = desk();
    let (mut sender, mut client) = connected(BOTH, desk.clone());
    client.bind(BitFlags::empty());
    assert_eq!(did(&mut sender), []);
    client.pump();
    client.take_events();

    client.bind(DeviceCapability::Keyboard.into());
    client.sync();
    client.bind(BitFlags::empty());
    client.sync();
    assert_eq!(did(&mut sender), []);
    client.pump();
    assert!(client.answers().is_empty());
    follow(&mut sender, desk.clone());
    client.pump();
    let answers = client.answers().to_vec();
    let added = |event: &EiEvent| match event {
        EiEvent::DeviceAdded(_) => Some(true),
        EiEvent::DeviceRemoved(_) => Some(false),
        _ => None,
    };
    let events = client.take_events();
    let devices: Vec<_> = events.iter().filter_map(added).collect();
    assert_eq!(devices, [true, false], "{events:?}");
    assert_eq!(answers, [events.len(); 2]);

    client.bind(DeviceCapability::Keyboard.into());
    did(&mut sender);
    client.pump();
    client.start(DeviceCapability::Keyboard);
    client.key(KEY_LEFTSHIFT, true);
    client.sync();
    client.take_events();
    let shift = EiInput::Key {
        code: KEY_LEFTSHIFT,
        pressed: true,
    };
    assert_eq!(did(&mut sender), [shift]);
    desk.modifiers.depressed = 1;
    follow(&mut sender, desk);
    client.pump();
    assert_eq!(client.answers(), [1]);
    let events = client.take_events();
    assert!(matches!(&events[..], [EiEvent::KeyboardModifiers(_)]));
}

#[test]
fn a_client_that_asks_for_the_other_direction_is_refused() {
    let (mut sender, socket) = EiSender::open(BOTH, desk()).unwrap();
    let mut client = EiClient::receiver(socket);
    client.pump();
    assert!(matches!(
        sender.read(&mut Vec::new()),
        Err(EiGone::Direction)
    ));
    drop(sender);
    client.pump();
    assert!(!client.pump(), "the socket is closed");
}

#[test]
fn a_dropped_connection_ends_the_client_also_under_a_duplicate_descriptor() {
    let (sender, mut client) = connected(BOTH, desk());
    let polled = sender.as_fd().try_clone_to_owned().unwrap();
    drop(sender);
    client.pump();
    assert!(!client.pump());
    assert_eq!(told_why(&mut client), DisconnectReason::Disconnected);
    drop(polled);
}

/// Why the client was told that its connection is over.
fn told_why(client: &mut EiClient) -> DisconnectReason {
    let ended = |event: EiEvent| match event {
        EiEvent::Disconnected(why) => Some(why.reason),
        _ => None,
    };
    let mut events = client.take_events().into_iter();
    events.find_map(ended).expect("it is told")
}

/// A client whose connection kokeWM ends for what it did can find out what that was.
#[test]
fn a_client_is_told_why_it_is_over() {
    let (mut sender, mut client) = connected(BOTH, desk());
    // Its seat has no touch.
    client.request_device(DeviceCapability::Touch.into());
    let over = sender.read(&mut Vec::new());
    assert!(matches!(over, Err(EiGone::Protocol(_))), "{over:?}");
    drop(sender);
    client.pump();
    assert_eq!(told_why(&mut client), DisconnectReason::Protocol);
}

#[test]
fn a_client_that_leaves_or_floods_is_over() {
    let (mut sender, client) = connected(BOTH, desk());
    drop(client);
    assert!(matches!(sender.read(&mut Vec::new()), Err(EiGone::Left)));

    let desk = desk();
    let (mut sender, mut client) = connected(BOTH, desk.clone());
    client.start(DeviceCapability::Pointer);
    let over = until_over(&mut sender, &desk, || {
        client.unframed(DeviceCapability::Pointer, |device| {
            let pointer = device.interface::<reis::ei::Pointer>().unwrap();
            (0..100).for_each(|_| pointer.motion_relative(1.0, 0.0));
        });
    });
    assert!(matches!(over, EiGone::Flood), "{over:?}");
}

/// The end of the connection while the client does `again` and again, on a desktop that stays
/// as it is.
fn until_over(sender: &mut EiSender, desk: &Desk, mut again: impl FnMut()) -> EiGone {
    for _ in 0..1000 {
        again();
        let mut did = Vec::new();
        let read = sender.read(&mut did);
        if let Err(e) = read.and_then(|()| sender.follow(desk.clone(), &mut did)) {
            return e;
        }
    }
    panic!("the connection goes on");
}

/// What a client that does not read is to be sent is not kept without end: neither the
/// answers to what it asks nor the devices of its binds.
#[test]
fn a_client_that_does_not_read_is_over() {
    let desk = desk();
    let (mut sender, client) = connected(BOTH, desk.clone());
    let over = until_over(&mut sender, &desk, || client.ask_again(400));
    assert!(matches!(over, EiGone::Flood), "{over:?}");

    let (mut sender, client) = connected(BOTH, desk.clone());
    let over = until_over(&mut sender, &desk, || client.bind_again(100));
    assert!(matches!(over, EiGone::Flood), "{over:?}");
}

/// kokeWM keeps no descriptor a client sends along.
#[test]
fn a_descriptor_that_comes_along_is_closed() {
    let (mut sender, socket) = EiSender::open(BOTH, desk()).unwrap();
    let (mut kept, sent) = std::io::pipe().unwrap();
    let fds = [sent.as_fd()];
    let mut space = [std::mem::MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
    let mut with = rustix::net::SendAncillaryBuffer::new(&mut space);
    assert!(with.push(rustix::net::SendAncillaryMessage::ScmRights(&fds)));
    // One byte of a message: the client is there still.
    let piece = [std::io::IoSlice::new(&[0])];
    let flags = rustix::net::SendFlags::empty();
    rustix::net::sendmsg(&socket, &piece, &mut with, flags).unwrap();
    drop(sent);
    assert_eq!(did(&mut sender), []);
    assert_eq!(kept.read(&mut [0]).unwrap(), 0, "no writer is left");
}

#[test]
fn what_a_client_did_before_it_left_counts() {
    let (mut sender, mut client) = connected(BOTH, desk());
    client.start(DeviceCapability::Keyboard);
    client.key(30, true);
    client.key(30, false);
    client.leave();
    let mut did = Vec::new();
    assert!(matches!(sender.read(&mut did), Err(EiGone::Left)));
    let key = |pressed| EiInput::Key { code: 30, pressed };
    assert_eq!(did, [key(true), key(false)]);
}

/// A client that wrote more than one read takes and went is read to its end, though it can be
/// told nothing any more.
#[test]
fn all_a_client_wrote_before_it_went_counts() {
    const PRESSES: usize = 500;
    let (mut sender, mut client) = connected(BOTH, desk());
    client.start(DeviceCapability::Keyboard);
    client.tap(30, PRESSES);
    drop(client);
    let mut did = Vec::new();
    sender.read(&mut did).expect("more to read");
    let first = did.len();
    let modifiers = Modifiers {
        depressed: 1,
        ..Modifiers::default()
    };
    let desk = Desk {
        modifiers,
        ..desk()
    };
    sender.follow(desk, &mut did).expect("more to read");
    let over = (0..100).find_map(|_| sender.read(&mut did).err());
    assert!(matches!(over, Some(EiGone::Left)), "{over:?}");
    assert!(first < did.len(), "one read is not all of it");
    assert_eq!(did.len(), PRESSES * 2);
}

/// A device the client closed does not come back with the desktop's next change, and a code
/// no device has is nothing.
#[test]
fn a_closed_device_stays_closed_and_an_unknown_code_is_nothing() {
    let (mut sender, mut client) = connected(BOTH, desk());
    client.start(DeviceCapability::Keyboard);
    client.key(0x300, true);
    assert_eq!(did(&mut sender), []);
    client.key(30, true);
    client.close(DeviceCapability::Keyboard);
    let key = |pressed| EiInput::Key { code: 30, pressed };
    assert_eq!(did(&mut sender), [key(true), key(false)]);
    client.pump();
    let modifiers = Modifiers {
        depressed: 1,
        ..Modifiers::default()
    };
    follow(
        &mut sender,
        Desk {
            modifiers,
            ..desk()
        },
    );
    client.pump();
    assert!(client.device(DeviceCapability::Keyboard).is_none());
    client.request_device(DeviceCapability::Keyboard.into());
    assert_eq!(did(&mut sender), []);
    client.pump();
    assert!(client.device(DeviceCapability::Keyboard).is_some());
    client.close(DeviceCapability::Keyboard);
    assert_eq!(did(&mut sender), []);
    client.bind_again(1);
    assert_eq!(did(&mut sender), []);
    client.pump();
    assert!(client.device(DeviceCapability::Keyboard).is_some());
}

/// A client may ask for one capability after another: its device is made anew with them all,
/// and what it held is let go of.
#[test]
fn a_device_has_what_was_bound_last() {
    let (mut sender, mut client) = connected(BOTH, desk());
    let pointer = DeviceCapability::Pointer;
    client.bind(pointer.into());
    assert_eq!(did(&mut sender), []);
    client.pump();
    assert_eq!(client.devices().len(), 1);
    assert!(client.device(DeviceCapability::Button).is_none());

    client.bind(pointer | DeviceCapability::Button);
    assert_eq!(did(&mut sender), []);
    client.pump();
    assert_eq!(client.devices().len(), 1);
    client.start(pointer);
    client.button(pointer, 0x110, true);
    client.bind(pointer | DeviceCapability::Button | DeviceCapability::Scroll);
    let button = |pressed| EiInput::Button {
        code: 0x110,
        pressed,
    };
    assert_eq!(did(&mut sender), [button(true), button(false)]);
    client.pump();
    assert!(client.device(DeviceCapability::Scroll).is_some());
}

#[test]
fn a_client_that_gives_the_seat_back_is_over() {
    let (mut sender, client) = connected(BOTH, desk());
    client.release_seat();
    let over = sender.read(&mut Vec::new());
    assert!(matches!(over, Err(EiGone::Left)), "{over:?}");
}
