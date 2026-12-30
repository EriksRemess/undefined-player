#pragma once

#include <SDL3/SDL_mutex.h>
#include "ffmpeg_compat.h"

// Each pass returns exactly the samples used by the Rust detectors. Keep the
// eight most significant bits, including when P010 is exposed as R16_UNORM.
enum LumaPass { CROP_EDGES, CROP_GRID, FIELD_SAMPLES, LUMA_PASSES };

static const char *const luma_shaders[LUMA_PASSES] = {
    [CROP_EDGES] =
        "ivec2 p = ivec2(gl_FragCoord.xy);\n"
        "float peak = 0.0;\n"
        "if (p.x < rect[p.y]) {\n"
        "    for (int i = 0; i < 64; ++i) {\n"
        "        ivec2 xy = p.y == 0 ? ivec2(p.x, i * (rect.y-1) / 63)\n"
        "                            : ivec2(i * (rect.x-1) / 63, p.x);\n"
        "        peak = max(peak, texelFetch(luma, xy, 0).r);\n"
        "    }\n"
        "}\n"
        "color = sample8(peak);\n",
    [CROP_GRID] =
        "ivec2 xy = rect.xy + ivec2(gl_FragCoord.xy) * (rect.zw-ivec2(1)) / 15;\n"
        "color = sample8(texelFetch(luma, xy, 0).r);\n",
    [FIELD_SAMPLES] =
        "ivec2 p = ivec2(gl_FragCoord.xy);\n"
        "int pairs = (rect.y-4) / 2;\n"
        "ivec2 xy = ivec2((p.x/4) * (rect.x-1) / 127,\n"
        "                 1 + 2 * (p.y * (pairs-1) / 127) + p.x%4);\n"
        "color = sample8(texelFetch(luma, xy, 0).r);\n",
};

typedef struct UpVulkanSampler {
    pl_gpu gpu;
    pl_fmt format;
    pl_dispatch dispatch;
    pl_tex target[LUMA_PASSES];
    enum { LUMA_UNTRIED, LUMA_READY, LUMA_FAILED } state[LUMA_PASSES];
    SDL_Mutex *worker;
    SDL_Mutex *mapping;
    SDL_Condition *unmapped;
    VkImage displaying[3];
    VkImage sampling;
} UpVulkanSampler;

static void sampler_destroy(UpVulkanSampler *s)
{
    if (!s)
        return;
    for (int i = 0; i < LUMA_PASSES; ++i)
        pl_tex_destroy(s->gpu, &s->target[i]);
    pl_dispatch_destroy(&s->dispatch);
    SDL_DestroyCondition(s->unmapped);
    SDL_DestroyMutex(s->mapping);
    SDL_DestroyMutex(s->worker);
    av_free(s);
}

static UpVulkanSampler *sampler_create(pl_gpu gpu)
{
    if (!gpu->limits.thread_safe)
        return NULL;
    pl_fmt format = pl_find_fmt(gpu, PL_FMT_UNORM, 1, 8, 8,
        PL_FMT_CAP_SAMPLEABLE | PL_FMT_CAP_RENDERABLE | PL_FMT_CAP_HOST_READABLE);
    if (!format)
        return NULL;
    UpVulkanSampler *s = av_mallocz(sizeof(*s));
    if (!s)
        return NULL;
    s->gpu = gpu;
    s->format = format;
    s->worker = SDL_CreateMutex();
    s->mapping = SDL_CreateMutex();
    s->unmapped = SDL_CreateCondition();
    s->dispatch = pl_dispatch_create(gpu->log, gpu);
    if (!s->worker || !s->mapping || !s->unmapped || !s->dispatch) {
        sampler_destroy(s);
        return NULL;
    }
    return s;
}

static VkImage frame_image(const AVFrame *frame)
{
    if (!frame || frame->format != AV_PIX_FMT_VULKAN || !frame->data[0])
        return VK_NULL_HANDLE;
    return ((const AVVkFrame *) frame->data[0])->img[0];
}

// libplacebo forbids two simultaneous wrappers for one VkImage. Reserve all
// presentation references from before mapping until after the last unmap.
static void sampler_display(UpVulkanSampler *s, const AVFrame *frame,
                            const AVFrame *prev, const AVFrame *next)
{
    if (!s)
        return;
    const VkImage images[] = {frame_image(frame), frame_image(prev), frame_image(next)};
    SDL_LockMutex(s->mapping);
    while (s->sampling && (s->sampling == images[0] || s->sampling == images[1] ||
                           s->sampling == images[2]))
        SDL_WaitCondition(s->unmapped, s->mapping);
    memcpy(s->displaying, images, sizeof(images));
    if (!frame)
        SDL_BroadcastCondition(s->unmapped);
    SDL_UnlockMutex(s->mapping);
}

static bool sampler_dispatch(UpVulkanSampler *s, enum LumaPass pass,
                             pl_tex luma, const int rect[4])
{
    const int bits = luma->params.format->component_depth[0];
    const struct pl_shader_desc desc = {
        .desc = {.name = "luma", .type = PL_DESC_SAMPLED_TEX},
        .binding = {.object = luma},
    };
    const struct pl_shader_var variables[] = {
        {.var = pl_var_ivec4("rect"), .data = rect, .dynamic = true},
        {.var = pl_var_int("bits"), .data = &bits, .dynamic = true},
    };
    pl_dispatch_reset_frame(s->dispatch);
    pl_shader shader = pl_dispatch_begin(s->dispatch);
    if (!pl_shader_custom(shader, &(struct pl_custom_shader) {
            .header = "vec4 sample8(float v) {\n"
                      "    int y = int(round(v * float((1<<bits)-1))) >> (bits-8);\n"
                      "    return vec4(float(y) / 255.0);\n"
                      "}\n",
            .body = luma_shaders[pass], .description = "Luma samples",
            .input = PL_SHADER_SIG_NONE, .output = PL_SHADER_SIG_COLOR,
            .variables = variables, .num_variables = 2,
            .descriptors = &desc, .num_descriptors = 1,
        })) {
        pl_dispatch_abort(s->dispatch, &shader);
        return false;
    }
    return pl_dispatch_finish(s->dispatch, pl_dispatch_params(
        .shader = &shader, .target = s->target[pass]));
}

