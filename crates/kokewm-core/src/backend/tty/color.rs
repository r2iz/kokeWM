// SPDX-License-Identifier: GPL-3.0-or-later
//! The color state of a KMS connector (its colorimetry, HDR metadata and max bpc, with the
//! CRTC's DEGAMMA_LUT and CTM left at identity), its CRTC's gamma ramp ([`ConnectorRamps`],
//! ADR-046) and the operations that write them. KMS knowledge stays here: the output layer
//! and koke-color know none of it.
//!
//! The KMS device writes the states through a [`writer::ColorWriter`], which makes the
//! request ([`request`]), owns the HDR_OUTPUT_METADATA blob ([`hdr_metadata`]) and the
//! ramp's ([`ramp`]), and reads back what it wrote.

use std::io;

pub(crate) mod hdr_metadata;
pub(crate) mod ramp;
pub(crate) mod request;
pub(crate) mod writer;

pub(crate) use hdr_metadata::HdrStaticMetadata;
pub(crate) use ramp::{RampCommit, RampError};
pub(crate) use request::ColorRequestError;

use crate::output::correction::GammaRamp;

/// The connector's Colorspace property (the colorimetry the sink is told about).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Colorspace {
    /// The driver's default: the sink's own colorimetry (SDR, BT.709).
    Default,
    /// BT.2020 RGB, for PQ output.
    Bt2020Rgb,
}

/// What kokeWM writes to the driven connector. The CRTC's DEGAMMA_LUT and CTM are written as
/// identity in the same commit, whatever the state, and its GAMMA_LUT as the output's gamma
/// ramp ([`ConnectorRamps`]), or as identity for a state with HDR metadata.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct ConnectorColorState {
    pub(crate) colorspace: Colorspace,
    /// HDR_OUTPUT_METADATA; `None` for no blob.
    pub(crate) hdr_metadata: Option<HdrStaticMetadata>,
    pub(crate) max_bpc: u8,
}

impl ConnectorColorState {
    /// The SDR default: default colorimetry, no HDR metadata, 8 bpc. A session starts with
    /// it, and the guard that lets the device go puts it back.
    pub(crate) const SDR: Self = Self {
        colorspace: Colorspace::Default,
        hdr_metadata: None,
        max_bpc: 8,
    };

    /// Opt-in 10-bit SDR: default colorimetry, no HDR metadata, 10 bpc.
    pub(crate) const SDR_10BPC: Self = Self {
        colorspace: Colorspace::Default,
        hdr_metadata: None,
        max_bpc: 10,
    };
}

/// Writes the driven connector's color state and keeps track of what it wrote.
pub(crate) trait ConnectorColor {
    /// Writes `state` unless KMS reports it already on a good link: an ALLOW_MODESET
    /// TEST_ONLY commit, a blocking ALLOW_MODESET commit (both also set link-status to Good,
    /// which trains a link gone bad), then a read-back of the link status and of what it
    /// wrote. A device the seat paused is [`ColorApplyError::Inactive`].
    fn apply(&mut self, state: &ConnectorColorState) -> Result<ReadBack, ColorApplyError>;

    /// The state written last ([`ConnectorColorState::SDR`] before any).
    fn written(&self) -> &ConnectorColorState;

    /// Whether a gamma ramp is on the CRTC ([`ConnectorRamps::ramp_crtc`]). False where no ramp
    /// is written.
    fn has_ramp(&self) -> bool {
        false
    }

    /// Whether a color switch's commit may be made now: false while an order of the
    /// device's operations keeps it for later, which then asks for it again (the app's
    /// `KmsOrder`). True where nothing orders the commits.
    fn may_commit(&mut self) -> bool {
        true
    }

    /// Writes [`ConnectorColorState::SDR`] unless it is written already with no gamma ramp on
    /// the CRTC, for the guard that lets the device go. Not the DRM master, or paused, is
    /// [`Restored::SessionLost`].
    fn restore_default(&mut self) -> Restored {
        if *self.written() == ConnectorColorState::SDR && !self.has_ramp() {
            return Restored::AlreadyDefault;
        }
        match self.apply(&ConnectorColorState::SDR) {
            Ok(read_back) => Restored::Written(read_back),
            Err(ColorApplyError::NotMaster | ColorApplyError::Inactive) => Restored::SessionLost,
            Err(e) => Restored::Failed(e),
        }
    }
}

/// The gamma ramps of a KMS device's connectors, each on its CRTC's GAMMA_LUT (ADR-046). A
/// wanted ramp goes with the connector's color writes ([`ConnectorColors`]) and in commits of
/// its own; the CRTC holds the identity while the connector shows HDR. A connector without a
/// writer takes no ramp and has none due.
pub(crate) trait ConnectorRamps {
    /// The steps of the ramps `connector`'s CRTC takes; `None` if it takes none.
    fn ramp_steps(&self, connector: u32) -> Option<u32>;

