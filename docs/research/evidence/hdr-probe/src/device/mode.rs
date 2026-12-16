// SPDX-License-Identifier: GPL-3.0-or-later
//! The kernel's `drm_mode_modeinfo` and the probe's `ModeFacts`, both ways: modes are read
//! into facts, and the chosen mode's facts become the MODE_ID blob.

use std::ffi::c_char;

use drm_ffi::drm_mode_modeinfo;

use crate::facts::ModeFacts;

/// The facts of a mode the kernel reported.
pub(crate) fn mode_facts(mode: &drm_mode_modeinfo) -> ModeFacts {
    let name: Vec<u8> = mode
        .name
        .iter()
        .map(|&c| c as u8)
        .take_while(|&b| b != 0)
        .collect();
    ModeFacts {
        name: String::from_utf8_lossy(&name).into_owned(),
        clock: mode.clock,
        hdisplay: mode.hdisplay,
        hsync_start: mode.hsync_start,
        hsync_end: mode.hsync_end,
        htotal: mode.htotal,
        hskew: mode.hskew,
        vdisplay: mode.vdisplay,
        vsync_start: mode.vsync_start,
        vsync_end: mode.vsync_end,
        vtotal: mode.vtotal,
        vscan: mode.vscan,
        vrefresh: mode.vrefresh,
        flags: mode.flags,
        kind: mode.type_,
    }
}

/// The kernel's form of `facts`.
/// The name is cut to the kernel's 31 bytes and a terminating NUL.
pub(crate) fn mode_info(facts: &ModeFacts) -> drm_mode_modeinfo {
    let mut info = drm_mode_modeinfo {
        clock: facts.clock,
        hdisplay: facts.hdisplay,
        hsync_start: facts.hsync_start,
        hsync_end: facts.hsync_end,
        htotal: facts.htotal,
        hskew: facts.hskew,
        vdisplay: facts.vdisplay,
        vsync_start: facts.vsync_start,
        vsync_end: facts.vsync_end,
        vtotal: facts.vtotal,
        vscan: facts.vscan,
        vrefresh: facts.vrefresh,
        flags: facts.flags,
        type_: facts.kind,
        ..drm_mode_modeinfo::default()
    };
    let room = info.name.len() - 1;
    for (slot, &byte) in info
        .name
        .iter_mut()
        .zip(facts.name.as_bytes().iter().take(room))
    {
        *slot = byte as c_char;
    }
    info
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::recorded_card1;

    #[test]
    fn a_mode_survives_the_round_trip() {
        let facts = recorded_card1();
        for mode in &facts.connectors.iter().find(|c| c.id == 521).unwrap().modes {
            assert_eq!(&mode_facts(&mode_info(mode)), mode);
        }
    }

    #[test]
    fn the_kernel_form_keeps_every_field_and_a_terminated_name() {
        let facts = recorded_card1();
        let preferred = &facts.connectors.iter().find(|c| c.id == 521).unwrap().modes[0];
        let info = mode_info(preferred);
        assert_eq!(
            (
                info.clock,
                info.hdisplay,
                info.hsync_start,
                info.hsync_end,
                info.htotal
            ),
            (594_000, 3840, 4016, 4104, 4400)
        );
        assert_eq!(
            (info.vdisplay, info.vsync_start, info.vsync_end, info.vtotal),
            (2160, 2166, 2176, 2250)
        );
        assert_eq!((info.vrefresh, info.flags, info.type_), (60, 9, 72));
        assert_eq!(
            info.name[..10].iter().map(|&c| c as u8).collect::<Vec<_>>(),
            b"3840x2160\0"
        );
        let long = ModeFacts {
            name: "x".repeat(40),
            ..preferred.clone()
        };
        let info = mode_info(&long);
        assert_eq!(info.name[31], 0);
        assert_eq!(mode_facts(&info).name, "x".repeat(31));
    }
}
