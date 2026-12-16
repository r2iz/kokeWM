// SPDX-License-Identifier: GPL-3.0-or-later
//! What mpv told kokewm, from its protocol traffic as libwayland's `WAYLAND_DEBUG=1` prints
//! it (`[time] {queue}  -> interface#id.request(args)` for requests, without the arrow for
//! events): the color its surfaces were given (color-management-v1's parametric sets, as the
//! XML numbers them, and color-representation-v1's), the dmabufs it made and attached, the
//! identities its descriptions were told, and the protocol errors it reported. m5b-plan 6.1's
//! external-app e2e (`ext_mpv`) checks and records these.

use std::collections::HashMap;

use koke_color::ycbcr::{ChromaLocation, YcbcrCoefficients, YcbcrModel, YcbcrRange};
use koke_color::{
    ImageDescription, Luminances, MasteringLuminance, NamedPrimaries, Nits, ParametricParams,
    PrimariesParam, Representation, Tf,
};

/// One message of the connection.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Message {
    sent: bool,
    interface: String,
    id: u32,
    name: String,
    args: Vec<String>,
}

/// The message on `line`, if it is one.
fn message(line: &str) -> Option<Message> {
    let rest = line.strip_prefix('[')?.split_once("] ")?.1;
    let rest = match rest.strip_prefix('{') {
        Some(queued) => queued.split_once("} ")?.1,
        None => rest,
    };
    let rest = rest.trim_start();
    let (sent, rest) = match rest.strip_prefix("-> ") {
        Some(rest) => (true, rest),
        None => (false, rest),
    };
    let (target, rest) = rest.split_once('.')?;
    let (interface, id) = target.split_once('#')?;
    let (name, args) = rest.split_once('(')?;
    let args = args.strip_suffix(')')?;
    Some(Message {
        sent,
        interface: interface.to_owned(),
        id: id.parse().ok()?,
        name: name.to_owned(),
        args: split_args(args),
    })
}

/// The arguments of a message, split at the commas outside strings.
fn split_args(args: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    for c in args.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                current.push(c);
            }
            ',' if !quoted => out.push(std::mem::take(&mut current).trim().to_owned()),
            _ => current.push(c),
        }
    }
    if !current.trim().is_empty() {
        out.push(current.trim().to_owned());
    }
    out
}

/// The object id of an argument (`wl_surface#5`, `new id wp_viewport#3`).
fn object(arg: &str) -> Option<u32> {
    arg.rsplit_once('#')?.1.parse().ok()
}

fn number(arg: &str) -> Option<u32> {
    arg.parse().ok()
}

/// A dmabuf mpv made (`create_immed` after its planes' `add`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MpvDmabuf {
    pub(crate) size: (u32, u32),
    pub(crate) fourcc: u32,
    pub(crate) modifier: u64,
    /// Each plane's (offset, stride).
    pub(crate) planes: Vec<(u32, u32)>,
}

/// A parametric set as mpv sent it, in the XML's numbers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct WireParams {
    pub(crate) tf: Option<u32>,
    pub(crate) primaries: Option<u32>,
    /// min × 10000, max, reference.
    pub(crate) luminances: Option<[u32; 3]>,
    /// min × 10000, max.
    pub(crate) mastering_luminance: Option<[u32; 2]>,
    pub(crate) max_cll: Option<u32>,
    pub(crate) max_fall: Option<u32>,
}

