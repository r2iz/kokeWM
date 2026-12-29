// SPDX-License-Identifier: GPL-3.0-or-later
//! What the rules of `[[capture.hide]]` keep from the captures (ADR-045): an output's captures
//! are drawn from a scene with the hidden windows and panels black, apart from what the output
//! shows; a hidden window's own captures are black; the rules follow the names.

use std::os::unix::net::UnixStream;
use std::rc::Rc;

use koke_geom::{GlobalLogical, Homography, Point};
use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::element::{Element as _, Id};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::utils::Rectangle;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::Layer;

use super::*;
use crate::app::client::ClientCaps;
use crate::capture::Audience;
use crate::config::ModContext;
use crate::elements::declared::{
    NodeContent, NodePicture, SceneDeclared, SceneNode, SceneNodeWindow,
};
use crate::elements::effect::{SdfShape, ThumbnailKey};
use crate::elements::fold::{Fold, FoldLine};
use crate::elements::folded::{Lying, SceneFold};
use crate::elements::overlay::{OverlayCache, output_elements, redacted_elements};
use crate::elements::scanout::ScanoutShapeElement;
use crate::elements::scene::{
    OutputElement, SceneCover, SceneCube, SceneFace, SceneMiniature, SceneOverview, SceneSnapshot,
    SceneThumbnail,
};
use crate::elements::withheld::Withheld;
use crate::input::DeviceId;
use crate::input::touch::FingerAction;
use crate::output::capture::CaptureOutcome;
use crate::testkit::client::{
    ClientToplevel, LayerSpec, PopupParent, PopupSpec, SourceEvent, TextInputRequest,
};
use crate::testkit::input_codes::BTN_LEFT;
use crate::testkit::recording::RecordingRenderer;

const SECRET: &str = "org.example.Secret";
const HIDE_SECRET: &str = "[[capture.hide]]\napp_id = \"org.example.Secret\"\n";

/// A session with the configuration `rules`.
struct Hiding {
    fixture: Fixture,
    dir: tempfile::TempDir,
}

impl Hiding {
    fn new(rules: &str) -> Self {
        Self::on(Fixture::new().expect("a fixture"), rules)
    }

    fn on(fixture: Fixture, rules: &str) -> Self {
        let mut hiding = Self {
            fixture,
            dir: tempfile::tempdir().expect("a directory"),
        };
        hiding.write(rules);
        let dir = hiding.dir.path().to_owned();
        let state = hiding.fixture.state_mut();
        state.start_config(Some(dir), ModContext::Tty);
        assert!(state.config_load().refused.is_none());
        hiding
    }

    fn write(&self, rules: &str) {
        std::fs::write(self.dir.path().join("config.toml"), rules).expect("a file");
    }

    fn reload(&mut self, rules: &str) {
        self.write(rules);
        self.fixture
            .state_mut()
            .reload_config()
            .expect("the configuration");
    }

    /// Maps a window (64x48) of `app_id`.
    fn window(&mut self, client: &mut TestClient, app_id: &str) -> ClientToplevel {
        let named = |client: &mut TestClient, toplevel| client.set_app_id(toplevel, app_id);
        (self
            .fixture
            .map_toplevel_with(client, ShmContents::Zero, named))
        .expect("a window")
    }

    /// A client that captures the output, which draws a frame for it: the output's scene.
    fn captured(&mut self, grim: &mut TestClient) -> SceneSnapshot {
        let capture = grim.capture_output("fixture-1", false).expect("a session");
        settle(&mut self.fixture, &mut [grim]);
        grim.capture_frame(capture, 1280, 800).expect("a frame");
        settle(&mut self.fixture, &mut [grim]);
        self.scene()
    }

    fn scene(&mut self) -> SceneSnapshot {
        let id = self.fixture.output_id();
        self.fixture.state_mut().scene_for(id)
    }

    /// Where `scene`, drawn for the captures of `audience`, shows a client's contents and where
    /// black in their place, front to back.
    fn drawn(&self, scene: &SceneSnapshot, audience: Audience) -> (Vec<Place>, Vec<Place>) {
        let mut captures = scene.redacted.iter().filter(|r| r.audience == audience);
        let redacted = captures.next().expect("captures something is hidden from");
        self.without(&mut RecordingRenderer::new(), scene, &redacted.withheld)
    }

    /// As [`drawn`](Self::drawn), without what `withheld` says.
    fn without(
        &self,
        renderer: &mut RecordingRenderer,
        scene: &SceneSnapshot,
        withheld: &Withheld,
    ) -> (Vec<Place>, Vec<Place>) {
        let frame = (self.fixture.state()).output_frame(self.fixture.output_id());
        let placed = redacted_elements(
            renderer,
            scene,
            withheld,
            &frame.expect("the output"),
            &mut OverlayCache::new(),
            koke_color::AdaptTarget::sdr(),
        );
        places(&placed.expect("the elements").elements)
    }

    /// As [`drawn`](Self::drawn), on the output itself.
    fn displayed(&self, scene: &SceneSnapshot) -> (Vec<Place>, Vec<Place>) {
        let frame = (self.fixture.state()).output_frame(self.fixture.output_id());
        let placed = output_elements(
            &mut RecordingRenderer::new(),
            scene,
            &frame.expect("the output"),
            &mut OverlayCache::new(),
        );
        places(&placed.expect("the elements").elements)
    }
}

/// `[x, y, w, h]` on the output.
type Place = [i32; 4];

fn places(elements: &[OutputElement<RecordingRenderer>]) -> (Vec<Place>, Vec<Place>) {
    let at = |e: &OutputElement<RecordingRenderer>| {
        let g = e.geometry(1.0.into());
        [g.loc.x, g.loc.y, g.size.w, g.size.h]
    };
    let clients = elements.iter().filter(|e| {
        let pictures = |e: &&OutputElement<_>| match e {
            OutputElement::Picture(_) => true,
            OutputElement::Folded(e) => matches!(e.lying(), Lying::Picture(_)),
            _ => false,
        };
        e.client_buffers().next().is_some() || pictures(e)
    });
    let black = elements.iter().filter(|e| match e {
        OutputElement::Solid(_) => true,
        // A bent face's own black is one too.
        OutputElement::Folded(e) => match e.lying() {
            Lying::Shape(shape) => {
                let fill = shape.shape();
                assert!(
                    matches!(fill, SdfShape::Fill { color, .. } if *color == Color32F::BLACK),
                    "{fill:?}"
                );
                true
            }
            _ => false,
        },
        _ => false,
    });
    (clients.map(at).collect(), black.map(at).collect())
}

