// SPDX-License-Identifier: GPL-3.0-or-later
//! The output configurator of the TTY mode (m2-plan 3.21, 3.22, 4.4): which connectors KMS
//! drives, in which mode and on which CRTC, and the arbitration that changes them.
//!
//! A head is a connected connector ([`HeadId`] is its id). The configurator turns off first
//! every driven head that the steps turn off or drive in another mode, then turns on each
//! head of an enable in turn: KMS drives a head while its scanout chain lives, and making
//! the chain tests its first buffer in an ALLOW_MODESET TEST_ONLY commit (Smithay's
//! `DrmCompositor::new`). A chain KMS refuses is asked for once more with implicit modifiers
//! (as Smithay's `DrmOutputManager` does); refused again, every head goes back to how it was
//! driven before. Smithay has no TEST of the whole device (m2-plan 1.2): [`configuration`]
//! adds one.
//!
//! The configurator holds no chain: it hands each to the [`ChainHolder`] (the app's
//! outputs, which present on them) and asks the holder to let go of a head's chain to turn
//! the head off. The holder commits the head's first frame when it takes the chain: each
//! head's TEST_ONLY commit sees its own CRTC only, so KMS may refuse a head only at that
//! modeset (the bandwidth or the PLLs the heads share), and such a refusal counts as the
//! head's refusal (m2-plan 15.2, O1). [`HeadKms`] is the KMS device: [`DeviceHeads`] on
//! hardware, the testkit's `FakeKms` in tests.
//!
//! [`configuration`] does the same steps with a TEST of the whole device first (m5a-plan
//! 4.8, M5a's X1): each head's first buffer prepared, the end state TESTed in one TEST_ONLY
//! commit before any head is turned off, and the chains made of the prepared buffers. The
//! arbitration goes through it (`TtyConfiguration::arbitrate`, m5a-plan 3 の 22, X2): a
//! refused TEST is refused, or, at the start, a hotplug and an activation, the configurator's
//! head-by-head steps above (`OnRefusedTest`).

use std::collections::{BTreeMap, BTreeSet};

use koke_color::Primaries;
use koke_geom::Size;
use smithay::backend::allocator::Modifier;
use smithay::backend::allocator::format::FormatSet;
use smithay::backend::drm::{DrmError, DrmNode, DrmSurface};

use super::color;
use crate::backend::tty::atomic_plan::EndState;
use crate::backend::tty::color::{ConnectorColorState, ConnectorRamps};
use crate::backend::tty::device_test::{self, TestError};
use crate::backend::tty::edid::vrr::{VrrRange, VrrRangeError};
use crate::backend::tty::edid::{self, HdrSink};
use crate::backend::tty::error::TtyError;
use crate::backend::tty::kms::{KmsBlob, KmsDevice};
use crate::backend::tty::lease::LeaseKms;
use crate::backend::tty::output_choice::{ConnectorFacts, ModeFacts};
use crate::output::configure::{
    ConfigureError, FirstFailure, Head, HeadId, HeadIdentity, KmsStep, Mode, OutputConfigurator,
};
use crate::output::drm::{KmsScanout, PreparedScanout, ScanoutError, ScanoutFormat};
use configuration::{ConfigurationKms, PrepareError, PreparedIds};

pub(crate) mod configuration;

/// The modifiers a head's scanout buffers may have.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum ScanoutModifiers {
    /// Every modifier the renderer draws the format with, as the TTY output has today.
    Explicit,
    /// Only the renderer's implicit one (`DRM_FORMAT_MOD_INVALID`): the driver picks the
    /// layout.
    Implicit,
}

/// How KMS drives a head.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Drive {
    pub(crate) crtc: u32,
    pub(crate) mode: Mode,
    pub(crate) modifiers: ScanoutModifiers,
}

/// The KMS device as the configurator drives it.
pub(crate) trait HeadKms {
    /// A head's scanout chain. KMS drives the head while the chain lives; dropping it turns
    /// the head's CRTC off.
    type Chain;

    /// Makes the scanout chain of `connector` driven as `drive` says: a surface on the CRTC
    /// in the mode, whose first buffer KMS tests in an ALLOW_MODESET TEST_ONLY commit.
    /// [`ScanoutError::Kms`] if KMS refuses it; [`ScanoutError::Inactive`] or
    /// [`ScanoutError::NotMaster`] while the session is away.
    fn create_chain(&mut self, connector: u32, drive: &Drive) -> Result<Self::Chain, ScanoutError>;

    /// The CRTCs leased to a client (`LeaseKms`), which no head may take.
    fn leased_crtcs(&self) -> BTreeSet<u32>;

    /// `connector`'s chain is gone: the gamma ramp of the output it showed goes from the CRTC
    /// it was on ([`ConnectorRamps::drop_ramp`]), before another chain takes either.
    fn drop_ramp(&mut self, connector: u32);
}

/// The KMS device of the TTY mode as the configurator drives it: a head's chain is a
/// surface of the device ([`KmsDevice::head_surface`]) under Smithay's DRM compositor
/// ([`KmsScanout::for_surface`], which the app's output follows once it adopts the chain),
/// with the renderer's formats, or only their implicit ones.
pub(crate) struct DeviceHeads<'a> {
    pub(crate) kms: &'a mut KmsDevice,
    /// The formats the renderer draws.
    pub(crate) render_formats: &'a FormatSet,
    /// The node of the client dmabufs the chains may scan out (the renderer's).
    pub(crate) render_node: Option<DrmNode>,
}

impl HeadKms for DeviceHeads<'_> {
    type Chain = KmsScanout;

    fn create_chain(&mut self, connector: u32, drive: &Drive) -> Result<KmsScanout, ScanoutError> {
        let surface = self.head_surface(connector, drive)?;
        let formats = self.chain_formats(drive.modifiers);
        let (gbm, cursor_size) = (self.kms.gbm().clone(), self.kms.cursor_size());
        KmsScanout::for_surface(surface, &gbm, formats, cursor_size, self.render_node)
    }

    fn leased_crtcs(&self) -> BTreeSet<u32> {
        LeaseKms::leased_crtcs(self.kms)
    }

    fn drop_ramp(&mut self, connector: u32) {
        ConnectorRamps::drop_ramp(self.kms, connector);
    }
}

impl DeviceHeads<'_> {
    /// The render formats a head's chain asks its scanout buffers of (now and when it
    /// changes depth): all of them, or only the implicit modifier's.
    fn chain_formats(&self, modifiers: ScanoutModifiers) -> FormatSet {
        match modifiers {
            ScanoutModifiers::Explicit => self.render_formats.clone(),
            ScanoutModifiers::Implicit => self
                .render_formats
                .iter()
                .filter(|f| f.modifier == Modifier::Invalid)
                .copied()
                .collect(),
        }
    }

    /// The KMS surface of `connector` driven as `drive` says.
    fn head_surface(&mut self, connector: u32, drive: &Drive) -> Result<DrmSurface, ScanoutError> {
        let mode = mode_facts(drive.mode)
            .ok_or_else(|| ScanoutError::Kms("a mode larger than KMS has".into()))?;
        self.kms
            .head_surface(connector, drive.crtc, &mode)
            .map_err(|e| match e {
                TtyError::Drm(DrmError::DeviceInactive) => ScanoutError::Inactive,
                e => ScanoutError::Kms(Box::new(e)),
            })
    }
}

/// `mode` as KMS lists a connector's modes; `None` for one larger than KMS has.
fn mode_facts(mode: Mode) -> Option<ModeFacts> {
    Some(ModeFacts {
        width: u16::try_from(mode.size.w()).ok()?,
        height: u16::try_from(mode.size.h()).ok()?,
        refresh_mhz: mode.refresh_mhz,
        preferred: false,
    })
}

/// What a configuration prepared for one head on the KMS device: its first scanout buffer
/// with its framebuffer, and its mode's and HDR metadata's blobs.
#[derive(Debug)]
pub(crate) struct DevicePrepared {
    first: PreparedScanout,
    _mode: KmsBlob,
    _metadata: Option<KmsBlob>,
}

impl ConfigurationKms for DeviceHeads<'_> {
    type Prepared = DevicePrepared;

    fn render_formats(&self) -> FormatSet {
        self.render_formats.clone()
    }

    fn prepare_head(
        &mut self,
        connector: u32,
        drive: &Drive,
        format: &ScanoutFormat,
        color: &ConnectorColorState,
    ) -> Result<(DevicePrepared, PreparedIds), PrepareError> {
        let kms = |e: TtyError| PrepareError::Kms(Box::new(e));
        let mode = mode_facts(drive.mode)
            .ok_or_else(|| PrepareError::Kms("a mode larger than KMS has".into()))?;
        let (primary, primary_formats) = self.kms.primary_plane(drive.crtc).map_err(kms)?;
        if format.on_primary(&primary_formats).is_none() {
            return Err(PrepareError::NoPrimaryFormat { crtc: drive.crtc });
        }
        let size = (u32::from(mode.width), u32::from(mode.height));
        let first = PreparedScanout::allocate(self.kms.gbm(), size, format, &primary_formats)?;
        let mode_blob = self.kms.mode_blob(connector, &mode).map_err(kms)?;
        let metadata = color
            .hdr_metadata
            .map(|metadata| self.kms.metadata_blob(&metadata))
            .transpose()
            .map_err(kms)?;
        let ids = PreparedIds {
            primary,
            fb: first.fb(),
            format: first.format(),
            mode_blob: mode_blob.id(),
            metadata_blob: metadata.as_ref().map(KmsBlob::id),
        };
        let prepared = DevicePrepared {
            first,
            _mode: mode_blob,
            _metadata: metadata,
        };
        Ok((prepared, ids))
    }

    fn test_end_state(&mut self, end: &EndState) -> Result<(), TestError> {
        device_test::run(self.kms, end)
    }

    fn create_prepared_chain(
        &mut self,
        connector: u32,
        drive: &Drive,
        prepared: DevicePrepared,
    ) -> Result<KmsScanout, ScanoutError> {
        let surface = self.head_surface(connector, drive)?;
        let formats = self.chain_formats(drive.modifiers);
        let (gbm, cursor_size) = (self.kms.gbm().clone(), self.kms.cursor_size());
        KmsScanout::from_prepared(
            surface,
            &gbm,
            formats,
            cursor_size,
            self.render_node,
            prepared.first,
        )
    }
}

