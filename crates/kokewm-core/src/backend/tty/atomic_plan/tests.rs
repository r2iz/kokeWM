// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 (m5a-plan X0): the property table on this desk's A770 as drm_info showed it under
//! Wayfire (2026-09-30: DP-2, HDMI-A-2 and DP-4 lit on the first three CRTCs, DP-2 with VRR,
//! two cursor planes on), with the property ids it listed.

use super::*;

const DP2: u32 = 521;
const HDMI: u32 = 544;
const DP4: u32 = 548;
const DP4_COLORSPACE: u32 = 554;
const DP4_MAX_BPC: u32 = 553;
/// DP-1, not connected.
const DP1: u32 = 508;
const CRTCS: [u32; 4] = [151, 269, 387, 505];
const PRIMARIES: [u32; 4] = [35, 153, 271, 389];
const CURSORS: [u32; 4] = [145, 263, 381, 499];
const OVERLAY: u32 = 65;

/// Device-wide property ids (drm_info).
mod id {
    pub(super) const LINK_STATUS: u32 = 5;
    pub(super) const HDR_OUTPUT_METADATA: u32 = 8;
    pub(super) const SRC_X: u32 = 10;
    pub(super) const SRC_Y: u32 = 11;
    pub(super) const SRC_W: u32 = 12;
    pub(super) const SRC_H: u32 = 13;
    pub(super) const CRTC_X: u32 = 14;
    pub(super) const CRTC_Y: u32 = 15;
    pub(super) const CRTC_W: u32 = 16;
    pub(super) const CRTC_H: u32 = 17;
    pub(super) const FB_ID: u32 = 18;
    pub(super) const IN_FENCE_FD: u32 = 19;
    pub(super) const CRTC_ID: u32 = 21;
    pub(super) const FB_DAMAGE_CLIPS: u32 = 22;
    pub(super) const ACTIVE: u32 = 23;
    pub(super) const MODE_ID: u32 = 24;
    pub(super) const VRR_ENABLED: u32 = 25;
    pub(super) const DEGAMMA_LUT: u32 = 26;
    pub(super) const CTM: u32 = 28;
    pub(super) const GAMMA_LUT: u32 = 29;
}

const LINK: [(&str, u64); 2] = [("Good", 0), ("Bad", 1)];
const COLORSPACES: [(&str, u64); 3] = [("Default", 0), ("BT709_YCC", 2), ("BT2020_RGB", 9)];
const ROTATIONS: [(&str, u64); 3] = [("rotate-0", 0), ("rotate-180", 2), ("reflect-x", 4)];
const BLEND_MODES: [(&str, u64); 3] = [("None", 2), ("Pre-multiplied", 0), ("Coverage", 1)];

/// A connector on `crtc` (0: off) with its own Colorspace and max bpc ids.
fn connector(crtc: u32, colorspace: u32, max_bpc: u32, bpc: u64) -> ConnectorState {
    ConnectorState {
        possible_crtcs: CRTCS.to_vec(),
        properties: ObjectProperties::new()
            .with("CRTC_ID", id::CRTC_ID, u64::from(crtc))
            .with_entries("link-status", id::LINK_STATUS, 0, &LINK)
            .with_entries("Colorspace", colorspace, 0, &COLORSPACES)
            .with("max bpc", max_bpc, bpc)
            .with("HDR_OUTPUT_METADATA", id::HDR_OUTPUT_METADATA, 0)
            .with("Broadcast RGB", 514, 0)
            .with("DPMS", 2, 0),
    }
}

fn crtc(active: bool, mode_blob: u64, vrr: bool) -> ObjectProperties {
    ObjectProperties::new()
        .with("ACTIVE", id::ACTIVE, u64::from(active))
        .with("MODE_ID", id::MODE_ID, mode_blob)
        .with("VRR_ENABLED", id::VRR_ENABLED, u64::from(vrr))
        .with("DEGAMMA_LUT", id::DEGAMMA_LUT, 0)
        .with("CTM", id::CTM, 0)
        .with("GAMMA_LUT", id::GAMMA_LUT, 0)
        .with("OUT_FENCE_PTR", 20, 0)
}

