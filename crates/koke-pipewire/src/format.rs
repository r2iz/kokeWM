// SPDX-License-Identifier: GPL-3.0-or-later
//! What a stream offers and what its consumer took (m3-plan 3 の 18; ADR-010 decision 13):
//! the formats as DRM fourcc codes with their modifiers in kokeWM's order of preference,
//! turned into PipeWire's format parameters, and the format the consumer picked read back.
//!
//! - Each format with modifiers is offered as dmabufs first, its modifier left to the
//!   producer (`DONT_FIXATE`, the order kept: 4_TILED and LINEAR before the compressed
//!   ones), then every format again as memfd buffers without a modifier, the path every
//!   consumer takes.
//! - An opt-in PQ stream offers XR30 so before any SDR format (its dmabufs, then its
//!   memfds), its colorimetry mandatory in both.
//! - A consumer that took a dmabuf format leaves the modifier a choice; the producer then
//!   fixes it by allocating ([`Negotiated::Fixate`]) and offers that one alone.
//! - The size is the source's, or the consumer's choice within a range ([`SizeRange`]), and
//!   the frame rate variable (0/1), up to the source's refresh (`maxFramerate`).

use std::io::Cursor;

use pipewire::spa;
use spa::param::ParamType;
use spa::param::format::{FormatProperties, MediaSubtype, MediaType};
use spa::param::video::VideoFormat as SpaFormat;
use spa::pod::serialize::PodSerializer;
use spa::pod::{ChoiceValue, Object, Property, PropertyFlags, Value};
use spa::utils::{Choice, ChoiceEnum, ChoiceFlags, Fraction, Id, Rectangle, SpaTypes};

/// DRM's ARGB8888 (`AR24`): PipeWire's BGRA.
pub const ARGB8888: u32 = fourcc(*b"AR24");
/// DRM's XRGB8888 (`XR24`): PipeWire's BGRx.
pub const XRGB8888: u32 = fourcc(*b"XR24");
/// DRM's ABGR8888 (`AB24`): PipeWire's RGBA.
pub const ABGR8888: u32 = fourcc(*b"AB24");
/// DRM's XBGR8888 (`XB24`): PipeWire's RGBx.
pub const XBGR8888: u32 = fourcc(*b"XB24");

/// DRM XR30, carried exclusively as full-range PQ RGB with BT.2020 primaries.
pub const XRGB2101010: u32 = fourcc(*b"XR30");

const PQ_RGB: [(u32, u32); 4] = [
    (
        spa::sys::SPA_FORMAT_VIDEO_colorRange,
        spa::sys::SPA_VIDEO_COLOR_RANGE_0_255,
    ),
    (
        spa::sys::SPA_FORMAT_VIDEO_colorMatrix,
        spa::sys::SPA_VIDEO_COLOR_MATRIX_RGB,
    ),
    (
        spa::sys::SPA_FORMAT_VIDEO_transferFunction,
        spa::sys::SPA_VIDEO_TRANSFER_SMPTE2084,
    ),
    (
        spa::sys::SPA_FORMAT_VIDEO_colorPrimaries,
        spa::sys::SPA_VIDEO_COLOR_PRIMARIES_BT2020,
    ),
];

const FORMATS: [(u32, SpaFormat); 5] = [
    (XRGB2101010, SpaFormat::xRGB_210LE),
    (ARGB8888, SpaFormat::BGRA),
    (XRGB8888, SpaFormat::BGRx),
    (ABGR8888, SpaFormat::RGBA),
    (XBGR8888, SpaFormat::RGBx),
];

/// How many buffers a stream has (ADR-010 decision 11: four per stream), and the fewest it
/// takes.
pub(crate) const BUFFERS: i32 = 4;
const MIN_BUFFERS: i32 = 2;
/// How many damage rectangles a frame tells its consumer at most (more are merged).
pub(crate) const DAMAGE_RECTS: usize = 16;

const fn fourcc(code: [u8; 4]) -> u32 {
    u32::from_le_bytes(code)
}

/// One format a stream offers: a DRM fourcc code and the modifiers of its dmabufs, most
/// wanted first (none: memfd buffers only).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormatOffer {
    /// The DRM fourcc code.
    pub fourcc: u32,
    /// The dmabuf modifiers, in kokeWM's order of preference.
    pub modifiers: Vec<u64>,
}

/// The sizes a consumer may choose of, each way: both ends are among them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SizeRange {
    /// The least width and height, in pixels.
    pub least: (u32, u32),
    /// The most width and height, in pixels.
    pub most: (u32, u32),
}

/// What a stream offers its consumer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamOffer {
    /// The frames' size, in pixels: the source's.
    pub width: u32,
    /// The frames' size, in pixels.
    pub height: u32,
    /// The consumer may choose another size, one of these (a source that takes the size its
    /// consumer wants).
    pub sizes: Option<SizeRange>,
    /// The most frames a second the source shows (its refresh, rounded up).
    pub max_fps: u32,
    /// The formats, most wanted first (XR30 before the SDR ones, wherever it is listed):
    /// memfds, and dmabufs with their listed modifiers when the stream can allocate them.
    pub formats: Vec<FormatOffer>,
    /// The frames tell the cursor as metadata ([`CursorMeta`](crate::CursorMeta)), for a
    /// consumer that draws it itself; their pixels show none, but for a frame whose
    /// producer drew the cursor into them and tells it as the
    /// [transparent](crate::CursorBitmap::transparent) image.
    pub cursor: bool,
}

