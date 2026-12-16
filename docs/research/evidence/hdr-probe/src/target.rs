// SPDX-License-Identifier: GPL-3.0-or-later
//! Which connector, CRTC, primary plane and mode the probe drives (plan 4, step 2).
//!
//! - Connector: the named one, which must exist and be connected; without a name, the first
//!   connected one in resource order (the same rule as kokewm).
//! - CRTC: the connector's current CRTC, else a possible CRTC that no connector is on. The
//!   probe never moves a connector to a CRTC another output uses.
//! - Plane: the CRTC's primary plane (the one on it now if several can be).
//! - Mode: the first preferred mode, else the largest, then the highest refresh.

use crate::facts::{Connector, KmsFacts, ModeFacts, PlaneKind};

/// What the probe drives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Target {
    pub(crate) connector: u32,
    pub(crate) connector_name: String,
    pub(crate) crtc: u32,
    /// Whether the connector was on `crtc` when the probe started.
    pub(crate) crtc_was_current: bool,
    pub(crate) plane: u32,
    pub(crate) mode: ModeFacts,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum TargetError {
    #[error("no connector is named {name} (known: {known:?})")]
    NoSuchConnector { name: String, known: Vec<String> },
    #[error("{name} is not connected (connected: {connected:?})")]
    NotConnected {
        name: String,
        connected: Vec<String>,
    },
    #[error("no connector is connected")]
    NothingConnected,
    #[error("{name} has no mode")]
    NoMode { name: String },
    #[error("{name} is on no CRTC, and every CRTC it can use drives another connector")]
    NoCrtc { name: String },
    #[error("CRTC {crtc} has no primary plane")]
    NoPrimaryPlane { crtc: u32 },
}

/// The connector named `wanted`, or the first connected one.
pub(crate) fn choose_connector<'f>(
    facts: &'f KmsFacts,
    wanted: Option<&str>,
) -> Result<&'f Connector, TargetError> {
    let connected = || {
        facts
            .connectors
            .iter()
            .filter(|c| c.connected)
            .map(|c| c.name.clone())
            .collect()
    };
    match wanted {
        Some(name) => match facts.connectors.iter().find(|c| c.name == name) {
            Some(c) if c.connected => Ok(c),
            Some(_) => Err(TargetError::NotConnected {
                name: name.to_owned(),
                connected: connected(),
            }),
            None => Err(TargetError::NoSuchConnector {
                name: name.to_owned(),
                known: facts.connectors.iter().map(|c| c.name.clone()).collect(),
            }),
        },
        None => facts
            .connectors
            .iter()
            .find(|c| c.connected)
            .ok_or(TargetError::NothingConnected),
    }
}

/// The connector --restore-sdr resets: the named one even when it reads disconnected (a
/// sink that lost the link after an HDR switch still keeps the connector's properties),
/// or the first connected one.
pub(crate) fn restore_connector<'f>(
    facts: &'f KmsFacts,
    wanted: Option<&str>,
) -> Result<&'f Connector, TargetError> {
    match wanted {
        Some(name) => facts
            .connectors
            .iter()
            .find(|c| c.name == name)
            .ok_or_else(|| TargetError::NoSuchConnector {
                name: name.to_owned(),
                known: facts.connectors.iter().map(|c| c.name.clone()).collect(),
            }),
        None => choose_connector(facts, None),
    }
}

/// The connector, CRTC, primary plane and mode the probe drives.
pub(crate) fn choose_target(facts: &KmsFacts, wanted: Option<&str>) -> Result<Target, TargetError> {
    let connector = choose_connector(facts, wanted)?;
    let mode = choose_mode(&connector.modes).ok_or_else(|| TargetError::NoMode {
        name: connector.name.clone(),
    })?;
    let possible = |crtc: u32| {
        facts
            .crtc_bit(crtc)
            .is_some_and(|bit| connector.possible_crtcs & bit != 0)
    };
    let current = connector.crtc.filter(|&crtc| possible(crtc));
    let taken = |crtc: u32| {
        facts
            .connectors
            .iter()
            .any(|c| c.id != connector.id && c.crtc == Some(crtc))
    };
    let crtc = current
        .or_else(|| {
            facts
                .crtcs
                .iter()
                .map(|c| c.id)
                .find(|&crtc| possible(crtc) && !taken(crtc))
        })
        .ok_or_else(|| TargetError::NoCrtc {
            name: connector.name.clone(),
        })?;
    let bit = facts.crtc_bit(crtc).unwrap_or(0);
    let primaries = || {
        facts
            .planes
            .iter()
            .filter(|p| p.kind == PlaneKind::Primary && p.possible_crtcs & bit != 0)
    };
    let plane = primaries()
        .find(|p| p.crtc == Some(crtc))
        .or_else(|| primaries().next())
        .ok_or(TargetError::NoPrimaryPlane { crtc })?;
    Ok(Target {
        connector: connector.id,
        connector_name: connector.name.clone(),
        crtc,
        crtc_was_current: current.is_some(),
        plane: plane.id,
        mode: mode.clone(),
    })
}

