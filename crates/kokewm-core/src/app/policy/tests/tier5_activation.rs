// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (judgment-log 148, KM2): what kokeWM tells a policy host of the fifth stage of a
//! client's activation token: whether its client held the keyboard (`from_focused`), and
//! whether it was made with a press of the client that is the seat's latest press or key
//! (`from_press`: a notification or a panel the user just clicked). A host below version 5
//! is never told the press.

use koke_geom::{GlobalLogical, Point};
use koke_policy::contract::{ActivationSource, ActivationToken, Reply, Request, RequestKind};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::Layer;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::KeyboardInteractivity;

use super::Hosted;
use crate::app::activation::{Outcome, TOKEN_LIFETIME, TYPING_QUIET};
use crate::app::policy::remote::RemoteLimits;
use crate::testkit::client::{
    ClientLayerSurface, ClientSurface, ClientToplevel, LayerSpec, TestClient, TokenSpec,
};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::{BTN_LEFT, KEY_A, KEY_F2};
use crate::wm::WindowId;

/// The middle of the 1280x800 output, where the notification is.
const NOTIFICATION: (f64, f64) = (640.0, 400.0);

/// A session of a host of `version` and three clients: `b`'s window at (600, 0), then `a`'s
/// at the origin, which has the keyboard (a click on it); `m` is a notification daemon shaped
/// as mako: a layer surface on the top layer in the middle of the output.
struct Notified {
    hosted: Hosted,
    a: TestClient,
    b: TestClient,
    m: TestClient,
    wb: ClientToplevel,
    idb: WindowId,
    layer: ClientLayerSurface,
}

impl Notified {
    fn new(version: u32, keyboard: KeyboardInteractivity) -> Self {
        let mut hosted = Hosted::speaking(
            Fixture::new().expect("a fixture"),
            RemoteLimits::default(),
            version,
        );
        let mut a = hosted.fixture.connect().expect("a client");
        let mut b = hosted.fixture.connect().expect("a client");
        let mut m = hosted.fixture.connect().expect("a client");
        let wb = hosted.map_placed(&mut b, 600.0, 0.0);
        hosted.map_placed(&mut a, 0.0, 0.0);
        hosted.fixture.click(20.0, 20.0);
        let [ida, idb] = hosted.fixture.state().windows().world().stack[..] else {
            panic!("two windows");
        };
        let spec = LayerSpec::centered(Layer::Top, (200, 100), keyboard);
        let layer = m.create_layer_surface(&spec).expect("a layer surface");
        hosted.fixture.roundtrip(&mut m).expect("a roundtrip");
        m.ack_layer_and_attach(layer).expect("a drawn layer");
        hosted.fixture.roundtrip(&mut m).expect("a roundtrip");
        let mut s = Self {
            hosted,
            a,
            b,
            m,
            wb,
            idb,
            layer,
        };
        s.settle();
        assert_eq!(s.hosted.fixture.state().window_focus(), Some(ida));
        s
    }

    fn settle(&mut self) {
        self.hosted
            .fixture
            .settle(&mut [&mut self.a, &mut self.b, &mut self.m])
            .expect("settled");
    }

    /// The user clicks the notification.
    fn click_notification(&mut self) {
        self.hosted.fixture.click(NOTIFICATION.0, NOTIFICATION.1);
        self.settle();
        assert!(self.m.press_serial().is_some(), "m got the click");
    }

    /// The string of the token `client` asks for as `spec` says.
    fn token(client: &mut TestClient, hosted: &mut Hosted, spec: TokenSpec) -> String {
        let token = client
            .request_activation_token(spec)
            .expect("a token request");
        hosted.fixture.roundtrip(client).expect("a roundtrip");
        client
            .activation_token(token)
            .expect("the compositor answered")
            .to_owned()
    }

