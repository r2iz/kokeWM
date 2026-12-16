// SPDX-License-Identifier: GPL-3.0-or-later
//! The linux-dmabuf global and the dmabuf feedback of the surfaces.
//!
//! The global's default feedback is the renderer's formats in a single render tranche on
//! the main device, with import checks deferred out of dispatch to the renderer. A surface
//! a plane may scan out gets a feedback of its own (ADR-028 decision 11, m5a-tables 3.4):
//! its primary scan-out output's scanout tranche (the formats the output's primary plane
//! takes from a client with its swapchain's buffers and the renderer samples, on the
//! output's node; an overlay candidate's: the pairs the primary plane takes and the renderer
//! samples), then the render tranche, while the plane policy tries it and a plane took it or
//! refused only its buffer; the render tranche alone otherwise ([`OutputFeedback`]). The
//! surface keeps what each output that judged it offered it and the feedback chosen for it
//! ([`SurfaceFeedback`]): an output that lets it go hands it to another that offered it one
//! (cp-m5a-2-review B2-4), and a client that asks for the surface's feedback only later gets
//! the one chosen (B2-6).

use std::cell::RefCell;
use std::io;

use smithay::backend::allocator::dmabuf::{Dmabuf, WeakDmabuf};
use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::{Buffer as _, Format, Modifier};
use smithay::backend::renderer::element::{
    Id, RenderElementPresentationState, RenderElementState, RenderElementStates, RenderingReason,
    default_primary_scanout_output_compare,
};
use smithay::backend::renderer::utils::with_renderer_surface_state;
use smithay::desktop::utils::update_surface_primary_scanout_output;
use smithay::output::{Output, WeakOutput};
use smithay::reexports::wayland_protocols::wp::linux_dmabuf::zv1::server::zwp_linux_dmabuf_feedback_v1::TrancheFlags;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::compositor::{add_pre_commit_hook, with_states};
use smithay::wayland::dmabuf::{
    DmabufFeedback, DmabufFeedbackBuilder, DmabufGlobal, DmabufHandler, DmabufState,
    ImportNotifier, SurfaceDmabufFeedbackState, get_dmabuf,
};

use super::State;
use super::census_keys::PENDING_DMABUF_IMPORTS;
use super::client::{ClientWarning, first_warning_of};
use super::deferred::{DmabufImporter, ImportFailed, PendingDmabufImport};
use super::implicit_sync::pending_dmabuf;
use super::output_planes::Judged;
use super::scanout_holds::ScanoutPlane;
use crate::output::drm::primary_framebuffer_format;
use crate::output::planes::{Candidate, FormatClass};
use crate::output::{ElementOutcome, PlaneOutcome, RenderingFallback};
use crate::vk_smithay::VkRenderer;
use buffers::OverCap;
use rejection::Rejection;

pub(crate) mod buffers;
pub(crate) mod holders;
pub(crate) mod rejection;

/// The renderer checks a client dmabuf by importing it into its texture cache (as not used
/// until a frame imports it). An import that fails on a lost device is the loss's, whatever
/// its error (m5b-plan 4.10); any other failure says whose fault it is (koke-gpu's
/// `ImportFault`, dog3). A destroyed wl_buffer's imports are dropped at once.
impl DmabufImporter for VkRenderer {
    fn import(&mut self, d: &Dmabuf) -> Result<(), ImportFailed> {
        self.import_dmabuf(d).map_err(|e| {
            if matches!(self.gpu().completed(), Err(koke_gpu::GpuError::DeviceLost)) {
                ImportFailed::DeviceLost
            } else {
                ImportFailed::Rejected(Rejection::new(e.import_fault(), &e))
            }
        })
    }

    fn forget(&mut self, d: &WeakDmabuf) {
        self.forget_dmabuf(d);
    }
}

