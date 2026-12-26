// SPDX-License-Identifier: GPL-3.0-or-later
//! What the captures are not given (ADR-010 decision 20): while the session is locked, a
//! window's captures show black in its place and no cursor over it, and nothing drawn of the
//! desktop before the lock is delivered after it. Only a screenshot already read back is still
//! written: it was taken before the lock.

use koke_geom::Scale120;
use koke_time::MonoTime;

use super::{CaptureColor, CaptureFrame, SourceKey};
use crate::app::State;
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
    /// What a capture of `window` at `scale` shows at `now`: the window, or black in its place
    /// while the session is locked. `None` once the window is gone.
    pub(in crate::app) fn window_view(
        &mut self,
        window: WindowId,
        scale: Scale120,
        now: MonoTime,
    ) -> Option<WindowView> {
        let shown = self.windows.get(window)?.window().clone();
        if self.session_locked() {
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

    /// Whether the captures of `source` are kept from its cursor: a window's while the session
    /// is locked. They are told that it is elsewhere, and not drawn its image.
    pub(in crate::app) fn cursor_withheld(&self, source: SourceKey) -> bool {
        matches!(source, SourceKey::Toplevel(_)) && self.session_locked()
    }

    /// The session begins to lock: no frame of a capture drawn or asked for until now reaches
    /// its client, an output's neither (they show the desktop). Each is drawn again from what
    /// the session shows now; a screenshot fails instead. What a client or a consumer was
    /// given before stays its own.
    pub(in crate::app) fn withdraw_captures(&mut self) {
        let capture = &mut self.capture;
        for held in &mut capture.sessions {
            held.withdraw(&mut capture.scheduler);
        }
        for held in &mut capture.cursor_sessions {
            held.withdraw(&mut capture.scheduler);
        }
        capture.screencopy.withdraw();
        self.withdraw_casts();
        self.screenshots_locked();
    }
}
