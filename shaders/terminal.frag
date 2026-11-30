#version 440

layout(location = 0) in vec2 vUv;
layout(location = 1) in vec4 vColor;
layout(location = 2) in float vKind;

layout(location = 0) out vec4 fragColor;

layout(binding = 1) uniform sampler2D atlasTex;

void main()
{
    // Output is premultiplied alpha.
    if (vKind < 0.5) {
        fragColor = vec4(vColor.rgb * vColor.a, vColor.a);
        return;
    }
    vec4 texel = texture(atlasTex, vUv);
    if (vKind < 1.5) {
        float a = texel.a * vColor.a;
        fragColor = vec4(vColor.rgb * a, a);
    } else {
        fragColor = texel; // color emoji, stored premultiplied
    }
}
