// SPDX-License-Identifier: GPL-3.0-or-later
//! A configuration of the heads prepared, TESTed on the whole device, then applied with what
//! was prepared (m5a-plan 3 の 21, 4.8, ADR-028 決定 19): the configurator's steps of
//! [`TtyConfigurator`](super::TtyConfigurator), with a TEST of the end state before any head
//! is turned off.
//!
//! - [`OutputConfiguration::prepare`]: the KMS steps checked as the configurator checks them
//!   (heads, modes, CRTCs), then for each head an enable lights, its first scanout buffer (of
//!   the depth the head starts with, with the modifiers the primary plane takes), the
//!   buffer's framebuffer, the mode's blob and the HDR metadata's blob
//!   ([`ConfigurationKms::prepare_head`]), in the configuration generation of the device's
//!   [`KmsOrder`]. Dropping the preparation lets them go.
//! - [`OutputConfiguration::test`]: the end state (the heads lit with their prepared buffers,
//!   the driven heads no step changes kept as they are, everything else off) in one
//!   TEST_ONLY | ALLOW_MODESET commit (`device_test::run`). [`TestError::Stale`] once the
//!   generation went on.
//! - [`OutputConfiguration::apply`]: the configurator's order (the heads to turn off, then
//!   each head to turn on), each chain made of its prepared buffer
//!   ([`ConfigurationKms::create_prepared_chain`]: Smithay's own TEST and the first frame
//!   use that buffer). A head refused on the way is an [`ApplyError`], and the heads are
//!   driven again as they were (the configurator's rollback, which makes new chains); one
//!   that cannot be is named ([`ApplyError::RollbackFailed`]). Stale (C4-1 of
//!   cp-m5a-1-review: what changed the device since the TEST) applies nothing.
//!
//! [`TtyConfiguration::prepare_tested`] prepares and TESTs, preparing again with the next
//! scanout buffers each time KMS refuses ([`ScanoutFormat::fallbacks`]: without RC_CCS_CC,
//! then the implicit modifier), which the configurator asks a chain for again after KMS
//! refused it (P3.md 7). KMS names no head, so every head lit steps down together.
//!
//! The caller holds the device's turn ([`KmsOrder`]'s `Configure`) around the TEST and the
//! apply and ends it; a preparation is not kept beyond one turn (wlr-output-management's
//! `test` and `apply` each prepare their own, P3.md 7).

use std::collections::BTreeMap;

use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::{Format, Modifier};

use super::{ChainHolder, Drive, HeadKms, ScanoutModifiers, TtyConfigurator, TtyHeads};
use crate::app::tty::kms_order::{Admission, ConfigGeneration, KmsOrder};
use crate::backend::tty::atomic_plan::{EndState, HeadColor, KeptHead, LitHead};
use crate::backend::tty::color::ConnectorColorState;
use crate::backend::tty::color::request::BlobId;
use crate::backend::tty::device_test::TestError;
use crate::output::configure::{
    ConfigureError, FirstFailure, HeadId, KmsStep, OutputConfigurator as _,
};
use crate::output::drm::{ScanoutDepth, ScanoutError, ScanoutFormat};

/// What a head shows once a configuration lights it, before its first frame: its connector's
/// color, the depth of its scanout buffers and its VRR (what its adoption writes,
/// `heads::Adoption`), so that the TEST tests what the head will show.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct HeadStart {
    pub(crate) color: ConnectorColorState,
    pub(crate) depth: ScanoutDepth,
    pub(crate) vrr: bool,
}

impl HeadStart {
    /// SDR, 8 bits, VRR off.
    pub(crate) const SDR: Self = Self {
        color: ConnectorColorState::SDR,
        depth: ScanoutDepth::Bits8,
        vrr: false,
    };
}

/// A configuration to prepare: the KMS steps (as the configurator takes them), and how each
/// head they light starts ([`HeadStart::SDR`] for one not listed).
#[derive(Clone, Debug, Default)]
pub(crate) struct CandidateConfig {
    pub(crate) kms: Vec<KmsStep>,
    pub(crate) starts: BTreeMap<HeadId, HeadStart>,
}

