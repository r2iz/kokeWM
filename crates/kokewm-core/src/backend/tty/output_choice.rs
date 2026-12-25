// SPDX-License-Identifier: GPL-3.0-or-later
//! Which connector, mode and CRTC to drive, from the facts of the connectors. Pure: no drm
//! types (handles are `u32`, a mode is an index into its connector's modes).
//!
//! The connector is the named one, which must exist and be connected, or else the first
//! connected one in resource order that is no headset's (`non_desktop`). The mode is the first preferred one, or else the
//! largest, then the highest refresh. The CRTC is the connector's current one if it can
//! drive the connector (it is in `possible_crtcs`), or else the first possible one that no
//! other connector is on, or else the first possible one: the connector keeps the CRTC it
//! was on when kokewm started, so that the desktop that gets the VT back can modeset it
//! again.

/// A mode of a connector.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct ModeFacts {
    pub(crate) width: u16,
    pub(crate) height: u16,
    /// For choosing and logging only: the pacing takes the refresh from the output's mode.
    pub(crate) refresh_mhz: u32,
    pub(crate) preferred: bool,
}

/// A connector as KMS reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ConnectorFacts {
    pub(crate) id: u32,
    /// The kernel's name, such as "DP-2".
    pub(crate) name: String,
    pub(crate) connected: bool,
    pub(crate) modes: Vec<ModeFacts>,
    /// The CRTCs that can drive it, in resource order.
    pub(crate) possible_crtcs: Vec<u32>,
    /// The CRTC it is on, read before `DrmDevice::new` turns every output off.
    pub(crate) current_crtc: Option<u32>,
    /// The physical size in millimetres, as KMS reports it ((0, 0) if unknown).
    pub(crate) size_mm: (u32, u32),
    /// What it shows is no part of a desktop, as the kernel tells of a headset (the
    /// connector's `non-desktop` property).
    pub(crate) non_desktop: bool,
}

/// The output to drive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OutputChoice {
    /// The connector's id.
    pub(crate) connector: u32,
    /// The connector's name.
    pub(crate) name: String,
    /// The index of the mode in the connector's modes.
    pub(crate) mode: usize,
    pub(crate) crtc: u32,
    /// Whether `crtc` is the one the connector was on.
    pub(crate) crtc_was_current: bool,
    /// The other connected connectors, which stay off while kokewm runs.
    pub(crate) left_off: Vec<String>,
}

/// No output can be driven as asked.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum OutputChoiceError {
    /// No connector has the requested name.
    #[error("there is no connector {name} (the connectors are: {})", known.join(", "))]
    NoSuchConnector { name: String, known: Vec<String> },
    /// The requested connector is not connected.
    #[error("connector {name} is not connected (connected: {})", connected.join(", "))]
    NotConnected {
        name: String,
        connected: Vec<String>,
    },
    /// No connector is connected.
    #[error("no connector is connected")]
    NothingConnected,
    /// The connector reports no mode.
    #[error("connector {name} has no mode")]
    NoMode { name: String },
    /// No CRTC can drive the connector.
    #[error("no CRTC can drive connector {name}")]
    NoCrtc { name: String },
}

/// The kernel's name of a connector: `interface` (drm-rs `Interface::as_str`) and the
/// connector's type id, as in "DP" and 2 → "DP-2".
pub(crate) fn connector_name(interface: &str, interface_id: u32) -> String {
    format!("{interface}-{interface_id}")
}