/// Where the chains of the driven heads live: the app's outputs, which present on them.
pub(crate) trait ChainHolder<K: HeadKms> {
    /// Lets go of `head`'s chain, which turns its CRTC off.
    fn release(&mut self, head: HeadId);

    /// Takes `chain`, which drives `head` as `drive` says, and commits the head's first
    /// frame (it may write the head's connector color on `kms` first). Refused (the chain
    /// then dropped, which turns the CRTC off) if KMS refuses that modeset:
    /// [`ScanoutError::Kms`], or [`ScanoutError::Inactive`] / [`ScanoutError::NotMaster`]
    /// while the session is away.
    fn adopt(
        &mut self,
        kms: &mut K,
        head: HeadId,
        drive: &Drive,
        chain: K::Chain,
    ) -> Result<(), ScanoutError>;

    /// KMS refused the configuration: the heads adopted from now on are driven again as
    /// they were before it (as the app showed them, not as it wants them now).
    fn rolling_back(&mut self) {}

    /// The rollback [`rolling_back`](Self::rolling_back) began is over: the heads adopted
    /// from now on (a configuration asked again one at a time) are driven as the app wants
    /// them.
    fn rolled_back(&mut self) {}
}

/// What the TTY knows of a connector at the start: its facts, and from its EDID its
/// monitor's identity (m2-plan 3.23), HDR sink, primaries and VRR range, and whether KMS can
/// drive it with VRR.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HeadFacts {
    pub(crate) connector: ConnectorFacts,
    pub(crate) identity: HeadIdentity,
    /// The EDID's HDR static metadata; `None` without an EDID or without a block that lists
    /// static metadata type 1 (`edid::hdr_sink`).
    pub(crate) sink: Option<HdrSink>,
    /// The display's primaries from its EDID's base block (`color::edid_primaries`, m5b-plan
    /// W6); `None` without an EDID, or where its chromaticities make no color space.
    pub(crate) primaries: Option<Primaries>,
    /// The connector's vrr_capable property (`KmsDevice::vrr_capable`); `None` without one,
    /// or where it was not read.
    pub(crate) vrr_capable: Option<bool>,
    /// The EDID's VRR range (`edid::vrr::vrr_range`); `None` without an EDID or a range
    /// kokeWM reads.
    pub(crate) vrr_range: Result<Option<VrrRange>, VrrRangeError>,
}

impl HeadFacts {
    /// The facts of `connector`, whose EDID is `edid` (`None`: it reports none, and only
    /// its connector tells its monitor apart).
    pub(crate) fn read(connector: ConnectorFacts, edid: Option<&[u8]>) -> Self {
        let identity = edid::head_identity(&connector.name, edid.unwrap_or_default());
        let sink = edid.and_then(edid::hdr_sink);
        let primaries = edid
            .and_then(edid::chromaticities)
            .and_then(|stated| edid_primaries(&connector.name, &stated));
        let vrr_range = edid.map_or(Ok(None), edid::vrr::vrr_range);
        Self {
            connector,
            identity,
            sink,
            primaries,
            vrr_capable: None,
            vrr_range,
        }
    }

    /// These facts, with the connector's vrr_capable property read as `vrr_capable`.
    pub(crate) fn with_vrr_capable(mut self, vrr_capable: Option<bool>) -> Self {
        self.vrr_capable = vrr_capable;
        self
    }

    /// Whether `other`, the same connector read again, shows the same monitor: its EDID's
    /// identity, HDR sink and primaries and its physical size are the same (what the head's output
    /// advertises, and its color follows). The modes and CRTCs the device lists may change
    /// under the same monitor: a probe by another DRM master, while another VT is shown,
    /// lists other modes. A size stated on one side only tells no other monitor: an EDID
    /// may state none (0), as S6a's AV amplifier did after every other power cycle.
    pub(crate) fn shows_same_monitor(&self, other: &HeadFacts) -> bool {
        let stated = |(w, h): (u32, u32)| w > 0 && h > 0;
        let (size, other_size) = (self.connector.size_mm, other.connector.size_mm);
        self.identity == other.identity
            && self.sink == other.sink
            && self.primaries == other.primaries
            && (size == other_size || !stated(size) || !stated(other_size))
    }

    /// Whether this head, read without a probe, is to be read again after one (B3-07): its
    /// connector is connected and shows another monitor than `last` (what it showed when it
    /// was last read connected; `None`: no monitor yet). The kernel lists a connector's
    /// modes anew only when the DRM master probes it (`fill_modes`, drm_connector.c:
    /// 3358-3366): its hot-plug detection reads a new monitor's EDID and size, but keeps the
    /// modes of the monitor before. The same monitor back is not probed, also without its
    /// size (S6a's AV amplifier).
    pub(crate) fn wants_probe_after(&self, last: Option<&HeadFacts>) -> bool {
        self.connector.connected && last.is_none_or(|was| !was.shows_same_monitor(self))
    }
}

/// The primaries of `connector`'s display from the chromaticities its EDID states; none,
/// with a DEBUG, where they make no color space (ADR-029 決定 32: the output then takes its
/// color's).
fn edid_primaries(connector: &str, stated: &edid::Chromaticities) -> Option<Primaries> {
    let primaries = color::edid_primaries(stated);
    if primaries.is_none() {
        tracing::debug!(
            connector,
            %stated,
            "the EDID's chromaticities make no color space; the output takes its color's primaries"
        );
    }
    primaries
}

/// The monitor each connector showed when it was last read connected while the session was
/// the DRM master (B3-07): what a read without a probe is compared with
/// ([`HeadFacts::wants_probe_after`]), kept while the connector is unplugged. The hotplug's
/// scans read the connectors through it, on hardware and on the testkit's fake alike.
#[derive(Debug)]
pub(crate) struct KnownMonitors(BTreeMap<u32, HeadFacts>);

impl KnownMonitors {
    /// The monitors of the connected heads of `start` (read when the device was opened,
    /// the session the DRM master).
    pub(crate) fn new(start: &[HeadFacts]) -> Self {
        Self(
            start
                .iter()
                .filter(|head| head.connector.connected)
                .map(|head| (head.connector.id, head.clone()))
                .collect(),
        )
    }

    /// `heads` (read without a probe), each that shows another monitor than its connector
    /// did read again by `probe` while the session is the DRM master (`master`), and the
    /// connected ones then remembered. Otherwise (another VT is shown, or the activation has
    /// not succeeded yet) the kernel would only read a connector again: `heads` are as read,
    /// and nothing is remembered, so that the first read as the master probes what changed
    /// meanwhile. The first probe that fails is the error, and nothing is remembered then.
    pub(crate) fn refreshed(
        &mut self,
        heads: Vec<HeadFacts>,
        master: bool,
        mut probe: impl FnMut(&HeadFacts) -> Result<HeadFacts, TtyError>,
    ) -> Result<Vec<HeadFacts>, TtyError> {
        if !master {
            return Ok(heads);
        }
        let heads = heads
            .into_iter()
            .map(|head| {
                if !head.wants_probe_after(self.0.get(&head.connector.id)) {
                    return Ok(head);
                }
                tracing::info!(
                    connector = %head.connector.name,
                    "the connector shows another monitor; probing it for its modes"
                );
                probe(&head)
            })
            .collect::<Result<Vec<_>, _>>()?;
        for head in heads.iter().filter(|head| head.connector.connected) {
            self.0.insert(head.connector.id, head.clone());
        }
        Ok(heads)
    }
}

/// The heads of the KMS device, and how the configurator drives them.
#[derive(Debug)]
pub(crate) struct TtyHeads {
    heads: Vec<Head>,
    connectors: BTreeMap<HeadId, HeadConnector>,
    driven: BTreeMap<HeadId, Drive>,
}

/// What the configurator knows of a head's connector.
#[derive(Clone, Debug)]
struct HeadConnector {
    id: u32,
    name: String,
    /// In resource order.
    possible_crtcs: Vec<u32>,
    /// The CRTC the connector was on when the device was opened.
    start_crtc: Option<u32>,
    /// The monitor's size in millimetres (`(0, 0)`: unknown).
    size_mm: (u32, u32),
    /// The modes the monitor prefers.
    preferred: Vec<Mode>,
}

impl TtyHeads {
    /// The heads of the connected ones of `facts` (as the device reports them, with their
    /// monitors' identities), none of them driven.
    pub(crate) fn new(facts: &[HeadFacts]) -> Self {
        let connected = facts.iter().filter(|f| f.connector.connected);
        let heads = connected
            .clone()
            .map(|f| Head {
                id: HeadId(f.connector.id),
                identity: f.identity.clone(),
                modes: modes_preferred_first(&f.connector.modes),
            })
            .collect();
        let connectors = connected
            .map(|f| &f.connector)
            .map(|c| {
                let connector = HeadConnector {
                    id: c.id,
                    name: c.name.clone(),
                    possible_crtcs: c.possible_crtcs.clone(),
                    start_crtc: c.current_crtc,
                    size_mm: c.size_mm,
                    preferred: c
                        .modes
                        .iter()
                        .filter(|m| m.preferred)
                        .filter_map(mode_of)
                        .collect(),
                };
                (HeadId(c.id), connector)
            })
            .collect();
        Self {
            heads,
            connectors,
            driven: BTreeMap::new(),
        }
    }