/// The KMS objects a device prepared for one head.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct PreparedIds {
    /// The primary plane the head's chain scans out from.
    pub(crate) primary: u32,
    /// The framebuffer of the prepared first buffer.
    pub(crate) fb: u32,
    /// The fourcc and modifier of the prepared first buffer.
    pub(crate) format: Format,
    pub(crate) mode_blob: BlobId,
    /// The HDR_OUTPUT_METADATA blob; none for a color without metadata.
    pub(crate) metadata_blob: Option<BlobId>,
}

/// The KMS device as a configuration prepares, TESTs and applies on it: on top of
/// [`HeadKms`], a head's first buffer prepared before any modeset, the TEST of a whole end
/// state, and a chain that starts with a prepared buffer. [`DeviceHeads`](super::DeviceHeads)
/// on hardware, the testkit's `FakeKms` in tests.
pub(crate) trait ConfigurationKms: HeadKms {
    /// What the device prepared for one head: its first buffer, the buffer's framebuffer
    /// and its blobs, let go when dropped.
    type Prepared;

    /// The formats the renderer draws (the scanout buffers' formats come from them).
    fn render_formats(&self) -> FormatSet;

    /// Prepares the first scanout buffer of `connector`'s chain driven as `drive` says: of
    /// `format`'s fourcc, with one of `format`'s modifiers that the primary plane of the
    /// CRTC takes ([`ScanoutFormat::on_primary`]), its framebuffer, the mode's blob, and the
    /// blob of `color`'s HDR metadata. Commits nothing.
    fn prepare_head(
        &mut self,
        connector: u32,
        drive: &Drive,
        format: &ScanoutFormat,
        color: &ConnectorColorState,
    ) -> Result<(Self::Prepared, PreparedIds), PrepareError>;

    /// TESTs `end` on the whole device (`device_test::run`).
    fn test_end_state(&mut self, end: &EndState) -> Result<(), TestError>;

    /// Makes `connector`'s chain as [`HeadKms::create_chain`] does, starting with the buffer
    /// of `prepared` (its own TEST_ONLY commit and its first frame use that buffer).
    fn create_prepared_chain(
        &mut self,
        connector: u32,
        drive: &Drive,
        prepared: Self::Prepared,
    ) -> Result<Self::Chain, ScanoutError>;
}

/// Why a configuration could not be prepared (nothing was touched).
#[derive(Debug, thiserror::Error)]
pub(crate) enum PrepareError {
    /// The steps ask for a head, a mode or CRTCs the heads do not have.
    #[error(transparent)]
    Configure(#[from] ConfigureError),
    /// The renderer cannot draw the head's scanout buffers.
    #[error(transparent)]
    Scanout(#[from] ScanoutError),
    /// The primary plane of the head's CRTC takes none of the buffers the renderer draws.
    #[error("the primary plane of CRTC {crtc} takes none of the scanout buffers")]
    NoPrimaryFormat { crtc: u32 },
    /// The device could not make the buffer, its framebuffer or a blob.
    #[error("KMS: {0}")]
    Kms(#[source] Box<dyn std::error::Error + Send + Sync>),
}

/// The step of an apply that KMS refused.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ApplyStage {
    /// Making the head's chain (its own TEST_ONLY commit of the prepared buffer).
    Chain,
    /// The head's first frame (the modeset).
    FirstFrame,
}

impl std::fmt::Display for ApplyStage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Chain => "making its chain",
            Self::FirstFrame => "its first frame",
        })
    }
}

