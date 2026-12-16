// SPDX-License-Identifier: GPL-3.0-or-later
//! When a [`TestClient`]'s content shows: the presentation feedback it asks for
//! (wp_presentation) and what the compositor tells each, and the constraints on when its
//! commits apply (wp_fifo_v1's barriers, wp_commit_timer_v1's timestamps).

use std::collections::HashMap;
use std::time::Duration;

use wayland_client::protocol::wl_output::WlOutput;
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::wp::commit_timing::v1::client::wp_commit_timer_v1::WpCommitTimerV1;
use wayland_protocols::wp::commit_timing::v1::client::wp_commit_timing_manager_v1::WpCommitTimingManagerV1;
use wayland_protocols::wp::fifo::v1::client::wp_fifo_manager_v1::WpFifoManagerV1;
use wayland_protocols::wp::fifo::v1::client::wp_fifo_v1::WpFifoV1;
use wayland_protocols::wp::presentation_time::client::wp_presentation::{self, WpPresentation};
use wayland_protocols::wp::presentation_time::client::wp_presentation_feedback::{
    self, WpPresentationFeedback,
};

use super::{ClientError, ClientSurface, Events, TestClient};

/// A presentation feedback a [`TestClient`] asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClientFeedback(usize);

/// What the compositor told a presentation feedback.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FeedbackEvent {
    /// `presented`, after its `sync_output`s.
    Presented(PresentedFeedback),
    /// `discarded`.
    Discarded,
}

/// A `presented` event and the outputs synced before it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PresentedFeedback {
    /// The time the content showed, in the presentation clock.
    pub time: Duration,
    /// The output's refresh (zero when unknown).
    pub refresh: Duration,
    /// The output's refresh counter.
    pub seq: u64,
    /// The `kind` flags (vsync 1, hw_clock 2, hw_completion 4, zero_copy 8).
    pub flags: u32,
    /// The `wl_output.name` of each output of `sync_output` (empty for one without).
    pub outputs: Vec<String>,
}

/// The client's presentation, fifo and commit-timing objects and what they were told.
#[derive(Default)]
pub(super) struct Timing {
    pub(super) presentation: Option<WpPresentation>,
    /// The registry that announced `wp_presentation`, its name and version there.
    pub(super) presentation_global: Option<(WlRegistry, u32, u32)>,
    pub(super) fifo_manager: Option<WpFifoManagerV1>,
    pub(super) commit_timing: Option<WpCommitTimingManagerV1>,
    /// The `clock_id` of `wp_presentation`.
    clock: Option<u32>,
    /// The outputs synced for each feedback not told yet.
    synced: HashMap<usize, Vec<String>>,
    /// Each feedback told, in the order it was told.
    told: Vec<(ClientFeedback, FeedbackEvent)>,
    feedbacks: usize,
    /// By surface.
    fifos: Vec<(WlSurface, WpFifoV1)>,
    timers: Vec<(WlSurface, WpCommitTimerV1)>,
}

impl TestClient {
    /// The `clock_id` the compositor's `wp_presentation` announced, once received.
    pub fn presentation_clock(&self) -> Option<u32> {
        self.events.timing.clock
    }

    /// Binds `wp_presentation` again at `version` (at most the one announced; the
    /// connection binds version 1): the feedback asked for from now on goes through it.
    pub fn bind_presentation(&mut self, version: u32) -> Result<(), ClientError> {
        let qh = self.queue.handle();
        let timing = &mut self.events.timing;
        let (registry, name, announced) = timing
            .presentation_global
            .as_ref()
            .ok_or(ClientError::MissingGlobal("wp_presentation"))?;
        timing.presentation = Some(registry.bind(*name, version.min(*announced), &qh, ()));
        Ok(())
    }

    /// Asks for the presentation feedback of `surface`'s next commit (which the test
    /// makes).
    pub fn request_presentation_feedback(
        &mut self,
        surface: impl Into<ClientSurface>,
    ) -> Result<ClientFeedback, ClientError> {
        let qh = self.queue.handle();
        let surface = self.events.wl_surface(surface.into())?.clone();
        let timing = &mut self.events.timing;
        let presentation = timing
            .presentation
            .as_ref()
            .ok_or(ClientError::MissingGlobal("wp_presentation"))?;
        let key = timing.feedbacks;
        timing.feedbacks += 1;
        presentation.feedback(&surface, &qh, key);
        Ok(ClientFeedback(key))
    }

    /// What the compositor told `feedback`, if it told it yet.
    pub fn feedback_event(&self, feedback: ClientFeedback) -> Option<&FeedbackEvent> {
        self.events
            .timing
            .told
            .iter()
            .find(|(f, _)| *f == feedback)
            .map(|(_, event)| event)
    }

    /// The feedbacks told so far, in the order they were told.
    pub fn feedback_order(&self) -> Vec<ClientFeedback> {
        self.events.timing.told.iter().map(|&(f, _)| f).collect()
    }