/// The output to drive among `connectors` (in resource order): the one named `wanted`, or
/// else the first connected one (see the module documentation for the mode and CRTC).
pub(crate) fn choose_output(
    connectors: &[ConnectorFacts],
    wanted: Option<&str>,
) -> Result<OutputChoice, OutputChoiceError> {
    let connected = || connectors.iter().filter(|c| c.connected);
    let chosen = match wanted {
        Some(name) => {
            let Some(c) = connectors.iter().find(|c| c.name == name) else {
                return Err(OutputChoiceError::NoSuchConnector {
                    name: name.to_owned(),
                    known: connectors.iter().map(|c| c.name.clone()).collect(),
                });
            };
            if !c.connected {
                return Err(OutputChoiceError::NotConnected {
                    name: name.to_owned(),
                    connected: connected().map(|c| c.name.clone()).collect(),
                });
            }
            c
        }
        None => connected()
            .find(|c| !c.non_desktop)
            .ok_or(OutputChoiceError::NothingConnected)?,
    };
    let mode = mode_to_drive(chosen).ok_or_else(|| OutputChoiceError::NoMode {
        name: chosen.name.clone(),
    })?;
    let (crtc, crtc_was_current) =
        crtc_to_drive(chosen, connectors).ok_or_else(|| OutputChoiceError::NoCrtc {
            name: chosen.name.clone(),
        })?;
    Ok(OutputChoice {
        connector: chosen.id,
        name: chosen.name.clone(),
        mode,
        crtc,
        crtc_was_current,
        left_off: connected()
            .filter(|c| c.id != chosen.id)
            .map(|c| c.name.clone())
            .collect(),
    })
}

/// The index of the first preferred mode, or else of the largest one, then the one with
/// the highest refresh; the first of equals.
fn mode_to_drive(connector: &ConnectorFacts) -> Option<usize> {
    let modes = &connector.modes;
    modes.iter().position(|m| m.preferred).or_else(|| {
        let rank = |m: &ModeFacts| (u32::from(m.width) * u32::from(m.height), m.refresh_mhz);
        // `max_by_key` keeps the last of equals; reversing keeps the first.
        (0..modes.len()).rev().max_by_key(|&i| rank(&modes[i]))
    })
}

/// The CRTC to drive `connector` with, and whether it is the one the connector is on.
fn crtc_to_drive(connector: &ConnectorFacts, connectors: &[ConnectorFacts]) -> Option<(u32, bool)> {
    let possible = &connector.possible_crtcs;
    if let Some(current) = connector.current_crtc.filter(|c| possible.contains(c)) {
        return Some((current, true));
    }
    let used_by_another = |crtc: u32| {
        connectors
            .iter()
            .any(|c| c.id != connector.id && c.current_crtc == Some(crtc))
    };
    possible
        .iter()
        .copied()
        .find(|&crtc| !used_by_another(crtc))
        .or_else(|| possible.first().copied())
        .map(|crtc| (crtc, false))
}

#[cfg(test)]
mod tests {
    use smithay::reexports::drm::control::connector::Interface;

    use super::*;

    fn mode(width: u16, height: u16, refresh_mhz: u32, preferred: bool) -> ModeFacts {
        ModeFacts {
            width,
            height,
            refresh_mhz,
            preferred,
        }
    }

    /// The DP-2 modes of this machine (drm_info, 2026-09-30), most of them.
    fn dp2_modes() -> Vec<ModeFacts> {
        vec![
            mode(3840, 2160, 60_000, true),
            mode(3840, 2160, 160_000, false),
            mode(3840, 2160, 143_998, false),
            mode(3840, 2160, 120_000, false),
            mode(3840, 2160, 60_000, false),
            mode(3840, 2160, 30_000, false),
            mode(2560, 1440, 120_000, false),
            mode(1920, 1080, 60_000, false),
        ]
    }

    fn connector(
        id: u32,
        name: &str,
        connected: bool,
        current_crtc: Option<u32>,
    ) -> ConnectorFacts {
        ConnectorFacts {
            id,
            name: name.to_owned(),
            connected,
            modes: if connected {
                vec![mode(1920, 1080, 60_000, true)]
            } else {
                Vec::new()
            },
            possible_crtcs: vec![151, 269, 387, 505],
            current_crtc,
            size_mm: (0, 0),
            non_desktop: false,
        }
    }

    /// This machine's card1 under Wayfire (drm_info, 2026-09-30), in resource order: every
    /// encoder can use all four CRTCs; DP-2 is on 151, HDMI-A-2 on 269, DP-4 on 387.
    fn this_machine() -> Vec<ConnectorFacts> {
        vec![
            connector(508, "DP-1", false, None),
            ConnectorFacts {
                modes: dp2_modes(),
                ..connector(521, "DP-2", true, Some(151))
            },
            connector(530, "HDMI-A-1", false, None),
            connector(536, "DP-3", false, None),
            connector(544, "HDMI-A-2", true, Some(269)),
            connector(548, "DP-4", true, Some(387)),
            connector(556, "HDMI-A-3", false, None),
        ]
    }