static bool sampler_prepare(UpVulkanSampler *s, enum LumaPass pass, int w, int h)
{
    if (s->state[pass] == LUMA_FAILED)
        return false;
    if (!pl_tex_recreate(s->gpu, &s->target[pass], pl_tex_params(
            .w = w, .h = h, .format = s->format, .renderable = true, .host_readable = true)))
        return false;
    if (s->state[pass] == LUMA_READY)
        return true;
    // Compile on the worker before taking any presentation or AVVkFrame locks.
    pl_tex dummy = pl_tex_create(s->gpu, pl_tex_params(
        .w = 128, .h = 260, .format = s->format, .sampleable = true));
    if (!dummy)
        return false;
    bool ok = sampler_dispatch(s, pass, dummy, pass == CROP_GRID
        ? (int[]){0, 0, 1, 1} : (int[]){128, 260, 0, 0});
    pl_tex_destroy(s->gpu, &dummy);
    s->state[pass] = ok ? LUMA_READY : LUMA_FAILED;
    return ok;
}

static bool sample_luma(const AVFrame *frame, enum LumaPass pass, const int rect[4],
                        int w, int h, uint8_t *output)
{
    VkImage handle = frame_image(frame);
    if (!handle || !frame->opaque || !frame->hw_frames_ctx)
        return false;
    const AVHWFramesContext *ctx = (const AVHWFramesContext *) frame->hw_frames_ctx->data;
    if (ctx->sw_format != AV_PIX_FMT_NV12 && ctx->sw_format != AV_PIX_FMT_P010 &&
        ctx->sw_format != AV_PIX_FMT_P012)
        return false;
    UpVulkanSampler *s = frame->opaque;
    struct pl_frame image = {0};
    bool ok = false;
    SDL_LockMutex(s->worker);
    if (!sampler_prepare(s, pass, w, h))
        goto done;

    SDL_LockMutex(s->mapping);
    while (handle == s->displaying[0] || handle == s->displaying[1] || handle == s->displaying[2])
        SDL_WaitCondition(s->unmapped, s->mapping);
    s->sampling = handle;
    SDL_UnlockMutex(s->mapping);

    if (pl_map_avframe_ex(s->gpu, &image, pl_avframe_params(.frame = frame))) {
        pl_tex luma = image.planes[0].texture;
        const pl_fmt format = luma ? luma->params.format : NULL;
        if (format && luma->params.sampleable && format->type == PL_FMT_UNORM &&
            format->component_depth[0] >= 8 && format->component_depth[0] <= 16 &&
            luma->params.w >= frame->width && luma->params.h >= frame->height &&
            image.acquire && image.release) {
            if (image.acquire(s->gpu, &image))
                ok = sampler_dispatch(s, pass, luma, rect);
            image.release(s->gpu, &image);
        }
        pl_unmap_avframe(s->gpu, &image);
    }
    SDL_LockMutex(s->mapping);
    s->sampling = VK_NULL_HANDLE;
    SDL_BroadcastCondition(s->unmapped);
    SDL_UnlockMutex(s->mapping);
    if (ok)
        ok = pl_tex_download(s->gpu, pl_tex_transfer_params(.tex = s->target[pass], .ptr = output));
done:
    SDL_UnlockMutex(s->worker);
    return ok;
}

int up_vulkan_crop_edges(const UpAvFrame *pointer, uint8_t *edges, size_t size, int *full_range)
{
    const AVFrame *frame = (const AVFrame *) pointer;
    const int dim = FFMAX(frame->width, frame->height);
    if (frame->width < 16 || frame->height < 16 || dim > 32768 || size < 2u * dim)
        return 0;
    *full_range = frame->color_range == AVCOL_RANGE_JPEG;
    return sample_luma(frame, CROP_EDGES, (int[]){frame->width, frame->height, 0, 0},
                       dim, 2, edges);
}

int up_vulkan_crop_grid(const UpAvFrame *pointer, int x, int y, int w, int h, uint8_t grid[256])
{
    const AVFrame *frame = (const AVFrame *) pointer;
    if (x < 0 || y < 0 || w < 1 || h < 1 || w > 32768 || h > 32768 ||
        w > frame->width || h > frame->height || x > frame->width - w || y > frame->height - h)
        return 0;
    return sample_luma(frame, CROP_GRID, (int[]){x, y, w, h}, 16, 16, grid);
}

int up_vulkan_field_samples(const UpAvFrame *pointer, uint8_t pixels[65536])
{
    const AVFrame *frame = (const AVFrame *) pointer;
    if (frame->width < 128 || frame->height < 260 || frame->width > 32768 || frame->height > 32768)
        return 0;
    return sample_luma(frame, FIELD_SAMPLES, (int[]){frame->width, frame->height, 0, 0},
                       512, 128, pixels);
}
