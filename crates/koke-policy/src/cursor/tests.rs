// SPDX-License-Identifier: GPL-3.0-or-later
use super::{CursorChange, CursorDeclarations, MAX_BRIGHTNESS, MAX_CURSORS, MAX_HOTSPOT};
use crate::contract::ui::{UiContent, UiNode, UiNodeId, UiRole, UiText};
use crate::contract::{
    CursorDecl, CursorForm, CursorId, CursorLook, CursorScope, DeclarationKind, DeclarationRefusal,
    DeclareCursor, Point, UiNodeRef, UiSlotId, WindowMatch,
};

const KEY: [u8; 32] = [7; 32];

fn known(key: &[u8]) -> bool {
    key == KEY
}

fn cursor(look: CursorLook) -> CursorDecl {
    CursorDecl {
        look,
        hotspot: Point { x: 1.0, y: 2.0 },
        scope: CursorScope::Everywhere,
        form: CursorForm::Replace,
        brightness: 0.0,
        live: None,
    }
}

fn declare(index: u32, id: u32, cursor: Option<CursorDecl>) -> CursorChange {
    declare_in(3, index, id, cursor)
}

fn declare_in(version: u32, index: u32, id: u32, cursor: Option<CursorDecl>) -> CursorChange {
    CursorChange::Declare {
        index,
        declare: Box::new(DeclareCursor {
            id: CursorId(id),
            cursor,
        }),
        version,
    }
}

fn image() -> CursorDecl {
    cursor(CursorLook::Image(KEY.to_vec()))
}

fn ids(cursors: &CursorDeclarations) -> Vec<u32> {
    cursors.cursors().map(|(id, _)| id.0).collect()
}

/// A cursor declared again keeps its place; one without a look is forgotten; a reset forgets
/// them all for the commands after it.
#[test]
fn a_cursor_is_replaced_in_its_place_forgotten_and_reset() {
    let applied = CursorDeclarations::default().apply(
        &[
            declare(0, 1, Some(image())),
            declare(1, 2, Some(image())),
            declare(
                2,
                1,
                Some(CursorDecl {
                    form: CursorForm::Decorate,
                    ..image()
                }),
            ),
        ],
        &known,
    );
    assert_eq!(applied.refused, []);
    assert_eq!(ids(&applied.declarations), [1, 2]);
    let one = applied.declarations.get(CursorId(1)).expect("cursor 1");
    assert_eq!(one.form, CursorForm::Decorate);

    let applied = applied.declarations.apply(
        &[
            declare(0, 1, None),
            declare(1, 9, None),
            CursorChange::Reset,
            declare(3, 3, Some(image())),
        ],
        &known,
    );
    assert_eq!(applied.refused, []);
    assert_eq!(ids(&applied.declarations), [3]);
}

/// kokeWM takes 64 cursors: a 65th id is refused (INVALID), a known id still replaced.
#[test]
fn the_65th_cursor_is_refused() {
    let changes: Vec<CursorChange> = (0..=MAX_CURSORS as u32)
        .map(|n| declare(n, n + 1, Some(image())))
        .chain([declare(65, 1, Some(image()))])
        .collect();
    let applied = CursorDeclarations::default().apply(&changes, &known);
    assert_eq!(applied.declarations.cursors().count(), MAX_CURSORS);
    let [refused] = &applied.refused[..] else {
        panic!("{:?}", applied.refused)
    };
    assert_eq!(
        (refused.kind, refused.reason, refused.index),
        (
            DeclarationKind::Cursor,
            Some(DeclarationRefusal::Invalid),
            64
        )
    );
}

/// The numbers: the brightness clamped to 0..=8, the hotspot to ±256; NaN and infinities
/// refused (INVALID), and so is an image key of another length than 32 bytes. An image kokeWM
/// does not hold is UNKNOWN_IMAGE, with its key, in a tree too.
#[test]
fn the_numbers_are_clamped_and_what_is_not_finite_or_held_is_refused() {
    let far = CursorDecl {
        hotspot: Point {
            x: -1000.0,
            y: 1000.0,
        },
        brightness: 9.0,
        ..image()
    };
    let unknown = UiNode {
        content: UiContent::ImageKey(vec![1; 32]),
        ..UiNode::new(UiNodeId(1))
    };
    let applied = CursorDeclarations::default().apply(
        &[
            declare(0, 1, Some(far)),
            declare(
                1,
                2,
                Some(CursorDecl {
                    brightness: f64::NAN,
                    ..image()
                }),
            ),
            declare(
                2,
                3,
                Some(CursorDecl {
                    hotspot: Point {
                        x: f64::INFINITY,
                        y: 0.0,
                    },
                    ..image()
                }),
            ),
            declare(3, 4, Some(cursor(CursorLook::Image(vec![7; 31])))),
            declare(4, 5, Some(cursor(CursorLook::Image(vec![8; 32])))),
            declare(5, 6, Some(cursor(CursorLook::Tree(Box::new(unknown))))),
        ],
        &known,
    );
    let one = applied.declarations.get(CursorId(1)).expect("cursor 1");
    assert_eq!(one.brightness, MAX_BRIGHTNESS);
    assert_eq!((one.hotspot.x, one.hotspot.y), (-MAX_HOTSPOT, MAX_HOTSPOT));
    assert_eq!(ids(&applied.declarations), [1]);
    let reasons: Vec<_> = applied
        .refused
        .iter()
        .map(|r| (r.index, r.reason, r.image.clone()))
        .collect();
    let invalid = Some(DeclarationRefusal::Invalid);
    let unknown = Some(DeclarationRefusal::UnknownImage);
    assert_eq!(
        reasons,
        [
            (1, invalid, vec![]),
            (2, invalid, vec![]),
            (3, invalid, vec![]),
            (4, unknown, vec![8; 32]),
            (5, unknown, vec![1; 32]),
        ]
    );
}

