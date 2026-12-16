// SPDX-License-Identifier: GPL-3.0-or-later
//! The relay between the text inputs (text-input-v3) of the focused client and the one
//! input method (input-method-v2) of the seat, as a pure state machine (m2-plan 3.3, 4.8).
//! The shells turn each request into a [`RelayEvent`] and send the events the
//! [`RelayAction`]s name; the protocol rules are all here:
//!
//! - One input method per seat. One created while another lives gets `unavailable` as its
//!   only event, and its requests are ignored.
//! - Text inputs follow the keyboard focus while an input method lives: those of the
//!   focused client get `enter` (all of them), and `leave` when the focus or the input
//!   method goes. A new input method brings `enter` again.
//! - The requests of a text input are double-buffered until its `commit`, which the `done`
//!   serial counts. They are taken even without focus, and the enabled state outlives
//!   `leave` (Chromium enables before it sees `enter`, and does not enable again when the
//!   focus comes back). Of two focused text inputs only the one enabled first is enabled.
//! - The input method is active for the first focused, enabled text input. When that text
//!   input or its surface changes, the input method is deactivated and activated, with a
//!   `done` each; a commit of the input method whose serial counts fewer `done`s than the
//!   last of those was meant for the old text input and is dropped, and so is one whose
//!   serial counts more `done`s than were sent.
//! - No `done` without a change: the input method gets one when the surrounding text or
//!   content type it knows changed, a text input when its preedit changed or text is to be
//!   committed or deleted. The preedit an input method commits replaces the shown one (none
//!   given: no preedit), as on the text input's side.
//! - Text is checked (`ime::text`); refused text is reported, never passed on.
//! - When the input method goes, a text input that shows a preedit gets an empty one.
//!
//! Generic over the client `C` and surface `S` handles (Wayland objects in the app), so
//! that the rules stay pure.

use koke_geom::{Point, Rect, Size};

use super::text::{Preedit, SurroundingText, Text, TextError};

/// Logical coordinates of one surface, with the origin at its top-left.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum SurfaceLocal {}

/// Identifies one text input (`zwp_text_input_v3`) while it exists.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct TextInputId(pub(crate) u64);

/// Identifies one input method (`zwp_input_method_v2`) while it exists.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct InputMethodId(pub(crate) u64);

/// Why the text around the cursor changed.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum ChangeCause {
    /// The input method's own text (the initial value).
    #[default]
    InputMethod,
    /// Anything else: typing that went to the client, a click, a paste.
    Other,
}

/// What a text input is for: `zwp_text_input_v3.content_hint` bits and a
/// `content_purpose` value, passed on as they are.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ContentType {
    pub(crate) hint: u32,
    pub(crate) purpose: u32,
}

/// The surface that has the keyboard, and its client.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Focused<C, S> {
    pub(crate) client: C,
    pub(crate) surface: S,
}

/// A request of a text input. Its text comes checked (`ime::text`), refused text as the
/// reason.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TextInputRequest {
    Enable,
    Disable,
    SetSurroundingText(Result<SurroundingText, TextError>),
    SetTextChangeCause(ChangeCause),
    SetContentType(ContentType),
    /// In the surface's coordinates; a negative size makes it unknown.
    SetCursorRectangle {
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    },
    Commit,
}

/// A request of an input method that the relay takes part in (the popups and the keyboard
/// grab are the shell's). Its text comes checked, refused text as the reason.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum InputMethodRequest {
    CommitString(Result<Text, TextError>),
    SetPreeditString(Result<Preedit, TextError>),
    DeleteSurroundingText { before: u32, after: u32 },
    Commit { serial: u32 },
}

/// What happened, as the relay needs to know it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RelayEvent<C, S> {
    /// The keyboard focus moved. The app gives `None` while the screen is locked, so that
    /// no input method sees keys then.
    Focus(Option<Focused<C, S>>),
    TextInputCreated {
        id: TextInputId,
        client: C,
    },
    TextInput {
        id: TextInputId,
        request: TextInputRequest,
    },
    TextInputDestroyed(TextInputId),
    InputMethodCreated(InputMethodId),
    InputMethod {
        id: InputMethodId,
        request: InputMethodRequest,
    },
    InputMethodDestroyed(InputMethodId),
}