    #[test]
    fn default_is_the_first_connected_in_resource_order() {
        let choice = choose_output(&this_machine(), None).unwrap();

        assert_eq!(
            choice,
            OutputChoice {
                connector: 521,
                name: "DP-2".to_owned(),
                mode: 0,
                crtc: 151,
                crtc_was_current: true,
                left_off: vec!["HDMI-A-2".to_owned(), "DP-4".to_owned()],
            }
        );
        assert_eq!(dp2_modes()[choice.mode], mode(3840, 2160, 60_000, true));
    }

    #[test]
    fn named_connector_is_chosen_when_connected() {
        let choice = choose_output(&this_machine(), Some("DP-4")).unwrap();

        assert_eq!(
            choice,
            OutputChoice {
                connector: 548,
                name: "DP-4".to_owned(),
                mode: 0,
                crtc: 387,
                crtc_was_current: true,
                left_off: vec!["DP-2".to_owned(), "HDMI-A-2".to_owned()],
            }
        );
    }

    #[test]
    fn a_named_connector_that_is_not_connected_lists_the_connected_ones() {
        let error = choose_output(&this_machine(), Some("DP-3")).unwrap_err();

        assert_eq!(
            error,
            OutputChoiceError::NotConnected {
                name: "DP-3".to_owned(),
                connected: vec!["DP-2".to_owned(), "HDMI-A-2".to_owned(), "DP-4".to_owned()],
            }
        );
        assert_eq!(
            error.to_string(),
            "connector DP-3 is not connected (connected: DP-2, HDMI-A-2, DP-4)"
        );
    }

    #[test]
    fn unknown_connector_lists_the_known_ones() {
        let error = choose_output(&this_machine(), Some("eDP-1")).unwrap_err();

        let known = [
            "DP-1", "DP-2", "HDMI-A-1", "DP-3", "HDMI-A-2", "DP-4", "HDMI-A-3",
        ];
        assert_eq!(
            error,
            OutputChoiceError::NoSuchConnector {
                name: "eDP-1".to_owned(),
                known: known.map(str::to_owned).to_vec(),
            }
        );
        assert_eq!(
            error.to_string(),
            "there is no connector eDP-1 (the connectors are: DP-1, DP-2, HDMI-A-1, DP-3, \
             HDMI-A-2, DP-4, HDMI-A-3)"
        );
    }

    #[test]
    fn nothing_connected_is_an_error() {
        let connectors = [
            connector(508, "DP-1", false, None),
            connector(530, "HDMI-A-1", false, None),
        ];

        assert_eq!(
            choose_output(&connectors, None),
            Err(OutputChoiceError::NothingConnected)
        );
        assert_eq!(
            choose_output(&[], None),
            Err(OutputChoiceError::NothingConnected)
        );
    }

    /// A headset in a connector before the monitors' is chosen by its name alone.
    #[test]
    fn a_headset_is_not_the_default() {
        let headset = ConnectorFacts {
            non_desktop: true,
            ..connector(508, "DP-1", true, None)
        };
        let mut connectors = this_machine();
        connectors[0] = headset.clone();

        assert_eq!(choose_output(&connectors, None).unwrap().name, "DP-2");
        assert_eq!(
            choose_output(&connectors, Some("DP-1")).unwrap().name,
            "DP-1"
        );
        assert_eq!(
            choose_output(&[headset], None),
            Err(OutputChoiceError::NothingConnected)
        );
    }

