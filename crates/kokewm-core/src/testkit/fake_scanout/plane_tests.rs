// SPDX-License-Identifier: GPL-3.0-or-later
//! The fake chain's planes (ADR-028 decision 7, m5a-tables 3.1): what each draw takes follows
//! the frame's flags, the elements' kinds and storage, the fake's planes and the refusals a
//! test injects; the frame's sync, GPU work and outcome follow what was taken.

use std::os::fd::OwnedFd;

use smithay::backend::allocator::Fourcc;
use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::{Format, Modifier};
use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::element::Kind;
use smithay::output::{Mode, Output, PhysicalProperties, Subpixel};
use smithay::utils::{Physical, Rectangle};

use super::{FakePlanes, FakeScanout, PlaneRefusal};
use crate::output::drm::{DrawnFrame, ScanoutChain};
use crate::output::{
    CursorOutcome, ElementOutcome, NotTakenAt, PlaneFlags, PrimaryOutcome, RenderingFallback,
    ScannedOut,
};
use crate::testkit::memfd::MemfdAllocator;
use crate::testkit::recording::RecordingRenderer;
use crate::testkit::scanout_elements::{ClientBuffers, PlaneElement};
use crate::testkit::tty_journal::{DeviceState, TtyEntry, TtyJournal};

const W: i32 = 64;
const H: i32 = 48;
const GREY: Color32F = Color32F::new(0.5, 0.5, 0.5, 1.0);
const WHITE: Color32F = Color32F::new(1.0, 1.0, 1.0, 1.0);

/// Every plane the fake has: the primary's, two overlays and the cursor's.
const ALL_PLANES: FakePlanes = FakePlanes {
    primary: true,
    overlays: 2,
    cursor: true,
};

const ALL_FLAGS: PlaneFlags = PlaneFlags {
    primary: true,
    overlay: true,
    cursor: true,
    skip_cursor_only_updates: false,
};

fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Physical> {
    Rectangle::new((x, y).into(), (w, h).into())
}

/// A 64x48 output's chain with every plane, its renderer, its journal and a client.
struct Rig {
    chain: FakeScanout<MemfdAllocator>,
    renderer: RecordingRenderer,
    journal: TtyJournal,
    buffers: ClientBuffers,
    _output: Output,
}

impl Rig {
    fn new() -> Self {
        Self::with_render_formats(FormatSet::from_iter([Format {
            code: Fourcc::Xrgb8888,
            modifier: Modifier::Linear,
        }]))
    }

    /// The rig, its chain's swapchain of the first of `render_formats` the renderer draws.
    fn with_render_formats(render_formats: FormatSet) -> Self {
        let output = Output::new(
            "fake-planes".into(),
            PhysicalProperties {
                size: (0, 0).into(),
                subpixel: Subpixel::Unknown,
                make: "kokeWM".into(),
                model: "test".into(),
                serial_number: String::new(),
            },
        );
        output.change_current_state(
            Some(Mode {
                size: (W, H).into(),
                refresh: 60_000,
            }),
            None,
            None,
            None,
        );
        let journal = TtyJournal::new();
        let mut chain = FakeScanout::new(
            &output,
            MemfdAllocator::new(),
            render_formats,
            journal.clone(),
            DeviceState::new(),
        );
        chain.set_planes(ALL_PLANES);
        Self {
            chain,
            renderer: RecordingRenderer::new(),
            journal,
            buffers: ClientBuffers::new(),
            _output: output,
        }
    }

    fn draw(&mut self, elements: &[PlaneElement], flags: PlaneFlags) -> DrawnFrame {
        self.chain
            .draw(&mut self.renderer, elements, flags)
            .expect("drawn")
    }

    /// Draws, queues and flips `elements` with `flags`.
    fn show(&mut self, elements: &[PlaneElement], flags: PlaneFlags) -> DrawnFrame {
        let drawn = self.draw(elements, flags);
        if drawn.changed {
            self.chain.queue().expect("queued");
            assert!(self.chain.flipped().expect("no error"));
        }
        drawn
    }

    /// Shows `elements` with `flags` until a draw has nothing to show, so that every buffer
    /// holds the scene and the next frame draws its damage only.
    ///
    /// # Panics
    /// If a draw still shows something after 8 draws.
    fn settle(&mut self, elements: &[PlaneElement], flags: PlaneFlags) {
        for _ in 0..8 {
            if !self.show(elements, flags).changed {
                return;
            }
        }
        panic!("the chain did not settle");
    }

    /// A client's buffer covering the output.
    fn fullscreen(&mut self) -> PlaneElement {
        PlaneElement::client(rect(0, 0, W, H), self.buffers.buffer())
    }

    /// A client's buffer in a window of the output.
    fn window(&mut self, geometry: Rectangle<i32, Physical>) -> PlaneElement {
        PlaneElement::client(geometry, self.buffers.buffer())
    }
}

fn background() -> PlaneElement {
    PlaneElement::new(Kind::Unspecified, rect(0, 0, W, H), GREY)
}

fn cursor() -> PlaneElement {
    PlaneElement::new(Kind::Cursor, rect(4, 4, 8, 8), WHITE)
}

fn scanned(element: &PlaneElement) -> ScannedOut {
    ScannedOut {
        id: element.id.clone(),
        buffer: element.buffer.clone().expect("a client buffer"),
    }
}