/// An event for a text input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TextInputEvent<S> {
    Enter(S),
    Leave(S),
    PreeditString(Preedit),
    CommitString(Text),
    DeleteSurroundingText { before: u32, after: u32 },
    Done { serial: u32 },
}

/// An event for the input method.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum InputMethodEvent {
    Activate,
    Deactivate,
    SurroundingText(SurroundingText),
    TextChangeCause(ChangeCause),
    ContentType(ContentType),
    Done,
    Unavailable,
}

/// Where the input method's popups go: by the cursor rectangle (if the text input gave
/// one) of the text input on `surface`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PopupAnchor<S> {
    pub(crate) surface: S,
    pub(crate) cursor: Option<Rect<i32, SurfaceLocal>>,
}

/// Who sent refused text.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Sender {
    TextInput(TextInputId),
    InputMethod(InputMethodId),
}

/// What the relay asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RelayAction<S> {
    TextInput {
        id: TextInputId,
        event: TextInputEvent<S>,
    },
    InputMethod {
        id: InputMethodId,
        event: InputMethodEvent,
    },
    /// The input method's popups are shown by this anchor, or hidden (`None`).
    Popup(Option<PopupAnchor<S>>),
    /// A request was refused for its text (for the log: say how long, never what).
    Refused { from: Sender, error: TextError },
}

/// The actions of one event, in the order they are to be carried out.
pub(crate) type RelayActions<S> = Vec<RelayAction<S>>;

/// What a text input set: pending until its commit, then current while it is enabled.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct TextInputState {
    surrounding: Option<SurroundingText>,
    cause: ChangeCause,
    content: Option<ContentType>,
    cursor: Option<Rect<i32, SurfaceLocal>>,
}

/// What the input method knows of a text input (the change cause goes with each change).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Told {
    surrounding: Option<SurroundingText>,
    content: Option<ContentType>,
}

impl TextInputState {
    fn told(&self) -> Told {
        Told {
            surrounding: self.surrounding.clone(),
            content: self.content,
        }
    }
}

#[derive(Debug)]
struct TextInput<C, S> {
    id: TextInputId,
    client: C,
    /// The surface it was sent `enter` for.
    entered: Option<S>,
    pending: TextInputState,
    /// Enable (true) or disable (false), until the commit.
    pending_enable: Option<bool>,
    /// The committed state, while it is enabled.
    current: Option<TextInputState>,
    /// Its commits so far: the serial of a `done`.
    commits: u32,
    /// The preedit it shows since the last `done`.
    shown: Preedit,
}

impl<C, S> TextInput<C, S> {
    fn new(id: TextInputId, client: C) -> Self {
        Self {
            id,
            client,
            entered: None,
            pending: TextInputState::default(),
            pending_enable: None,
            current: None,
            commits: 0,
            shown: Preedit::default(),
        }
    }

    fn send(&self, event: TextInputEvent<S>, out: &mut RelayActions<S>) {
        out.push(RelayAction::TextInput { id: self.id, event });
    }
}

/// What an input method set until its commit.
#[derive(Debug, Default)]
struct Pending {
    commit: Option<Text>,
    preedit: Option<Preedit>,
    delete: (u32, u32),
}

#[derive(Debug)]
struct InputMethod<S> {
    id: InputMethodId,
    /// The `done`s sent so far: what the serial of a commit counts.
    dones: u32,
    /// The `done` count after the last (de)activation; a commit with a smaller serial is
    /// stale, and one with a serial past `dones` counts `done`s not sent: both are dropped.
    fresh_from: u32,
    pending: Pending,
    /// The text input it is active for, and that text input's surface.
    active: Option<(TextInputId, S)>,
    told: Told,
}