fn choose_mode(modes: &[ModeFacts]) -> Option<&ModeFacts> {
    modes
        .iter()
        .find(|m| m.preferred())
        .or_else(|| modes.iter().max_by_key(|m| (m.area(), m.refresh_mhz())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::recorded_card1;

    fn connector_mut<'f>(facts: &'f mut KmsFacts, name: &str) -> &'f mut Connector {
        facts
            .connectors
            .iter_mut()
            .find(|c| c.name == name)
            .expect(name)
    }

    #[test]
    fn dp2_is_driven_on_its_current_crtc_with_its_primary_plane_and_preferred_mode() {
        let target = choose_target(&recorded_card1(), Some("DP-2")).unwrap();
        assert_eq!(
            (
                target.connector,
                target.connector_name.as_str(),
                target.crtc,
                target.crtc_was_current,
                target.plane
            ),
            (521, "DP-2", 151, true, 35)
        );
        assert_eq!(target.mode.to_string(), "3840x2160@60.000");
        assert!(target.mode.preferred());
    }

    #[test]
    fn without_a_name_the_first_connected_connector_in_resource_order_is_chosen() {
        let facts = recorded_card1();
        assert_eq!(choose_connector(&facts, None).unwrap().name, "DP-2");
        assert_eq!(choose_target(&facts, None).unwrap().connector, 521);
    }

    #[test]
    fn a_connector_on_no_crtc_takes_the_first_possible_crtc_no_connector_is_on() {
        let mut facts = recorded_card1();
        connector_mut(&mut facts, "DP-2").crtc = None;
        let target = choose_target(&facts, Some("DP-2")).unwrap();
        assert_eq!(
            (target.crtc, target.crtc_was_current, target.plane),
            (151, false, 35)
        );

        connector_mut(&mut facts, "DP-2").possible_crtcs = 0b1110;
        let target = choose_target(&facts, Some("DP-2")).unwrap();
        assert_eq!((target.crtc, target.plane), (505, 389));
    }

    #[test]
    fn a_connector_whose_crtcs_all_drive_other_connectors_is_an_error() {
        let mut facts = recorded_card1();
        let dp2 = connector_mut(&mut facts, "DP-2");
        dp2.crtc = None;
        dp2.possible_crtcs = 0b0110;
        assert_eq!(
            choose_target(&facts, Some("DP-2")),
            Err(TargetError::NoCrtc {
                name: "DP-2".into()
            })
        );
    }

    #[test]
    fn unknown_and_disconnected_connectors_are_errors_that_list_the_choices() {
        let facts = recorded_card1();
        match choose_target(&facts, Some("DP-9")) {
            Err(TargetError::NoSuchConnector { name, known }) => {
                assert_eq!(name, "DP-9");
                assert_eq!(known.len(), 7);
                assert!(known.contains(&"HDMI-A-3".to_owned()));
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(
            choose_connector(&facts, Some("DP-1")),
            Err(TargetError::NotConnected {
                name: "DP-1".into(),
                connected: vec!["DP-2".into(), "HDMI-A-2".into(), "DP-4".into()],
            })
        );
    }

    #[test]
    fn restore_sdr_takes_a_named_connector_even_when_it_reads_disconnected() {
        let mut facts = recorded_card1();
        connector_mut(&mut facts, "DP-2").connected = false;
        assert_eq!(restore_connector(&facts, Some("DP-2")).unwrap().id, 521);
        assert!(matches!(
            restore_connector(&facts, Some("DP-9")),
            Err(TargetError::NoSuchConnector { name, .. }) if name == "DP-9"
        ));
        assert_eq!(restore_connector(&facts, None).unwrap().name, "HDMI-A-2");
    }

    #[test]
    fn nothing_connected_is_an_error() {
        let mut facts = recorded_card1();
        facts
            .connectors
            .iter_mut()
            .for_each(|c| c.connected = false);
        assert_eq!(
            choose_connector(&facts, None),
            Err(TargetError::NothingConnected)
        );
    }

    #[test]
    fn without_a_preferred_mode_the_largest_then_the_fastest_is_chosen() {
        let mut facts = recorded_card1();
        connector_mut(&mut facts, "DP-2")
            .modes
            .iter_mut()
            .for_each(|m| m.kind &= !(1 << 3));
        let target = choose_target(&facts, Some("DP-2")).unwrap();
        assert_eq!((target.mode.hdisplay, target.mode.vrefresh), (3840, 160));
    }

    #[test]
    fn a_connector_without_modes_is_an_error() {
        let mut facts = recorded_card1();
        connector_mut(&mut facts, "DP-2").modes.clear();
        assert_eq!(
            choose_target(&facts, Some("DP-2")),
            Err(TargetError::NoMode {
                name: "DP-2".into()
            })
        );
    }

    #[test]
    fn a_crtc_without_a_primary_plane_is_an_error() {
        let mut facts = recorded_card1();
        facts.planes.retain(|p| p.id != 35);
        assert_eq!(
            choose_target(&facts, Some("DP-2")),
            Err(TargetError::NoPrimaryPlane { crtc: 151 })
        );
    }
}
