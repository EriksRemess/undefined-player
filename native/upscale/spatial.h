#pragma once

#include <libplacebo/shaders/custom.h>
#include <math.h>

#include "nis_coefficients.h"
#include "upscale_shaders.h"

struct UpSpatial {
    struct pl_hook hook;
    pl_tex scaler, usm;
    unsigned sharpness;
    enum UpUpscaler mode;
    pl_rect2df crop;
};

static void spatial_destroy(struct UpSpatial *state, pl_gpu gpu)
{
    pl_tex_destroy(gpu, &state->scaler);
    pl_tex_destroy(gpu, &state->usm);
}

static bool nis_filter_banks(struct UpSpatial *state, pl_gpu gpu)
{
    if (state->scaler && state->usm)
        return true;
    pl_fmt fmt = pl_find_named_fmt(gpu, "rgba32f");
    if (!fmt || !(fmt->caps & PL_FMT_CAP_SAMPLEABLE))
        return false;
    struct pl_tex_params params = {
        .w = 2, .h = 64, .format = fmt, .sampleable = true, .initial_data = coef_scale,
    };
    state->scaler = pl_tex_create(gpu, &params);
    params.initial_data = coef_usm;
    state->usm = pl_tex_create(gpu, &params);
    if (!state->scaler || !state->usm) {
        spatial_destroy(state, gpu);
        return false;
    }
    return true;
}

static bool spatial_dispatch(pl_dispatch dp, const struct pl_custom_shader *params,
                             int groups_x, int groups_y)
{
    pl_shader shader = pl_dispatch_begin(dp);
    if (!pl_shader_custom(shader, params)) {
        pl_dispatch_abort(dp, &shader);
        return false;
    }
    return pl_dispatch_compute(dp, pl_dispatch_compute_params(
        .shader = &shader, .dispatch_size = {groups_x, groups_y, 1}));
}

