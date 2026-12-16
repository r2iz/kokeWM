#version 450
layout(push_constant) uniform PC { vec4 dst; vec4 uv; vec4 color; } pc;
layout(location = 0) out vec4 o;
void main() { o = pc.color; }