/// A cursor's tree is a small tree of no client area, role, resize edges or backdrop; its
/// numbers are clamped as a decoration's.
#[test]
fn a_cursor_tree_is_a_small_tree_without_a_window_s_parts() {
    let leaf = |id: u32| UiNode::new(UiNodeId(id));
    let tree = |root: UiNode| Some(cursor(CursorLook::Tree(Box::new(root))));
    let client = UiNode {
        content: UiContent::ClientArea,
        ..leaf(2)
    };
    let role = UiNode {
        role: Some(UiRole::Close),
        ..leaf(2)
    };
    let many = UiNode {
        children: (2..=65).map(leaf).collect(),
        ..leaf(1)
    };
    let small = UiNode {
        children: (2..=64).map(leaf).collect(),
        ..leaf(1)
    };
    let applied = CursorDeclarations::default().apply(
        &[
            declare(
                0,
                1,
                tree(UiNode {
                    children: vec![client],
                    ..leaf(1)
                }),
            ),
            declare(
                1,
                2,
                tree(UiNode {
                    children: vec![role],
                    ..leaf(1)
                }),
            ),
            declare(2, 3, tree(many)),
            declare(3, 4, tree(small)),
        ],
        &known,
    );
    assert_eq!(ids(&applied.declarations), [4]);
    assert_eq!(
        applied.refused.iter().map(|r| r.index).collect::<Vec<_>>(),
        [0, 1, 2]
    );
}

/// The scopes are kept as declared: a node's hover names a node kokeWM need not know (it shows
/// no cursor of the policy's there then), and windows of a long app id are refused.
#[test]
fn the_scopes_are_kept_and_a_long_app_id_refused() {
    let hover = CursorScope::Hover(UiNodeRef {
        slot: UiSlotId(9),
        node: UiNodeId(99),
    });
    let windows = |app_id: String| {
        CursorScope::Windows(WindowMatch {
            app_id,
            roles: Vec::new(),
        })
    };
    let applied = CursorDeclarations::default().apply(
        &[
            declare(
                0,
                1,
                Some(CursorDecl {
                    scope: hover.clone(),
                    ..image()
                }),
            ),
            declare(
                1,
                2,
                Some(CursorDecl {
                    scope: windows("foot".into()),
                    ..image()
                }),
            ),
            declare(
                2,
                3,
                Some(CursorDecl {
                    scope: windows("x".repeat(257)),
                    ..image()
                }),
            ),
        ],
        &known,
    );
    assert_eq!(ids(&applied.declarations), [1, 2]);
    assert_eq!(
        applied.declarations.get(CursorId(1)).map(|c| &c.scope),
        Some(&hover)
    );
    assert_eq!(
        applied.refused.iter().map(|r| r.index).collect::<Vec<_>>(),
        [2]
    );
}

