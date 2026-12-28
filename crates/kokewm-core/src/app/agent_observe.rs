// SPDX-License-Identifier: GPL-3.0-or-later
//! What the agents that were allowed to see a window or the desktop see of it: images, where
//! their pixels lie, and whether that still holds.
//!
//! - A [`Viewer`] is one grant to see. Whether it is authorized is the caller's to check
//!   ([`super::agent`]); from [`State::agent_view_begin`] to [`State::agent_view_end`] this
//!   module keeps what belongs to it, and nothing of it is reachable through another viewer.
//! - [`State::agent_observe`] starts an image and is asked again until it is ready. A window's
//!   is its raw layer uncut: its surfaces and popups, nothing over or under it. The desktop's
//!   is every output as it is shown, refused whole while a protected window is mapped, and
//!   taken only while nothing moves and no overview shows (the pixels of a moving window are
//!   not where input finds it).
//! - What lies where is noted as each part is drawn ([`Snapshot`]), so that
//!   [`State::agent_observed_point`] can refuse a point of the image that is on something else
//!   by now, just before input is delivered there.
//! - A view's revision goes on with each applied commit of what it shows and each change of
//!   what lies where; not every step changes a pixel.
//! - An image is a sealed memory file. [`State::agent_image_read`] gives its bytes piece by
//!   piece, each authorized anew; [`State::agent_image_fd`] gives a copy of the file's fd, which
//!   no lock and no end of the grant takes back.

mod handover;
mod mapping;
mod snapshot;
#[cfg(all(test, feature = "testkit"))]
mod tests;

use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::os::fd::OwnedFd;
use std::rc::Rc;
use std::task::Poll;
use std::time::Duration;

use koke_geom::{GlobalLogical, Point, Rect};
use koke_time::{Clock as _, MonoTime};
use rustix::io::{pread, retry_on_intr};
use smithay::desktop::layer_map_for_output;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::compositor::is_sync_subsurface;

use self::handover::Handovers;
pub(crate) use self::mapping::ImageMapping;
use self::snapshot::Snapshot;
use super::State;
use super::agent::Scope;
use super::agent_delivery::protected;
use super::client::ClientProcess;
use super::focus::{FocusTarget, Hit};
use super::screenshot::ShotRefusal;
use super::screenshot::memory::{
    DesktopPicture, Drawn, PictureFailure, PictureReceipt, PngPicture, Witness, picture_channel,
};
use super::windows::{geometry_size, root_surface};
use crate::capture::Audience;
use crate::input::OutputId;
use crate::wm::WindowId;

/// How long an observation may take, waiting for the desktop to rest included.
const OBSERVE_WITHIN: Duration = Duration::from_secs(5);
const IMAGE_LIFE: Duration = Duration::from_secs(60);
/// The most image bytes kept for all viewers together.
const IMAGES_MOST: usize = 64 * 1024 * 1024;
/// How many observations of a viewer keep mapping its points.
const NOTES: usize = 8;
/// The most bytes one read of an image gives.
pub(crate) const CHUNK: usize = 32 * 1024;

type Position = Point<f64, GlobalLogical>;

/// One grant to see `scope`. Its number is never used again.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Viewer {
    pub(crate) grant: u64,
    pub(crate) scope: Scope,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum ObserveError {
    #[error("the session is locked")]
    Locked,
    #[error("the grant to see is not active")]
    InactiveGrant,
    #[error("the target cannot be observed")]
    TargetUnavailable,
    #[error("the window is not shown")]
    TargetHidden,
    #[error("a protected window is open")]
    ProtectedContent,
    #[error("the observation is unknown or no longer holds; observe again")]
    StaleObservation,
    #[error("the point is outside the target")]
    OutsideTarget,
    #[error("the image is past a limit")]
    Limit,
    #[error("the image could not be taken")]
    CaptureFailed,
    #[error("the offset is past the image")]
    InvalidRequest,
}