/// L2: each draw records the flags it was given, whatever it took.
#[test]
fn draws_record_their_flags() {
    let mut rig = Rig::new();
    let cursor_only = PlaneFlags {
        cursor: true,
        ..PlaneFlags::COMPOSITE
    };

    rig.draw(&[background()], PlaneFlags::COMPOSITE);
    rig.draw(&[background()], ALL_FLAGS);
    rig.draw(&[], cursor_only);

    assert_eq!(
        rig.chain.drawn_flags(),
        [PlaneFlags::COMPOSITE, ALL_FLAGS, cursor_only]
    );
}

/// L2 (m5a-plan F1): each frame queued records what its planes showed, in the order of the
/// queues; a frame drawn and not queued, or whose queue failed, records nothing.
#[test]
fn each_queued_frame_records_what_its_planes_showed() {
    let mut rig = Rig::new();
    let window = rig.fullscreen();
    let back = background();
    let pointer = cursor();

    rig.show(&[window.clone(), back.clone()], ALL_FLAGS);
    rig.draw(std::slice::from_ref(&back), ALL_FLAGS);
    rig.show(&[pointer.clone(), back.clone()], ALL_FLAGS);
    rig.draw(std::slice::from_ref(&back), PlaneFlags::COMPOSITE);
    rig.chain.fail_next_queue(super::CommitFailure::Kms);
    assert!(rig.chain.queue().is_err());

    let planes = rig.chain.queued_planes();
    assert_eq!(planes.len(), rig.chain.queued().len());
    let [scanned_out, composited] = planes else {
        panic!("two frames queued: {planes:?}");
    };
    assert_eq!(scanned_out.primary, Some(window.id.clone()));
    assert_eq!(scanned_out.allowed, ALL_FLAGS);
    assert_eq!(composited.primary, None);
    assert_eq!(composited.cursor, CursorOutcome::OnPlane);
    assert_eq!(
        composited.elements.get(&back.id),
        Some(&ElementOutcome::Rendering(None))
    );
}

/// A client buffer that covers the output, in front of everything the renderer would draw,
/// is scanned out on the primary plane: the renderer draws nothing, the frame's sync is
/// signaled and needs no fence, the elements behind it are not visible, and the frame on
/// screen shows the buffer (and holds it) until another frame replaces it.
#[test]
fn a_client_buffer_covering_the_output_is_scanned_out_on_the_primary_plane() {
    let mut rig = Rig::new();
    let window = rig.fullscreen();
    let back = background();
    let drawn_before = rig.renderer.frames().len();

    let drawn = rig.draw(&[window.clone(), back.clone()], ALL_FLAGS);

    assert!(drawn.changed && !drawn.rendered, "{drawn:?}");
    assert!(drawn.sync.is_reached() && !drawn.needs_sync);
    assert_eq!(
        drawn.planes.primary,
        PrimaryOutcome::Scanout(scanned(&window))
    );
    assert_eq!(drawn.planes.overlays, []);
    assert_eq!(drawn.planes.cursor, CursorOutcome::NotOffered);
    assert_eq!(
        drawn.planes.elements.get(&window.id),
        Some(&ElementOutcome::ZeroCopy)
    );
    assert_eq!(
        drawn.planes.elements.get(&back.id),
        Some(&ElementOutcome::Skipped),
        "behind the client buffer"
    );
    assert_eq!(rig.renderer.frames().len(), drawn_before, "no GPU work");
    assert_eq!(rig.journal.take(), [TtyEntry::Draw { full: false }]);
    rig.chain.queue().expect("queued");
    assert!(rig.chain.flipped().expect("no error"));
    assert_eq!(rig.chain.on_screen(), None, "no swapchain buffer");
    assert_eq!(rig.chain.on_screen_scanned_out(), [scanned(&window)]);

    let composited = rig.show(std::slice::from_ref(&back), ALL_FLAGS);
    assert!(composited.rendered);
    assert_eq!(composited.planes.primary, PrimaryOutcome::Composited);
    assert_eq!(rig.chain.on_screen_scanned_out(), []);
    assert_eq!(
        rig.journal.take(),
        [
            TtyEntry::Queue { modeset: true },
            TtyEntry::Flip,
            TtyEntry::Draw { full: true },
            TtyEntry::Queue { modeset: false },
            TtyEntry::Flip
        ],
        "the composited frame after a client buffer is drawn in full"
    );
}

/// A new commit of the client buffer on the primary plane is a frame without GPU work; the
/// same commit again is no frame.
#[test]
fn a_new_commit_on_the_primary_plane_is_a_frame_without_gpu_work() {
    let mut rig = Rig::new();
    let mut window = rig.fullscreen();
    rig.show(std::slice::from_ref(&window), ALL_FLAGS);

    window.commit(rig.buffers.buffer());
    let committed = rig.show(std::slice::from_ref(&window), ALL_FLAGS);
    let again = rig.draw(std::slice::from_ref(&window), ALL_FLAGS);

    assert!(committed.changed && !committed.rendered);
    assert_eq!(
        committed.planes.primary,
        PrimaryOutcome::Scanout(scanned(&window))
    );
    assert!(!again.changed, "nothing changed");
}

