# IME support for kokeWM (Japanese input with fcitx5 + mozc, possibly ibus): protocols, Smithay status, relay design and tests, as of 2026-09

確信度: **high**

## Executive summary

1. The 2026 client side has settled on zwp_text_input_v3. GTK3/4, Qt6 (QT_IM_MODULES="wayland;fcitx"), Firefox and winit all use it. Chromium now turns on Wayland IME with text-input-v3 by default: kWaylandTextInputV3 is FEATURE_ENABLED_BY_DEFAULT and IsImeEnabled() returns true with no flag. The change landed on 2025-04-10 (around M137), so the user's Chromium 153 and Electron 37 and later need no flags. Only old Electron runtimes (the user has electron34 to electron36 installed) still need --enable-wayland-ime --wayland-text-input-version=3; without the version switch they fall back to text-input-v1.
2. On the server side, implement zwp_input_method_v2 with input-popup and keyboard grab, plus zwp_virtual_keyboard_v1. fcitx5 5.1.12 and later and ibus 1.5.32 and later support it. Smithay only has the v2 stack, and sway, labwc, niri and cosmic all use it. zwp_input_method_v1 (used by KWin and by the user's current Wayfire setup) is a valid alternative. Wayfire's maintainer calls im-v2 "a gross hack" because of the round trip through the virtual keyboard. v1 is not in Smithay, though: the v1 PR #1950 was closed without merging and issue #1914 was closed as not planned.
3. Smithay's stock IME modules are usable, as niri and cosmic show, but I found real defects:
   - It sends `unavailable` to the existing input method instead of the new one (input_method_handle.rs:58-69).
   - It forwards commit/preedit/delete to the text-input immediately instead of double-buffering them until commit, and it never drops stale commits after a focus switch. Wayfire does drop them.
   - The keyboard grab is a Smithay KeyboardGrab, so it cannot coexist with popup grabs. niri documents this, and PR #2147 (open) tries to fix it.
   - Virtual keyboards skip the compositor's input pipeline and silently swap keymaps. PR #2159 (open) addresses this.
   - The grab never re-sends the keymap when the layout changes, and nothing enforces the 4000-byte text limit.
4. Recommendation: build kokeWM's own small IME subsystem. Its core is a pure `ime::Relay` state machine with no Wayland types, fed by thin protocol adapters (text-input-v3, input-method-v2, virtual-keyboard, and later optionally im-v1 or text-input-v1). Key interception becomes a post-routing stage in kokeWM's input pipeline, not a Smithay KeyboardGrab. Use Jay's TextInputConnection design and labwc's ime.c as references.
5. Popup placement should be a pure function. It takes the cursor rectangle in global logical space, picks the output that contains or is nearest to it (not the window's output), and applies xdg-positioner-style flip-Y and slide-X inside that output's usable area. It snaps to that output's physical pixel grid and tells the popup that output's scale (wl_surface.enter plus fractional-scale).
6. Xwayland/XIM needs no protocol work in the compositor. It does need:
   - an Xwayland DISPLAY that exists before fcitx5 starts, or a hand-over with fcitx5-remote -x;
   - XMODIFIERS=@im=fcitx;
   - correct placement of override-redirect candidate windows on scaled outputs. This is an open xwayland-satellite issue (#463), and a candidate-popup request (#92) is also open.
7. fcitx5 creates and destroys the popup wl_surface on every show/hide, and by default creates and destroys a zwp_virtual_keyboard_v1 (with a keymap upload) on every activate/deactivate. That makes IME focus churn a prime source of compositor leaks, so leak tests belong in the IME test suite.
8. Testing: table-driven unit tests on the relay, property tests on placement, and an in-process headless fixture (niri pattern: a test input backend plus wayland-client fake text-input and fake input-method clients) for end-to-end protocol scenarios.

## Recommendation

Go with option B: own relay core, im-v2 first, and a trait seam for later back-ends. Suggested order:

- **M1 (P0), core typing.** zwp_text_input_v3 (manager v1), zwp_input_method_v2 with popup and keyboard grab, and zwp_virtual_keyboard_v1.
  - Restrict IM and VK globals to a privileged client. kokeWM spawns fcitx5, or uses fcitx5-wayland-launcher with WAYLAND_SOCKET; a config allowlist is the fallback.
  - IM key interception is a stage in kokeWM's own key pipeline: libinput, xkb update, compositor shortcuts / shortcut-inhibit, routing (focus, popup grab), IM stage, then client.
  - IM-owned VK events enter after the IM stage (no shortcuts, no re-interception).
  - Use content-hashed keymap switching when a VK keymap goes to the client.
  - Track press/release ownership per keycode (IM vs client) and synthesize releases on grab end or IM death.
  - Re-send keymap, modifiers and repeat_info to the grab whenever they change.
  - Double-buffer IM state; drop IM commits whose serial is older than the done sent at the last focus change. On disconnect, send an empty preedit plus done to the old text-input.
  - Enforce the 4000-byte limits.
  - Add an emergency shortcut handled before the IM stage that bypasses the IM grab, and one that restarts the IM.
- **M1, popups.** Place popups with the pure function: global logical cursor rect, output containing or nearest to it, xdg-positioner rules (anchor bottom-left, gravity bottom-right, flip_y, slide_x) inside that output's non-exclusive area, then snap to that output's physical pixel grid.
  - Send wl_surface.enter and preferred fractional scale for that output before the popup's first configure/commit. Re-evaluate on every popup commit.
  - Render IME popups in a top overlay layer, above layer-shell, untouched by wobbly/open-close deformation. The anchor comes from the window's logical layout position, not the deformed mesh.
  - Hide popups while a window is being interactively moved or wobbling, and show them again on settle. This is an opinion to confirm with the user.
- **M2 (P1).**
  - wlr-foreign-toplevel-management, activated state and app_id, for fcitx5 per-app input state; restrict it to privileged clients.
  - ext-background-effect for popup blur (Smithay already provides the protocol; it plugs into the blur work).
  - Session integration: start or hand over Xwayland/satellite before fcitx5 (or run fcitx5-remote -x), and export XMODIFIERS=@im=fcitx, QT_IM_MODULES="wayland;fcitx", and GTK_IM_MODULE unset.
- **M3 (P2), only if needed.**
  - zwp_text_input_v3 version 2.
  - An internal SimpleIm back-end (compose / unicode entry when no IM is running).
  - zwp_input_method_v1 back-end if im-v2 plus VK shows problems the user never had on Wayfire.
  - text-input-v1 only if an important Electron app is stuck on runtime 36 or older; prefer launching it with --enable-wayland-ime --wayland-text-input-version=3 or under XWayland.
- **Watch, don't build:** xx-input-method-v2, xx-text-input-v3, xx-keyboard-filter-v1.
- **Smithay fork patches:** only decoupling (gate the seat/keyboard.rs text-input hooks) and, if convenient, pick up PR #2159's VK-as-device model. Don't build on Smithay's input_method/text_input modules.

## Verified facts

- Chromium enables Wayland IME with text-input-v3 by default: kWaylandTextInputV3 is FEATURE_ENABLED_BY_DEFAULT, and IsImeEnabled() returns true when the feature is on, even without --enable-wayland-ime.  
  根拠: https://raw.githubusercontent.com/chromium/chromium/main/ui/base/ui_base_features.cc lines 121-122; https://raw.githubusercontent.com/chromium/chromium/main/ui/ozone/platform/wayland/host/wayland_input_method_context.cc lines 70-85 (as of 2026-09-28 (Chromium main))
- The commit that made WaylandTextInputV3 the default is dated 2025-04-10 ('[ozone/wayland] Make WaylandTextInputV3 enabled by default'). Mapping it to about M137 is my inference from the date.  
  根拠: https://chromium.googlesource.com/chromium/src/+/e48954bdc391fcba2fd20a5a40a8a16332cf1638 (as of 2025-04-10)
- Chromium selects text-input-v1 only when --enable-wayland-ime plus --wayland-text-input-version=1 are given. Otherwise it uses v3 (feature on, or switch=3). It binds zwp_text_input_manager_v3 at version 1 at most.  
  根拠: chromium ui/ozone/platform/wayland/host/wayland_input_method_context.cc lines 274-305; ui/ozone/platform/wayland/host/wayland_connection.cc lines 89-90, 746-749 (as of 2026-09-28)
- zwp_text_input_v3 in wayland-protocols is now interface version 2. The new features are action/submit, language, set_available_actions, show/hide_input_panel, preedit_hint, and content hints on_screen_input_provided/no_emoji/preedit_shown.  
  根拠: scratchpad/repos/wayland-protocols/unstable/text-input/text-input-unstable-v3.xml:50, 212-221, 461-570 (as of 2026-09-09)
- text-input-v3 limits surrounding text to 4000 bytes, and all indices are byte offsets on UTF-8 boundaries.  
  根拠: scratchpad/repos/wayland-protocols/unstable/text-input/text-input-unstable-v3.xml:61-62, 146 (as of 2026-09-09)
- The experimental protocols xx-text-input-v3 (v3), xx-input-method-v2 (with an xdg-positioner-like xx_input_popup_positioner_v1 and no keyboard grab) and xx-keyboard-filter-v1 (IM consume/passthrough of queued key events) exist in wayland-protocols. input-method-unstable-v2 is NOT in wayland-protocols; it ships in wayland-protocols-misc.  
  根拠: scratchpad/repos/wayland-protocols/experimental/xx-input-method/xx-input-method-v2.xml:50,473-530,670,913; experimental/xx-keyboard-filter/xx-keyboard-filter-v1.xml:30-99; ~/.cargo/registry/src/*/wayland-protocols-misc-0.3.12/protocols/input-method-unstable-v2.xml (as of 2026-09-09)
- The input-method-v2 spec says `unavailable` must be the only event on a NEW input_method object if one already exists for the seat. commit_string, set_preedit_string and delete_surrounding_text are double-buffered until input_method.commit, and commits with a stale serial must not change state.  
  根拠: wayland-protocols-misc-0.3.12/protocols/input-method-unstable-v2.xml:206-306, 340-352 (as of 0.3.12)
- Smithay master InputMethodHandle::add_instance sends `unavailable` to the EXISTING instance and never tracks the new one. The untracked second instance can still forward commit_string (its user data holds the text-input handle), and destroying it clears the real instance.  
  根拠: scratchpad/repos/smithay-upstream/src/wayland/input_method/input_method_handle.rs:58-69, 188-241, 322-325 (as of 2026-09-25 (928d4a9))
- Smithay forwards IM commit_string, preedit and delete requests to the text-input as soon as they arrive, with no pending state. On commit it only sends done(serial) or done(0).  
  根拠: scratchpad/repos/smithay-upstream/src/wayland/input_method/input_method_handle.rs:207-241; src/wayland/text_input/text_input_handle.rs:157-168 (as of 2026-09-25)
- Smithay implements the IM keyboard grab as a KeyboardGrab installed with keyboard_handle.set_grab. It sends keymap, repeat_info and modifiers only when the grab starts, and the grab's input() forwards every key.  
  根拠: scratchpad/repos/smithay-upstream/src/wayland/input_method/input_method_handle.rs:276-314; src/wayland/input_method/input_method_keyboard_grab.rs:37-84 (as of 2026-09-25)
- niri notes that Smithay cannot do overlapping grabs and skips popup keyboard grabs while an IME grab is active. Smithay PR #2147 (open) moves the IM grab to a post-routing interceptor that tracks which sink owns each press/release.  
  根拠: scratchpad/repos/niri/src/handlers/xdg_shell.rs:427-430; https://github.com/Smithay/smithay/pull/2147 (as of 2026-09-26)
- Smithay's virtual keyboard writes key events straight to the focused client's wl_keyboard, skipping compositor bindings, grabs and shortcut inhibition, and switches keymaps silently. PR #2159 (open) reworks it into a real input device.  
  根拠: scratchpad/repos/smithay-upstream/src/wayland/virtual_keyboard/virtual_keyboard_handle.rs:92-121; https://github.com/Smithay/smithay/pull/2159 (as of 2026-09-26)
- Smithay compares keymaps by content hash, so re-sending an identical keymap from an IM virtual keyboard does not cause keymap ping-pong. Physical input re-sends the seat keymap if a VK keymap is active.  
  根拠: scratchpad/repos/smithay-upstream/src/input/keyboard/mod.rs:803-843, 1554-1559; src/input/keyboard/keymap_file.rs:101-116 (as of 2026-09-25)
- Smithay text-input-v3 advertises manager version 1 only. It drops all text-input requests while no IM instance exists (unless compositor_input_method is set). Keyboard focus changes are hard-wired to IM deactivate and text-input leave/enter in wayland/seat/keyboard.rs.  
  根拠: scratchpad/repos/smithay-upstream/src/wayland/text_input/mod.rs:65; text_input_handle.rs:240-243; src/wayland/seat/keyboard.rs:245-259, 280-291 (as of 2026-09-25)
- Smithay has no text-input-v1 or input-method-v1. PR #1950 (feat: text_input_v1, input-method-v1, input-panel-v1) was closed unmerged, and issue #1914 ('Would an input-method-v1 implementation be accepted?') was closed as not_planned. PR #1852 (multiple input methods) was also closed unmerged.  
  根拠: https://github.com/Smithay/smithay/pull/1950 ; https://github.com/Smithay/smithay/issues/1914 ; https://github.com/Smithay/smithay/pull/1852 (as of 2026-09-28)
- Smithay implements ext_background_effect_manager_v1 (blur). fcitx5 switched its input-panel blur from kde-blur to ext-background-effect in 5.1.20, so IME popups can be blurred through a standard protocol.  
  根拠: scratchpad/repos/smithay-upstream/src/wayland/background_effect/mod.rs:1-30; https://github.com/fcitx/fcitx5/blob/master/src/ui/classic/waylandinputwindow.cpp (updateBlur, ExtBackgroundEffectManagerV1); https://github.com/niri-wm/niri/issues/3917 (comment 2026-06-21) (as of 2026-09)
- fcitx5 im-v2 grabs the keyboard on activate+done and releases it on deactivate. It runs its own key repeat and emits it as virtual-keyboard release+press pairs. By default it creates and destroys a zwp_virtual_keyboard_v1 on each activate/deactivate (PersistentVirtualKeyboard=false). It resets the xkb mask on deactivate, which its own source says breaks caps lock / num lock.  
  根拠: https://github.com/fcitx/fcitx5/blob/master/src/frontend/waylandim/waylandimserverv2.cpp (ic_->done handler ~L171-250, repeat() ~L287-304); src/frontend/waylandim/waylandim.h (PersistentVirtualKeyboard option) (as of 2026-09-28 (fcitx5 master))
- The fcitx5 popup destroys its wl_surface whenever the candidate window hides and recreates it on show. It follows wl_surface.enter scale and wp_fractional_scale_v1 plus wp_viewporter (config-gated), and it does not use text_input_rectangle.  
  根拠: https://github.com/fcitx/fcitx5/blob/master/src/ui/classic/waylandinputwindow.cpp (update(): hide path destroyWindow; getInputPopupSurface); src/ui/classic/waylandwindow.cpp (updateScale, enter handler) (as of 2026-09-28)
- fcitx5's per-application IC detection (DetectApplication) on wlroots-like compositors reads zwlr_foreign_toplevel_manager_v1 (app_id plus activated state). There are separate Plasma and COSMIC monitors.  
  根拠: https://github.com/fcitx/fcitx5/blob/master/src/frontend/waylandim/wlrappmonitor.cpp lines 19-90 (as of 2026-09-28)
- Minimum IM versions for im-v2 compositors: IBus 1.5.32 or later (1.5.29 only has im-v1 and crashes with 'No input_method global'), and fcitx5 5.1.12 or later for sound im-v2 handling. The user has fcitx5 5.1.22 and ibus 1.5.34.  
  根拠: https://github.com/pop-os/cosmic-session/issues/185 ; `pacman -Q fcitx5 ibus` on the user's machine (as of 2026-02 / 2026-09-28)
- Wayfire disables its core im-v2 relay by default and says 'the input-method-v1 protocol works better in many cases'. Its input-method-v1 plugin (added 2024-03-02) relays text-input-v1 and v3 to im-v1 and intercepts keys through a pre-client-input signal. The user runs Wayfire with input-method-v1, enable_text_input_v3=true and enable_text_input_v1=false.  
  根拠: ~/git/wayfire-github/metadata/workarounds.xml:61-63; ~/git/wayfire-github/plugins/protocols/input-method-v1.cpp:128-216; git log 35729252 message; ~/.config/wayfire.ini:117, 352-354 (as of 2026-05-11 (wayfire master))
- Wayfire's im-v2 relay ignores IM commits whose serial is older than the last done it sent after a focus switch. It treats virtual keyboards from the IM client as 'IM-sent' so they are never fed back into the grab.  
  根拠: ~/git/wayfire-github/src/core/seat/input-method-relay.cpp:69-81, 231-271 (as of 2026-05-11)
- Wayfire's im-v1 context tracks keys pressed toward the IM and toward the client separately, and synthesizes releases when the IM dies or deactivates, to avoid stuck keys and modifiers.  
  根拠: ~/git/wayfire-github/plugins/protocols/input-method-v1.cpp:55-104, 163-176 (as of 2026-05-11)
- labwc places IME popups in layout coordinates. It uses the output nearest the cursor rect, xdg-positioner rules (anchor bottom-left, flip_y, slide_x), subtracts invisible CSD margins, raises popups above layer-shell, and sends text_input_rectangle relative to the popup. A sway issue thread recommends labwc's ime.c as the reference for correct focus/enable handling with Chromium.  
  根拠: https://raw.githubusercontent.com/labwc/labwc/master/src/input/ime.c lines 20-100, 179-262; https://github.com/swaywm/sway/issues/8276 (comment 2025-04-28) (as of 2026-09-28)
- Jay (Rust, not Smithay) models IME as an explicit TextInputConnection between one text-input and a `dyn InputMethod` (a real im-v2 client or a built-in SimpleIm), with typed connect and disconnect reasons. On disconnect it sends an empty preedit/commit plus done. Its IM keyboard grab re-sends the keymap whenever keyboard state changes and runs after compositor shortcuts, without replacing the focus target.  
  根拠: scratchpad/repos/jay/src/ifs/wl_seat/text_input.rs:22-58, 150-191; src/ifs/wl_seat/text_input/zwp_input_method_keyboard_grab_v2.rs:30-110; src/ifs/wl_seat/event_handling.rs:1079-1092 (as of 2026-09-28 (cc66acd))
- niri and cosmic-comp both use Smithay's stock InputMethodHandler, placing the popup below the text rect or flipping it above within the window's popup target rect. cosmic-comp also uses set_compositor_input_method for libei text injection.  
  根拠: scratchpad/repos/niri/src/handlers/mod.rs:237-274; src/handlers/xdg_shell.rs:1306-1313, 1368-1392; scratchpad/repos/cosmic-comp/src/wayland/handlers/input_method.rs:12-42; src/libei.rs:173-208 (as of 2026-09-25)
- wlroots 0.20 has text-input-v3, input-method-v2 and virtual-keyboard-v1 but no text-input-v1 or im-v1 (Wayfire implements those in its own plugin).  
  根拠: ~/git/wlroots/types/ (wlr_text_input_v3.c, wlr_input_method_v2.c, wlr_virtual_keyboard_v1.c) at tag 0.20.0-rc1 (as of 2026-02-01)
- The Fcitx wiki says Electron's only native option was text-input-v1 via --enable-wayland-ime, that KWin uses zwp_input_method_v1, and that XWayland IME support is 'as good as normal X11'.  
  根拠: https://fcitx-im.org/wiki/Using_Fcitx_5_on_Wayland (as of 2026-09-28 (page content; Electron guidance predates the Chromium v3 default))
- KWin only allows a privileged IM client, which it starts itself and hands a socket fd. fcitx5-wayland-launcher can forward a compositor-provided WAYLAND_SOCKET to an already-running fcitx5 over D-Bus.  
  根拠: https://www.csslayer.info/wordpress/linux/use-plasma-5-24-to-type-in-alacritty-or-any-other-text-input-v3-client-with-fcitx-5-on-wayland/ ; https://www.csslayer.info/wordpress/fcitx-dev/fcitx-5-and-multiple-wayland-compositor/ (as of 2022-01)
- xwayland-satellite has open IME-related issues: #92 (no fcitx candidate popup) and #463 (override-redirect popups misplaced on scaled outputs). Users report fcitx5 XIM failing when fcitx5 starts before satellite provides DISPLAY (a startup race).  
  根拠: https://github.com/Supreeeme/xwayland-satellite/issues/92 ; https://github.com/Supreeeme/xwayland-satellite/issues/463 ; https://github.com/Supreeeme/xwayland-satellite/issues/324 (as of 2026-07/09)
- niri's test suite runs the compositor in-process with a Fixture (calloop), a TestInputBackend for injecting keys, and wayland-client test clients over socketpairs. This pattern can be reused for IME tests.  
  根拠: scratchpad/repos/niri/src/tests/fixture.rs:1-60; src/tests/test_input_backend.rs:1-40; src/tests/client.rs (as of 2026-09-25)

## Smithay status

### Provided

- zwp_text_input_v3 at manager version 1 (src/wayland/text_input): enable/disable, double-buffered TI state, serial tracking, enter/leave tied to keyboard focus, set_compositor_input_method escape hatch
- zwp_input_method_v2 at manager version 1 (src/wayland/input_method): activate/deactivate/surrounding/content_type/done, per-client global filter, InputMethodHandler popup callbacks
- zwp_input_popup_surface_v2 as PopupKind::InputMethod, integrated with PopupManager
- zwp_input_method_keyboard_grab_v2 (keymap, repeat_info, modifiers on grab start; keys forwarded)
- zwp_virtual_keyboard_v1 (src/wayland/virtual_keyboard), with content-hashed keymap switching
- ext_background_effect_manager_v1 (blur) for IME popup blur; wp_fractional_scale_v1 and wp_viewporter for crisp popups
- KeyboardHandle::inject_text_keysyms and libei ei_text (compositor-side text injection)

### Missing / partial

- zwp_text_input_v3 interface version 2 (actions, language, preedit_hint, show/hide_input_panel): not implemented
- zwp_input_method_v1 / zwp_input_panel_v1 / zwp_text_input_v1: absent (PR #1950 closed unmerged, issue #1914 not_planned)
- input-method-v2 `unavailable` sent to the wrong object; second IM instance not isolated (input_method_handle.rs:58-69)
- IM requests not double-buffered and no stale-serial filtering across focus changes (input_method_handle.rs:207-241)
- IM keyboard grab is a routing KeyboardGrab, so it conflicts with xdg_popup and other grabs (PR #2147 open); no press/release ownership tracking across grab start/end; keymap not re-sent on layout change; repeat_info not re-sent on config change
- Virtual keyboard skips compositor bindings, grabs and inhibitors and swaps keymaps behind the compositor's back (PR #2159 open)
- No 4000-byte limit checks on surrounding text or commit/preedit strings
- Popup placement left entirely to the compositor; PopupSurface location is surface-local with no output awareness
- text-input enter/leave and IM deactivate hard-wired into wayland/seat/keyboard.rs focus code (no way to substitute your own relay without leftover coupling)
- Experimental xx-input-method-v2 / xx-text-input-v3 / xx-keyboard-filter-v1: none

### Likely patches needed

- Fork: remove or gate the text_input/input_method hooks in src/wayland/seat/keyboard.rs (enter_internal, leave) behind a feature or callback, so kokeWM's own relay drives enter/leave
- Fork: expose a post-routing key interception point (or adopt PR #2147's interceptor) so IM interception coexists with popup/DnD grabs; alternatively do interception in the KeyboardHandle::input filter closure and keep IM out of KeyboardGrab entirely
- Fork: adopt PR #2159-style virtual keyboard as a real input device, plus a way to tag devices as 'owned by the IM client' so they skip the IM stage and shortcut evaluation
- If kokeWM keeps using Smithay's modules instead of its own: fix add_instance to send unavailable to the new object, add pending/current IM state with serial check, re-send keymap and repeat_info to the grab on change, and enforce the 4000-byte limits
- Optional upstreaming: text-input-v3 version 2 in the server bindings (wayland-protocols 0.32.13 needs to carry the v2 XML)

## Prior art

### Wayfire (the user's daily driver)
- Approach: Core im-v2 relay (disabled by default) plus an input-method-v1 plugin relaying text-input-v1 and v3 to im-v1. IM keys are intercepted at a pre-client-input signal after compositor bindings. It tracks pressed keys toward the IM and toward the client and synthesizes releases. The popup is clamped to the view's output. Stale IM commits after a focus change are ignored.
- Lessons: Treat IM interception as a pipeline stage, not a grab. Track key ownership. Ignore stale IM commits. The maintainer's preference for im-v1 shows that the virtual-keyboard round trip is the fragile part. Weakness: clamping to the view's output (not the output under the cursor) and placement that ignores view transforms (wobbly).

### labwc (ime.c, derived from sway)
- Approach: Relay with explicit update_active_text_input and update_text_inputs_focused_surface. Virtual keyboards from the IM client skip the grab. Disable from an unfocused client is ignored. Physical modifiers are re-sent to the client when the grab ends. Popups use xdg-positioner rules on the output nearest the cursor, with CSD margin correction, and are raised above layer-shell.
- Lessons: Community-recommended reference for Chromium focus/enable correctness (sway#8276). Copy its placement algorithm and its focus-sync rules.

### Jay (Rust, own protocol stack)
- Approach: TextInputConnection object linking exactly one text-input, one `dyn InputMethod` and one surface, with typed connect/disconnect reasons. A built-in SimpleIm (compose/unicode) implements the same trait as the real im-v2 client. The keyboard-grab trait returns 'forward to node?'. The keymap is re-sent when keyboard state id changes. Text size is capped at 4000 bytes.
- Lessons: Closest to the recommended kokeWM design: a small trait-bounded core, pluggable IM back-ends, explicit lifecycle and no global grab. Its popup positioning is output-local with flip and slide.

### niri
- Approach: Stock Smithay modules. The IME popup is unconstrained within the window's popup target rect, below the text or flipped above, and re-unconstrained on every popup commit. The popup gets the output's scale and transform before tracking. Popup grabs are skipped while an IME grab is held.
- Lessons: Shows stock Smithay works well enough for many users, but also shows the grab conflict (Telegram/LibreOffice popups, PR #2147). The in-process test fixture is a good template.

### cosmic-comp
- Approach: Stock Smithay modules with shell.unconstrain_popup. libei text injection through set_compositor_input_method. The input method global is filtered to non-sandboxed clients.
- Lessons: The global filter pattern for restricting IM and virtual keyboard to trusted clients. Its PR author (#2147) describes LibreOffice/GTK popups breaking while an IME is active.

### KWin
- Approach: zwp_input_method_v1 with a privileged IM client launched by KWin through a passed socket (fcitx5-wayland-launcher can hand it to a running daemon). Supports text-input v1, v2 and v3.
- Lessons: Privileged spawn is the right security model for an IM that sees keystrokes. im-v1 is a viable fallback back-end if im-v2 plus virtual keyboard misbehaves.

### fcitx5 5.1.22 (the IM itself)
- Approach: im-v2 path: grab on activate, release on deactivate. Unhandled keys go out through zwp_virtual_keyboard_v1 (recreated per activation by default). Repeat is done inside fcitx5 as VK release+press pairs. The popup wl_surface is recreated per show. It supports fractional scale, viewporter and ext-background-effect blur. It needs wlr-foreign-toplevel for per-app state.
- Lessons: The compositor must be cheap and leak-free under VK and popup churn. It must send repeat_info to the grab. It must deliver popup scale before the first draw. Providing wlr-foreign-toplevel to the IM enables per-app on/off state.

## Options

### A. Use Smithay's stock text_input/input_method/virtual_keyboard modules (niri and cosmic approach) (effort S, risk medium)
Wire up InputMethodHandler and the popup callbacks, write only placement code, and live with or patch the known bugs.

Pros:
- Fastest path to typing Japanese (days)
- Same behaviour as niri and cosmic, which many fcitx5 users run
- Upstream fixes (PR #2147, #2159) arrive for free if merged

Cons:
- Known correctness bugs: unavailable misrouted, no double-buffering or stale-serial filter, grab conflicts with popups, VK skips the pipeline
- Logic is spread across Arc<Mutex> handles and seat/keyboard.rs hooks, hard to unit test and against the user's module principles
- No room to add im-v1 or text-input-v1 back-ends later

### B. Own IME subsystem: pure relay core plus thin protocol adapters (ti-v3, im-v2, vk-v1); patch the fork only to remove coupling (recommended) (effort M, risk low)
kokeWM::ime holds a Wayland-free Relay state machine (events in, actions out), a KeyRouter stage in the input pipeline, and a pure popup placement function. Protocol shells for zwp_text_input_v3, zwp_input_method_v2 plus popup plus grab, and zwp_virtual_keyboard_v1 are written against wayland-server and wayland-protocols(-misc) bindings, reusing Smithay only for seat, xkb, compositor roles and popups. The Smithay fork gates the text-input hooks in seat/keyboard.rs.

Pros:
- Fixes every defect found in Smithay by construction (double-buffering, serials, key ownership, keymap resend, size limits)
- Testable without Wayland; matches the user's trait-boundary and pure-core principles
- Other back-ends (im-v1, SimpleIm/compose, text-input-v1, xx-* protocols) plug into the same InputMethodPort/TextInputPort traits
- Clean hook for future plugins: read-only IME state observers, not protocol access

Cons:
- About 1.5-2.5k lines of Rust plus tests to own
- Must track protocol evolution yourself (text-input-v3 v2, xx-*)
- Small divergence from Smithay upstream in seat/keyboard.rs

### C. im-v1 as primary back-end (KWin/Wayfire-plugin style), possibly plus text-input-v1 (effort M, risk medium)
Same relay core as B, but the first back-end is zwp_input_method_v1 plus zwp_input_panel_v1. Unhandled keys come back on the context's key/modifiers requests and are delivered with the seat keymap, with no virtual keyboard device. text-input-v1 supports old Electron.

Pros:
- Matches the user's working Wayfire setup (input-method-v1 plugin)
- No per-activation VK create/destroy, no keymap swapping, simpler key ownership
- Maintainer-level evidence (Wayfire) that it 'works better in many cases'

Cons:
- No Smithay code at all (PR #1950 closed); protocol is old and weakly specified (input_panel overlay semantics)
- The fcitx5 v1 path is exercised mainly on KWin/Weston/Wayfire; the v2 path is exercised on sway/labwc/hyprland/niri/cosmic
- ibus on Wayland is moving to v2; v1 adds a second codepath to maintain if both are needed

### D. Target experimental xx-input-method-v2 + xx-text-input-v3 + xx-keyboard-filter-v1 (effort XL, risk high)
Build on the new experimental protocols, where the compositor queues keys and the IM answers consume or passthrough, with no virtual keyboard.

Pros:
- Cleanest key model (no VK round trip), positioner-based popups
- Future-proof if they get stabilized

Cons:
- Experimental; the spec says not to expose without opt-in
- No IM I checked implements them (fcitx5 master has no xx code in the waylandim frontend); clients do not use xx-text-input
- You would still need im-v2 for real use

## Protocols and interfaces

- P0 zwp_text_input_manager_v3 / zwp_text_input_v3 (interface v1; the spec is now v2). Smithay: provided (manager v1), with caveats. Chromium binds at most v1.
- P0 zwp_input_method_manager_v2 / zwp_input_method_v2 (wayland-protocols-misc). Smithay: provided but buggy (unavailable misroute, no double-buffer, no stale-serial filter). Recommend a kokeWM-owned implementation.
- P0 zwp_input_popup_surface_v2. Smithay: provided (PopupKind::InputMethod), placement left to the compositor. text_input_rectangle semantics are ambiguous; fcitx5 ignores it; follow labwc (popup-relative).
- P0 zwp_input_method_keyboard_grab_v2. Smithay: provided as a KeyboardGrab (conflicts with popup grabs; PR #2147 open). Implement as a pipeline interceptor.
- P0 zwp_virtual_keyboard_manager_v1 / zwp_virtual_keyboard_v1. Smithay: provided but skips the pipeline (PR #2159 open). Restrict to privileged clients; treat IM-owned VKs specially.
- P0 wl_keyboard v7+ keymap / repeat_info delivery and wl_surface.enter for popups. Smithay: provided.
- P1 wp_fractional_scale_v1 + wp_viewporter (fcitx5 popup uses them when enabled). Smithay: provided.
- P1 ext_background_effect_manager_v1 (fcitx5 5.1.20+ popup blur). Smithay: provided.
- P1 zwlr_foreign_toplevel_manager_v1 (fcitx5 DetectApplication / per-app state). Smithay: not provided (only ext-foreign-toplevel-list); implement in kokeWM, privileged only.
- P1 Security: per-client global filter / privileged spawn via WAYLAND_SOCKET (not a protocol; Smithay filter closures support it). Optionally wp_security_context_v1 to deny IM/VK globals to sandboxed clients (Smithay: provided).
- P1 D-Bus/env: none required from the compositor for fcitx5. fcitx5-wayland-launcher (D-Bus hand-over of WAYLAND_SOCKET) is optional. Export DISPLAY/XMODIFIERS to the activation environment for XIM.
- P2 zwp_text_input_v3 version 2 (action, language, preedit_hint, input panel). Smithay: not provided.
- P2 zwp_input_method_v1 + zwp_input_panel_v1 (KWin/Weston/Wayfire style). Smithay: not provided (PR #1950 closed).
- P2/avoid zwp_text_input_v1 (Electron 36 and older with --enable-wayland-ime). Smithay: not provided; not in wlroots core either.
- Watch zwp_text_input_v2 (KDE/Qt5 only). Not needed with Qt6 + text-input-v3.
- Watch xx_input_method_v1(manager v2) / xx_text_input_v3 / xx_keyboard_filter_v1 (experimental, wayland-protocols 2026-09). Smithay: none; no fcitx5 support found.

## Design sketch

Crate/module layout (compositor crate; pub(crate) by default; thiserror errors):

```
ime/                      -- "Relays text between focused text-inputs and one input method per seat."
  relay.rs                -- pure state machine, no wayland types
  keys.rs                 -- KeyRouter stage + press/release ownership ledger
  placement.rs            -- pure popup placement
  ports.rs                -- traits implemented by protocol shells
protocols/ime/            -- thin shells: parse requests -> RelayEvent, execute RelayAction
  text_input_v3.rs  input_method_v2.rs  input_popup_v2.rs  virtual_keyboard_v1.rs
  (later) input_method_v1.rs text_input_v1.rs simple_im.rs
```

Core types (sketch):
```rust
pub(crate) struct TiId(u64); pub(crate) struct ImId(u64); pub(crate) struct ClientId(u64); pub(crate) struct SurfaceId(u64);

pub(crate) struct TiState { enabled: bool, surrounding: Option<Surrounding>, cause: ChangeCause,
    content: (Hint, Purpose), cursor_rect: Option<Rect<i32, Logical>> /* surface-local */ }
pub(crate) struct ImPending { commit: Option<String>, preedit: Option<Preedit>, delete: Option<(u32,u32)> }

pub(crate) enum RelayEvent {
    KeyboardFocus(Option<(ClientId, SurfaceId)>),
    TiCreated(TiId, ClientId), TiDestroyed(TiId), TiCommitted(TiId, TiState),
    ImBound(ImId), ImDestroyed(ImId),
    ImCommitted { im: ImId, serial: u32, state: ImPending },
    PopupCommitted { im: ImId, size: Size<i32, Logical> }, PopupDestroyed(ImId),
}
pub(crate) enum RelayAction {
    TiEnter(TiId, SurfaceId), TiLeave(TiId, SurfaceId),
    TiApply { ti: TiId, preedit: Option<Preedit>, commit: Option<String>, delete: Option<(u32,u32)>, done_serial: u32 },
    ImActivate(ImId), ImDeactivate(ImId), ImState(ImId, TiState), ImDone(ImId),
    ImUnavailable(ImId), PlacePopups { anchor_surface: SurfaceId, cursor_rect: Rect<i32, Logical> },
}
impl Relay { pub(crate) fn handle(&mut self, ev: RelayEvent) -> SmallVec<[RelayAction; 8]>; }
```
Invariants enforced in Relay:
- At most one ImId active per seat; a second bind gets ImUnavailable.
- At most one connection (TiId, ImId, SurfaceId); only a Ti of the focused client can enable.
- A disable from an unfocused Ti is ignored.
- ImDone is sent only when the forwarded state actually changed, which avoids commit ping-pong with fcitx5's force-update-on-done workaround.
- IM commit with serial < last_focus_done_serial is dropped.
- On disconnect: empty preedit + done to the old Ti; ImDeactivate + ImDone.
- Sizes are validated (<= 4000 bytes, UTF-8 boundaries), else protocol error.

Key routing (keys.rs):
```rust
pub(crate) enum KeySource { Physical(DeviceId), ImVirtual, OtherVirtual(DeviceId) }
pub(crate) enum KeyRoute { ConsumedByCompositor, ToInputMethod, ToClient }
pub(crate) trait ImKeySink { fn key(&mut self, time_ms: u32, key: u32, pressed: bool); fn modifiers(&mut self, m: ModsSerialized); fn keymap(&mut self, km: &KeymapFile); fn repeat_info(&mut self, rate: i32, delay: i32); }
pub(crate) struct KeyRouter { ledger: HashMap<Keycode, Owner>, last_keymap_id: Option<KeymapId> }
impl KeyRouter { pub(crate) fn route(&mut self, src: KeySource, key: Keycode, pressed: bool, im_grab_active: bool, shortcut_hit: bool) -> KeyRoute; pub(crate) fn on_grab_end(&mut self) -> Vec<SyntheticRelease>; }
```
- Pipeline in the app layer: libinput, seat xkb update, shortcut matcher (respects keyboard-shortcuts-inhibit), routing target (focus or popup grab), KeyRouter, then IM sink or Smithay KeyboardHandle delivery (filter returns Intercept when routed to the IM).
- Releases always follow their press's owner.
- ImVirtual input goes straight to client delivery with the VK keymap (Smithay's hash compare prevents resend).

Placement (placement.rs):
```rust
pub(crate) struct OutputGeom { id: OutputId, logical: Rect<i32, Logical>, usable: Rect<i32, Logical>, scale: f64 }
pub(crate) struct Placement { pos: Point<f64, Logical>, output: OutputId, scale: f64 }
pub(crate) fn place_ime_popup(cursor_global: Rect<i32, Logical>, popup: Size<i32, Logical>, outputs: &[OutputGeom]) -> Option<Placement>
```
- Choose the output containing the cursor rect center, else the nearest.
- Rules: anchor bottom-left, gravity bottom-right, flip_y, slide_x, then slide_y as a last resort.
- Snap: pos = round(pos * scale) / scale.
- The shell converts the surface-local cursor rect with the surface's global origin (not window-geometry origin, to avoid CSD margin bugs), from the layout's logical (untransformed) position.

Ports (ports.rs) keep protocol versions out of the core:
```rust
pub(crate) trait TextInputPort { fn enter(&self, s: SurfaceId); fn leave(&self, s: SurfaceId); fn apply(&self, a: &TiApply); }
pub(crate) trait InputMethodPort { fn activate(&self); fn deactivate(&self); fn state(&self, s: &TiState); fn done(&self); fn unavailable(&self); }
```
The im-v2 shell, a future im-v1 shell and a SimpleIm all implement InputMethodPort. The ti-v3 and future ti-v1 shells implement TextInputPort.

Application layer wiring:
- Decides which client may bind IM/VK (privileged spawn), the emergency bypass shortcut and popup animation policy.
- Exposes a read-only `ImeObserver` (text-input active? cursor rect) for the future plugin API. Plugins never touch IME protocol objects.

## Pitfalls

- Smithay's IM keyboard grab occupies the single KeyboardGrab slot, so xdg_popup grabs (GTK/LibreOffice menus, Telegram) break or get skipped while fcitx5 is active (niri comment, cosmic PR #2147). Never implement the IM grab as a routing grab.
- Stale IM commits after a focus switch: fcitx5 may commit for the old context after the new client enabled. Smithay forwards immediately to whatever Ti is active. Filter by the done serial (Wayfire relay L69-81).
- Second IM instance (fcitx5 --replace, ibus plus fcitx5 both running): Smithay sends `unavailable` to the old one and leaves the new one half-working. The protocol wants the new object to get unavailable.
- Stuck keys and modifiers when the grab starts or ends mid-press, when the IM crashes, or on Alt+Tab while IME is active. Keep a press-ownership ledger and synthesize releases (Wayfire im-v1 L55-104, 163-176; PR #2147). Re-send physical modifiers to the client when the grab ends (labwc).
- Key repeat: fcitx5 repeats grabbed keys itself as VK release+press pairs. The compositor must send repeat_info to the grab and re-send it when config changes (Smithay only sends it at grab start). Don't add compositor-side repeat for IM-origin VK events.
- Keymap and layout changes (multiple keyboards, layout switch): re-send keymap and modifiers to the grab when the effective keymap changes (Jay does, Smithay doesn't). fcitx5's own source notes it resets the xkb mask on deactivate, which breaks caps lock / num lock.
- IM-origin virtual keyboard events must bypass both the IM stage (loop) and shortcut evaluation (double trigger). Other virtual keyboards (wtype, remote desktop) must go through the full pipeline. Identify IM-owned VKs by client identity (Wayfire/labwc heuristic: same client as the IM).
- Resource churn and leaks: by default fcitx5 creates and destroys a zwp_virtual_keyboard_v1 (memfd keymap plus xkb compile) per activation and a popup wl_surface per show/hide. Every focus change exercises these paths, so leak-test them. Also make keymap compile cheap by caching by content hash.
- ImDone ping-pong: sending im.done on every text-input commit (Smithay behaviour) plus fcitx5's 'force preedit update on done' workaround plus Chromium committing cursor rects often can cause needless traffic or preedit flicker. Only forward changed state.
- Chromium quirks: enable can arrive before enter (crbug 368087674). Focus return between windows lost IME on sway until clients and compositors were fixed (sway#8276). Always set text-input focus on keyboard focus even before the client binds text-input (lazy binding), and resend enter when the IM (re)appears.
- Popup coordinates: cursor_rectangle is surface-local to the text-input's wl_surface, so convert via the surface origin, not window geometry (CSD shadows; labwc subtracts xdg geometry). Clamp to the output under the cursor rect, not the window's primary output (windows spanning monitors).
- Fractional scaling across monitors: the popup must learn its output's scale before its first buffer, or it renders blurry or at the wrong size. Moving across a monitor boundary changes the scale, then the size, then the placement; avoid oscillation by deciding the output from the anchor, not from the popup rect. Snap to the physical pixel grid on 1.25/1.5/1.75.
- Wobbly windows and open/close animations: the text caret moves with the deformed mesh but cursor_rectangle is logical. Anchor to the logical layout and either hide the popup during interactive move or wobble, or accept a mismatch. Never deform the IME popup.
- Surrounding text and strings over 4000 bytes: libwayland can fail to marshal oversized events and disconnect the IM. Validate on input (Jay caps at 4000; Smithay doesn't).
- Privacy: whoever binds input-method-v2 plus keyboard_grab sees keystrokes whenever a text field is focused, and a VK can inject input. Restrict both globals to the compositor-spawned IM (KWin model). Keep wlr-foreign-toplevel privileged too.
- A hung IM freezes typing everywhere while a text field is focused. Keep a pre-IM emergency binding to bypass or restart the IM. Optionally warn when keys sent to the IM get no response for N ms.
- XIM/Xwayland: fcitx5 must have DISPLAY at startup. xwayland-satellite starts lazily, which causes the reported race. Candidate windows are X11 override-redirect windows, misplaced on scaled outputs (satellite #463). Qt with QT_IM_MODULE=fcitx (D-Bus frontend) also falls back to an X11 candidate window ('Fcitx5 Input Window', niri#3917). Prefer text-input-v3 for all native toolkits.
- Old Electron (34 to 36 on the user's system) defaults to text-input-v1 when --enable-wayland-ime is given without a version. Without text-input-v1 support, those apps need --wayland-text-input-version=3 or XWayland.
- HDR/color: IME popups are ordinary sRGB SDR surfaces. Make sure the HDR compositing path handles popup layers like other SDR content (no special IME code, but include it in HDR screenshot tests).

## Test strategy

Four layers, TDD-friendly and mostly Wayland-free.

1. **Relay unit tests (ime/relay.rs).** Table-driven scenarios feed RelayEvent sequences and assert the exact RelayAction sequences (snapshot with insta). Must-have cases:
   - enable → commit → IM activate/state/done;
   - focus A→B with an in-flight IM commit (stale serial dropped);
   - IM restart (ImDestroyed → ImBound → enter re-sent and re-enable);
   - a second IM bound gets unavailable, and the first IM is unaffected;
   - Ti destroyed while active → IM deactivate;
   - two Tis in one client (only the enabled one is active);
   - disable from an unfocused client ignored;
   - enable before enter (Chromium);
   - disconnect sends empty preedit + done;
   - unchanged state produces no ImDone;
   - 4001-byte surrounding text raises a protocol error.
2. **KeyRouter unit tests.**
   - press to IM then grab end → synthetic release to the IM (and none to the client);
   - press to client then grab start → release goes to the client;
   - shortcut keys never reach the IM;
   - ImVirtual never re-enters the IM stage;
   - keymap id change re-sends keymap + modifiers to the sink;
   - repeat_info change is propagated.
3. **Placement property tests (proptest over outputs, scales in {1, 1.25, 1.5, 1.75, 2}, cursor rects, popup sizes).**
   - the popup lies inside the chosen output's usable rect whenever it fits;
   - it never overlaps the cursor rect when there is room above or below;
   - the chosen output contains or is nearest to the cursor-rect center;
   - pos * scale is an integer;
   - the result is deterministic (no oscillation when the popup size changes with scale).
   - Add hand-written cases for two monitors with different scales and the caret on the boundary.
4. **Headless integration (niri fixture pattern).** In-process kokeWM server on calloop with a TestInputBackend for key injection and no renderer. Clients use wayland-client over UnixStream pairs:
   - FakeTextInputClient: xdg_toplevel plus zwp_text_input_v3; scripts enable/commit/cursor rect; records events.
   - FakeInputMethodClient: zwp_input_method_v2 plus keyboard_grab plus popup surface plus zwp_virtual_keyboard_v1; can echo unhandled keys through the VK like fcitx5 and commit preedit/commit strings.

   End-to-end scenarios:
   - inject 'a' → IM sees the key → IM set_preedit('あ') + commit → TI receives preedit_string + done(serial);
   - IM forwards Backspace via VK → TI client wl_keyboard receives it with the seat keymap;
   - xdg_popup grab plus IM grab coexist (popup receives keys, IM still active for its text field);
   - privileged filter: an unprivileged client cannot see the zwp_input_method_manager_v2 or virtual keyboard globals.

   Leak tests: loop 10k activate/deactivate cycles with VK create/destroy and popup create/destroy. Then assert that relay maps, ledger, popup tracker and live wl_resource counts return to baseline, and that a counting #[global_allocator] shows bounded heap. Run periodically under heaptrack or valgrind in CI.
5. **Manual/real smoke (nested winit backend).**
   - Run fcitx5 -r with WAYLAND_DISPLAY set to the nested compositor. Test mozc conversion, 再変換 (surrounding text / delete_surrounding), Hankaku/Zenkaku toggle, and candidate popup position and scale on two outputs with scales 1.0 and 1.5.
   - Clients: gtk4-demo, gedit or GTK3, Firefox, chromium (native Wayland, no flags), an Electron ≥37 app, Qt6 with QT_IM_MODULES="wayland;fcitx", foot/alacritty (winit), and an X11 app via Xwayland/satellite with XIM.
   - Capture WAYLAND_DEBUG=1 on both the IM and the client for regressions.

## Open questions for user

- Is fcitx5 (+mozc) the only IM you need, or must ibus (1.5.32+) also work? This decides whether an im-v1 back-end matters at all.
- Can kokeWM own fcitx5's lifecycle (spawn it with a privileged socket, or use fcitx5-wayland-launcher)? The alternative is keeping systemd/XDG autostart and opening the input-method and virtual-keyboard globals to any unsandboxed client.
- You run Wayfire with the input-method-v1 plugin today. Have you ever used fcitx5 through im-v2 (sway/labwc/niri/Wayfire workaround flag), and did key repeat, stuck modifiers or popups misbehave? If so, should im-v1 be moved up to M1?
- Do any apps you rely on still bundle Electron 36 or older (you have electron34 to electron36 installed)? Are launch flags or XWayland acceptable for them instead of implementing text-input-v1?
- What should the candidate popup do during window move, wobble and open/close animations: hide, follow the logical position, or follow the deformed caret?
- Do you use fcitx5 per-application input state (Share Input State = No / DetectApplication)? If yes, wlr-foreign-toplevel for the IM client becomes P1.
- Should IME popups get the same blur as other surfaces via ext-background-effect (fcitx5 5.1.20+ themes support it)?
- Upstream policy: should IME fixes to Smithay (unavailable bug, keyboard.rs decoupling, PR #2147/#2159 direction) be sent upstream, or should kokeWM just carry them in the fork?
- Any touch or on-screen-keyboard use (text-input-v3 v2 show/hide_input_panel), or keyboard-only?