impl ObserveError {
    /// Its code on the wire.
    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::Locked => "locked",
            Self::InactiveGrant => "inactive_grant",
            Self::TargetUnavailable => "target_unavailable",
            Self::TargetHidden => "target_hidden",
            Self::ProtectedContent => "protected_content",
            Self::StaleObservation => "stale_observation",
            Self::OutsideTarget => "outside_target",
            Self::Limit => "limit",
            Self::CaptureFailed => "capture_failed",
            Self::InvalidRequest => "invalid_request",
        }
    }
}

/// What [`State::agent_observe`] answers.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Observed {
    /// It is being taken: ask again.
    Pending,
    Ready(Observation),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Observation {
    pub(crate) id: String,
    /// The view's revision when the image was drawn.
    pub(crate) revision: u64,
    /// The bytes of its PNG.
    pub(crate) bytes: usize,
    pub(crate) mapping: ImageMapping,
    /// The observed window, or those the desktop shows, front to back.
    pub(crate) windows: Vec<ObservedWindow>,
}

/// A window in an observation. Its `Debug` form names no title.
#[derive(Clone, PartialEq)]
pub(crate) struct ObservedWindow {
    pub(crate) window: String,
    pub(crate) app_id: String,
    pub(crate) title: String,
    /// Its geometry in the observation's logical coordinates.
    pub(crate) rect: Rect<f64, GlobalLogical>,
}

impl fmt::Debug for ObservedWindow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ObservedWindow")
            .field("window", &self.window)
            .field("rect", &self.rect)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ImageChunk {
    pub(crate) data: Vec<u8>,
    /// The next offset to read; none at the end.
    pub(crate) next: Option<u64>,
}

/// How far a view changed.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct ViewChange {
    pub(crate) revision: u64,
    /// When it last changed (when the view began, if it did not since).
    pub(crate) at: MonoTime,
}

#[derive(Debug, Default)]
pub(crate) struct Observations {
    views: BTreeMap<u64, View>,
}

#[derive(Debug)]
struct View {
    scope: Scope,
    change: ViewChange,
    layout: Option<Snapshot>,
    flight: Option<Flight>,
    settled: Option<Result<Observation, ObserveError>>,
    image: Option<Image>,
    handed: Handovers,
    notes: VecDeque<Note>,
}

/// An observation being taken.
#[derive(Debug)]
struct Flight {
    until: MonoTime,
    /// None while the desktop is to come to rest.
    shot: Option<Shot>,
}

#[derive(Debug)]
struct Shot {
    receipt: PictureReceipt,
    seen: Rc<RefCell<Seen>>,
    desktop: Option<DesktopPicture>,
}

/// What was noted as the parts of an image were drawn.
#[derive(Debug, Default)]
struct Seen {
    parts: Vec<Part>,
    window: Option<ImageMapping>,
    windows: Vec<ObservedWindow>,
    revision: Option<u64>,
    refused: Option<ObserveError>,
    moved: bool,
}

#[derive(Debug)]
struct Part {
    /// The output that drew it and what it covers; none for a window's image.
    output: Option<(OutputId, Rect<f64, GlobalLogical>)>,
    snapshot: Snapshot,
}

#[derive(Debug)]
struct Image {
    id: String,
    /// Read with `pread` alone: its copies share the offset.
    fd: OwnedFd,
    bytes: usize,
    until: MonoTime,
}

#[derive(Debug)]
struct Note {
    id: String,
    revision: u64,
    mapping: ImageMapping,
    parts: Vec<Part>,
}

impl Observations {
    fn view(&mut self, viewer: Viewer) -> Result<&mut View, ObserveError> {
        (self.views.get_mut(&viewer.grant))
            .filter(|view| view.scope == viewer.scope)
            .ok_or(ObserveError::InactiveGrant)
    }
}

#[cfg(all(test, feature = "testkit"))]
impl Observations {
    /// How many files the grants there are were handed within the last window.
    pub(super) fn files_handed(&self) -> usize {
        self.views.values().map(|view| view.handed.count()).sum()
    }
}