impl WireParams {
    /// The description koke-color reads from the set, as kokeWM checks it (the mastering
    /// primaries are metadata the decode does not read, and are left out); `None` for a
    /// transfer function or primaries kokeWM does not advertise.
    pub(crate) fn description(&self) -> Option<ImageDescription> {
        let tf = match self.tf? {
            1 => Tf::Bt1886,
            2 => Tf::Gamma22,
            5 => Tf::ExtLinear,
            9 => Tf::Srgb,
            11 => Tf::St2084Pq,
            14 => Tf::CompoundPower24,
            _ => return None,
        };
        let primaries = match self.primaries? {
            1 => NamedPrimaries::Srgb,
            6 => NamedPrimaries::Bt2020,
            8 => NamedPrimaries::DciP3,
            9 => NamedPrimaries::DisplayP3,
            _ => return None,
        };
        let nits = |v: f64| Nits::new(v).expect("a luminance");
        let luminances = self.luminances.map(|[min, max, reference]| {
            Luminances::new(
                nits(f64::from(min) / 10000.0),
                nits(f64::from(max)),
                nits(f64::from(reference)),
            )
            .expect("luminances")
        });
        let mastering_luminance = self.mastering_luminance.map(|[min, max]| {
            MasteringLuminance::new(nits(f64::from(min) / 10000.0), nits(f64::from(max)))
                .expect("a mastering luminance")
        });
        let light = |v: Option<u32>| v.filter(|&v| v > 0).map(|v| nits(f64::from(v)));
        ImageDescription::parametric(ParametricParams {
            tf: Some(tf),
            primaries: Some(PrimariesParam::Named(primaries)),
            luminances,
            mastering_luminance,
            max_cll: light(self.max_cll),
            max_fall: light(self.max_fall),
            ..ParametricParams::default()
        })
        .ok()
    }
}

/// color-representation-v1's state of a surface, in the XML's numbers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct WireRepresentation {
    pub(crate) coefficients_and_range: Option<(u32, u32)>,
    pub(crate) chroma_location: Option<u32>,
    pub(crate) alpha_mode: Option<u32>,
}

impl WireRepresentation {
    /// The representation koke-color reads (the YCbCr model and chroma location; the alpha
    /// mode of an opaque video is kokeWM's default).
    ///
    /// # Panics
    /// On numbers kokeWM does not advertise.
    pub(crate) fn representation(&self) -> Representation {
        let ycbcr = self.coefficients_and_range.map(|(coefficients, range)| {
            let coefficients = match coefficients {
                1 => YcbcrCoefficients::Identity,
                2 => YcbcrCoefficients::Bt709,
                4 => YcbcrCoefficients::Bt601,
                6 => YcbcrCoefficients::Bt2020,
                other => panic!("coefficients {other}"),
            };
            let range = match range {
                1 => YcbcrRange::Full,
                2 => YcbcrRange::Limited,
                other => panic!("range {other}"),
            };
            YcbcrModel::new(coefficients, range)
        });
        let chroma_location = self.chroma_location.map(|l| match l {
            1 => ChromaLocation::Type0,
            2 => ChromaLocation::Type1,
            3 => ChromaLocation::Type2,
            4 => ChromaLocation::Type3,
            5 => ChromaLocation::Type4,
            6 => ChromaLocation::Type5,
            other => panic!("chroma location {other}"),
        });
        Representation {
            ycbcr,
            chroma_location,
            ..Representation::default()
        }
    }
}

/// What a surface of mpv's showed last.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct WireSurface {
    /// The dmabuf it attached last.
    pub(crate) dmabuf: Option<MpvDmabuf>,
    /// The parametric set of the description it set last, and whether that description was
    /// told `ready2`.
    pub(crate) description: Option<(WireParams, bool)>,
    pub(crate) representation: WireRepresentation,
}

/// What mpv's traffic says.
#[derive(Clone, Debug, Default)]
pub(crate) struct MpvWire {
    /// Every surface that attached a dmabuf or was given a color, by its id.
    pub(crate) surfaces: HashMap<u32, WireSurface>,
    /// The `wl_display.error` events and the lines that report a protocol error.
    pub(crate) errors: Vec<String>,
}

