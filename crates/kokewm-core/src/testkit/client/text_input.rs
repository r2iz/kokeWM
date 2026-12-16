// SPDX-License-Identifier: GPL-3.0-or-later
//! text-input-v3 as a [`TestClient`] uses it: its text inputs (`zwp_text_input_v3`), the
//! requests it makes of them, and the events each received.

use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_manager_v3::ZwpTextInputManagerV3;
use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_v3::{
    self, ChangeCause, ContentHint, ContentPurpose, ZwpTextInputV3,
};

use super::{ClientError, ClientSurface, Events, TestClient};

/// A text input created by a [`TestClient`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClientTextInput(usize);

/// A request of a text input, as [`TestClient::text_input_requests`] makes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextInputRequest<'a> {
    /// `enable`.
    Enable,
    /// `disable`.
    Disable,
    /// `set_surrounding_text`: `cursor` and `anchor` are byte offsets into `text`.
    SurroundingText {
        /// The text around the cursor.
        text: &'a str,
        /// Where the cursor is.
        cursor: i32,
        /// The other end of the selection.
        anchor: i32,
    },
    /// `set_text_change_cause`: by the input method, or by anything else.
    ChangeCause {
        /// The input method changed the text.
        by_input_method: bool,
    },
    /// `set_content_type`, as the protocol's numbers.
    ContentType {
        /// The `content_hint` bits.
        hint: u32,
        /// The `content_purpose` value.
        purpose: u32,
    },
    /// `set_cursor_rectangle`, in the surface's coordinates.
    CursorRectangle {
        /// Where, across.
        x: i32,
        /// Where, down.
        y: i32,
        /// How wide.
        width: i32,
        /// How high.
        height: i32,
    },
    /// `commit`.
    Commit,
}

/// An event a text input received. Surfaces are named as the client knows them (`None`: a
/// surface that is none of its own it knows).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextInputEvent {
    /// `enter`.
    Enter(Option<ClientSurface>),
    /// `leave`.
    Leave(Option<ClientSurface>),
    /// `preedit_string`.
    Preedit {
        /// The text being composed (`None`: the protocol's null).
        text: Option<String>,
        /// Where the cursor starts in it.
        cursor_begin: i32,
        /// Where the cursor ends in it.
        cursor_end: i32,
    },
    /// `commit_string` (`None`: the protocol's null).
    Commit(Option<String>),
    /// `delete_surrounding_text`.
    Delete {
        /// Bytes before the cursor.
        before: u32,
        /// Bytes after the cursor.
        after: u32,
    },
    /// `done`.
    Done(u32),
}

/// The text-input objects of a client and what they received.
#[derive(Default)]
pub(super) struct TextInputs {
    pub(super) manager: Option<ZwpTextInputManagerV3>,
    /// Each text input (`None` once destroyed), its events since they were last taken, and
    /// for each `done` it received, how many keys the client had received before it.
    inputs: Vec<(Option<ZwpTextInputV3>, Vec<TextInputEvent>, Vec<usize>)>,
}

impl TestClient {
    /// Creates a text input on the seat (`zwp_text_input_manager_v3.get_text_input`).
    pub fn text_input(&mut self) -> Result<ClientTextInput, ClientError> {
        let qh = self.queue.handle();
        let seat = self
            .events
            .seat
            .clone()
            .ok_or(ClientError::MissingGlobal("wl_seat"))?;
        let inputs = &mut self.events.text_inputs;
        let manager = inputs
            .manager
            .as_ref()
            .ok_or(ClientError::MissingGlobal("zwp_text_input_manager_v3"))?;
        let key = inputs.inputs.len();
        let text_input = manager.get_text_input(&seat, &qh, key);
        inputs
            .inputs
            .push((Some(text_input), Vec::new(), Vec::new()));
        Ok(ClientTextInput(key))
    }

