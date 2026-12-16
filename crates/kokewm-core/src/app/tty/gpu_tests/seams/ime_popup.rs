// SPDX-License-Identifier: GPL-3.0-or-later
//! M2 I6 (L3): the input method's candidate window on the two heads of the seam goldens,
//! DP-2 at 1.5 and DP-4 at 1. Its client draws at the scale it is told (through its
//! viewport, as fcitx5 does with a fractional scale), and each head shows those texels one
//! to one where `place_ime_popup` put the popup, right below the text cursor of a white
//! window, and nothing of it on the other head.

use std::os::unix::net::UnixStream;

use koke_gpu::testing::{GpuTestEnv, SecondDevice};
use koke_render::reference::{Image8, Tolerance};
use smithay::backend::allocator::Fourcc;

use super::super::Session;
use super::{BLACK, Drive, LEFT, RIGHT, WHITE, assert_shows, over_black, sized_pattern, two_heads};
use crate::app::client::ClientCaps;
use crate::app::services::ServiceHost;
use crate::testkit::client::{ClientInputPopup, ShmContents, TestClient, TextInputRequest};
use crate::vk_smithay::testing::image;

/// DP-2 at 1.5: 400 x 200 logical pixels.
const LEFT_DRIVE: Drive = Drive::new((600, 300), 1.5);
/// DP-4 at 1, from x = 400.
const RIGHT_DRIVE: Drive = Drive::new((400, 300), 1.0);
const SEAM: i32 = 400;
/// The white window's buffer, at buffer scale 1.
const WINDOW: (i32, i32) = (120, 80);
/// The candidate window's logical size.
const POPUP: (i32, i32) = (100, 40);

impl Session {
    /// A client that holds the input method's privilege, added as the supervisor adds
    /// fcitx5, with its globals bound.
    fn connect_input_method(&mut self) -> TestClient {
        let (server, client) = UnixStream::pair().expect("a socket pair");
        let _departure = self
            .app
            .runtime
            .add_service_client(server, ClientCaps::INPUT_METHOD)
            .expect("the client is accepted");
        let mut client = TestClient::new(client).expect("a client");
        self.until(&mut client, "the client binds the globals", |_, c| {
            c.global_version("zwp_input_method_manager_v2").is_some()
        });
        let token = client.sync();
        self.until(&mut client, "the binds are processed", |_, c| {
            c.is_synced(token)
        });
        client
    }

    /// Lets `client`'s requests and their answers through.
    fn sync_client(&mut self, client: &mut TestClient, what: &str) {
        let token = client.sync();
        self.until(client, what, |_, c| c.is_synced(token));
    }
}

/// The candidate window's client draws it for scale `scale` (told as `wire` / 120, which it
/// waits for): a pattern buffer `scale` times its logical size, shown through its viewport
/// at its logical size. Returns the buffer's texels.
fn draw_at(s: &mut Session, im: &mut TestClient, popup: ClientInputPopup, wire: u32) -> Image8 {
    s.until(im, "the candidate window is told its scale", |_, c| {
        c.input_popup_preferred_scales(popup).fractional == Some(wire)
    });
    let px = |logical: i32| logical * i32::try_from(wire).expect("a small scale") / 120;
    let (width, height) = (px(POPUP.0), px(POPUP.1));
    let source = [0.0, 0.0, f64::from(width), f64::from(height)];
    im.set_viewport(popup, Some(source), Some(POPUP))
        .expect("the viewport");
    im.attach_input_popup(popup, ShmContents::SizedPattern { width, height })
        .expect("the buffer");
    sized_pattern(
        u32::try_from(width).expect("a width"),
        u32::try_from(height).expect("a height"),
    )
}