/// A hidden window is black with its popup and its subsurface in the captures of the output,
/// which ride apart; the output shows it, and the window beside it shows in both.
#[test]
fn a_hidden_window_and_its_tree_are_black_in_an_outputs_captures() {
    let mut h = Hiding::new(HIDE_SECRET);
    let mut app = h.fixture.connect().expect("a client");
    h.window(&mut app, "org.example.Editor");
    let secret = h.window(&mut app, SECRET);
    let sub = app
        .create_subsurface(secret, (10, 20))
        .expect("a subsurface");
    app.attach_subsurface_shm(sub, ShmContents::Zero)
        .expect("drawn");
    app.commit(secret).expect("a commit");
    let spec = PopupSpec::at((30, 40), (50, 60));
    let popup = app
        .create_popup(PopupParent::Toplevel(secret), spec)
        .expect("a popup");
    app.commit_popup(popup).expect("a commit");
    h.fixture.roundtrip(&mut app).expect("a roundtrip");
    app.ack_popup_and_attach(popup, ShmContents::Zero)
        .expect("drawn");
    h.fixture.roundtrip(&mut app).expect("a roundtrip");

    let mut grim = h.fixture.connect().expect("a client");
    let scene = h.captured(&mut grim);
    assert!(scene.captures.is_empty(), "none rides the output's frame");
    assert_eq!(scene.redacted.len(), 1);
    assert_eq!(scene.redacted[0].captures.len(), 1);
    let (clients, black) = h.drawn(&scene, Audience::Share);
    let (displayed, none) = h.displayed(&scene);
    assert_eq!(
        displayed.len(),
        4,
        "the popup, the subsurface and two windows"
    );
    assert!(none.is_empty(), "{none:?}");
    assert_eq!(clients, displayed[3..], "the other window alone");
    assert_eq!(black, displayed[..3], "black where the hidden one shows");
}

/// What the scanout alone shows, an overlay of the policy's say (ADR-047), is on the output and
/// not in the captures' own scene.
#[test]
fn an_overlay_is_not_in_the_scene_drawn_for_the_captures() {
    let mut h = Hiding::new(HIDE_SECRET);
    let mut app = h.fixture.connect().expect("a client");
    h.window(&mut app, SECRET);
    let mut scene = h.scene();
    let at = Rectangle::new((8, 8).into(), (40, 20).into());
    let overlay = ScanoutShapeElement::picture(Id::new(), CommitCounter::default(), (), at, 1.0);
    let id = overlay.id().clone();
    scene.scanout_overlays = vec![overlay];
    let withheld = h.fixture.state().withheld_from(Audience::Share, &scene);
    let frame = (h.fixture.state()).output_frame(h.fixture.output_id());
    let frame = frame.expect("the output");
    let mut renderer = RecordingRenderer::new();
    let mut cache = OverlayCache::new();
    let shown = output_elements(&mut renderer, &scene, &frame, &mut cache).expect("the elements");
    assert!(
        shown.elements.iter().any(|e| *e.id() == id),
        "on the output"
    );
    let captured = redacted_elements(
        &mut renderer,
        &scene,
        &withheld,
        &frame,
        &mut OverlayCache::new(),
        koke_color::AdaptTarget::sdr(),
    );
    let captured = captured.expect("the elements").elements;
    assert_eq!(places(&captured).1.len(), 1, "the hidden window's black");
    assert!(captured.iter().all(|e| *e.id() != id), "{captured:?}");
}

/// Without a rule that matches, and without a capture, the scene is as ever: the captures ride
/// the output's own frame, and nothing is drawn apart.
#[test]
fn nothing_is_drawn_apart_unless_something_captured_is_hidden() {
    let mut h = Hiding::new(HIDE_SECRET);
    let mut app = h.fixture.connect().expect("a client");
    let secret = h.window(&mut app, SECRET);
    let scene = h.scene();
    assert!(scene.captures.is_empty() && scene.redacted.is_empty());

    app.unmap(secret).expect("unmapped");
    h.window(&mut app, "org.example.Editor");
    let mut grim = h.fixture.connect().expect("a client");
    let scene = h.captured(&mut grim);
    assert_eq!(scene.captures.len(), 1);
    assert!(scene.redacted.is_empty());
}

/// `"shares"` hides from the shares alone, `"captures"` from kokeWM's own screenshots too.
#[test]
fn a_screenshot_is_kept_from_what_is_hidden_from_all_captures_alone() {
    use koke_dbus::Reply;
    use koke_dbus::mutter::{ShotKind, ShotName, ShotRequest};

    for (from, hidden) in [("shares", false), ("captures", true)] {
        let mut h = Hiding::new(&format!("{HIDE_SECRET}from = \"{from}\"\n"));
        let mut app = h.fixture.connect().expect("a client");
        h.window(&mut app, SECRET);
        let mut grim = h.fixture.connect().expect("a client");
        let shots = h.dir.path().join("shots");
        h.fixture.state_mut().set_screenshot_dir(shots);
        let (answer, _reply) = Reply::channel();
        h.fixture.state_mut().take_screenshot(
            ShotRequest {
                kind: ShotKind::Screen,
                include_cursor: false,
                name: ShotName::parse("Screenshot").expect("a name"),
            },
            answer,
        );
        let scene = h.captured(&mut grim);
        assert_eq!(scene.captures.len(), usize::from(!hidden), "{from}");
        let audiences: Vec<Audience> = scene.redacted.iter().map(|r| r.audience).collect();
        let expected = [Audience::Share, Audience::Shot];
        assert_eq!(audiences, expected[..1 + usize::from(hidden)], "{from}");
        if hidden {
            let (clients, black) = h.drawn(&scene, Audience::Shot);
            assert_eq!((clients.len(), black.len()), (0, 1));
        }
    }
}