/// CP-M6-4 H4-2 (J-4610, T0 (1)): a tree's image keys, a node's (`ImageKey`) and a fill's
/// (`UiFill::Image`), are checked for their length as an image cursor's is: 31 or 33 bytes
/// are INVALID (`KeyLength`) even where the images held would take any key, 32 bytes kokeWM
/// does not hold are UNKNOWN_IMAGE; a refused declaration leaves the cursor of its id as it
/// was.
#[test]
fn a_trees_image_keys_are_checked_for_their_length() {
    use crate::contract::ui::{UiFill, UiImageFill, UiStyle};

    use super::CursorRefusal;

    let in_node = |key: Vec<u8>| UiNode {
        content: UiContent::ImageKey(key),
        ..UiNode::new(UiNodeId(1))
    };
    let in_fill = |key: Vec<u8>| UiNode {
        style: Some(UiStyle {
            fill: Some(UiFill::Image(UiImageFill {
                image_key: key,
                anchor: None,
                fit: None,
                opacity: None,
            })),
            ..UiStyle::default()
        }),
        ..UiNode::new(UiNodeId(1))
    };
    let tree = |root: UiNode| Some(cursor(CursorLook::Tree(Box::new(root))));
    let held = CursorDeclarations::default()
        .apply(&[declare(0, 1, Some(image()))], &known)
        .declarations;
    let anything = |_: &[u8]| true;
    for (n, place) in [in_node, in_fill].into_iter().enumerate() {
        for (len, invalid) in [(31, true), (33, true), (32, false)] {
            let key = vec![9; len];
            let images: &dyn Fn(&[u8]) -> bool = if invalid { &anything } else { &known };
            let applied = held.apply(&[declare(0, 1, tree(place(key.clone())))], &images);
            let [refused] = &applied.refused[..] else {
                panic!("{n}, {len} bytes: one refusal: {:?}", applied.refused);
            };
            if invalid {
                assert_eq!(
                    (refused.reason, refused.image.clone()),
                    (Some(DeclarationRefusal::Invalid), vec![]),
                    "{n}, {len} bytes"
                );
                assert_eq!(
                    refused.detail,
                    CursorRefusal::KeyLength(len).to_string(),
                    "{n}"
                );
            } else {
                assert_eq!(
                    (refused.reason, refused.image.clone()),
                    (Some(DeclarationRefusal::UnknownImage), key),
                    "{n}"
                );
            }
            assert_eq!(
                applied.declarations, held,
                "{n}, {len} bytes: the cursor of its id is as it was"
            );
        }
    }
}

/// J-4630 (1)(2) on a stage-4 session only (m7-plan 5, 段 4 の接続だけ厳しく): a negative
/// brightness (which the frozen reading clamps to 0, which is 1.0) and a tree's window title or
/// app id (a cursor has no window) are INVALID; a stage-3 session keeps the frozen reading.
/// Unset (0) is still 1.0, past 8 still clamped, and a tree's own text still taken.
#[test]
fn a_stage_4_session_has_negative_brightness_and_a_trees_window_text_refused() {
    let text = |id: u32, text: UiText| UiNode {
        content: UiContent::Text(text),
        ..UiNode::new(UiNodeId(id))
    };
    let tree = |child: UiNode| {
        Some(cursor(CursorLook::Tree(Box::new(UiNode {
            children: vec![UiNode {
                children: vec![child],
                ..UiNode::new(UiNodeId(2))
            }],
            ..UiNode::new(UiNodeId(1))
        }))))
    };
    let dim = Some(CursorDecl {
        brightness: -0.5,
        ..image()
    });
    let bright = Some(CursorDecl {
        brightness: 9.0,
        ..image()
    });
    let declared = |version: u32| {
        CursorDeclarations::default().apply(
            &[
                declare_in(version, 0, 1, dim.clone()),
                declare_in(version, 1, 2, tree(text(3, UiText::WindowTitle))),
                declare_in(version, 2, 3, tree(text(3, UiText::WindowAppId))),
                declare_in(version, 3, 4, tree(text(3, UiText::Literal("move".into())))),
                declare_in(version, 4, 5, Some(image())),
                declare_in(version, 5, 6, bright.clone()),
            ],
            &known,
        )
    };
    let frozen = declared(3);
    assert_eq!(frozen.refused, []);
    assert_eq!(ids(&frozen.declarations), [1, 2, 3, 4, 5, 6]);
    assert_eq!(
        frozen.declarations.get(CursorId(1)).unwrap().brightness,
        0.0
    );

    let strict = declared(4);
    assert_eq!(ids(&strict.declarations), [4, 5, 6]);
    assert_eq!(
        strict
            .refused
            .iter()
            .map(|r| (r.index, r.kind, r.reason))
            .collect::<Vec<_>>(),
        (0..3)
            .map(|i| (
                i,
                DeclarationKind::Cursor,
                Some(DeclarationRefusal::Invalid)
            ))
            .collect::<Vec<_>>()
    );
    assert!(
        strict.refused[0].detail.contains("brightness"),
        "{}",
        strict.refused[0].detail
    );
    assert!(
        strict.refused[1].detail.contains("window"),
        "{}",
        strict.refused[1].detail
    );
    assert_eq!(
        strict.declarations.get(CursorId(5)).unwrap().brightness,
        0.0
    );
    assert_eq!(
        strict.declarations.get(CursorId(6)).unwrap().brightness,
        MAX_BRIGHTNESS
    );
}

