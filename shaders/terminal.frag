#version 440

layout(location = 0) in vec2 vUv;
layout(location = 1) flat in vec4 vColor;
layout(location = 2) flat in float vKind;

layout(location = 0) out vec4 fragColor;

layout(binding = 1) uniform sampler2D maskAtlasTex;
layout(binding = 2) uniform sampler2D colorAtlasTex;

void main()
{
    // Output is premultiplied alpha.
    if (vKind < 0.25) {
        fragColor = vec4(vColor.rgb * vColor.a, vColor.a);
        return;
    }
    if (vKind < 0.75) {
        float a = texture(maskAtlasTex, vUv).r * vColor.a;
        fragColor = vec4(vColor.rgb * a, a);
    } else {
        fragColor = texture(colorAtlasTex, vUv); // color emoji, stored premultiplied
    }
}