impl StreamOffer {
    /// Whether frames of `width` x `height` pixels are offered.
    pub fn takes(&self, width: u32, height: u32) -> bool {
        (width, height) == (self.width, self.height)
            || self.sizes.is_some_and(|SizeRange { least, most }| {
                (least.0..=most.0).contains(&width) && (least.1..=most.1).contains(&height)
            })
    }

    /// Whether the offer includes a full-range BT.2020 PQ stream.
    pub fn offers_hdr(&self) -> bool {
        self.formats.iter().any(|f| f.fourcc == XRGB2101010)
    }
}

/// Where a buffer's pixels are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Memory {
    /// A dmabuf of this modifier, which kokeWM's renderer draws into.
    Dmabuf {
        /// Its layout's modifier.
        modifier: u64,
    },
    /// A memfd, which kokeWM writes the frame's rows into (linear, four bytes a pixel).
    Memfd,
}

/// The format a consumer took.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VideoFormat {
    /// The DRM fourcc code.
    pub fourcc: u32,
    /// The frames' size, in pixels.
    pub width: u32,
    /// The frames' size, in pixels.
    pub height: u32,
    /// The most frames a second the consumer takes (numerator, denominator).
    pub max_fps: (u32, u32),
    /// Where the buffers' pixels are.
    pub memory: Memory,
}

impl VideoFormat {
    /// The bytes of a stream's buffers of this format together, at the most: four a pixel (a
    /// tiled dmabuf may have some more).
    #[must_use]
    pub fn buffer_bytes(&self) -> u64 {
        let pixels = u64::from(self.width) * u64::from(self.height);
        pixels.saturating_mul(4 * u64::from(BUFFERS.unsigned_abs()))
    }
}

/// What a consumer's format asks of the producer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Negotiated {
    /// A dmabuf format whose modifier is left to the producer: one of these, in order.
    Fixate {
        format: VideoFormat,
        modifiers: Vec<u64>,
    },
    /// A format that is fixed (its buffers can be made).
    Fixed(VideoFormat),
}

/// PipeWire's name of the DRM format `code`, if a stream carries it.
pub(crate) fn spa_format(code: u32) -> Option<SpaFormat> {
    FORMATS.iter().find(|(c, _)| *c == code).map(|(_, f)| *f)
}

/// The DRM code of PipeWire's format `format`, if a stream carries it.
fn drm_format(format: SpaFormat) -> Option<u32> {
    FORMATS.iter().find(|(_, f)| *f == format).map(|(c, _)| *c)
}

/// The `EnumFormat` parameters of `offer`: an HDR offer's XR30, then the SDR formats, each
/// of the two as dmabufs (if `dmabuf`) before memfds.
pub(crate) fn enum_formats(offer: &StreamOffer, dmabuf: bool) -> Vec<Vec<u8>> {
    let mut pods = Vec::new();
    for hdr in [true, false] {
        let carried = || {
            offer
                .formats
                .iter()
                .filter(move |f| (f.fourcc == XRGB2101010) == hdr)
                .filter_map(|f| Some((f, spa_format(f.fourcc)?)))
        };
        if dmabuf {
            for (f, spa) in carried().filter(|(f, _)| !f.modifiers.is_empty()) {
                pods.push(format_pod(
                    offer,
                    spa,
                    Some(Modifiers::Choice(&f.modifiers)),
                ));
            }
        }
        for (_, spa) in carried() {
            pods.push(format_pod(offer, spa, None));
        }
    }
    pods
}

/// The `EnumFormat` parameters once the producer fixed `format`'s modifier: that dmabuf
/// format alone, then the memfd ones of `offer`. The size taken is the one offered first.
pub(crate) fn fixed_formats(offer: &StreamOffer, format: &VideoFormat) -> Vec<Vec<u8>> {
    let offer = &StreamOffer {
        width: format.width,
        height: format.height,
        ..offer.clone()
    };
    let mut pods = Vec::new();
    if let (Memory::Dmabuf { modifier }, Some(spa)) = (format.memory, spa_format(format.fourcc)) {
        pods.push(format_pod(offer, spa, Some(Modifiers::Fixed(modifier))));
    }
    pods.extend(enum_formats(offer, false));
    pods
}

#[derive(Clone, Copy)]
enum Modifiers<'a> {
    /// Left to the producer, in this order (a producer's; a consumer's: any of these).
    Choice(&'a [u64]),
    Fixed(u64),
}

/// The `EnumFormat` parameters a consumer of `offer`'s formats offers: each format with
/// modifiers as dmabufs (when `dmabuf`; any of its modifiers), then each as memfds; any
/// size (`offer`'s by default).
#[cfg(feature = "testing")]
pub(crate) fn consumer_formats(offer: &StreamOffer, dmabuf: bool) -> Vec<Vec<u8>> {
    enum_formats(offer, dmabuf)
        .into_iter()
        .map(any_size)
        .collect()
}