#[test]
fn a_window_app_icon_is_refused_in_static_and_live_cursors() {
    use crate::check::{self, Rejected};
    use crate::contract::{Command, CursorLive};

    let icon = UiNode {
        content: UiContent::WindowAppIcon,
        ..UiNode::new(UiNodeId(2))
    };
    let root = UiNode {
        children: vec![icon],
        ..UiNode::new(UiNodeId(1))
    };
    let mut look = cursor(CursorLook::Tree(Box::new(root)));
    for live in [None, Some(CursorLive { buttons: 0 })] {
        look.live = live;
        let change = declare_in(5, 0, 1, Some(look.clone()));
        let CursorChange::Declare { declare, .. } = &change else {
            unreachable!();
        };
        let command = Command::DeclareCursor(declare.clone());
        assert_eq!(
            check::version(&command, 4),
            Err(Rejected::NotInVersion {
                needs: 5,
                chosen: 4,
            })
        );
        assert_eq!(check::version(&command, 5), Ok(()));
        let applied = CursorDeclarations::default().apply(&[change], &known);
        assert!(applied.declarations.is_empty());
        let [refusal] = &applied.refused[..] else {
            panic!("expected one refusal");
        };
        assert_eq!(refusal.kind, DeclarationKind::Cursor);
        assert_eq!(refusal.reason, Some(DeclarationRefusal::Invalid));
        assert!(refusal.detail.contains("app icon"));
    }
}

// --- The live cursor (version 5; m8-stage5-freeze 1.2, 1.4, 1.5). ---

mod live {
    use super::{CursorChange, CursorDeclarations, KEY, cursor, declare_in, known};
    use crate::contract::ui::{
        UiAnimation, UiBindTarget, UiBinding, UiClamp, UiInputComponent, UiInteraction, UiMap,
        UiMotion, UiMotionValue, UiNode, UiNodeId, UiRubber, UiSegment, UiSpring, UiStage, UiStyle,
        UiTrack, UiTrigger,
    };
    use crate::contract::{
        AnimationSpec, CursorDecl, CursorId, CursorLive, CursorLook, Curve, DeclarationKind,
        DeclarationRefusal, Effect,
    };

    fn binding(
        target: UiBindTarget,
        source: UiInteraction,
        component: UiInputComponent,
        stages: Vec<UiStage>,
    ) -> UiBinding {
        UiBinding {
            target,
            source,
            component,
            stages,
            mix_to: 0,
            chase: None,
            spin_back: None,
            spin_back_ms_per_degree: 0.0,
        }
    }

    fn turning(stages: Vec<UiStage>) -> UiBinding {
        binding(
            UiBindTarget::Rotation,
            UiInteraction::Pointer,
            UiInputComponent::Angle,
            stages,
        )
    }

    fn map(in0: f32, in1: f32, out0: f32, out1: f32) -> UiStage {
        UiStage::Map(UiMap {
            in0,
            in1,
            out0,
            out1,
        })
    }

    fn track(trigger: UiTrigger) -> UiMotion {
        UiMotion {
            tracks: vec![UiTrack {
                trigger,
                segments: vec![UiSegment {
                    delay_ms: 0,
                    duration_ms: 100,
                    value: UiMotionValue::Opacity(0.5),
                    curve: None,
                }],
                repeat: None,
            }],
        }
    }

    /// A ring (1) holding a dot (2) of `dot`'s parts.
    fn ring(dot: UiNode) -> UiNode {
        UiNode {
            children: vec![UiNode {
                id: UiNodeId(2),
                ..dot
            }],
            ..UiNode::new(UiNodeId(1))
        }
    }

    fn live(root: UiNode, buttons: u32) -> CursorDecl {
        CursorDecl {
            live: Some(CursorLive { buttons }),
            ..cursor(CursorLook::Tree(Box::new(root)))
        }
    }

    /// Each cursor alone, in a session of version 5: the details of the refused ones, by
    /// their places (the others are taken).
    fn refused(cursors: Vec<CursorDecl>) -> Vec<(u32, String)> {
        let changes: Vec<CursorChange> = cursors
            .into_iter()
            .enumerate()
            .map(|(at, c)| declare_in(5, at as u32, at as u32 + 1, Some(c)))
            .collect();
        let applied = CursorDeclarations::default().apply(&changes, &known);
        for refusal in &applied.refused {
            assert_eq!(
                (refusal.kind, refusal.reason),
                (DeclarationKind::Cursor, Some(DeclarationRefusal::Invalid)),
                "{refusal:?}"
            );
        }
        applied
            .refused
            .into_iter()
            .map(|r| (r.index, r.detail))
            .collect()
    }