/// Why a configuration was not applied.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ApplyError {
    /// The device changed since the configuration was prepared and TESTed: nothing was
    /// applied; it is to be prepared again.
    #[error("the configuration was prepared before the outputs changed")]
    Stale,
    /// KMS refused `head` at `stage`; the heads are driven again as they were.
    #[error("KMS refused head {} at {stage}: {reason}", head.0)]
    Failed {
        head: HeadId,
        stage: ApplyStage,
        reason: String,
    },
    /// The device was inactive: nothing was applied.
    #[error("the configuration cannot be applied while the session is paused")]
    Unavailable,
    /// As [`Failed`](Self::Failed) (as [`NotYet`](Self::NotYet) when `head` could not be
    /// lit for now; `head` could not be lit, with the reason, when it failed of
    /// something else: `cause`), but the heads `off` could not be driven again as they were:
    /// they are off. Those of them, and `head`, that may light later are in `not_yet`.
    #[error(
        "{} at {stage}: {reason}; heads left off: {off:?}",
        if *.cause == FirstFailure::Kms {
            format!("KMS refused head {}", head.0)
        } else {
            format!("head {} could not be lit", head.0)
        }
    )]
    RollbackFailed {
        head: HeadId,
        stage: ApplyStage,
        reason: String,
        cause: FirstFailure,
        off: Vec<HeadId>,
        not_yet: Vec<HeadId>,
    },
    /// As [`Failed`](Self::Failed), but KMS did not refuse `head`: it could not be lit at
    /// `stage` while kokeWM was out of fds, or the GPU or KMS busy (judgment-log J-11490).
    #[error("head {} could not be lit at {stage}: {reason}", head.0)]
    NotYet {
        head: HeadId,
        stage: ApplyStage,
        reason: String,
    },
}

/// Why [`TtyConfiguration::prepare_tested`] has no configuration to apply.
#[derive(Debug, thiserror::Error)]
pub(crate) enum NotPrepared {
    #[error(transparent)]
    Prepare(#[from] PrepareError),
    #[error(transparent)]
    Test(#[from] TestError),
}

/// What the arbitration does when KMS refuses a configuration's TEST (m5a-plan 3 の 22).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum OnRefusedTest {
    /// Nothing is touched, and the refusal is the answer: a change asked for while kokeWM
    /// runs (kokectl, a reload of `outputs.toml`; M6's requests).
    Refuse,
    /// A WARN, and the heads are configured one at a time without the TEST, as before M5a
    /// (each chain's own TEST, its first frame's modeset, and the rollback when KMS refuses a
    /// head): the start, a hotplug and an activation, where lighting the heads KMS takes
    /// beats leaving every screen dark.
    HeadByHead,
}

/// Logged when a configuration cannot be TESTed and is applied as before M5a.
const UNTESTED: &str = "the configuration is not TESTed; driving the heads one at a time";

/// The holder of a configuration that is only TESTed (`kokectl output test`): it is never
/// handed a chain.
#[derive(Debug)]
pub(crate) struct TestOnly;

impl<K: HeadKms> ChainHolder<K> for TestOnly {
    fn release(&mut self, _head: HeadId) {}

    fn adopt(
        &mut self,
        _kms: &mut K,
        _head: HeadId,
        _drive: &Drive,
        _chain: K::Chain,
    ) -> Result<(), ScanoutError> {
        Err(ScanoutError::Kms(
            "a configuration that is only TESTed lights no head".into(),
        ))
    }
}

/// Prepares, TESTs and applies a configuration (m5a-plan 4.8).
pub(crate) trait OutputConfiguration {
    /// A configuration prepared, for one TEST and one apply.
    type Prepared;

    /// Checks `candidate` and prepares what its end state needs.
    fn prepare(&mut self, candidate: &CandidateConfig) -> Result<Self::Prepared, PrepareError>;

    /// TESTs the end state of `prepared` on the whole device.
    fn test(&mut self, prepared: &Self::Prepared) -> Result<(), TestError>;

