// SPDX-License-Identifier: GPL-3.0-or-later
//! What a mirror shows (ADR-041): the scenes its source hands over, composed one at a time
//! into an image of its own ([`image`]), and when it has a frame to draw.
//!
//! The source hands each scene it draws to its mirrors ([`Mirror::hand_over`]). A mirror
//! keeps the latest one only, until its own next frame composes it: a mirror slower than its
//! source skips scenes, and an idle source gives it nothing to draw. Its image stays for the
//! frames that need no new scene (the capture indicator's badge came or went, its head was
//! powered on).
//!
//! While the session is locked, a mirror shows nothing that was composed of the desktop: it
//! is black until its source hands over a locked scene ([`HidesDesktop`]).

pub(crate) mod image;
#[cfg(all(test, feature = "testkit"))]
mod scanout_tests;
#[cfg(test)]
mod tests;

use std::rc::Rc;

use koke_geom::OutputFrame;

use crate::app::capture::Badge;
use crate::output::configure::HeadId;

/// How many scenes in a row may fail to compose before a mirror waits for its source's next
/// frame.
const MAX_FAILURES: u32 = 3;

/// Something drawn, or to draw, that may show the desktop.
pub(crate) trait HidesDesktop {
    /// Whether it shows nothing of the desktop: a lock screen.
    fn hides_desktop(&self) -> bool;
}

impl<T: HidesDesktop> HidesDesktop for Rc<T> {
    fn hides_desktop(&self) -> bool {
        T::hides_desktop(self)
    }
}

/// What a mirror's frames show besides its source's image: a change of it is a frame to draw.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Around {
    /// The session is locked.
    pub(crate) locked: bool,
    /// The capture indicator's badge that shows.
    pub(crate) indicator: Option<Badge>,
}

/// A mirror: the head whose image it shows, the scene of it to compose next (`S`) and the
/// image composed last (`I`).
#[derive(Debug)]
pub(crate) struct Mirror<S, I> {
    /// `None`: it is black, its source being away.
    source: Option<HeadId>,
    next: Option<S>,
    image: Option<I>,
    /// The image is older than what the source shows: the mirror was dark since.
    stale: bool,
    /// A later scene than the image's could not be composed: the image shows until one is.
    behind: bool,
    /// Its source was asked for a scene and has not handed one over since.
    asked: bool,
    /// How many scenes in a row could not be composed.
    failures: u32,
    /// What its latest frame was drawn in; `None`: none was drawn yet.
    drawn: Option<Around>,
    pictured: Pictured,
}

/// The frame its source was shown in as the image was made of it that is in a mirror's frame: none in
/// a black one.
#[derive(Copy, Clone, Debug, Default)]
struct Pictured {
    /// In the one drawn last.
    drawn: Option<OutputFrame>,
    /// In the one that waits for its flip, if one does.
    queued: Option<Option<OutputFrame>>,
    /// In the one on the screen; none while that is dark.
    shown: Option<OutputFrame>,
}

impl<S: HidesDesktop, I: HidesDesktop> Mirror<S, I> {
    /// A mirror of `source` that has shown nothing yet.
    pub(crate) fn of(source: Option<HeadId>) -> Self {
        Self {
            source,
            next: None,
            image: None,
            stale: false,
            behind: false,
            asked: false,
            failures: 0,
            drawn: None,
            pictured: Pictured::default(),
        }
    }

    pub(crate) fn source(&self) -> Option<HeadId> {
        self.source
    }

    /// Mirrors `source` from now on; what it showed of another goes.
    pub(crate) fn follow(&mut self, source: Option<HeadId>) {
        if self.source != source {
            *self = Self::of(source);
        }
    }

    /// Its source drew `scene`: its next frame composes it, instead of an earlier one.
    pub(crate) fn hand_over(&mut self, scene: S) {
        self.next = Some(scene);
        self.asked = false;
    }

    /// The scene to compose for the frame drawn now, taken. One of the desktop is dropped
    /// while the session is `locked`.
    pub(crate) fn take_next(&mut self, locked: bool) -> Option<S> {
        self.next
            .take()
            .filter(|scene| !locked || scene.hides_desktop())
    }