    /// m8-stage5-freeze 7.9 (J-8523): a live tree has at most 64 nodes, as every cursor's
    /// tree has ([`MAX_CURSOR_NODES`](crate::ui::limits::MAX_CURSOR_NODES)), and no other cap.
    #[test]
    fn a_live_tree_has_at_most_64_nodes() {
        let leaf = |id: u32| UiNode::new(UiNodeId(id));
        let of = |nodes: u32| UiNode {
            children: (2..=nodes).map(leaf).collect(),
            ..leaf(1)
        };
        let got = refused(vec![live(of(64), 0), live(of(65), 0)]);
        assert_eq!(
            got.iter().map(|(at, _)| *at).collect::<Vec<_>>(),
            [1],
            "{got:?}"
        );
        assert!(got[0].1.contains("too many nodes"), "{}", got[0].1);
    }

    /// m8-stage5-freeze 1.2, 1.6: the buttons are bits 0 to 4 (0: all of them); another bit
    /// refuses the cursor, and so does a live image look.
    #[test]
    fn a_live_cursor_is_a_tree_of_known_buttons() {
        let plain = UiNode::new(UiNodeId(1));
        let got = refused(vec![
            live(plain.clone(), 0),
            live(plain.clone(), 0b1_1111),
            live(plain.clone(), 0b10_0000),
            live(plain.clone(), 0x8000_0001),
            CursorDecl {
                live: Some(CursorLive { buttons: 1 }),
                ..cursor(CursorLook::Image(KEY.to_vec()))
            },
        ]);
        assert_eq!(
            got.iter().map(|(at, _)| *at).collect::<Vec<_>>(),
            [2, 3, 4],
            "{got:?}"
        );
        assert!(got[0].1.contains("0x20"), "{}", got[0].1);
        assert!(got[2].1.contains("image"), "{}", got[2].1);
    }

    /// m8-stage5-freeze 1.4: a live tree has no hover (style or track), no focus track, no
    /// pointer X, Y or LENGTH and no window's drag or resize; one rule broken at a time
    /// refuses the cursor, and the same parts in a tree that is not live are taken (version
    /// 3's reading: drawn at rest).
    #[test]
    fn a_live_tree_breaks_none_of_its_rules() {
        let hovered = UiNode {
            hover: Some(UiStyle {
                opacity: Some(0.5),
                ..UiStyle::default()
            }),
            ..UiNode::new(UiNodeId(0))
        };
        let tracked = |trigger| UiNode {
            motion: Some(track(trigger)),
            ..UiNode::new(UiNodeId(0))
        };
        let bound = |source, component| UiNode {
            bindings: vec![binding(
                UiBindTarget::OffsetX,
                source,
                component,
                Vec::new(),
            )],
            ..UiNode::new(UiNodeId(0))
        };
        let breaking = vec![
            hovered,
            tracked(UiTrigger::HoverEnter),
            tracked(UiTrigger::HoverLeave),
            tracked(UiTrigger::FocusGain),
            tracked(UiTrigger::FocusLoss),
            bound(UiInteraction::Pointer, UiInputComponent::X),
            bound(UiInteraction::Pointer, UiInputComponent::Y),
            bound(UiInteraction::Pointer, UiInputComponent::Length),
            bound(UiInteraction::WindowDrag, UiInputComponent::X),
            bound(UiInteraction::WindowResize, UiInputComponent::Length),
        ];
        let count = breaking.len();
        let got = refused(
            breaking
                .iter()
                .cloned()
                .map(|dot| live(ring(dot), 0))
                .collect(),
        );
        assert_eq!(
            got.iter().map(|(at, _)| *at).collect::<Vec<_>>(),
            (0..count as u32).collect::<Vec<_>>(),
            "{got:?}"
        );
        for (_, detail) in &got {
            assert!(detail.contains("live cursor"), "{detail}");
        }
        let at_rest = refused(
            breaking
                .into_iter()
                .map(|dot| cursor(CursorLook::Tree(Box::new(ring(dot)))))
                .collect(),
        );
        assert_eq!(at_rest, Vec::<(u32, String)>::new());
    }

