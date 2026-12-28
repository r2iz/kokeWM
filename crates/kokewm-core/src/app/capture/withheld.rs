// SPDX-License-Identifier: GPL-3.0-or-later
//! What a window's captures are not given: they show black in its place while the session is
//! locked (ADR-010 decision 20; nothing drawn of the desktop before the lock is delivered
//! after it either) and while the rules hide it, or a title that the decoration they show still
//! draws, from the shares (ADR-045 decision 4). Only a screenshot already read back is still
//! written after the lock: it was taken before it.
//!
//! They are told of no cursor over it while they are black. By a rule, a share is until it was given
//! a frame that shows the window again ([`BlackShares`]): what the decoration in it draws is known as
//! the frame is made, later than what the window is called, and a frame that was asked for may
//! never come.

use std::collections::BTreeMap;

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

/// The shares of windows alone, each a window at a scale: those of the same one count as one.
type Share = (WindowId, Scale120);

/// The shares that are black: from when one is to be until a frame that shows its window, asked for
/// since, was given.
#[derive(Debug, Default)]
pub(super) struct BlackShares {
    /// Each with the frames asked for ([`Self::asked`]) before it was last to be black.
    since: BTreeMap<Share, u64>,
    /// How many frames that show their window were asked for.
    asked: u64,
}

/// A frame of a share that shows its window, asked for and not given yet.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::app) struct ShownFrame {
    /// Its place among those asked for.
    number: u64,
    share: Share,
}

impl BlackShares {
    fn is_empty(&self) -> bool {
        self.since.is_empty()
    }

    fn contains(&self, share: &Share) -> bool {
        self.since.contains_key(share)
    }

    /// `shares` are black from now on.
    fn turn(&mut self, shares: impl IntoIterator<Item = Share>) {
        let now = self.asked;
        (self.since).extend(shares.into_iter().map(|share| (share, now)));
    }

    /// A frame of `share` is asked for, `black` or not: the one to tell of once it is given.
    fn asked(&mut self, share: Share, black: bool) -> Option<ShownFrame> {
        if black {
            self.turn([share]);
            return None;
        }
        self.asked += 1;
        let number = self.asked;
        Some(ShownFrame { number, share })
    }

    /// `frame` was given: whether its share was black until now.
    pub(super) fn given(&mut self, frame: ShownFrame) -> bool {
        let ShownFrame { number, share } = frame;
        let over = (self.since.get(&share)).is_some_and(|&since| since < number);
        if over {
            self.since.remove(&share);
        }
        over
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

    /// A frame of `window`'s shares at `scale` is to be drawn, `black` or not: the one that ends
    /// their being black once it is given ([`super::Capture::share_given`]).
    pub(in crate::app) fn share_asked(
        &mut self,
        window: WindowId,
        scale: Scale120,
        black: bool,
    ) -> Option<ShownFrame> {
        self.capture.black_shares.asked((window, scale), black)
    }

    /// Once a loop, before the captures are told of their cursors: the shares of windows that are
    /// black from now on, whether a frame of them is drawn meanwhile or not.
    pub(super) fn follow_black_shares(&mut self) {
        if self.config().capture.hide.is_empty() && self.capture.black_shares.is_empty() {
            return;
        }
        let shares = self.streamed_windows();
        (self.capture.black_shares.since).retain(|s, _| shares.contains(s));
        let black = shares.iter().filter(|(id, _)| self.window_withheld(*id));
        let black: Vec<_> = black.copied().collect();
        self.capture.black_shares.turn(black);
    }

    /// The rules changed: no frame shows yet what they hide.
    pub(super) fn shares_wait_for_a_frame(&mut self) {
        let shares = self.streamed_windows();
        self.capture.black_shares.turn(shares);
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