    /// Applies `prepared` with what was prepared.
    fn apply(&mut self, prepared: Self::Prepared) -> Result<(), ApplyError>;
}

/// A configuration a [`TtyConfiguration`] prepared on the device `K`.
pub(crate) struct Prepared<K: ConfigurationKms> {
    generation: ConfigGeneration,
    /// Which of each head's [`ScanoutFormat::fallbacks`] was prepared.
    fallback: usize,
    /// Some head has a fallback after it.
    more: bool,
    off: Vec<HeadId>,
    on: Vec<PreparedHead<K>>,
    kept: Vec<KeptHead>,
}

impl<K: ConfigurationKms> std::fmt::Debug for Prepared<K> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Prepared")
            .field("generation", &self.generation)
            .field("fallback", &self.fallback)
            .field("more", &self.more)
            .field("off", &self.off)
            .field(
                "on",
                &self.on.iter().map(|h| (h.head, h.ids)).collect::<Vec<_>>(),
            )
            .field("kept", &self.kept)
            .finish_non_exhaustive()
    }
}

impl<K: ConfigurationKms> Prepared<K> {
    /// The prepared first buffers' formats, by head, in the order the heads are lit.
    pub(crate) fn formats(&self) -> Vec<(HeadId, Format)> {
        self.on.iter().map(|h| (h.head, h.ids.format)).collect()
    }

    /// The end state the TEST tests: each head lit with its prepared buffer, blobs, color
    /// and VRR, each driven head no step changes kept as it is.
    pub(crate) fn end_state(&self) -> EndState {
        let side = |v: i32| u32::try_from(v).expect("a mode's side is positive");
        let heads = self
            .on
            .iter()
            .map(|h| LitHead {
                connector: h.connector,
                crtc: h.drive.crtc,
                primary: h.ids.primary,
                fb: h.ids.fb,
                mode_blob: h.ids.mode_blob,
                size: (side(h.drive.mode.size.w()), side(h.drive.mode.size.h())),
                color: HeadColor {
                    colorspace: h.start.color.colorspace,
                    metadata_blob: h.ids.metadata_blob,
                    max_bpc: h.start.color.max_bpc,
                },
                vrr: h.start.vrr,
            })
            .collect();
        EndState {
            heads,
            kept: self.kept.clone(),
        }
    }
}

/// One head a configuration lights, with what the device prepared for it.
struct PreparedHead<K: ConfigurationKms> {
    head: HeadId,
    connector: u32,
    drive: Drive,
    start: HeadStart,
    ids: PreparedIds,
    held: K::Prepared,
}

/// The [`OutputConfiguration`] of the TTY mode: the configurator's heads on the KMS device
/// `K`, handing the chains to `H`, in the configuration generations of the device's
/// [`KmsOrder`].
pub(crate) struct TtyConfiguration<'a, K, H> {
    configurator: TtyConfigurator<'a, K, H>,
    order: &'a mut KmsOrder,
}

impl TtyHeads {
    /// The configuration of these heads on `kms`, which hands the chains to `holder`, in the
    /// generations of `order` (the device's).
    pub(crate) fn configuration<'a, K, H>(
        &'a mut self,
        kms: &'a mut K,
        holder: &'a mut H,
        order: &'a mut KmsOrder,
    ) -> TtyConfiguration<'a, K, H> {
        TtyConfiguration {
            configurator: self.configurator(kms, holder),
            order,
        }
    }
}

impl TtyHeads {
    /// TESTs `candidate` on `kms` in the generation of `order` without applying it
    /// (`kokectl output test`; M6's `test`): [`TtyConfiguration::prepare_tested`], whose
    /// preparation is then let go. The first buffer each head it lights would start with,
    /// in the order the heads would be lit.
    pub(crate) fn test_only<K: ConfigurationKms>(
        &mut self,
        kms: &mut K,
        order: &mut KmsOrder,
        candidate: &CandidateConfig,
    ) -> Result<Vec<(HeadId, Format)>, NotPrepared> {
        let prepared = self
            .configuration(kms, &mut TestOnly, order)
            .prepare_tested(candidate)?;
        Ok(prepared.formats())
    }
}

