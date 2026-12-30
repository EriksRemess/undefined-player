// Adapted from AMD FidelityFX FSR 1, FsrEasuF (MIT, see debian/copyright).
// Copyright (c) 2021 Advanced Micro Devices, Inc. All rights reserved.

void accumulateEdge(inout vec2 dir, inout float len, float weight,
                    float north, float west, float center, float east, float south)
{
    vec2 a = vec2(west, north);
    vec2 b = vec2(east, south);
    vec2 delta = b - a;
    vec2 peak = max(abs(b - center), abs(center - a));
    vec2 magnitude = min(abs(delta) / max(peak, vec2(1e-6)), vec2(1));
    dir += delta * weight;
    len += dot(magnitude, magnitude) * weight;
}

vec4 easu(vec2 pixel)
{
    vec2 pos = pixel * srcScale - 0.5;
    ivec2 base = ivec2(floor(pos));
    vec2 f = fract(pos);
    // Twelve taps around the four closest samples (5, 6, 9 and 10).
    vec4 taps[16];
    float y[16];
    ivec2 last = textureSize(srcTex, 0) - 1;
    for (int i = 0; i < 16; ++i) {
        ivec2 offset = ivec2(i % 4, i / 4) - 1;
        if ((i % 4 == 0 || i % 4 == 3) && (i < 4 || i >= 12))
            continue;
        taps[i] = texelFetch(srcTex, clamp(base + offset, ivec2(0), last), 0);
        y[i] = dot(taps[i].rgb, vec3(0.5, 1, 0.5));
    }
    vec2 dir = vec2(0);
    float len = 0.0;
    accumulateEdge(dir, len, (1.0-f.x)*(1.0-f.y), y[1], y[4], y[5], y[6], y[9]);
    accumulateEdge(dir, len, f.x*(1.0-f.y), y[2], y[5], y[6], y[7], y[10]);
    accumulateEdge(dir, len, (1.0-f.x)*f.y, y[5], y[8], y[9], y[10], y[13]);
    accumulateEdge(dir, len, f.x*f.y, y[6], y[9], y[10], y[11], y[14]);

    dir = dot(dir, dir) < 1.0/32768.0 ? vec2(1, 0) : normalize(dir);
    len = 0.25 * len * len;
    float stretch = 1.0 / max(abs(dir.x), abs(dir.y));
    vec2 scale = mix(vec2(1), vec2(stretch, 0.5), len);
    float lobe = mix(0.5, 0.21, len);
    vec4 sum = vec4(0);
    float total = 0.0;
    for (int i = 0; i < 16; ++i) {
        if ((i % 4 == 0 || i % 4 == 3) && (i < 4 || i >= 12))
            continue;
        vec2 v = vec2(i % 4, i / 4) - 1.0 - f;
        vec2 d = vec2(dot(v, dir), dot(v, vec2(-dir.y, dir.x))) * scale;
        float d2 = min(dot(d, d), 1.0 / lobe);
        float a = lobe * d2 - 1.0;
        float b = 0.4 * d2 - 1.0;
        float weight = (1.5625 * b * b - 0.5625) * a * a;
        sum += weight * taps[i];
        total += weight;
    }
    vec4 lo = min(min(taps[5], taps[6]), min(taps[9], taps[10]));
    vec4 hi = max(max(taps[5], taps[6]), max(taps[9], taps[10]));
    return clamp(sum / total, lo, hi);
}