/// The format `pod` with its size a choice of any size (its own by default).
#[cfg(feature = "testing")]
fn any_size(pod: Vec<u8>) -> Vec<u8> {
    let Ok((_, Value::Object(mut object))) =
        spa::pod::deserialize::PodDeserializer::deserialize_any_from(&pod)
    else {
        return pod;
    };
    for property in &mut object.properties {
        if property.key == FormatProperties::VideoSize.as_raw()
            && let Some((width, height)) = rectangle(&property.value)
        {
            property.value = Value::Choice(ChoiceValue::Rectangle(Choice(
                ChoiceFlags::empty(),
                ChoiceEnum::Range {
                    default: Rectangle { width, height },
                    min: Rectangle {
                        width: 1,
                        height: 1,
                    },
                    max: Rectangle {
                        width: 16384,
                        height: 16384,
                    },
                },
            )));
        }
    }
    serialize(object)
}

fn format_pod(offer: &StreamOffer, format: SpaFormat, modifiers: Option<Modifiers<'_>>) -> Vec<u8> {
    let mut properties = vec![
        Property::new(
            FormatProperties::MediaType.as_raw(),
            Value::Id(Id(MediaType::Video.as_raw())),
        ),
        Property::new(
            FormatProperties::MediaSubtype.as_raw(),
            Value::Id(Id(MediaSubtype::Raw.as_raw())),
        ),
        Property::new(
            FormatProperties::VideoFormat.as_raw(),
            Value::Id(Id(format.as_raw())),
        ),
    ];
    if format == SpaFormat::xRGB_210LE {
        properties.extend(PQ_RGB.map(|(key, value)| Property {
            key,
            flags: PropertyFlags::MANDATORY,
            value: Value::Id(Id(value)),
        }));
    }
    match modifiers {
        Some(Modifiers::Choice(list)) => {
            let values: Vec<i64> = list.iter().map(|m| *m as i64).collect();
            // A consumer leaves the choice too (as OBS does): PipeWire keeps a property's
            // DONT_FIXATE only when both sides set it, else the link fixes the modifier.
            let unfixed = PropertyFlags::from_bits_retain(spa::sys::SPA_POD_PROP_FLAG_DONT_FIXATE);
            properties.push(Property {
                key: FormatProperties::VideoModifier.as_raw(),
                flags: PropertyFlags::MANDATORY | unfixed,
                value: Value::Choice(ChoiceValue::Long(Choice(
                    ChoiceFlags::empty(),
                    ChoiceEnum::Enum {
                        default: values[0],
                        alternatives: values,
                    },
                ))),
            });
        }
        Some(Modifiers::Fixed(modifier)) => properties.push(Property {
            key: FormatProperties::VideoModifier.as_raw(),
            flags: PropertyFlags::MANDATORY,
            value: Value::Long(modifier as i64),
        }),
        None => {}
    }
    let max = Fraction {
        num: offer.max_fps.max(1),
        denom: 1,
    };
    let extent = |(width, height)| Rectangle { width, height };
    let size = extent((offer.width, offer.height));
    let size = match offer.sizes {
        None => Value::Rectangle(size),
        Some(SizeRange { least, most }) => Value::Choice(ChoiceValue::Rectangle(Choice(
            ChoiceFlags::empty(),
            ChoiceEnum::Range {
                default: size,
                min: extent(least),
                max: extent(most),
            },
        ))),
    };
    properties.extend([
        Property::new(FormatProperties::VideoSize.as_raw(), size),
        Property::new(
            FormatProperties::VideoFramerate.as_raw(),
            Value::Fraction(Fraction { num: 0, denom: 1 }),
        ),
        Property::new(
            FormatProperties::VideoMaxFramerate.as_raw(),
            Value::Choice(ChoiceValue::Fraction(Choice(
                ChoiceFlags::empty(),
                ChoiceEnum::Range {
                    default: max,
                    min: Fraction { num: 1, denom: 1 },
                    max,
                },
            ))),
        ),
    ]);
    serialize(Object {
        type_: SpaTypes::ObjectParamFormat.as_raw(),
        id: ParamType::EnumFormat.as_raw(),
        properties,
    })
}

/// The `Buffers` parameter of buffers of `format`, of `planes` planes (a memfd's is one, of
/// `stride` bytes a row).
pub(crate) fn buffers_param(format: &VideoFormat, planes: u32, stride: u32) -> Vec<u8> {
    let data_type = match format.memory {
        Memory::Dmabuf { .. } => spa::sys::SPA_DATA_DmaBuf,
        Memory::Memfd => spa::sys::SPA_DATA_MemFd,
    };
    let size = stride.saturating_mul(format.height);
    let int = |n: u32| Value::Int(i32::try_from(n).unwrap_or(i32::MAX));
    serialize(Object {
        type_: SpaTypes::ObjectParamBuffers.as_raw(),
        id: ParamType::Buffers.as_raw(),
        properties: vec![
            Property::new(
                spa::sys::SPA_PARAM_BUFFERS_buffers,
                Value::Choice(ChoiceValue::Int(Choice(
                    ChoiceFlags::empty(),
                    ChoiceEnum::Range {
                        default: BUFFERS,
                        min: MIN_BUFFERS,
                        max: BUFFERS,
                    },
                ))),
            ),
            Property::new(spa::sys::SPA_PARAM_BUFFERS_blocks, int(planes)),
            Property::new(spa::sys::SPA_PARAM_BUFFERS_size, int(size)),
            Property::new(spa::sys::SPA_PARAM_BUFFERS_stride, int(stride)),
            Property::new(
                spa::sys::SPA_PARAM_BUFFERS_dataType,
                Value::Choice(ChoiceValue::Int(Choice(
                    ChoiceFlags::empty(),
                    ChoiceEnum::Flags {
                        default: 1 << data_type,
                        flags: vec![1 << data_type],
                    },
                ))),
            ),
        ],
    })
}

