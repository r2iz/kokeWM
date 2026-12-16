// SPDX-License-Identifier: GPL-3.0-or-later
//! input-method-v2 as a [`TestClient`] uses it: one input method (`zwp_input_method_v2`) at
//! a time, the requests it makes, its keyboard grab and its popup surfaces (their buffers,
//! frame callbacks and what they were told), and the events each received. The client must
//! hold the input method's privilege for the global to be there.

use wayland_client::protocol::wl_callback::{self, WlCallback};
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum, delegate_noop};
use wayland_protocols_misc::zwp_input_method_v2::client::{
    zwp_input_method_keyboard_grab_v2::{self, ZwpInputMethodKeyboardGrabV2},
    zwp_input_method_manager_v2::ZwpInputMethodManagerV2,
    zwp_input_method_v2::{self, ZwpInputMethodV2},
    zwp_input_popup_surface_v2::{self, ZwpInputPopupSurfaceV2},
};

use super::seat::read_keymap;
use super::{
    ClientError, Events, PreferredScales, ShmBuffer, ShmContents, TestClient, commit_buffer,
};

/// A request of an input method, as [`TestClient::input_method_requests`] makes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImRequest<'a> {
    /// `commit_string`.
    CommitString(&'a str),
    /// `set_preedit_string`.
    Preedit {
        /// The text being composed.
        text: &'a str,
        /// Where the cursor starts in it.
        cursor_begin: i32,
        /// Where the cursor ends in it.
        cursor_end: i32,
    },
    /// `delete_surrounding_text`.
    DeleteSurrounding {
        /// Bytes before the cursor.
        before: u32,
        /// Bytes after the cursor.
        after: u32,
    },
    /// `commit`, with the number of `done` events received as its serial.
    Commit,
}

/// An event the input method received.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImEvent {
    /// `activate`.
    Activate,
    /// `deactivate`.
    Deactivate,
    /// `surrounding_text`.
    SurroundingText {
        /// The text around the cursor.
        text: String,
        /// Where the cursor is.
        cursor: u32,
        /// The other end of the selection.
        anchor: u32,
    },
    /// `text_change_cause`: by the input method, or by anything else.
    ChangeCause {
        /// The input method changed the text.
        by_input_method: bool,
    },
    /// `content_type`, as the protocol's numbers.
    ContentType {
        /// The `content_hint` bits.
        hint: u32,
        /// The `content_purpose` value.
        purpose: u32,
    },
    /// `done`.
    Done,
    /// `unavailable`.
    Unavailable,
}

/// An event the input method's keyboard grab received.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GrabEvent {
    /// `keymap`: its text (an empty one for `no_keymap`).
    Keymap(String),
    /// `repeat_info`: `rate` keys a second after `delay` milliseconds.
    RepeatInfo {
        /// Keys a second.
        rate: i32,
        /// Milliseconds before the repeat.
        delay: i32,
    },
    /// `modifiers`.
    Modifiers {
        /// The held modifiers.
        depressed: u32,
        /// The latched modifiers.
        latched: u32,
        /// The locked modifiers.
        locked: u32,
        /// The layout.
        group: u32,
    },
    /// `key`: a key (an evdev code) pressed or released.
    Key {
        /// The key.
        key: u32,
        /// Pressed, or released.
        pressed: bool,
    },
}

/// A popup surface of the client's input method.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClientInputPopup(usize);

/// One popup surface: its wl_surface (kept for the next popup on it) and its latest buffer,
/// its role object while it exists, the text input rectangles it was told, and how many of
/// its frame callbacks were answered.
struct Popup {
    surface: WlSurface,
    buffer: Option<ShmBuffer>,
    object: Option<ZwpInputPopupSurfaceV2>,
    rectangles: Vec<[i32; 4]>,
    frames_done: usize,
}

/// The user data of a popup surface's frame callback: the popup it was requested for.
struct InputPopupFrame(usize);

/// The input method objects of a client and what they received.
#[derive(Default)]
pub(super) struct InputMethods {
    pub(super) manager: Option<ZwpInputMethodManagerV2>,
    input_method: Option<ZwpInputMethodV2>,
    events: Vec<ImEvent>,
    /// The `done` events received: the serial of a commit.
    dones: u32,
    grab: Option<ZwpInputMethodKeyboardGrabV2>,
    /// What every grab received while the client held it, in order.
    grab_events: Vec<GrabEvent>,
    popups: Vec<Popup>,
    /// The input method lets go of its grab and its virtual keyboard at the `done` after a
    /// `deactivate` ([`TestClient::let_go_at_deactivation`]).
    lets_go: bool,
    /// A `deactivate` came since the last `done`.
    deactivated: bool,
}

