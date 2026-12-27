// SPDX-License-Identifier: GPL-3.0-or-later
//! The switchable share (ADR-051): one item more of the portal dialog's windows
//! (`Introspect.GetWindows`), whose screen cast shows what the user switches it to while it
//! runs: a window, an output, or nothing (black), as it does from its start.
//!
//! - The item is no window: only the portal backend is told of it, by an id no window ever
//!   has. The toplevels' list, the policy, the agents and the session's restore know nothing
//!   of it. `[capture] switchable_share = false` takes it away.
//! - Every switchable cast that runs is switched at once; one that starts later is black until
//!   the next switch. When what one shows goes, it is black again and goes on: only the
//!   program that shares, or the end of its stream, ends it.
//! - A switch lets nothing of what the cast showed before reach its consumer any more
//!   (`CastSink::switch_source`): the frames on their way are dropped and every buffer is
//!   drawn whole.
//! - A consumer goes on showing the last frame it got while it negotiates another size or
//!   other formats. It is given black first ([`Cast::next`]), of the size it has, and offered
//!   the new mode at once then (no wait for a size to settle: a switch is no drag). Only a
//!   consumer of HDR frames, which no black is drawn in, negotiates without.
//! - An output that shows nothing now (it is off, or the session's VT is away) is refused: it
//!   draws no frame, so the consumer would keep the picture it has.
//! - What the target may not show (a locked session, `[[capture.hide]]`) is kept from it as
//!   from any other cast of it. Under the lock a share can only be cleared.

use std::time::Duration;

use koke_dbus::mutter::{CastId, CursorMode as WireCursor, WindowEntry};
use koke_geom::Scale120;
use koke_pipewire::{Debounce, StreamError, StreamOffer};
use koke_time::{Clock as _, MonoTime};

use super::{Cast, SourceOffer};
use crate::app::State;
use crate::app::capture::{OffscreenKey, Paced, SourceKey};
use crate::capture::CursorMode;
use crate::input::OutputId;
use crate::input::binding::Shared;
use crate::wm::WindowId;

/// The id `GetWindows` lists the switchable share by: a window's counts up from 1.
pub(in crate::app) const SWITCHABLE: u64 = u64::MAX;
/// The application it is listed as.
const APP_ID: &str = "kokewm";
/// Its title.
const TITLE: &str = "切り替えられる対象";
/// How long the consumer is given black before another size is offered. The negotiation drops
/// the frames it has not taken: one black frame alone does not reach most, nor does it reach
/// one slower than the stream after a frame's time.
pub(super) const BLACK_FOR: Duration = Duration::from_millis(100);
/// The width and height it starts with, while it shows nothing.
pub(super) const SIZE: (u32, u32) = (1280, 720);

/// What a switchable share shows.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ShareTarget {
    /// Black.
    Nothing,
    /// The window, as a share of it shows it.
    Window(WindowId),
    /// The output, as a share of it shows it.
    Output(OutputId),
}

/// Why the switchable shares were not switched.
#[derive(Copy, Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum SwitchShareError {
    /// None runs.
    #[error("no switchable share is running: pick \"{TITLE}\" where a program asks what to share")]
    NoShare,
    /// None can be started either.
    #[error(
        "switchable shares are not offered: [capture] switchable_share is off, or the session \
         has no PipeWire"
    )]
    NotOffered,
    /// The session is locked: what would show after the unlock is not chosen under it.
    #[error("the session is locked")]
    Locked,
    /// The window or the output is not there (any more).
    #[error("what to share is not there any more")]
    Gone,
    /// The output is off.
    #[error("the output is off")]
    OutputOff,
}

/// The item of the portal dialog's windows.
pub(in crate::app) fn entry() -> WindowEntry {
    let (width, height) = SIZE;
    WindowEntry {
        id: SWITCHABLE,
        title: TITLE.into(),
        app_id: APP_ID.into(),
        sandboxed_app_id: String::new(),
        focused: false,
        hidden: false,
        width,
        height,
        share_width: width,
        share_height: height,
    }
}

/// How a cast's frames show the cursor of what it `shows`, asked for as `asked`: only an
/// output's frames can have it drawn in.
pub(super) fn cursor_over(shows: Option<SourceKey>, asked: WireCursor) -> CursorMode {
    match (asked, shows) {
        (WireCursor::Metadata, _) => CursorMode::Metadata,
        (WireCursor::Embedded, Some(SourceKey::Output(_))) => CursorMode::Embedded,
        (WireCursor::Embedded, Some(SourceKey::Toplevel(_)) | None) | (WireCursor::Hidden, _) => {
            CursorMode::Hidden
        }
    }
}