/// The `Meta` parameters: the header (sequence and time), the damage (up to
/// [`DAMAGE_RECTS`] rectangles) and the transform of the frames, and the cursor (its
/// header, a bitmap's and an image of up to [`CURSOR_SIZE_MAX`](crate::CURSOR_SIZE_MAX)
/// pixels a side) when `cursor`.
pub(crate) fn meta_params(cursor: bool) -> Vec<Vec<u8>> {
    let header = std::mem::size_of::<spa::sys::spa_meta_header>();
    let region = std::mem::size_of::<spa::sys::spa_meta_region>();
    let transform = std::mem::size_of::<spa::sys::spa_meta_videotransform>();
    let int = |n: usize| i32::try_from(n).unwrap_or(i32::MAX);
    let meta = |kind: u32, size: Value| {
        serialize(Object {
            type_: SpaTypes::ObjectParamMeta.as_raw(),
            id: ParamType::Meta.as_raw(),
            properties: vec![
                Property::new(spa::sys::SPA_PARAM_META_type, Value::Id(Id(kind))),
                Property::new(spa::sys::SPA_PARAM_META_size, size),
            ],
        })
    };
    let mut params = vec![
        meta(spa::sys::SPA_META_Header, Value::Int(int(header))),
        meta(
            spa::sys::SPA_META_VideoDamage,
            Value::Choice(ChoiceValue::Int(Choice(
                ChoiceFlags::empty(),
                ChoiceEnum::Range {
                    default: int(region * DAMAGE_RECTS),
                    min: int(region),
                    max: int(region * DAMAGE_RECTS),
                },
            ))),
        ),
        meta(
            spa::sys::SPA_META_VideoTransform,
            Value::Int(int(transform)),
        ),
    ];
    if cursor {
        params.push(meta(
            spa::sys::SPA_META_Cursor,
            Value::Int(int(crate::cursor::meta_size())),
        ));
    }
    params
}

/// Only a rejection of the current XR30 offer warrants withdrawing HDR.
pub(crate) fn requests_hdr(pod: &[u8], offer: &StreamOffer) -> bool {
    let Ok((_, Value::Object(object))) =
        spa::pod::deserialize::PodDeserializer::deserialize_any_from(pod)
    else {
        return false;
    };
    let property = |key: FormatProperties| {
        object
            .properties
            .iter()
            .find(|p| p.key == key.as_raw())
            .map(|p| &p.value)
    };
    property(FormatProperties::VideoFormat).and_then(id_value)
        == Some(SpaFormat::xRGB_210LE.as_raw())
        && property(FormatProperties::VideoSize)
            .and_then(rectangle)
            .is_some_and(|(width, height)| offer.takes(width, height))
}

/// What the consumer's format `pod` (a `Format` parameter) asks for; `None` for one this
/// stream did not offer or cannot read.
pub(crate) fn negotiated(pod: &[u8]) -> Option<Negotiated> {
    let (_, value) = spa::pod::deserialize::PodDeserializer::deserialize_any_from(pod).ok()?;
    let Value::Object(object) = value else {
        return None;
    };
    let mut fourcc = None;
    let mut size = None;
    let mut max_fps = None;
    let mut modifiers: Option<Vec<u64>> = None;
    // The modifier is left to the producer (both sides set DONT_FIXATE): it fixes it, even
    // one alone, and offers the format again (the consumer waits for that offer).
    let mut unfixed = false;
    for property in &object.properties {
        match property.key {
            k if k == FormatProperties::VideoFormat.as_raw() => {
                fourcc = id_value(&property.value).and_then(|id| drm_format(SpaFormat(id)));
            }
            k if k == FormatProperties::VideoSize.as_raw() => size = rectangle(&property.value),
            k if k == FormatProperties::VideoMaxFramerate.as_raw() => {
                max_fps = fraction(&property.value);
            }
            k if k == FormatProperties::VideoModifier.as_raw() => {
                modifiers = Some(longs(&property.value)?);
                unfixed = property.flags.contains(PropertyFlags::from_bits_retain(
                    spa::sys::SPA_POD_PROP_FLAG_DONT_FIXATE,
                ));
            }
            _ => {}
        }
    }
    let (width, height) = size?;
    let fourcc = fourcc?;
    if fourcc == XRGB2101010 {
        let media = [
            (
                FormatProperties::MediaType.as_raw(),
                MediaType::Video.as_raw(),
            ),
            (
                FormatProperties::MediaSubtype.as_raw(),
                MediaSubtype::Raw.as_raw(),
            ),
            (
                FormatProperties::VideoFormat.as_raw(),
                SpaFormat::xRGB_210LE.as_raw(),
            ),
        ];
        for (key, expected) in media.into_iter().chain(PQ_RGB) {
            let mut values = object.properties.iter().filter(|p| p.key == key);
            let value = match &values.next()?.value {
                Value::Id(id) | Value::Choice(ChoiceValue::Id(Choice(_, ChoiceEnum::None(id)))) => {
                    id.0
                }
                _ => return None,
            };
            if value != expected || values.next().is_some() {
                return None;
            }
        }
    } else if object.properties.iter().any(|p| {
        p.key == spa::sys::SPA_FORMAT_VIDEO_transferFunction
            && matches!(
                id_value(&p.value),
                Some(
                    spa::sys::SPA_VIDEO_TRANSFER_SMPTE2084
                        | spa::sys::SPA_VIDEO_TRANSFER_ARIB_STD_B67
                )
            )
    }) {
        return None;
    }
    let format = VideoFormat {
        fourcc,
        width,
        height,
        max_fps: max_fps.unwrap_or((0, 1)),
        memory: Memory::Memfd,
    };
    Some(match modifiers {
        None => Negotiated::Fixed(format),
        Some(list) if list.len() == 1 && !unfixed => Negotiated::Fixed(VideoFormat {
            memory: Memory::Dmabuf { modifier: list[0] },
            ..format
        }),
        Some(list) if list.is_empty() => return None,
        Some(modifiers) => Negotiated::Fixate { format, modifiers },
    })
}