impl<K: ConfigurationKms, H: ChainHolder<K>> TtyConfiguration<'_, K, H> {
    /// Configures the heads as `candidate` says, TESTing its end state on the whole device
    /// before any head is turned off (m5a-plan 3 の 22): the steps checked first (heads,
    /// modes, CRTCs; nothing touched), then [`prepare_tested`](Self::prepare_tested) and the
    /// apply with what passed. When KMS refuses the TEST, `on_refused` says what follows:
    /// [`ConfigureError::TestRefused`] with nothing touched, or a WARN and the
    /// configurator's head-by-head apply; so for a head KMS refuses in the apply (the heads
    /// are back as they were then): [`ConfigureError::Refused`] naming it and its stage, or a
    /// WARN and the head-by-head apply. A head that could not be lit for now in the
    /// apply (the heads back as they were) is [`ConfigureError::NotYet`] whatever
    /// `on_refused` says, and heads that could not be driven again are
    /// [`ConfigureError::RollbackFailed`] (saying what the head failed of: KMS, what passes, or
    /// something else) whatever it says. A configuration that cannot be TESTed (the device inactive, the end
    /// state not planned or not read, the buffers not prepared) is applied head by head,
    /// which answers as before M5a. Steps that change nothing are not TESTed.
    pub(crate) fn arbitrate(
        &mut self,
        candidate: &CandidateConfig,
        on_refused: OnRefusedTest,
    ) -> Result<(), ConfigureError> {
        let leased = self.configurator.kms.leased_crtcs();
        let change = self.configurator.heads.change(&candidate.kms, &leased)?;
        if change.off.is_empty() && change.on.is_empty() {
            return Ok(());
        }
        let untested = match self.prepare_tested(candidate) {
            Ok(prepared) => match self.apply(prepared) {
                Ok(()) => return Ok(()),
                Err(ApplyError::Failed {
                    head,
                    stage,
                    reason,
                }) => match on_refused {
                    OnRefusedTest::Refuse => {
                        return Err(ConfigureError::Refused {
                            head,
                            reason: format!("{stage}: {reason}"),
                        });
                    }
                    // The heads are back as they were: each may light with its own chain.
                    OnRefusedTest::HeadByHead => {
                        tracing::warn!(
                            head = head.0,
                            %stage,
                            %reason,
                            "KMS refused a head of the TESTed configuration; driving the heads \
                             one at a time"
                        );
                        return self.configurator.apply(&candidate.kms);
                    }
                },
                Err(ApplyError::RollbackFailed {
                    head,
                    stage,
                    reason,
                    cause,
                    off,
                    not_yet,
                }) => {
                    return Err(ConfigureError::RollbackFailed {
                        head,
                        reason: format!("{stage}: {reason}"),
                        cause,
                        off,
                        not_yet,
                    });
                }
                // Lighting the heads one at a time would want the same fds, GPU and KMS.
                Err(ApplyError::NotYet {
                    head,
                    stage,
                    reason,
                }) => {
                    return Err(ConfigureError::NotYet {
                        head,
                        reason: format!("{stage}: {reason}"),
                    });
                }
                // Nothing was applied: the device paused, or changed since the TEST.
                Err(e @ (ApplyError::Stale | ApplyError::Unavailable)) => (e.to_string(), false),
            },
            Err(NotPrepared::Test(refused @ TestError::Refused { .. })) => match on_refused {
                OnRefusedTest::Refuse => {
                    return Err(ConfigureError::TestRefused {
                        reason: refused.to_string(),
                    });
                }
                OnRefusedTest::HeadByHead => {
                    tracing::warn!(
                        error = %refused,
                        "KMS refused the configuration's TEST; driving the heads one at a time"
                    );
                    return self.configurator.apply(&candidate.kms);
                }
            },
            Err(NotPrepared::Prepare(PrepareError::Configure(e))) => return Err(e),
            Err(e @ NotPrepared::Test(TestError::Unavailable(_) | TestError::Stale)) => {
                (e.to_string(), false)
            }
            Err(e) => (e.to_string(), true),
        };
        match untested {
            (reason, true) => tracing::warn!(%reason, "{UNTESTED}"),
            (reason, false) => tracing::info!(%reason, "{UNTESTED}"),
        }
        self.configurator.apply(&candidate.kms)
    }

    /// Prepares `candidate` and TESTs it; while KMS refuses it, prepares it again with each
    /// head's next scanout buffers ([`ScanoutFormat::fallbacks`]) and TESTs again. The
    /// preparation that passed; else, when the first preparation or TEST fails, that
    /// failure, and once KMS refused it, the last refusal (a WARN tells why the next buffers
    /// could not be prepared or TESTed: the refusal, not that, answers the configuration).
    pub(crate) fn prepare_tested(
        &mut self,
        candidate: &CandidateConfig,
    ) -> Result<Prepared<K>, NotPrepared> {
        let mut prepared = self.prepare(candidate)?;
        let mut refused = match self.test(&prepared) {
            Ok(()) => return Ok(prepared),
            Err(refused @ TestError::Refused { .. }) => refused,
            Err(e) => return Err(e.into()),
        };
        let kept = |refused: TestError, error: &dyn std::error::Error| {
            tracing::warn!(
                %refused,
                %error,
                "cannot prepare or TEST an alternative after KMS refused the configuration"
            );
            NotPrepared::Test(refused)
        };
        while prepared.more {
            let fallback = prepared.fallback + 1;
            drop(prepared);
            prepared = match self.prepare_with(candidate, fallback) {
                Ok(prepared) => prepared,
                Err(e) => return Err(kept(refused, &e)),
            };
            tracing::info!(
                error = %refused,
                buffers = ?prepared.formats(),
                "KMS refused the configuration; preparing it again with other scanout buffers"
            );
            refused = match self.test(&prepared) {
                Ok(()) => return Ok(prepared),
                Err(again @ TestError::Refused { .. }) => again,
                Err(e) => return Err(kept(refused, &e)),
            };
        }
        Err(refused.into())
    }

    /// Prepares `candidate` with each head's `fallback`-th scanout buffers (its last for a
    /// head with fewer).
    fn prepare_with(
        &mut self,
        candidate: &CandidateConfig,
        fallback: usize,
    ) -> Result<Prepared<K>, PrepareError> {
        let TtyConfigurator { heads, kms, .. } = &mut self.configurator;
        let change = heads.change(&candidate.kms, &kms.leased_crtcs())?;
        let render = kms.render_formats();
        let mut asks = Vec::with_capacity(change.on.len());
        for &(head, drive) in &change.on {
            let start = candidate
                .starts
                .get(&head)
                .copied()
                .unwrap_or(HeadStart::SDR);
            let fallbacks = match ScanoutFormat::of(start.depth, &render) {
                Ok(format) => format.fallbacks(),
                Err(ScanoutError::NoRenderFormat(_)) => {
                    match ScanoutFormat::alpha_fallback(start.depth, &render) {
                        Some(alpha) => alpha.fallbacks(),
                        None => {
                            return Err(
                                ScanoutError::NoRenderFormat(start.depth.fourccs()[0]).into()
                            );
                        }
                    }
                }
                Err(e) => return Err(e.into()),
            };
            asks.push((head, drive, start, fallbacks));
        }
        let more = asks
            .iter()
            .any(|(.., fallbacks)| fallbacks.len() > fallback + 1);
        let mut on = Vec::with_capacity(asks.len());
        for (head, mut drive, start, fallbacks) in asks {
            let format = &fallbacks[fallback.min(fallbacks.len() - 1)];
            if format.modifiers() == [Modifier::Invalid] {
                drive.modifiers = ScanoutModifiers::Implicit;
            }
            let connector = heads.connectors[&head].id;
            let prepared = match kms.prepare_head(connector, &drive, format, &start.color) {
                Ok(ok) => ok,
                Err(err @ (PrepareError::Kms(_) | PrepareError::NoPrimaryFormat { .. }))
                    if format.fourcc() == start.depth.fourccs()[0] =>
                {
                    let Some(alpha) = ScanoutFormat::alpha_fallback(start.depth, &render) else {
                        return Err(err);
                    };
                    let alpha_fallbacks = alpha.fallbacks();
                    let alpha_format = &alpha_fallbacks[fallback.min(alpha_fallbacks.len() - 1)];
                    if alpha_format.modifiers() == [Modifier::Invalid] {
                        drive.modifiers = ScanoutModifiers::Implicit;
                    }
                    tracing::info!(
                        fourcc = %alpha_format.fourcc(),
                        error = %err,
                        "retrying head preparation with alpha fourcc"
                    );
                    kms.prepare_head(connector, &drive, alpha_format, &start.color)?
                }
                Err(err) => return Err(err),
            };
            let (held, ids) = prepared;
            on.push(PreparedHead {
                head,
                connector,
                drive,
                start,
                ids,
                held,
            });
        }
        let kept = heads
            .driven
            .iter()
            .filter(|(head, _)| !change.off.contains(head))
            .map(|(head, drive)| KeptHead {
                connector: heads.connectors[head].id,
                crtc: drive.crtc,
            })
            .collect();
        Ok(Prepared {
            generation: self.order.generation(),
            fallback,
            more,
            off: change.off,
            on,
            kept,
        })
    }

    /// KMS refused `head` at `stage` with `error` while `prepared` was applied, or it could
    /// not be lit for now: the heads are driven again as in `before`, those of
    /// `asked` turned off first (the configurator's rollback).
    fn roll_back(
        &mut self,
        before: &BTreeMap<HeadId, Drive>,
        asked: &[HeadId],
        head: HeadId,
        stage: ApplyStage,
        error: &ScanoutError,
    ) -> ApplyError {
        match self.configurator.roll_back(before, asked, head, error) {
            ConfigureError::RollbackFailed {
                reason,
                cause,
                off,
                not_yet,
                ..
            } => ApplyError::RollbackFailed {
                head,
                stage,
                reason,
                cause,
                off,
                not_yet,
            },
            ConfigureError::NotYet { reason, .. } => ApplyError::NotYet {
                head,
                stage,
                reason,
            },
            refused => ApplyError::Failed {
                head,
                stage,
                reason: match refused {
                    ConfigureError::Refused { reason, .. } => reason,
                    other => other.to_string(),
                },
            },
        }
    }
}