impl State {
    /// The wl_buffer of a client's dmabuf was destroyed: the renderer forgets its imports
    /// after dispatch, and the buffer no longer counts as live (`app.dmabuf_buffers`).
    pub(crate) fn dmabuf_destroyed(&mut self, buffer: &WlBuffer) {
        let Ok(dmabuf) = get_dmabuf(buffer) else {
            return;
        };
        let now = koke_time::Clock::now(&self.clock);
        self.dmabuf_buffers.destroyed(dmabuf, now);
        self.deferred.forgotten_dmabufs.push(dmabuf.weak());
    }

    /// Forgets the census entries of dmabufs that are gone, such as those whose import was
    /// just rejected (`app::dmabuf::buffers`).
    pub(crate) fn forget_gone_dmabufs(&mut self) {
        self.dmabuf_buffers.sweep_gone();
    }

    /// The clients' dmabufs' census at `now` (`app::dmabuf::buffers`), from the idle
    /// maintenance.
    pub(crate) fn sweep_dmabuf_buffers(&mut self, now: koke_time::MonoTime) {
        self.dmabuf_buffers.sweep(now);
    }

    /// Records each commit of `surface` that attaches a client dmabuf, for its release state
    /// (`app::dmabuf::buffers`; judgment-log 135, F3): the buffer counts as released once
    /// Smithay releases it after the commit.
    pub(super) fn follow_dmabuf_commits(surface: &WlSurface) {
        add_pre_commit_hook::<Self, _>(surface, |state, _, surface| {
            if let Some(dmabuf) = pending_dmabuf(surface) {
                state.dmabuf_buffers.committed(&dmabuf);
            }
        });
    }

    /// Caps of a test's for each client's live dmabufs, in place of the defaults.
    #[cfg(test)]
    pub(crate) fn set_dmabuf_caps(&mut self, caps: buffers::DmabufCaps) {
        self.dmabuf_buffers.set_caps(caps);
    }

    /// `client`'s new dmabuf would take it past a cap (judgment-log 135, F8): it is ended with
    /// `wl_display.error(no_memory)`, and kokeWM's log tells what it held.
    fn end_over_dmabuf_cap(&self, client: &ClientId, over: &OverCap) {
        let holder = self
            .dmabuf_buffers
            .holder_of(client)
            .map(|holder| self.dmabuf_holder_line(holder));
        tracing::warn!(
            reason = %over,
            holder = %holder.map_or_else(|| "none".to_owned(), |h| h.to_string()),
            "a client is ended: past its cap of dmabuf wl_buffers (no_memory)"
        );
        crate::protocols::no_memory::end_client(&self.display, client, over.to_string());
    }

    /// Tells that `client` holds half a cap's dmabufs (once for its connection): the log has
    /// what it held long before the cap ends it.
    fn warn_at_half_the_dmabuf_cap(&self, client: &ClientId) {
        let Some(holder) = self.dmabuf_buffers.holder_of(client) else {
            return;
        };
        let caps = self.dmabuf_buffers.caps();
        tracing::warn!(
            holder = %self.dmabuf_holder_line(holder),
            cap_buffers = caps.buffers,
            cap_bytes = caps.bytes,
            "a client holds half the dmabuf wl_buffers or bytes it may"
        );
    }

    /// Advertises zwp_linux_dmabuf_v1 with `formats` on the render node `main_device`,
    /// replacing an earlier advertisement.
    pub(crate) fn advertise_dmabuf(
        &mut self,
        main_device: rustix::fs::Dev,
        formats: &FormatSet,
    ) -> io::Result<()> {
        let feedback = DmabufFeedbackBuilder::new(main_device, formats.iter().copied()).build()?;
        let present = &mut self.globals.present;
        if let Some(old) = present.dmabuf_global.take() {
            present.dmabuf.destroy_global::<Self>(&self.display, old);
        }
        present.dmabuf_global = Some(
            present
                .dmabuf
                .create_global_with_default_feedback::<Self>(&self.display, &feedback),
        );
        Ok(())
    }
}

impl DmabufHandler for State {
    fn dmabuf_state(&mut self) -> &mut DmabufState {
        &mut self.globals.present.dmabuf
    }