impl MpvWire {
    /// Reads `log` (mpv's standard error with `WAYLAND_DEBUG=1`).
    pub(crate) fn read(log: &str) -> Self {
        let mut wire = Self::default();
        let mut params: HashMap<u32, WireParams> = HashMap::new();
        let mut descriptions: HashMap<u32, (WireParams, bool)> = HashMap::new();
        let mut color_surfaces: HashMap<u32, u32> = HashMap::new();
        let mut representations: HashMap<u32, u32> = HashMap::new();
        let mut buffer_params: HashMap<u32, Vec<(u32, u32, u64)>> = HashMap::new();
        let mut buffers: HashMap<u32, MpvDmabuf> = HashMap::new();
        // The description each surface set last, by its id.
        let mut set: HashMap<u32, u32> = HashMap::new();
        for line in log.lines() {
            if line.to_ascii_lowercase().contains("protocol error") {
                wire.errors.push(line.to_owned());
            }
            let Some(m) = message(line) else {
                continue;
            };
            let arg = |i: usize| m.args.get(i).map(String::as_str).unwrap_or_default();
            match (m.sent, m.interface.as_str(), m.name.as_str()) {
                (false, "wl_display", "error") => wire.errors.push(line.to_owned()),
                (true, "wp_color_manager_v1", "create_parametric_creator") => {
                    if let Some(p) = object(arg(0)) {
                        params.insert(p, WireParams::default());
                    }
                }
                (true, "wp_image_description_creator_params_v1", request) => {
                    let p = params.entry(m.id).or_default();
                    match request {
                        "set_tf_named" => p.tf = number(arg(0)),
                        "set_primaries_named" => p.primaries = number(arg(0)),
                        "set_luminances" => {
                            p.luminances = Some([0, 1, 2].map(|i| number(arg(i)).unwrap_or(0)));
                        }
                        "set_mastering_luminance" => {
                            p.mastering_luminance =
                                Some([0, 1].map(|i| number(arg(i)).unwrap_or(0)));
                        }
                        "set_max_cll" => p.max_cll = number(arg(0)),
                        "set_max_fall" => p.max_fall = number(arg(0)),
                        "create" => {
                            if let Some(d) = object(arg(0)) {
                                descriptions.insert(d, (p.clone(), false));
                            }
                        }
                        _ => {}
                    }
                }
                (false, "wp_image_description_v1", "ready2" | "ready") => {
                    if let Some(d) = descriptions.get_mut(&m.id) {
                        d.1 = true;
                    }
                }
                (true, "wp_color_manager_v1", "get_surface") => {
                    if let (Some(c), Some(s)) = (object(arg(0)), object(arg(1))) {
                        color_surfaces.insert(c, s);
                    }
                }
                (true, "wp_color_management_surface_v1", "set_image_description") => {
                    if let (Some(&s), Some(d)) = (color_surfaces.get(&m.id), object(arg(0))) {
                        wire.surfaces.entry(s).or_default();
                        set.insert(s, d);
                    }
                }
                (true, "wp_color_representation_manager_v1", "get_surface") => {
                    if let (Some(r), Some(s)) = (object(arg(0)), object(arg(1))) {
                        representations.insert(r, s);
                    }
                }
                (true, "wp_color_representation_surface_v1", request) => {
                    let Some(&s) = representations.get(&m.id) else {
                        continue;
                    };
                    let r = &mut wire.surfaces.entry(s).or_default().representation;
                    match request {
                        "set_coefficients_and_range" => {
                            r.coefficients_and_range = number(arg(0)).zip(number(arg(1)));
                        }
                        "set_chroma_location" => r.chroma_location = number(arg(0)),
                        "set_alpha_mode" => r.alpha_mode = number(arg(0)),
                        _ => {}
                    }
                }
                (true, "zwp_linux_dmabuf_v1", "create_params") => {
                    if let Some(b) = object(arg(0)) {
                        buffer_params.insert(b, Vec::new());
                    }
                }
                (true, "zwp_linux_buffer_params_v1", "add") => {
                    let modifier = (u64::from(number(arg(4)).unwrap_or(0)) << 32)
                        | u64::from(number(arg(5)).unwrap_or(0));
                    buffer_params.entry(m.id).or_default().push((
                        number(arg(2)).unwrap_or(0),
                        number(arg(3)).unwrap_or(0),
                        modifier,
                    ));
                }
                (true, "zwp_linux_buffer_params_v1", "create_immed") => {
                    let planes = buffer_params.get(&m.id).cloned().unwrap_or_default();
                    if let Some(b) = object(arg(0)) {
                        buffers.insert(
                            b,
                            MpvDmabuf {
                                size: (number(arg(1)).unwrap_or(0), number(arg(2)).unwrap_or(0)),
                                fourcc: number(arg(3)).unwrap_or(0),
                                modifier: planes.first().map_or(0, |p| p.2),
                                planes: planes.iter().map(|p| (p.0, p.1)).collect(),
                            },
                        );
                    }
                }
                (true, "wl_surface", "attach") => {
                    if let Some(buffer) = object(arg(0)).and_then(|b| buffers.get(&b)) {
                        wire.surfaces.entry(m.id).or_default().dmabuf = Some(buffer.clone());
                    }
                }
                _ => {}
            }
        }
        for (surface, description) in set {
            if let Some(entry) = wire.surfaces.get_mut(&surface) {
                entry.description = descriptions.get(&description).cloned();
            }
        }
        wire
    }