impl<S> InputMethod<S> {
    fn new(id: InputMethodId) -> Self {
        Self {
            id,
            dones: 0,
            fresh_from: 0,
            pending: Pending::default(),
            active: None,
            told: Told::default(),
        }
    }

    fn send(&self, event: InputMethodEvent, out: &mut RelayActions<S>) {
        out.push(RelayAction::InputMethod { id: self.id, event });
    }

    fn done(&mut self, out: &mut RelayActions<S>) {
        self.send(InputMethodEvent::Done, out);
        self.dones = self.dones.wrapping_add(1);
    }

    /// Tells the state of the active text input and applies it with a `done`. Every `done`
    /// carries the whole state: the protocol resets the surrounding text at each one.
    fn tell(&mut self, state: &TextInputState, out: &mut RelayActions<S>) {
        if let Some(surrounding) = &state.surrounding {
            self.send(InputMethodEvent::SurroundingText(surrounding.clone()), out);
        }
        self.send(InputMethodEvent::TextChangeCause(state.cause), out);
        if let Some(content) = state.content {
            self.send(InputMethodEvent::ContentType(content), out);
        }
        self.done(out);
        self.told = state.told();
    }

    /// Whether a commit with `serial` was made after the input method saw the last
    /// (de)activation, counting only the `done`s it was sent: from `fresh_from` to `dones`.
    /// Serials wrap.
    fn fresh(&self, serial: u32) -> bool {
        serial.wrapping_sub(self.fresh_from) <= self.dones.wrapping_sub(self.fresh_from)
    }
}

/// The relay of one seat: see the module documentation.
#[derive(Debug)]
pub(crate) struct Relay<C, S> {
    focus: Option<Focused<C, S>>,
    /// In the order they were made: the first enabled one wins.
    text_inputs: Vec<TextInput<C, S>>,
    input_method: Option<InputMethod<S>>,
    popup: Option<PopupAnchor<S>>,
}

impl<C, S> Default for Relay<C, S> {
    fn default() -> Self {
        Self {
            focus: None,
            text_inputs: Vec::new(),
            input_method: None,
            popup: None,
        }
    }
}

impl<C: Clone + PartialEq, S: Clone + PartialEq> Relay<C, S> {
    /// Takes `ev` in and says what to do about it.
    pub(crate) fn handle(&mut self, ev: RelayEvent<C, S>) -> RelayActions<S> {
        let mut out = Vec::new();
        match ev {
            RelayEvent::Focus(focus) => self.focus = focus,
            RelayEvent::TextInputCreated { id, client } => {
                self.text_inputs.push(TextInput::new(id, client));
            }
            RelayEvent::TextInput { id, request } => self.text_input_request(id, request, &mut out),
            RelayEvent::TextInputDestroyed(id) => self.text_inputs.retain(|ti| ti.id != id),
            RelayEvent::InputMethodCreated(id) => {
                if self.input_method.is_some() {
                    out.push(RelayAction::InputMethod {
                        id,
                        event: InputMethodEvent::Unavailable,
                    });
                } else {
                    self.input_method = Some(InputMethod::new(id));
                }
            }
            RelayEvent::InputMethod { id, request } => {
                if self.input_method.as_ref().is_some_and(|im| im.id == id) {
                    self.input_method_request(request, &mut out);
                }
            }
            RelayEvent::InputMethodDestroyed(id) => {
                if self.input_method.as_ref().is_some_and(|im| im.id == id) {
                    self.input_method_gone(&mut out);
                }
            }
        }
        self.follow_focus(&mut out);
        self.follow_active(&mut out);
        self.follow_popup(&mut out);
        out
    }

    /// Whether the input method is active for a text input (its keyboard grab then gets
    /// the keys).
    pub(crate) fn im_active(&self) -> bool {
        self.input_method
            .as_ref()
            .is_some_and(|im| im.active.is_some())
    }