    /// m8-stage5-freeze 1.4: what a live tree may have: its pressed style, the APPEAR, PRESS,
    /// RELEASE and CLICK tracks, the pointer's velocity and speed, the press's every
    /// component, and the angle driving the rotation through maps of slope 1 or -1.
    #[test]
    fn a_live_tree_takes_the_press_the_velocity_and_the_angle() {
        let dot = UiNode {
            pressed: Some(UiStyle {
                opacity: Some(0.5),
                ..UiStyle::default()
            }),
            motion: Some(UiMotion {
                tracks: [
                    UiTrigger::Appear,
                    UiTrigger::Press,
                    UiTrigger::Release,
                    UiTrigger::Click,
                ]
                .into_iter()
                .flat_map(|trigger| track(trigger).tracks)
                .collect(),
            }),
            bindings: vec![
                binding(
                    UiBindTarget::OffsetX,
                    UiInteraction::Press,
                    UiInputComponent::X,
                    Vec::new(),
                ),
                binding(
                    UiBindTarget::OffsetY,
                    UiInteraction::Press,
                    UiInputComponent::Length,
                    Vec::new(),
                ),
                binding(
                    UiBindTarget::Scale,
                    UiInteraction::Pointer,
                    UiInputComponent::Speed,
                    vec![map(0.0, 1000.0, 1.0, 1.2)],
                ),
                turning(vec![map(0.0, 1.0, 90.0, 91.0), map(0.0, 1.0, 0.0, -1.0)]),
            ],
            ..UiNode::new(UiNodeId(0))
        };
        let pressed_angle = UiNode {
            bindings: vec![binding(
                UiBindTarget::Rotation,
                UiInteraction::Press,
                UiInputComponent::Angle,
                vec![map(-180.0, 180.0, 180.0, -180.0)],
            )],
            ..UiNode::new(UiNodeId(0))
        };
        let plain_angle = UiNode {
            bindings: vec![turning(Vec::new())],
            ..UiNode::new(UiNodeId(0))
        };
        assert_eq!(
            refused(vec![
                live(ring(dot), 0),
                live(ring(pressed_angle), 1),
                live(ring(plain_angle), 0b110),
            ]),
            Vec::<(u32, String)>::new()
        );
    }

    /// m8-stage5-freeze 1.3, 1.4: the angle drives the rotation alone, through maps of slope
    /// 1 or -1 alone (no clamp, rubber band or other slope), in a live tree alone.
    #[test]
    fn the_angle_drives_the_rotation_through_maps_of_slope_one() {
        let turned = |binding: UiBinding| UiNode {
            bindings: vec![binding],
            ..UiNode::new(UiNodeId(0))
        };
        let breaking = vec![
            live(
                ring(turned(binding(
                    UiBindTarget::Opacity,
                    UiInteraction::Pointer,
                    UiInputComponent::Angle,
                    Vec::new(),
                ))),
                0,
            ),
            live(
                ring(turned(turning(vec![UiStage::Clamp(UiClamp {
                    min: -45.0,
                    max: 45.0,
                })]))),
                0,
            ),
            live(
                ring(turned(turning(vec![UiStage::Rubber(UiRubber {
                    min: -45.0,
                    max: 45.0,
                    range: 10.0,
                })]))),
                0,
            ),
            live(ring(turned(turning(vec![map(0.0, 1.0, 0.0, 2.0)]))), 0),
            live(
                ring(turned(turning(vec![
                    map(0.0, 1.0, 0.0, 1.0),
                    map(0.0, 2.0, 0.0, 1.0),
                ]))),
                0,
            ),
            cursor(CursorLook::Tree(Box::new(ring(turned(
                turning(Vec::new()),
            ))))),
        ];
        let got = refused(breaking);
        assert_eq!(
            got.iter().map(|(at, _)| *at).collect::<Vec<_>>(),
            [0, 1, 2, 3, 4, 5],
            "{got:?}"
        );
        for (_, detail) in &got {
            assert!(detail.contains("angle"), "{detail}");
        }
    }

    // --- A binding's chase and spin back (version 5; judgment-log 132.2, the user's J-9039). ---

    /// The progress of a 64-value table at `i / 63`, by `f`.
    fn table(f: impl Fn(f32) -> f32) -> Curve {
        Curve::Lut((0..64).map(|i| f(i as f32 / 63.0)).collect())
    }

    /// osu!framework's OutQuint as 64 values (the chase of the draft's rotation).
    fn out_quint() -> Curve {
        table(|t| 1.0 - (1.0 - t).powi(5))
    }

    /// A table that goes past 1 (a peak of 1.03) and comes back to it, as an elastic one does.
    fn past_one() -> Curve {
        table(|t| {
            if t < 0.75 {
                1.03 * t / 0.75
            } else {
                1.03 - 0.12 * (t - 0.75)
            }
        })
    }

    fn timed(duration_ms: u32, curve: Option<Curve>) -> AnimationSpec {
        AnimationSpec {
            effect: Effect::Unspecified,
            duration_ms,
            curve,
            params: None,
            user_effect: None,
        }
    }

    fn spring(response: f32, damping_fraction: f32) -> UiAnimation {
        UiAnimation::Spring(UiSpring {
            response,
            damping_fraction,
        })
    }

    /// `binding` with a chase, a spin back and its milliseconds per degree.
    fn moving(
        binding: UiBinding,
        chase: Option<UiAnimation>,
        spin_back: Option<AnimationSpec>,
        spin_back_ms_per_degree: f32,
    ) -> UiBinding {
        UiBinding {
            chase,
            spin_back,
            spin_back_ms_per_degree,
            ..binding
        }
    }