    fn dmabuf_imported(
        &mut self,
        _global: &DmabufGlobal,
        dmabuf: Dmabuf,
        notifier: ImportNotifier,
    ) {
        let client = notifier.client().map(|client| client.id());
        let planes = match self.dmabuf_buffers.admit(&dmabuf, client.as_ref()) {
            Ok(planes) => planes,
            Err(over) => {
                // Only a known client is over a cap.
                if let Some(client) = &client {
                    self.end_over_dmabuf_cap(client, &over);
                }
                // Its client is ended: no event reaches it.
                notifier.failed();
                return;
            }
        };
        self.dmabuf_buffers.created(&dmabuf, client.clone(), planes);
        if let Some(client) = &client
            && self.dmabuf_buffers.at_half(client)
            && first_warning_of(client, &self.display, ClientWarning::DmabufHalfCap)
        {
            self.warn_at_half_the_dmabuf_cap(client);
        }
        self.deferred.dmabuf_imports.push(PendingDmabufImport {
            dmabuf,
            notifier,
            _tracked: self.census.track(PENDING_DMABUF_IMPORTS),
        });
    }

    /// The feedback an output chose for `surface` before its client asked for it (B2-6);
    /// the global's default without one.
    fn new_surface_feedback(
        &mut self,
        surface: &WlSurface,
        _global: &DmabufGlobal,
    ) -> Option<DmabufFeedback> {
        SurfaceFeedback::chosen(surface)
    }
}

/// The formats of an output's scanout tranche: the (fourcc, modifier) pairs its primary
/// plane takes (`plane`, its IN_FORMATS) that the renderer also samples (`render`), so that a
/// client that picks one can still be composited; not the implicit modifier (`INVALID`),
/// for Smithay makes no framebuffer of a client dmabuf without an explicit one
/// (`framebuffer_from_wayland_buffer`; cp-m5a-3-review E1-3); and only the 8-bit RGB
/// formats, the only ones the plane policy scans out (RGB10, half floats and YUV are always
/// composited in M5b, ADR-029 decisions 27 and 30).
pub(crate) fn scanout_formats(plane: &FormatSet, render: &FormatSet) -> FormatSet {
    plane
        .iter()
        .filter(|f| f.modifier != Modifier::Invalid && render.contains(f))
        .filter(|f| FormatClass::of(f.code as u32) == FormatClass::Rgb8)
        .copied()
        .collect()
}

/// Whether the primary plane, its swapchain's buffers in `swapchain`, takes a client buffer
/// in `buffer`: without `ALLOW_PRIMARY_PLANE_SCANOUT_ANY` (m5a-plan 3 の 2), Smithay's primary
/// plane takes it only if the framebuffer it makes of it ([`primary_framebuffer_format`]) is
/// in the swapchain's format, and composites another one without a reason
/// (`try_assign_primary_plane`, `:2993-3007`).
pub(crate) fn primary_takes(swapchain: Format, buffer: Format) -> bool {
    primary_framebuffer_format(buffer) == swapchain
}

/// The formats of an output's primary scanout tranche: the pairs its primary plane takes
/// and the renderer samples (`shared`, [`scanout_formats`]) that the primary plane takes
/// from a client while its swapchain's buffers are in `swapchain` ([`primary_takes`]).
pub(crate) fn primary_scanout_formats(shared: &FormatSet, swapchain: Format) -> FormatSet {
    shared
        .iter()
        .filter(|f| primary_takes(swapchain, **f))
        .copied()
        .collect()
}

/// The dmabuf feedback a surface gets (m5a-tables 3.4).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum FeedbackChoice {
    /// The render tranche only.
    Render,
    /// Its primary scan-out output's scanout tranche, then the render tranche.
    Scanout,
    /// The one it has.
    Keep,
}