    #[test]
    fn preferred_mode_then_largest_area_then_highest_refresh() {
        let cases = [
            ("this machine's DP-2: the preferred 4K@60", dp2_modes(), 0),
            (
                "a preferred mode beats a larger and faster one",
                vec![
                    mode(3840, 2160, 144_000, false),
                    mode(1920, 1080, 60_000, true),
                ],
                1,
            ),
            (
                "the first of several preferred modes",
                vec![
                    mode(1280, 720, 60_000, false),
                    mode(1920, 1080, 60_000, true),
                    mode(3840, 2160, 60_000, true),
                ],
                1,
            ),
            (
                "without a preferred mode, the largest area",
                vec![
                    mode(1920, 1080, 144_000, false),
                    mode(2560, 1440, 60_000, false),
                    mode(1920, 1200, 60_000, false),
                ],
                1,
            ),
            (
                "the same area: the highest refresh",
                vec![
                    mode(2560, 1440, 60_000, false),
                    mode(2560, 1440, 120_000, false),
                    mode(2560, 1440, 59_940, false),
                ],
                1,
            ),
            (
                "the same area in another shape counts as the same area",
                vec![
                    mode(1600, 900, 60_000, false),
                    mode(1200, 1200, 75_000, false),
                ],
                1,
            ),
            (
                "equal area and refresh: the first",
                vec![
                    mode(1920, 1080, 60_000, false),
                    mode(1920, 1080, 60_000, false),
                ],
                0,
            ),
        ];
        for (case, modes, expected) in cases {
            let connectors = [ConnectorFacts {
                modes,
                ..connector(521, "DP-2", true, Some(151))
            }];
            let choice = choose_output(&connectors, None).unwrap();
            assert_eq!(choice.mode, expected, "{case}");
        }
    }

    #[test]
    fn crtc_prefers_the_current_one_then_one_no_connector_uses() {
        // The other connectors: DP-1 (disconnected, still on 505), HDMI-A-2 on 269, DP-4 on
        // 387. 623 is a fifth CRTC that no connector is on.
        // (case, possible CRTCs of DP-2, its current CRTC, the CRTC and whether it was current)
        let cases = [
            (
                "its current CRTC",
                vec![151, 269, 387, 505, 623],
                Some(623),
                (623, true),
            ),
            (
                "a current CRTC it cannot use is not kept",
                vec![151, 269, 387, 505],
                Some(623),
                (151, false),
            ),
            (
                "without one, the first that no other connector is on",
                vec![269, 387, 151, 623],
                None,
                (151, false),
            ),
            (
                "a disconnected connector's CRTC counts as used",
                vec![505, 623],
                None,
                (623, false),
            ),
            (
                "all used: the first possible",
                vec![269, 387, 505],
                None,
                (269, false),
            ),
        ];
        for (case, possible_crtcs, current_crtc, (crtc, was_current)) in cases {
            let connectors = [
                connector(508, "DP-1", false, Some(505)),
                ConnectorFacts {
                    possible_crtcs,
                    ..connector(521, "DP-2", true, current_crtc)
                },
                connector(544, "HDMI-A-2", true, Some(269)),
                connector(548, "DP-4", true, Some(387)),
            ];
            let choice = choose_output(&connectors, Some("DP-2")).unwrap();
            assert_eq!(
                (choice.crtc, choice.crtc_was_current),
                (crtc, was_current),
                "{case}"
            );
        }
    }

    #[test]
    fn no_mode_or_no_crtc_is_an_error() {
        let no_mode = [ConnectorFacts {
            modes: Vec::new(),
            ..connector(521, "DP-2", true, Some(151))
        }];
        let no_crtc = [ConnectorFacts {
            possible_crtcs: Vec::new(),
            ..connector(521, "DP-2", true, Some(151))
        }];

        let e = choose_output(&no_mode, None).unwrap_err();
        assert_eq!(
            e,
            OutputChoiceError::NoMode {
                name: "DP-2".to_owned()
            }
        );
        assert_eq!(e.to_string(), "connector DP-2 has no mode");
        let e = choose_output(&no_crtc, None).unwrap_err();
        assert_eq!(
            e,
            OutputChoiceError::NoCrtc {
                name: "DP-2".to_owned()
            }
        );
        assert_eq!(e.to_string(), "no CRTC can drive connector DP-2");
    }

    #[test]
    fn connector_names_follow_the_kernel() {
        let cases = [
            (Interface::DisplayPort, 2, "DP-2"),
            (Interface::HDMIA, 2, "HDMI-A-2"),
            (Interface::EmbeddedDisplayPort, 1, "eDP-1"),
            (Interface::Virtual, 1, "Virtual-1"),
        ];
        for (interface, id, name) in cases {
            assert_eq!(connector_name(interface.as_str(), id), name);
        }
    }
}