/// A panel is hidden by its namespace, its popups with it.
#[test]
fn a_hidden_panel_and_its_popups_are_black() {
    let mut h = Hiding::new("[[capture.hide]]\nnamespace = \"kokewm-*\"\n");
    let mut app = h.fixture.connect().expect("a client");
    h.window(&mut app, SECRET);
    let mut shell = h.fixture.connect().expect("a client");
    let panel =
        (shell.create_layer_surface(&LayerSpec::top_panel(Layer::Top, 30))).expect("a panel");
    h.fixture.roundtrip(&mut shell).expect("a roundtrip");
    shell.ack_layer_and_attach(panel).expect("drawn");
    let spec = PopupSpec::at((5, 30), (20, 20));
    let popup = shell
        .create_popup(PopupParent::Layer(panel), spec)
        .expect("a popup");
    shell.commit_popup(popup).expect("a commit");
    h.fixture.roundtrip(&mut shell).expect("a roundtrip");
    shell
        .ack_popup_and_attach(popup, ShmContents::Zero)
        .expect("drawn");
    h.fixture.roundtrip(&mut shell).expect("a roundtrip");

    let mut grim = h.fixture.connect().expect("a client");
    let scene = h.captured(&mut grim);
    let (clients, black) = h.drawn(&scene, Audience::Share);
    assert_eq!(clients.len(), 1, "the window: {clients:?}");
    assert_eq!(black.len(), 2, "the panel and its popup: {black:?}");
}

impl Hiding {
    /// Maps a window of [`SECRET`], and drags an icon out of it to a place of its own.
    fn drags_a_secret(&mut self, app: &mut TestClient) -> ClientToplevel {
        app.create_data_device().expect("a data device");
        let secret = self.window(app, SECRET);
        self.fixture.pointer_at(10.0, 10.0);
        self.fixture.button(BTN_LEFT, true);
        self.fixture.roundtrip(app).expect("a roundtrip");
        app.start_drag(secret, "text/plain", b"secret", true)
            .expect("a drag");
        self.fixture.roundtrip(app).expect("a roundtrip");
        self.fixture.pointer_at(600.0, 400.0);
        self.fixture.roundtrip(app).expect("a roundtrip");
        secret
    }
}

/// The icon of a drag that began on a hidden window is black, wherever it goes.
#[test]
fn the_icon_dragged_out_of_a_hidden_window_is_black() {
    let mut h = Hiding::new(HIDE_SECRET);
    let mut app = h.fixture.connect().expect("a client");
    h.drags_a_secret(&mut app);

    let mut grim = h.fixture.connect().expect("a client");
    let scene = h.captured(&mut grim);
    let (displayed, _) = h.displayed(&scene);
    let (clients, black) = h.drawn(&scene, Audience::Share);
    assert_eq!(displayed.len(), 2, "the icon and the window");
    assert!(clients.is_empty(), "{clients:?}");
    assert_eq!(black, displayed);
}

/// So is the icon a finger drags out of it, where the finger is and not the mouse; once the
/// screen takes the finger back, the captures show no icon.
#[test]
fn the_icon_a_finger_drags_out_of_a_hidden_window_is_black() {
    const PANEL: DeviceId = DeviceId(5);
    let mut h = Hiding::new(HIDE_SECRET);
    h.fixture.plug_touch_screen(PANEL);
    let at = |x: f64, y: f64| [x / 1280.0, y / 800.0];
    let mut app = h.fixture.connect().expect("a client");
    h.fixture.roundtrip(&mut app).expect("a roundtrip");
    app.take_touch().expect("the fingers");
    app.create_data_device().expect("a data device");
    let secret = h.window(&mut app, SECRET);
    h.fixture.pointer_at(900.0, 700.0);
    (h.fixture).finger(PANEL, FingerAction::Down(at(10.0, 10.0)));
    h.fixture.roundtrip(&mut app).expect("a roundtrip");
    app.start_drag(secret, "text/plain", b"secret", true)
        .expect("a drag");
    h.fixture.roundtrip(&mut app).expect("a roundtrip");
    (h.fixture).finger(PANEL, FingerAction::Motion(at(600.0, 400.0)));
    h.fixture.roundtrip(&mut app).expect("a roundtrip");

    let mut grim = h.fixture.connect().expect("a client");
    let scene = h.captured(&mut grim);
    let icon = scene.drag_icon.as_ref().expect("the icon");
    assert_eq!(icon.loc, Point::new(600.0, 400.0));
    let (displayed, _) = h.displayed(&scene);
    let (clients, black) = h.drawn(&scene, Audience::Share);
    assert_eq!(displayed.len(), 2, "the icon and the window");
    assert!(clients.is_empty(), "{clients:?}");
    assert_eq!(black, displayed);

    h.fixture.finger(PANEL, FingerAction::Cancel);
    h.fixture.roundtrip(&mut app).expect("a roundtrip");
    assert_eq!(app.source_events().last(), Some(&SourceEvent::Cancelled));
    let scene = h.captured(&mut grim);
    assert!(scene.drag_icon.is_none());
    let (displayed, _) = h.displayed(&scene);
    let (clients, black) = h.drawn(&scene, Audience::Share);
    assert_eq!(displayed.len(), 1, "the window");
    assert!(clients.is_empty(), "{clients:?}");
    assert_eq!(black, displayed);
}

/// A rule saved during a drag hides the icon with the window it came from: by the names the
/// window had as the drag began, though it is gone by then.
#[test]
fn a_rule_added_during_a_drag_hides_its_icon() {
    for closed in [false, true] {
        let mut h = Hiding::new("");
        let mut app = h.fixture.connect().expect("a client");
        let secret = h.drags_a_secret(&mut app);
        if closed {
            app.destroy_toplevel(secret).expect("it goes");
            h.fixture.roundtrip(&mut app).expect("a roundtrip");
        }
        let mut grim = h.fixture.connect().expect("a client");
        assert!(h.captured(&mut grim).redacted.is_empty(), "nothing hides");

        h.reload(HIDE_SECRET);
        let scene = h.scene();
        let (displayed, _) = h.displayed(&scene);
        assert_eq!(displayed.len(), if closed { 1 } else { 2 }, "the icon too");
        let (clients, black) = h.drawn(&scene, Audience::Share);
        assert!(clients.is_empty(), "closed: {closed}: {clients:?}");
        assert_eq!(black, displayed, "closed: {closed}");
    }
}