impl View {
    fn changed(&mut self, now: MonoTime) {
        self.change.revision += 1;
        self.change.at = now;
    }
}

impl Image {
    /// Whether it is observation `id`'s and its time has not passed.
    fn answers(&self, id: &str, now: MonoTime) -> bool {
        self.id == id && now < self.until
    }

    /// At most [`CHUNK`] of its bytes from `offset`.
    fn chunk(&self, offset: u64) -> Result<ImageChunk, ObserveError> {
        let rest = (self.bytes as u64)
            .checked_sub(offset)
            .ok_or(ObserveError::InvalidRequest)?;
        let mut data = vec![0; rest.min(CHUNK as u64) as usize];
        let mut read = 0;
        while read < data.len() {
            let more = retry_on_intr(|| pread(&self.fd, &mut data[read..], offset + read as u64));
            match more {
                Ok(n) if n > 0 => read += n,
                other => {
                    tracing::warn!(?other, read, "an observation's image cannot be read");
                    return Err(ObserveError::CaptureFailed);
                }
            }
        }
        let read = read as u64;
        let next = (read < rest).then(|| offset + read);
        Ok(ImageChunk { data, next })
    }
}

impl Seen {
    fn saw(&mut self, state: &State, viewer: Viewer, drawn: Drawn) {
        let Some(view) = state.agent_observe.views.get(&viewer.grant) else {
            return;
        };
        if let Err(e) = state.observable(viewer.scope) {
            self.refused = Some(e);
            return;
        }
        // The first part's: what changed while the others were drawn counts as after it.
        self.revision.get_or_insert(view.change.revision);
        match (drawn, viewer.scope) {
            (
                Drawn::Window {
                    rect,
                    geometry,
                    scale,
                },
                Scope::Window(id),
            ) => {
                let Some((snapshot, record)) = state.window_snapshot(id).zip(state.windows.get(id))
                else {
                    self.refused = Some(ObserveError::TargetUnavailable);
                    return;
                };
                let size = geometry_size(record.window());
                let mapping = ImageMapping::of_window(rect, geometry, (size.w(), size.h()), scale);
                self.window = Some(mapping);
                self.windows = Vec::from_iter(state.observed_window(id, Point::new(0.0, 0.0)));
                self.parts = vec![Part {
                    output: None,
                    snapshot,
                }];
            }
            (Drawn::Output(output), Scope::Desktop) => {
                let Some(frame) = state.output_frame(output) else {
                    return;
                };
                self.moved |= !state.desktop_rests();
                self.windows = (state.windows.shown())
                    .filter_map(|(id, record, at)| {
                        state.observed_window(id, state.geometry_corner(record.window(), at))
                    })
                    .collect();
                self.parts
                    .retain(|part| part.output.is_none_or(|(id, _)| id != output));
                self.parts.push(Part {
                    output: Some((output, frame.logical_rect().to_f64())),
                    snapshot: state.desktop_snapshot(),
                });
            }
            _ => self.refused = Some(ObserveError::CaptureFailed),
        }
    }
}

fn observation_id() -> Result<String, ObserveError> {
    let mut random = [0; 8];
    match rustix::rand::getrandom(&mut random, rustix::rand::GetRandomFlags::empty()) {
        Ok(n) if n == random.len() => Ok(format!("o-{:016x}", u64::from_ne_bytes(random))),
        _ => Err(ObserveError::CaptureFailed),
    }
}

impl State {
    /// `viewer`'s grant became active: its revisions count from here.
    pub(crate) fn agent_view_begin(&mut self, viewer: Viewer) {
        self.publish_toplevels();
        let layout = self.view_layout(viewer.scope);
        let change = ViewChange {
            revision: 1,
            at: self.clock.now(),
        };
        self.agent_observe.views.insert(
            viewer.grant,
            View {
                scope: viewer.scope,
                change,
                layout,
                flight: None,
                settled: None,
                image: None,
                handed: Handovers::default(),
                notes: VecDeque::new(),
            },
        );
    }