    /// Makes the fifo object of `surface` (wp_fifo_manager_v1.get_fifo).
    pub fn create_fifo(&mut self, surface: impl Into<ClientSurface>) -> Result<(), ClientError> {
        let qh = self.queue.handle();
        let surface = self.events.wl_surface(surface.into())?.clone();
        let timing = &mut self.events.timing;
        let manager = timing
            .fifo_manager
            .as_ref()
            .ok_or(ClientError::MissingGlobal("wp_fifo_manager_v1"))?;
        let fifo = manager.get_fifo(&surface, &qh, ());
        timing.fifos.push((surface, fifo));
        Ok(())
    }

    /// Sets a fifo barrier with `surface`'s next commit (`set_barrier`), and makes that
    /// commit wait for the barrier set before (`wait_barrier`) if `wait`.
    pub fn fifo(
        &mut self,
        surface: impl Into<ClientSurface>,
        set: bool,
        wait: bool,
    ) -> Result<(), ClientError> {
        let surface = self.events.wl_surface(surface.into())?;
        let (_, fifo) = self
            .events
            .timing
            .fifos
            .iter()
            .find(|(s, _)| s == surface)
            .ok_or(ClientError::NoTimingObject)?;
        if set {
            fifo.set_barrier();
        }
        if wait {
            fifo.wait_barrier();
        }
        Ok(())
    }

    /// Makes the commit timer of `surface` (wp_commit_timing_manager_v1.get_timer).
    pub fn create_commit_timer(
        &mut self,
        surface: impl Into<ClientSurface>,
    ) -> Result<(), ClientError> {
        let qh = self.queue.handle();
        let surface = self.events.wl_surface(surface.into())?.clone();
        let timing = &mut self.events.timing;
        let manager = timing
            .commit_timing
            .as_ref()
            .ok_or(ClientError::MissingGlobal("wp_commit_timing_manager_v1"))?;
        let timer = manager.get_timer(&surface, &qh, ());
        timing.timers.push((surface, timer));
        Ok(())
    }

    /// Asks that `surface`'s next commit show no earlier than `at` (in the presentation
    /// clock).
    pub fn set_commit_timestamp(
        &mut self,
        surface: impl Into<ClientSurface>,
        at: Duration,
    ) -> Result<(), ClientError> {
        let surface = self.events.wl_surface(surface.into())?;
        let (_, timer) = self
            .events
            .timing
            .timers
            .iter()
            .find(|(s, _)| s == surface)
            .ok_or(ClientError::NoTimingObject)?;
        let secs = at.as_secs();
        timer.set_timestamp((secs >> 32) as u32, secs as u32, at.subsec_nanos());
        Ok(())
    }
}

impl Dispatch<WpPresentation, ()> for Events {
    fn event(
        events: &mut Self,
        _: &WpPresentation,
        event: wp_presentation::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wp_presentation::Event::ClockId { clk_id } = event {
            events.timing.clock = Some(clk_id);
        }
    }
}

impl Dispatch<WpPresentationFeedback, usize> for Events {
    fn event(
        events: &mut Self,
        _: &WpPresentationFeedback,
        event: wp_presentation_feedback::Event,
        &key: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let told = match event {
            wp_presentation_feedback::Event::SyncOutput { output } => {
                let name = events.output_name(&output);
                events.timing.synced.entry(key).or_default().push(name);
                return;
            }
            wp_presentation_feedback::Event::Presented {
                tv_sec_hi,
                tv_sec_lo,
                tv_nsec,
                refresh,
                seq_hi,
                seq_lo,
                flags,
            } => FeedbackEvent::Presented(PresentedFeedback {
                time: Duration::new((u64::from(tv_sec_hi) << 32) | u64::from(tv_sec_lo), tv_nsec),
                refresh: Duration::from_nanos(refresh.into()),
                seq: (u64::from(seq_hi) << 32) | u64::from(seq_lo),
                flags: match flags {
                    WEnum::Value(kind) => kind.bits(),
                    WEnum::Unknown(bits) => bits,
                },
                outputs: events.timing.synced.remove(&key).unwrap_or_default(),
            }),
            wp_presentation_feedback::Event::Discarded => FeedbackEvent::Discarded,
            _ => return,
        };
        events.timing.told.push((ClientFeedback(key), told));
    }
}

impl Events {
    /// The `wl_output.name` of bound output `output`; empty without one.
    fn output_name(&self, output: &WlOutput) -> String {
        self.outputs
            .iter()
            .find(|b| b.output == *output)
            .and_then(|b| b.name.clone())
            .unwrap_or_default()
    }
}

delegate_noop!(Events: ignore WpFifoManagerV1);
delegate_noop!(Events: ignore WpFifoV1);
delegate_noop!(Events: ignore WpCommitTimingManagerV1);
delegate_noop!(Events: ignore WpCommitTimerV1);