    /// The token `m` asks for with its latest press (and its layer surface if `names_layer`),
    /// as mako does before it invokes the notification's action.
    fn token_of_m(&mut self, names_layer: bool) -> String {
        let spec = TokenSpec {
            surface: names_layer.then_some(ClientSurface::Layer(self.layer)),
            serial: true,
        };
        Self::token(&mut self.m, &mut self.hosted, spec)
    }

    /// `b` asks for its window to be activated with `token`: the request the host is sent.
    fn b_activates(&mut self, token: &str) -> Request {
        let wb = self.wb;
        self.b.activate(wb, token).expect("a request");
        self.settle();
        self.hosted.request()
    }
}

/// What the host was told of `request`'s token and source.
fn told(request: &Request) -> (Option<ActivationToken>, Option<ActivationSource>) {
    let RequestKind::Activate { token, source, .. } = &request.kind else {
        panic!("an activation: {request:?}");
    };
    (token.clone(), *source)
}

fn told_token(from_focused: bool, from_press: bool) -> Option<ActivationToken> {
    Some(ActivationToken {
        from_focused,
        from_press,
    })
}

/// mako's click: its layer surface takes no keyboard, so its token is not from the focused
/// client, but it was made with the click's serial, the seat's latest press: the host is told
/// it is from a press.
#[test]
fn a_click_on_a_keyboardless_layer_makes_a_token_from_a_press() {
    let mut s = Notified::new(5, KeyboardInteractivity::None);
    s.click_notification();
    assert_eq!(s.m.keyboard_focus(), None, "m takes no keyboard");
    let token = s.token_of_m(false);

    let request = s.b_activates(&token);

    assert_eq!(
        told(&request),
        (told_token(false, true), Some(ActivationSource::Client))
    );
}

/// KM1 and KM2 together (judgment-log 148): mako's token names its surface, which it destroys
/// a frame after the click; the host is told the token is from a press and allows it (as the
/// SDK's `Activation.FromFocusedOrClicked` does), and the application's window is activated.
#[test]
fn the_notification_click_activates_once_the_host_allows_a_token_from_a_press() {
    let mut s = Notified::new(5, KeyboardInteractivity::None);
    s.click_notification();
    let token = s.token_of_m(true);
    let layer = s.layer;
    s.m.destroy_layer_surface(layer).expect("destroyed");
    s.settle();

    let request = s.b_activates(&token);
    let (claim, _) = told(&request);
    assert_eq!(claim, told_token(false, true));
    let allowed = claim.is_some_and(|t| t.from_focused || t.from_press);
    s.hosted.answer(&request, Reply::Allow(allowed));
    s.settle();

    let outcomes = s.hosted.fixture.state().activation_outcomes().to_vec();
    assert_eq!(outcomes, [(s.idb, Outcome::Activated)]);
    assert_eq!(s.hosted.fixture.state().window_focus(), Some(s.idb));
    assert!(s.b.is_activated(s.wb));
}

/// An application's own token, made without a press, is from no press.
#[test]
fn an_apps_own_token_without_a_click_is_not_from_a_press() {
    let mut s = Notified::new(5, KeyboardInteractivity::None);
    s.click_notification();
    let spec = TokenSpec {
        surface: Some(s.wb.into()),
        serial: false,
    };
    let token = Notified::token(&mut s.b, &mut s.hosted, spec);

    let request = s.b_activates(&token);

    assert_eq!(told(&request).0, told_token(false, false));
}

/// A token that names another client's press (here the notification click `m` got, named by
/// `a`) is from no press: the press must be of the client that makes the token.
#[test]
fn a_token_naming_another_clients_press_is_not_from_a_press() {
    let mut s = Notified::new(5, KeyboardInteractivity::None);
    s.click_notification();
    let pressed = s.m.press_serial().expect("m's press");
    let token =
        s.a.request_activation_token_naming(pressed)
            .expect("a token request");
    s.settle();
    let token = s.a.activation_token(token).expect("answered").to_owned();

    let request = s.b_activates(&token);

    assert_eq!(
        told(&request).0,
        told_token(true, false),
        "a holds the keyboard"
    );
}