    /// `connector` is to show `ramp` from now on, or none. Commits nothing.
    fn want_ramp(&mut self, connector: u32, ramp: Option<GammaRamp>);

    /// Whether `connector`'s CRTC holds another ramp than it is to hold now, and KMS may take
    /// that one.
    fn ramp_due(&self, connector: u32) -> bool;

    /// `connector`'s CRTC, if it put a ramp there that KMS has not taken off since, due to go
    /// or not.
    fn ramp_crtc(&self, connector: u32) -> Option<u32>;

    /// Puts on `connector`'s CRTC the ramp it is to hold now, in a commit of its own. A ramp
    /// KMS refuses is given up until another one is wanted
    /// ([`take_ramp_refusal`](Self::take_ramp_refusal)).
    fn write_ramp(&mut self, connector: u32, commit: RampCommit) -> Result<(), RampError>;

    /// `connector` shows no output any more, and its CRTC is off: its ramp is no longer
    /// wanted, and goes from the CRTC at once.
    fn drop_ramp(&mut self, connector: u32) {
        self.want_ramp(connector, None);
        if self.ramp_crtc(connector).is_some()
            && let Err(e) = self.write_ramp(connector, RampCommit::AtOnce)
        {
            tracing::warn!(%e, connector, "the gamma ramp of a head let go stays on its CRTC");
        }
    }

    /// Whether KMS refused `connector`'s wanted ramp since this was asked last, in a commit of
    /// its own or with a color.
    fn take_ramp_refusal(&mut self, connector: u32) -> bool;

    /// Takes the ramp off `connector`'s CRTC at once, and keeps it off, whatever is wanted or
    /// written, until [`let_ramps_back`](Self::let_ramps_back) or the device is paused:
    /// kokeWM is about to give the device away.
    fn withdraw_ramp(&mut self, connector: u32) -> Result<(), RampError>;

    /// Lets the [withdrawn](Self::withdraw_ramp) ramps back: they are due again.
    fn let_ramps_back(&mut self);
}

/// The color states of a KMS device's connectors (M2 B4), each written through its own
/// writer, which the device makes when it makes the connector's surface (on its CRTC).
pub(crate) trait ConnectorColors: ConnectorRamps {
    /// Writes `state` to `connector` as [`ConnectorColor::apply`] does. A connector without
    /// a writer is refused (`NotFound`).
    fn apply_to(
        &mut self,
        connector: u32,
        state: &ConnectorColorState,
    ) -> Result<ReadBack, ColorApplyError>;

    /// The state written last to `connector` ([`ConnectorColorState::SDR`] before any, and
    /// for a connector without a writer).
    fn written_on(&self, connector: u32) -> &ConnectorColorState;

    /// The connectors with a writer, in id order.
    fn colored(&self) -> Vec<u32>;

    /// The color of `connector` alone, as a [`ConnectorColor`].
    fn on(&mut self, connector: u32) -> OnConnector<'_, Self>
    where
        Self: Sized,
    {
        OnConnector {
            colors: self,
            connector,
        }
    }
}

/// One connector's color of a device's [`ConnectorColors`].
#[derive(Debug)]
pub(crate) struct OnConnector<'a, K> {
    colors: &'a mut K,
    connector: u32,
}

impl<K: ConnectorColors> ConnectorColor for OnConnector<'_, K> {
    fn apply(&mut self, state: &ConnectorColorState) -> Result<ReadBack, ColorApplyError> {
        self.colors.apply_to(self.connector, state)
    }

    fn written(&self) -> &ConnectorColorState {
        self.colors.written_on(self.connector)
    }

    fn has_ramp(&self) -> bool {
        self.colors.ramp_crtc(self.connector).is_some()
    }
}

/// What KMS reports after a color commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ReadBack {
    /// The connector's color state as read back.
    pub(crate) state: ConnectorColorState,
    /// The CRTC's VRR_ENABLED, which Smithay writes (read for the log only).
    pub(crate) vrr_enabled: Option<bool>,
    /// Whether the connector's link-status reads Good (`None`: the connector has no
    /// link-status, or KMS reports no value for it). A Bad link fails the write instead
    /// ([`ColorApplyError::LinkBad`]).
    pub(crate) link_good: Option<bool>,
}

/// Writing a connector color state failed.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ColorApplyError {
    /// KMS refused the metadata blob, the test or the commit.
    #[error("KMS refused the color state: {0}")]
    Refused(#[source] io::Error),
    /// KMS refused it because this process is no longer the DRM master (EACCES, EPERM).
    #[error("KMS refused the color state: this process is not the DRM master")]
    NotMaster,
    /// The device is paused.
    #[error("the DRM device is paused")]
    Inactive,
    /// The connector lacks a property the state needs.
    #[error("the connector cannot take the color state: {0}")]
    Unsupported(#[from] ColorRequestError),
    /// The commit succeeded but KMS reports another value for a property it wrote (`None`:
    /// KMS no longer reports the property).
    #[error(
        "KMS reports {read:?} for property {property} of object {object} after the color commit wrote {wrote}"
    )]
    ReadBackMismatch {
        object: u32,
        property: u32,
        wrote: u64,
        read: Option<u64>,
    },
    /// The commit succeeded but the link failed to train (link-status BAD).
    #[error("the link is bad after the color commit")]
    LinkBad,
}

