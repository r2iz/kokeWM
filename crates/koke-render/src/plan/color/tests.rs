// SPDX-License-Identifier: GPL-3.0-or-later
//! D1's L0 (ADR-029 decision 24, m5b-tables 4.5.6.1): the byte samples of the decode block,
//! the adaptation's and the four fixed variants' (each field's offset, type and the last
//! byte), and the shaders' constants against koke-color's. The stages' blocks against these
//! offsets are `tests/shaders.rs`'s `color_blocks_sit_where_the_frozen_abi_puts_them`, and the
//! vertex and fragment blocks of each pipeline `plan::tests::pipeline_shader_pairs_satisfy_gpu_contract`.

use koke_color::ycbcr::{ChromaLocation, CodeDepth, P010View, YcbcrModel};
use koke_color::{
    AdaptTarget, AlphaMode, BufferFormat, DisplayLuminance, ImageDescription, Luminances,
    NamedPrimaries, Nits, OutputAdapt, OutputColor, ParametricParams, Primaries, PrimariesParam,
    Representation, SurfaceColorState, SurfaceDecode, TargetGamut, Tf, rgb_to_rgb,
    rgb_to_rgb_adapted,
};
use koke_geom::{Buffer, Size};

use super::*;
use crate::plan::{CrossfadePush, EncodePush, MeshPush, PlanePush, PlaneQuad, Push, QuadPush};

fn nits(v: f64) -> Nits {
    Nits::new(v).unwrap()
}

fn words(bytes: &[u8]) -> Vec<u32> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&c| u32::from_ne_bytes(c))
        .collect()
}

fn f(v: f32) -> u32 {
    v.to_bits()
}

fn description(
    tf: Tf,
    primaries: NamedPrimaries,
    luminances: Option<[f64; 3]>,
) -> ImageDescription {
    ImageDescription::parametric(ParametricParams {
        tf: Some(tf),
        primaries: Some(PrimariesParam::Named(primaries)),
        luminances: luminances.map(|[min, max, reference]| {
            Luminances::new(nits(min), nits(max), nits(reference)).unwrap()
        }),
        ..Default::default()
    })
    .unwrap()
}

fn decode_of(
    description: Option<ImageDescription>,
    representation: Representation,
    format: BufferFormat,
) -> SurfaceDecode {
    SurfaceDecode::from_state(&SurfaceColorState {
        description,
        representation,
        format,
    })
    .unwrap()
}

fn rgb(description: ImageDescription) -> SurfaceDecode {
    decode_of(
        Some(description),
        Representation::default(),
        BufferFormat::Unorm8Rgb,
    )
}

fn texture() -> Size<i32, Buffer> {
    Size::new(64, 32).unwrap()
}

fn hdr10() -> AdaptTarget {
    OutputColor::Hdr10 {
        reference_white: nits(203.0),
        display: DisplayLuminance {
            min: nits(0.005),
            peak: nits(1000.0),
            max_frame_average: nits(400.0),
        },
    }
    .adapt_target()
    .unwrap()
}

fn sample_decode() -> DecodePush {
    DecodePush {
        rows: [
            [1.0, 2.0, 3.0, 4.0],
            [5.0, 6.0, 7.0, 8.0],
            [9.0, 10.0, 11.0, 12.0],
        ],
        tf: 3,
        alpha: 2,
        yuv: 11,
        flags: 14,
        levels: [13.0, 14.0, 15.0, 0.0],
        chroma: [16.0, 17.0, 18.0, 19.0],
    }
}

/// The decode block: three vec4 rows (matrix in xyz, p0–p2 in w) from `B`, the ivec4 of the
/// function, α, the YUV row and the flags at `B+48`, the vec4 of s, Lt, k and 0 at `B+64`,
/// the chroma vec4 at `B+80`; 96 bytes.
#[test]
fn the_decode_block_follows_the_frozen_abi() {
    let bytes = sample_decode().bytes();
    assert_eq!(bytes.len(), 96);
    let w = words(&bytes);
    assert_eq!(&w[0..12], (1..=12).map(|v| f(v as f32)).collect::<Vec<_>>());
    assert_eq!(&w[12..16], [3, 2, 11, 14], "B+48: ivec4");
    assert_eq!(
        &w[16..20],
        [f(13.0), f(14.0), f(15.0), 0],
        "B+64: s, Lt, k, 0"
    );
    assert_eq!(
        &w[20..24],
        [f(16.0), f(17.0), f(18.0), f(19.0)],
        "B+80: chroma"
    );
}

/// The adaptation alone: vec2 (Lt, k), uint flags, uint 0; 16 bytes.
#[test]
fn the_adaptation_block_follows_the_frozen_abi() {
    let adapt = AdaptPush {
        limit: 4.5,
        knee: 3.5,
        flags: 13,
    };
    assert_eq!(words(&adapt.bytes()), [f(4.5), f(3.5), 13, 0]);
}

fn sample_quad() -> QuadPush {
    QuadPush {
        dst: [101.0, 102.0, 103.0, 104.0],
        color: [105.0, 106.0, 107.0, 108.0],
        uv_origin: [109.0, 110.0],
        uv_s: [111.0, 112.0],
        uv_t: [113.0, 114.0],
    }
}

fn sample_plane() -> PlanePush {
    PlanePush {
        quad: PlaneQuad {
            corners: std::array::from_fn(|i| std::array::from_fn(|j| (101 + 4 * i + j) as f32)),
            drawn: [117.0, 118.0, 119.0, 120.0],
        },
        plane: [121.0, 122.0, 123.0, 124.0],
        radii: [125.0, 126.0, 127.0, 128.0],
        tint: [129.0, 130.0, 131.0, 132.0],
        uv: [[133.0, 134.0], [135.0, 136.0], [137.0, 138.0]],
    }
}