fn id_value(value: &Value) -> Option<u32> {
    match value {
        Value::Id(id) => Some(id.0),
        Value::Choice(ChoiceValue::Id(Choice(_, choice))) => Some(default_of(choice).0),
        _ => None,
    }
}

fn rectangle(value: &Value) -> Option<(u32, u32)> {
    let r = match value {
        Value::Rectangle(r) => *r,
        Value::Choice(ChoiceValue::Rectangle(Choice(_, choice))) => *default_of(choice),
        _ => return None,
    };
    Some((r.width, r.height))
}

fn fraction(value: &Value) -> Option<(u32, u32)> {
    let f = match value {
        Value::Fraction(f) => *f,
        Value::Choice(ChoiceValue::Fraction(Choice(_, choice))) => *default_of(choice),
        _ => return None,
    };
    Some((f.num, f.denom))
}

/// The modifiers a property holds: one, or the alternatives of a choice (its default
/// first, each once).
fn longs(value: &Value) -> Option<Vec<u64>> {
    let mut list: Vec<u64> = match value {
        Value::Long(m) => vec![*m as u64],
        Value::Choice(ChoiceValue::Long(Choice(_, choice))) => match choice {
            ChoiceEnum::None(m) => vec![*m as u64],
            ChoiceEnum::Enum {
                default,
                alternatives,
            } => std::iter::once(default)
                .chain(alternatives)
                .map(|m| *m as u64)
                .collect(),
            _ => return None,
        },
        _ => return None,
    };
    let mut seen = Vec::with_capacity(list.len());
    list.retain(|m| {
        let new = !seen.contains(m);
        seen.push(*m);
        new
    });
    Some(list)
}

fn default_of<T: spa::pod::CanonicalFixedSizedPod>(choice: &ChoiceEnum<T>) -> &T {
    match choice {
        ChoiceEnum::None(v) => v,
        ChoiceEnum::Range { default, .. }
        | ChoiceEnum::Step { default, .. }
        | ChoiceEnum::Enum { default, .. }
        | ChoiceEnum::Flags { default, .. } => default,
    }
}

fn serialize(object: Object) -> Vec<u8> {
    PodSerializer::serialize(Cursor::new(Vec::new()), &Value::Object(object))
        .map(|(out, _)| out.into_inner())
        .expect("a parameter of fixed-size values serializes")
}

#[cfg(test)]
mod tests {
    use super::*;

    const I915_4_TILED: u64 = 0x0100_0000_0000_0009;
    const LINEAR: u64 = 0;
    const CCS: u64 = 0x0100_0000_0000_000a;

    fn offer() -> StreamOffer {
        StreamOffer {
            width: 3840,
            height: 2160,
            sizes: None,
            max_fps: 60,
            formats: vec![
                FormatOffer {
                    fourcc: XRGB8888,
                    modifiers: vec![I915_4_TILED, LINEAR, CCS],
                },
                FormatOffer {
                    fourcc: ARGB8888,
                    modifiers: vec![],
                },
            ],
            cursor: false,
        }
    }

    #[test]
    fn a_formats_buffers_are_counted_together() {
        let format = VideoFormat {
            fourcc: XRGB8888,
            width: 3840,
            height: 2160,
            max_fps: (60, 1),
            memory: Memory::Memfd,
        };
        assert_eq!(format.buffer_bytes(), 3840 * 2160 * 4 * 4);
    }

    /// A source that takes its consumer's size offers its own first, and a range of others.
    #[test]
    fn a_range_of_sizes_is_a_choice_whose_default_is_the_offers_own() {
        let sizes = SizeRange {
            least: (640, 480),
            most: (4096, 4096),
        };
        let ranged = StreamOffer {
            width: 1920,
            height: 1080,
            sizes: Some(sizes),
            ..offer()
        };
        let size = |pod: &[u8]| {
            let object = object(pod);
            let property = property(&object, FormatProperties::VideoSize).expect("a size");
            property.value.clone()
        };
        let choice = |width, height| {
            Value::Choice(ChoiceValue::Rectangle(Choice(
                ChoiceFlags::empty(),
                ChoiceEnum::Range {
                    default: Rectangle { width, height },
                    min: Rectangle {
                        width: 640,
                        height: 480,
                    },
                    max: Rectangle {
                        width: 4096,
                        height: 4096,
                    },
                },
            )))
        };
        let pods = enum_formats(&ranged, true);
        assert!(pods.iter().all(|pod| size(pod) == choice(1920, 1080)));

        let taken = VideoFormat {
            fourcc: XRGB8888,
            width: 1280,
            height: 720,
            max_fps: (60, 1),
            memory: Memory::Dmabuf { modifier: LINEAR },
        };
        let fixed = fixed_formats(&ranged, &taken);
        assert!(fixed.iter().all(|pod| size(pod) == choice(1280, 720)));

        for ((width, height), takes) in [
            ((1920, 1080), true),
            ((640, 480), true),
            ((4096, 4096), true),
            ((639, 480), false),
            ((640, 4097), false),
        ] {
            assert_eq!(ranged.takes(width, height), takes, "{width}x{height}");
        }
        assert!(offer().takes(3840, 2160) && !offer().takes(1920, 1080));
    }