    /// Its image, to compose the next scene into.
    pub(crate) fn image_mut(&mut self) -> &mut Option<I> {
        &mut self.image
    }

    /// The image the frame drawn now shows, if the session's being `locked` lets it; black
    /// without one, or with one from before the screen was dark.
    pub(crate) fn image(&self, locked: bool) -> Option<&I> {
        self.image
            .as_ref()
            .filter(|image| !self.stale && (!locked || image.hides_desktop()))
    }

    /// Its frame was drawn in `around`, with its image if that is `pictured`: as its source was shown
    /// in that frame.
    pub(crate) fn drew(&mut self, around: Around, pictured: Option<OutputFrame>) {
        self.drawn = Some(around);
        self.pictured.drawn = pictured;
    }

    /// A frame waits for its flip: the one drawn last, or one `of_a_switch` of the color, whose
    /// first ones are black.
    pub(crate) fn queued(&mut self, of_a_switch: bool) {
        self.pictured.queued = Some(self.pictured.drawn.filter(|_| !of_a_switch));
    }

    /// The frame that waited is on the screen.
    pub(crate) fn flipped(&mut self) {
        if let Some(pictured) = self.pictured.queued.take() {
            self.pictured.shown = pictured;
        }
    }

    /// A frame, as [`Self::queued`] says, is what the screen shows already.
    pub(crate) fn unchanged(&mut self, of_a_switch: bool) {
        self.pictured.shown = self.pictured.drawn.filter(|_| !of_a_switch);
    }

    /// The frame its source was shown in as the image was made of it that is on the screen, not only
    /// composed. Unless it is shown so still, there is nothing there for anyone to touch.
    pub(crate) fn pictured(&self) -> Option<OutputFrame> {
        self.pictured.shown
    }

    /// Whether what is around the image changed since its latest frame.
    pub(crate) fn is_behind(&self, around: Around) -> bool {
        self.drawn != Some(around)
    }

    /// Its screen is to be drawn again, whatever is around the image.
    pub(crate) fn redraw(&mut self) {
        self.drawn = None;
    }

    /// Its screen is laid out anew, and drawn again: what it shows until then is not where it is
    /// meant to be.
    pub(crate) fn laid_out_anew(&mut self) {
        self.pictured = Pictured::default();
        self.redraw();
    }

    /// Whether a scene waits to be composed.
    pub(crate) fn has_next(&self) -> bool {
        self.next.is_some()
    }

    /// The head to ask for a scene, once: its source, while it has no scene to compose and no
    /// image, or one that is old or no longer `fits` it.
    pub(crate) fn ask_source(&mut self, fits: impl FnOnce(&I) -> bool) -> Option<HeadId> {
        let source = self.source?;
        let fits = self.image.as_ref().is_some_and(fits) && !self.stale && !self.behind;
        if self.asked || self.next.is_some() || fits {
            return None;
        }
        self.asked = true;
        Some(source)
    }

    /// The scene taken was composed.
    pub(crate) fn composed(&mut self) {
        self.failures = 0;
        self.stale = false;
        self.behind = false;
    }

    /// The scene taken could not be composed; the image stays. With `again`, that scene for a
    /// failure that passes by itself, the next frame composes it. Without, the source is asked
    /// for another a few times; after [`MAX_FAILURES`] in a row, only its next frame brings
    /// one. Whether it is the first of a run.
    pub(crate) fn compose_failed(&mut self, again: Option<S>) -> bool {
        self.failures = self.failures.saturating_add(1);
        self.behind = true;
        if again.is_some() {
            self.next = again;
        } else {
            self.asked = self.failures >= MAX_FAILURES;
        }
        self.failures == 1
    }

    /// Its screen went dark: the scene to compose goes, and once it is lit again its source is
    /// asked for one that replaces the image.
    pub(crate) fn went_dark(&mut self) {
        self.next = None;
        self.asked = false;
        self.stale = true;
        self.pictured = Pictured::default();
        self.redraw();
    }

    /// Forgets the image and the scene to compose, which are of a device that was lost: the
    /// source is asked again.
    pub(crate) fn forget(&mut self) {
        *self = Self::of(self.source);
    }
}