/// A plane of `kind` on CRTC index `index`, showing `fb` there (0: off); `own` is the base of
/// its own property ids (rotation, alpha, pixel blend mode, zpos).
fn plane(kind: PlaneKind, index: usize, fb: u64, own: u32) -> PlaneState {
    let on = if fb == 0 { 0 } else { u64::from(CRTCS[index]) };
    let mut properties = ObjectProperties::new()
        .with("FB_ID", id::FB_ID, fb)
        .with("CRTC_ID", id::CRTC_ID, on)
        .with("IN_FENCE_FD", id::IN_FENCE_FD, u64::MAX)
        .with("FB_DAMAGE_CLIPS", id::FB_DAMAGE_CLIPS, 0)
        .with_entries("rotation", own, 1, &ROTATIONS)
        .with("zpos", own + 25, 0);
    for (name, prop) in [
        ("SRC_X", id::SRC_X),
        ("SRC_Y", id::SRC_Y),
        ("SRC_W", id::SRC_W),
        ("SRC_H", id::SRC_H),
        ("CRTC_X", id::CRTC_X),
        ("CRTC_Y", id::CRTC_Y),
        ("CRTC_W", id::CRTC_W),
        ("CRTC_H", id::CRTC_H),
    ] {
        properties = properties.with(name, prop, 0);
    }
    if kind != PlaneKind::Cursor {
        properties = properties.with("alpha", own + 23, 0xffff).with_entries(
            "pixel blend mode",
            own + 24,
            0,
            &BLEND_MODES,
        );
    }
    PlaneState {
        kind,
        possible_crtcs: vec![CRTCS[index]],
        properties,
    }
}

/// The device as Wayfire left it.
fn desk() -> DeviceSnapshot {
    let mut planes = BTreeMap::new();
    for (index, fb) in [560, 566, 580, 0].into_iter().enumerate() {
        let primary = PRIMARIES[index];
        planes.insert(primary, plane(PlaneKind::Primary, index, fb, primary + 3));
    }
    for (index, fb) in [585, 0, 588, 0].into_iter().enumerate() {
        let cursor = CURSORS[index];
        planes.insert(cursor, plane(PlaneKind::Cursor, index, fb, cursor + 3));
    }
    planes.insert(OVERLAY, plane(PlaneKind::Overlay, 0, 0, OVERLAY + 3));
    DeviceSnapshot {
        connectors: BTreeMap::from([
            (DP1, connector(0, 516, 515, 12)),
            (DP2, connector(CRTCS[0], 528, 527, 8)),
            (HDMI, connector(CRTCS[1], 545, 546, 8)),
            (DP4, connector(CRTCS[2], DP4_COLORSPACE, DP4_MAX_BPC, 8)),
        ]),
        crtcs: BTreeMap::from([
            (CRTCS[0], crtc(true, 600, true)),
            (CRTCS[1], crtc(true, 601, false)),
            (CRTCS[2], crtc(true, 602, false)),
            (CRTCS[3], crtc(false, 0, false)),
        ]),
        planes,
    }
}

/// A head lit on CRTC index `index` in SDR without VRR, its FB 700 + index and mode blob
/// 800 + index.
fn head(connector: u32, index: usize, size: (u32, u32)) -> LitHead {
    LitHead {
        connector,
        crtc: CRTCS[index],
        primary: PRIMARIES[index],
        fb: 700 + u32::try_from(index).unwrap(),
        mode_blob: BlobId(800 + u32::try_from(index).unwrap()),
        size,
        color: HeadColor::SDR,
        vrr: false,
    }
}

fn three_heads() -> Vec<LitHead> {
    let mut dp2 = head(DP2, 0, (3840, 2160));
    dp2.vrr = true;
    vec![dp2, head(HDMI, 1, (1920, 1080)), head(DP4, 2, (1920, 1080))]
}

fn w(object: u32, property: u32, value: u64) -> PropertyWrite {
    PropertyWrite {
        object,
        property,
        value,
    }
}

