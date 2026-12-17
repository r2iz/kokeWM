// SPDX-License-Identifier: GPL-3.0-or-later
//! Reproduce the rank tile used by encode.frag and check its thresholded patterns.

#[test]
fn blue_noise_tile_is_deterministic_and_matches_the_shader() {
    let tile = ranks();
    assert_eq!(tile, ranks());
    let mut sorted = tile;
    sorted.sort_unstable();
    assert_eq!(sorted, std::array::from_fn(|i| i as u8));
    assert_eq!(
        shader_tile(&tile),
        include_str!("../../shaders/blue_noise.glsl")
    );
}

#[test]
fn blue_noise_suppresses_low_spatial_frequencies() {
    let tile = ranks();
    for cut in [32, 64, 128, 192, 224] {
        let mut low = 0.;
        let mut bins = 0;
        for u in -3..=3 {
            for v in -3..=3 {
                if !(1..=9).contains(&(u * u + v * v)) {
                    continue;
                }
                let (mut re, mut im) = (0., 0.);
                for (i, &rank) in tile.iter().enumerate() {
                    if rank >= cut {
                        continue;
                    }
                    let phase = std::f64::consts::TAU
                        * f64::from(u * (i as i32 % 16) + v * (i as i32 / 16))
                        / 16.;
                    re += phase.cos();
                    im += phase.sin();
                }
                low += re * re + im * im;
                bins += 1;
            }
        }
        let mean_power = f64::from(cut) * (256. - f64::from(cut)) / 255.;
        let ratio = low / f64::from(bins) / mean_power;
        assert!(ratio < 0.20, "cut {cut}: low frequency power ratio {ratio}");
    }
}

#[test]
fn blue_noise_is_unbiased_to_half_a_rank_and_preserves_endpoints() {
    let tile = ranks();
    for max in [255., 1023.] {
        // Nearest binary16 to 250/255 as stored in the scene.
        let near_white = 2008. / 2048. * max;
        for code in [
            0.,
            1.,
            40.1,
            40.25,
            40.5,
            40.75,
            249.97,
            250.,
            250.03,
            near_white,
            max - 0.001,
            max,
        ] {
            let mut sum = 0.;
            for rank in tile {
                let threshold = (f32::from(rank) + 0.5) / 256.;
                assert!((0.0..1.).contains(&threshold));
                let rounded = (code + threshold).floor().clamp(0., max);
                if code.fract() == 0. {
                    assert_eq!(rounded, code);
                }
                sum += rounded;
            }
            assert!((sum / 256. - code).abs() <= 0.5 / 256.);
        }
    }
}