/// What the scheduler paces a cast that `shows` this by.
pub(super) fn paced(shows: Option<SourceKey>) -> Paced {
    shows.map_or(Paced::Nothing, Paced::Frames)
}

/// The offscreen the frames of a cast that `shows` this are drawn on: none for an output's,
/// which ride its own.
pub(super) fn offscreen(shows: Option<SourceKey>) -> Option<OffscreenKey> {
    match shows {
        Some(SourceKey::Output(_)) => None,
        Some(SourceKey::Toplevel(_)) | None => Some(OffscreenKey::new()),
    }
}

impl State {
    /// Whether the portal's dialog lists the switchable share: while a cast can start and the
    /// configuration offers it.
    pub(in crate::app) fn offers_switchable_share(&self) -> bool {
        self.serves_casts() && self.config().capture.switchable_share
    }

    /// What each switchable share that runs shows, the oldest first.
    pub(crate) fn switchable_shares(&self) -> Vec<ShareTarget> {
        let casts = self.screencast.casts.iter().filter(|c| c.switchable);
        casts
            .map(|cast| match cast.target() {
                None => ShareTarget::Nothing,
                Some(SourceKey::Output(id)) => ShareTarget::Output(id),
                Some(key @ SourceKey::Toplevel(_)) => {
                    (self.source_window(key)).map_or(ShareTarget::Nothing, ShareTarget::Window)
                }
            })
            .collect()
    }

    /// A binding turns the switchable shares to `shared`; why it could not is only logged.
    pub(in crate::app) fn share_on_a_binding(&mut self, shared: Shared) {
        let target = match shared {
            Shared::FocusedWindow => self.windows.focus().map(ShareTarget::Window),
            Shared::FocusedOutput => self.focused_output().map(ShareTarget::Output),
            Shared::Nothing => Some(ShareTarget::Nothing),
        };
        let Some(target) = target else {
            tracing::info!(
                ?shared,
                "nothing has the focus: the shares show what they did"
            );
            return;
        };
        if let Err(e) = self.switch_shares(target) {
            tracing::info!(?shared, "the shares show what they did: {e}");
        }
    }

    /// The output of the window with the focus; without one, the output the pointer is on.
    pub(in crate::app) fn focused_output(&self) -> Option<OutputId> {
        let focused = self.windows.focus();
        focused
            .and_then(|window| self.output_of_window(window))
            .or_else(|| self.pointer_output())
    }

    /// Every switchable share that runs shows `target` from now on, and nothing of what it
    /// showed before.
    pub(crate) fn switch_shares(&mut self, target: ShareTarget) -> Result<(), SwitchShareError> {
        if !self.screencast.casts.iter().any(|c| c.switchable) {
            return Err(if self.offers_switchable_share() {
                SwitchShareError::NoShare
            } else {
                SwitchShareError::NotOffered
            });
        }
        if self.session_locked() && target != ShareTarget::Nothing {
            return Err(SwitchShareError::Locked);
        }
        // Not all that is published: a frame of the former target would be queued.
        self.publish_toplevels();
        let shows = match target {
            ShareTarget::Nothing => None,
            ShareTarget::Output(id) => {
                let entry = self.outputs.get(id).ok_or(SwitchShareError::Gone)?;
                if !entry.lit {
                    return Err(SwitchShareError::OutputOff);
                }
                Some(SourceKey::Output(id))
            }
            ShareTarget::Window(window) => {
                let id = self.toplevel_list().id_of(window);
                Some(SourceKey::Toplevel(id.ok_or(SwitchShareError::Gone)?))
            }
        };
        let switched: Vec<_> = (self.screencast.casts.iter())
            .filter(|cast| cast.switchable && cast.target() != shows)
            .map(|cast| cast.id)
            .collect();
        tracing::info!(
            ?target,
            casts = switched.len(),
            "the switchable shares switch"
        );
        for id in switched {
            self.switch_cast(id, shows);
        }
        Ok(())
    }