/// What [`ConnectorColor::restore_default`] did.
#[derive(Debug)]
pub(crate) enum Restored {
    /// The SDR default was written.
    Written(ReadBack),
    /// The SDR default was the written state already; nothing was committed.
    AlreadyDefault,
    /// The session is gone (not the DRM master, or the device is paused): nothing could be
    /// written.
    SessionLost,
    /// KMS refused the SDR default.
    Failed(ColorApplyError),
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::*;

    /// The SDR default of the plan (M1b 3): what the color reset aims at, and what the guard
    /// (M1b T2) puts back.
    #[test]
    fn the_sdr_default_is_default_colorimetry_without_metadata_at_8_bpc() {
        assert_eq!(
            ConnectorColorState::SDR,
            ConnectorColorState {
                colorspace: Colorspace::Default,
                hdr_metadata: None,
                max_bpc: 8,
            }
        );
    }

    const HDR: ConnectorColorState = ConnectorColorState {
        colorspace: Colorspace::Bt2020Rgb,
        hdr_metadata: None,
        max_bpc: 10,
    };

    /// A connector that has `written` and answers the next apply with `answer`.
    struct Connector {
        written: ConnectorColorState,
        has_ramp: bool,
        answer: Option<Result<ReadBack, ColorApplyError>>,
        applied: Vec<ConnectorColorState>,
    }

    impl Connector {
        fn new(written: ConnectorColorState, answer: Result<ReadBack, ColorApplyError>) -> Self {
            Self {
                written,
                has_ramp: false,
                answer: Some(answer),
                applied: Vec::new(),
            }
        }
    }

    impl ConnectorColor for Connector {
        fn apply(&mut self, state: &ConnectorColorState) -> Result<ReadBack, ColorApplyError> {
            self.applied.push(*state);
            let answer = self.answer.take().expect("one apply only");
            if answer.is_ok() {
                self.written = *state;
            }
            answer
        }

        fn written(&self) -> &ConnectorColorState {
            &self.written
        }

        fn has_ramp(&self) -> bool {
            self.has_ramp
        }
    }

    fn read_back(state: ConnectorColorState) -> ReadBack {
        ReadBack {
            state,
            vrr_enabled: Some(false),
            link_good: Some(true),
        }
    }

    #[test]
    fn restoring_writes_the_sdr_default_over_another_state() {
        let mut connector = Connector::new(HDR, Ok(read_back(ConnectorColorState::SDR)));

        let restored = connector.restore_default();

        assert!(
            matches!(&restored, Restored::Written(rb) if *rb == read_back(ConnectorColorState::SDR)),
            "{restored:?}"
        );
        assert_eq!(connector.applied, [ConnectorColorState::SDR]);
    }

    #[test]
    fn restoring_the_sdr_default_over_itself_applies_nothing() {
        let mut connector = Connector::new(ConnectorColorState::SDR, Ok(read_back(HDR)));

        let restored = connector.restore_default();

        assert!(matches!(restored, Restored::AlreadyDefault), "{restored:?}");
        assert!(connector.applied.is_empty());
    }

    /// ADR-046 decision 7: a gamma ramp left on the CRTC is no default either.
    #[test]
    fn restoring_the_sdr_default_over_a_gamma_ramp_writes_it() {
        let sdr = ConnectorColorState::SDR;
        let mut connector = Connector::new(sdr, Ok(read_back(sdr)));
        connector.has_ramp = true;

        let restored = connector.restore_default();

        assert!(matches!(restored, Restored::Written(_)), "{restored:?}");
        assert_eq!(connector.applied, [sdr]);
    }

    /// logind took the DRM master, or the seat paused the device: nothing could be written,
    /// and that is no failure of the restore.
    #[test]
    fn a_restore_without_the_session_is_session_lost() {
        for lost in [ColorApplyError::NotMaster, ColorApplyError::Inactive] {
            let mut connector = Connector::new(HDR, Err(lost));

            let restored = connector.restore_default();

            assert!(matches!(restored, Restored::SessionLost), "{restored:?}");
            assert_eq!(*connector.written(), HDR);
        }
    }

    #[test]
    fn a_restore_kms_refuses_has_failed() {
        let refusals = [
            ColorApplyError::Refused(io::Error::from_raw_os_error(22)),
            ColorApplyError::LinkBad,
            ColorApplyError::ReadBackMismatch {
                object: 521,
                property: 528,
                wrote: 0,
                read: Some(9),
            },
        ];
        for refusal in refusals {
            let mut connector = Connector::new(HDR, Err(refusal));

            let restored = connector.restore_default();

            assert!(matches!(restored, Restored::Failed(_)), "{restored:?}");
        }
    }
}