    fn press_angle() -> UiBinding {
        binding(
            UiBindTarget::Rotation,
            UiInteraction::Press,
            UiInputComponent::Angle,
            vec![map(0.0, 1.0, -65.7, -64.7)],
        )
    }

    /// A ring whose dot holds `bindings`.
    fn holding(bindings: Vec<UiBinding>) -> UiNode {
        ring(UiNode {
            bindings,
            ..UiNode::new(UiNodeId(0))
        })
    }

    /// The dot's bindings as kokeWM takes the live cursor of `bindings`, in a session of
    /// version 5; or the detail of its refusal.
    fn taken(bindings: Vec<UiBinding>) -> Result<Vec<UiBinding>, String> {
        let changes = [declare_in(5, 0, 1, Some(live(holding(bindings), 0)))];
        let applied = CursorDeclarations::default().apply(&changes, &known);
        if let Some(refusal) = applied.refused.first() {
            return Err(refusal.detail.clone());
        }
        let Some(CursorDecl {
            look: CursorLook::Tree(root),
            ..
        }) = applied.declarations.get(CursorId(1))
        else {
            panic!("a tree cursor");
        };
        Ok(root.children[0].bindings.clone())
    }

    /// m8-stage5-freeze 1.4: a live tree's PRESS ANGLE binding may chase (a timed one along a
    /// 64-value table) and spin back (along a table past 1, kept as a track's is) with its
    /// milliseconds per degree, and a POINTER ANGLE binding may chase (a spring): taken as
    /// declared.
    #[test]
    fn a_live_press_angle_may_chase_and_spin_back() {
        let press = moving(
            press_angle(),
            Some(UiAnimation::Timed(timed(120, Some(out_quint())))),
            Some(timed(200, Some(past_one()))),
            400.0 / 960.0,
        );
        let pointer = moving(turning(Vec::new()), Some(spring(0.3, 1.0)), None, 0.0);
        let none = moving(
            binding(
                UiBindTarget::Rotation,
                UiInteraction::Press,
                UiInputComponent::Angle,
                Vec::new(),
            ),
            Some(UiAnimation::None),
            None,
            0.0,
        );
        for bindings in [vec![press], vec![pointer], vec![none]] {
            assert_eq!(taken(bindings.clone()), Ok(bindings));
        }
    }

    /// m8-stage5-freeze 1.4, 1.5: a chase and a spin back are an ANGLE binding's alone, a spin
    /// back a PRESS one's alone, and milliseconds per degree come with a spin back alone; one
    /// broken at a time refuses the cursor in its words. In a cursor at rest the same parts are
    /// refused too: the ANGLE ones by the angle's rule first (outside a live cursor's tree).
    #[test]
    fn a_chase_or_a_spin_back_is_an_angle_s_alone() {
        let chased = |b| moving(b, Some(spring(0.3, 1.0)), None, 0.0);
        let spun = |b| moving(b, None, Some(timed(200, None)), 0.0);
        let degrees = |b| moving(b, None, None, 0.5);
        let off = "a binding with a chase or a spin back but no angle";
        let pointer = "a binding with a spin back of the pointer's angle";
        let without = "a binding with milliseconds per degree but no spin back";
        let outside = "an angle outside a live cursor's tree";
        let breaking = [
            (
                chased(binding(
                    UiBindTarget::OffsetX,
                    UiInteraction::Press,
                    UiInputComponent::X,
                    Vec::new(),
                )),
                off,
                off,
            ),
            (
                spun(binding(
                    UiBindTarget::OffsetY,
                    UiInteraction::Press,
                    UiInputComponent::Length,
                    Vec::new(),
                )),
                off,
                off,
            ),
            (
                degrees(binding(
                    UiBindTarget::Scale,
                    UiInteraction::Pointer,
                    UiInputComponent::Speed,
                    Vec::new(),
                )),
                without,
                without,
            ),
            (spun(turning(Vec::new())), pointer, outside),
            (degrees(press_angle()), without, outside),
        ];
        let got = refused(
            breaking
                .iter()
                .map(|(b, ..)| live(holding(vec![b.clone()]), 0))
                .collect(),
        );
        let want: Vec<(u32, String)> = (0..)
            .zip(breaking.iter().map(|(_, words, _)| words.to_string()))
            .collect();
        assert_eq!(got, want);
        let at_rest = refused(
            breaking
                .iter()
                .map(|(b, ..)| cursor(CursorLook::Tree(Box::new(holding(vec![b.clone()])))))
                .collect(),
        );
        let want: Vec<(u32, String)> = (0..)
            .zip(breaking.iter().map(|(.., words)| words.to_string()))
            .collect();
        assert_eq!(at_rest, want);
    }