static bool spatial_scale(struct UpSpatial *state, const struct pl_hook_params *p, pl_tex dst)
{
    const int w = dst->params.w, h = dst->params.h;
    const int iw = p->tex->params.w, ih = p->tex->params.h;
    const bool nis = state->mode != UP_SCALE_FSR;
    if (!dst->params.storable || (nis && !nis_filter_banks(state, p->gpu)))
        return false;

    const float scale[] = {(float) iw / w, (float) ih / h};
    const float inv_size[] = {1.0f / iw, 1.0f / ih};
    const float strength = state->sharpness / 100.0f;
    struct pl_shader_desc desc[] = {
        {.desc = {.name = "srcTex", .type = PL_DESC_SAMPLED_TEX},
         .binding = {.object = p->tex}},
        {.desc = {.name = "outTex", .type = PL_DESC_STORAGE_IMG, .access = PL_DESC_ACCESS_WRITEONLY},
         .binding = {.object = dst}},
        {.desc = {.name = "coef_scaler", .type = PL_DESC_SAMPLED_TEX},
         .binding = {.object = state->scaler}},
        {.desc = {.name = "coef_usm", .type = PL_DESC_SAMPLED_TEX},
         .binding = {.object = state->usm}},
    };
    // SDR curve from NVIDIA Image Scaling 1.0.3 NVScalerUpdateConfig.
    const float slider = strength - 0.5f;
    const float low = slider * (slider >= 0 ? 1.25f : 1.0f);
    const float high = slider * (slider >= 0 ? 1.25f : 1.75f);
    const float min_strength = fmaxf(0, 0.4f + low * 1.2f);
    const float min_limit = fmaxf(0.1f, 0.14f + low * 0.32f);
    const float sharp[] = {min_strength, 1.6f + high * 1.8f - min_strength,
                           min_limit, 0.5f + low * 0.6f - min_limit};
    const struct pl_shader_var vars[] = {
        {.var = pl_var_vec2("srcScale"), .data = scale, .dynamic = true},
        {.var = pl_var_vec2("invSize"), .data = inv_size, .dynamic = true},
        {.var = pl_var_vec4("sharpParams"), .data = sharp, .dynamic = true},
        {.var = pl_var_float("strength"), .data = &strength, .dynamic = true},
    };
    if (nis) {
        pl_tex src = p->tex;
        if (state->mode == UP_SCALE_NIS_DEBLOCK) {
            src = p->get_tex(p->priv, iw, ih);
            if (!src || !src->params.storable)
                return false;
            // libplacebo may have removed whole pixels from the crop before
            // the RGB hook. Keep the block grid anchored to the coded frame.
            const int origin[] = {
                lroundf(state->crop.x0 - p->rect.x0),
                lroundf(state->crop.y0 - p->rect.y0),
            };
            const struct pl_shader_var grid = {
                .var = pl_var_ivec2("gridOrigin"), .data = origin, .dynamic = true,
            };
            desc[1].binding.object = src;
            if (!spatial_dispatch(p->dispatch, &(struct pl_custom_shader) {
                .description = "Deblock before NIS", .header = deblock_glsl,
                .body = "ivec2 pos = ivec2(gl_GlobalInvocationID.xy);\n"
                        "if (all(lessThan(pos, imageSize(outTex))))\n"
                        "    imageStore(outTex, pos, deblock(pos));\n",
                .descriptors = desc, .num_descriptors = 2, .variables = &grid, .num_variables = 1,
                .compute = true, .compute_group_size = {8, 8},
            }, (iw + 7) / 8, (ih + 7) / 8))
                return false;
            desc[1].binding.object = dst;
        }
        if (!(src->params.format->caps & PL_FMT_CAP_LINEAR))
            return false;
        desc[0].binding.object = src;
        desc[0].binding.sample_mode = PL_TEX_SAMPLE_LINEAR;
        // Each group produces a 16x16 tile. Shared storage comprises the 22x22
        // luma tile, two 64x6 filter banks and the 18x18 four-channel edge map.
        return spatial_dispatch(p->dispatch, &(struct pl_custom_shader) {
            .description = "NVIDIA Image Scaling", .header = nis_glsl,
            .body = "NVScaler(gl_WorkGroupID.xy, gl_LocalInvocationID.x);",
            .descriptors = desc, .num_descriptors = 4, .variables = vars, .num_variables = 3,
            .compute = true, .compute_group_size = {128, 1},
            .compute_shmem = (22*22 + 2*64*6 + 18*18*4) * sizeof(float),
        }, (w + 15) / 16, (h + 15) / 16);
    }

    pl_tex intermediate = strength > 0 ? p->get_tex(p->priv, w, h) : dst;
    if (!intermediate || !intermediate->params.storable)
        return false;
    desc[1].binding.object = intermediate;
    struct pl_custom_shader fsr = {
        .description = "FSR 1 EASU", .header = fsr_easu_glsl,
        .body = "ivec2 pos = ivec2(gl_GlobalInvocationID.xy);\n"
                "if (all(lessThan(pos, imageSize(outTex))))\n"
                "    imageStore(outTex, pos, easu(vec2(pos) + 0.5));\n",
        .descriptors = desc, .num_descriptors = 2, .variables = vars, .num_variables = 1,
        .compute = true, .compute_group_size = {8, 8},
    };
    if (!spatial_dispatch(p->dispatch, &fsr, (w + 7) / 8, (h + 7) / 8))
        return false;
    if (strength == 0)
        return true;
    desc[0].binding.object = intermediate;
    desc[1].binding.object = dst;
    fsr.description = "FSR 1 RCAS";
    fsr.header = fsr_rcas_glsl;
    fsr.body = "ivec2 pos = ivec2(gl_GlobalInvocationID.xy);\n"
               "if (all(lessThan(pos, imageSize(outTex))))\n"
               "    imageStore(outTex, pos, rcas(pos));\n";
    fsr.variables = &vars[3];
    return spatial_dispatch(p->dispatch, &fsr, (w + 7) / 8, (h + 7) / 8);
}

static struct pl_hook_res spatial_hook(void *priv, const struct pl_hook_params *p)
{
    // libplacebo gives us the destination in source orientation. Limit both
    // axes to 2x, leaving the remaining fit and rotation to the renderer.
    const int iw = p->tex->params.w, ih = p->tex->params.h;
    const float x = fabsf(pl_rect_w(p->dst_rect) / pl_rect_w(p->rect));
    const float y = fabsf(pl_rect_h(p->dst_rect) / pl_rect_h(p->rect));
    const int w = lroundf(iw * fminf(2, fmaxf(1, x)));
    const int h = lroundf(ih * fminf(2, fmaxf(1, y)));
    if (w == iw && h == ih)
        return (struct pl_hook_res){0};
    pl_tex dst = p->get_tex(p->priv, w, h);
    if (!dst || !spatial_scale(priv, p, dst))
        return (struct pl_hook_res){.failed = true};
    const float sx = (float) w / iw, sy = (float) h / ih;
    return (struct pl_hook_res) {
        .output = PL_HOOK_SIG_TEX, .tex = dst, .repr = p->repr,
        .color = p->color, .components = p->components,
        .rect = {p->rect.x0 * sx, p->rect.y0 * sy, p->rect.x1 * sx, p->rect.y1 * sy},
    };
}