    /// The grant ended, whatever ended it: its images, its observations and the one being
    /// taken go at once.
    pub(crate) fn agent_view_end(&mut self, grant: u64) {
        self.agent_observe.views.remove(&grant);
    }

    /// Every grant to see ended.
    pub(crate) fn agent_views_end(&mut self) {
        self.agent_observe.views.clear();
    }

    /// The observation `viewer` asked for, if it is ready, which is told once; otherwise takes
    /// one, unless one is being taken.
    pub(crate) fn agent_observe(&mut self, viewer: Viewer) -> Result<Observed, ObserveError> {
        self.agent_observe.view(viewer)?;
        self.follow_view(viewer);
        let seen = self.observable(viewer.scope);
        let view = self.agent_observe.view(viewer)?;
        if let Some(settled) = view.settled.take() {
            // What it shows may have become protected since it was read back.
            if let (Ok(_), Err(e)) = (&settled, seen) {
                view.image = None;
                return Err(e);
            }
            return settled.map(Observed::Ready);
        }
        if view.flight.is_none() {
            self.publish_toplevels();
            self.observable(viewer.scope)?;
            let now = self.clock.now();
            let shot = self.take_shot(viewer)?;
            self.agent_observe.view(viewer)?.flight = Some(Flight {
                until: now.checked_add(OBSERVE_WITHIN).unwrap_or(now),
                shot,
            });
        }
        Ok(Observed::Pending)
    }

    /// The grants whose observation was asked for and is now ready or failed, for
    /// [`Self::agent_observe`] to tell.
    pub(crate) fn agent_observations_settled(&self) -> Vec<u64> {
        (self.agent_observe.views.iter())
            .filter(|(_, view)| view.settled.is_some())
            .map(|(&grant, _)| grant)
            .collect()
    }

    /// At most [`CHUNK`] bytes of `viewer`'s latest image, `id`'s, from `offset`.
    pub(crate) fn agent_image_read(
        &mut self,
        viewer: Viewer,
        id: &str,
        offset: u64,
    ) -> Result<ImageChunk, ObserveError> {
        if self.session_locked() {
            return Err(ObserveError::Locked);
        }
        let now = self.clock.now();
        let view = self.agent_observe.view(viewer)?;
        (view.image.as_ref())
            .filter(|image| image.answers(id, now))
            .ok_or(ObserveError::StaleObservation)?
            .chunk(offset)
    }

    /// A copy of the fd of `viewer`'s latest image, `id`'s, and the image's length. Whoever has
    /// it can read the whole image from now on, whatever becomes of the grant. Past what a grant
    /// gets within a minute ([`Handovers`]), or without an fd to spare, it is
    /// [`ObserveError::Limit`], and [`Self::agent_image_read`] still answers.
    pub(crate) fn agent_image_fd(
        &mut self,
        viewer: Viewer,
        id: &str,
    ) -> Result<(OwnedFd, usize), ObserveError> {
        if self.session_locked() {
            return Err(ObserveError::Locked);
        }
        let now = self.clock.now();
        let view = self.agent_observe.view(viewer)?;
        let image = (view.image.as_ref())
            .filter(|image| image.answers(id, now))
            .ok_or(ObserveError::StaleObservation)?;
        if !view.handed.admit(image.bytes, now) {
            return Err(ObserveError::Limit);
        }
        let copy = image.fd.try_clone().map_err(|e| {
            tracing::warn!(grant = viewer.grant, %e, "an image's fd cannot be copied");
            ObserveError::Limit
        })?;
        view.handed.note(image.bytes, now);
        Ok((copy, image.bytes))
    }