    fn object(pod: &[u8]) -> Object {
        let (_, value) =
            spa::pod::deserialize::PodDeserializer::deserialize_any_from(pod).expect("a parameter");
        match value {
            Value::Object(object) => object,
            other => panic!("not an object: {other:?}"),
        }
    }

    fn property(object: &Object, key: FormatProperties) -> Option<&Property> {
        object.properties.iter().find(|p| p.key == key.as_raw())
    }

    #[test]
    fn hdr_requires_full_range_rgb_pq_bt2020_and_preserves_legacy_pods() {
        let mut hdr = offer();
        hdr.formats.insert(
            0,
            FormatOffer {
                fourcc: XRGB2101010,
                modifiers: vec![],
            },
        );
        let pods = enum_formats(&hdr, true);
        assert_eq!(&pods[1..], enum_formats(&offer(), true));
        let pod = object(&pods[0]);
        assert_eq!(spa_format(XRGB2101010), Some(SpaFormat::xRGB_210LE));
        assert!(matches!(
            negotiated(&pods[0]),
            Some(Negotiated::Fixed(VideoFormat {
                fourcc: XRGB2101010,
                memory: Memory::Memfd,
                ..
            }))
        ));
        for (key, expected) in [
            (
                spa::sys::SPA_FORMAT_VIDEO_colorRange,
                spa::sys::SPA_VIDEO_COLOR_RANGE_0_255,
            ),
            (
                spa::sys::SPA_FORMAT_VIDEO_colorMatrix,
                spa::sys::SPA_VIDEO_COLOR_MATRIX_RGB,
            ),
            (
                spa::sys::SPA_FORMAT_VIDEO_transferFunction,
                spa::sys::SPA_VIDEO_TRANSFER_SMPTE2084,
            ),
            (
                spa::sys::SPA_FORMAT_VIDEO_colorPrimaries,
                spa::sys::SPA_VIDEO_COLOR_PRIMARIES_BT2020,
            ),
        ] {
            let mut broken = pod.clone();
            let p = broken.properties.iter_mut().find(|p| p.key == key).unwrap();
            assert_eq!(p.value, Value::Id(Id(expected)));
            assert!(p.flags.contains(PropertyFlags::MANDATORY));
            p.value = Value::Id(Id(0));
            assert_eq!(negotiated(&serialize(broken.clone())), None);
            broken.properties.retain(|p| p.key != key);
            assert_eq!(negotiated(&serialize(broken)), None);
        }
        let mut sdr = object(pods.last().unwrap());
        sdr.properties.push(Property::new(
            spa::sys::SPA_FORMAT_VIDEO_transferFunction,
            Value::Id(Id(spa::sys::SPA_VIDEO_TRANSFER_SMPTE2084)),
        ));
        assert_eq!(negotiated(&serialize(sdr)), None, "no PQ on 8-bit buffers");
        let mut ambiguous = pod;
        let transfer = ambiguous
            .properties
            .iter_mut()
            .find(|p| p.key == spa::sys::SPA_FORMAT_VIDEO_transferFunction)
            .unwrap();
        transfer.value = Value::Choice(ChoiceValue::Id(Choice(
            ChoiceFlags::empty(),
            ChoiceEnum::Enum {
                default: Id(spa::sys::SPA_VIDEO_TRANSFER_SMPTE2084),
                alternatives: vec![
                    Id(spa::sys::SPA_VIDEO_TRANSFER_SMPTE2084),
                    Id(spa::sys::SPA_VIDEO_TRANSFER_GAMMA22),
                ],
            },
        )));
        assert_eq!(negotiated(&serialize(ambiguous)), None);
    }

    /// An HDR stream's dmabufs and memfds come before any SDR buffer, and its dmabufs name
    /// the same mandatory colorimetry: a consumer that does not read PQ takes neither.
    #[test]
    fn hdr_dmabufs_are_offered_first_with_the_memfds_colorimetry() {
        let mut hdr = offer();
        hdr.formats.insert(
            0,
            FormatOffer {
                fourcc: XRGB2101010,
                modifiers: vec![I915_4_TILED, LINEAR],
            },
        );
        let pods = enum_formats(&hdr, true);
        assert_eq!(&pods[2..], enum_formats(&offer(), true));
        let Some(Negotiated::Fixate { format, modifiers }) = negotiated(&pods[0]) else {
            panic!("XR30's modifier is left to the producer");
        };
        assert_eq!(format.fourcc, XRGB2101010);
        assert_eq!(modifiers, [I915_4_TILED, LINEAR]);
        assert_eq!(
            negotiated(&pods[1]),
            Some(Negotiated::Fixed(format)),
            "the same format in memfds"
        );
        let fixed = VideoFormat {
            memory: Memory::Dmabuf { modifier: LINEAR },
            ..format
        };
        let after = fixed_formats(&hdr, &fixed);
        assert_eq!(negotiated(&after[0]), Some(Negotiated::Fixed(fixed)));
        assert_eq!(&after[1..], enum_formats(&hdr, false));
        for pod in [&pods[0], &after[0]] {
            for (key, expected) in PQ_RGB {
                let mut wrong = object(pod);
                let p = wrong.properties.iter_mut().find(|p| p.key == key).unwrap();
                assert_eq!(p.value, Value::Id(Id(expected)));
                assert!(p.flags.contains(PropertyFlags::MANDATORY));
                p.value = Value::Id(Id(0));
                assert_eq!(negotiated(&serialize(wrong)), None);
            }
        }
    }

