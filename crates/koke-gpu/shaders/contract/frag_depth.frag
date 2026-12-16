// SPDX-License-Identifier: GPL-3.0-or-later
#version 450
layout(location = 0) out vec4 o;
void main() { o = vec4(1.0); gl_FragDepth = 0.5; }