    /// Where the pixel `at` of `viewer`'s observation `id` is, in the coordinates input to its
    /// scope takes, if the same surfaces lie there now as when it was drawn; with
    /// `require_revision`, only if the view did not change at all since. Asked in the same
    /// step of the loop as the input is delivered.
    pub(crate) fn agent_observed_point(
        &mut self,
        viewer: Viewer,
        id: &str,
        at: (f64, f64),
        require_revision: bool,
    ) -> Result<Position, ObserveError> {
        self.agent_observe.view(viewer)?;
        self.publish_toplevels();
        self.observable(viewer.scope)?;
        self.follow_layout(viewer);
        let current = (self.view_layout(viewer.scope)).ok_or(ObserveError::TargetUnavailable)?;
        let view = self.agent_observe.view(viewer)?;
        let note = (view.notes.iter())
            .find(|note| note.id == id)
            .ok_or(ObserveError::StaleObservation)?;
        if require_revision && note.revision != view.change.revision {
            return Err(ObserveError::StaleObservation);
        }
        let point = (note.mapping.logical(at)).ok_or(ObserveError::OutsideTarget)?;
        let part = (note.parts.iter())
            .find(|part| {
                part.output
                    .is_none_or(|(_, area)| area.contains_point(point))
            })
            .ok_or(ObserveError::OutsideTarget)?;
        if !current.agrees_at(&part.snapshot, point) {
            return Err(ObserveError::StaleObservation);
        }
        let on_target = match viewer.scope {
            Scope::Window(_) => current.covers(point),
            Scope::Desktop => matches!(
                self.scene_hit(self.outputs.desk_at(point), point),
                Some(Hit::Surface {
                    target: FocusTarget::Window(_),
                    ..
                })
            ),
        };
        on_target
            .then_some(point)
            .ok_or(ObserveError::OutsideTarget)
    }

    /// How far `viewer`'s view changed by now.
    pub(crate) fn agent_view_change(&mut self, viewer: Viewer) -> Result<ViewChange, ObserveError> {
        if self.session_locked() {
            return Err(ObserveError::Locked);
        }
        self.agent_observe.view(viewer)?;
        self.follow_layout(viewer);
        Ok(self.agent_observe.view(viewer)?.change)
    }

    /// `surface`'s commit was applied: the views that show it changed.
    pub(super) fn agent_view_committed(&mut self, surface: &WlSurface) {
        if self.agent_observe.views.is_empty() || is_sync_subsurface(surface) {
            return;
        }
        let root = root_surface(surface);
        let window = (self.window_of(&root)).or_else(|| self.popup_window_of(&root));
        let on_desktop = match window {
            Some(id) => self.windows.is_shown(id),
            None => {
                self.layer_surface_origin(&root).is_some()
                    || (self.input_popups_shown().iter()).any(|(popup, _)| *popup == root)
            }
        };
        let now = self.clock.now();
        for view in self.agent_observe.views.values_mut() {
            let shows = match view.scope {
                Scope::Window(id) => window == Some(id),
                Scope::Desktop => on_desktop,
            };
            if shows {
                view.changed(now);
            }
        }
    }

    /// Follows the views once per loop iteration, after the screenshots: what lies where,
    /// the observations being taken, and the images whose time passed. A lock ends them all.
    pub(super) fn follow_agent_observations(&mut self) {
        if self.agent_observe.views.is_empty() {
            return;
        }
        if self.session_locked() {
            self.agent_views_end();
            return;
        }
        let viewers: Vec<Viewer> = (self.agent_observe.views.iter())
            .map(|(&grant, view)| Viewer {
                grant,
                scope: view.scope,
            })
            .collect();
        for viewer in viewers {
            self.follow_layout(viewer);
            self.follow_view(viewer);
        }
    }

    fn follow_layout(&mut self, viewer: Viewer) {
        let layout = self.view_layout(viewer.scope);
        let now = self.clock.now();
        if let Ok(view) = self.agent_observe.view(viewer)
            && view.layout != layout
        {
            view.layout = layout;
            view.changed(now);
        }
    }