/// A token made a press's lifetime (a token's, m7-stage4-freeze 1.7) or longer after the
/// press it names is from no press.
#[test]
fn a_token_named_after_the_press_lifetime_is_not_from_a_press() {
    let mut s = Notified::new(5, KeyboardInteractivity::None);
    s.click_notification();
    s.hosted.fixture.state_mut().age_activation(TOKEN_LIFETIME);
    let token = s.token_of_m(false);

    let request = s.b_activates(&token);

    assert_eq!(told(&request).0, told_token(false, false));
}

/// A token made with the serial of a key is from no press: a daemon that took the keyboard
/// on demand and was typed into makes a token from the focused client alone. (The typing
/// hold is over before the activation, so that the host is asked.)
#[test]
fn a_keyboard_token_is_not_from_a_press() {
    let mut s = Notified::new(5, KeyboardInteractivity::OnDemand);
    s.click_notification();
    assert_eq!(s.m.keyboard_focus(), Some(ClientSurface::Layer(s.layer)));
    s.hosted.fixture.key(KEY_A, true);
    s.hosted.fixture.key(KEY_A, false);
    s.settle();
    let token = s.token_of_m(false);
    s.hosted.fixture.state_mut().age_activation(TYPING_QUIET);

    let request = s.b_activates(&token);

    assert_eq!(told(&request).0, told_token(true, false));
}

/// A host of version 4 is not told the press (the tier gate leaves it out).
#[test]
fn a_session_of_version_4_is_not_told_the_press() {
    let mut s = Notified::new(4, KeyboardInteractivity::None);
    s.click_notification();
    let token = s.token_of_m(true);

    let request = s.b_activates(&token);

    assert_eq!(
        told(&request),
        (told_token(false, false), Some(ActivationSource::Client))
    );
}

// --- The press must be the seat's latest press or key (judgment-log 148, D14). ---

/// After the notification click the user clicks `a`: `m`'s token, made later with its own
/// press, is from no press (a client the user clicked and then left cannot take the focus
/// later with its old press).
#[test]
fn a_press_followed_by_another_click_is_not_from_a_press() {
    let mut s = Notified::new(5, KeyboardInteractivity::None);
    s.click_notification();
    s.hosted.fixture.click(20.0, 20.0);
    s.settle();
    let token = s.token_of_m(false);

    let request = s.b_activates(&token);

    assert_eq!(told(&request).0, told_token(false, false));
}

/// A key typed after the press: the token is from no press. (The typing hold is over before
/// the activation, so that the host is asked.)
#[test]
fn a_press_followed_by_typing_is_not_from_a_press() {
    let mut s = Notified::new(5, KeyboardInteractivity::None);
    s.click_notification();
    s.hosted.fixture.key(KEY_A, true);
    s.hosted.fixture.key(KEY_A, false);
    s.settle();
    let token = s.token_of_m(false);
    s.hosted.fixture.state_mut().age_activation(TYPING_QUIET);

    let request = s.b_activates(&token);

    assert_eq!(told(&request).0, told_token(false, false));
}

/// A click on no client after the press (the empty desktop) is a press too: the token is
/// from no press.
#[test]
fn a_press_followed_by_a_click_on_no_client_is_not_from_a_press() {
    let mut s = Notified::new(5, KeyboardInteractivity::None);
    s.click_notification();
    let empty: Point<f64, GlobalLogical> = Point::new(1200.0, 750.0);
    let world = s.hosted.fixture.state().windows().world();
    assert!(
        !world.windows.iter().any(|w| w.rect.contains_point(empty)),
        "no window there"
    );
    s.hosted.fixture.click(empty.x(), empty.y());
    s.settle();
    let token = s.token_of_m(false);

    let request = s.b_activates(&token);

    assert_eq!(told(&request).0, told_token(false, false));
}

