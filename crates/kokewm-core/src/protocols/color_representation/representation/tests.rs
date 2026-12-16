// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 (m5b-plan Q5, m5b-tables 2.5 and 2.6): the table of pixel formats × coefficients and
//! range × chroma location and the commit's `pixel_format` check, with the three sets mpv is
//! inferred to send (J-2545); the defaults of what is unset.

use koke_color::ycbcr::{ChromaLocation, YcbcrCoefficients, YcbcrModel, YcbcrRange};
use smithay::backend::allocator::Fourcc;

use super::{
    AlphaMode, ColorRepresentation, DEFAULT_CHROMA_LOCATION, DEFAULT_YCBCR, Incompatibility,
    PixelFamily,
};

const fn model(coefficients: YcbcrCoefficients, range: YcbcrRange) -> Option<YcbcrModel> {
    Some(YcbcrModel::new(coefficients, range))
}

/// The pairs kokeWM offers (m5b-tables 2.5), and none.
const PAIRS: [Option<YcbcrModel>; 8] = {
    use YcbcrCoefficients as C;
    use YcbcrRange as R;
    [
        None,
        model(C::Identity, R::Full),
        model(C::Bt601, R::Full),
        model(C::Bt601, R::Limited),
        model(C::Bt709, R::Full),
        model(C::Bt709, R::Limited),
        model(C::Bt2020, R::Full),
        model(C::Bt2020, R::Limited),
    ]
};

/// Formats of each family, with the family m5b-tables 2.5 puts them in.
const FORMATS: [(Fourcc, PixelFamily); 12] = [
    (Fourcc::Xrgb8888, PixelFamily::Rgb),
    (Fourcc::Argb8888, PixelFamily::Rgb),
    (Fourcc::Xbgr8888, PixelFamily::Rgb),
    (Fourcc::Xrgb2101010, PixelFamily::Rgb),
    (Fourcc::Abgr16161616f, PixelFamily::Rgb),
    (Fourcc::R8, PixelFamily::Rgb),
    (Fourcc::Nv12, PixelFamily::Ycbcr420),
    (Fourcc::P010, PixelFamily::Ycbcr420),
    (Fourcc::Yuv420, PixelFamily::Ycbcr420),
    (Fourcc::Yuyv, PixelFamily::YcbcrOther),
    (Fourcc::Nv16, PixelFamily::YcbcrOther),
    (Fourcc::Nv24, PixelFamily::YcbcrOther),
];

fn representation(
    ycbcr: Option<YcbcrModel>,
    chroma_location: Option<ChromaLocation>,
) -> ColorRepresentation {
    ColorRepresentation {
        alpha_mode: None,
        ycbcr,
        chroma_location,
    }
}

#[test]
fn formats_are_of_their_family() {
    for (format, family) in FORMATS {
        assert_eq!(PixelFamily::of(format), family, "{format:?}");
    }
}

/// A hand row: a format, the coefficients and range, the chroma location, and the check.
type Row = (
    Fourcc,
    Option<YcbcrModel>,
    Option<ChromaLocation>,
    Result<(), Incompatibility>,
);

/// The hand rows of the table: one per way to fit or not.
#[test]
fn the_hand_rows_of_the_table() {
    use Incompatibility as I;
    use YcbcrCoefficients as C;
    use YcbcrRange as R;
    let rows: [Row; 14] = [
        (Fourcc::Xrgb8888, None, None, Ok(())),
        (Fourcc::Xrgb8888, model(C::Identity, R::Full), None, Ok(())),
        (
            Fourcc::Xrgb8888,
            model(C::Bt709, R::Limited),
            None,
            Err(I::RgbWithYcbcrMatrix),
        ),
        (
            Fourcc::Argb8888,
            None,
            Some(ChromaLocation::Type2),
            Err(I::ChromaLocationWithout420),
        ),
        (
            Fourcc::Abgr16161616f,
            model(C::Bt2020, R::Full),
            None,
            Err(I::RgbWithYcbcrMatrix),
        ),
        (Fourcc::Nv12, None, None, Ok(())),
        (Fourcc::Nv12, model(C::Bt601, R::Full), None, Ok(())),
        (
            Fourcc::Nv12,
            model(C::Identity, R::Full),
            None,
            Err(I::YcbcrWithIdentity),
        ),
        (Fourcc::Nv12, None, Some(ChromaLocation::Type5), Ok(())),
        (
            Fourcc::P010,
            model(C::Bt2020, R::Limited),
            Some(ChromaLocation::Type1),
            Ok(()),
        ),
        (Fourcc::Yuyv, model(C::Bt709, R::Limited), None, Ok(())),
        (
            Fourcc::Yuyv,
            model(C::Bt709, R::Limited),
            Some(ChromaLocation::Type0),
            Err(I::ChromaLocationWithout420),
        ),
        (
            Fourcc::Nv24,
            model(C::Identity, R::Full),
            None,
            Err(I::YcbcrWithIdentity),
        ),
        // The matrix is checked before the chroma location.
        (
            Fourcc::Xrgb8888,
            model(C::Bt709, R::Full),
            Some(ChromaLocation::Type0),
            Err(I::RgbWithYcbcrMatrix),
        ),
    ];
    for (format, ycbcr, chroma, fits) in rows {
        assert_eq!(
            representation(ycbcr, chroma).fits(PixelFamily::of(format)),
            fits,
            "{format:?} {ycbcr:?} {chroma:?}"
        );
    }
}