/// The icon follows the names its window gets during the drag too.
#[test]
fn an_icon_is_hidden_as_its_window_is_renamed() {
    let mut h = Hiding::new(HIDE_BANK);
    let mut app = h.fixture.connect().expect("a client");
    let toplevel = h.drags_a_secret(&mut app);
    let mut grim = h.fixture.connect().expect("a client");
    assert!(h.captured(&mut grim).redacted.is_empty(), "nothing hides");
    h.says(&mut app, toplevel, "My Bank");
    let scene = h.scene();
    let (displayed, _) = h.displayed(&scene);
    let (clients, black) = h.drawn(&scene, Audience::Share);
    assert!(clients.is_empty(), "{clients:?}");
    assert_eq!(black, displayed);
}

/// A rule taken back during a drag shows the window again, not the icon that was hidden as the
/// drag began: it stays so to the drag's end.
#[test]
fn a_rule_taken_back_during_a_drag_leaves_its_icon_hidden() {
    let mut h = Hiding::new(&[HIDE_SECRET, HIDE_BANK].concat());
    let mut app = h.fixture.connect().expect("a client");
    h.drags_a_secret(&mut app);
    let mut grim = h.fixture.connect().expect("a client");
    h.captured(&mut grim);
    h.reload(HIDE_BANK);
    let scene = h.scene();
    let (clients, black) = h.drawn(&scene, Audience::Share);
    assert_eq!((clients.len(), black.len()), (1, 1), "the window, the icon");
}

const HIDE_BANK: &str = "[[capture.hide]]\ntitle = \"*Bank*\"\n";

impl Hiding {
    /// Maps a window called "My Bank", which [`HIDE_BANK`] hides.
    fn bank(&mut self, client: &mut TestClient) -> ClientToplevel {
        let toplevel = self.window(client, "org.example.Browser");
        self.says(client, toplevel, "My Bank");
        self.draws(client, toplevel);
        toplevel
    }

    fn says(&mut self, client: &mut TestClient, toplevel: ClientToplevel, title: &str) {
        client.set_title(toplevel, title).expect("a title");
        self.fixture.roundtrip(client).expect("a roundtrip");
    }

    /// The window shows a new buffer.
    fn draws(&mut self, client: &mut TestClient, toplevel: ClientToplevel) {
        (client.attach_shm(toplevel, ShmContents::Zero)).expect("drawn");
        self.fixture.roundtrip(client).expect("a roundtrip");
    }

    /// Whether the only window is hidden from the shares.
    fn hides(&self) -> bool {
        let window = only_window(&self.fixture);
        (self.fixture.state()).window_hidden_from(window, Audience::Share)
    }

    /// Whether the captures were asked to follow since the last look.
    fn redrawn(&mut self) -> bool {
        let redraw = self.fixture.state_mut().take_redraw();
        redraw.iteration_damage().is_some()
    }
}

/// A title is followed as its client says it: one that comes to match hides at once, one that
/// no longer matches shows the window from its next contents on (what it shows until then was
/// drawn under the old title). A commit without a buffer brings no contents.
#[test]
fn a_title_is_followed_both_ways() {
    let mut h = Hiding::new(HIDE_BANK);
    let mut app = h.fixture.connect().expect("a client");
    let toplevel = h.window(&mut app, "org.example.Browser");
    let mut grim = h.fixture.connect().expect("a client");
    assert!(h.captured(&mut grim).redacted.is_empty());
    h.redrawn();

    h.says(&mut app, toplevel, "My Bank");
    assert!(h.hides(), "without a commit");
    assert!(h.redrawn(), "the captures follow");
    assert_eq!(h.scene().redacted.len(), 1);
    h.draws(&mut app, toplevel);

    h.says(&mut app, toplevel, "News");
    assert!(h.hides(), "its contents are still the old ones");
    app.commit(toplevel).expect("a commit");
    h.fixture.roundtrip(&mut app).expect("a roundtrip");
    assert!(h.hides(), "and so they are after a commit without a buffer");
    h.redrawn();
    h.draws(&mut app, toplevel);
    assert!(!h.hides());
    assert!(h.redrawn());
    assert!(h.scene().redacted.is_empty());
}

/// A client that draws in a subsurface alone shows its new contents there.
#[test]
fn a_subsurface_drawn_anew_shows_its_renamed_window() {
    let mut h = Hiding::new(HIDE_BANK);
    let mut app = h.fixture.connect().expect("a client");
    let toplevel = h.bank(&mut app);
    let sub = app
        .create_subsurface(toplevel, (0, 0))
        .expect("a subsurface");
    app.commit(toplevel).expect("a commit");
    h.says(&mut app, toplevel, "News");
    assert!(h.hides());
    app.attach_subsurface_shm(sub, ShmContents::Zero)
        .expect("drawn");
    h.fixture.roundtrip(&mut app).expect("a roundtrip");
    assert!(!h.hides());
}

/// A window drawn anew under another title stays hidden while a picture may show what it was
/// before: its crossfade's, or its card in an overview mode.
#[test]
fn a_picture_of_former_contents_keeps_its_window_hidden() {
    use crate::app::clock::MonotonicClock;
    use crate::app::overview::Mode;
    use crate::fx::{EffectKind, TransitionSpec};

    let mut h = Hiding::new(HIDE_BANK);
    let mut app = h.fixture.connect().expect("a client");
    let toplevel = h.bank(&mut app);
    let window = only_window(&h.fixture);
    let spec = TransitionSpec {
        effect: EffectKind::Crossfade,
        duration: std::time::Duration::from_millis(300),
        curve: koke_anim::Curve::Linear,
        params: None,
    };
    let rest = (h.fixture.state().windows().rect(window)).expect("its frame");
    let now = MonotonicClock.now();
    let fx = h.fixture.state_mut().fx_mut();
    fx.seed_crossfade(window, rest, &spec, now).expect("seeded");
    h.says(&mut app, toplevel, "News");
    h.draws(&mut app, toplevel);
    assert!(h.hides(), "its old contents fade out");
    h.fixture.state_mut().fx_mut().end_crossfade(window, now);
    assert!(!h.hides());
    h.scene();

    h.says(&mut app, toplevel, "My Bank");
    h.draws(&mut app, toplevel);
    let output = h.fixture.output_id();
    h.fixture
        .state_mut()
        .open_overview(Mode::Expo, output, None);
    assert!(h.fixture.state().overview_modes_show());
    h.says(&mut app, toplevel, "News");
    h.draws(&mut app, toplevel);
    assert!(h.hides(), "its card may be drawn anew later");
}