    /// Makes `requests` of `text_input`, in order.
    pub fn text_input_requests(
        &mut self,
        text_input: ClientTextInput,
        requests: &[TextInputRequest<'_>],
    ) -> Result<(), ClientError> {
        let proxy = self
            .events
            .text_inputs
            .inputs
            .get(text_input.0)
            .and_then(|(proxy, _, _)| proxy.as_ref())
            .ok_or(ClientError::UnknownTextInput)?;
        for request in requests {
            match *request {
                TextInputRequest::Enable => proxy.enable(),
                TextInputRequest::Disable => proxy.disable(),
                TextInputRequest::SurroundingText {
                    text,
                    cursor,
                    anchor,
                } => proxy.set_surrounding_text(text.to_owned(), cursor, anchor),
                TextInputRequest::ChangeCause { by_input_method } => {
                    proxy.set_text_change_cause(if by_input_method {
                        ChangeCause::InputMethod
                    } else {
                        ChangeCause::Other
                    });
                }
                TextInputRequest::ContentType { hint, purpose } => proxy.set_content_type(
                    ContentHint::from_bits_retain(hint),
                    ContentPurpose::try_from(purpose).unwrap_or(ContentPurpose::Normal),
                ),
                TextInputRequest::CursorRectangle {
                    x,
                    y,
                    width,
                    height,
                } => proxy.set_cursor_rectangle(x, y, width, height),
                TextInputRequest::Commit => proxy.commit(),
            }
        }
        Ok(())
    }

    /// Takes the events `text_input` received since they were last taken, in order.
    pub fn take_text_input_events(&mut self, text_input: ClientTextInput) -> Vec<TextInputEvent> {
        self.events
            .text_inputs
            .inputs
            .get_mut(text_input.0)
            .map_or_else(Vec::new, |(_, events, _)| std::mem::take(events))
    }

    /// For each `done` `text_input` received, in order, how many keys (`wl_keyboard.key`)
    /// the client had received before it ([`Self::keys_received`]): where the text input's
    /// changes fell among the keys.
    pub fn keys_before_dones(&self, text_input: ClientTextInput) -> Vec<usize> {
        self.events
            .text_inputs
            .inputs
            .get(text_input.0)
            .map_or_else(Vec::new, |(_, _, keys)| keys.clone())
    }

    /// Destroys `text_input`.
    pub fn destroy_text_input(&mut self, text_input: ClientTextInput) {
        if let Some(proxy) = self
            .events
            .text_inputs
            .inputs
            .get_mut(text_input.0)
            .and_then(|(proxy, _, _)| proxy.take())
        {
            proxy.destroy();
        }
    }
}

impl Dispatch<ZwpTextInputV3, usize> for Events {
    fn event(
        events: &mut Self,
        _text_input: &ZwpTextInputV3,
        event: zwp_text_input_v3::Event,
        key: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let event = match event {
            zwp_text_input_v3::Event::Enter { surface } => {
                TextInputEvent::Enter(events.surface_of(&surface))
            }
            zwp_text_input_v3::Event::Leave { surface } => {
                TextInputEvent::Leave(events.surface_of(&surface))
            }
            zwp_text_input_v3::Event::PreeditString {
                text,
                cursor_begin,
                cursor_end,
            } => TextInputEvent::Preedit {
                text,
                cursor_begin,
                cursor_end,
            },
            zwp_text_input_v3::Event::CommitString { text } => TextInputEvent::Commit(text),
            zwp_text_input_v3::Event::DeleteSurroundingText {
                before_length,
                after_length,
            } => TextInputEvent::Delete {
                before: before_length,
                after: after_length,
            },
            zwp_text_input_v3::Event::Done { serial } => TextInputEvent::Done(serial),
            _ => return,
        };
        let keys = events.seat_devices.keys_received;
        if let Some((_, received, keys_before_dones)) = events.text_inputs.inputs.get_mut(*key) {
            if matches!(event, TextInputEvent::Done(_)) {
                keys_before_dones.push(keys);
            }
            received.push(event);
        }
    }
}

delegate_noop!(Events: ignore ZwpTextInputManagerV3);