/// m5a-tables 3.4 rows 2–7, for a surface on its primary scan-out output: the plane
/// policy's `verdict` on it (`None`: it was no candidate), how the frame showed its element
/// (`None`: not at all), whether the frame was drawn allowing the plane the policy tried it
/// for (`tried`; its presenter composites a frame whatever the wish after a device
/// rebuild), and whether its buffer is in another format than the primary plane's swapchain
/// (`other_format`, [`primary_takes`]; a primary candidate's only). Not visible (`Skipped`),
/// or tried by the policy in a frame that did not try the plane (row 2a, J-1761): the
/// feedback it has. Tried and taken, or refused for its buffer only (`FormatUnsupported`,
/// `ScanoutFailed`, and a refusal without a reason of a buffer in another format than the
/// swapchain's, which Smithay gives no reason for: another buffer may be taken): the scanout
/// tranche first. Anything else: the render tranche.
pub(crate) fn choose(
    verdict: Option<Candidate>,
    shown: Option<ElementOutcome>,
    tried: bool,
    other_format: bool,
) -> FeedbackChoice {
    match (verdict, shown) {
        (_, Some(ElementOutcome::Skipped)) => FeedbackChoice::Keep,
        (Some(Candidate::Try), _) if !tried => FeedbackChoice::Keep,
        (
            Some(Candidate::Try),
            Some(ElementOutcome::ZeroCopy | ElementOutcome::Rendering(Some(_))),
        ) => FeedbackChoice::Scanout,
        (Some(Candidate::Try), Some(ElementOutcome::Rendering(None))) if other_format => {
            FeedbackChoice::Scanout
        }
        _ => FeedbackChoice::Render,
    }
}

/// The dmabuf feedback one output gives the surface its plane policy tries (ADR-028
/// decision 11): the render feedback (the global's default), and the scanout feedback when
/// the output's primary plane, with its swapchain's buffers, takes a format the renderer
/// samples. It follows the output's frames and its swapchain's format
/// ([`OutputFeedback::frame`]); a feedback is sent only when it changes (Smithay's
/// `SurfaceDmabufFeedbackState::set_feedback`), and only to a client that asked for its
/// surface's.
#[derive(Debug)]
pub(crate) struct OutputFeedback {
    /// The render tranche on the main device (`None`: no feedback could be made, and none is
    /// sent).
    builder: Option<DmabufFeedbackBuilder>,
    /// The device of the primary plane.
    target: rustix::fs::Dev,
    /// The pairs the primary plane takes and the renderer samples ([`scanout_formats`]).
    shared: FormatSet,
    render: Option<DmabufFeedback>,
    /// The primary candidate's scanout feedback, of the swapchain's format of the latest
    /// frame (`None`: no format known yet).
    scanout: Option<ScanoutFeedback>,
    /// The overlay candidates' scanout feedback: the shared pairs (`None`: there are none).
    overlay: Option<DmabufFeedback>,
    /// The surfaces the output's frames judged last, which it may have given its scanout
    /// feedback.
    fed: Vec<WlSurface>,
}

/// The scanout feedback for one format of the primary plane's swapchain.
#[derive(Debug)]
struct ScanoutFeedback {
    swapchain: Format,
    /// `None`: the primary plane takes no shared pair with this swapchain, or the feedback
    /// could not be made (WARN).
    feedback: Option<DmabufFeedback>,
}

impl OutputFeedback {
    /// The feedbacks of an output whose primary plane, of the device `target`, takes
    /// `plane`, for a renderer on `main_device` that samples `render`: without a scanout
    /// tranche when the two share no format the primary plane takes with its swapchain's
    /// buffers.
    pub(crate) fn new(
        main_device: rustix::fs::Dev,
        render: &FormatSet,
        target: rustix::fs::Dev,
        plane: &FormatSet,
    ) -> io::Result<Self> {
        let builder = DmabufFeedbackBuilder::new(main_device, render.iter().copied());
        let shared = scanout_formats(plane, render);
        let overlay = if shared.iter().next().is_some() {
            Some(
                builder
                    .clone()
                    .add_preference_tranche(
                        target,
                        TrancheFlags::Scanout,
                        shared.iter().copied(),
                        // The versions of the main tranche (`DmabufFeedbackBuilder::new`).
                        3u32..=6,
                    )
                    .build()?,
            )
        } else {
            None
        };
        Ok(Self {
            render: Some(builder.clone().build()?),
            builder: Some(builder),
            target,
            shared,
            scanout: None,
            overlay,
            fed: Vec::new(),
        })
    }