    /// m8-stage5-freeze 1.5 (judgment-log 132.2): a binding's own rules come before the numbers
    /// of its chase and spin back: NaN milliseconds per degree without a spin back, and a chase
    /// of a NaN spring off the angle, are refused by the rule (as the SDK, which does not read
    /// those numbers, refuses them); on a binding that may have them, NaN and infinities are
    /// `NotFinite`. A stage's numbers come first, as before; the rules of the tree's kind (a
    /// live tree's, the angle's target) come before a chase's or a spin back's (judgment-log
    /// 132.6's J-9069, the SDK's `CursorTree` alike).
    #[test]
    fn a_binding_s_rules_come_before_its_chase_s_and_spin_back_s_numbers() {
        let x = binding(
            UiBindTarget::OffsetX,
            UiInteraction::Press,
            UiInputComponent::X,
            Vec::new(),
        );
        let nan_spring = Some(spring(f32::NAN, 1.0));
        let spin = Some(timed(200, None));
        let cases = [
            (
                moving(press_angle(), None, None, f32::NAN),
                "a binding with milliseconds per degree but no spin back",
            ),
            (
                moving(x.clone(), nan_spring.clone(), None, 0.0),
                "a binding with a chase or a spin back but no angle",
            ),
            (
                moving(
                    UiBinding {
                        stages: vec![map(0.0, 1.0, f32::NAN, 1.0)],
                        ..x
                    },
                    nan_spring.clone(),
                    None,
                    0.0,
                ),
                "a map is not finite",
            ),
            (
                moving(
                    binding(
                        UiBindTarget::OffsetX,
                        UiInteraction::Pointer,
                        UiInputComponent::X,
                        Vec::new(),
                    ),
                    nan_spring.clone(),
                    None,
                    0.0,
                ),
                "a live cursor's tree with a binding of the pointer's X, Y or LENGTH",
            ),
            (
                moving(
                    binding(
                        UiBindTarget::OffsetX,
                        UiInteraction::WindowDrag,
                        UiInputComponent::X,
                        Vec::new(),
                    ),
                    None,
                    spin.clone(),
                    0.0,
                ),
                "a live cursor's tree with a binding of a window's drag or resize",
            ),
            (
                moving(
                    binding(
                        UiBindTarget::Opacity,
                        UiInteraction::Press,
                        UiInputComponent::Angle,
                        Vec::new(),
                    ),
                    nan_spring.clone(),
                    None,
                    0.0,
                ),
                "an angle that drives another target than the rotation",
            ),
            (
                moving(press_angle(), None, spin.clone(), f32::NAN),
                "a spin back's milliseconds per degree is not finite",
            ),
            (
                moving(press_angle(), None, spin, f32::INFINITY),
                "a spin back's milliseconds per degree is not finite",
            ),
            (
                moving(press_angle(), nan_spring, None, 0.0),
                "a spring's response is not finite",
            ),
        ];
        for (b, words) in cases {
            assert_eq!(taken(vec![b.clone()]), Err(words.to_string()), "{b:?}");
        }
    }

    /// m8-stage5-freeze 1.6 (judgment-log 132.2): a chase is clamped as a node's animation is
    /// (a spring's response 0.05..=5 s and damping fraction 0.1..=2, a timed one's duration to
    /// 5000 ms), a spin back's duration to 5000 ms, its milliseconds per degree to 0..=10; a
    /// curve kokeWM cannot follow refuses the cursor.
    #[test]
    fn a_chase_and_a_spin_back_are_clamped() {
        let got = taken(vec![moving(
            press_angle(),
            Some(spring(0.01, 3.0)),
            Some(timed(9000, Some(past_one()))),
            12.0,
        )]);
        assert_eq!(
            got,
            Ok(vec![moving(
                press_angle(),
                Some(spring(0.05, 2.0)),
                Some(timed(5000, Some(past_one()))),
                10.0,
            )])
        );
        assert_eq!(crate::ui::limits::MAX_SPIN_BACK_MS_PER_DEGREE, 10.0);
        let got = taken(vec![moving(
            press_angle(),
            Some(UiAnimation::Timed(timed(9000, None))),
            Some(timed(200, None)),
            -1.0,
        )]);
        assert_eq!(
            got,
            Ok(vec![moving(
                press_angle(),
                Some(UiAnimation::Timed(timed(5000, None))),
                Some(timed(200, None)),
                0.0,
            )])
        );
        let one_value = Some(Curve::Lut(vec![0.5]));
        for b in [
            moving(
                press_angle(),
                None,
                Some(timed(200, one_value.clone())),
                0.0,
            ),
            moving(
                press_angle(),
                Some(UiAnimation::Timed(timed(120, one_value))),
                None,
                0.0,
            ),
        ] {
            let refused = taken(vec![b]).expect_err("a curve of one value");
            assert!(
                refused.starts_with("a curve kokeWM cannot follow"),
                "{refused}"
            );
        }
    }
}