/// Every format × pair × chroma location of the table, against the XML's words: the
/// identity fits the RGB family, every other matrix the YCbCr family (CR:191-275), a chroma
/// location 4:2:0 YCbCr only (CR:277-281, :419-424); the alpha mode fits every format.
#[test]
fn every_combination_fits_as_the_xml_says() {
    let chromas: Vec<Option<ChromaLocation>> = std::iter::once(None)
        .chain(ChromaLocation::ALL.map(Some))
        .collect();
    let alphas = [
        None,
        Some(AlphaMode::PremultipliedElectrical),
        Some(AlphaMode::PremultipliedOptical),
        Some(AlphaMode::Straight),
    ];
    let mut rows = 0;
    for (format, family) in FORMATS {
        for ycbcr in PAIRS {
            for &chroma in &chromas {
                for alpha_mode in alphas {
                    let rgb = family == PixelFamily::Rgb;
                    let matrix_fits = ycbcr
                        .is_none_or(|m| (m.coefficients == YcbcrCoefficients::Identity) == rgb);
                    let chroma_fits = chroma.is_none() || family == PixelFamily::Ycbcr420;
                    let representation = ColorRepresentation {
                        alpha_mode,
                        ycbcr,
                        chroma_location: chroma,
                    };
                    assert_eq!(
                        representation.fits(family).is_ok(),
                        matrix_fits && chroma_fits,
                        "{format:?} {ycbcr:?} {chroma:?} {alpha_mode:?}"
                    );
                    rows += 1;
                }
            }
        }
    }
    assert_eq!(rows, 12 * 8 * 7 * 4);
}

/// J-2545: what mpv's dmabuf-wayland is inferred to send for H.264 (BT.709, limited, type 0),
/// HEVC 10 (BT.2020, limited, type 2) and AV1 (BT.2020, limited, no location: type 0) fits
/// its buffers and decodes so. The wire records (`ext_mpv_vaapi_dmabuf`, s10-yuv) check it.
#[test]
fn the_three_sets_mpv_is_inferred_to_send_fit_and_decode() {
    use YcbcrCoefficients as C;
    use YcbcrRange as R;
    let sets = [
        (
            Fourcc::Nv12,
            model(C::Bt709, R::Limited),
            Some(ChromaLocation::Type0),
            ChromaLocation::Type0,
        ),
        (
            Fourcc::P010,
            model(C::Bt2020, R::Limited),
            Some(ChromaLocation::Type2),
            ChromaLocation::Type2,
        ),
        (
            Fourcc::P010,
            model(C::Bt2020, R::Limited),
            None,
            ChromaLocation::Type0,
        ),
    ];
    for (format, ycbcr, chroma, decoded_chroma) in sets {
        let representation = representation(ycbcr, chroma);
        assert_eq!(representation.fits(PixelFamily::of(format)), Ok(()));
        assert_eq!(Some(representation.ycbcr()), ycbcr);
        assert_eq!(representation.chroma_location(), decoded_chroma);
        assert_eq!(
            representation.alpha_mode(),
            AlphaMode::PremultipliedElectrical
        );
    }
}