    /// The DRM codes are PipeWire's little-endian names: XRGB8888 is BGRx in memory.
    #[test]
    fn the_drm_formats_are_pipewires_byte_orders() {
        assert_eq!(spa_format(XRGB8888), Some(SpaFormat::BGRx));
        assert_eq!(spa_format(ARGB8888), Some(SpaFormat::BGRA));
        assert_eq!(spa_format(XBGR8888), Some(SpaFormat::RGBx));
        assert_eq!(spa_format(ABGR8888), Some(SpaFormat::RGBA));
        assert_eq!(spa_format(fourcc(*b"NV12")), None);
        assert_eq!(XRGB8888, 0x3432_5258);
    }

    /// m3-plan 3 の 18: the dmabuf formats come first, their modifiers left to the producer
    /// (DONT_FIXATE) in kokeWM's order; then every format as memfd buffers, without a
    /// modifier.
    #[test]
    fn dmabufs_are_offered_first_with_their_modifiers_unfixed_and_in_order() {
        let pods = enum_formats(&offer(), true);
        assert_eq!(
            pods.len(),
            3,
            "XR24 as dmabufs, then XR24 and AR24 as memfds"
        );
        let dmabuf = object(&pods[0]);
        let modifier = property(&dmabuf, FormatProperties::VideoModifier).expect("a modifier");
        assert!(modifier.flags.contains(PropertyFlags::MANDATORY));
        assert!(
            modifier.flags.bits() & spa::sys::SPA_POD_PROP_FLAG_DONT_FIXATE != 0,
            "the producer fixes the modifier"
        );
        assert_eq!(
            longs(&modifier.value),
            Some(vec![I915_4_TILED, LINEAR, CCS])
        );
        for (pod, format) in pods[1..].iter().zip([SpaFormat::BGRx, SpaFormat::BGRA]) {
            let shm = object(pod);
            assert!(property(&shm, FormatProperties::VideoModifier).is_none());
            let id = property(&shm, FormatProperties::VideoFormat).unwrap();
            assert_eq!(id_value(&id.value), Some(format.as_raw()));
        }
        let size = property(&dmabuf, FormatProperties::VideoSize).unwrap();
        assert_eq!(rectangle(&size.value), Some((3840, 2160)));
        let max = property(&dmabuf, FormatProperties::VideoMaxFramerate).unwrap();
        assert_eq!(fraction(&max.value), Some((60, 1)));
        let rate = property(&dmabuf, FormatProperties::VideoFramerate).unwrap();
        assert_eq!(fraction(&rate.value), Some((0, 1)), "a variable frame rate");
    }

    /// Without an allocator of dmabufs, only memfds are offered.
    #[test]
    fn without_dmabufs_only_memfds_are_offered() {
        let pods = enum_formats(&offer(), false);
        assert_eq!(pods.len(), 2);
        assert!(
            pods.iter()
                .all(|p| property(&object(p), FormatProperties::VideoModifier).is_none())
        );
    }

    /// A consumer that takes one modifier only (LINEAR, as a consumer that maps the
    /// frames) leaves a choice of one: the producer still fixes it, offering the format
    /// again with that modifier fixed, or the consumer waits for that offer forever
    /// (CP-M3-2 F2-7's LINEAR reader found it; Mutter fixes whenever DONT_FIXATE is set).
    #[test]
    fn a_choice_of_one_modifier_is_fixed_by_the_producer_too() {
        let mut one = offer();
        one.formats[0].modifiers = vec![LINEAR];
        let pods = enum_formats(&one, true);
        let Some(Negotiated::Fixate { modifiers, .. }) = negotiated(&pods[0]) else {
            panic!("a choice of one modifier: {:?}", negotiated(&pods[0]));
        };
        assert_eq!(modifiers, [LINEAR]);
    }

