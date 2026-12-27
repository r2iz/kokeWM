// SPDX-License-Identifier: GPL-3.0-or-later
//! What a window's captures are not given: they show black in its place while the session is
//! locked (ADR-010 decision 20; nothing drawn of the desktop before the lock is delivered
//! after it either) and while the rules hide it from the shares (ADR-045 decision 4). They are
//! told of no cursor over it then. Only a screenshot already read back is still written after
//! the lock: it was taken before it.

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
            return Some(WindowView {
                content: CaptureContent::Withheld,
                frame: None,
                color: CaptureColor::default(),
            });
        }
        Some(WindowView {
            content: CaptureContent::Window(shown),
            frame: self.capture_frame(window, scale),
            color: self.window_capture_color(window, now),
        })
    }

    /// Whether the captures of `source` are kept from its cursor: a window's while it is
    /// withheld. They are told that it is elsewhere, and not drawn its image.
    pub(in crate::app) fn cursor_withheld(&self, source: SourceKey) -> bool {
        match source {
            SourceKey::Output(_) => false,
            SourceKey::Toplevel(id) => {
                (self.toplevel_list.window(id)).is_none_or(|window| self.window_withheld(window))
            }
        }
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
