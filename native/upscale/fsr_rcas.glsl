// Adapted from AMD FidelityFX FSR 1, FsrRcasF (MIT, see debian/copyright).
// Copyright (c) 2021 Advanced Micro Devices, Inc. All rights reserved.

vec4 rcas(ivec2 p)
{
    ivec2 last = textureSize(srcTex, 0) - 1;
    vec4 c = texelFetch(srcTex, p, 0);
    vec3 n = texelFetch(srcTex, max(p - ivec2(0, 1), ivec2(0)), 0).rgb;
    vec3 w = texelFetch(srcTex, max(p - ivec2(1, 0), ivec2(0)), 0).rgb;
    vec3 e = texelFetch(srcTex, min(p + ivec2(1, 0), last), 0).rgb;
    vec3 s = texelFetch(srcTex, min(p + ivec2(0, 1), last), 0).rgb;
    vec3 lo = min(min(n, s), min(w, e));
    vec3 hi = max(max(n, s), max(w, e));
    vec3 hitMin = min(lo, c.rgb) / max(4.0 * hi, vec3(1e-6));
    vec3 hitMax = (1.0 - max(hi, c.rgb)) / min(4.0 * lo - 4.0, vec3(-1e-6));
    vec3 limits = max(-hitMin, hitMax);
    float lobe = clamp(max(limits.r, max(limits.g, limits.b)), -0.1875, 0.0) * strength;
    return vec4((c.rgb + lobe * (n + w + e + s)) / (1.0 + 4.0 * lobe), c.a);
}