/// The writes that light `head` (SDR): its connector's, CRTC's and primary's, by the table.
fn lit(head: &LitHead, colorspace: u32, max_bpc: u32) -> Vec<PropertyWrite> {
    let (width, height) = (u64::from(head.size.0), u64::from(head.size.1));
    let own = head.primary + 3;
    vec![
        w(head.connector, id::LINK_STATUS, 0),
        w(head.connector, id::HDR_OUTPUT_METADATA, 0),
        w(head.connector, id::CRTC_ID, u64::from(head.crtc)),
        w(head.connector, colorspace, 0),
        w(head.connector, max_bpc, 8),
        w(head.crtc, id::ACTIVE, 1),
        w(head.crtc, id::MODE_ID, u64::from(head.mode_blob.0)),
        w(head.crtc, id::VRR_ENABLED, u64::from(head.vrr)),
        w(head.crtc, id::DEGAMMA_LUT, 0),
        w(head.crtc, id::CTM, 0),
        w(head.crtc, id::GAMMA_LUT, 0),
        w(head.primary, id::SRC_X, 0),
        w(head.primary, id::SRC_Y, 0),
        w(head.primary, id::SRC_W, width << 16),
        w(head.primary, id::SRC_H, height << 16),
        w(head.primary, id::CRTC_X, 0),
        w(head.primary, id::CRTC_Y, 0),
        w(head.primary, id::CRTC_W, width),
        w(head.primary, id::CRTC_H, height),
        w(head.primary, id::FB_ID, u64::from(head.fb)),
        w(head.primary, id::CRTC_ID, u64::from(head.crtc)),
        w(head.primary, own, 1),
        w(head.primary, own + 23, 0xffff),
        w(head.primary, own + 24, 0),
    ]
}

/// `plane` off.
fn off_plane(plane: u32) -> [PropertyWrite; 2] {
    [w(plane, id::FB_ID, 0), w(plane, id::CRTC_ID, 0)]
}

fn sorted(mut writes: Vec<PropertyWrite>) -> Vec<PropertyWrite> {
    writes.sort_by_key(|w| (w.object, w.property));
    writes
}

fn planned(heads: Vec<LitHead>, now: &DeviceSnapshot) -> Result<Vec<PropertyWrite>, PlanError> {
    plan(
        &EndState {
            heads,
            kept: Vec::new(),
        },
        now,
    )
    .map(|plan| plan.writes().to_vec())
}

/// The three heads on their CRTCs again (the sample of the table): each lit head's
/// connector, CRTC and primary as the table says, the cursor planes Wayfire left on turned
/// off, nothing for the CRTC and connector that stay off, and no kept property.
#[test]
fn three_heads_are_planned_as_the_table_says() {
    let heads = three_heads();

    let writes = planned(heads.clone(), &desk()).unwrap();

    let expected = [
        lit(&heads[0], 528, 527),
        lit(&heads[1], 545, 546),
        lit(&heads[2], 554, 553),
        off_plane(CURSORS[0]).to_vec(),
        off_plane(CURSORS[2]).to_vec(),
    ]
    .concat();
    assert_eq!(writes, sorted(expected));
}

/// An HDR head writes its Colorspace, metadata blob and max bpc; a connector without
/// BT2020_RGB cannot take it.
#[test]
fn an_hdr_head_writes_its_color() {
    let mut heads = three_heads();
    heads[0].color = HeadColor {
        colorspace: Colorspace::Bt2020Rgb,
        metadata_blob: Some(BlobId(900)),
        max_bpc: 10,
    };

    let writes = planned(heads.clone(), &desk()).unwrap();

    for expected in [
        w(DP2, 528, 9),
        w(DP2, id::HDR_OUTPUT_METADATA, 900),
        w(DP2, 527, 10),
    ] {
        assert!(writes.contains(&expected), "{expected:?}");
    }
    let mut no_bt2020 = desk();
    no_bt2020.connectors.get_mut(&DP2).unwrap().properties = ObjectProperties::new()
        .with("CRTC_ID", id::CRTC_ID, 151)
        .with_entries("Colorspace", 528, 0, &[("Default", 0)])
        .with("max bpc", 527, 8)
        .with("HDR_OUTPUT_METADATA", id::HDR_OUTPUT_METADATA, 0);
    assert_eq!(
        planned(heads, &no_bt2020),
        Err(PlanError::Color {
            connector: DP2,
            source: ColorRequestError::NoBt2020Rgb
        })
    );
}

