// SPDX-License-Identifier: GPL-3.0-or-later
//! The DisplayPort link a mode's pixels need (m5b-plan 3 の 29, H2): an estimate of whether a
//! mode fits a link uncompressed at a depth, for the WARN of HDR at a refresh whose 10 bits
//! per channel do not fit. The driver's real choice (the pipe's bpp, the link, DSC) is not
//! visible to userspace; its drm.debug lines say it (`tty_report`).

/// A DisplayPort main link with 8b/10b channel coding (DP 1.4: RBR to HBR3).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct DpLink {
    /// The raw rate of each lane, in kbit/s.
    lane_kbps: u64,
    lanes: u64,
}

impl DpLink {
    /// HBR3 on 4 lanes, DP 1.4's fastest link: the one DP-2's monitor trains to (m5b-plan
    /// 1.3), which the WARN assumes of every sink (an inference).
    pub(crate) const HBR3_X4: Self = Self {
        lane_kbps: 8_100_000,
        lanes: 4,
    };
    /// HBR2 on 4 lanes (the table's test: 4K60 HDR needs HBR3).
    #[cfg(test)]
    pub(crate) const HBR2_X4: Self = Self {
        lane_kbps: 5_400_000,
        lanes: 4,
    };

    /// What the link carries of the pixels, in kbit/s: 8 bits of every 10.
    pub(crate) fn payload_kbps(self) -> u64 {
        self.lane_kbps * self.lanes * 8 / 10
    }
}

/// The rate a mode of pixel clock `clock_khz` needs at `bpp` bits per pixel, uncompressed, in
/// kbit/s.
pub(crate) fn pixel_kbps(clock_khz: u32, bpp: u32) -> u64 {
    u64::from(clock_khz) * u64::from(bpp)
}

/// HDR10's bits per pixel: 10 per channel.
const HDR_BPP: u32 = 30;

/// HDR's 10 bits per channel at a mode that does not fit the link uncompressed: what it needs
/// and what the link carries, in kbit/s.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct HdrShortfall {
    pub(crate) needed_kbps: u64,
    pub(crate) available_kbps: u64,
}

/// The shortfall of HDR (30 bits per pixel) at a mode of pixel clock `clock_khz` on `link`;
/// `None` where it fits.
pub(crate) fn hdr_shortfall(clock_khz: u32, link: DpLink) -> Option<HdrShortfall> {
    let needed_kbps = pixel_kbps(clock_khz, HDR_BPP);
    let available_kbps = link.payload_kbps();
    (needed_kbps > available_kbps).then_some(HdrShortfall {
        needed_kbps,
        available_kbps,
    })
}

#[cfg(test)]
mod tests {
    use super::{DpLink, HdrShortfall, hdr_shortfall, pixel_kbps};

    /// DP-2's modes (m5b-plan 1.3, `docs/research/evidence/hdr-probe/fixtures/drm_info.json`'s
    /// connector 521): their pixel clocks in kHz.
    const UHD_144: u32 = 1_281_580;
    const UHD_160: u32 = 1_398_400;
    const UHD_120: u32 = 1_188_000;
    const UHD_60: u32 = 594_000;

    /// The table of m5b-plan 1.3: HBR3 × 4 carries about 25.92 Gb/s; 4K144 needs 23.1 Gb/s at
    /// 18 bpp (fits), 30.8 at 24 bpp and 38.4 at 30 bpp (neither fits); 4K60 at 30 bpp needs
    /// 17.8, which fits HBR3 alone, not HBR2.
    #[test]
    fn the_estimates_are_plan_1_3s_numbers() {
        assert_eq!(DpLink::HBR3_X4.payload_kbps(), 25_920_000);
        assert_eq!(DpLink::HBR2_X4.payload_kbps(), 17_280_000);
        let rows = [
            (UHD_144, 18, 23_068_440, true, false),
            (UHD_144, 24, 30_757_920, false, false),
            (UHD_144, 30, 38_447_400, false, false),
            (UHD_160, 30, 41_952_000, false, false),
            (UHD_120, 30, 35_640_000, false, false),
            (UHD_60, 24, 14_256_000, true, true),
            (UHD_60, 30, 17_820_000, true, false),
        ];
        for (clock, bpp, kbps, hbr3, hbr2) in rows {
            let needed = pixel_kbps(clock, bpp);
            assert_eq!(needed, kbps, "{clock} kHz at {bpp} bpp");
            assert_eq!(
                needed <= DpLink::HBR3_X4.payload_kbps(),
                hbr3,
                "{clock} kHz at {bpp} bpp on HBR3 x 4"
            );
            assert_eq!(
                needed <= DpLink::HBR2_X4.payload_kbps(),
                hbr2,
                "{clock} kHz at {bpp} bpp on HBR2 x 4"
            );
        }
    }

    /// HDR warns at DP-2's 120, 144 and 160 Hz modes, where 10 bits per channel do not fit
    /// HBR3 × 4, and not at 60 Hz.
    #[test]
    fn hdr_falls_short_only_where_ten_bits_do_not_fit() {
        assert_eq!(hdr_shortfall(UHD_60, DpLink::HBR3_X4), None);
        assert_eq!(
            hdr_shortfall(UHD_144, DpLink::HBR3_X4),
            Some(HdrShortfall {
                needed_kbps: 38_447_400,
                available_kbps: 25_920_000
            })
        );
        for clock in [UHD_120, UHD_160] {
            assert!(
                hdr_shortfall(clock, DpLink::HBR3_X4).is_some(),
                "{clock} kHz"
            );
        }
        // 4K60 HDR on HBR2 x 4 falls short too: the driver trains the link to HBR3 for it (S3).
        assert!(hdr_shortfall(UHD_60, DpLink::HBR2_X4).is_some());
    }
}