/// A key kokeWM takes after the press (a binding of the host's on F2 alone, which no client
/// gets) is a key too: the token is from no press.
#[test]
fn a_press_followed_by_a_key_kokewm_takes_is_not_from_a_press() {
    let mut s = Notified::new(5, KeyboardInteractivity::None);
    s.hosted.bind("F2", 9);
    s.click_notification();
    s.hosted.fixture.key(KEY_F2, true);
    s.hosted.fixture.key(KEY_F2, false);
    let binding = s.hosted.request();
    assert!(
        matches!(binding.kind, RequestKind::Binding { .. }),
        "{binding:?}"
    );
    s.hosted.answer(&binding, Reply::Commands(Vec::new()));
    s.settle();
    assert!(
        !s.a.keys().iter().any(|&(key, _)| key == KEY_F2),
        "the binding took F2"
    );
    let token = s.token_of_m(false);
    s.hosted.fixture.state_mut().age_activation(TYPING_QUIET);

    let request = s.b_activates(&token);

    assert_eq!(told(&request).0, told_token(false, false));
}

/// The press's own release and a motion after it are no new press: the token is from the
/// press.
#[test]
fn a_press_followed_by_its_release_and_motion_is_still_from_a_press() {
    let mut s = Notified::new(5, KeyboardInteractivity::None);
    s.click_notification();
    s.hosted.fixture.pointer_at(900.0, 600.0);
    s.settle();
    let token = s.token_of_m(false);

    let request = s.b_activates(&token);

    assert_eq!(told(&request).0, told_token(false, true));
}

// --- A press or key held for the policy's answer ends it too (FOCUS#1, J-12280). ---

/// A press that waits for the policy's answer (a binding's, pretended) is a press as soon as
/// the button goes down: `m`'s token, made while the press waits, is from no press.
#[test]
fn a_held_press_ends_the_activation_from_an_earlier_press() {
    let mut s = Notified::new(5, KeyboardInteractivity::None);
    s.click_notification();
    s.hosted.fixture.pointer_at(20.0, 20.0);
    s.settle();
    s.a.take_seat_events();
    let awaited = s.hosted.fixture.state_mut().policy.pretend_awaiting();
    s.hosted.fixture.button(BTN_LEFT, true);
    s.settle();
    assert!(
        s.hosted.fixture.state().input_waits() && s.a.seat_events().is_empty(),
        "the press waits: {:?}",
        s.a.seat_events()
    );
    let token = s.token_of_m(false);
    s.hosted
        .fixture
        .state_mut()
        .policy
        .pretend_answered(awaited);
    s.hosted.fixture.state_mut().policy_due();
    s.hosted.fixture.button(BTN_LEFT, false);
    s.settle();

    let request = s.b_activates(&token);

    assert_eq!(told(&request).0, told_token(false, false));
}

/// [`a_held_press_ends_the_activation_from_an_earlier_press`] with a key that waits.
#[test]
fn a_held_key_ends_the_activation_from_an_earlier_press() {
    let mut s = Notified::new(5, KeyboardInteractivity::None);
    s.click_notification();
    s.a.take_seat_events();
    let awaited = s.hosted.fixture.state_mut().policy.pretend_awaiting();
    s.hosted.fixture.key(KEY_A, true);
    s.settle();
    assert!(
        s.hosted.fixture.state().input_waits() && s.a.keys().is_empty(),
        "the key waits: {:?}",
        s.a.keys()
    );
    let token = s.token_of_m(false);
    s.hosted
        .fixture
        .state_mut()
        .policy
        .pretend_answered(awaited);
    s.hosted.fixture.state_mut().policy_due();
    s.hosted.fixture.key(KEY_A, false);
    s.settle();
    s.hosted.fixture.state_mut().age_activation(TYPING_QUIET);

    let request = s.b_activates(&token);

    assert_eq!(told(&request).0, told_token(false, false));
}