/// DP-4 left out: its connector leaves the CRTC, the CRTC goes off with its primary and the
/// cursor plane on it.
#[test]
fn a_head_left_out_is_turned_off() {
    let heads = three_heads()[..2].to_vec();

    let writes = planned(heads.clone(), &desk()).unwrap();

    let expected = [
        lit(&heads[0], 528, 527),
        lit(&heads[1], 545, 546),
        vec![
            w(DP4, id::CRTC_ID, 0),
            w(CRTCS[2], id::ACTIVE, 0),
            w(CRTCS[2], id::MODE_ID, 0),
        ],
        off_plane(PRIMARIES[2]).to_vec(),
        off_plane(CURSORS[0]).to_vec(),
        off_plane(CURSORS[2]).to_vec(),
    ]
    .concat();
    assert_eq!(writes, sorted(expected));
}

/// A connector another compositor cloned onto DP-2's CRTC leaves it; two heads on one CRTC
/// (or connector, or plane) are refused.
#[test]
fn a_clone_is_undone_and_never_planned() {
    let mut cloned = desk();
    cloned
        .connectors
        .get_mut(&DP1)
        .unwrap()
        .properties
        .set(id::CRTC_ID, u64::from(CRTCS[0]));

    let writes = planned(three_heads(), &cloned).unwrap();
    assert!(writes.contains(&w(DP1, id::CRTC_ID, 0)));

    let mut on_one_crtc = three_heads();
    on_one_crtc[1].crtc = CRTCS[0];
    on_one_crtc[1].primary = PRIMARIES[0];
    assert_eq!(
        planned(on_one_crtc, &desk()),
        Err(PlanError::Shared(CRTCS[0]))
    );
    let mut one_connector = three_heads();
    one_connector[1].connector = DP2;
    assert_eq!(planned(one_connector, &desk()), Err(PlanError::Shared(DP2)));
}

/// Another compositor's LUTs: a lit CRTC's go to 0 (the end state the color writer leaves),
/// an off CRTC's are kept.
#[test]
fn lut_leftovers_are_cleared_on_lit_crtcs_only() {
    let mut leftovers = desk();
    for crtc in [CRTCS[0], CRTCS[3]] {
        let properties = leftovers.crtcs.get_mut(&crtc).unwrap();
        properties.set(id::GAMMA_LUT, 950);
        properties.set(id::CTM, 951);
    }

    let writes = planned(three_heads(), &leftovers).unwrap();

    assert!(writes.contains(&w(CRTCS[0], id::GAMMA_LUT, 0)));
    assert!(writes.contains(&w(CRTCS[0], id::CTM, 0)));
    assert!(!writes.iter().any(|w| w.object == CRTCS[3]));
}