    /// An output that sends no feedback (none could be made).
    pub(crate) fn empty() -> Self {
        Self {
            builder: None,
            target: 0,
            shared: FormatSet::default(),
            render: None,
            scanout: None,
            overlay: None,
            fed: Vec::new(),
        }
    }

    /// The output's primary plane has its swapchain's buffers in `swapchain` (`None`: not
    /// known yet): the scanout feedback is that format's, made again when it changes.
    fn follow_swapchain(&mut self, swapchain: Option<Format>) {
        let Some(swapchain) = swapchain else {
            self.scanout = None;
            return;
        };
        if self
            .scanout
            .as_ref()
            .is_some_and(|made| made.swapchain == swapchain)
        {
            return;
        }
        let formats = primary_scanout_formats(&self.shared, swapchain);
        let feedback = match &self.builder {
            Some(builder) if formats.iter().next().is_some() => builder
                .clone()
                .add_preference_tranche(
                    self.target,
                    TrancheFlags::Scanout,
                    formats.iter().copied(),
                    // The versions of the main tranche (`DmabufFeedbackBuilder::new`).
                    3u32..=6,
                )
                .build()
                .map_err(|e| {
                    tracing::warn!(%e, ?swapchain, "the scanout feedback cannot be made");
                })
                .ok(),
            _ => None,
        };
        self.scanout = Some(ScanoutFeedback {
            swapchain,
            feedback,
        });
    }