/// A window that says its title and draws over and over while an overview mode shows leaves one
/// record of what hid it, however often: every output's every frame reads them.
#[test]
fn a_window_renamed_over_and_over_in_a_mode_is_recorded_once() {
    use crate::app::overview::Mode;

    let mut h = Hiding::new(HIDE_BANK);
    let mut app = h.fixture.connect().expect("a client");
    let toplevel = h.bank(&mut app);
    let output = h.fixture.output_id();
    (h.fixture.state_mut()).open_overview(Mode::Expo, output, None);
    for second in 0..10_000 {
        (app.set_title(toplevel, &format!("My Bank, {second} s"))).expect("a title");
        app.rewrite(toplevel, [0, 0, 8, 8]).expect("a commit");
        if second % 100 == 0 {
            h.fixture.roundtrip(&mut app).expect("a roundtrip");
        }
    }
    h.fixture.roundtrip(&mut app).expect("a roundtrip");
    h.says(&mut app, toplevel, "News");
    h.draws(&mut app, toplevel);
    assert!(h.hides(), "until the mode closes");
    assert_eq!(h.fixture.state().capture.pictured.len(), 1);
}

/// Captures whose scene could not be drawn wait a while before the next draw: neither they
/// nor the output's frames go around at once.
#[test]
fn captures_that_could_not_be_drawn_wait() {
    let mut h = Hiding::new(HIDE_SECRET);
    let mut app = h.fixture.connect().expect("a client");
    h.window(&mut app, SECRET);
    let mut grim = h.fixture.connect().expect("a client");
    let scene = h.captured(&mut grim);
    assert_eq!(scene.redacted.len(), 1);
    drop(scene);
    let output = h.fixture.output_id();
    let failed =
        |h: &mut Hiding| (h.fixture.state_mut()).redacted_captures_failed(output, Audience::Share);
    assert!(failed(&mut h), "the first failure is told");
    settle(&mut h.fixture, &mut [&mut grim]);
    h.redrawn();
    let scene = h.scene();
    assert!(scene.redacted.is_empty() && scene.captures.is_empty());
    settle(&mut h.fixture, &mut [&mut grim]);
    assert!(!h.redrawn(), "nothing asks for another frame");

    let until = (h.fixture.state().capture_deadline()).expect("the end of the wait");
    h.fixture.state_mut().redacted_captures_due(until);
    assert_eq!(h.fixture.state().capture_deadline(), None);
    let scene = h.scene();
    assert_eq!(scene.redacted.len(), 1, "drawn again");
    assert!(!failed(&mut h), "the next failure in a row is not told");
    (h.fixture.state_mut()).redacted_captures_drawn(output, Audience::Share);
    assert!(failed(&mut h));
}

/// Rules saved while something captures take effect in its next frame, both ways.
#[test]
fn a_reload_hides_and_shows_in_a_running_share() {
    let mut h = Hiding::new("");
    let mut app = h.fixture.connect().expect("a client");
    h.window(&mut app, SECRET);
    let mut grim = h.fixture.connect().expect("a client");
    assert!(h.captured(&mut grim).redacted.is_empty());
    h.fixture.state_mut().take_redraw();

    let drawn_again = |h: &mut Hiding| {
        let redraw = h.fixture.state_mut().take_redraw();
        redraw.iteration_damage().is_some()
    };
    h.reload(HIDE_SECRET);
    assert!(drawn_again(&mut h));
    assert_eq!(h.scene().redacted.len(), 1);
    h.reload("");
    assert!(drawn_again(&mut h));
    assert!(h.scene().redacted.is_empty());
}

/// A frame drawn under the rules before a reload is not delivered after it, but drawn again
/// under the new ones.
#[test]
fn a_reload_withdraws_the_frames_on_their_way() {
    let mut h = Hiding::new("");
    let mut drawer = FakeCaptureDrawer::new();
    let mut app = h.fixture.connect().expect("a client");
    h.window(&mut app, SECRET);
    let (mut grim, _capture, frame) = capturing(&mut h.fixture);
    assert_eq!(draw(&mut h.fixture, &mut drawer), 1);
    h.reload(HIDE_SECRET);
    drawer.complete();
    settle(&mut h.fixture, &mut [&mut grim]);
    let state = grim.capture_frame_state(frame);
    assert_eq!(state, Some(CaptureFrameState::Pending));
    assert_eq!(h.scene().redacted.len(), 1);
}

/// The capture of the only window alone, and of the cursor over it.
struct OwnCapture {
    lister: TestClient,
    capture: ClientCapture,
    cursor: ClientCapture,
    frame: Option<ClientCaptureFrame>,
    drawer: FakeCaptureDrawer,
}

impl OwnCapture {
    /// With the cursor over the window, a frame of each asked for.
    fn new(h: &mut Hiding, app: &mut TestClient) -> Self {
        Self::moved(h, app, 24, |_| ())
    }