/// What keeps a client buffer off the primary plane: the flags, the planes, its storage,
/// something visible behind it (it is not the last element left), and something the
/// renderer draws in front of it. It is then composited with no reason (no plane was tried).
#[test]
fn the_primary_plane_takes_only_what_the_flags_the_plane_and_the_element_allow() {
    let no_primary = PlaneFlags {
        primary: false,
        ..ALL_FLAGS
    };
    for case in ["flags", "plane", "storage", "behind", "in front"] {
        let mut rig = Rig::new();
        rig.chain.set_planes(FakePlanes {
            overlays: 0,
            ..ALL_PLANES
        });
        let mut window = rig.fullscreen();
        let mut flags = ALL_FLAGS;
        let mut elements = Vec::new();
        match case {
            "flags" => flags = no_primary,
            "plane" => rig.chain.set_planes(FakePlanes {
                primary: false,
                overlays: 0,
                ..ALL_PLANES
            }),
            "storage" => window.buffer = None,
            "behind" => window.geometry = rect(0, 0, W, H - 1),
            "in front" => elements.push(PlaneElement::new(
                Kind::Unspecified,
                rect(10, 10, 4, 4),
                WHITE,
            )),
            _ => unreachable!(),
        }
        elements.push(window.clone());
        if case == "behind" {
            elements.push(background());
        }

        let drawn = rig.draw(&elements, flags);

        assert_eq!(drawn.planes.primary, PrimaryOutcome::Composited, "{case}");
        assert!(drawn.rendered, "{case}");
        assert!(
            matches!(
                drawn.planes.elements.get(&window.id),
                Some(ElementOutcome::Rendering(None))
            ),
            "{case}: {:?}",
            drawn.planes.elements
        );
    }
}

/// As Smithay's `render_frame` (`:1918-1969`, `:1999-2018`), the primary plane is tried for
/// the last element left, the one that covers the output opaquely or else the back-most
/// visible one, whatever its kind and size (the fake's clear color, as `KmsScanout`'s, is
/// opaque black, so the CRTC's background around a smaller buffer matches it): only the
/// overlay and the cursor planes read the kind. With the flag a client buffer of
/// `Kind::Unspecified` is taken; so is a window that does not cover the output with nothing
/// visible behind it.
#[test]
fn the_primary_plane_takes_the_last_element_left_whatever_its_kind_and_size() {
    for case in [
        "unspecified",
        "unspecified in front of the background",
        "smaller",
    ] {
        let mut rig = Rig::new();
        let mut window = rig.fullscreen();
        let mut elements = Vec::new();
        match case {
            "unspecified" => window.kind = Kind::Unspecified,
            "unspecified in front of the background" => {
                window.kind = Kind::Unspecified;
                elements.push(background());
            }
            "smaller" => window.geometry = rect(0, 4, W, H - 4),
            _ => unreachable!(),
        }
        elements.insert(0, window.clone());

        let drawn = rig.draw(&elements, ALL_FLAGS);

        assert_eq!(
            drawn.planes.primary,
            PrimaryOutcome::Scanout(scanned(&window)),
            "{case}"
        );
        assert!(!drawn.rendered, "{case}");
        for behind in &elements[1..] {
            assert_eq!(
                drawn.planes.elements.get(&behind.id),
                Some(&ElementOutcome::Skipped),
                "{case}: occluded"
            );
        }
    }
}

/// L2 of the plane policy on the fake (CP-M5a-1 C2-1): Smithay tries the primary plane for
/// the last element left whatever its kind, so the flags of `output::planes::decide` must keep
/// it off where the frame has no tried primary candidate. Here the back-most element is a
/// client buffer of `Kind::Unspecified` (a window that is no candidate: maximized, or a
/// fullscreen one the policy refused), which the plane would take with the flag; with
/// `decide`'s flags it stays composited — without a candidate, with a refused one, and with
/// overlay candidates only (the video on an overlay plane leaves the window the last element
/// the renderer has). With a tried candidate the flag rises and the candidate is taken.
#[test]
fn decide_keeps_the_primary_plane_off_without_a_tried_primary_candidate() {
    use crate::output::planes::{
        Capture, Depth, EncodeFacts, FrameFacts, OutputFacts, PlaneSettings, SourceBuffer,
        SourceFacts, decide,
    };
    use koke_color::{OutputColor, ScanoutEligibility};
    use koke_geom::Transform;

    let output = OutputFacts {
        encode: EncodeFacts::of(&OutputColor::Sdr.encode_plan()),
        lut: None,
        depth: Depth::Bits8,
        transform: Transform::Normal,
        capture: Capture::None,
        indicator: false,
        locked: false,
        cursor_plane: None,
        cursor_plane_hdr_verified: false,
        cursor_rest: None,
        cursor_throttled: false,
        settings: PlaneSettings {
            direct: true,
            overlay: true,
            rgb10: false,
            hdr10: false,
            cursor_plane: true,
            hdr_cursor_plane: false,
        },
    };
    let rgb8 = SourceFacts {
        buffer: SourceBuffer::Dmabuf(ScanoutEligibility::Eligible),
        visual_identity: true,
        uses_layer: false,
        lock_surface: false,
    };
    let frame = |primary_candidate, overlay_candidates| FrameFacts {
        framebuffer_effect: false,
        post_pass: false,
        cursor: crate::output::planes::CursorFacts::Hidden,
        cursor_corrected: false,
        cursor_decoration: false,
        primary_candidate,
        overlay_candidates,
    };
    let refused = SourceFacts {
        visual_identity: false,
        ..rgb8
    };
    let mut taken = Vec::new();
    for (case, facts) in [
        ("no candidate", frame(None, Vec::new())),
        ("a refused candidate", frame(Some(refused), Vec::new())),
        ("overlay candidates only", frame(None, vec![rgb8])),
    ] {
        let mut rig = Rig::new();
        let mut window = rig.fullscreen();
        window.kind = Kind::Unspecified;
        let elements = match case {
            // A maximized window, without a wallpaper and with the panel hidden: the last
            // element left, which does not cover the output.
            "no candidate" => {
                window.geometry = rect(0, 4, W, H - 4);
                vec![window.clone()]
            }
            "a refused candidate" => vec![window.clone(), background()],
            _ => vec![rig.window(rect(8, 8, 16, 16)), window.clone()],
        };
        let wish = decide(&output, &facts);

        let drawn = rig.draw(&elements, wish.flags);

        if drawn.planes.primary != PrimaryOutcome::Composited {
            taken.push(case);
            continue;
        }
        assert_eq!(
            drawn.planes.elements.get(&window.id),
            Some(&ElementOutcome::Rendering(None)),
            "{case}: {wish:?}"
        );
        if case == "overlay candidates only" {
            assert_eq!(drawn.planes.overlays, [scanned(&elements[0])], "{case}");
        }
    }
    assert_eq!(taken, [] as [&str; 0], "the primary plane took the window");

    let mut rig = Rig::new();
    let candidate = rig.fullscreen();
    let wish = decide(&output, &frame(Some(rgb8), Vec::new()));
    let drawn = rig.draw(&[candidate.clone(), background()], wish.flags);
    assert_eq!(
        drawn.planes.primary,
        PrimaryOutcome::Scanout(scanned(&candidate))
    );
}