/// What a head driven as `drive` shows: white over the window's physical pixels `window`,
/// the candidate window's `texels` one to one from its physical corner `popup`, black
/// elsewhere.
fn window_and_popup(
    drive: Drive,
    window: Option<[i32; 4]>,
    popup: Option<((i32, i32), &Image8)>,
) -> Image8 {
    let (width, height) = (u32::from(drive.mode.0), u32::from(drive.mode.1));
    image(width, height, Fourcc::Xrgb8888, |x, y| {
        let (px, py) = drive.physical(x, y);
        if let Some(((left, top), texels)) = popup
            && let (Ok(tx), Ok(ty)) = (u32::try_from(px - left), u32::try_from(py - top))
            && tx < texels.width
            && ty < texels.height
        {
            return over_black(texels, tx, ty);
        }
        match window {
            Some([l, t, r, b]) if (l..r).contains(&px) && (t..b).contains(&py) => WHITE,
            _ => BLACK,
        }
    })
}

/// Compares both heads' screens with what they should show.
fn assert_heads(
    env: &GpuTestEnv,
    second: &SecondDevice,
    s: &mut Session,
    what: &str,
    left: &Image8,
    right: &Image8,
) {
    for (head, side, expected) in [(LEFT, "left", left), (RIGHT, "right", right)] {
        let actual = s.screen(head, second);
        assert_shows(
            env,
            &format!("{what}-{side}"),
            expected,
            &actual,
            Tolerance::BLENDED,
        );
    }
}

/// m2-plan I6 (L3): a candidate window at 1.5 and at 1. The white 120 x 80 window's frame is
/// at (40, 20) on DP-2, its text cursor at (10, 64), 2 x 16, on its surface: the 100 x 40
/// candidate window goes right below it, at (50, 100) on the desktop, which DP-2 shows from
/// its physical pixel (75, 150), drawn for 1.5 one texel per pixel (150 x 60). The window
/// moved to (440, 20), on DP-4, the candidate window follows to (450, 100), (50, 100) on
/// DP-4, drawn for 1 (100 x 40); DP-2 shows nothing of either.
#[test]
fn a_candidate_window_shows_one_to_one_at_1_5_and_at_1() {
    let env = GpuTestEnv::new("a_candidate_window_shows_one_to_one_at_1_5_and_at_1");
    let second = env.second_device();
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = two_heads(dir.path(), LEFT_DRIVE, RIGHT_DRIVE, SEAM);
    let mut app = s.connect();
    let (width, height) = WINDOW;
    let id = s.place_window(
        &mut app,
        ShmContents::White { width, height },
        None,
        (40.0, 20.0),
    );
    let mut im = s.connect_input_method();
    im.create_input_method().expect("an input method");
    s.sync_client(&mut im, "the input method is made");
    let text_input = app.text_input().expect("a text input");
    s.sync_client(&mut app, "the text input is made");
    app.text_input_requests(
        text_input,
        &[
            TextInputRequest::Enable,
            TextInputRequest::CursorRectangle {
                x: 10,
                y: 64,
                width: 2,
                height: 16,
            },
            TextInputRequest::Commit,
        ],
    )
    .expect("the requests");
    s.sync_client(&mut app, "the text input is enabled");
    let popup = im
        .create_input_popup_without_buffer()
        .expect("a popup surface");
    im.create_fractional_scale(popup)
        .expect("a fractional scale");

    let texels = draw_at(&mut s, &mut im, popup, 180);
    s.until_shown(&mut im, &[LEFT]);
    assert_eq!(im.input_popup_rectangles(popup), [[0, -16, 2, 16]]);
    let left = window_and_popup(
        LEFT_DRIVE,
        Some([60, 30, 240, 150]),
        Some(((75, 150), &texels)),
    );
    let right = window_and_popup(RIGHT_DRIVE, None, None);
    assert_heads(&env, &second, &mut s, "at-1.5", &left, &right);

    s.move_window(id, (440.0, 20.0));
    let texels = draw_at(&mut s, &mut im, popup, 120);
    s.until_shown(&mut im, &[RIGHT]);
    let left = window_and_popup(LEFT_DRIVE, None, None);
    let right = window_and_popup(
        RIGHT_DRIVE,
        Some([40, 20, 160, 100]),
        Some(((50, 100), &texels)),
    );
    assert_heads(&env, &second, &mut s, "at-1", &left, &right);

    s.end();
    drop(second);
    env.finish();
}