/// A property the table writes and the object lacks fails the plan; VRR_ENABLED only when
/// VRR is wanted; the optional primary properties are left out.
#[test]
fn a_missing_property_fails_only_where_the_table_needs_it() {
    let mut bare_primary_one = desk();
    bare_primary_one
        .planes
        .get_mut(&PRIMARIES[1])
        .unwrap()
        .properties =
        ObjectProperties::new()
            .with("FB_ID", id::FB_ID, 0)
            .with("CRTC_ID", id::CRTC_ID, 0);
    assert_eq!(
        planned(three_heads(), &bare_primary_one),
        Err(PlanError::MissingProperty {
            object: PRIMARIES[1],
            property: "SRC_X"
        })
    );

    let mut no_vrr = desk();
    for crtc in CRTCS {
        no_vrr.crtcs.insert(
            crtc,
            ObjectProperties::new()
                .with("ACTIVE", id::ACTIVE, 0)
                .with("MODE_ID", id::MODE_ID, 0),
        );
    }
    assert_eq!(
        planned(three_heads(), &no_vrr),
        Err(PlanError::MissingProperty {
            object: CRTCS[0],
            property: "VRR_ENABLED"
        })
    );
    let mut without_vrr = three_heads();
    without_vrr[0].vrr = false;
    let writes = planned(without_vrr, &no_vrr).unwrap();
    assert!(!writes.iter().any(|w| w.property == id::VRR_ENABLED));
    assert!(!writes.iter().any(|w| w.property == id::GAMMA_LUT));

    let mut bare_primary = desk();
    let primary = bare_primary.planes.get_mut(&PRIMARIES[0]).unwrap();
    let mut properties = ObjectProperties::new();
    for name in [
        "FB_ID", "CRTC_ID", "SRC_X", "SRC_Y", "SRC_W", "SRC_H", "CRTC_X", "CRTC_Y", "CRTC_W",
        "CRTC_H",
    ] {
        let property = primary.properties.get(name).unwrap();
        properties = properties.with(name, property.id, property.value);
    }
    primary.properties = properties;
    let writes = planned(three_heads(), &bare_primary).unwrap();
    let on_primary: Vec<u32> = writes
        .iter()
        .filter(|w| w.object == PRIMARIES[0])
        .map(|w| w.property)
        .collect();
    assert_eq!(on_primary.len(), 10, "{on_primary:?}");
}

/// A connector or primary that cannot drive the CRTC, a plane that is no primary, and an
/// object the device lacks are refused before any TEST.
#[test]
fn objects_that_cannot_drive_the_crtc_are_refused() {
    let mut only_first = desk();
    only_first.connectors.get_mut(&HDMI).unwrap().possible_crtcs = vec![CRTCS[0]];
    assert_eq!(
        planned(three_heads(), &only_first),
        Err(PlanError::Incompatible {
            object: HDMI,
            crtc: CRTCS[1]
        })
    );

    let mut wrong_primary = three_heads();
    wrong_primary[2].primary = PRIMARIES[3];
    assert_eq!(
        planned(wrong_primary, &desk()),
        Err(PlanError::Incompatible {
            object: PRIMARIES[3],
            crtc: CRTCS[2]
        })
    );

    let mut cursor = three_heads();
    cursor[0].primary = CURSORS[0];
    assert_eq!(
        planned(cursor, &desk()),
        Err(PlanError::NotPrimary(CURSORS[0]))
    );

    let mut unknown = three_heads();
    unknown[1].connector = 9;
    assert_eq!(planned(unknown, &desk()), Err(PlanError::UnknownObject(9)));
}

/// Nothing lit: every connector, CRTC and plane that is on goes off.
#[test]
fn an_empty_end_state_turns_everything_off() {
    let writes = planned(Vec::new(), &desk()).unwrap();

    let mut expected = Vec::new();
    for (index, connector) in [DP2, HDMI, DP4].into_iter().enumerate() {
        expected.extend([
            w(connector, id::CRTC_ID, 0),
            w(CRTCS[index], id::ACTIVE, 0),
            w(CRTCS[index], id::MODE_ID, 0),
        ]);
        expected.extend(off_plane(PRIMARIES[index]));
    }
    expected.extend(off_plane(CURSORS[0]));
    expected.extend(off_plane(CURSORS[2]));
    assert_eq!(writes, sorted(expected));
}

/// A head kept as it is (X1: a configuration that changes other heads): its connector, CRTC
/// and the planes on its CRTC (its primary, its cursor) are not written; the others are as
/// the table says.
#[test]
fn a_kept_head_is_left_as_it_is() {
    let now = desk();
    let end = EndState {
        heads: vec![head(HDMI, 1, (1920, 1080))],
        kept: vec![KeptHead {
            connector: DP2,
            crtc: CRTCS[0],
        }],
    };

    let writes = plan(&end, &now).expect("a plan").writes().to_vec();

    let mut expected = lit(&head(HDMI, 1, (1920, 1080)), 545, 546);
    expected.extend([
        w(DP4, id::CRTC_ID, 0),
        w(CRTCS[2], id::ACTIVE, 0),
        w(CRTCS[2], id::MODE_ID, 0),
    ]);
    expected.extend(off_plane(PRIMARIES[2]));
    expected.extend(off_plane(CURSORS[2]));
    assert_eq!(writes, sorted(expected));
    for object in [DP2, CRTCS[0], PRIMARIES[0], CURSORS[0]] {
        assert!(
            writes.iter().all(|w| w.object != object),
            "object {object} is kept"
        );
    }
}