    /// The same with a window that `moves` between the beginnings of the two sessions, its cursor
    /// then of `px` pixels.
    fn moved(
        h: &mut Hiding,
        app: &mut TestClient,
        px: i32,
        moves: impl FnOnce(&mut Hiding),
    ) -> Self {
        fake_cursor(&mut h.fixture, 24);
        let mut lister = h.fixture.connect().expect("a client");
        lister.bind_toplevel_list().expect("the list");
        settle(&mut h.fixture, &mut [app, &mut lister]);
        let capture = lister.capture_foreign_toplevel(0).expect("a session");
        settle(&mut h.fixture, &mut [app, &mut lister]);
        moves(h);
        let cursor = lister
            .capture_foreign_toplevel_cursor(0)
            .expect("a session");
        h.fixture.pointer_at(10.0, 10.0);
        settle(&mut h.fixture, &mut [app, &mut lister]);
        lister.capture_frame(cursor, px, px).expect("a frame");
        let mut own = Self {
            lister,
            capture,
            cursor,
            frame: None,
            drawer: FakeCaptureDrawer::new(),
        };
        own.asks(h, app);
        own
    }

    /// Asks for the window's next frame.
    fn asks(&mut self, h: &mut Hiding, app: &mut TestClient) {
        if let Some(frame) = self.frame.take() {
            self.lister.destroy_capture_frame(frame);
        }
        let frame = self.lister.capture_frame(self.capture, 64, 48);
        self.frame = Some(frame.expect("a frame"));
        self.settle(h, app);
    }

    /// What the frames asked for are drawn of; they are on their way.
    fn draws(&mut self, h: &mut Hiding, app: &mut TestClient) -> Vec<&'static str> {
        let drawn = draw_offscreens(&mut h.fixture, &mut self.drawer, true);
        self.settle(h, app);
        drawn.into_iter().map(|(_, _, content)| content).collect()
    }

    /// The frames on their way come.
    fn come(&mut self, h: &mut Hiding, app: &mut TestClient) {
        self.drawer.complete();
        self.settle(h, app);
    }

    /// [`Self::draws`], and they [`Self::come`].
    fn drawn(&mut self, h: &mut Hiding, app: &mut TestClient) -> Vec<&'static str> {
        let drawn = self.draws(h, app);
        self.come(h, app);
        drawn
    }

    fn settle(&mut self, h: &mut Hiding, app: &mut TestClient) {
        settle(&mut h.fixture, &mut [app, &mut self.lister]);
    }

    /// Whether it is told that the cursor is over the window.
    fn told(&self) -> bool {
        let told = self.lister.cursor_capture_told(self.cursor);
        told.expect("told").on
    }
}

/// The capture of a hidden window alone is black and told no cursor, and goes on with the
/// window once no rule matches it.
#[test]
fn a_hidden_windows_own_capture_is_black() {
    let mut h = Hiding::new(HIDE_SECRET);
    let mut app = h.fixture.connect().expect("a client");
    h.window(&mut app, SECRET);
    let mut own = OwnCapture::new(&mut h, &mut app);
    assert_eq!(own.drawn(&mut h, &mut app), ["withheld"]);
    assert!(!own.told());

    own.asks(&mut h, &mut app);
    h.reload("");
    own.settle(&mut h, &mut app);
    assert!(!own.told(), "its last frame is black");
    assert_eq!(own.draws(&mut h, &mut app), ["window"]);
    assert!(!own.told(), "its next one is on its way");
    own.come(&mut h, &mut app);
    assert!(own.told());
    assert_eq!(own.drawn(&mut h, &mut app), ["cursor image"]);
}

/// A window in no decoration of kokeWM's, whose title no rule names any more.
#[test]
fn the_cursor_comes_back_to_a_windows_own_capture_with_its_picture() {
    let mut h = Hiding::new(HIDE_BANK);
    let mut app = h.fixture.connect().expect("a client");
    let toplevel = h.bank(&mut app);
    let mut own = OwnCapture::new(&mut h, &mut app);
    assert_eq!(own.drawn(&mut h, &mut app), ["withheld"]);
    assert!(!own.told());

    own.asks(&mut h, &mut app);
    h.says(&mut app, toplevel, "News");
    h.draws(&mut app, toplevel);
    assert!(!h.hides());
    own.settle(&mut h, &mut app);
    assert!(!own.told(), "its last frame is black");
    assert_eq!(own.draws(&mut h, &mut app), ["window"]);
    assert!(!own.told(), "its next one is on its way");
    own.come(&mut h, &mut app);
    assert!(own.told());
    assert_eq!(own.drawn(&mut h, &mut app), ["cursor image"]);
}

/// The window went to an output of another scale between the two sessions, which keep theirs: the
/// cursor is of the picture all the same.
#[test]
fn the_cursor_at_another_scale_comes_back_with_the_picture_too() {
    let two = Fixture::two_outputs().expect("a fixture");
    let mut h = Hiding::on(two, HIDE_BANK);
    let mut app = h.fixture.connect().expect("a client");
    let toplevel = h.bank(&mut app);
    let window = only_window(&h.fixture);
    let place = |h: &mut Hiding, x: f64| {
        let size = Size::new(64.0, 48.0).expect("a size");
        let place = WmOp::Place(window, Rect::new(Point::new(x, 0.0), size).expect("a rect"));
        h.fixture.state_mut().apply_effect(Effect::Wm(place));
    };
    place(&mut h, 1300.0);
    let mut own = OwnCapture::moved(&mut h, &mut app, 36, |h| place(h, 0.0));
    assert_eq!(own.drawn(&mut h, &mut app), ["withheld"]);
    assert!(!own.told());

    own.asks(&mut h, &mut app);
    h.says(&mut app, toplevel, "News");
    h.draws(&mut app, toplevel);
    own.settle(&mut h, &mut app);
    assert!(!own.told(), "its last frame is black");
    assert_eq!(own.draws(&mut h, &mut app), ["window"]);
    assert!(!own.told(), "its next one is on its way");
    own.come(&mut h, &mut app);
    assert!(own.told());
}