    /// The seat's input method, if one lives (any other is unavailable).
    pub(crate) fn input_method(&self) -> Option<InputMethodId> {
        self.input_method.as_ref().map(|im| im.id)
    }

    fn text_input_request(
        &mut self,
        id: TextInputId,
        request: TextInputRequest,
        out: &mut RelayActions<S>,
    ) {
        let Some(at) = self.text_inputs.iter().position(|ti| ti.id == id) else {
            return;
        };
        let ti = &mut self.text_inputs[at];
        match request {
            TextInputRequest::Enable | TextInputRequest::Disable => {
                ti.pending = TextInputState::default();
                ti.pending_enable = Some(request == TextInputRequest::Enable);
            }
            TextInputRequest::SetSurroundingText(Ok(surrounding)) => {
                ti.pending.surrounding = Some(surrounding);
            }
            TextInputRequest::SetSurroundingText(Err(error)) => {
                // Unknown rather than an old text the input method might edit.
                ti.pending.surrounding = None;
                out.push(RelayAction::Refused {
                    from: Sender::TextInput(id),
                    error,
                });
            }
            TextInputRequest::SetTextChangeCause(cause) => ti.pending.cause = cause,
            TextInputRequest::SetContentType(content) => ti.pending.content = Some(content),
            TextInputRequest::SetCursorRectangle {
                x,
                y,
                width,
                height,
            } => {
                ti.pending.cursor = Size::new(width, height)
                    .and_then(|size| Rect::new(Point::new(x, y), size))
                    .ok();
            }
            TextInputRequest::Commit => self.commit_text_input(at),
        }
    }

    fn commit_text_input(&mut self, at: usize) {
        let ti = &self.text_inputs[at];
        // Another focused text input is enabled: the protocol ignores this one's enable.
        let taken = ti.entered.is_some()
            && self.text_inputs.iter().any(|other| {
                other.id != ti.id && other.entered.is_some() && other.current.is_some()
            });
        let ti = &mut self.text_inputs[at];
        ti.commits = ti.commits.wrapping_add(1);
        match ti.pending_enable.take() {
            Some(true) if taken => {}
            Some(true) => {
                ti.current = Some(ti.pending.clone());
                // Enabling resets the preedit on the client's side.
                ti.shown = Preedit::default();
            }
            Some(false) => ti.current = None,
            None => {
                if ti.current.is_some() {
                    ti.current = Some(ti.pending.clone());
                }
            }
        }
        ti.pending.cause = ChangeCause::default();
    }

    fn input_method_request(&mut self, request: InputMethodRequest, out: &mut RelayActions<S>) {
        let Some(im) = self.input_method.as_mut() else {
            return;
        };
        let refused = |error| RelayAction::Refused {
            from: Sender::InputMethod(im.id),
            error,
        };
        match request {
            InputMethodRequest::CommitString(Ok(text)) => im.pending.commit = Some(text),
            InputMethodRequest::SetPreeditString(Ok(preedit)) => {
                im.pending.preedit = Some(preedit);
            }
            InputMethodRequest::CommitString(Err(error))
            | InputMethodRequest::SetPreeditString(Err(error)) => out.push(refused(error)),
            InputMethodRequest::DeleteSurroundingText { before, after } => {
                im.pending.delete = (before, after);
            }
            InputMethodRequest::Commit { serial } => self.commit_input_method(serial, out),
        }
    }