#[test]
fn a_kept_head_shares_nothing_with_a_lit_one() {
    let kept = |connector, index: usize| KeptHead {
        connector,
        crtc: CRTCS[index],
    };
    let on_its_crtc = EndState {
        heads: vec![head(HDMI, 0, (1920, 1080))],
        kept: vec![kept(DP2, 0)],
    };
    let on_its_connector = EndState {
        heads: vec![head(DP2, 1, (1920, 1080))],
        kept: vec![kept(DP2, 0)],
    };

    assert_eq!(
        plan(&on_its_crtc, &desk()),
        Err(PlanError::Shared(CRTCS[0]))
    );
    assert_eq!(
        plan(&on_its_connector, &desk()),
        Err(PlanError::Shared(DP2))
    );
}

#[test]
fn a_kept_head_is_one_the_device_has() {
    let end = EndState {
        heads: Vec::new(),
        kept: vec![KeptHead {
            connector: DP2,
            crtc: 999,
        }],
    };

    assert_eq!(plan(&end, &desk()), Err(PlanError::UnknownObject(999)));
}

/// DP-4 with its CRTC and planes, as a lease hands them over.
fn dp4_leased() -> LeasedHead {
    LeasedHead {
        connector: DP4,
        crtc: CRTCS[2],
        primary: PRIMARIES[2],
        cursor: Some(CURSORS[2]),
    }
}

/// ADR-044: what a client leased is in no request, neither to turn it off nor to light it.
#[test]
fn what_is_leased_out_is_not_written() {
    let mut leased = crate::backend::tty::lease::LeasedOut::default();
    leased.lend(
        crate::backend::tty::lease::LesseeId(1),
        vec![dp4_leased()],
        (),
    );
    let left = leased.left_of(desk());

    let writes = planned(vec![head(DP2, 0, (3840, 2160))], &left).unwrap();

    let written: Vec<u32> = writes.iter().map(|w| w.object).collect();
    for object in dp4_leased().objects() {
        assert!(!written.contains(&object), "{object} is written");
    }
    assert!(written.contains(&HDMI), "HDMI-A-2 is still turned off");
    assert_eq!(
        planned(vec![head(DP4, 2, (1920, 1080))], &left),
        Err(PlanError::UnknownObject(DP4))
    );
    assert_eq!(
        planned(vec![head(HDMI, 2, (1920, 1080))], &left),
        Err(PlanError::UnknownObject(CRTCS[2]))
    );
}

#[test]
fn what_was_left_on_is_turned_off_alone() {
    let mut now = desk();
    let dp4 = &mut now.connectors.get_mut(&DP4).unwrap().properties;
    assert!(dp4.set(DP4_COLORSPACE, 9) && dp4.set(id::HDR_OUTPUT_METADATA, 78));
    assert!(dp4.set(DP4_MAX_BPC, 10));
    now.crtcs.insert(
        CRTCS[2],
        crtc(true, 602, true).with("GAMMA_LUT", id::GAMMA_LUT, 77),
    );

    let plan = cleared(&[dp4_leased()], &now).expect("something to turn off");

    let mut expected = vec![
        w(DP4, id::CRTC_ID, 0),
        w(DP4, id::HDR_OUTPUT_METADATA, 0),
        w(DP4, DP4_COLORSPACE, 0),
        w(CRTCS[2], id::ACTIVE, 0),
        w(CRTCS[2], id::MODE_ID, 0),
        w(CRTCS[2], id::VRR_ENABLED, 0),
        w(CRTCS[2], id::GAMMA_LUT, 0),
    ];
    expected.extend(off_plane(PRIMARIES[2]));
    expected.extend(off_plane(CURSORS[2]));
    assert_eq!(plan.writes(), sorted(expected));
}