/// A frame that shows the window again and never comes gives no cursor back: one that failed to
/// be drawn, that the renderer refused, or that was withdrawn.
#[test]
fn no_cursor_comes_back_with_a_picture_that_does_not_come() {
    for how in ["failed", "refused", "withdrawn"] {
        let mut h = Hiding::new(HIDE_BANK);
        let mut app = h.fixture.connect().expect("a client");
        let toplevel = h.bank(&mut app);
        let mut own = OwnCapture::new(&mut h, &mut app);
        assert_eq!(own.drawn(&mut h, &mut app), ["withheld"]);
        own.asks(&mut h, &mut app);
        h.says(&mut app, toplevel, "News");
        h.draws(&mut app, toplevel);
        if how == "withdrawn" {
            assert_eq!(own.draws(&mut h, &mut app), ["window"]);
            h.fixture.state_mut().withdraw_captures();
            own.come(&mut h, &mut app);
        } else {
            let state = h.fixture.state_mut();
            for mut job in state.offscreen_captures(&mut |_, _, _| false) {
                assert!(matches!(job.content, CaptureContent::Window(_)), "{how}");
                let capture = job.captures.pop().expect("a frame");
                if how == "refused" {
                    capture.ticket.fulfil(CaptureOutcome::Refused);
                }
            }
            own.settle(&mut h, &mut app);
        }
        assert!(!own.told(), "{how}");
        if how == "refused" {
            own.asks(&mut h, &mut app);
        }
        h.draws(&mut app, toplevel);
        assert_eq!(own.drawn(&mut h, &mut app), ["window"], "{how}");
        assert!(own.told(), "{how}");
    }
}

/// A frame of before that comes after the share turned black gives no cursor back.
#[test]
fn no_cursor_stays_with_a_picture_of_before_that_comes_late() {
    let mut h = Hiding::new(HIDE_BANK);
    let mut app = h.fixture.connect().expect("a client");
    let toplevel = h.bank(&mut app);
    h.says(&mut app, toplevel, "News");
    h.draws(&mut app, toplevel);
    let mut own = OwnCapture::new(&mut h, &mut app);
    assert_eq!(own.draws(&mut h, &mut app), ["window", "cursor image"]);
    assert!(own.told());
    h.says(&mut app, toplevel, "Bank");
    h.draws(&mut app, toplevel);
    own.settle(&mut h, &mut app);
    assert!(!own.told());
    h.says(&mut app, toplevel, "News");
    h.draws(&mut app, toplevel);
    own.come(&mut h, &mut app);
    own.settle(&mut h, &mut app);
    assert!(!own.told(), "it was asked for before the share was black");
    own.asks(&mut h, &mut app);
    assert_eq!(own.drawn(&mut h, &mut app), ["window"]);
    assert!(own.told());
}

/// The share was to be black, and is not any more before a frame of it was drawn: the client's last
/// picture shows what the next one would, which never comes.
#[test]
fn the_cursor_comes_back_to_a_picture_that_never_left() {
    let mut h = Hiding::new(HIDE_BANK);
    let mut app = h.fixture.connect().expect("a client");
    let toplevel = h.bank(&mut app);
    h.says(&mut app, toplevel, "News");
    h.draws(&mut app, toplevel);
    let mut own = OwnCapture::new(&mut h, &mut app);
    assert_eq!(own.drawn(&mut h, &mut app), ["window", "cursor image"]);
    // Drawn alone, so that the drawer's last change is the window's.
    own.asks(&mut h, &mut app);
    h.draws(&mut app, toplevel);
    assert_eq!(own.drawn(&mut h, &mut app), ["window"]);

    own.asks(&mut h, &mut app);
    h.says(&mut app, toplevel, "Bank");
    own.settle(&mut h, &mut app);
    assert!(!own.told());
    h.says(&mut app, toplevel, "News");
    h.draws(&mut app, toplevel);
    own.settle(&mut h, &mut app);
    assert!(!own.told());
    let drawn = draw_offscreens(&mut h.fixture, &mut own.drawer, false);
    assert_eq!(drawn.len(), 1);
    h.redrawn();
    own.settle(&mut h, &mut app);
    assert!(h.redrawn(), "the next iteration tells of it");
    own.settle(&mut h, &mut app);
    assert!(own.told());
    own.come(&mut h, &mut app);
    let state = own.lister.capture_frame_state(own.frame.expect("a frame"));
    assert_eq!(state, Some(CaptureFrameState::Pending), "nothing was new");
}

/// The thumbnail of `key` for a window that rests at `rest`.
fn thumbnail(key: ThumbnailKey, rest: Rect<f64, GlobalLogical>) -> SceneThumbnail {
    SceneThumbnail {
        key,
        rest,
        revision: 1,
        decodes: Vec::new(),
        names: crate::capture::AllNames::default(),
    }
}

/// The output's face (1280x800) bent towards the eye, 1600 px away, at its middle.
fn bent() -> SceneFold {
    let line = |x: f64| {
        let across = x / 640.0 - 1.0;
        let w = 1.0 - 0.1 * (1.0 - across * across);
        FoldLine {
            x,
            top: [640.0 * (w + across), 400.0 * (w - 1.0), w],
            light: 1.0 - 0.5 * across * across,
        }
    };
    let lines = (0..=16).map(|i| line(80.0 * f64::from(i))).collect();
    SceneFold {
        fold: Rc::new(Fold::new(lines, [0.0, 1.0, 0.0], 800.0).expect("before the eye")),
        shade: Id::new(),
    }
}