/// m5b-tables 2.6: unset, YCbCr decodes as BT.709 limited with chroma at type 0, and alpha is
/// premultiplied in electrical values.
#[test]
fn unset_values_take_the_defaults() {
    let unset = ColorRepresentation::default();
    assert!(unset.is_unset());
    assert_eq!(
        DEFAULT_YCBCR,
        YcbcrModel::new(YcbcrCoefficients::Bt709, YcbcrRange::Limited)
    );
    assert_eq!(DEFAULT_CHROMA_LOCATION, ChromaLocation::Type0);
    assert_eq!(unset.ycbcr(), DEFAULT_YCBCR);
    assert_eq!(unset.chroma_location(), DEFAULT_CHROMA_LOCATION);
    assert_eq!(unset.alpha_mode(), AlphaMode::PremultipliedElectrical);

    let straight = ColorRepresentation {
        alpha_mode: Some(AlphaMode::Straight),
        ..ColorRepresentation::default()
    };
    assert!(!straight.is_unset());
    assert_eq!(straight.alpha_mode(), AlphaMode::Straight);
    assert_eq!(straight.ycbcr(), DEFAULT_YCBCR);
}

/// What koke-color decodes (`SurfaceDecode::from_state`): the values as set, unset ones
/// unset, an unset alpha mode premultiplied in electrical values.
#[test]
fn the_values_decode_as_set() {
    use koke_color::AlphaMode as Decoded;

    let modes = [
        (None, Decoded::PremultipliedElectrical),
        (
            Some(AlphaMode::PremultipliedElectrical),
            Decoded::PremultipliedElectrical,
        ),
        (
            Some(AlphaMode::PremultipliedOptical),
            Decoded::PremultipliedOptical,
        ),
        (Some(AlphaMode::Straight), Decoded::Straight),
    ];
    for (alpha_mode, alpha) in modes {
        for ycbcr in PAIRS {
            for chroma_location in [
                None,
                Some(ChromaLocation::Type0),
                Some(ChromaLocation::Type5),
            ] {
                let set = ColorRepresentation {
                    alpha_mode,
                    ycbcr,
                    chroma_location,
                };
                assert_eq!(
                    set.decoded(),
                    koke_color::Representation {
                        alpha,
                        ycbcr,
                        chroma_location,
                    },
                    "{set:?}"
                );
            }
        }
    }
}

/// The defaults of what is unset are what koke-color decodes unset YCbCr with.
#[test]
fn the_defaults_are_the_decodes() {
    use koke_color::ycbcr::CodeDepth;
    use koke_color::{BufferFormat, SurfaceColorState, SurfaceDecode};

    let decode = SurfaceDecode::from_state(&SurfaceColorState {
        description: None,
        representation: ColorRepresentation::default().decoded(),
        format: BufferFormat::Ycbcr420(CodeDepth::Bits8),
    })
    .expect("a decode");
    let ycbcr = decode.ycbcr().expect("YCbCr");
    assert_eq!(ycbcr.model, DEFAULT_YCBCR);
    assert_eq!(ycbcr.chroma_location, DEFAULT_CHROMA_LOCATION);
}

/// m5b-plan W5 (ADR-029 decisions 27 and 28): koke-color reads the alpha mode with its
/// default and the coefficients and the chroma location only as set, so that what the client
/// left unset is no metadata that keeps a buffer off the planes.
#[test]
fn koke_color_reads_the_set_values() {
    use koke_color::{AlphaMode as K, Representation};
    let unset: Representation = ColorRepresentation::default().decoded();
    assert_eq!(unset, Representation::default());
    assert!(!unset.has_metadata());
    for (alpha, read) in [
        (
            AlphaMode::PremultipliedElectrical,
            K::PremultipliedElectrical,
        ),
        (AlphaMode::PremultipliedOptical, K::PremultipliedOptical),
        (AlphaMode::Straight, K::Straight),
    ] {
        let set: Representation = ColorRepresentation {
            alpha_mode: Some(alpha),
            ..ColorRepresentation::default()
        }
        .decoded();
        assert_eq!(set.alpha, read, "{alpha:?}");
        assert!(!set.has_metadata(), "{alpha:?}");
    }
    let model = YcbcrModel::new(YcbcrCoefficients::Bt2020, YcbcrRange::Limited);
    let set: Representation = ColorRepresentation {
        ycbcr: Some(model),
        chroma_location: Some(ChromaLocation::Type2),
        ..ColorRepresentation::default()
    }
    .decoded();
    assert_eq!(set.ycbcr, Some(model));
    assert_eq!(set.chroma_location, Some(ChromaLocation::Type2));
    assert_eq!(set.alpha, K::PremultipliedElectrical);
    assert!(set.has_metadata());
}