/// The four fixed variants (m5b-tables 4.5.6.1): texture_color 160 bytes (the decode from
/// 64), plane_color 256 (from 160), crossfade_adapt 208 (the adaptation from 192),
/// mesh_adapt 256 (from 240); the bytes between a block and the next are zero.
#[test]
fn the_four_variants_put_their_blocks_where_the_abi_does() {
    let decode = sample_decode();
    let decode_words = words(&decode.bytes());
    let adapt = AdaptPush {
        limit: 4.5,
        knee: 3.5,
        flags: 13,
    };

    let quad = sample_quad();
    let w = words(&Push::TextureColor { quad, decode }.bytes());
    assert_eq!(w.len() * 4, 160, "texture_color");
    assert_eq!(&w[..14], words(&Push::Quad(quad).bytes()));
    assert_eq!(&w[14..16], [0, 0], "56..64 is padding");
    assert_eq!(&w[16..], decode_words);

    let plane = sample_plane();
    let w = words(&Push::PlaneColor { plane, decode }.bytes());
    assert_eq!(w.len() * 4, 256, "plane_color");
    assert_eq!(&w[..38], words(&Push::Plane(plane).bytes()));
    assert_eq!(&w[38..40], [0, 0], "152..160 is padding");
    assert_eq!(&w[40..], decode_words);

    let crossfade = CrossfadePush {
        plane,
        uv2: [[139.0, 140.0], [141.0, 142.0], [143.0, 144.0]],
        t: 0.25,
    };
    let w = words(&Push::CrossfadeAdapt { crossfade, adapt }.bytes());
    assert_eq!(w.len() * 4, 208, "crossfade_adapt");
    assert_eq!(&w[..45], words(&Push::Crossfade(crossfade).bytes()));
    assert_eq!(&w[45..48], [0, 0, 0], "180..192 is padding");
    assert_eq!(&w[48..], [f(4.5), f(3.5), 13, 0]);

    let mesh = MeshPush {
        points: std::array::from_fn(|i| [i as f32, -(i as f32)]),
        ndc: [1.0, 2.0, 3.0, 4.0],
        plane: [0.0, 0.0, 30.0, 20.0],
        radii: [1.0; 4],
        tint: [0.5; 4],
        uv: [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
        kind: MeshPush::SQUEEZE,
        t: 0.5,
        margin: 1.0,
        cells: 16,
    };
    let w = words(&Push::MeshAdapt { mesh, adapt }.bytes());
    assert_eq!(w.len() * 4, 256, "mesh_adapt");
    assert_eq!(&w[..60], words(&Push::Mesh(mesh).bytes()));
    assert_eq!(&w[60..], [f(4.5), f(3.5), 13, 0]);
}

/// The values of a decode: the function's index, the matrix rows, the scale; bt1886's
/// (b, c, d) in w and every other function's 0 (m5b-tables 4.5.2's CP-M5b-0 note).
#[test]
fn a_decode_pushes_its_function_matrix_and_scale() {
    let pq = rgb(description(Tf::St2084Pq, NamedPrimaries::Bt2020, None));
    let push = DecodePush::new(&TextureColor::decoded(pq, None), texture(), false, 0).unwrap();
    let m = rgb_to_rgb_adapted(&Primaries::BT2020, &Primaries::BT709)
        .unwrap()
        .0;
    for (r, row) in push.rows.iter().enumerate() {
        assert_eq!(row[..3], m[r].map(|v| v as f32), "row {r}");
        assert_eq!(row[3], 0.0, "PQ has no p{r}");
    }
    assert_eq!(push.tf, 5);
    assert_eq!((push.alpha, push.yuv, push.flags), (0, 0, 0));
    // CP-M5b-3 J1-4: a decode's linear light is clamped to the blend space's range before
    // the adaptation, as koke-color's decode clamps it.
    let range = koke_color::TransferFunction::Gamma22.decode(65504.0) as f32;
    assert_eq!(
        push.levels,
        [(10000.0 / (203.0 - 0.005)) as f32, 0.0, 0.0, range]
    );
    assert_eq!(push.chroma, [1.0, 1.0, 0.0, 0.0]);

    let bt1886 = rgb(description(Tf::Bt1886, NamedPrimaries::Srgb, None));
    let push = DecodePush::new(&TextureColor::decoded(bt1886, None), texture(), false, 0).unwrap();
    assert_eq!(push.tf, 3);
    let p = push.rows.map(|r| r[3]);
    // m5b-tables 4.5.2's CP-M5b-0 note.
    let expected = [0.022_018_725_97, 0.949_166_023_7, 1.000_100_01e-4];
    for (got, want) in p.iter().zip(expected) {
        assert!((f64::from(*got) - want).abs() <= 1e-6 * want, "{p:?}");
    }
    assert_eq!(push.levels[0], 1.0, "bt1886's s is 1");
    assert_eq!(
        push.rows.map(|r| [r[0], r[1], r[2]]),
        [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
    );

    for tf in Tf::ALL.into_iter().filter(|&t| t != Tf::Bt1886) {
        let d = rgb(description(tf, NamedPrimaries::DisplayP3, None));
        let push = DecodePush::new(&TextureColor::decoded(d, None), texture(), false, 0).unwrap();
        assert_eq!(push.tf, tf.index() as i32);
        assert_eq!(push.rows.map(|r| r[3]), [0.0; 3], "{tf:?}");
        assert_eq!(push.levels[0], d.scale() as f32, "{tf:?}");
    }
}

/// α's form: 0 premultiplied electrical, 1 premultiplied optical, 2 straight.
#[test]
fn a_decode_pushes_alphas_form() {
    for (alpha, form) in [
        (AlphaMode::PremultipliedElectrical, 0),
        (AlphaMode::PremultipliedOptical, 1),
        (AlphaMode::Straight, 2),
    ] {
        let d = decode_of(
            None,
            Representation {
                alpha,
                ..Default::default()
            },
            BufferFormat::Unorm8Rgb,
        );
        let push = DecodePush::new(&TextureColor::decoded(d, None), texture(), false, 0).unwrap();
        assert_eq!(push.alpha, form, "{alpha:?}");
    }
}

/// Without a decode (a layer adapted to the output) the block is the identity's: gamma22,
/// s 1, the unit matrix, premultiplied electrical α, RGB (ADR-029 decision 24).
#[test]
fn a_layers_decode_is_the_identitys() {
    let adapt = OutputAdapt::for_window(
        hdr10(),
        [&rgb(description(
            Tf::St2084Pq,
            NamedPrimaries::Bt2020,
            None,
        ))],
    );
    let push = DecodePush::new(&TextureColor::adapted(adapt), texture(), false, 0).unwrap();
    assert_eq!(
        push.rows,
        [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0]
        ]
    );
    assert_eq!((push.tf, push.alpha, push.yuv), (0, 0, 0));
    assert_eq!(push.levels[0], 1.0);
    let limit = 1000.0 / 203.0;
    assert_eq!(
        push.levels,
        [1.0, limit as f32, (0.8 * limit) as f32, 0.0],
        "s, Lt, k, and no range: a layer holds blend-space values"
    );
    assert_eq!(
        push.flags as u32,
        flags::CURVE | flags::HDR_TARGET | flags::GAMUT_MAP
    );
}

/// The flags: the kind in the low two bits, the HDR target and the gamut map (always with
/// the clamp and the curve, koke-color's J-2585); no adaptation and one that does nothing are
/// zeros.
#[test]
fn the_adaptations_flags_name_its_kind_target_and_gamut_map() {
    let pq = rgb(description(Tf::St2084Pq, NamedPrimaries::Bt2020, None));
    let identity = rgb(description(Tf::Gamma22, NamedPrimaries::Srgb, None));
    let sdr = AdaptTarget::sdr();
    let peak_1000 = ImageDescription::parametric(ParametricParams {
        tf: Some(Tf::St2084Pq),
        primaries: Some(PrimariesParam::Named(NamedPrimaries::Bt2020)),
        mastering_luminance: Some(
            koke_color::MasteringLuminance::new(nits(0.005), nits(1000.0)).unwrap(),
        ),
        ..Default::default()
    })
    .unwrap();
    let cases = [
        (
            OutputAdapt::for_window(sdr, [&pq]),
            flags::CURVE | flags::GAMUT_MAP,
        ),
        (
            OutputAdapt::for_window(hdr10(), [&pq]),
            flags::CURVE | flags::GAMUT_MAP | flags::HDR_TARGET,
        ),
        (
            OutputAdapt::for_window(hdr10(), [&rgb(peak_1000)]),
            flags::CLAMP_ONLY | flags::GAMUT_MAP | flags::HDR_TARGET,
        ),
        (OutputAdapt::for_window(hdr10(), [&identity]), 0),
    ];
    for (adapt, expected) in cases {
        assert_eq!(
            AdaptPush::new(Some(&adapt)).flags,
            expected,
            "{:?}",
            adapt.kind()
        );
        let limit = if expected == 0 {
            0.0
        } else {
            adapt.target().limit() as f32
        };
        assert_eq!(AdaptPush::new(Some(&adapt)).limit, limit);
    }
    assert_eq!(AdaptPush::new(None), AdaptPush::NONE);
    assert_eq!(
        words(&AdaptPush::new(Some(&OutputAdapt::for_window(sdr, [&pq]))).bytes()),
        [f(1.0), f(0.8), 10, 0]
    );
}

/// J-3043: the gamut-mapped capture's encode (koke-color's `EncodePlan::sdr_gamut_mapped`)
/// is the tone-mapped capture's word 2 with the clamp's block: the clamp at SDR white 1 and
/// the gamut map into BT.709, no curve.
#[test]
fn the_gamut_mapped_captures_encode_pushes_the_clamp() {
    let push = EncodePush::new(&koke_color::EncodePlan::sdr_gamut_mapped(), false).unwrap();
    let EncodePush::SdrToneMapped { adapt, opaque } = push else {
        panic!("the adapted encode: {push:?}");
    };
    assert_eq!(adapt.flags, flags::CLAMP_ONLY | flags::GAMUT_MAP);
    assert_eq!(adapt.limit, 1.0);
    assert_eq!(opaque, 0.0);
    assert_eq!(words(&Push::Encode(push).bytes())[1], 2);
}

/// The tone-mapped capture's encode: the word 2, then the adaptation's block at byte 16
/// (the curve toward SDR white 1 with its knee 0.8, the gamut map into BT.709). M1a's and
/// PQ's bytes stay as they were.
#[test]
fn the_tone_mapped_captures_encode_pushes_the_adaptation() {
    let capture = OutputColor::SdrToneMapped {
        reference_white: nits(203.0),
        source: DisplayLuminance {
            min: nits(0.005),
            peak: nits(1000.0),
            max_frame_average: nits(400.0),
        },
    }
    .encode_plan();
    let push = EncodePush::new(&capture, true).unwrap();
    assert_eq!(
        push,
        EncodePush::SdrToneMapped {
            adapt: AdaptPush {
                limit: 1.0,
                knee: 0.8,
                flags: flags::CURVE | flags::GAMUT_MAP,
            },
            opaque: 1.0,
        }
    );
    assert_eq!(
        words(&Push::Encode(push).bytes()),
        [f(1.0), 2, 0, 0, f(1.0), f(0.8), 10, 0]
    );
    let tile = Push::EncodeTile {
        color: push,
        origin: [7, -3],
    }
    .bytes();
    assert_eq!(tile.len(), 72);
    assert_eq!(&words(&tile)[16..], [7, -3i32 as u32], "the origin at 64");
    let sdr = EncodePush::new(&OutputColor::Sdr.encode_plan(), false).unwrap();
    assert_eq!(words(&Push::Encode(sdr).bytes()), [f(0.0), 0]);
}

/// D2: encode.frag's words that select the encode are [`EncodePush`]'s, and its tone-mapped
/// capture reads the adaptation through the shared `tonemap.glsl` (ADR-029 decision 25: one
/// curve for the windows and the capture), whose flags are [`flags`]'.
#[test]
fn the_encode_shader_selects_with_koke_renders_words_and_shares_the_tone_map() {
    assert_glsl_constant(ENCODE_FRAG, "SDR", &[f64::from(EncodePush::SDR)]);
    assert_glsl_constant(ENCODE_FRAG, "PQ", &[f64::from(EncodePush::PQ)]);
    assert_glsl_constant(
        ENCODE_FRAG,
        "TONE_MAPPED",
        &[f64::from(EncodePush::TONE_MAPPED)],
    );
    assert!(ENCODE_FRAG.contains("#include \"tonemap.glsl\""));
    assert!(!ENCODE_FRAG.contains("tone_curve("), "no copy of the curve");
    for (name, bits) in [
        ("ADAPT_CLAMP_ONLY", flags::CLAMP_ONLY),
        ("ADAPT_CURVE", flags::CURVE),
        ("ADAPT_HDR_TARGET", flags::HDR_TARGET),
        ("ADAPT_GAMUT_MAP", flags::GAMUT_MAP),
    ] {
        assert_glsl_constant(TONEMAP_GLSL, name, &[f64::from(bits)]);
    }
}

/// The YUV rows (CP-M5b-1's J-2532): 1–6 the 8-bit (bt601, bt709, bt2020) × (limited,
/// full), 7–12 the same order in 10 bits; the identity has none.
#[test]
fn the_yuv_rows_run_from_one_to_twelve_in_the_tables_order() {
    let rows: Vec<i32> = yuv_rows()
        .map(|(model, depth)| yuv_row(model, depth).unwrap())
        .collect();
    assert_eq!(rows, (1..=12).collect::<Vec<_>>());
    use koke_color::ycbcr::{YcbcrCoefficients as C, YcbcrRange as R};
    assert_eq!(
        yuv_row(YcbcrModel::new(C::Bt601, R::Limited), CodeDepth::Bits8),
        Some(1)
    );
    assert_eq!(
        yuv_row(YcbcrModel::new(C::Bt709, R::Limited), CodeDepth::Bits8),
        Some(3)
    );
    assert_eq!(
        yuv_row(YcbcrModel::new(C::Bt709, R::Full), CodeDepth::Bits10),
        Some(10)
    );
    assert_eq!(
        yuv_row(YcbcrModel::new(C::Bt2020, R::Full), CodeDepth::Bits10),
        Some(12)
    );
    assert_eq!(
        yuv_row(YcbcrModel::new(C::Identity, R::Full), CodeDepth::Bits8),
        None
    );
}

/// A YCbCr decode pushes its row and the chroma coordinates of its location on the texture
/// (koke-color's `chroma_uv`), turned over with the rows of a bottom-up texture.
#[test]
fn a_yuv_decode_pushes_its_row_and_chroma_coordinates() {
    use koke_color::ycbcr::{YcbcrCoefficients as C, YcbcrRange as R};
    let nv12 = |location| {
        decode_of(
            None,
            Representation {
                ycbcr: Some(YcbcrModel::new(C::Bt2020, R::Full)),
                chroma_location: Some(location),
                ..Default::default()
            },
            BufferFormat::Ycbcr420(CodeDepth::Bits8),
        )
    };
    let size = Size::new(1920, 1080).unwrap();
    for location in ChromaLocation::ALL {
        let color = TextureColor::decoded(nv12(location), None);
        let push = DecodePush::new(&color, size, false, 0).unwrap();
        assert_eq!(push.yuv, 6, "bt2020 full, 8 bits");
        let uv = location.chroma_uv(1920.try_into().unwrap(), 1080.try_into().unwrap());
        let expected = [uv.scale[0], uv.scale[1], uv.offset[0], uv.offset[1]].map(|v| v as f32);
        assert_eq!(push.chroma, expected, "{location:?}");
        let flipped = DecodePush::new(&color, size, true, 0).unwrap();
        assert_eq!(flipped.chroma[..3], expected[..3]);
        assert_eq!(
            flipped.chroma[3],
            (1.0 - uv.scale[1] - uv.offset[1]) as f32,
            "{location:?}"
        );
    }
    let p010 = decode_of(
        None,
        Representation::default(),
        BufferFormat::Ycbcr420(CodeDepth::Bits10),
    );
    let push = DecodePush::new(&TextureColor::decoded(p010, None), size, false, 0).unwrap();
    assert_eq!(
        push.yuv, 9,
        "untagged YCbCr is bt709 limited (ADR-029 decision 21), 10 bits"
    );
}

/// A value past f32 draws nothing rather than infinity: PQ's scale under a reference white
/// a hair above its black.
#[test]
fn a_decode_past_f32_has_no_push() {
    let tiny = rgb(description(
        Tf::St2084Pq,
        NamedPrimaries::Bt2020,
        Some([0.0, 1e-36, 1e-36]),
    ));
    assert!(!(tiny.scale() as f32).is_finite(), "{}", tiny.scale());
    assert_eq!(
        DecodePush::new(&TextureColor::decoded(tiny, None), texture(), false, 0),
        None
    );
}

/// The numbers of the GLSL constant `name` in `source`, in order: every token between its
/// `=` and `;` that parses as a number (type names and brackets are skipped).
fn glsl_constant(source: &str, name: &str) -> Vec<f64> {
    let start = source
        .match_indices("const ")
        .map(|(at, _)| at)
        .find(|&at| {
            let declared = source[at..].split(['=', '\n']).next().unwrap_or_default();
            declared
                .split_whitespace()
                .nth(2)
                .map(|n| n.split('[').next())
                == Some(Some(name))
        })
        .unwrap_or_else(|| panic!("no constant {name}"));
    let body = &source[start..];
    let body = &body[body.find('=').unwrap() + 1..body.find(';').unwrap()];
    body.split(|c: char| c == '(' || c == ')' || c == ',' || c.is_whitespace())
        .filter(|t| !t.is_empty() && !t.starts_with(|c: char| c.is_ascii_alphabetic()))
        .map(|t| {
            t.trim_end_matches('u')
                .parse::<f64>()
                .unwrap_or_else(|e| panic!("{name}: {t}: {e}"))
        })
        .collect()
}

/// `values` as the GLSL lines of a `vec3` array, for a failure's message.
fn glsl_vec3s(values: &[f64]) -> String {
    let number = |v: f64| {
        let s = format!("{}", v as f32);
        if s.contains('.') || s.contains('e') {
            s
        } else {
            format!("{s}.0")
        }
    };
    values
        .chunks(3)
        .map(|c| {
            format!(
                "    vec3({}, {}, {})",
                number(c[0]),
                number(c[1]),
                number(c[2])
            )
        })
        .collect::<Vec<_>>()
        .join(",\n")
}

fn assert_glsl_constant(source: &str, name: &str, expected: &[f64]) {
    let got = glsl_constant(source, name);
    let same = got.len() == expected.len()
        && got
            .iter()
            .zip(expected)
            .all(|(g, e)| *g as f32 == *e as f32);
    assert!(
        same,
        "{name} differs from koke-color's; it is\n{}",
        glsl_vec3s(expected)
    );
}

const DECODE_GLSL: &str = include_str!("../../../shaders/decode.glsl");
const TONEMAP_GLSL: &str = include_str!("../../../shaders/tonemap.glsl");
const ENCODE_FRAG: &str = include_str!("../../../shaders/encode.frag");

/// The YUV table of decode.glsl is koke-color's `YcbcrModel::decode` of each row's model
/// and depth; the 10-bit rows take P010's R16 samples (`P010View::R16`), so the
/// correction 65535 / 65472 is folded into their matrix (CP-M5b-1's J-2531, J-2532).
#[test]
fn the_shaders_yuv_table_is_koke_colors() {
    let (mut rows, mut offsets) = (Vec::new(), Vec::new());
    for (model, depth) in yuv_rows() {
        let affine = model.decode(depth);
        let correction = match depth {
            CodeDepth::Bits8 => 1.0,
            CodeDepth::Bits10 => P010View::R16.signal(1.0),
        };
        for row in affine.matrix.0 {
            rows.extend(row.map(|v| v * correction));
        }
        offsets.extend(affine.offset);
    }
    assert_glsl_constant(DECODE_GLSL, "YUV_ROWS", &rows);
    assert_glsl_constant(DECODE_GLSL, "YUV_OFFSET", &offsets);
}

/// The luminance row (Y of CIE XYZ, white at 1) of `p` by SMPTE RP 177.
fn luminance_row(p: &Primaries) -> [f64; 3] {
    let xyz = |[x, y]: [f64; 2]| [x / y, 1.0, (1.0 - x - y) / y];
    let [r, g, b] = [p.red(), p.green(), p.blue()].map(xyz);
    let m = koke_color::Mat3([[r[0], g[0], b[0]], [r[1], g[1], b[1]], [r[2], g[2], b[2]]]);
    let s = m.inverse().unwrap().apply(xyz(p.white()));
    [s[0], s[1], s[2]]
}

/// tonemap.glsl's matrices and luminance rows are koke-color's (its `bt709_bt2020` and the
/// gamut map's `luminance_row`), and each luminance row is the middle row of its RGB to XYZ
/// matrix: BT.709's [0.2126, 0.7152, 0.0722] to four places.
#[test]
fn the_shaders_gamut_constants_are_koke_colors() {
    let to_2020 = rgb_to_rgb(&Primaries::BT709, &Primaries::BT2020).unwrap();
    let to_709 = rgb_to_rgb(&Primaries::BT2020, &Primaries::BT709).unwrap();
    assert_glsl_constant(TONEMAP_GLSL, "BT709_TO_BT2020", to_2020.0.as_flattened());
    assert_glsl_constant(TONEMAP_GLSL, "BT2020_TO_BT709", to_709.0.as_flattened());
    let y709 = luminance_row(&Primaries::BT709);
    for (got, want) in y709.iter().zip([0.2126, 0.7152, 0.0722]) {
        assert!((got - want).abs() < 5e-5, "{y709:?}");
    }
    assert_glsl_constant(TONEMAP_GLSL, "BT709_LUMINANCE", &y709);
    assert_glsl_constant(
        TONEMAP_GLSL,
        "BT2020_LUMINANCE",
        &luminance_row(&Primaries::BT2020),
    );
    // The gamut map keeps Y: a color mapped into BT.709 has the luminance of the row.
    let mapped = TargetGamut::Bt709.map_into([1.4, 0.2, -0.1], 1.0);
    let y = |c: [f64; 3]| (0..3).map(|i| y709[i] * c[i]).sum::<f64>();
    assert!(
        (y(mapped) - y([1.4, 0.2, -0.1])).abs() < 1e-12,
        "{mapped:?}"
    );
}

mod draws {
    //! Which pipeline, push and sources a color draw plans: the fixed variants for decoded or
    //! adapted textures, M1a–M4's own for blend-space ones, nothing for a YCbCr decode
    //! outside [`DrawOp::TextureYuv`].

    use koke_geom::{Framebuffer, Point, Rect, Transform};
    use koke_gpu::{Blend, Filter as GpuFilter, Geometry};

    use super::*;
    use crate::backdrop::BackdropKey;
    use crate::ops::{
        CornerRadii, CrossfadeDraw, DrawOp, Filter, MeshDraw, MeshSurface, PlaneDraw, PlanePlace,
        Premultiplied, Sampling, TextureDraw,
    };
    use crate::plan::{Draw, Ndc, PipelineKind, SceneDraws, Source};

    fn scene() -> Size<i32, Framebuffer> {
        Size::new(200, 100).unwrap()
    }

    fn draws(op: DrawOp<u32>) -> Vec<Draw> {
        let draws = SceneDraws {
            target: Ndc::new(scene()),
            full: Rect::from_size(scene()),
            drawable: |_: &BackdropKey| None,
            texture_size: |_: &u32| Size::new(20, 10).unwrap(),
            opaque: true,
            users: false,
        };
        draws.of(std::slice::from_ref(&op), 0)
    }

    fn rect(l: i32, t: i32, r: i32, b: i32) -> Rect<i32, Framebuffer> {
        Rect::from_edges(l, t, r, b).unwrap()
    }

    fn sampling() -> Sampling {
        Sampling {
            src: Rect::from_edges(0.0, 0.0, 20.0, 10.0).unwrap(),
            uv_transform: Transform::Normal,
            y_invert: false,
        }
    }

    fn texture_draw(color: TextureColor) -> TextureDraw {
        TextureDraw {
            src: sampling().src,
            dst: Rect::new(Point::new(10, 20), Size::new(40, 20).unwrap()).unwrap(),
            uv_transform: Transform::Normal,
            y_invert: false,
            alpha: 0.5,
            filter: Filter::Nearest,
            color,
            added_rows: 0,
        }
    }

    fn texture(color: TextureColor, blend: bool) -> DrawOp<u32> {
        DrawOp::Texture {
            tex: 4,
            draw: texture_draw(color),
            damage: vec![rect(0, 0, 200, 100)],
            blend,
        }
    }

    fn pq() -> SurfaceDecode {
        rgb(description(Tf::St2084Pq, NamedPrimaries::Bt2020, None))
    }

    fn nv12() -> SurfaceDecode {
        decode_of(
            None,
            Representation::default(),
            BufferFormat::Ycbcr420(CodeDepth::Bits8),
        )
    }

    fn curve() -> OutputAdapt {
        OutputAdapt::for_window(AdaptTarget::sdr(), [&pq()])
    }

    fn one(draws: Vec<Draw>) -> Draw {
        let [draw] = &draws[..] else {
            panic!("one draw: {draws:?}");
        };
        draw.clone()
    }

    const NEAREST: Source = Source::OpTexture {
        op: 0,
        filter: GpuFilter::Nearest,
    };

    /// Blend-space samples (no decode or the identity's, no adaptation or one that does
    /// nothing) are drawn by texture.frag as before.
    #[test]
    fn a_blend_space_texture_is_drawn_as_before() {
        let identity = rgb(description(Tf::Gamma22, NamedPrimaries::Srgb, None));
        let nothing = OutputAdapt::for_window(AdaptTarget::sdr(), [&identity]);
        for color in [
            TextureColor::BLEND_SPACE,
            TextureColor::decoded(identity, Some(nothing)),
            TextureColor::adapted(nothing),
        ] {
            let draw = one(draws(texture(color, true)));
            assert_eq!(draw.pipeline, PipelineKind::TextureOver, "{color:?}");
            assert!(matches!(draw.push, Push::Quad(_)), "{color:?}");
            assert_eq!((draw.source, draw.second), (Some(NEAREST), None));
        }
    }

    /// A decoded texture is drawn by texture_color.frag with its decode after the quad, the
    /// texture bound to both bindings; written or blended as it says.
    #[test]
    fn a_decoded_texture_is_drawn_by_texture_color() {
        let color = TextureColor::decoded(pq(), Some(curve()));
        for (blend, kind) in [
            (true, PipelineKind::TextureColorOver),
            (false, PipelineKind::TextureColorReplace),
        ] {
            let draw = one(draws(texture(color, blend)));
            assert_eq!(draw.pipeline, kind);
            let plain = one(draws(texture(TextureColor::BLEND_SPACE, blend)));
            let Push::Quad(quad) = plain.push else {
                panic!("{plain:?}");
            };
            let decode = DecodePush::new(&color, Size::new(20, 10).unwrap(), false, 0).unwrap();
            assert_eq!(draw.push, Push::TextureColor { quad, decode });
            assert_eq!((draw.source, draw.second), (Some(NEAREST), Some(NEAREST)));
            assert_eq!(draw.scissor, plain.scissor);
        }
        assert_eq!(
            PipelineKind::TextureColorOver.blend(),
            Blend::PremultipliedOver
        );
        assert_eq!(PipelineKind::TextureColorReplace.blend(), Blend::Replace);
        assert_eq!(PipelineKind::TextureColorOver.geometry(), Geometry::Quad);
        assert_eq!(
            PipelineKind::TextureColorOver.vertex_spirv(),
            PipelineKind::TextureOver.vertex_spirv()
        );
        assert_eq!(
            PipelineKind::TextureColorOver.fragment_spirv(),
            PipelineKind::TextureColorReplace.fragment_spirv()
        );
    }

    /// A layer of decoded surfaces is adapted by texture_color.frag with the identity's
    /// decode.
    #[test]
    fn an_adapted_layer_is_drawn_by_texture_color() {
        let draw = one(draws(texture(TextureColor::adapted(curve()), true)));
        assert_eq!(draw.pipeline, PipelineKind::TextureColorOver);
        let Push::TextureColor { decode, .. } = draw.push else {
            panic!("{draw:?}");
        };
        assert_eq!((decode.tf, decode.yuv, decode.levels[0]), (0, 0, 1.0));
        assert_eq!(decode.flags as u32, flags::CURVE | flags::GAMUT_MAP);
    }

    /// A YCbCr decode draws only as a YCbCr texture: binding 0 its Y plane with the draw's
    /// filter, binding 1 its CbCr plane bilinearly; a YCbCr texture without one draws
    /// nothing.
    #[test]
    fn a_ycbcr_decode_draws_only_as_a_ycbcr_texture() {
        let yuv = TextureColor::decoded(nv12(), None);
        assert!(
            draws(texture(yuv, true)).is_empty(),
            "a texture of one plane"
        );
        let op = |color, blend| DrawOp::TextureYuv {
            tex: 4,
            draw: texture_draw(color),
            damage: vec![rect(0, 0, 200, 100)],
            blend,
        };
        let draw = one(draws(op(yuv, false)));
        assert_eq!(draw.pipeline, PipelineKind::TextureColorReplace);
        assert_eq!(draw.source, Some(NEAREST));
        assert_eq!(draw.second, Some(Source::OpChroma { op: 0 }));
        let Push::TextureColor { decode, .. } = draw.push else {
            panic!("{draw:?}");
        };
        assert_eq!(decode.yuv, 3, "untagged NV12 is bt709 limited");
        assert_eq!(draw.scissor, rect(10, 20, 50, 40));
        for color in [TextureColor::BLEND_SPACE, TextureColor::decoded(pq(), None)] {
            assert!(draws(op(color, true)).is_empty(), "{color:?}");
        }
        let ops = [op(yuv, true), texture(TextureColor::BLEND_SPACE, true)];
        assert_eq!(ops[0].textures().collect::<Vec<_>>(), [&4]);
        assert_eq!(ops[0].damage(), [rect(0, 0, 200, 100)]);
    }

    /// CXM4-1: an odd y-inverted 4:2:0 picture (853 x 3 in an image of 854 x 4, its src moved
    /// down by the added row): each picture row samples its own chroma, as koke-color sites the
    /// chroma on the picture (its plane of 2 rows, stored bottom-up as a whole), not half a
    /// chroma row off.
    #[test]
    fn an_odd_y_inverted_picture_samples_its_own_chroma_rows() {
        let (picture, image) = (Size::new(853, 3).unwrap(), Size::new(854, 4).unwrap());
        for (dst_h, filter) in [(3, Filter::Nearest), (9, Filter::Linear)] {
            let draw = TextureDraw {
                dst: Rect::new(Point::new(0, 0), Size::new(853, dst_h).unwrap()).unwrap(),
                src: Rect::from_edges(0.0, 0.0, 853.0, 3.0).unwrap(),
                y_invert: true,
                filter,
                ..texture_draw(TextureColor::decoded(nv12(), None))
            }
            .within_picture(picture, image);
            let op = DrawOp::TextureYuv {
                tex: 4,
                draw,
                damage: vec![rect(0, 0, 853, dst_h)],
                blend: false,
            };
            let scene = Size::new(1000, 100).unwrap();
            let draws = SceneDraws {
                target: Ndc::new(scene),
                full: Rect::from_size(scene),
                drawable: |_: &BackdropKey| None,
                texture_size: |_: &u32| image,
                opaque: true,
                users: false,
            };
            let Push::TextureColor { quad, decode } =
                one(draws.of(std::slice::from_ref(&op), 0)).push
            else {
                panic!("a decoded draw");
            };
            let location = nv12().ycbcr().unwrap().chroma_location;
            let side = |v| std::num::NonZeroU32::new(v).unwrap();
            let on_picture = location.chroma_uv(side(853), side(3));
            for t in [0.1, 0.5, 0.9] {
                let luma_v = f64::from(quad.uv_origin[1]) + t * f64::from(quad.uv_t[1]);
                // The picture row the luma reads: its 3 rows are the image's top ones, stored
                // bottom-up (stored v = (3 − y) / 4).
                let y_b = 3.0 - 4.0 * luma_v;
                let chroma_v = f64::from(decode.chroma[1]) * luma_v + f64::from(decode.chroma[3]);
                let expected = 1.0 - (on_picture.scale[1] * y_b / 3.0 + on_picture.offset[1]);
                assert!(
                    (chroma_v - expected).abs() < 1e-5,
                    "{dst_h} rows at {t}: picture row {y_b}: {chroma_v} for {expected}"
                );
            }
        }
    }

    fn plane(color: TextureColor) -> DrawOp<u32> {
        DrawOp::Plane {
            tex: 2,
            draw: PlaneDraw {
                sampling: sampling(),
                place: PlanePlace::at(Rect::from_edges(10.0, 20.0, 50.0, 30.0).unwrap()),
                tint: Premultiplied([0.5; 4]),
                filter: Filter::Linear,
                color,
            },
            damage: vec![rect(0, 0, 200, 100)],
        }
    }

    /// A plane of a decoded texture is drawn by plane_color.frag (plane.frag stays mesh.vert's
    /// stage); of a YCbCr one, not at all.
    #[test]
    fn a_decoded_plane_is_drawn_by_plane_color() {
        let color = TextureColor::decoded(pq(), Some(curve()));
        let draw = one(draws(plane(color)));
        let plain = one(draws(plane(TextureColor::BLEND_SPACE)));
        assert_eq!(plain.pipeline, PipelineKind::Plane);
        assert_eq!(draw.pipeline, PipelineKind::PlaneColor);
        let Push::Plane(plane_push) = plain.push else {
            panic!("{plain:?}");
        };
        let decode = DecodePush::new(&color, Size::new(20, 10).unwrap(), false, 0).unwrap();
        assert_eq!(
            draw.push,
            Push::PlaneColor {
                plane: plane_push,
                decode
            }
        );
        assert_eq!((draw.source, draw.second), (plain.source, None));
        assert_eq!(draw.scissor, plain.scissor);
        assert!(draws(plane(TextureColor::decoded(nv12(), None))).is_empty());
        assert_eq!(
            PipelineKind::PlaneColor.vertex_spirv(),
            PipelineKind::Plane.vertex_spirv()
        );
        assert_ne!(
            PipelineKind::PlaneColor.fragment_spirv(),
            PipelineKind::Plane.fragment_spirv()
        );
    }

    /// A crossfade or a mesh that adapts is drawn by crossfade_adapt.frag or mesh_adapt.frag
    /// with the adaptation after its block; without one (or one that does nothing) as
    /// before.
    #[test]
    fn an_adapting_crossfade_and_mesh_use_the_adapt_variants() {
        let identity = rgb(description(Tf::Gamma22, NamedPrimaries::Srgb, None));
        let nothing = OutputAdapt::for_window(AdaptTarget::sdr(), [&identity]);
        let crossfade = |adapt| DrawOp::Crossfade {
            old: 1,
            new: 2,
            draw: CrossfadeDraw {
                old: sampling(),
                new: sampling(),
                place: PlanePlace::at(Rect::from_edges(10.0, 20.0, 50.0, 30.0).unwrap()),
                t: 0.5,
                tint: Premultiplied([1.0; 4]),
                filter: Filter::Linear,
                adapt,
            },
            damage: vec![rect(0, 0, 200, 100)],
        };
        let plain = one(draws(crossfade(None)));
        assert_eq!(one(draws(crossfade(Some(nothing)))), plain);
        let adapted = one(draws(crossfade(Some(curve()))));
        assert_eq!(adapted.pipeline, PipelineKind::CrossfadeAdapt);
        let Push::Crossfade(crossfade_push) = plain.push else {
            panic!("{plain:?}");
        };
        assert_eq!(
            adapted.push,
            Push::CrossfadeAdapt {
                crossfade: crossfade_push,
                adapt: AdaptPush::new(Some(&curve())),
            }
        );
        assert_eq!(
            (adapted.source, adapted.second),
            (plain.source, plain.second)
        );

        let mesh = |adapt| DrawOp::Mesh {
            tex: 3,
            draw: MeshDraw {
                sampling: sampling(),
                surface: MeshSurface::flat(Rect::from_edges(10.0, 20.0, 50.0, 30.0).unwrap()),
                size: Size::new(40.0, 10.0).unwrap(),
                radii: CornerRadii::SQUARE,
                tint: Premultiplied([1.0; 4]),
                filter: Filter::Linear,
                adapt,
            },
            damage: vec![rect(0, 0, 200, 100)],
        };
        let plain = one(draws(mesh(None)));
        assert_eq!(one(draws(mesh(Some(nothing)))), plain);
        let adapted = one(draws(mesh(Some(curve()))));
        assert_eq!(adapted.pipeline, PipelineKind::MeshAdapt);
        let Push::Mesh(mesh_push) = plain.push else {
            panic!("{plain:?}");
        };
        assert_eq!(
            adapted.push,
            Push::MeshAdapt {
                mesh: mesh_push,
                adapt: AdaptPush::new(Some(&curve())),
            }
        );
        assert_eq!(
            PipelineKind::MeshAdapt.geometry(),
            PipelineKind::Mesh.geometry()
        );
        assert_eq!(
            PipelineKind::MeshAdapt.vertex_spirv(),
            PipelineKind::Mesh.vertex_spirv()
        );
        assert_eq!(
            PipelineKind::CrossfadeAdapt.vertex_spirv(),
            PipelineKind::Crossfade.vertex_spirv()
        );
    }

    /// G4-4 (cp-m6-3-review, (a)): a texture or a plane that decodes or adapts its samples
    /// mixes by its blend mode as a blend-space one does: its color variant's shaders with
    /// the mode's blending, the same push and sources; none is dropped.
    #[test]
    fn decoded_textures_and_planes_mix_by_their_blend_mode() {
        use crate::ops::BlendMode;
        use crate::plan::{BlendBase, BlendPass};

        let color = TextureColor::decoded(pq(), Some(curve()));
        let blended = |op: DrawOp<u32>, blend| DrawOp::Blended {
            blend,
            op: Box::new(op),
        };
        let cases = [
            (texture(color, true), BlendBase::TextureColor),
            (plane(color), BlendBase::PlaneColor),
        ];
        for (op, base) in cases {
            let over = one(draws(op.clone()));
            assert_eq!(over.pipeline, base.over(), "{base:?}");
            for (blend, passes) in [
                (BlendMode::Add, &[BlendPass::Add][..]),
                (BlendMode::Screen, &[BlendPass::Screen]),
                (BlendMode::Multiply, &[BlendPass::MultiplyProduct]),
            ] {
                let mixed = draws(blended(op.clone(), blend));
                let pipelines: Vec<PipelineKind> = mixed.iter().map(|d| d.pipeline).collect();
                let expected: Vec<PipelineKind> = passes
                    .iter()
                    .map(|&pass| PipelineKind::Blended { base, pass })
                    .collect();
                assert_eq!(pipelines, expected, "{base:?} {blend:?}");
                for draw in &mixed {
                    assert_eq!(
                        (draw.push, draw.source, draw.second, draw.scissor),
                        (over.push, over.source, over.second, over.scissor),
                        "{base:?} {blend:?}"
                    );
                }
            }
        }
    }
}