    /// The cast `id` shows `shows` from now on (nothing, if that is not there), or black until
    /// its consumer can go over to that. It ends if its stream refuses what that needs.
    pub(super) fn switch_cast(&mut self, id: CastId, shows: Option<SourceKey>) {
        let Some(index) = self.screencast.casts.iter().position(|c| c.id == id) else {
            return;
        };
        let cast = &mut self.screencast.casts[index];
        cast.next = None;
        if shows.is_none() && cast.shows.is_none() {
            return;
        }
        let now = self.clock.now();
        let tells = cast.sink.tells_cursor();
        let target = shows.and_then(|key| {
            let scale = self.cast_scale(key);
            let SourceOffer { offer, .. } = self.cast_offer(key, scale, tells)?;
            Some(Target { key, scale, offer })
        });
        let cast = &mut self.screencast.casts[index];
        match target {
            Some(target) if cast.negotiates(&target.offer) && cast.keeps_a_picture(now) => {
                cast.next = Some(target.key);
                if cast.shows.is_some() {
                    self.turn_cast(index, None);
                }
            }
            target => self.turn_cast(index, target),
        }
    }

    /// The casts that showed black for it until their consumers had it go over to what they
    /// were switched to; the others go on giving them black.
    pub(super) fn turn_blanked_casts(&mut self, now: MonoTime) {
        let mut ready = Vec::new();
        for cast in &self.screencast.casts {
            let Some(key) = cast.next else {
                continue;
            };
            if cast.keeps_a_picture(now) {
                self.capture.scheduler_mut().repeat(cast.sink.id);
            } else {
                ready.push((cast.id, key));
            }
        }
        for (id, key) in ready {
            self.switch_cast(id, Some(key));
        }
    }

    /// The cast `index` shows `target` (black without one), and nothing of what it showed.
    fn turn_cast(&mut self, index: usize, target: Option<Target>) {
        let now = self.clock.now();
        let cast = &self.screencast.casts[index];
        let (id, before) = (cast.id, cast.shows);
        let (shows, scale, offer) = match target {
            Some(Target { key, scale, offer }) => (Some(key), scale, offer),
            None => {
                let old = cast.sink.offer();
                let kept = (old.width, old.height, old.max_fps);
                (None, None, self.black_offer(kept, cast.sink.tells_cursor()))
            }
        };
        let captured = shows.and_then(|key| self.mark_captured(key, scale));

        let cast = &mut self.screencast.casts[index];
        cast.sink.switch_source(cursor_over(shows, cast.cursor));
        cast.shows = shows;
        cast.scale = scale;
        cast.offscreen = offscreen(shows);
        cast.asked = None;
        cast.ready = cast.ready.map(|_| now);
        cast._captured = captured;
        let offered = cast.offer_turned(offer);
        let sink = cast.sink.id;
        self.capture
            .scheduler_mut()
            .retarget(sink, paced(shows), now);
        for key in [before, shows].into_iter().flatten() {
            if let Some(window) = self.source_window(key) {
                self.pace_window(window);
            }
        }
        if let Err(e) = offered {
            tracing::warn!(cast = id.get(), %e, "a switched cast's new mode is not offered");
            self.end_cast(id, "its new mode could not be offered");
        }
        self.follow_cast_streams();
    }
}

/// What a cast goes over to.
struct Target {
    key: SourceKey,
    /// A window's.
    scale: Option<Scale120>,
    offer: StreamOffer,
}

impl Cast {
    /// What the cast was switched to last.
    fn target(&self) -> Option<SourceKey> {
        self.next.or(self.shows)
    }

    /// Whether the consumer may go on showing something else than black if it had to negotiate
    /// at `now`, and could be given black before.
    fn keeps_a_picture(&self, now: MonoTime) -> bool {
        let black_since = self.sink.shown_since().filter(|_| self.shows.is_none());
        let has_black =
            black_since.is_some_and(|since| now.saturating_duration_since(since) >= BLACK_FOR);
        self.sink.takes_sdr() && !has_black
    }

    /// Whether the consumer has to negotiate for `offer`: another size, other HDR formats, or
    /// another rate of a cast that follows it. (An SDR consumer keeps its rate, as when a
    /// window changes its output.)
    fn negotiates(&mut self, offer: &StreamOffer) -> bool {
        let old = self.sink.offer();
        (offer.width, offer.height) != (old.width, old.height)
            || (self.sink.follows_refresh() && offer.max_fps != old.max_fps)
            || self.sink.hdr_changed(offer)
    }

    /// Offers what the cast shows now, if the consumer has to negotiate for it.
    fn offer_turned(&mut self, offer: StreamOffer) -> Result<(), StreamError> {
        self.seen = (offer.width, offer.height);
        self.seen_fps = offer.max_fps;
        self.debounce = Debounce::new();
        if self.negotiates(&offer) {
            self.sink.set_offer(offer)
        } else {
            Ok(())
        }
    }
}
