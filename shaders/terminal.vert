#version 440
// Instanced quads: one instance per background rect, glyph, decoration or cursor.

layout(location = 0) in vec2 corner;   // per-vertex: (0,0) (1,0) (0,1) (1,1)
layout(location = 1) in vec2 pos;      // per-instance, device pixels
layout(location = 2) in vec2 size;
layout(location = 3) in vec2 uvPos;    // atlas texels
layout(location = 4) in vec2 uvSize;
layout(location = 5) in vec4 color;
layout(location = 6) in float kind;    // 0 = solid rect, 1 = alpha-mask glyph, 2 = color glyph

layout(location = 0) out vec2 vUv;
layout(location = 1) out vec4 vColor;
layout(location = 2) out float vKind;

layout(std140, binding = 0) uniform Globals {
    mat4 clipCorrection;
    vec2 screen;
    vec2 atlas;
};

void main()
{
    vec2 p = pos + corner * size;
    vUv = (uvPos + corner * uvSize) / atlas;
    vColor = color;
    vKind = kind;
    gl_Position = clipCorrection * vec4(p.x / screen.x * 2.0 - 1.0, 1.0 - p.y / screen.y * 2.0, 0.0, 1.0);
}