    /// A consumer that took the dmabuf format leaves the modifier a choice: the producer
    /// fixes it. Once fixed, the format names one modifier, which the next offer carries
    /// alone (the memfds after it).
    #[test]
    fn an_unfixed_modifier_is_fixed_by_the_producer_and_offered_alone() {
        let pods = enum_formats(&offer(), true);
        let Some(Negotiated::Fixate { format, modifiers }) = negotiated(&pods[0]) else {
            panic!("a choice of modifiers");
        };
        assert_eq!(modifiers, [I915_4_TILED, LINEAR, CCS]);
        assert_eq!(
            (format.fourcc, format.width, format.height),
            (XRGB8888, 3840, 2160)
        );
        assert_eq!(format.max_fps, (60, 1));

        let fixed = VideoFormat {
            memory: Memory::Dmabuf { modifier: LINEAR },
            ..format
        };
        let pods = fixed_formats(&offer(), &fixed);
        assert_eq!(pods.len(), 3);
        assert_eq!(negotiated(&pods[0]), Some(Negotiated::Fixed(fixed)));
        let modifier = object(&pods[0]);
        let modifier = property(&modifier, FormatProperties::VideoModifier).unwrap();
        assert_eq!(
            modifier.flags.bits() & spa::sys::SPA_POD_PROP_FLAG_DONT_FIXATE,
            0,
            "fixed"
        );
        assert_eq!(
            negotiated(&pods[2]),
            Some(Negotiated::Fixed(VideoFormat {
                fourcc: ARGB8888,
                memory: Memory::Memfd,
                ..format
            }))
        );
    }

    /// The buffers: four (two at least), one block each for a memfd, of the stride times the
    /// height, in the memory the format names.
    #[test]
    fn the_buffers_are_four_in_the_formats_memory() {
        let format = VideoFormat {
            fourcc: XRGB8888,
            width: 1920,
            height: 1080,
            max_fps: (60, 1),
            memory: Memory::Memfd,
        };
        let buffers = object(&buffers_param(&format, 1, 7680));
        let get = |key: u32| {
            buffers
                .properties
                .iter()
                .find(|p| p.key == key)
                .map(|p| p.value.clone())
        };
        assert_eq!(
            get(spa::sys::SPA_PARAM_BUFFERS_buffers),
            Some(Value::Choice(ChoiceValue::Int(Choice(
                ChoiceFlags::empty(),
                ChoiceEnum::Range {
                    default: 4,
                    min: 2,
                    max: 4
                }
            ))))
        );
        assert_eq!(get(spa::sys::SPA_PARAM_BUFFERS_blocks), Some(Value::Int(1)));
        assert_eq!(
            get(spa::sys::SPA_PARAM_BUFFERS_size),
            Some(Value::Int(7680 * 1080))
        );
        let Some(Value::Choice(ChoiceValue::Int(Choice(_, ChoiceEnum::Flags { default, .. })))) =
            get(spa::sys::SPA_PARAM_BUFFERS_dataType)
        else {
            panic!("the data type");
        };
        assert_eq!(default, 1 << spa::sys::SPA_DATA_MemFd);
        let dmabuf = VideoFormat {
            memory: Memory::Dmabuf { modifier: LINEAR },
            ..format
        };
        let buffers = object(&buffers_param(&dmabuf, 2, 7680));
        assert!(buffers.properties.iter().any(|p| p.key
            == spa::sys::SPA_PARAM_BUFFERS_dataType
            && matches!(&p.value, Value::Choice(ChoiceValue::Int(Choice(_, ChoiceEnum::Flags { default, .. }))) if *default == 1 << spa::sys::SPA_DATA_DmaBuf)));
    }

    /// Each `Meta` parameter's type and size.
    fn metas(cursor: bool) -> Vec<(u32, Value)> {
        meta_params(cursor)
            .iter()
            .map(|pod| {
                let meta = object(pod);
                let get = |key: u32| {
                    meta.properties
                        .iter()
                        .find(|p| p.key == key)
                        .map(|p| p.value.clone())
                        .expect("a property")
                };
                let kind = id_value(&get(spa::sys::SPA_PARAM_META_type)).expect("an id");
                (kind, get(spa::sys::SPA_PARAM_META_size))
            })
            .collect()
    }

    /// The frames carry a header, up to sixteen damage rectangles and their transform.
    #[test]
    fn the_frames_carry_a_header_their_damage_and_their_transform() {
        let kinds: Vec<u32> = metas(false).into_iter().map(|(kind, _)| kind).collect();
        assert_eq!(
            kinds,
            [
                spa::sys::SPA_META_Header,
                spa::sys::SPA_META_VideoDamage,
                spa::sys::SPA_META_VideoTransform
            ]
        );
    }

    /// A stream that tells the cursor as metadata asks for a cursor metadata as Mutter's:
    /// its header, a bitmap's header and an image of 384 × 384 pixels at most (OBS and
    /// libwebrtc ask for a range that holds it).
    #[test]
    fn a_cursor_stream_carries_the_cursor_with_an_image_of_up_to_384_pixels() {
        let metas = metas(true);
        assert_eq!(metas.len(), 4);
        let (kind, size) = &metas[3];
        assert_eq!(*kind, spa::sys::SPA_META_Cursor);
        assert_eq!(*size, Value::Int(28 + 20 + 384 * 384 * 4));
    }

    /// A format of no carried format, or without a size, is not one this stream offered.
    #[test]
    fn a_format_the_stream_did_not_offer_is_not_read() {
        let mut nv12 = offer();
        nv12.formats = vec![FormatOffer {
            fourcc: XRGB8888,
            modifiers: vec![],
        }];
        let mut pod = object(&enum_formats(&nv12, false)[0]);
        for p in &mut pod.properties {
            if p.key == FormatProperties::VideoFormat.as_raw() {
                p.value = Value::Id(Id(SpaFormat::NV12.as_raw()));
            }
        }
        assert_eq!(negotiated(&serialize(pod.clone())), None);
        pod.properties
            .retain(|p| p.key != FormatProperties::VideoSize.as_raw());
        assert_eq!(negotiated(&serialize(pod)), None);
    }
}