    /// The heads follow the connectors of `facts` (a hotplug): the connected ones are the
    /// heads, in their order. A connector known before keeps the CRTC it was on when the
    /// device was opened; one that comes has none. How the heads are driven is the
    /// configurator's: a head that went is to be turned off first.
    pub(crate) fn follow(&mut self, facts: &[HeadFacts]) {
        let Self {
            heads, connectors, ..
        } = Self::new(facts);
        debug_assert!(
            self.driven.keys().all(|head| connectors.contains_key(head)),
            "a head that went is driven still"
        );
        let connectors = connectors
            .into_iter()
            .map(|(head, mut connector)| {
                connector.start_crtc = self.connectors.get(&head).and_then(|c| c.start_crtc);
                (head, connector)
            })
            .collect();
        self.heads = heads;
        self.connectors = connectors;
    }

    /// How `head` is driven, if it is.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "O4 reads how the heads are driven")
    )]
    pub(crate) fn driven(&self, head: HeadId) -> Option<&Drive> {
        self.driven.get(&head)
    }

    /// The connected heads, in the device's order.
    pub(crate) fn heads(&self) -> &[Head] {
        &self.heads
    }

    /// The size of `head`'s monitor in millimetres (`(0, 0)`: unknown or no such head).
    pub(crate) fn size_mm(&self, head: HeadId) -> (u32, u32) {
        self.connectors.get(&head).map_or((0, 0), |c| c.size_mm)
    }

    /// The modes `head`'s monitor prefers.
    pub(crate) fn preferred(&self, head: HeadId) -> &[Mode] {
        self.connectors.get(&head).map_or(&[], |c| &c.preferred)
    }

    /// The configurator of these heads on `kms`, which hands the chains to `holder`.
    pub(crate) fn configurator<'a, K, H>(
        &'a mut self,
        kms: &'a mut K,
        holder: &'a mut H,
    ) -> TtyConfigurator<'a, K, H> {
        TtyConfigurator {
            heads: self,
            kms,
            holder,
        }
    }
}

/// The modes of `modes` as the configuration names them, the preferred ones first.
fn modes_preferred_first(modes: &[ModeFacts]) -> Vec<Mode> {
    let (preferred, others): (Vec<&ModeFacts>, Vec<&ModeFacts>) =
        modes.iter().partition(|m| m.preferred);
    preferred
        .into_iter()
        .chain(others)
        .filter_map(mode_of)
        .collect()
}

/// A mode as KMS reports it, as the configuration names it (`None` for an empty size).
fn mode_of(mode: &ModeFacts) -> Option<Mode> {
    Some(Mode {
        size: Size::new(i32::from(mode.width), i32::from(mode.height)).ok()?,
        refresh_mhz: mode.refresh_mhz,
    })
}

/// The [`OutputConfigurator`] of the TTY mode: [`TtyHeads`] on the KMS device `K`, handing
/// the chains to `H`.
pub(crate) struct TtyConfigurator<'a, K, H> {
    heads: &'a mut TtyHeads,
    kms: &'a mut K,
    holder: &'a mut H,
}

impl<K: HeadKms, H: ChainHolder<K>> OutputConfigurator for TtyConfigurator<'_, K, H> {
    fn heads(&self) -> &[Head] {
        &self.heads.heads
    }

    fn test(&self, kms: &[KmsStep]) -> Result<(), ConfigureError> {
        self.heads.change(kms, &self.kms.leased_crtcs()).map(drop)
    }

    fn apply(&mut self, kms: &[KmsStep]) -> Result<(), ConfigureError> {
        let change = self.heads.change(kms, &self.kms.leased_crtcs())?;
        let before = self.heads.driven.clone();
        for &head in &change.off {
            self.turn_off(head);
        }
        for &(head, drive) in &change.on {
            if let Err(e) = self.turn_on(head, drive) {
                let asked: Vec<HeadId> = change.on.iter().map(|&(head, _)| head).collect();
                return Err(self.roll_back(&before, &asked, head, &e));
            }
        }
        Ok(())
    }
}

impl<K: HeadKms, H: ChainHolder<K>> TtyConfigurator<'_, K, H> {
    fn turn_off(&mut self, head: HeadId) {
        self.holder.release(head);
        if let Some(connector) = self.heads.connectors.get(&head) {
            self.kms.drop_ramp(connector.id);
        }
        self.heads.driven.remove(&head);
        tracing::info!(connector = self.heads.name(head), "head turned off");
    }

    /// Drives `head` as `drive` says, asking for implicit modifiers once if KMS refuses
    /// explicit ones, in the chain's test or at the first frame (a session going away
    /// refuses both, and a first frame that failed for want of fds, or found the GPU or KMS
    /// busy, is not refused by KMS: neither is asked again).
    fn turn_on(&mut self, head: HeadId, mut drive: Drive) -> Result<(), ScanoutError> {
        match self.drive_with(head, drive) {
            Err(e @ ScanoutError::Kms(_)) if drive.modifiers == ScanoutModifiers::Explicit => {
                tracing::warn!(
                    connector = self.heads.name(head),
                    error = %e,
                    "KMS refused the head; asking again with implicit modifiers"
                );
                drive.modifiers = ScanoutModifiers::Implicit;
                self.drive_with(head, drive)?;
            }
            driven => driven?,
        }
        self.driven_as(head, drive);
        Ok(())
    }

    /// `head` is driven as `drive` says from now on.
    fn driven_as(&mut self, head: HeadId, drive: Drive) {
        self.heads.driven.insert(head, drive);
        tracing::info!(
            connector = self.heads.name(head),
            crtc = drive.crtc,
            width = drive.mode.size.w(),
            height = drive.mode.size.h(),
            refresh_mhz = drive.mode.refresh_mhz,
            modifiers = ?drive.modifiers,
            "head driven"
        );
    }

    /// Makes `head`'s chain as `drive` says, and hands it to the holder, which commits the
    /// head's first frame.
    fn drive_with(&mut self, head: HeadId, drive: Drive) -> Result<(), ScanoutError> {
        let connector = self.heads.connectors[&head].id;
        let chain = self.kms.create_chain(connector, &drive)?;
        self.holder.adopt(self.kms, head, &drive, chain)
    }

    /// KMS refused `refused` with `error`, or it could not be lit (for now, or for
    /// something else): every head is driven again as in `before` (those of `asked`, the heads
    /// the configuration turns on, are turned off first if it lit them: also one driven as
    /// before shows something else, ADR-041). The error of the configuration; a failed
    /// rollback says what `refused` failed of ([`first_failure`]), and which heads may light
    /// later. A head that could not be lit for now is told at DEBUG: the app tells the run of
    /// such refusals once (`fd_retry`).
    fn roll_back(
        &mut self,
        before: &BTreeMap<HeadId, Drive>,
        asked: &[HeadId],
        refused: HeadId,
        error: &ScanoutError,
    ) -> ConfigureError {
        let cause = first_failure(error);
        let not_now = cause == FirstFailure::NotYet;
        let mut not_yet = Vec::new();
        if not_now {
            not_yet.push(refused);
            tracing::debug!(
                connector = self.heads.name(refused),
                %error,
                "a head could not be lit for now; driving the heads as they were"
            );
        } else {
            tracing::warn!(
                connector = self.heads.name(refused),
                %error,
                "KMS refused a head; driving the heads as they were"
            );
        }
        self.holder.rolling_back();
        let lit = self.heads.driven.keys().copied();
        let relit: Vec<HeadId> = lit.filter(|head| asked.contains(head)).collect();
        for head in relit {
            self.turn_off(head);
        }
        let mut off = Vec::new();
        for (&head, &drive) in before {
            if self.heads.driven.contains_key(&head) {
                continue;
            }
            if let Err(e) = self.turn_on(head, drive) {
                tracing::error!(
                    connector = self.heads.name(head),
                    error = %e,
                    "the head cannot be driven again as it was; it is off"
                );
                off.push(head);
                if first_failure(&e) == FirstFailure::NotYet && !not_yet.contains(&head) {
                    not_yet.push(head);
                }
            }
        }
        self.holder.rolled_back();
        let reason = error.to_string();
        if !off.is_empty() {
            ConfigureError::RollbackFailed {
                head: refused,
                reason,
                cause,
                off,
                not_yet,
            }
        } else if not_now {
            ConfigureError::NotYet {
                head: refused,
                reason,
            }
        } else {
            ConfigureError::Refused {
                head: refused,
                reason,
            }
        }
    }
}

/// What a head that `error` left unlit failed of (W11#6): KMS refused it (KMS's own error,
/// or kokeWM is not the DRM master), it could not be lit for now (want of fds, or the GPU or
/// KMS busy), or something else failed (its scene could not be made, for one).
fn first_failure(error: &ScanoutError) -> FirstFailure {
    match error {
        ScanoutError::Kms(_) | ScanoutError::NotMaster => FirstFailure::Kms,
        ScanoutError::NotYet(_) => FirstFailure::NotYet,
        _ => FirstFailure::Other,
    }
}

/// What KMS steps change: the driven heads to turn off first, then the heads to turn on, in
/// the steps' order, each on its CRTC.
#[derive(Debug)]
struct Change {
    off: Vec<HeadId>,
    on: Vec<(HeadId, Drive)>,
}