    /// A frame of `output` was queued, its planes `planes`, the surfaces the plane policy
    /// judged for it `judged` (its primary candidate and its overlay candidates), its primary
    /// plane's swapchain buffers in `swapchain` (`ScanoutChain::swapchain_format`). Each
    /// one's feedback follows m5a-tables 3.4 while `output` is its primary scan-out output: a
    /// primary candidate's scanout tranche is the pairs the swapchain lets the primary plane
    /// take (and row 6a is its), an overlay candidate's the shared pairs
    /// (Smithay's `update_surface_primary_scanout_output`: the first output that shows it,
    /// unless another one shows it at a higher refresh); a surface the output judged before
    /// and no longer does gets the render feedback back unless another output took it, and so
    /// does one it judged for the render feedback but did not show under its own id (drawn
    /// in its window's raw layer, D-2), which leaves it without a primary scan-out output.
    pub(crate) fn frame(
        &mut self,
        output: &Output,
        judged: &[Judged<'_>],
        planes: &PlaneOutcome,
        swapchain: Option<Format>,
    ) {
        self.follow_swapchain(swapchain);
        let (kept, gone): (Vec<WlSurface>, Vec<WlSurface>) = std::mem::take(&mut self.fed)
            .into_iter()
            .partition(|fed| judged.iter().any(|j| j.surface == fed));
        for before in &gone {
            self.let_go(output, before);
        }
        self.fed = kept;
        for j in judged {
            let shown = planes
                .elements
                .get(&Id::from_wayland_resource(j.surface))
                .copied();
            let (other_format, scanout) = match j.plane {
                ScanoutPlane::Primary => (
                    swapchain
                        .zip(buffer_format(j.surface))
                        .is_some_and(|(swapchain, buffer)| !primary_takes(swapchain, buffer)),
                    self.scanout.as_ref().and_then(|s| s.feedback.as_ref()),
                ),
                // An overlay plane has no swapchain: it takes any pair it lists, and its
                // refusal without a reason is no format's (J-1904).
                ScanoutPlane::Overlay => (false, self.overlay.as_ref()),
            };
            let choice = choose(Some(j.verdict), shown, j.plane_allowed, other_format);
            let feedback = match choice {
                FeedbackChoice::Scanout => scanout.or(self.render.as_ref()),
                FeedbackChoice::Render => self.render.as_ref(),
                FeedbackChoice::Keep => None,
            };
            SurfaceFeedback::offer(j.surface, output, shown, feedback);
            match primary_output(j.surface, output, shown) {
                Some(primary) if primary == *output => {
                    if let Some(feedback) = feedback {
                        send(j.surface, feedback);
                    }
                }
                // Judged but shown under no id of its own (its window drawn as its raw layer,
                // D-2): it has no primary scan-out output left (cp-m5b-4-review K3-1).
                None if choice == FeedbackChoice::Render => self.hand_over(j.surface),
                _ => {}
            }
            if !self.fed.contains(j.surface) {
                self.fed.push(j.surface.clone());
            }
        }
    }

    /// `output` is gone or turned off (m5a-tables 3.4 row 1): the surfaces it judged last get
    /// the render feedback back, unless another output took them or offered them one.
    pub(crate) fn output_gone(&mut self, output: &Output) {
        for fed in std::mem::take(&mut self.fed) {
            self.let_go(output, &fed);
        }
    }

    /// `output` no longer shows `surface` as its candidate: unless another output is its
    /// primary scan-out output, the surface gets what another output that showed it offered
    /// (B2-4), else the render feedback.
    fn let_go(&self, output: &Output, surface: &WlSurface) {
        if !surface.is_alive() {
            return;
        }
        SurfaceFeedback::withdraw(surface, output);
        if primary_output(surface, output, None).is_some() {
            return;
        }
        self.hand_over(surface);
    }

    /// `surface` has no primary scan-out output: it gets what another output that showed it
    /// offered (B2-4), which becomes its primary scan-out output, else the render feedback.
    fn hand_over(&self, surface: &WlSurface) {
        let handed =
            SurfaceFeedback::offers(surface)
                .into_iter()
                .find_map(|(other, shown, feedback)| {
                    (primary_output(surface, &other, shown).as_ref() == Some(&other))
                        .then_some(feedback)
                });
        if let Some(feedback) = handed.as_ref().or(self.render.as_ref()) {
            send(surface, feedback);
        }
    }
}

/// What the outputs whose frames judged a surface last offered it, and the feedback chosen
/// for it last (B2-4, B2-6); kept in the surface's data.
#[derive(Debug, Default)]
struct SurfaceFeedback {
    /// `None`: none was chosen (the global's default).
    chosen: Option<DmabufFeedback>,
    offers: Vec<Offer>,
}

/// The feedback an output's frames would give a surface whose primary scan-out output it is,
/// and how its last frame showed the surface's element (`None`: not at all).
#[derive(Debug)]
struct Offer {
    output: WeakOutput,
    shown: Option<ElementOutcome>,
    feedback: DmabufFeedback,
}

impl SurfaceFeedback {
    /// Runs `f` on `surface`'s record, made empty if it has none.
    fn with<T>(surface: &WlSurface, f: impl FnOnce(&mut Self) -> T) -> T {
        with_states(surface, |data| {
            data.data_map
                .insert_if_missing(|| RefCell::new(Self::default()));
            let record = data
                .data_map
                .get::<RefCell<Self>>()
                .expect("inserted if missing");
            f(&mut record.borrow_mut())
        })
    }

    /// A frame of `output` showed `surface` as `shown` and would give it `feedback` (`None`:
    /// the one `output` offered before, if any).
    fn offer(
        surface: &WlSurface,
        output: &Output,
        shown: Option<ElementOutcome>,
        feedback: Option<&DmabufFeedback>,
    ) {
        Self::with(surface, |record| {
            let at = record
                .offers
                .iter()
                .position(|o| o.output.upgrade().as_ref() == Some(output));
            match (at, feedback) {
                (Some(at), Some(feedback)) => {
                    record.offers[at].shown = shown;
                    record.offers[at].feedback = feedback.clone();
                }
                (Some(at), None) => record.offers[at].shown = shown,
                (None, Some(feedback)) => record.offers.push(Offer {
                    output: output.downgrade(),
                    shown,
                    feedback: feedback.clone(),
                }),
                (None, None) => {}
            }
        });
    }