/// A refusal injected into the next draw: the plane does not take what it would have, the
/// renderer composites it with the reason (without an overlay plane to try next), and the
/// draw after it takes it again.
#[test]
fn an_injected_primary_refusal_composites_the_buffer_once_with_its_reason() {
    for reason in [
        RenderingFallback::FormatUnsupported,
        RenderingFallback::ScanoutFailed,
    ] {
        let mut rig = Rig::new();
        rig.chain.set_planes(FakePlanes {
            overlays: 0,
            ..ALL_PLANES
        });
        let window = rig.fullscreen();
        rig.chain.refuse_next(PlaneRefusal::Primary(reason));

        let refused = rig.show(std::slice::from_ref(&window), ALL_FLAGS);
        let taken = rig.show(std::slice::from_ref(&window), ALL_FLAGS);

        assert_eq!(refused.planes.primary, PrimaryOutcome::Composited);
        assert!(refused.rendered);
        assert_eq!(
            refused.planes.elements.get(&window.id),
            Some(&ElementOutcome::Rendering(Some(reason)))
        );
        assert_eq!(
            taken.planes.primary,
            PrimaryOutcome::Scanout(scanned(&window))
        );
    }
}

/// CP-M5a-1 C2-2: as Smithay (`:2879-2937`), a client buffer the primary plane refuses is
/// tried on the cursor and overlay planes next: an overlay plane scans it out (the primary
/// plane then composites what is left, here nothing); with the overlay refusing as well it is
/// composited with the first refusal's reason, the primary plane's.
#[test]
fn a_buffer_the_primary_plane_refuses_is_tried_on_an_overlay() {
    let primary = RenderingFallback::FormatUnsupported;
    let mut rig = Rig::new();
    let window = rig.fullscreen();
    rig.chain.refuse_next(PlaneRefusal::Primary(primary));

    let drawn = rig.draw(std::slice::from_ref(&window), ALL_FLAGS);

    assert_eq!(drawn.planes.primary, PrimaryOutcome::Composited);
    assert_eq!(drawn.planes.overlays, [scanned(&window)]);
    assert_eq!(
        drawn.planes.elements.get(&window.id),
        Some(&ElementOutcome::ZeroCopy)
    );

    rig.chain.refuse_next(PlaneRefusal::Primary(primary));
    rig.chain
        .refuse_next(PlaneRefusal::Overlay(RenderingFallback::ScanoutFailed));
    let refused = rig.draw(std::slice::from_ref(&window), ALL_FLAGS);

    assert_eq!(refused.planes.primary, PrimaryOutcome::Composited);
    assert_eq!(refused.planes.overlays, []);
    assert!(refused.rendered);
    assert_eq!(
        refused.planes.elements.get(&window.id),
        Some(&ElementOutcome::Rendering(Some(primary)))
    );
}

/// CP-M5a-1 C2-3: an element hides what is behind it only where it is opaque (Smithay's
/// `render_frame`, `:1873-1960`). A translucent client buffer covering the output in front of
/// a backdrop leaves the backdrop visible: both are drawn, or the buffer goes to an overlay
/// plane and the backdrop is composited; nothing is skipped.
#[test]
fn a_translucent_buffer_covering_the_output_hides_nothing() {
    for overlays in [0, 2] {
        let mut rig = Rig::new();
        rig.chain.set_planes(FakePlanes {
            overlays,
            ..ALL_PLANES
        });
        let mut front = rig.fullscreen();
        front.color = Color32F::new(0.0, 1.0, 0.0, 0.5);
        let back = background();

        let drawn = rig.draw(&[front.clone(), back.clone()], ALL_FLAGS);

        assert_eq!(
            drawn.planes.primary,
            PrimaryOutcome::Composited,
            "{overlays}"
        );
        assert!(drawn.rendered, "{overlays}");
        let expected_front = if overlays == 0 {
            ElementOutcome::Rendering(None)
        } else {
            ElementOutcome::ZeroCopy
        };
        assert_eq!(
            drawn.planes.elements.get(&front.id),
            Some(&expected_front),
            "{overlays}"
        );
        assert_eq!(
            drawn.planes.elements.get(&back.id),
            Some(&ElementOutcome::Rendering(None)),
            "{overlays}: the backdrop is drawn"
        );
    }
}