    /// Lets `viewer`'s image go once its time passed, and moves its observation on.
    fn follow_view(&mut self, viewer: Viewer) {
        let now = self.clock.now();
        let Ok(view) = self.agent_observe.view(viewer) else {
            return;
        };
        view.image.take_if(|image| now >= image.until);
        let Some(mut flight) = view.flight.take() else {
            return;
        };
        let settled = match self.fly(viewer, &mut flight) {
            Ok(None) if now >= flight.until => {
                tracing::warn!(grant = viewer.grant, "an observation was not taken in time");
                Some(Err(ObserveError::CaptureFailed))
            }
            Ok(None) => None,
            Ok(Some(observation)) => Some(Ok(observation)),
            Err(e) => Some(Err(e)),
        };
        let Ok(view) = self.agent_observe.view(viewer) else {
            return;
        };
        match settled {
            Some(settled) => view.settled = Some(settled),
            None => view.flight = Some(flight),
        }
    }

    /// Moves `flight` on: its observation once it is taken.
    fn fly(
        &mut self,
        viewer: Viewer,
        flight: &mut Flight,
    ) -> Result<Option<Observation>, ObserveError> {
        self.observable(viewer.scope)?;
        let Some(shot) = &flight.shot else {
            flight.shot = self.take_shot(viewer)?;
            return Ok(None);
        };
        let outcome = match shot.receipt.poll() {
            Poll::Pending => return Ok(None),
            Poll::Ready(outcome) => outcome,
        };
        let seen = shot.seen.take();
        if let Some(refused) = seen.refused {
            return Err(refused);
        }
        let picture = outcome.map_err(|e| {
            tracing::warn!(grant = viewer.grant, %e, "an observation failed");
            match e {
                PictureFailure::TooLarge => ObserveError::Limit,
                PictureFailure::Failed(_) => ObserveError::CaptureFailed,
            }
        })?;
        if seen.moved {
            flight.shot = None;
            return Ok(None);
        }
        let mapping = shot.desktop.map_or(seen.window, |desktop| {
            Some(ImageMapping::of_desktop(
                desktop.area,
                desktop.image_size,
                desktop.scale,
            ))
        });
        self.keep(viewer, picture, seen, mapping).map(Some)
    }

    /// Keeps `picture` and what was `seen` of it as `viewer`'s latest observation.
    fn keep(
        &mut self,
        viewer: Viewer,
        picture: PngPicture,
        seen: Seen,
        mapping: Option<ImageMapping>,
    ) -> Result<Observation, ObserveError> {
        let (mapping, revision) = (mapping.zip(seen.revision))
            .filter(|(mapping, _)| mapping.image_size == (picture.width, picture.height))
            .ok_or(ObserveError::CaptureFailed)?;
        let id = observation_id()?;
        let now = self.clock.now();
        let others: usize = (self.agent_observe.views.iter())
            .filter(|(grant, _)| **grant != viewer.grant)
            .filter_map(|(_, view)| view.image.as_ref())
            .map(|image| image.bytes)
            .sum();
        let bytes = picture.bytes;
        if others + bytes > IMAGES_MOST {
            return Err(ObserveError::Limit);
        }
        let view = self.agent_observe.view(viewer)?;
        view.image = Some(Image {
            id: id.clone(),
            fd: picture.fd,
            bytes,
            until: now.checked_add(IMAGE_LIFE).unwrap_or(now),
        });
        if view.notes.len() == NOTES {
            view.notes.pop_front();
        }
        view.notes.push_back(Note {
            id: id.clone(),
            revision,
            mapping,
            parts: seen.parts,
        });
        Ok(Observation {
            id,
            revision,
            bytes,
            mapping,
            windows: seen.windows,
        })
    }

    /// Asks for `viewer`'s image; none while the desktop is to come to rest.
    fn take_shot(&mut self, viewer: Viewer) -> Result<Option<Shot>, ObserveError> {
        if viewer.scope == Scope::Desktop && !self.desktop_rests() {
            return Ok(None);
        }
        let (reply, receipt) = picture_channel();
        let seen = Rc::new(RefCell::new(Seen::default()));
        let noted = seen.clone();
        let witness = Witness::new(move |state, drawn| {
            noted.borrow_mut().saw(state, viewer, drawn);
        });
        let desktop = match viewer.scope {
            Scope::Window(id) => {
                self.picture_window(id, reply, witness).map_err(|e| {
                    let (ShotRefusal::NotFound(why) | ShotRefusal::Refused(why)) = e;
                    tracing::info!(grant = viewer.grant, why, "a window cannot be observed");
                    ObserveError::Limit
                })?;
                None
            }
            Scope::Desktop => Some(self.picture_desktop(reply, witness).map_err(|e| {
                tracing::info!(grant = viewer.grant, %e, "the desktop cannot be observed");
                ObserveError::Limit
            })?),
        };
        Ok(Some(Shot {
            receipt,
            seen,
            desktop,
        }))
    }