#[test]
fn blue_noise_only_changes_scanout_push_constants_at_destination_depth() {
    use super::*;
    let mut list = DisplayList::<()>::default();
    let scene = Size::new(64, 64).unwrap();
    let sdr = koke_color::OutputColor::Sdr.encode_plan();
    let tone_mapped = koke_color::OutputColor::SdrToneMapped {
        reference_white: koke_color::Nits::new(203.).unwrap(),
        source: koke_color::DisplayLuminance {
            min: koke_color::Nits::new(0.005).unwrap(),
            peak: koke_color::Nits::new(1000.).unwrap(),
            max_frame_average: koke_color::Nits::new(400.).unwrap(),
        },
    }
    .encode_plan();
    for format in EncodeFormat::ALL {
        let spec = EncodeSpec {
            scanout: true,
            damage: &EncodeDamage::Full,
            color: &sdr,
            format,
            opaque: true,
            cursor: TileRead::None,
            warp: None,
        };
        let capture = EncodeSpec {
            scanout: false,
            ..spec
        };
        let mapped_capture = EncodeSpec {
            color: &tone_mapped,
            ..capture
        };
        let pushes = |list: &DisplayList<()>| {
            let p = plan(
                list,
                scene,
                &[spec, capture, mapped_capture],
                |_| None,
                |_| unreachable!(),
            )
            .unwrap();
            p.passes
                .iter()
                .filter_map(|pass| match pass {
                    Pass::Encode { pass, .. } => Some(pass.draws[0].push.bytes().to_vec()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let old = pushes(&list);
        assert_eq!(old[0], old[1]);
        assert_eq!(old[0].len(), 8);
        list.blue_noise = true;
        let new = pushes(&list);
        assert_eq!(new.len(), 3);
        assert_eq!(new[1..], old[1..]);
        assert_eq!(new[2][12..16], [0; 4]);
        assert_eq!(&new[0][..8], old[0]);
        assert_eq!(
            u32::from_ne_bytes(new[0][12..16].try_into().unwrap()),
            (1 << format.color_bits()) - 1
        );
        list.blue_noise = false;
    }
}

// The separable weights approximate a Gaussian of sigma 1.5 on the torus.
// Integer arithmetic and seeded tie-breaking keep the tile reproducible.
fn ranks() -> [u8; 256] {
    let mut seed = 0x4b6f6b65_u32;
    let mut order: [usize; 256] = std::array::from_fn(|i| i);
    for i in (1..256).rev() {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        order.swap(i, seed as usize % (i + 1));
    }
    let mut dots = [false; 256];
    for &i in &order[..128] {
        dots[i] = true;
    }
    let density = |i: usize, dots: &[bool; 256]| -> i32 {
        let weight = |a: usize, b: usize| {
            let d = a.abs_diff(b);
            [1000, 801, 411, 135, 29, 4, 0, 0, 0][d.min(16 - d)]
        };
        order
            .iter()
            .copied()
            .filter(|&j| dots[j])
            .map(|j| weight(i % 16, j % 16) * weight(i / 16, j / 16))
            .sum()
    };
    let cluster = |dots: &[bool; 256]| {
        order
            .iter()
            .copied()
            .filter(|&i| dots[i])
            .max_by_key(|&i| density(i, dots))
            .unwrap()
    };
    let void = |dots: &[bool; 256]| {
        order
            .iter()
            .copied()
            .filter(|&i| !dots[i])
            .min_by_key(|&i| density(i, dots))
            .unwrap()
    };
    loop {
        let i = cluster(&dots);
        dots[i] = false;
        let j = void(&dots);
        if density(i, &dots) == density(j, &dots) {
            dots[i] = true;
            break;
        }
        dots[j] = true;
    }
    let mut ranks = [0; 256];
    let mut remaining = dots;
    for rank in (0..128).rev() {
        let i = cluster(&remaining);
        remaining[i] = false;
        ranks[i] = rank;
    }
    for rank in 128..=255 {
        let i = void(&dots);
        dots[i] = true;
        ranks[i] = rank;
    }
    ranks
}

fn shader_tile(tile: &[u8; 256]) -> String {
    let mut out = String::from(
        "// SPDX-License-Identifier: GPL-3.0-or-later\n// Generated by src/plan/blue_noise.rs, four ranks per word.\nconst uint blue_noise[64] = uint[](\n",
    );
    for (i, chunk) in tile.as_chunks::<4>().0.iter().enumerate() {
        if i % 4 == 0 {
            out.push_str("    ");
        }
        out.push_str(&format!("0x{:08x}u", u32::from_le_bytes(*chunk)));
        if i < 63 {
            out.push(',');
        }
        out.push(if i % 4 == 3 { '\n' } else { ' ' });
    }
    out.push_str(");\n");
    out
}

#[test]
fn blue_noise_pq_scanout_keeps_the_encode_matrix_and_scale() {
    use super::*;
    let mut list = DisplayList::<()>::default();
    let hdr = tests::hdr10();
    let spec = EncodeSpec {
        scanout: true,
        damage: &EncodeDamage::Full,
        color: &hdr,
        format: EncodeFormat::A2r10g10b10,
        opaque: true,
        cursor: TileRead::None,
        warp: None,
    };
    let bytes = |list: &DisplayList<()>| {
        let p = plan(
            list,
            Size::new(64, 64).unwrap(),
            &[spec],
            |_| None,
            |_| unreachable!(),
        )
        .unwrap();
        let Pass::Encode { pass, .. } = &p.passes[0] else {
            panic!("missing encode");
        };
        pass.draws[0].push.bytes().to_vec()
    };
    let mut expected = bytes(&list);
    assert_eq!(expected[12..16], [0; 4]);
    expected[12..16].copy_from_slice(&1023u32.to_ne_bytes());
    list.blue_noise = true;
    assert_eq!(bytes(&list), expected);
}