/// CP-M5a-1 C2-3: the visible elements are those the opaque regions of the visible elements
/// in front of them do not hide (Smithay's `render_frame`, `:1873-1960`), before any plane is
/// assigned: behind one that covers the output opaquely, also one the renderer draws, and
/// behind several that cover it together, the elements are skipped, and the primary plane is
/// tried for the last element left.
#[test]
fn elements_hidden_by_opaque_regions_in_front_are_skipped() {
    let mut rig = Rig::new();
    let cover = PlaneElement::new(Kind::Unspecified, rect(0, 0, W, H), WHITE);
    let hidden = rig.fullscreen();

    let drawn = rig.draw(&[cover.clone(), hidden.clone(), background()], ALL_FLAGS);

    assert_eq!(drawn.planes.primary, PrimaryOutcome::Composited);
    assert_eq!(
        drawn.planes.elements.get(&cover.id),
        Some(&ElementOutcome::Rendering(None))
    );
    assert_eq!(
        drawn.planes.elements.get(&hidden.id),
        Some(&ElementOutcome::Skipped),
        "behind an opaque element covering the output"
    );

    let mut rig = Rig::new();
    let mut left = rig.window(rect(0, 0, W / 2, H));
    left.kind = Kind::Unspecified;
    let right = rig.window(rect(W / 2, 0, W - W / 2, H));
    let hidden = rig.fullscreen();
    rig.chain.set_planes(FakePlanes {
        overlays: 1,
        ..ALL_PLANES
    });

    let drawn = rig.draw(&[right.clone(), left.clone(), hidden.clone()], ALL_FLAGS);

    assert_eq!(
        drawn.planes.elements.get(&hidden.id),
        Some(&ElementOutcome::Skipped),
        "behind two opaque halves of the output"
    );
    assert_eq!(drawn.planes.overlays, [scanned(&right)]);
    assert_eq!(
        drawn.planes.primary,
        PrimaryOutcome::Scanout(scanned(&left)),
        "the left half is the last element left"
    );
}

/// Client buffers that do not cover the output go to the overlay planes, front first, as
/// many as the fake has, unless the renderer draws something in front of them that overlaps
/// them; the rest is composited. A frame that changes an overlay only is no GPU work.
#[test]
fn client_buffers_go_to_the_overlay_planes_the_fake_has() {
    let mut rig = Rig::new();
    let mut front = rig.window(rect(0, 0, 16, 16));
    let middle = rig.window(rect(20, 0, 16, 16));
    let last = rig.window(rect(40, 0, 16, 16));
    let back = background();
    let elements =
        |front: &PlaneElement| [front.clone(), middle.clone(), last.clone(), back.clone()];

    let drawn = rig.show(&elements(&front), ALL_FLAGS);
    rig.settle(&elements(&front), ALL_FLAGS);

    assert_eq!(drawn.planes.primary, PrimaryOutcome::Composited);
    assert_eq!(
        drawn.planes.overlays,
        [scanned(&front), scanned(&middle)],
        "two overlay planes"
    );
    assert_eq!(
        drawn.planes.elements.get(&last.id),
        Some(&ElementOutcome::Rendering(None))
    );
    front.commit(rig.buffers.buffer());
    let overlay_only = rig.show(&elements(&front), ALL_FLAGS);
    assert!(overlay_only.changed && !overlay_only.rendered);
    assert_eq!(overlay_only.planes.overlays[0], scanned(&front));

    rig.chain
        .refuse_next(PlaneRefusal::Overlay(RenderingFallback::ScanoutFailed));
    let refused = rig.show(&elements(&front), ALL_FLAGS);
    assert_eq!(refused.planes.overlays, []);
    assert_eq!(
        refused.planes.elements.get(&front.id),
        Some(&ElementOutcome::Rendering(Some(
            RenderingFallback::ScanoutFailed
        )))
    );

    let covered = PlaneElement::new(Kind::Unspecified, rect(10, 10, 4, 4), WHITE);
    let mut with_cover = vec![covered];
    with_cover.extend(elements(&front));
    let drawn = rig.show(&with_cover, ALL_FLAGS);
    assert_eq!(
        drawn.planes.overlays,
        [scanned(&middle), scanned(&last)],
        "the front window has a drawn element over it"
    );
}

