// SPDX-License-Identifier: GPL-3.0-or-later
//! What a window's captures are not given: they show black in its place while the session is
//! locked (ADR-010 decision 20; nothing drawn of the desktop before the lock is delivered
//! after it either) and while the rules hide it, or a title that the decoration they show still
//! draws, from the shares (ADR-045 decision 4). Only a screenshot already read back is still
//! written after the lock: it was taken before it.
//!
//! They are told of no cursor over it while they are black. By a rule, a share is until a frame of
//! it shows the window again ([`State::follow_black_shares`]): what the decoration in it draws is
//! known as the frame is made, later than what the window is called.

use koke_geom::Scale120;
use koke_time::MonoTime;

use super::{CaptureColor, CaptureFrame, SourceKey};
use crate::app::State;
use crate::capture::Audience;
use crate::elements::scene::CaptureContent;
use crate::wm::WindowId;

/// What a frame of a window's capture shows, and how it is encoded.
pub(in crate::app) struct WindowView {
    pub(in crate::app) content: CaptureContent,
    /// The frame around the window, if the capture shows one.
    pub(in crate::app) frame: Option<CaptureFrame>,
    pub(in crate::app) color: CaptureColor,
}

impl WindowView {
    /// Black in the window's place.
    fn black() -> Self {
        Self {
            content: CaptureContent::Withheld,
            frame: None,
            color: CaptureColor::default(),
        }
    }

    pub(in crate::app) fn is_black(&self) -> bool {
        matches!(self.content, CaptureContent::Withheld)
    }
}

/// Whether the rules hide a text of the decoration that the window's shares at the scale are
/// dressed in now, which it makes.
pub(crate) type HidesTexts<'a> = dyn FnMut(&mut State, WindowId, Scale120) -> bool + 'a;

impl State {
    /// Whether the captures of `window` are not shown it now.
    pub(super) fn window_withheld(&self, window: WindowId) -> bool {
        self.session_locked() || self.window_hidden_from(window, Audience::Share)
    }

    /// What a capture of `window` at `scale` shows at `now`: the window, or black in its place
    /// while it is withheld. `None` once the window is gone.
    pub(in crate::app) fn window_view(
        &mut self,
        window: WindowId,
        scale: Scale120,
        now: MonoTime,
    ) -> Option<WindowView> {
        let shown = self.windows.get(window)?.window().clone();
        if self.window_withheld(window) {
            return Some(WindowView::black());
        }
        Some(WindowView {
            content: CaptureContent::Window(shown),
            frame: self.capture_frame(window, scale),
            color: self.window_capture_color(window, now),
        })
    }

    /// [`Self::window_view`] for a frame that is about to be drawn, dressed in the window's
    /// decoration if it shows its frame: black too if `hides` says so of its texts.
    pub(in crate::app) fn dressed_view(
        &mut self,
        window: WindowId,
        scale: Scale120,
        now: MonoTime,
        hides: &mut HidesTexts<'_>,
    ) -> Option<WindowView> {
        let view = self.window_view(window, scale, now)?;
        let hidden = view.frame.is_some() && hides(self, window, scale);
        Some(if hidden { WindowView::black() } else { view })
    }

    /// A frame of `window`'s shares at `scale` is drawn, `black` or not.
    pub(in crate::app) fn share_drawn(&mut self, window: WindowId, scale: Scale120, black: bool) {
        let share = (window, scale);
        if black {
            self.capture.black_shares.insert(share);
        } else {
            self.capture.black_shares.remove(&share);
        }
    }

    /// Once a loop, before the captures are told of their cursors: the shares of windows that are
    /// black from now on, whether a frame of them is drawn meanwhile or not.
    pub(super) fn follow_black_shares(&mut self) {
        if self.config().capture.hide.is_empty() && self.capture.black_shares.is_empty() {
            return;
        }
        let shares = self.streamed_windows();
        self.capture.black_shares.retain(|s| shares.contains(s));
        let black = shares.iter().filter(|(id, _)| self.window_withheld(*id));
        let black: Vec<_> = black.copied().collect();
        self.capture.black_shares.extend(black);
    }

    /// The rules changed: no frame shows yet what they hide.
    pub(super) fn shares_wait_for_a_frame(&mut self) {
        self.capture.black_shares = self.streamed_windows();
    }

    /// Whether the captures of `source`, a window's at `scale` (its own if none), are kept from
    /// its cursor: while they are black. They are told that it is elsewhere, and not drawn its
    /// image.
    pub(in crate::app) fn cursor_withheld(
        &self,
        source: SourceKey,
        scale: Option<Scale120>,
    ) -> bool {
        let SourceKey::Toplevel(id) = source else {
            return false;
        };
        (self.toplevel_list.window(id)).is_none_or(|window| {
            let share = (self.session_scale(source, scale)).map(|scale| (window, scale));
            self.window_withheld(window)
                || share.is_some_and(|share| self.capture.black_shares.contains(&share))
        })
    }

    /// The session begins to lock: no frame of a capture drawn or asked for until now reaches
    /// its client, an output's neither (they show the desktop). Each is drawn again from what
    /// the session shows now; a screenshot fails instead. What a client or a consumer was
    /// given before stays its own.
    pub(in crate::app) fn withdraw_captures(&mut self) {
        self.withdraw_shares();
        self.screenshots_locked();
    }

    /// No frame drawn or asked for until now for a client or a consumer reaches it: each is
    /// drawn again from what it is shown now.
    pub(super) fn withdraw_shares(&mut self) {
        let capture = &mut self.capture;
        for held in &mut capture.sessions {
            held.withdraw(&mut capture.scheduler);
        }
        for held in &mut capture.cursor_sessions {
            held.withdraw(&mut capture.scheduler);
        }
        capture.screencopy.withdraw();
        self.withdraw_casts();
    }
}