    /// Applies the input method's pending requests to the active text input, unless the
    /// commit is not fresh (`InputMethod::fresh`) or changes nothing.
    fn commit_input_method(&mut self, serial: u32, out: &mut RelayActions<S>) {
        let Some(im) = self.input_method.as_mut() else {
            return;
        };
        let pending = std::mem::take(&mut im.pending);
        if !im.fresh(serial) {
            return;
        }
        let Some((id, _)) = &im.active else {
            return;
        };
        let Some(ti) = self.text_inputs.iter_mut().find(|ti| ti.id == *id) else {
            return;
        };
        let preedit = pending
            .preedit
            .filter(|preedit| !preedit.is_empty())
            .unwrap_or_default();
        let commit = pending.commit.filter(|text| !text.is_empty());
        let (before, after) = pending.delete;
        if preedit == ti.shown && commit.is_none() && (before, after) == (0, 0) {
            return;
        }
        if (before, after) != (0, 0) {
            ti.send(TextInputEvent::DeleteSurroundingText { before, after }, out);
        }
        if let Some(text) = commit {
            ti.send(TextInputEvent::CommitString(text), out);
        }
        if !(preedit.is_empty() && ti.shown.is_empty()) {
            ti.send(TextInputEvent::PreeditString(preedit.clone()), out);
        }
        ti.send(TextInputEvent::Done { serial: ti.commits }, out);
        ti.shown = preedit;
    }

    fn input_method_gone(&mut self, out: &mut RelayActions<S>) {
        let Some(im) = self.input_method.take() else {
            return;
        };
        let Some((id, _)) = im.active else {
            return;
        };
        let showing = self
            .text_inputs
            .iter_mut()
            .find(|ti| ti.id == id && !ti.shown.is_empty());
        if let Some(ti) = showing {
            ti.shown = Preedit::default();
            ti.send(TextInputEvent::PreeditString(Preedit::default()), out);
            ti.send(TextInputEvent::Done { serial: ti.commits }, out);
        }
    }

    /// Sends `leave` and `enter` so that exactly the text inputs of the focused client have
    /// entered its surface, and only while an input method lives.
    fn follow_focus(&mut self, out: &mut RelayActions<S>) {
        let focus = self.focus.as_ref().filter(|_| self.input_method.is_some());
        let target = |ti: &TextInput<C, S>| {
            focus
                .filter(|focus| focus.client == ti.client)
                .map(|focus| focus.surface.clone())
        };
        for ti in &mut self.text_inputs {
            if ti.entered != target(ti)
                && let Some(left) = ti.entered.take()
            {
                // A text input clears its preedit on leave.
                ti.shown = Preedit::default();
                ti.send(TextInputEvent::Leave(left), out);
            }
        }
        for ti in &mut self.text_inputs {
            if ti.entered.is_none()
                && let Some(surface) = target(ti)
            {
                ti.entered = Some(surface.clone());
                ti.send(TextInputEvent::Enter(surface), out);
            }
        }
    }

    /// Activates the input method for the first focused, enabled text input, or tells it
    /// what changed of that text input.
    fn follow_active(&mut self, out: &mut RelayActions<S>) {
        let Some(im) = self.input_method.as_mut() else {
            return;
        };
        let target = self.text_inputs.iter().find_map(|ti| {
            let surface = ti.entered.as_ref()?;
            Some((ti.id, surface, ti.current.as_ref()?))
        });
        let active = target.map(|(id, surface, _)| (id, surface.clone()));
        if im.active == active {
            if let Some((_, _, state)) = target
                && state.told() != im.told
            {
                im.tell(state, out);
            }
            return;
        }
        if im.active.take().is_some() {
            im.send(InputMethodEvent::Deactivate, out);
            im.done(out);
        }
        if let Some((_, _, state)) = target {
            im.send(InputMethodEvent::Activate, out);
            // Activation resets what the input method set.
            im.pending = Pending::default();
            im.tell(state, out);
            im.active = active;
        }
        im.fresh_from = im.dones;
    }

    fn follow_popup(&mut self, out: &mut RelayActions<S>) {
        let anchor = self
            .input_method
            .as_ref()
            .and_then(|im| im.active.as_ref())
            .and_then(|(id, surface)| {
                let ti = self.text_inputs.iter().find(|ti| ti.id == *id)?;
                Some(PopupAnchor {
                    surface: surface.clone(),
                    cursor: ti.current.as_ref()?.cursor,
                })
            });
        if anchor != self.popup {
            self.popup = anchor.clone();
            out.push(RelayAction::Popup(anchor));
        }
    }
}

#[cfg(test)]
mod tests;