/// The cursor (the front-most visible `Kind::Cursor` element): on the cursor plane where the
/// flags allow it and the fake has one; composited when they do not; not taken, at the
/// point a test injects, when the plane refuses it; and not offered without one.
#[test]
fn the_cursor_outcome_follows_the_flags_the_plane_and_the_refusals() {
    let no_cursor = PlaneFlags {
        cursor: false,
        ..ALL_FLAGS
    };
    let mut rig = Rig::new();
    let pointer = cursor();
    let scene = [pointer.clone(), background()];

    let on_plane = rig.show(&scene, ALL_FLAGS);
    rig.settle(&scene, ALL_FLAGS);
    rig.chain
        .refuse_next(PlaneRefusal::Cursor(NotTakenAt::Test));
    let refused = rig.show(&scene, ALL_FLAGS);
    let composited = rig.show(&scene, no_cursor);
    let none = rig.show(&[background()], ALL_FLAGS);
    rig.chain.set_planes(FakePlanes {
        cursor: false,
        ..ALL_PLANES
    });
    let without_plane = rig.show(&scene, ALL_FLAGS);

    assert_eq!(on_plane.planes.cursor, CursorOutcome::OnPlane);
    assert_eq!(
        on_plane.planes.elements.get(&pointer.id),
        Some(&ElementOutcome::ZeroCopy)
    );
    assert_eq!(composited.planes.cursor, CursorOutcome::Composited);
    assert_eq!(
        refused.planes.cursor,
        CursorOutcome::NotTaken(NotTakenAt::Test)
    );
    assert_eq!(
        refused.planes.elements.get(&pointer.id),
        Some(&ElementOutcome::Rendering(None))
    );
    assert!(
        refused.rendered,
        "the renderer draws the refused cursor at once"
    );
    assert_eq!(none.planes.cursor, CursorOutcome::NotOffered);
    assert_eq!(
        without_plane.planes.cursor,
        CursorOutcome::NotTaken(NotTakenAt::Claim)
    );
}

/// The cursor plane can be made to fail at each point of m5a-tables 2.3; the cursor is then
/// composited by the same draw, and the next draw takes it again.
#[test]
fn the_cursor_plane_fails_at_each_injected_point() {
    for at in [
        NotTakenAt::Claim,
        NotTakenAt::Allocate,
        NotTakenAt::Export,
        NotTakenAt::Copy,
        NotTakenAt::Test,
    ] {
        let mut rig = Rig::new();
        let scene = [cursor(), background()];
        rig.chain.refuse_next(PlaneRefusal::Cursor(at));

        let refused = rig.show(&scene, ALL_FLAGS);
        let taken = rig.show(&scene, ALL_FLAGS);

        assert_eq!(refused.planes.cursor, CursorOutcome::NotTaken(at));
        assert_eq!(taken.planes.cursor, CursorOutcome::OnPlane, "{at:?}");
    }
}

/// A cursor with a client buffer that no cursor plane takes may go to an overlay plane, as
/// Smithay tries `Kind::Cursor` elements on overlays (P1).
#[test]
fn a_cursor_with_a_client_buffer_can_go_to_an_overlay() {
    let mut rig = Rig::new();
    rig.chain.set_planes(FakePlanes {
        cursor: false,
        ..ALL_PLANES
    });
    let mut pointer = cursor();
    pointer.buffer = Some(rig.buffers.buffer());

    let drawn = rig.show(&[pointer.clone(), background()], ALL_FLAGS);

    assert_eq!(drawn.planes.cursor, CursorOutcome::OnOverlay);
    assert_eq!(drawn.planes.overlays, [scanned(&pointer)]);
}

/// Elements not visible on the output are skipped: outside it, or made invisible by the
/// test (as occluded ones are); the renderer does not draw them.
#[test]
fn invisible_elements_are_skipped() {
    let mut rig = Rig::new();
    let outside = PlaneElement::new(Kind::Unspecified, rect(W, 0, 8, 8), WHITE);
    let hidden = rig.fullscreen();
    rig.chain.set_skipped([hidden.id.clone()]);

    let drawn = rig.draw(&[hidden.clone(), outside.clone(), background()], ALL_FLAGS);

    assert_eq!(drawn.planes.primary, PrimaryOutcome::Composited);
    for element in [&hidden, &outside] {
        assert_eq!(
            drawn.planes.elements.get(&element.id),
            Some(&ElementOutcome::Skipped)
        );
    }
}

/// The composited frames' planes are as before M5a: with `PlaneFlags::COMPOSITE`, or a fake
/// without planes, every visible element is rendered and nothing is scanned out.
#[test]
fn composited_frames_take_no_plane() {
    for (planes, flags) in [
        (ALL_PLANES, PlaneFlags::COMPOSITE),
        (FakePlanes::default(), ALL_FLAGS),
    ] {
        let mut rig = Rig::new();
        rig.chain.set_planes(planes);
        let window = rig.fullscreen();
        let pointer = cursor();

        let drawn = rig.draw(&[pointer.clone(), window.clone()], flags);

        assert_eq!(drawn.planes.primary, PrimaryOutcome::Composited);
        assert_eq!(drawn.planes.overlays, []);
        for element in [&pointer, &window] {
            assert_eq!(
                drawn.planes.elements.get(&element.id),
                Some(&ElementOutcome::Rendering(None)),
                "{planes:?} {flags:?}"
            );
        }
    }
}

/// The server's side of the buffer a fixture's client committed last on its only toplevel.
fn buffer_of(
    fixture: &crate::testkit::fixture::Fixture,
) -> smithay::backend::renderer::utils::Buffer {
    let (_, record) = fixture
        .state()
        .windows()
        .iter()
        .next()
        .expect("the toplevel");
    let toplevel = record.window().toplevel().expect("a Wayland toplevel");
    smithay::backend::renderer::utils::with_renderer_surface_state(toplevel.wl_surface(), |s| {
        s.buffer().cloned()
    })
    .flatten()
    .expect("the committed buffer")
}

