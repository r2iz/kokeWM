// SPDX-License-Identifier: GPL-3.0-or-later
// A window effect that paints its plane one opaque magenta, whatever the window shows (the
// end-to-end test's: its pixels tell the user shader from the built-in draw).
#version 450
layout(location = 0) in vec2 v_local;
layout(location = 0) out vec4 o;
void main() { o = vec4(1.0, 0.0, 1.0, 1.0) + vec4(v_local * 0.0, 0.0, 0.0); }