impl TtyHeads {
    /// What `kms` changes, or why it cannot be done (checked without touching KMS): every
    /// head to turn on must be connected and offer its mode, and the heads to turn on must
    /// each get a CRTC that can drive it and that no driven head keeps and no client leased
    /// (`leased`). A disable of a head that is not driven changes nothing.
    fn change(&self, kms: &[KmsStep], leased: &BTreeSet<u32>) -> Result<Change, ConfigureError> {
        let mut off: Vec<HeadId> = Vec::new();
        let mut on: Vec<(HeadId, Mode)> = Vec::new();
        for step in kms {
            let head = match *step {
                KmsStep::Disable(head) => head,
                KmsStep::Enable { head, mode } => {
                    let offered = self
                        .heads
                        .iter()
                        .find(|h| h.id == head)
                        .ok_or(ConfigureError::UnknownHead(head))?;
                    if !offered.modes.contains(&mode) {
                        return Err(ConfigureError::UnknownMode { head, mode });
                    }
                    head
                }
            };
            on.retain(|&(h, _)| h != head);
            if let KmsStep::Enable { mode, .. } = *step {
                on.push((head, mode));
            }
            if self.driven.contains_key(&head) && !off.contains(&head) {
                off.push(head);
            }
        }
        let kept: BTreeSet<u32> = self
            .driven
            .iter()
            .filter(|(head, _)| !off.contains(head))
            .map(|(_, drive)| drive.crtc)
            .chain(leased.iter().copied())
            .collect();
        let wants: Vec<(HeadId, Vec<u32>)> = on
            .iter()
            .map(|&(head, _)| (head, self.crtc_preference(head)))
            .collect();
        let crtcs = assign_crtcs(&wants, &kept).map_err(ConfigureError::NoCrtc)?;
        let on = on
            .into_iter()
            .zip(crtcs)
            .map(|((head, mode), crtc)| {
                let drive = Drive {
                    crtc,
                    mode,
                    modifiers: ScanoutModifiers::Explicit,
                };
                (head, drive)
            })
            .collect();
        Ok(Change { off, on })
    }

    /// The CRTCs that can drive `head`, best first: the one it is driven on, then the one
    /// its connector was on when the device was opened, then the others in resource order.
    fn crtc_preference(&self, head: HeadId) -> Vec<u32> {
        let connector = &self.connectors[&head];
        let preferred = [self.driven.get(&head).map(|d| d.crtc), connector.start_crtc];
        let mut crtcs: Vec<u32> = preferred
            .into_iter()
            .flatten()
            .filter(|crtc| connector.possible_crtcs.contains(crtc))
            .collect();
        for &crtc in &connector.possible_crtcs {
            if !crtcs.contains(&crtc) {
                crtcs.push(crtc);
            }
        }
        crtcs
    }

    /// The connector name of `head`, for the log.
    fn name(&self, head: HeadId) -> &str {
        self.connectors.get(&head).map_or("?", |c| c.name.as_str())
    }
}