    /// `output` no longer judges `surface`: its offer goes (and those of outputs gone).
    fn withdraw(surface: &WlSurface, output: &Output) {
        Self::with(surface, |record| {
            record
                .offers
                .retain(|o| o.output.upgrade().is_some_and(|o| o != *output));
        });
    }

    /// The offers of the outputs that still judge `surface`, oldest first.
    fn offers(surface: &WlSurface) -> Vec<(Output, Option<ElementOutcome>, DmabufFeedback)> {
        Self::with(surface, |record| {
            record
                .offers
                .iter()
                .filter_map(|o| Some((o.output.upgrade()?, o.shown, o.feedback.clone())))
                .collect()
        })
    }

    /// The feedback chosen for `surface` last, if any.
    fn chosen(surface: &WlSurface) -> Option<DmabufFeedback> {
        Self::with(surface, |record| record.chosen.clone())
    }
}

/// Updates the primary scan-out output of `surface` with a frame of `output` that showed
/// its element as `shown` (`None`: not at all), and returns it. kokeWM's outcome has no
/// visible areas: every element shown counts alike, so Smithay's comparison keeps the
/// first output unless the next refreshes faster.
fn primary_output(
    surface: &WlSurface,
    output: &Output,
    shown: Option<ElementOutcome>,
) -> Option<Output> {
    let id = Id::from_wayland_resource(surface);
    let mut states = RenderElementStates::default();
    if let Some(shown) = shown {
        let presentation_state = match shown {
            ElementOutcome::ZeroCopy => RenderElementPresentationState::ZeroCopy,
            ElementOutcome::Skipped => RenderElementPresentationState::Skipped,
            ElementOutcome::Rendering(reason) => RenderElementPresentationState::Rendering {
                reason: reason.map(|r| match r {
                    RenderingFallback::FormatUnsupported => RenderingReason::FormatUnsupported,
                    RenderingFallback::ScanoutFailed => RenderingReason::ScanoutFailed,
                }),
            },
        };
        let visible_area = usize::from(shown != ElementOutcome::Skipped);
        states.states.insert(
            id,
            RenderElementState {
                visible_area,
                presentation_state,
                needs_capture: false,
            },
        );
    }
    with_states(surface, |data| {
        update_surface_primary_scanout_output(
            surface,
            output,
            data,
            None,
            &states,
            default_primary_scanout_output_compare,
        )
    })
}

/// The format and modifier of the dmabuf `surface` shows; `None` without one.
fn buffer_format(surface: &WlSurface) -> Option<Format> {
    with_renderer_surface_state(surface, |state| {
        state
            .buffer()
            .and_then(|buffer| get_dmabuf(buffer).ok().map(|dmabuf| dmabuf.format()))
    })
    .flatten()
}

/// Chooses `feedback` for `surface`: sent to the clients that asked for the surface's, if it
/// changed, and given to those that ask later (`DmabufHandler::new_surface_feedback`).
fn send(surface: &WlSurface, feedback: &DmabufFeedback) {
    SurfaceFeedback::with(surface, |record| record.chosen = Some(feedback.clone()));
    with_states(surface, |data| {
        if let Some(state) = SurfaceDmabufFeedbackState::from_states(data) {
            state.set_feedback(feedback);
        }
    });
}

#[cfg(all(test, feature = "testkit"))]
mod cap_tests;
#[cfg(all(test, feature = "gpu-tests"))]
mod gpu_tests;
#[cfg(all(test, feature = "gpu-tests"))]
mod import_probe_gpu_tests;
#[cfg(all(test, feature = "testkit"))]
mod params_tests;
#[cfg(all(test, feature = "testkit"))]
mod release_state_tests;
#[cfg(all(test, feature = "testkit"))]
mod tests;
#[cfg(all(test, feature = "gpu-tests"))]
mod unusable_gpu_tests;
