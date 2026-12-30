// Treat only weak luma steps on the source's 8-pixel grid. Sample both
// directions from the same unmodified frame so corners are order independent.
float luma(ivec2 p)
{
    return dot(texelFetch(srcTex, p, 0).rgb, vec3(0.2126, 0.7152, 0.0722));
}

float correction(ivec2 p, ivec2 axis, int phase)
{
    if (phase < -2 || phase > 1)
        return 0.0;
    ivec2 q = p - axis * phase;
    if (any(lessThan(q, 2 * axis)) ||
        any(greaterThanEqual(q + axis, textureSize(srcTex, 0))))
        return 0.0;

    float left = luma(q - axis);
    float right = luma(q);
    float stepSize = right - left;
    float before = left - luma(q - 2 * axis);
    float after = luma(q + axis) - right;

    // Leave smooth gradients, texture and high-contrast contours alone.
    float excess = stepSize - 0.5 * (before + after);
    float discontinuity = clamp(excess, min(stepSize, 0.0), max(stepSize, 0.0));
    float flatness = 1.0 - smoothstep(3.0, 10.0, 255.0 * max(abs(before), abs(after)));
    float weak = 1.0 - smoothstep(7.0, 13.0, 255.0 * abs(stepSize));
    const float weights[4] = float[4](0.12, 0.36, -0.36, -0.12);
    return discontinuity * flatness * weak * weights[phase + 2];
}

vec4 deblock(ivec2 p)
{
    ivec2 phase = ((p + gridOrigin + 4) & 7) - 4;
    float amount = correction(p, ivec2(1, 0), phase.x) + correction(p, ivec2(0, 1), phase.y);
    vec4 c = texelFetch(srcTex, p, 0);
    return vec4(c.rgb + clamp(amount, -5.0 / 255.0, 5.0 / 255.0), c.a);
}