impl<K: ConfigurationKms, H: ChainHolder<K>> OutputConfiguration for TtyConfiguration<'_, K, H> {
    type Prepared = Prepared<K>;

    fn prepare(&mut self, candidate: &CandidateConfig) -> Result<Prepared<K>, PrepareError> {
        self.prepare_with(candidate, 0)
    }

    /// [`TestError::Stale`] once the device's generation went on since `prepared`.
    fn test(&mut self, prepared: &Prepared<K>) -> Result<(), TestError> {
        if prepared.generation != self.order.generation() {
            return Err(TestError::Stale);
        }
        self.configurator.kms.test_end_state(&prepared.end_state())
    }

    fn apply(&mut self, prepared: Prepared<K>) -> Result<(), ApplyError> {
        match self.order.before_apply(prepared.generation) {
            Admission::Run => {}
            Admission::Inactive => return Err(ApplyError::Unavailable),
            _ => return Err(ApplyError::Stale),
        }
        let Prepared { off, on, .. } = prepared;
        let before = self.configurator.heads.driven.clone();
        for head in off {
            self.configurator.turn_off(head);
        }
        let asked: Vec<HeadId> = on.iter().map(|on| on.head).collect();
        let mut on = on.into_iter();
        while let Some(PreparedHead {
            head,
            connector,
            drive,
            held,
            ..
        }) = on.next()
        {
            let TtyConfigurator { kms, holder, .. } = &mut self.configurator;
            let adopted = match kms.create_prepared_chain(connector, &drive, held) {
                Ok(chain) => holder
                    .adopt(kms, head, &drive, chain)
                    .map_err(|e| (ApplyStage::FirstFrame, e)),
                Err(e) => Err((ApplyStage::Chain, e)),
            };
            match adopted {
                Ok(()) => self.configurator.driven_as(head, drive),
                Err((stage, e)) => {
                    drop(on);
                    return Err(self.roll_back(&before, &asked, head, stage, &e));
                }
            }
        }
        Ok(())
    }
}

#[cfg(all(test, feature = "testkit"))]
mod tests;