    /// The surfaces that showed a dmabuf of one of `fourccs`.
    pub(crate) fn surfaces_of(&self, fourccs: &[u32]) -> Vec<&WireSurface> {
        self.surfaces
            .values()
            .filter(|s| {
                s.dmabuf
                    .as_ref()
                    .is_some_and(|d| fourccs.contains(&d.fourcc))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = "\
[04:57:20.846271] {Default Queue}  -> wl_registry#2.bind(25, \"wp_viewporter\", 1, new id [unknown]#19)
[04:57:20.9] {Default Queue}  -> wp_color_manager_v1#20.create_parametric_creator(new id wp_image_description_creator_params_v1#40)
[04:57:20.9] {Default Queue}  -> wp_image_description_creator_params_v1#40.set_tf_named(11)
[04:57:20.9] {Default Queue}  -> wp_image_description_creator_params_v1#40.set_primaries_named(6)
[04:57:20.9] {Default Queue}  -> wp_image_description_creator_params_v1#40.set_luminances(50, 10000, 203)
[04:57:20.9] {Default Queue}  -> wp_image_description_creator_params_v1#40.create(new id wp_image_description_v1#41)
[04:57:20.9] {Default Queue}  -> wp_color_manager_v1#20.get_surface(new id wp_color_management_surface_v1#42, wl_surface#7)
[04:57:20.9] {Default Queue}  -> wp_color_management_surface_v1#42.set_image_description(wp_image_description_v1#41, 0)
[04:57:20.9] {Default Queue} wp_image_description_v1#41.ready2(0, 7)
[04:57:20.9] {Default Queue}  -> wp_color_representation_manager_v1#21.get_surface(new id wp_color_representation_surface_v1#43, wl_surface#7)
[04:57:20.9] {Default Queue}  -> wp_color_representation_surface_v1#43.set_coefficients_and_range(6, 2)
[04:57:20.9] {Default Queue}  -> wp_color_representation_surface_v1#43.set_chroma_location(3)
[04:57:20.9] {Default Queue}  -> zwp_linux_dmabuf_v1#9.create_params(new id zwp_linux_buffer_params_v1#44)
[04:57:20.9] {Default Queue}  -> zwp_linux_buffer_params_v1#44.add(fd 31, 0, 0, 3968, 16777216, 9)
[04:57:20.9] {Default Queue}  -> zwp_linux_buffer_params_v1#44.add(fd 32, 1, 4317184, 3968, 16777216, 9)
[04:57:20.9] {Default Queue}  -> zwp_linux_buffer_params_v1#44.create_immed(new id wl_buffer#45, 1920, 1080, 808530000, 0)
[04:57:20.9] {Default Queue}  -> wl_surface#7.attach(wl_buffer#45, 0, 0)
[04:57:21.0] {Default Queue} wl_display#1.error(wl_surface#7, 2, \"bad\")
";

    #[test]
    fn mpvs_wire_tells_its_surfaces_color_and_dmabuf() {
        let wire = MpvWire::read(LOG);
        let surface = &wire.surfaces[&7];
        assert_eq!(
            surface.dmabuf,
            Some(MpvDmabuf {
                size: (1920, 1080),
                fourcc: 808_530_000,
                modifier: 0x0100_0000_0000_0009,
                planes: vec![(0, 3968), (4_317_184, 3968)],
            })
        );
        let (params, ready) = surface.description.clone().expect("a description");
        assert!(ready);
        assert_eq!(
            params,
            WireParams {
                tf: Some(11),
                primaries: Some(6),
                luminances: Some([50, 10000, 203]),
                ..WireParams::default()
            }
        );
        assert_eq!(params.description().map(|d| d.tf()), Some(Tf::St2084Pq));
        assert_eq!(
            surface.representation,
            WireRepresentation {
                coefficients_and_range: Some((6, 2)),
                chroma_location: Some(3),
                alpha_mode: None,
            }
        );
        assert_eq!(wire.errors.len(), 1, "{:?}", wire.errors);
        assert_eq!(wire.surfaces_of(&[808_530_000]).len(), 1);
    }
}