impl InputMethods {
    /// The wl_surface of `popup`.
    pub(super) fn popup_surface(&self, popup: ClientInputPopup) -> Option<&WlSurface> {
        self.popups.get(popup.0).map(|entry| &entry.surface)
    }

    /// The popup whose surface `surface` is.
    pub(super) fn popup_of(&self, surface: &WlSurface) -> Option<ClientInputPopup> {
        self.popups
            .iter()
            .position(|entry| entry.surface == *surface)
            .map(ClientInputPopup)
    }
}

impl TestClient {
    /// Creates the client's input method on the seat (`get_input_method`), in place of the
    /// one it destroyed.
    pub fn create_input_method(&mut self) -> Result<(), ClientError> {
        let qh = self.queue.handle();
        let seat = self
            .events
            .seat
            .clone()
            .ok_or(ClientError::MissingGlobal("wl_seat"))?;
        let methods = &mut self.events.input_methods;
        let manager = methods
            .manager
            .as_ref()
            .ok_or(ClientError::MissingGlobal("zwp_input_method_manager_v2"))?;
        methods.input_method = Some(manager.get_input_method(&seat, &qh, ()));
        methods.dones = 0;
        Ok(())
    }

    /// Makes `requests` of the input method, in order.
    pub fn input_method_requests(&mut self, requests: &[ImRequest<'_>]) -> Result<(), ClientError> {
        let methods = &self.events.input_methods;
        let input_method = methods
            .input_method
            .as_ref()
            .ok_or(ClientError::NoInputMethod)?;
        for request in requests {
            match *request {
                ImRequest::CommitString(text) => input_method.commit_string(text.to_owned()),
                ImRequest::Preedit {
                    text,
                    cursor_begin,
                    cursor_end,
                } => input_method.set_preedit_string(text.to_owned(), cursor_begin, cursor_end),
                ImRequest::DeleteSurrounding { before, after } => {
                    input_method.delete_surrounding_text(before, after);
                }
                ImRequest::Commit => input_method.commit(methods.dones),
            }
        }
        Ok(())
    }

    /// Takes the events the input method received since they were last taken, in order.
    pub fn take_input_method_events(&mut self) -> Vec<ImEvent> {
        std::mem::take(&mut self.events.input_methods.events)
    }

    /// Destroys the input method.
    pub fn destroy_input_method(&mut self) {
        if let Some(input_method) = self.events.input_methods.input_method.take() {
            input_method.destroy();
        }
    }

    /// Grabs the keyboard (`grab_keyboard`) with a new grab, releasing the one it had.
    pub fn grab_keyboard(&mut self) -> Result<(), ClientError> {
        let qh = self.queue.handle();
        let methods = &mut self.events.input_methods;
        let input_method = methods
            .input_method
            .as_ref()
            .ok_or(ClientError::NoInputMethod)?;
        let grab = input_method.grab_keyboard(&qh, ());
        if let Some(old) = methods.grab.replace(grab) {
            old.release();
        }
        Ok(())
    }

    /// Releases the keyboard grab.
    pub fn release_keyboard_grab(&mut self) {
        if let Some(grab) = self.events.input_methods.grab.take() {
            grab.release();
        }
    }

    /// From now on the input method lets go at each deactivation as fcitx5 does (m2-plan
    /// I7, I8): at the `done` after a `deactivate` it releases its keyboard grab and
    /// destroys its virtual keyboard at once, within the dispatch, so that the events still
    /// on their way to the grab are discarded.
    pub fn let_go_at_deactivation(&mut self) {
        self.events.input_methods.lets_go = true;
    }

    /// Takes the events the keyboard grabs received since they were last taken, in order.
    /// An event that reaches a grab after the client released it is discarded, as
    /// libwayland discards it.
    pub fn take_grab_events(&mut self) -> Vec<GrabEvent> {
        std::mem::take(&mut self.events.input_methods.grab_events)
    }

    /// Makes a popup surface of the input method on a new white `size` surface.
    pub fn create_input_popup(
        &mut self,
        size: (i32, i32),
    ) -> Result<ClientInputPopup, ClientError> {
        let qh = self.queue.handle();
        let shm = self.events.shm()?;
        let id = self.events.next_shm_id();
        let contents = ShmContents::White {
            width: size.0,
            height: size.1,
        };
        let buffer = ShmBuffer::new(&shm, &qh, contents, id)?;
        let popup = self.create_input_popup_without_buffer()?;
        let entry = &mut self.events.input_methods.popups[popup.0];
        commit_buffer(&entry.surface, &buffer.buffer);
        entry.buffer = Some(buffer);
        Ok(popup)
    }

    /// Makes a popup surface of the input method on a new surface without a buffer (as a
    /// popup whose client waits to learn its scale before it draws).
    pub fn create_input_popup_without_buffer(&mut self) -> Result<ClientInputPopup, ClientError> {
        let qh = self.queue.handle();
        let compositor = self.events.compositor()?;
        let surface = compositor.create_surface(&qh, ());
        let methods = &mut self.events.input_methods;
        let input_method = methods
            .input_method
            .as_ref()
            .ok_or(ClientError::NoInputMethod)?;
        let key = methods.popups.len();
        let object = input_method.get_input_popup_surface(&surface, &qh, key);
        methods.popups.push(Popup {
            surface,
            buffer: None,
            object: Some(object),
            rectangles: Vec::new(),
            frames_done: 0,
        });
        Ok(ClientInputPopup(key))
    }

    /// Attaches a new buffer of `contents` to `popup`'s surface and commits it, all of it
    /// damaged (a viewport set before applies with it).
    pub fn attach_input_popup(
        &mut self,
        popup: ClientInputPopup,
        contents: ShmContents,
    ) -> Result<(), ClientError> {
        let qh = self.queue.handle();
        let shm = self.events.shm()?;
        let id = self.events.next_shm_id();
        let buffer = ShmBuffer::new(&shm, &qh, contents, id)?;
        let entry = self
            .events
            .input_methods
            .popups
            .get_mut(popup.0)
            .ok_or(ClientError::UnknownInputPopup)?;
        entry.surface.attach(Some(&buffer.buffer), 0, 0);
        entry.surface.damage(0, 0, i32::MAX, i32::MAX);
        entry.surface.commit();
        if let Some(old) = entry.buffer.replace(buffer) {
            old.destroy();
        }
        Ok(())
    }

    /// Requests a frame callback on `popup`'s surface and commits (nothing else changes).
    pub fn request_input_popup_frame(
        &mut self,
        popup: ClientInputPopup,
    ) -> Result<(), ClientError> {
        let qh = self.queue.handle();
        let entry = self
            .events
            .input_methods
            .popups
            .get(popup.0)
            .ok_or(ClientError::UnknownInputPopup)?;
        entry.surface.frame(&qh, InputPopupFrame(popup.0));
        entry.surface.commit();
        Ok(())
    }

    /// How many frame callbacks of `popup`'s surface the compositor answered.
    pub fn input_popup_frames_done(&self, popup: ClientInputPopup) -> usize {
        self.events
            .input_methods
            .popups
            .get(popup.0)
            .map_or(0, |entry| entry.frames_done)
    }

    /// The `wl_output.name` of each output `popup`'s surface is on (entered and not left),
    /// sorted.
    pub fn input_popup_output_names(&self, popup: ClientInputPopup) -> Vec<String> {
        self.events
            .input_methods
            .popup_surface(popup)
            .map_or_else(Vec::new, |surface| {
                self.events.entered_output_names(surface)
            })
    }

    /// What `popup`'s surface was told to draw at.
    pub fn input_popup_preferred_scales(&self, popup: ClientInputPopup) -> PreferredScales {
        self.events
            .input_methods
            .popup_surface(popup)
            .map_or_else(PreferredScales::default, |surface| {
                self.events.scales.told(surface)
            })
    }

    /// Destroys the role object of `popup`, keeping its surface.
    pub fn destroy_input_popup(&mut self, popup: ClientInputPopup) {
        if let Some(object) = self
            .events
            .input_methods
            .popups
            .get_mut(popup.0)
            .and_then(|popup| popup.object.take())
        {
            object.destroy();
        }
    }

    /// Makes `popup`'s surface a popup surface of the input method again, as fcitx5 does
    /// for each of its popups.
    pub fn recreate_input_popup(&mut self, popup: ClientInputPopup) -> Result<(), ClientError> {
        let qh = self.queue.handle();
        let methods = &mut self.events.input_methods;
        let input_method = methods
            .input_method
            .clone()
            .ok_or(ClientError::NoInputMethod)?;
        let entry = methods
            .popups
            .get_mut(popup.0)
            .ok_or(ClientError::UnknownInputPopup)?;
        let object = input_method.get_input_popup_surface(&entry.surface, &qh, popup.0);
        if let Some(old) = entry.object.replace(object) {
            old.destroy();
        }
        Ok(())
    }

    /// The text input rectangles `popup` was told, in order, as `[x, y, width, height]`.
    pub fn input_popup_rectangles(&self, popup: ClientInputPopup) -> Vec<[i32; 4]> {
        self.events
            .input_methods
            .popups
            .get(popup.0)
            .map_or_else(Vec::new, |popup| popup.rectangles.clone())
    }
}

impl Dispatch<ZwpInputMethodV2, ()> for Events {
    fn event(
        events: &mut Self,
        _: &ZwpInputMethodV2,
        event: zwp_input_method_v2::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let methods = &mut events.input_methods;
        let event = match event {
            zwp_input_method_v2::Event::Activate => ImEvent::Activate,
            zwp_input_method_v2::Event::Deactivate => {
                methods.deactivated = true;
                ImEvent::Deactivate
            }
            zwp_input_method_v2::Event::SurroundingText {
                text,
                cursor,
                anchor,
            } => ImEvent::SurroundingText {
                text,
                cursor,
                anchor,
            },
            zwp_input_method_v2::Event::TextChangeCause { cause } => ImEvent::ChangeCause {
                by_input_method: u32::from(cause) == 0,
            },
            zwp_input_method_v2::Event::ContentType { hint, purpose } => ImEvent::ContentType {
                hint: u32::from(hint),
                purpose: u32::from(purpose),
            },
            zwp_input_method_v2::Event::Done => {
                methods.dones += 1;
                if std::mem::take(&mut methods.deactivated) && methods.lets_go {
                    if let Some(grab) = methods.grab.take() {
                        grab.release();
                    }
                    events.virtual_keyboards.destroy();
                }
                ImEvent::Done
            }
            zwp_input_method_v2::Event::Unavailable => ImEvent::Unavailable,
            _ => return,
        };
        events.input_methods.events.push(event);
    }
}

impl Dispatch<ZwpInputMethodKeyboardGrabV2, ()> for Events {
    fn event(
        events: &mut Self,
        grab: &ZwpInputMethodKeyboardGrabV2,
        event: zwp_input_method_keyboard_grab_v2::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if events.input_methods.grab.as_ref() != Some(grab) {
            return;
        }
        let event = match event {
            zwp_input_method_keyboard_grab_v2::Event::Keymap { fd, size, .. } => {
                GrabEvent::Keymap(read_keymap(fd, size))
            }
            zwp_input_method_keyboard_grab_v2::Event::RepeatInfo { rate, delay } => {
                GrabEvent::RepeatInfo { rate, delay }
            }
            zwp_input_method_keyboard_grab_v2::Event::Modifiers {
                mods_depressed,
                mods_latched,
                mods_locked,
                group,
                ..
            } => GrabEvent::Modifiers {
                depressed: mods_depressed,
                latched: mods_latched,
                locked: mods_locked,
                group,
            },
            zwp_input_method_keyboard_grab_v2::Event::Key { key, state, .. } => GrabEvent::Key {
                key,
                pressed: matches!(
                    state,
                    WEnum::Value(wayland_client::protocol::wl_keyboard::KeyState::Pressed)
                ),
            },
            _ => return,
        };
        events.input_methods.grab_events.push(event);
    }
}

impl Dispatch<ZwpInputPopupSurfaceV2, usize> for Events {
    fn event(
        events: &mut Self,
        _: &ZwpInputPopupSurfaceV2,
        event: zwp_input_popup_surface_v2::Event,
        key: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwp_input_popup_surface_v2::Event::TextInputRectangle {
            x,
            y,
            width,
            height,
        } = event
            && let Some(popup) = events.input_methods.popups.get_mut(*key)
        {
            popup.rectangles.push([x, y, width, height]);
        }
    }
}

impl Dispatch<WlCallback, InputPopupFrame> for Events {
    fn event(
        events: &mut Self,
        _: &WlCallback,
        event: wl_callback::Event,
        frame: &InputPopupFrame,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_callback::Event::Done { .. } = event
            && let Some(entry) = events.input_methods.popups.get_mut(frame.0)
        {
            entry.frames_done += 1;
        }
    }
}

delegate_noop!(Events: ignore ZwpInputMethodManagerV2);