/// The scene's windows (64x48 each) as an overview mode of each kind shows them: small, on a
/// face, small and on a face of a declared one, and on a bent face of either.
fn in_the_modes(
    h: &mut Hiding,
    renderer: &mut RecordingRenderer,
) -> [(&'static str, SceneSnapshot); 6] {
    let mut pictured = |window: &crate::elements::scene::SceneWindow, key: u64| {
        let key = ThumbnailKey(key);
        renderer.add_thumbnail(key, (32, 24).into());
        let size = koke_geom::Size::new(64.0, 48.0).expect("a size");
        thumbnail(key, Rect::new(window.loc, size).expect("a rect"))
    };
    let cover = || SceneCover {
        id: Id::new(),
        color: Color32F::new(0.0, 0.0, 0.0, 1.0),
    };
    let mut expo = h.scene();
    let windows = (1..).zip(std::mem::take(&mut expo.windows));
    let windows = windows.map(|(key, w)| SceneMiniature {
        thumbnail: Some(pictured(&w, key)),
        window: w.window,
        id: Id::new(),
        part: 0,
        loc: w.loc,
        projection: None,
        scale: 0.5,
        offset: koke_geom::Point::new(0.0, 0.0),
        tint: [1.0; 4],
        decoration: None,
    });
    expo.overview = Some(SceneOverview {
        backdrop: None,
        windows: windows.collect(),
    });
    let [cube, bent_cube] = [None, Some(bent())].map(|fold| {
        let mut cube = h.scene();
        cube.cube = Some(SceneCube {
            background: cover(),
            faces: vec![SceneFace {
                part: 0,
                map: Homography::identity(),
                fold,
                brightness: 1.0,
                fill: Id::new(),
                windows: std::mem::take(&mut cube.windows),
            }],
        });
        cube
    });
    let declared = |content| {
        Some(SceneDeclared {
            background: None,
            nodes: vec![SceneNode {
                part: 0,
                map: Homography::identity(),
                clip: Rect::from_edges(0.0, 0.0, 1280.0, 800.0).expect("a rect"),
                tint: [1.0; 4],
                content,
            }],
        })
    };
    let mut small = h.scene();
    let windows = (11..).zip(std::mem::take(&mut small.windows));
    let windows = windows.map(|(key, w)| SceneNodeWindow {
        picture: Some(NodePicture::Thumbnail(pictured(&w, key))),
        window: w.window,
        id: Id::new(),
        loc: w.loc,
        projection: None,
        decoration: None,
        alpha: 1.0,
        hides_in_place: false,
    });
    small.declared = declared(NodeContent::Thumbnails {
        windows: windows.collect(),
        panels: false,
        card: false,
    });
    let [face, bent_face] = [None, Some(bent())].map(|fold| {
        let mut face = h.scene();
        face.declared = declared(NodeContent::Face {
            windows: std::mem::take(&mut face.windows),
            panels: false,
            fill: Id::new(),
            fold,
        });
        face
    });
    [
        ("expo", expo),
        ("cube", cube),
        ("bent cube", bent_cube),
        ("declared", small),
        ("face", face),
        ("bent face", bent_face),
    ]
}

/// A hidden window is black wherever an overview mode shows it, its thumbnail and its place on
/// a face, bent or not, and right there: not its background. The window beside it is drawn as
/// ever.
#[test]
fn a_hidden_window_is_black_in_the_overview_modes() {
    let mut h = Hiding::new(HIDE_SECRET);
    let mut app = h.fixture.connect().expect("a client");
    h.window(&mut app, "org.example.Editor");
    h.window(&mut app, SECRET);
    let mut renderer = RecordingRenderer::new();
    for (mode, scene) in in_the_modes(&mut h, &mut renderer) {
        let withheld = h.fixture.state().withheld_from(Audience::Share, &scene);
        assert!(!withheld.is_empty(), "{mode}");
        let (shown, before) = h.without(&mut renderer, &scene, &Withheld::default());
        let (clients, black) = h.without(&mut renderer, &scene, &withheld);
        assert_eq!(shown.len(), 2, "{mode}: {shown:?}");
        assert_eq!(clients.len(), 1, "{mode}: {clients:?}");
        assert_eq!(black.len(), before.len() + 1, "{mode}: {black:?}");
        let hidden = shown.iter().find(|place| !clients.contains(place));
        let [x, y, w, h] = *hidden.expect("its place");
        // A bent fill reaches the pixel beyond that its edges are softened over.
        let softened = [x - 1, y - 1, w + 2, h + 2];
        let place = if mode.starts_with("bent") {
            softened
        } else {
            [x, y, w, h]
        };
        assert!(black.contains(&place), "{mode}: {place:?} of {black:?}");
    }
}

/// The shadow a client draws around its window is left out: only the window's geometry is
/// black.
#[test]
fn a_self_decorated_window_is_black_without_its_shadow() {
    let mut h = Hiding::new(HIDE_SECRET);
    let mut app = h.fixture.connect().expect("a client");
    let secret = h.window(&mut app, SECRET);
    (app.set_window_geometry(secret, [10, 8, 44, 30])).expect("a geometry");
    app.commit(secret).expect("a commit");
    h.fixture.roundtrip(&mut app).expect("a roundtrip");
    let mut grim = h.fixture.connect().expect("a client");
    let scene = h.captured(&mut grim);
    let (displayed, _) = h.displayed(&scene);
    let (clients, black) = h.drawn(&scene, Audience::Share);
    let [[x, y, 64, 48]] = displayed[..] else {
        panic!("the window with its shadow: {displayed:?}");
    };
    assert!(clients.is_empty());
    assert_eq!(black, [[x + 10, y + 8, 44, 30]]);
}

/// The candidates of an input method are black while the text they are for is typed in a hidden
/// window.
#[test]
fn an_input_methods_popup_for_a_hidden_window_is_black() {
    let mut h = Hiding::new(HIDE_SECRET);
    let mut app = h.fixture.connect().expect("a client");
    h.window(&mut app, SECRET);
    let text = app.text_input().expect("a text input");
    h.fixture.roundtrip(&mut app).expect("a roundtrip");
    let (server_end, client_end) = UnixStream::pair().expect("a socket pair");
    let state = h.fixture.state_mut();
    (state.insert_client_with(server_end, ClientCaps::INPUT_METHOD)).expect("a client");
    let mut im = TestClient::new(client_end).expect("a client");
    h.fixture.roundtrip(&mut im).expect("a roundtrip");
    h.fixture.roundtrip(&mut im).expect("a roundtrip");
    im.create_input_method().expect("an input method");
    let typing = [
        TextInputRequest::Enable,
        TextInputRequest::CursorRectangle {
            x: 12,
            y: 20,
            width: 2,
            height: 16,
        },
        TextInputRequest::Commit,
    ];
    app.text_input_requests(text, &typing).expect("requests");
    settle(&mut h.fixture, &mut [&mut app, &mut im]);
    im.create_input_popup((100, 40)).expect("a popup");
    settle(&mut h.fixture, &mut [&mut app, &mut im]);

    let mut grim = h.fixture.connect().expect("a client");
    let scene = h.captured(&mut grim);
    let (displayed, _) = h.displayed(&scene);
    let (clients, black) = h.drawn(&scene, Audience::Share);
    assert_eq!(displayed.len(), 2, "the popup and the window");
    assert!(clients.is_empty(), "{clients:?}");
    assert_eq!(black, displayed);
}