    fn view_layout(&self, scope: Scope) -> Option<Snapshot> {
        match scope {
            Scope::Window(id) => self.window_snapshot(id),
            Scope::Desktop => Some(self.desktop_snapshot()),
        }
    }

    /// Whether `scope` may be seen now.
    fn observable(&self, scope: Scope) -> Result<(), ObserveError> {
        if self.session_locked() {
            return Err(ObserveError::Locked);
        }
        match scope {
            Scope::Window(id) => {
                if !self.windows.is_mapped(id) {
                    Err(ObserveError::TargetUnavailable)
                } else if self.window_is_protected(id)
                    || self.window_hidden_from(id, Audience::Shot)
                {
                    Err(ObserveError::ProtectedContent)
                } else if !self.agent_eligible(id) {
                    Err(ObserveError::TargetUnavailable)
                } else if self.windows.shown_at(id).is_none() {
                    Err(ObserveError::TargetHidden)
                } else {
                    Ok(())
                }
            }
            Scope::Desktop => {
                if self.outputs.first().is_none() || self.outputs.iter().any(|(_, o)| !o.lit) {
                    Err(ObserveError::TargetUnavailable)
                } else if self.desktop_is_protected() {
                    Err(ObserveError::ProtectedContent)
                } else {
                    Ok(())
                }
            }
        }
    }

    /// Whether what the outputs draw is where input finds it: no overview or pick, no closed
    /// window's ghost, nothing in motion in the latest frames.
    fn desktop_rests(&self) -> bool {
        !self.mode_owns_pointer()
            && !self.modes_draw_windows()
            && self.fx_under_way().ghosts == 0
            && !(self.outputs.iter()).any(|(id, _)| self.fx.needs_frame(id))
    }

    /// Whether a protected window is mapped, shown or not (a card or a preview may show a
    /// hidden one), or a protected panel.
    fn desktop_is_protected(&self) -> bool {
        (self.windows.iter())
            .any(|(id, _)| self.windows.is_mapped(id) && self.window_is_protected(id))
            || (self.outputs.iter()).any(|(_, entry)| {
                (layer_map_for_output(&entry.output).layers()).any(|layer| {
                    protected(layer.namespace()) || self.client_is_protected(layer.wl_surface())
                })
            })
    }

    fn window_is_protected(&self, id: WindowId) -> bool {
        (self.windows.get(id))
            .and_then(|record| record.window().toplevel())
            .is_some_and(|toplevel| {
                let facts = self.client_facts(toplevel);
                protected(&facts.app_id)
                    || protected(&facts.title)
                    || self.client_is_protected(toplevel.wl_surface())
            })
    }

    /// By its executable's name. One that cannot be read may be anything: protected.
    fn client_is_protected(&self, surface: &WlSurface) -> bool {
        let client = surface.client();
        (ClientProcess::of(client.as_ref(), &self.display)
            .exe
            .as_ref())
        .and_then(|exe| exe.file_name()?.to_str())
        .is_none_or(protected)
    }

    fn observed_window(&self, id: WindowId, corner: Position) -> Option<ObservedWindow> {
        let window = self.windows.get(id)?.window();
        let list = self.toplevel_list();
        let toplevel = list.id_of(id)?;
        let facts = self.client_facts(window.toplevel()?);
        Some(ObservedWindow {
            window: list.identifier(toplevel),
            app_id: facts.app_id,
            title: facts.title,
            rect: Rect::new(corner, geometry_size(window)).ok()?,
        })
    }
}