/// The planes take no shm buffer (wave 1's D1 review): Smithay's framebuffer exporter imports
/// only dmabufs (`exporter/gbm.rs`, `can_add_framebuffer`), so a client's shm buffer is
/// composited with no reason, on the primary plane as on an overlay; the cursor plane, which
/// copies shm ARGB8888 into its own buffer, still takes a cursor of one.
#[test]
fn the_primary_and_overlay_planes_take_no_shm_buffer() {
    let mut fixture = crate::testkit::fixture::Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    fixture
        .map_toplevel(&mut client)
        .expect("a toplevel with an shm buffer");
    let shm = buffer_of(&fixture);
    let mut rig = Rig::new();
    let fullscreen = PlaneElement::client(rect(0, 0, W, H), shm.clone());
    let window = PlaneElement::client(rect(0, 0, 16, 16), shm.clone());
    let mut pointer = cursor();
    pointer.buffer = Some(shm);

    let primary = rig.show(&[fullscreen.clone(), background()], ALL_FLAGS);
    let overlay = rig.show(&[window.clone(), background()], ALL_FLAGS);
    rig.chain.set_planes(FakePlanes {
        cursor: false,
        ..ALL_PLANES
    });
    let cursor_overlay = rig.show(&[pointer.clone(), background()], ALL_FLAGS);

    assert_eq!(primary.planes.primary, PrimaryOutcome::Composited);
    assert_eq!(
        primary.planes.elements.get(&fullscreen.id),
        Some(&ElementOutcome::Rendering(None))
    );
    assert_eq!(overlay.planes.overlays, []);
    assert_eq!(
        overlay.planes.elements.get(&window.id),
        Some(&ElementOutcome::Rendering(None))
    );
    assert_eq!(cursor_overlay.planes.overlays, []);
    assert_eq!(
        cursor_overlay.planes.cursor,
        CursorOutcome::NotTaken(NotTakenAt::Claim)
    );
}

/// B1-1: a chain that copies the cursor as Smithay does takes a cursor of a client's shm
/// ARGB8888 buffer only while its rows are packed (`copy_element_to_cursor_bo` copies
/// `stride` bytes a row into the plane's buffer, unchecked: padding would show as pixels);
/// one of padded rows is not taken, at `Copy`.
#[test]
fn a_cursor_copied_like_smithay_needs_packed_shm_rows() {
    use crate::testkit::client::ShmContents;
    for (what, contents, outcome) in [
        ("packed", ShmContents::Zero, CursorOutcome::OnPlane),
        (
            "padded",
            ShmContents::Pattern,
            CursorOutcome::NotTaken(NotTakenAt::Copy),
        ),
    ] {
        let mut fixture = crate::testkit::fixture::Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        fixture
            .map_toplevel_with(&mut client, contents, |_, _| Ok(()))
            .expect("a toplevel with an shm buffer");
        let mut rig = Rig::new();
        rig.chain.copy_cursor_like_smithay((W, W).into());
        let mut pointer = PlaneElement::new(Kind::Cursor, rect(0, 0, W, H), WHITE);
        pointer.buffer = Some(buffer_of(&fixture));

        let drawn = rig.show(&[pointer, background()], ALL_FLAGS);

        assert_eq!(drawn.planes.cursor, outcome, "{what}");
    }
}

/// `SKIP_CURSOR_ONLY_UPDATES` (Smithay's `render_frame`, `:2387-2404`): a frame that would only
/// move the cursor on its plane is not queued, and the cursor stays where the screen shows
/// it; a frame with anything else to show carries the cursor's move. Without the flag, the
/// move alone is a frame.
#[test]
fn skip_cursor_only_updates_drops_a_frame_that_only_moves_the_cursor_plane() {
    let skip = PlaneFlags {
        skip_cursor_only_updates: true,
        ..ALL_FLAGS
    };
    let mut rig = Rig::new();
    let mut pointer = cursor();
    let mut back = background();
    rig.settle(&[pointer.clone(), back.clone()], skip);

    pointer.move_by(3, 0);
    let skipped = rig.draw(&[pointer.clone(), back.clone()], skip);
    assert!(!skipped.changed, "a cursor-only update is skipped");
    assert_eq!(rig.chain.on_screen_cursor(), Some(rect(4, 4, 8, 8)));

    back.commit.increment();
    let carried = rig.show(&[pointer.clone(), back.clone()], skip);
    assert!(carried.changed && carried.rendered);
    assert_eq!(rig.chain.on_screen_cursor(), Some(rect(7, 4, 8, 8)));

    // Every buffer catches up with the background's commit first.
    rig.settle(&[pointer.clone(), back.clone()], skip);
    pointer.move_by(3, 0);
    let moved = rig.show(&[pointer.clone(), back.clone()], ALL_FLAGS);
    assert!(
        moved.changed && !moved.rendered,
        "without the flag: a frame"
    );
    assert_eq!(rig.chain.on_screen_cursor(), Some(rect(10, 4, 8, 8)));
}

