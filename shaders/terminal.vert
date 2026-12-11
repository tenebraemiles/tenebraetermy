#version 440
// Instanced quads: one instance per background rect, glyph, decoration or cursor.

layout(location = 0) in vec2 corner;   // per-vertex: (0,0) (1,0) (0,1) (1,1)
layout(location = 1) in vec2 pos;      // per-instance, device pixels
layout(location = 2) in vec2 size;
layout(location = 3) in vec4 uvRect;   // atlas texels: xy = pos, zw = size
layout(location = 4) in vec4 color;    // UNormByte4
layout(location = 5) in float kind;    // UNormByte: ~0 = rect, ~0.5 = R8 mask glyph, ~1.0 = RGBA8 color glyph

layout(location = 0) out vec2 vUv;
layout(location = 1) flat out vec4 vColor;
layout(location = 2) flat out float vKind;

layout(std140, binding = 0) uniform Globals {
    mat4 clipCorrection;
    vec2 screen;
    vec2 maskAtlas;
    vec2 colorAtlas;
};

void main()
{
    vec2 p = pos + corner * size;
    vec2 atlas = kind < 0.75 ? maskAtlas : colorAtlas;
    vUv = (uvRect.xy + corner * uvRect.zw) / atlas;
    vColor = color;
    vKind = kind;
    gl_Position = clipCorrection * vec4(p.x / screen.x * 2.0 - 1.0, 1.0 - p.y / screen.y * 2.0, 0.0, 1.0);
}