/// A CRTC for each of `wants` (a head and the CRTCs that can drive it, best first) among
/// those not `taken`, no two heads on one CRTC; in `wants`' order. A head takes its best free
/// CRTC, moving an earlier head to another of its CRTCs when that leaves room (a bipartite
/// matching by augmenting paths). The first head left without one if there is no such
/// assignment.
pub(super) fn assign_crtcs(
    wants: &[(HeadId, Vec<u32>)],
    taken: &BTreeSet<u32>,
) -> Result<Vec<u32>, HeadId> {
    /// Finds a CRTC for `wants[i]`, moving the heads `owner` gave CRTCs to if needed.
    fn augment(
        i: usize,
        wants: &[(HeadId, Vec<u32>)],
        taken: &BTreeSet<u32>,
        owner: &mut BTreeMap<u32, usize>,
        seen: &mut BTreeSet<u32>,
    ) -> bool {
        for &crtc in &wants[i].1 {
            if taken.contains(&crtc) || !seen.insert(crtc) {
                continue;
            }
            let free = match owner.get(&crtc) {
                None => true,
                Some(&j) => augment(j, wants, taken, owner, seen),
            };
            if free {
                owner.insert(crtc, i);
                return true;
            }
        }
        false
    }

    let mut owner: BTreeMap<u32, usize> = BTreeMap::new();
    for (i, (head, _)) in wants.iter().enumerate() {
        if !augment(i, wants, taken, &mut owner, &mut BTreeSet::new()) {
            return Err(*head);
        }
    }
    let mut crtcs = vec![0; wants.len()];
    for (crtc, i) in owner {
        crtcs[i] = crtc;
    }
    Ok(crtcs)
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use koke_geom::Size;
    use koke_resource::census::Census;

    use super::{
        ChainHolder, Drive, HeadFacts, KnownMonitors, ScanoutModifiers, TtyConfigurator, TtyHeads,
    };
    use crate::app::control::ControlError;
    use crate::app::output_change::{HeadsChangeFailure, HeadsChangeOutcome};
    use crate::app::output_config::ConfigureOutputsError;
    use crate::backend::tty::error::TtyError;
    use crate::backend::tty::kms::KmsSession as _;
    use crate::backend::tty::lease::{LeaseHead, LeaseKms as _};
    use crate::backend::tty::output_choice::{ConnectorFacts, ModeFacts};
    use crate::output::configure::{ConfigureError, HeadId, KmsStep, Mode, OutputConfigurator};
    use crate::output::drm::ScanoutError;
    use crate::testkit::fake_tty::{
        CRTCS, FakeCrtc, FakeKms, dp2_connector, dp4_connector, hdmi_a2_connector, mode_facts,
    };
    use crate::testkit::tty_journal::{DeviceState, TtyEntry, TtyJournal};

    use ScanoutModifiers::{Explicit, Implicit};

    const HDMI: HeadId = HeadId(548);
    const DP2: HeadId = HeadId(521);
    const DP4: HeadId = HeadId(535);
    const CRTC_1: u32 = CRTCS[0];
    const CRTC_2: u32 = CRTCS[1];
    const CRTC_3: u32 = CRTCS[2];

    fn mode(w: i32, h: i32, refresh_mhz: u32) -> Mode {
        Mode {
            size: Size::new(w, h).expect("a valid size"),
            refresh_mhz,
        }
    }

    fn fhd() -> Mode {
        mode(1920, 1080, 60_000)
    }

    fn uhd() -> Mode {
        mode(3840, 2160, 60_000)
    }

    fn uhd_144() -> Mode {
        mode(3840, 2160, 143_998)
    }

    fn enable(head: HeadId, mode: Mode) -> KmsStep {
        KmsStep::Enable { head, mode }
    }

    fn drive(crtc: u32, mode: Mode) -> Drive {
        Drive {
            crtc,
            mode,
            modifiers: Explicit,
        }
    }

    /// What the holder was asked, in order.
    #[derive(Copy, Clone, Debug, PartialEq, Eq)]
    enum Held {
        Released(HeadId),
        Adopted(HeadId, Drive),
        RollingBack,
    }

    /// The app's outputs: the chains by head, and what it was asked. KMS refuses the first
    /// frames of the heads and modifiers in `refused_frames`, and, with a
    /// `pixel_rate_limit`, the first frame (the modeset) of a head that would take the heads
    /// the device drives then past it: the bandwidth they share, which KMS checks against
    /// every CRTC lit, and the mode of each (ADR-019 decision 3, m2-plan 15.2's O1). The
    /// first frames of the heads in `out_of_fds` fail for want of fds, whatever their
    /// modifiers (the adoption's refusal).
    #[derive(Debug, Default)]
    struct Holder {
        chains: BTreeMap<HeadId, (Drive, FakeCrtc)>,
        calls: Vec<Held>,
        refused_frames: BTreeSet<(HeadId, ScanoutModifiers)>,
        out_of_fds: BTreeSet<HeadId>,
        /// The most of width × height × refresh (mHz), summed over the device's chains.
        pixel_rate_limit: Option<u64>,
    }

    /// What a head driven in `mode` takes of the bandwidth the heads share.
    fn pixel_rate(mode: Mode) -> u64 {
        let side = |v: i32| u64::try_from(v).expect("a mode's side is positive");
        side(mode.size.w()) * side(mode.size.h()) * u64::from(mode.refresh_mhz)
    }

    /// More than DP-2 at 4K 144 Hz alone, less than that with a 1080p head beside it: the
    /// three heads of this machine at 60 Hz fit.
    const BANDWIDTH: u64 = 1_300_000_000_000;

    impl ChainHolder<FakeKms> for Holder {
        fn release(&mut self, head: HeadId) {
            self.calls.push(Held::Released(head));
            self.chains.remove(&head);
        }

        fn adopt(
            &mut self,
            kms: &mut FakeKms,
            head: HeadId,
            drive: &Drive,
            chain: FakeCrtc,
        ) -> Result<(), ScanoutError> {
            self.calls.push(Held::Adopted(head, *drive));
            assert_eq!(
                chain.crtc(),
                drive.crtc,
                "the chain drives the CRTC it says"
            );
            if self.refused_frames.contains(&(head, drive.modifiers)) {
                return Err(ScanoutError::Kms("the first frame's modeset".into()));
            }
            if self.out_of_fds.contains(&head) {
                return Err(ScanoutError::NotYet(
                    "kokeWM is out of fds: the first frame failed: Too many open files (os error 24)"
                        .into(),
                ));
            }
            // The new chain is among the device's: `create_chain` holds its CRTC.
            let taken: u64 = kms
                .driven()
                .values()
                .map(|d| pixel_rate(d.drive.mode))
                .sum();
            if self.pixel_rate_limit.is_some_and(|limit| taken > limit) {
                return Err(ScanoutError::Kms("the bandwidth the heads share".into()));
            }
            let earlier = self.chains.insert(head, (*drive, chain));
            assert!(earlier.is_none(), "{head:?} adopted while its chain lives");
            Ok(())
        }

        fn rolling_back(&mut self) {
            self.calls.push(Held::RollingBack);
        }
    }

    /// The masked EDID of this machine's monitor on `connector` (a fixture).
    fn edid(connector: &str) -> Vec<u8> {
        let path = format!(
            "{}/tests/fixtures/edid/{connector}.bin",
            env!("CARGO_MANIFEST_DIR")
        );
        std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
    }

    /// The heads of `connectors`, which report no EDID.
    fn without_edids(connectors: &[ConnectorFacts]) -> Vec<HeadFacts> {
        connectors
            .iter()
            .map(|c| HeadFacts::read(c.clone(), None))
            .collect()
    }

    /// The configurator on a fake KMS device with `connectors`.
    struct Rig {
        journal: TtyJournal,
        kms: FakeKms,
        heads: TtyHeads,
        holder: Holder,
    }

    impl Rig {
        fn new(connectors: Vec<ConnectorFacts>) -> Self {
            let journal = TtyJournal::new();
            let mut kms = FakeKms::new(journal.clone(), DeviceState::new(), &Census::default());
            kms.set_connectors(connectors.clone());
            Self {
                journal,
                kms,
                heads: TtyHeads::new(&without_edids(&connectors)),
                holder: Holder::default(),
            }
        }

        /// HDMI-A-2, DP-2 and DP-4, as on this machine.
        fn this_machine() -> Self {
            Self::new(vec![hdmi_a2_connector(), dp2_connector(), dp4_connector()])
        }

        /// This machine with HDMI-A-2 at 1080p and DP-2 at 4K 60 Hz driven, the journal and
        /// the holder's calls taken.
        fn two_driven() -> Self {
            let mut rig = Self::this_machine();
            rig.apply(&[enable(HDMI, fhd()), enable(DP2, uhd())])
                .expect("two heads are driven");
            rig.take();
            rig
        }

        fn configurator(&mut self) -> TtyConfigurator<'_, FakeKms, Holder> {
            self.heads.configurator(&mut self.kms, &mut self.holder)
        }

        fn apply(&mut self, kms: &[KmsStep]) -> Result<(), ConfigureError> {
            self.configurator().apply(kms)
        }

        /// The journal's entries and the holder's calls so far; both are then empty.
        fn take(&mut self) -> (Vec<TtyEntry>, Vec<Held>) {
            (self.journal.take(), std::mem::take(&mut self.holder.calls))
        }

        /// How KMS drives each connector, as the fake device's living chains say.
        fn kms_drives(&self) -> BTreeMap<u32, Drive> {
            self.kms
                .driven()
                .values()
                .map(|d| (d.connector, d.drive))
                .collect()
        }

        /// How the configurator says it drives each head, which the holder's chains and KMS
        /// agree with.
        fn driven(&self) -> BTreeMap<HeadId, Drive> {
            let configured: BTreeMap<HeadId, Drive> = [HDMI, DP2, DP4]
                .into_iter()
                .filter_map(|head| Some((head, *self.heads.driven(head)?)))
                .collect();
            let held: BTreeMap<HeadId, Drive> = self
                .holder
                .chains
                .iter()
                .map(|(&head, (drive, _))| (head, *drive))
                .collect();
            let kms: BTreeMap<HeadId, Drive> = self
                .kms_drives()
                .into_iter()
                .map(|(connector, drive)| (HeadId(connector), drive))
                .collect();
            assert_eq!(
                configured, held,
                "the holder has the chains of the driven heads"
            );
            assert_eq!(configured, kms, "KMS drives the heads as configured");
            configured
        }
    }

    fn create(connector: HeadId, crtc: u32, implicit: bool) -> TtyEntry {
        TtyEntry::CreateChain {
            connector: connector.0,
            crtc,
            implicit,
        }
    }

    #[test]
    fn the_heads_are_the_connected_connectors_with_their_preferred_modes_first() {
        let mut hdmi = hdmi_a2_connector();
        hdmi.modes = vec![
            mode_facts(1280, 720, 60_000, false),
            mode_facts(1920, 1080, 60_000, true),
        ];
        let mut dp4 = dp4_connector();
        dp4.connected = false;
        let mut rig = Rig::new(vec![hdmi, dp2_connector(), dp4]);

        let configurator = rig.configurator();
        let heads = configurator.heads();

        let ids: Vec<HeadId> = heads.iter().map(|h| h.id).collect();
        assert_eq!(ids, [HDMI, DP2], "DP-4 is not connected");
        assert_eq!(heads[0].identity.connector, "HDMI-A-2");
        assert_eq!(heads[0].modes, [fhd(), mode(1280, 720, 60_000)]);
        assert_eq!(heads[1].modes, [uhd(), uhd_144(), mode(3840, 2160, 30_000)]);
    }

    /// m2-plan O4: the heads follow the connectors. A head that went is no longer offered; a
    /// head that came is driven on a free CRTC (it has none from the start), and the heads
    /// known before keep the CRTCs their connectors were on at the start.
    #[test]
    fn the_heads_follow_the_connectors() {
        let mut dp4 = dp4_connector();
        dp4.connected = false;
        let mut rig = Rig::new(vec![hdmi_a2_connector(), dp2_connector(), dp4]);
        rig.apply(&[enable(HDMI, fhd()), enable(DP2, uhd())])
            .expect("two heads are driven");
        rig.apply(&[KmsStep::Disable(HDMI), KmsStep::Disable(DP2)])
            .expect("turned off");
        // As a scan reads them while kokeWM drives: no connector is on a CRTC of its own.
        let mut now = vec![hdmi_a2_connector(), dp2_connector(), dp4_connector()];
        now[1].connected = false;
        for connector in &mut now {
            connector.current_crtc = None;
        }
        rig.kms.set_connectors(now.clone());

        rig.heads.follow(&without_edids(&now));

        let ids: Vec<HeadId> = rig.heads.heads().iter().map(|h| h.id).collect();
        assert_eq!(ids, [HDMI, DP4]);
        assert_eq!(
            rig.apply(&[enable(DP2, uhd())]),
            Err(ConfigureError::UnknownHead(DP2))
        );
        rig.apply(&[enable(DP4, fhd()), enable(HDMI, fhd())])
            .expect("DP-4 and HDMI-A-2 are driven");
        assert_eq!(
            rig.driven(),
            BTreeMap::from([(DP4, drive(CRTC_1, fhd())), (HDMI, drive(CRTC_2, fhd()))]),
            "DP-4 takes the first free CRTC, HDMI-A-2 its own from the start"
        );
    }

    /// The heads are driven in the order of the steps, each on the CRTC its connector was on
    /// when the device was opened (the desktop that gets the VT back finds them there).
    #[test]
    fn the_heads_are_driven_on_the_crtcs_their_connectors_were_on() {
        let mut rig = Rig::this_machine();

        rig.apply(&[enable(HDMI, fhd()), enable(DP2, uhd()), enable(DP4, fhd())])
            .expect("configured");

        assert_eq!(
            rig.driven(),
            BTreeMap::from([
                (DP2, drive(CRTC_1, uhd())),
                (DP4, drive(CRTC_3, fhd())),
                (HDMI, drive(CRTC_2, fhd())),
            ])
        );
        assert_eq!(
            rig.take(),
            (
                vec![
                    create(HDMI, CRTC_2, false),
                    create(DP2, CRTC_1, false),
                    create(DP4, CRTC_3, false),
                ],
                vec![
                    Held::Adopted(HDMI, drive(CRTC_2, fhd())),
                    Held::Adopted(DP2, drive(CRTC_1, uhd())),
                    Held::Adopted(DP4, drive(CRTC_3, fhd())),
                ]
            )
        );
    }

    /// Whatever the steps' order: DP-4 can only be driven on the CRTC HDMI-A-2 leaves.
    #[test]
    fn heads_are_turned_off_before_heads_are_turned_on() {
        let mut dp4 = dp4_connector();
        dp4.possible_crtcs = vec![CRTC_2];
        dp4.current_crtc = None;
        let mut rig = Rig::new(vec![hdmi_a2_connector(), dp2_connector(), dp4]);
        rig.apply(&[enable(HDMI, fhd())]).expect("HDMI-A-2 driven");
        rig.take();

        rig.apply(&[enable(DP4, fhd()), KmsStep::Disable(HDMI)])
            .expect("configured");

        assert_eq!(rig.driven(), BTreeMap::from([(DP4, drive(CRTC_2, fhd()))]));
        assert_eq!(
            rig.take(),
            (
                vec![TtyEntry::CrtcOff(CRTC_2), create(DP4, CRTC_2, false)],
                vec![
                    Held::Released(HDMI),
                    Held::Adopted(DP4, drive(CRTC_2, fhd()))
                ]
            )
        );
    }

    /// A modeset makes the head anew: its chain is let go of first, and the new one is on
    /// the same CRTC. The other head is not touched.
    #[test]
    fn a_head_whose_mode_changes_is_made_anew_on_its_crtc() {
        let mut rig = Rig::two_driven();

        rig.apply(&[enable(DP2, uhd_144())]).expect("configured");

        assert_eq!(
            rig.driven(),
            BTreeMap::from([
                (DP2, drive(CRTC_1, uhd_144())),
                (HDMI, drive(CRTC_2, fhd())),
            ])
        );
        assert_eq!(
            rig.take(),
            (
                vec![TtyEntry::CrtcOff(CRTC_1), create(DP2, CRTC_1, false)],
                vec![
                    Held::Released(DP2),
                    Held::Adopted(DP2, drive(CRTC_1, uhd_144()))
                ]
            )
        );
    }

    /// m2-plan 3.22 (L2): the third head is refused, also with implicit modifiers: the heads
    /// the steps turned off or changed are driven again as they were, the refused one is
    /// off, and the error names it.
    #[test]
    fn the_third_heads_refusal_brings_the_previous_heads_back() {
        let mut rig = Rig::two_driven();
        let before = rig.driven();
        rig.kms.refuse_chains(DP4.0, Explicit);
        rig.kms.refuse_chains(DP4.0, Implicit);
        let hd = mode(1280, 720, 60_000);

        let refused = rig.apply(&[enable(HDMI, hd), enable(DP2, uhd_144()), enable(DP4, fhd())]);

        assert!(
            matches!(&refused, Err(ConfigureError::Refused { head, .. }) if *head == DP4),
            "{refused:?}"
        );
        assert_eq!(rig.driven(), before, "the heads are as they were");
        assert_eq!(
            rig.take(),
            (
                vec![
                    TtyEntry::CrtcOff(CRTC_2),
                    TtyEntry::CrtcOff(CRTC_1),
                    create(HDMI, CRTC_2, false),
                    create(DP2, CRTC_1, false),
                    create(DP4, CRTC_3, false),
                    create(DP4, CRTC_3, true),
                    TtyEntry::CrtcOff(CRTC_1),
                    TtyEntry::CrtcOff(CRTC_2),
                    create(DP2, CRTC_1, false),
                    create(HDMI, CRTC_2, false),
                ],
                vec![
                    Held::Released(HDMI),
                    Held::Released(DP2),
                    Held::Adopted(HDMI, drive(CRTC_2, hd)),
                    Held::Adopted(DP2, drive(CRTC_1, uhd_144())),
                    Held::RollingBack,
                    Held::Released(DP2),
                    Held::Released(HDMI),
                    Held::Adopted(DP2, drive(CRTC_1, uhd())),
                    Held::Adopted(HDMI, drive(CRTC_2, fhd())),
                ]
            )
        );
    }

    /// m2-plan 3.22 (L2): a head whose explicit modifiers KMS refuses is asked for once more
    /// with implicit ones, and driven with them.
    #[test]
    fn a_refused_head_is_asked_for_once_more_with_implicit_modifiers() {
        let mut rig = Rig::this_machine();
        rig.kms.refuse_chains(DP4.0, Explicit);

        rig.apply(&[enable(DP4, fhd())]).expect("configured");

        let implicit = Drive {
            modifiers: Implicit,
            ..drive(CRTC_3, fhd())
        };
        assert_eq!(rig.driven(), BTreeMap::from([(DP4, implicit)]));
        assert_eq!(
            rig.take(),
            (
                vec![create(DP4, CRTC_3, false), create(DP4, CRTC_3, true)],
                vec![Held::Adopted(DP4, implicit)]
            )
        );
    }

    /// The implicit modifiers are asked for once: refused again, the head is refused.
    #[test]
    fn the_implicit_modifiers_are_asked_for_once_only() {
        let mut rig = Rig::this_machine();
        rig.kms.refuse_chains(DP4.0, Explicit);
        rig.kms.refuse_chains(DP4.0, Implicit);

        let refused = rig.apply(&[enable(DP4, fhd())]);

        assert!(
            matches!(&refused, Err(ConfigureError::Refused { head, .. }) if *head == DP4),
            "{refused:?}"
        );
        assert!(rig.driven().is_empty());
        assert_eq!(
            rig.take(),
            (
                vec![create(DP4, CRTC_3, false), create(DP4, CRTC_3, true)],
                vec![Held::RollingBack]
            )
        );
    }

    /// H1-5 (a) (judgment-log J-11490; W9): a head whose first frame fails for want of fds
    /// is not asked for again with implicit modifiers, which bring no fds back: the head the
    /// steps changed is driven again as it was, and the error says that the head could not
    /// be lit for want of fds (the app may try it again), not that KMS refused it.
    #[test]
    fn a_head_refused_for_want_of_fds_brings_the_heads_back_without_another_ask() {
        let mut rig = Rig::two_driven();
        let before = rig.driven();
        rig.holder.out_of_fds.insert(DP4);

        let refused = rig.apply(&[enable(DP2, uhd_144()), enable(DP4, fhd())]);

        assert!(
            matches!(&refused, Err(ConfigureError::NotYet { head, .. }) if *head == DP4),
            "{refused:?}"
        );
        assert_eq!(rig.driven(), before, "the heads are as they were");
        assert_eq!(
            rig.take(),
            (
                vec![
                    TtyEntry::CrtcOff(CRTC_1),
                    create(DP2, CRTC_1, false),
                    create(DP4, CRTC_3, false),
                    TtyEntry::CrtcOff(CRTC_3),
                    TtyEntry::CrtcOff(CRTC_1),
                    create(DP2, CRTC_1, false),
                ],
                vec![
                    Held::Released(DP2),
                    Held::Adopted(DP2, drive(CRTC_1, uhd_144())),
                    Held::Adopted(DP4, drive(CRTC_3, fhd())),
                    Held::RollingBack,
                    Held::Released(DP2),
                    Held::Adopted(DP2, drive(CRTC_1, uhd())),
                ]
            )
        );
    }

    /// A session going away refuses every chain: nothing is asked again.
    #[test]
    fn a_head_refused_for_a_lost_session_is_not_asked_for_again() {
        let mut rig = Rig::this_machine();
        rig.kms.pause();
        rig.take();

        let refused = rig.apply(&[enable(DP2, uhd())]);

        assert!(
            matches!(&refused, Err(ConfigureError::Refused { head, reason })
                if *head == DP2 && reason == "the DRM device is paused"),
            "{refused:?}"
        );
        assert_eq!(
            rig.take(),
            (vec![create(DP2, CRTC_1, false)], vec![Held::RollingBack])
        );
    }

    /// The heads that could not be driven again as they were are off, and named.
    #[test]
    fn heads_that_cannot_be_driven_again_are_named() {
        let mut rig = Rig::two_driven();
        rig.kms.refuse_chains(DP2.0, Explicit);
        rig.kms.refuse_chains(DP2.0, Implicit);

        let refused = rig.apply(&[enable(DP2, uhd_144())]);

        assert!(
            matches!(&refused, Err(ConfigureError::RollbackFailed { head, off, not_yet, .. })
                if *head == DP2 && *off == [DP2] && not_yet.is_empty()),
            "{refused:?}"
        );
        assert_eq!(
            rig.driven(),
            BTreeMap::from([(HDMI, drive(CRTC_2, fhd()))]),
            "HDMI-A-2 was not touched"
        );
    }

    /// W11 T1 (judgment-log J-12146 (1)): a head that could not be lit for want of fds, and
    /// could not be driven again as it was either, is off, and may be lit later; the heads
    /// change tells the failed rollback's cause as a head that could not be lit, not as a head
    /// KMS refused.
    #[test]
    fn a_rollback_that_fails_after_a_head_refused_for_want_of_fds_is_told_as_such() {
        let mut rig = Rig::two_driven();
        rig.holder.out_of_fds.insert(DP2);

        let refused = rig.apply(&[enable(DP2, uhd_144())]);

        let error = refused.expect_err("DP-2 is not lit");
        assert!(
            matches!(&error, ConfigureError::RollbackFailed { head, off, not_yet, .. }
                if *head == DP2 && *off == [DP2] && *not_yet == [DP2]),
            "{error:?}"
        );
        let outcome =
            HeadsChangeOutcome::from(ConfigureOutputsError::Modes(ControlError::Configure(error)));
        assert!(
            matches!(&outcome, HeadsChangeOutcome::RollbackFailed {
                cause: HeadsChangeFailure::NotYet { head, .. },
                off,
            } if *head == DP2 && *off == [DP2]),
            "{outcome:?}"
        );
    }

    /// W11 T1: such a failed rollback says that the head could not be lit (kokectl's answer,
    /// the start's WARN), and that the heads left off could not be turned on again.
    #[test]
    fn a_failed_rollback_after_a_head_refused_for_want_of_fds_says_it_could_not_be_lit() {
        let mut rig = Rig::two_driven();
        rig.holder.out_of_fds.insert(DP2);

        let refused = rig.apply(&[enable(DP2, uhd_144())]);

        assert_eq!(
            refused.expect_err("DP-2 is not lit").to_string(),
            "HeadId(521) could not be lit: kokeWM is out of fds: the first frame failed: Too many \
             open files (os error 24); [HeadId(521)] could not be turned on again"
        );
    }

    /// `test` and a refused `apply` check every step before anything is touched.
    #[test]
    fn heads_modes_and_crtcs_are_checked_without_touching_kms() {
        let mut dp4 = dp4_connector();
        dp4.possible_crtcs = vec![CRTC_1];
        let mut dp2 = dp2_connector();
        dp2.possible_crtcs = vec![CRTC_1];
        let mut hdmi = hdmi_a2_connector();
        hdmi.connected = false;
        let mut rig = Rig::new(vec![hdmi, dp2, dp4]);

        let cases = [
            (
                vec![enable(HeadId(9), fhd())],
                ConfigureError::UnknownHead(HeadId(9)),
            ),
            (vec![enable(HDMI, fhd())], ConfigureError::UnknownHead(HDMI)),
            (
                vec![enable(DP2, fhd())],
                ConfigureError::UnknownMode {
                    head: DP2,
                    mode: fhd(),
                },
            ),
            (
                vec![enable(DP2, uhd()), enable(DP4, fhd())],
                ConfigureError::NoCrtc(DP4),
            ),
        ];

        for (steps, error) in cases {
            assert_eq!(rig.configurator().test(&steps), Err(error.clone()));
            assert_eq!(rig.apply(&steps), Err(error));
        }
        assert_eq!(rig.take(), (vec![], vec![]));
    }

    /// A CRTC only one head can use is left to that head, and the heads that stay keep
    /// theirs.
    #[test]
    fn a_crtc_only_one_head_can_use_is_left_to_it() {
        let mut dp2 = dp2_connector();
        dp2.possible_crtcs = vec![CRTC_1, CRTC_3];
        let mut dp4 = dp4_connector();
        dp4.possible_crtcs = vec![CRTC_1, CRTC_2];
        dp4.current_crtc = None;
        let mut hdmi = hdmi_a2_connector();
        hdmi.possible_crtcs = vec![CRTC_1];
        hdmi.current_crtc = None;
        let mut rig = Rig::new(vec![hdmi, dp2, dp4]);
        rig.apply(&[enable(DP4, fhd())]).expect("DP-4 driven");
        assert_eq!(rig.driven(), BTreeMap::from([(DP4, drive(CRTC_1, fhd()))]));

        let refused = rig.configurator().test(&[enable(HDMI, fhd())]);
        rig.apply(&[enable(DP2, uhd()), enable(HDMI, fhd())])
            .expect_err("DP-4 keeps CRTC 1, which HDMI-A-2 alone can use");
        rig.apply(&[
            KmsStep::Disable(DP4),
            enable(DP2, uhd()),
            enable(HDMI, fhd()),
            enable(DP4, fhd()),
        ])
        .expect("configured");

        assert_eq!(refused, Err(ConfigureError::NoCrtc(HDMI)));
        assert_eq!(
            rig.driven(),
            BTreeMap::from([
                (DP2, drive(CRTC_3, uhd())),
                (DP4, drive(CRTC_2, fhd())),
                (HDMI, drive(CRTC_1, fhd())),
            ])
        );
    }

    /// ADR-044: a CRTC leased to a client is no head's, neither one that can use others nor
    /// one that cannot, until the lease is over.
    #[test]
    fn a_leased_crtc_is_left_to_its_lessee() {
        let mut dp4 = dp4_connector();
        dp4.possible_crtcs = vec![CRTC_1];
        dp4.current_crtc = None;
        let mut rig = Rig::new(vec![hdmi_a2_connector(), dp2_connector(), dp4]);
        let headset = LeaseHead {
            connector: 600,
            crtc: CRTC_1,
        };
        let lease = rig.kms.lease(&[headset]).expect("a lease");

        rig.apply(&[enable(DP2, uhd())]).expect("DP-2 is driven");
        let driven = rig.driven();
        assert_ne!(driven[&DP2].crtc, CRTC_1, "where its connector was");
        assert_eq!(
            rig.apply(&[enable(DP4, fhd())]),
            Err(ConfigureError::NoCrtc(DP4))
        );

        rig.kms.end_lease(lease.number).expect("the lease ends");
        rig.apply(&[enable(DP4, fhd())]).expect("DP-4 is driven");
        assert_eq!(rig.driven()[&DP4].crtc, CRTC_1);
    }

    /// m2-plan 15.2 (O1): KMS refuses the third head only at its first frame's modeset (the
    /// bandwidth the heads share), also with implicit modifiers: the heads go back as they
    /// were, as for a refused chain.
    #[test]
    fn a_refused_first_frame_brings_the_previous_heads_back() {
        let mut rig = Rig::two_driven();
        let before = rig.driven();
        rig.holder.refused_frames.insert((DP4, Explicit));
        rig.holder.refused_frames.insert((DP4, Implicit));

        let refused = rig.apply(&[enable(DP4, fhd())]);

        assert!(
            matches!(&refused, Err(ConfigureError::Refused { head, .. }) if *head == DP4),
            "{refused:?}"
        );
        assert_eq!(rig.driven(), before, "the heads are as they were");
        let implicit = Drive {
            modifiers: Implicit,
            ..drive(CRTC_3, fhd())
        };
        assert_eq!(
            rig.take(),
            (
                vec![
                    create(DP4, CRTC_3, false),
                    TtyEntry::CrtcOff(CRTC_3),
                    create(DP4, CRTC_3, true),
                    TtyEntry::CrtcOff(CRTC_3),
                ],
                vec![
                    Held::Adopted(DP4, drive(CRTC_3, fhd())),
                    Held::Adopted(DP4, implicit),
                    Held::RollingBack,
                ]
            )
        );
    }

    /// ADR-019 decision 3 (the result: a head KMS refuses for the bandwidth goes back to how
    /// it was driven): a mode the three heads cannot share is refused at the head's first
    /// frame, also with implicit modifiers, and the head is driven again in its mode before.
    #[test]
    fn a_head_refused_for_the_bandwidth_is_driven_again_as_it_was() {
        let mut alone = Rig::this_machine();
        alone.holder.pixel_rate_limit = Some(BANDWIDTH);
        alone
            .apply(&[enable(DP2, uhd_144())])
            .expect("DP-2 at 144 Hz alone fits");
        let mut rig = Rig::two_driven();
        rig.apply(&[enable(DP4, fhd())])
            .expect("three heads at 60 Hz");
        rig.take();
        let before = rig.driven();
        rig.holder.pixel_rate_limit = Some(BANDWIDTH);

        let refused = rig.apply(&[enable(DP2, uhd_144())]);

        assert!(
            matches!(&refused, Err(ConfigureError::Refused { head, .. }) if *head == DP2),
            "{refused:?}"
        );
        assert_eq!(
            rig.driven(),
            before,
            "DP-2 is at 4K 60 Hz on its CRTC again"
        );
        let implicit = Drive {
            modifiers: Implicit,
            ..drive(CRTC_1, uhd_144())
        };
        assert_eq!(
            rig.take(),
            (
                vec![
                    TtyEntry::CrtcOff(CRTC_1),
                    create(DP2, CRTC_1, false),
                    TtyEntry::CrtcOff(CRTC_1),
                    create(DP2, CRTC_1, true),
                    TtyEntry::CrtcOff(CRTC_1),
                    create(DP2, CRTC_1, false),
                ],
                vec![
                    Held::Released(DP2),
                    Held::Adopted(DP2, drive(CRTC_1, uhd_144())),
                    Held::Adopted(DP2, implicit),
                    Held::RollingBack,
                    Held::Adopted(DP2, drive(CRTC_1, uhd())),
                ]
            )
        );
    }

    /// A head turned on by the steps before the one KMS refused is turned off again, and a
    /// head after it is never made: whatever the steps' order, the heads are as they were.
    #[test]
    fn a_head_turned_on_before_the_refusal_is_turned_off_again() {
        for steps in [
            [enable(DP4, fhd()), enable(DP2, uhd_144())],
            [enable(DP2, uhd_144()), enable(DP4, fhd())],
        ] {
            let mut rig = Rig::two_driven();
            let before = rig.driven();
            rig.holder.pixel_rate_limit = Some(BANDWIDTH);

            let refused = rig.apply(&steps);

            assert!(
                matches!(&refused, Err(ConfigureError::Refused { head, .. }) if *head == DP2),
                "{steps:?}: {refused:?}"
            );
            assert_eq!(
                rig.driven(),
                before,
                "{steps:?}: HDMI-A-2 and DP-2 as they were"
            );
            let (journal, _) = rig.take();
            let dp4_made = journal.contains(&create(DP4, CRTC_3, false));
            assert_eq!(dp4_made, steps[0] == enable(DP4, fhd()), "{journal:?}");
        }
    }

    /// ADR-041: a head lit again in the mode it was driven in (it mirrors from now on) before
    /// the head KMS refused is lit once more in the rollback, which shows it as it was.
    #[test]
    fn a_head_lit_again_in_its_mode_is_lit_as_it_was_in_the_rollback() {
        let mut rig = Rig::two_driven();
        let before = rig.driven();
        rig.holder.pixel_rate_limit = Some(BANDWIDTH);

        let refused = rig.apply(&[enable(HDMI, fhd()), enable(DP2, uhd_144())]);

        assert!(
            matches!(&refused, Err(ConfigureError::Refused { head, .. }) if *head == DP2),
            "{refused:?}"
        );
        assert_eq!(rig.driven(), before);
        let (_, held) = rig.take();
        let rolled_back = held
            .iter()
            .position(|held| *held == Held::RollingBack)
            .expect("a rollback");
        assert!(
            held[rolled_back..].starts_with(&[
                Held::RollingBack,
                Held::Released(HDMI),
                Held::Adopted(DP2, drive(CRTC_1, uhd())),
                Held::Adopted(HDMI, drive(CRTC_2, fhd())),
            ]),
            "{held:?}"
        );
    }

    /// A first frame refused with explicit modifiers is asked for once more with implicit
    /// ones, as a refused chain is.
    #[test]
    fn a_first_frame_refused_with_explicit_modifiers_is_asked_again_with_implicit_ones() {
        let mut rig = Rig::this_machine();
        rig.holder.refused_frames.insert((DP2, Explicit));

        rig.apply(&[enable(DP2, uhd())]).expect("configured");

        let implicit = Drive {
            modifiers: Implicit,
            ..drive(CRTC_1, uhd())
        };
        assert_eq!(rig.driven(), BTreeMap::from([(DP2, implicit)]));
    }

    /// m2-plan 3.23 (O2a): a head's identity comes from its connector's EDID (the masked
    /// fixtures of this machine's monitors), and so does its HDR sink; a connector without
    /// an EDID is told apart by its name only.
    #[test]
    fn heads_are_identified_by_their_edids() {
        let dp2 = HeadFacts::read(dp2_connector(), Some(&edid("DP-2")));
        let dp4 = HeadFacts::read(dp4_connector(), Some(&edid("DP-4")));
        let hdmi = HeadFacts::read(hdmi_a2_connector(), None);

        let heads = TtyHeads::new(&[hdmi.clone(), dp2.clone(), dp4]);

        let identities: Vec<_> = heads.heads().iter().map(|h| h.identity.clone()).collect();
        assert_eq!(identities[1].model, "27M2V");
        assert_eq!(identities[1].connector, "DP-2");
        assert!(!identities[1].make.is_empty());
        assert!(identities[2].model != identities[1].model);
        assert_eq!(
            (identities[0].make.as_str(), identities[0].model.as_str()),
            ("", "")
        );
        assert_eq!(identities[0].connector, "HDMI-A-2");
        assert!(dp2.sink.is_some_and(|sink| sink.takes_pq()));
        assert_eq!(hdmi.sink, None);
    }

    /// m5b-plan W6: a head's primaries come from its EDID's base block (DP-2's wide gamut,
    /// as 10-bit codes over 1024); a head without an EDID, or whose EDID states
    /// chromaticities that make no color space (zeros here), has none and takes its color's.
    #[test]
    fn heads_take_the_primaries_their_edids_state() {
        use koke_color::Primaries;

        let xy = |x: u16, y: u16| [f64::from(x) / 1024.0, f64::from(y) / 1024.0];
        let dp2 = HeadFacts::read(dp2_connector(), Some(&edid("DP-2")));
        assert_eq!(
            dp2.primaries,
            Some(
                Primaries::new(xy(703, 311), xy(212, 756), xy(156, 45), xy(321, 337)).expect("xy")
            )
        );

        let mut zeros = edid("DP-2");
        zeros[25..35].fill(0);
        let unstated = HeadFacts::read(dp2_connector(), Some(&zeros));
        assert_eq!(unstated.primaries, None);
        assert_eq!(
            unstated.identity, dp2.identity,
            "the rest of the EDID still reads"
        );
        assert_eq!(HeadFacts::read(dp2_connector(), None).primaries, None);
        assert!(
            !dp2.shows_same_monitor(&unstated),
            "other primaries are another monitor's"
        );
    }

    /// A connector read again shows the same monitor while its EDID's identity and HDR sink
    /// and its physical size stay (what the head's output advertises): the modes and CRTCs
    /// the device lists may change under it (S5a, 2026-10-06: the desktop on another VT
    /// probed the connectors, and they listed more modes). Another EDID, none, or another
    /// size is another monitor.
    #[test]
    fn a_connector_read_again_shows_the_same_monitor_whatever_modes_it_lists() {
        let dp2 = HeadFacts::read(dp2_connector(), Some(&edid("DP-2")));
        let mut read_again = dp2.clone();
        read_again
            .connector
            .modes
            .push(mode_facts(720, 576, 50_000, false));
        read_again.connector.possible_crtcs.pop();
        read_again.connector.current_crtc = None;
        assert!(dp2.shows_same_monitor(&read_again));

        let swapped = HeadFacts::read(dp2_connector(), Some(&edid("DP-4")));
        assert!(!dp2.shows_same_monitor(&swapped), "another EDID");
        let without = HeadFacts::read(dp2_connector(), None);
        assert!(!dp2.shows_same_monitor(&without), "no EDID");
        let mut resized = dp2.clone();
        resized.connector.size_mm = (700, 390);
        assert!(!dp2.shows_same_monitor(&resized), "another size");
    }

    /// An EDID may state no physical size (0: undefined): S6a's AV amplifier (HDMI-A-2,
    /// 2026-10-07) came back from each power cycle of about 2 s with the same identity,
    /// HDR sink and modes, stating its size after one and none after the next. A size
    /// stated on one side only tells no other monitor; two stated sizes still do.
    #[test]
    fn a_connector_that_states_no_size_shows_the_same_monitor() {
        let amplifier = HeadFacts::read(hdmi_a2_connector(), Some(&edid("HDMI-A-2")));
        for unstated in [(0, 0), (0, 300), (530, 0)] {
            let mut standby = amplifier.clone();
            standby.connector.size_mm = unstated;

            assert!(amplifier.shows_same_monitor(&standby), "{unstated:?}");
            assert!(standby.shows_same_monitor(&amplifier), "{unstated:?}");
        }
        let mut resized = amplifier.clone();
        resized.connector.size_mm = (700, 390);
        assert!(!amplifier.shows_same_monitor(&resized), "another size");
    }

    /// DP-4's connector with `modes` instead of its own.
    fn dp4_listing(modes: Vec<ModeFacts>) -> ConnectorFacts {
        ConnectorFacts {
            modes,
            ..dp4_connector()
        }
    }

    /// A read that must not probe.
    fn no_probe(head: &HeadFacts) -> Result<HeadFacts, TtyError> {
        panic!("{} was probed", head.connector.name)
    }

    /// B3-07: the kernel lists a connector's modes anew only when the DRM master probes it;
    /// its hot-plug detection reads a new monitor's EDID and size but keeps the modes of the
    /// monitor before. A connected connector that shows another monitor than it last did, or
    /// one it never showed, is read again after a probe. The same monitor back, also without
    /// its size (S6a's AV amplifier), and a connector that is not connected are not.
    #[test]
    fn a_head_showing_another_monitor_is_probed_for_its_modes() {
        let before = HeadFacts::read(dp4_connector(), Some(&edid("DP-4")));
        let swapped = HeadFacts::read(dp4_connector(), Some(&edid("DP-2")));
        let mut flap = before.clone();
        flap.connector.size_mm = (0, 0);
        let mut unplugged = swapped.clone();
        unplugged.connector.connected = false;

        assert!(swapped.wants_probe_after(Some(&before)), "another monitor");
        assert!(
            swapped.wants_probe_after(None),
            "a monitor never shown there"
        );
        assert!(!before.wants_probe_after(Some(&before)), "the same monitor");
        assert!(!flap.wants_probe_after(Some(&before)), "the same, sizeless");
        assert!(!unplugged.wants_probe_after(Some(&before)), "not connected");
        assert!(!unplugged.wants_probe_after(None), "never connected");
    }

    /// B3-07: only the DRM master's probe lists a connector's modes anew (another client's
    /// only reads it), so a read while the session is paused is not probed, and not
    /// remembered either: else the first read after the activation would take the new
    /// monitor for the one it remembers, and its modes would stay the monitor's before.
    #[test]
    fn a_monitor_read_while_paused_is_probed_after_the_activation() {
        let before = HeadFacts::read(dp4_connector(), Some(&edid("DP-4")));
        let mut monitors = KnownMonitors::new(std::slice::from_ref(&before));
        let stale = HeadFacts::read(dp4_connector(), Some(&edid("DP-2")));
        let theirs = vec![mode_facts(2560, 1440, 60_000, true)];
        let probed = HeadFacts::read(dp4_listing(theirs), Some(&edid("DP-2")));

        let paused = monitors.refreshed(vec![stale.clone()], false, no_probe);
        let mut asked = Vec::new();
        let active = monitors.refreshed(vec![stale.clone()], true, |head| {
            asked.push(head.connector.id);
            Ok(probed.clone())
        });
        let again = monitors.refreshed(vec![probed.clone()], true, no_probe);

        assert_eq!(paused.unwrap(), [stale], "as read while paused");
        assert_eq!(asked, [DP4.0]);
        assert_eq!(
            active.unwrap(),
            std::slice::from_ref(&probed),
            "the probe's"
        );
        assert_eq!(again.unwrap(), [probed], "known from the probe");
    }

    /// B3-07: a connector keeps its monitor while it is unplugged, so the same monitor back
    /// is not probed and another one is; the heads that show what they did are read once.
    /// A connector not connected at the start shows no monitor yet: the first it shows is
    /// probed.
    #[test]
    fn only_the_heads_showing_another_monitor_are_probed() {
        let mut hdmi = HeadFacts::read(hdmi_a2_connector(), Some(&edid("HDMI-A-2")));
        hdmi.connector.connected = false;
        let dp2 = HeadFacts::read(dp2_connector(), Some(&edid("DP-2")));
        let dp4 = HeadFacts::read(dp4_connector(), Some(&edid("DP-4")));
        let mut monitors = KnownMonitors::new(&[hdmi.clone(), dp2.clone(), dp4.clone()]);
        let mut unplugged = dp4.clone();
        unplugged.connector.connected = false;
        let mut plugged = hdmi.clone();
        plugged.connector.connected = true;
        let swapped = HeadFacts::read(dp4_connector(), Some(&edid("HDMI-A-2")));
        let mut asked = Vec::new();
        let mut probe = |head: &HeadFacts| {
            asked.push(head.connector.id);
            Ok(head.clone())
        };

        let reads = [
            vec![hdmi.clone(), dp2.clone(), unplugged.clone()],
            vec![hdmi.clone(), dp2.clone(), dp4.clone()],
            vec![plugged.clone(), dp2.clone(), unplugged],
            vec![plugged.clone(), dp2.clone(), swapped.clone()],
            vec![plugged, dp2, swapped],
        ];
        for read in reads {
            let refreshed = monitors.refreshed(read.clone(), true, &mut probe);
            assert_eq!(refreshed.unwrap(), read);
        }

        assert_eq!(asked, [HDMI.0, DP4.0], "HDMI-A-2's first, DP-4's other");
    }

    #[test]
    fn turning_off_a_head_that_is_not_driven_does_nothing() {
        let mut rig = Rig::this_machine();

        rig.apply(&[KmsStep::Disable(DP4)]).expect("nothing to do");

        assert_eq!(rig.take(), (vec![], vec![]));
    }
}