/// Smithay's primary plane without `ALLOW_PRIMARY_PLANE_SCANOUT_ANY` (`:2993-3007`, m5a-plan
/// 3 の 2): it takes a client dmabuf only if the dmabuf's fourcc, made opaque, and modifier
/// are the swapchain buffers' (XRGB8888 LINEAR here), and composites another one without a
/// reason (the overlays are not allowed: one would take it). The chain tells its swapchain
/// buffers' format once a frame was drawn.
#[test]
fn the_primary_plane_takes_a_client_dmabuf_only_in_the_swapchains_format() {
    use crate::testkit::client::{DmabufCreate, DmabufSpec, DmabufSpecPlane};
    let format = |code, modifier| Format { code, modifier };
    let linear = format(Fourcc::Xrgb8888, Modifier::Linear);
    let x_tiled = format(Fourcc::Xrgb8888, Modifier::I915_x_tiled);
    let alpha = format(Fourcc::Argb8888, Modifier::Linear);
    let mut fixture = crate::testkit::fixture::Fixture::new().expect("a fixture");
    let main_device = fixture.dmabuf_main_device();
    fixture
        .state_mut()
        .advertise_dmabuf(main_device, &FormatSet::from_iter([linear, x_tiled, alpha]))
        .expect("the dmabuf global");
    let mut client = fixture.connect().expect("a client");
    let toplevel = client.create_toplevel().expect("a toplevel");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let mut rig = Rig::new();
    assert_eq!(rig.chain.swapchain_format(), None, "nothing drawn yet");

    for (i, (format, taken)) in [(x_tiled, false), (linear, true), (alpha, true)]
        .into_iter()
        .enumerate()
    {
        let (read, write): (OwnedFd, OwnedFd) = rustix::pipe::pipe().expect("a pipe");
        rustix::io::write(&write, b"x").expect("the fence signals");
        let buffer = client
            .create_dmabuf_with(
                DmabufSpec {
                    width: W,
                    height: H,
                    fourcc: format.code as u32,
                    modifier: u64::from(format.modifier),
                    planes: vec![DmabufSpecPlane {
                        fd: read,
                        offset: 0,
                        stride: (W * 4).unsigned_abs(),
                    }],
                },
                DmabufCreate::Immediate,
            )
            .expect("a dmabuf");
        if i == 0 {
            client.ack_configure_and_attach_buffer(toplevel, buffer)
        } else {
            client.attach_buffer(toplevel, buffer)
        }
        .expect("the commit");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        fixture.settle(&mut [&mut client]).expect("settled");
        let window = PlaneElement::client(rect(0, 0, W, H), buffer_of(&fixture));

        let primary_only = PlaneFlags {
            overlay: false,
            cursor: false,
            ..ALL_FLAGS
        };
        let drawn = rig.show(&[window.clone(), background()], primary_only);

        if taken {
            assert_eq!(
                drawn.planes.primary,
                PrimaryOutcome::Scanout(scanned(&window)),
                "{format:?}"
            );
        } else {
            assert_eq!(drawn.planes.primary, PrimaryOutcome::Composited);
            assert_eq!(
                drawn.planes.elements.get(&window.id),
                Some(&ElementOutcome::Rendering(None)),
                "{format:?}"
            );
        }
        assert_eq!(rig.chain.swapchain_format(), Some(linear), "{format:?}");
    }
}

/// cp-m5a-3-review E1-3: as Smithay, which makes no framebuffer of a client dmabuf without an
/// explicit modifier (`framebuffer_from_wayland_buffer`), the fake composites one of the
/// implicit modifier (`INVALID`) with no reason, on the primary plane (even of a swapchain of
/// that pair) as on an overlay: it is not scanned out, so not held, nor `ZERO_COPY`.
#[test]
fn a_client_dmabuf_of_the_implicit_modifier_is_composited() {
    use crate::testkit::client::{DmabufCreate, DmabufSpec, DmabufSpecPlane};
    let implicit = Format {
        code: Fourcc::Xrgb8888,
        modifier: Modifier::Invalid,
    };
    let mut fixture = crate::testkit::fixture::Fixture::new().expect("a fixture");
    let main_device = fixture.dmabuf_main_device();
    fixture
        .state_mut()
        .advertise_dmabuf(main_device, &FormatSet::from_iter([implicit]))
        .expect("the dmabuf global");
    let mut client = fixture.connect().expect("a client");
    let toplevel = client.create_toplevel().expect("a toplevel");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let (read, write): (OwnedFd, OwnedFd) = rustix::pipe::pipe().expect("a pipe");
    rustix::io::write(&write, b"x").expect("the fence signals");
    let buffer = client
        .create_dmabuf_with(
            DmabufSpec {
                width: W,
                height: H,
                fourcc: implicit.code as u32,
                modifier: u64::from(implicit.modifier),
                planes: vec![DmabufSpecPlane {
                    fd: read,
                    offset: 0,
                    stride: (W * 4).unsigned_abs(),
                }],
            },
            DmabufCreate::Immediate,
        )
        .expect("a dmabuf");
    client
        .ack_configure_and_attach_buffer(toplevel, buffer)
        .expect("the commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.settle(&mut [&mut client]).expect("settled");
    let dmabuf = buffer_of(&fixture);
    let mut rig = Rig::with_render_formats(FormatSet::from_iter([implicit]));
    let fullscreen = PlaneElement::client(rect(0, 0, W, H), dmabuf.clone());
    let window = PlaneElement::client(rect(0, 0, 16, 16), dmabuf);

    let primary = rig.show(&[fullscreen.clone(), background()], ALL_FLAGS);
    let overlay = rig.show(&[window.clone(), background()], ALL_FLAGS);

    assert_eq!(primary.planes.primary, PrimaryOutcome::Composited);
    assert_eq!(
        primary.planes.elements.get(&fullscreen.id),
        Some(&ElementOutcome::Rendering(None))
    );
    assert_eq!(overlay.planes.overlays, []);
    assert_eq!(
        overlay.planes.elements.get(&window.id),
        Some(&ElementOutcome::Rendering(None))
    );
}