/// The head was turned off in SDR before its lease, or the connector went with its
/// dock: nothing is written for it.
#[test]
fn nothing_is_written_for_what_is_off_or_gone() {
    let mut now = desk();
    let off = LeasedHead {
        connector: DP1,
        crtc: CRTCS[3],
        primary: PRIMARIES[3],
        cursor: None,
    };
    assert_eq!(cleared(&[off], &now), None);

    now.connectors.remove(&DP4);
    let plan = cleared(&[dp4_leased()], &now).expect("the CRTC is still on");
    assert!(plan.writes().iter().all(|w| w.object != DP4));
}

/// Kept from a lease that KMS could not end at once: the desktop took the connector back
/// meanwhile and drives it with another CRTC.
#[test]
fn a_connector_the_desktop_drives_again_is_left_alone() {
    let mut now = desk();
    let dp4 = &mut now.connectors.get_mut(&DP4).unwrap().properties;
    assert!(dp4.set(id::CRTC_ID, u64::from(CRTCS[0])));
    assert!(dp4.set(id::HDR_OUTPUT_METADATA, 78));

    let plan = cleared_after_lease(&[dp4_leased()], &now).expect("the lease's CRTC is on");

    assert!(plan.writes().iter().all(|w| w.object != DP4));
    assert!(plan.writes().contains(&w(CRTCS[2], id::ACTIVE, 0)));
    let still_the_lessees = cleared_after_lease(&[dp4_leased()], &desk()).unwrap();
    assert_eq!(
        still_the_lessees.writes(),
        cleared(&[dp4_leased()], &desk()).unwrap().writes()
    );
}

#[test]
fn only_the_planes_are_taken_off_without_a_modeset() {
    let plan = planes_off(&[dp4_leased()], &desk()).expect("the primary plane is on");

    let planes = [PRIMARIES[2], CURSORS[2]];
    assert!(plan.writes().iter().all(|w| planes.contains(&w.object)));
    let mut off = desk();
    for plane in planes {
        let properties = &mut off.planes.get_mut(&plane).unwrap().properties;
        assert!(properties.set(id::FB_ID, 0) && properties.set(id::CRTC_ID, 0));
    }
    assert_eq!(planes_off(&[dp4_leased()], &off), None);
}

#[test]
fn dcp_hdr_keeps_pq_and_bt2020_without_a_writable_link_depth() {
    let mut heads = three_heads();
    heads[0].color = HeadColor {
        colorspace: Colorspace::Bt2020Rgb,
        metadata_blob: Some(BlobId(900)),
        max_bpc: 10,
    };
    let mut card = desk();
    let props = ObjectProperties::new()
        .with("CRTC_ID", id::CRTC_ID, 151)
        .with_entries("Colorspace", 528, 0, &[("Default", 0), ("BT2020_RGB", 9)])
        .with("HDR_OUTPUT_METADATA", id::HDR_OUTPUT_METADATA, 0)
        .with("PQ_REFERENCE_LUMINANCE", 52, 100);
    card.connectors.get_mut(&DP2).unwrap().properties = props.clone();
    assert!(matches!(
        planned(heads.clone(), &card),
        Err(PlanError::Color {
            source: ColorRequestError::Missing("max bpc"),
            ..
        })
    ));
    card.connectors.get_mut(&DP2).unwrap().properties = props.with("notch", 54, 0);
    let writes = planned(heads.clone(), &card).unwrap();
    assert!(writes.contains(&w(DP2, 528, 9)));
    assert!(writes.contains(&w(DP2, id::HDR_OUTPUT_METADATA, 900)));
    assert!(
        !writes
            .iter()
            .any(|p| p.object == DP2 && matches!(p.property, 52 | 54 | 527))
    );
    heads[0].color.metadata_blob = None;
    assert!(planned(heads, &card).is_err());
}
