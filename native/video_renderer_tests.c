// Native library integration checks. Use --upscale for offscreen Vulkan rendering.
#include <pango/pangocairo.h>

static int fail_drawing;

static void draw_layout(cairo_t *context, PangoLayout *layout)
{
    if (fail_drawing)
        cairo_restore(context); // Unmatched restore puts Cairo in an error state.
    else
        pango_cairo_show_layout(context, layout);
}

#define pango_cairo_show_layout draw_layout
#include "video_renderer.c"
#undef pango_cairo_show_layout
#include <assert.h>

static void invisible_subtitles(void)
{
    UpVideoRenderer renderer = {.text_subtitle_visible = true};
    // No GPU is present: invisible cues must clear visibility without uploads.
    assert(update_text_subtitle_texture(&renderer, "\342\200\213", 640, 1));
    assert(!renderer.text_subtitle_visible);
    assert(renderer.text_subtitle_serial == 1);
    assert(update_text_subtitle_texture(&renderer, "\342\200\213", 640, 1));
    assert(!renderer.text_subtitle_visible);
    renderer.text_subtitle_visible = true;
    assert(update_text_subtitle_texture(&renderer, "\302\255", 320, 2));
    assert(!renderer.text_subtitle_visible);
    fail_drawing = 1;
    assert(!update_text_subtitle_texture(&renderer, "Caption", 320, 3));
    assert(renderer.text_subtitle_serial == 2);
    fail_drawing = 0;
}

static void rotated_video(void)
{
    for (int rotation = 0; rotation < 4; rotation++) {
        struct pl_frame image = {
            .crop = {.x1 = 320, .y1 = 180}, .rotation = rotation,
        };
        for (int sar = 1; sar <= 2; sar++) {
            pl_rect2df rect = fitted_video_rect(&image, (AVRational){sar, 1}, 1920, 1080, 0);
            double expected = rotation % 2 ? 180.0 / (320 * sar) : 320.0 * sar / 180;
            assert(fabs(pl_rect2df_aspect(&rect) - expected) < 0.00001);
            assert(fabs(rect.x0 + rect.x1 - 1920) < 0.001);
            assert(fabs(rect.y0 + rect.y1 - 1080) < 0.001);
            assert(rect.x0 >= 0 && rect.y0 >= 0 && rect.x1 <= 1920 && rect.y1 <= 1080);
        }
    }
}

static void integer_scaled_video(void)
{
    struct pl_frame image = {.crop = {.x1 = 248, .y1 = 248}};
    pl_rect2df rect = fitted_video_rect(&image, (AVRational){1, 1}, 1280, 720, 2);
    assert(rect.x0 == 392 && rect.y0 == 112 && rect.x1 == 888 && rect.y1 == 608);
    rect = fitted_video_rect(&image, (AVRational){1, 1}, 497, 497, 2);
    assert(rect.x0 == 0 && rect.y0 == 0 && rect.x1 == 496 && rect.y1 == 496);
    image.crop = (pl_rect2df) {.x1 = 320, .y1 = 180};
    for (int rotation = 0; rotation < 4; rotation++) {
        image.rotation = rotation;
        rect = fitted_video_rect(&image, (AVRational){1, 1}, 1281, 721, 2);
        assert(rect.x1 - rect.x0 == (rotation % 2 ? 360 : 640));
        assert(rect.y1 - rect.y0 == (rotation % 2 ? 640 : 360));
        assert(rect.x0 == floor(rect.x0) && rect.y0 == floor(rect.y0));
        assert(fabs(rect.x0 + rect.x1 - 1281) <= 1);
        assert(fabs(rect.y0 + rect.y1 - 721) <= 1);
    }
}

static void deinterlacing(void)
{
    const struct pl_fmt_t format = {.num_components = 1};
    struct pl_tex_t texture = {.params = {.w = 720, .h = 480, .format = &format}};
    struct pl_frame image = {
        .num_planes = 1,
        .planes = {{.texture = &texture, .components = 1}},
    };
    struct pl_frame prev = image, next = image;
    struct pl_render_params params = pl_render_default_params;
    for (int field = 1; field <= 2; field++) {
        configure_deinterlace(&image, &params, field);
        assert(image.field == (field == 1 ? PL_FIELD_TOP : PL_FIELD_BOTTOM));
        assert(image.first_field == image.field);
        assert(params.deinterlace_params->algo == PL_DEINTERLACE_BOB);
    }
    image.prev = &prev;
    image.next = &next;
    configure_deinterlace(&image, &params, 1);
    assert(params.deinterlace_params->algo == PL_DEINTERLACE_YADIF);
    configure_deinterlace(&image, &params, 0);
    assert(image.field == PL_FIELD_NONE && !params.deinterlace_params);
    AVFrame frame = {.width = 720, .height = 480, .format = AV_PIX_FMT_YUV420P};
    AVFrame reference = frame;
    assert(compatible_reference(&frame, &reference));
    reference.width = 640;
    assert(!compatible_reference(&frame, &reference));
    reference = frame;
    reference.format = AV_PIX_FMT_YUV420P10LE;
    assert(!compatible_reference(&frame, &reference));
    assert(!compatible_reference(&frame, NULL));
}

static void deinterlacing_reference_layout_changes(void)
{
    const struct pl_fmt_t format = {.num_components = 1};
    const struct pl_fmt_t other_format = {.num_components = 2};
    struct pl_tex_t luma = {.params = {.w = 720, .h = 480, .format = &format}};
    struct pl_tex_t chroma = {.params = {.w = 360, .h = 240, .format = &format}};
    const struct pl_frame source = {
        .num_planes = 3,
        .planes = {
            {.texture = &luma, .components = 1, .component_mapping = {0}},
            {.texture = &chroma, .components = 1, .component_mapping = {1}},
            {.texture = &chroma, .components = 1, .component_mapping = {2}},
        },
    };
    // Exercise either neighbor. Matching visible dimensions are insufficient
    // when a hardware decoder changes allocation size or plane layout.
    for (int side = 0; side < 2; side++) {
        for (int change = 0; change < 9; change++) {
            struct pl_frame bad = source, image = source;
            struct pl_tex_t changed = chroma;
            bad.planes[1].texture = &changed;
            switch (change) {
            case 0: changed.params.w += 16; break;
            case 1: changed.params.h += 16; break;
            case 2: changed.params.format = &other_format; break;
            case 3: bad.num_planes = 2; break;
            case 4: bad.planes[1].component_mapping[0] = 2; break;
            case 5: bad.repr.bits.bit_shift = 6; break;
            case 6: bad.planes[1].flipped = true; break;
            case 7: bad.planes[1].shift_x = 0.5f; break;
            case 8: bad.planes[1].texture = NULL; break;
            }
            image.prev = side == 0 ? &bad : &source;
            image.next = side == 1 ? &bad : &source;
            struct pl_render_params params = pl_render_default_params;
            configure_deinterlace(&image, &params, 1);
            assert(params.deinterlace_params->algo == PL_DEINTERLACE_BOB);
            assert(side == 0 ? !image.prev && image.next == &source :
                              !image.next && image.prev == &source);
            // A subsequent compatible pair must restore temporal filtering.
            image.prev = image.next = &source;
            configure_deinterlace(&image, &params, 1);
            assert(params.deinterlace_params->algo == PL_DEINTERLACE_YADIF);
        }
    }
}

static void bitmap_subtitles_survive_crop_and_fill(void)
{
    // Captions can occupy any part of the original canvas, including bars.
    const pl_rect2df crops[] = {
        {0, 0, 720, 480},       // original picture
        {0, 108, 720, 376},     // C: remove encoded letterboxing
        {92, 108, 628, 376},    // C + Z: trim the remaining picture horizontally
        {0, 60, 720, 420},      // Z: trim a 4:3 picture vertically
        {180, 0, 540, 480},     // pillarboxed picture
    };
    for (size_t c = 0; c < sizeof(crops) / sizeof(crops[0]); c++) {
        for (int rotation = 0; rotation < 4; rotation++) {
            const struct pl_frame image = {.crop = crops[c], .rotation = rotation};
            const pl_rect2df rect = bitmap_subtitle_rect(&image, 720, 480);
            assert(rect.x0 >= image.crop.x0 && rect.y0 >= image.crop.y0);
            assert(rect.x1 <= image.crop.x1 && rect.y1 <= image.crop.y1);
            assert(fabs(pl_rect2df_aspect(&rect) - 1.5) < 0.00001);
            assert(fabs(rect.x0 + rect.x1 - image.crop.x0 - image.crop.x1) < 0.001);
            assert(fabs(rect.y0 + rect.y1 - image.crop.y0 - image.crop.y1) < 0.001);
            if (c == 0)
                assert(rect.x0 == 0 && rect.y0 == 0 && rect.x1 == 720 && rect.y1 == 480);
        }
    }
}

static void upscaling(void)
{
    struct pl_frame image = {.crop = {0, 0, 720, 576}};
    struct pl_frame target = {
        .crop = fitted_video_rect(&image, (AVRational){16, 15}, 1920, 1080, 0),
    };
    assert(enlarging_video(&image, &target));
    target.crop = (pl_rect2df){0, 0, 768, 576};
    assert(enlarging_video(&image, &target));
    image.rotation = 1;
    target.crop = (pl_rect2df){32, 0, 608, 720};
    assert(!enlarging_video(&image, &target));
    target.crop = (pl_rect2df){0, 0, 300, 400};
    assert(!enlarging_video(&image, &target));
    image.crop = (pl_rect2df){180, 160, 540, 416};
    assert(enlarging_video(&image, &target));

    UpVideoRenderer renderer = {.hook_failed = {[UP_SCALE_SHARP] = true}};
    const struct pl_filter_config *filters[] = {
        [UP_SCALE_AUTO] = &pl_filter_ewa_lanczossharp,
        [UP_SCALE_SHARP] = &pl_filter_ewa_lanczossharp, // shader unavailable
        [UP_SCALE_FSR] = &pl_filter_ewa_lanczossharp,
        [UP_SCALE_NIS] = &pl_filter_ewa_lanczossharp,
        [UP_SCALE_NIS_DEBLOCK] = &pl_filter_ewa_lanczossharp,
        [UP_SCALE_LANCZOS] = &pl_filter_lanczos,
        [UP_SCALE_SPLINE36] = &pl_filter_spline36,
        [UP_SCALE_BILINEAR] = &pl_filter_bilinear,
        [UP_SCALE_NEAREST] = &pl_filter_nearest,
    };
    for (unsigned mode = 0; mode <= UP_SCALE_NEAREST; mode++) {
        up_video_renderer_set_upscaler(&renderer, mode, 50);
        struct pl_render_params params = pl_render_default_params;
        configure_upscaling(&renderer, &params, 720, 576, 0, true, &image);
        assert(params.upscaler == filters[mode]);
        const bool spatial = mode == UP_SCALE_FSR || mode == UP_SCALE_NIS ||
                             mode == UP_SCALE_NIS_DEBLOCK;
        assert(params.num_hooks == spatial);
        assert(params.downscaler == pl_render_default_params.downscaler);
        params = pl_render_default_params;
        configure_upscaling(&renderer, &params, 720, 576, 0, false, &image);
        assert(params.upscaler == filters[UP_SCALE_AUTO] && !params.num_hooks);
        assert(params.downscaler == pl_render_default_params.downscaler);
        if (spatial) {
            params = pl_render_default_params;
            const struct pl_frame hdr = {.color.transfer = PL_COLOR_TRC_PQ};
            configure_upscaling(&renderer, &params, 720, 576, 0, true, &hdr);
            assert(params.upscaler == filters[UP_SCALE_AUTO] && !params.num_hooks);
            renderer.hook_failed[mode] = true;
            configure_upscaling(&renderer, &params, 720, 576, 0, true, &image);
            assert(params.upscaler == filters[UP_SCALE_AUTO] && !params.num_hooks);
        }
    }
    up_video_renderer_set_upscaler(&renderer, UP_SCALE_AUTO, 50);
    struct pl_render_params params = pl_render_default_params;
    configure_upscaling(&renderer, &params, 320, 240, 2, true, &image);
    assert(params.upscaler == &pl_filter_nearest);
}

static struct pl_frame rgb_frame(pl_gpu gpu, int w, int h, const void *data)
{
    pl_tex texture = pl_tex_create(gpu, pl_tex_params(
        .w = w, .h = h, .format = pl_find_named_fmt(gpu, "rgba8"),
        .sampleable = data != NULL, .renderable = !data, .blit_dst = !data, .host_readable = !data,
        .initial_data = data));
    assert(texture);
    return (struct pl_frame) {
        .num_planes = 1,
        .planes = {{.texture = texture, .components = 4, .component_mapping = {0, 1, 2, 3}}},
        .repr = pl_color_repr_rgb, .color = pl_color_space_srgb, .crop = {0, 0, w, h},
    };
}

static void deblock_before_nis(UpVideoRenderer *renderer)
{
    // Two faint seams on the 8-pixel grid, a strong edge on it, and an
    // equally faint edge away from it. Crop by an odd number of pixels.
    uint8_t input[32][40][4];
    for (int y = 0; y < 32; y++) {
        for (int x = 0; x < 40; x++) {
            int gray = 64 + 6 * (x >= 8) + 100 * (x >= 16) + 6 * (x >= 27) + 6 * (y >= 8);
            memset(input[y][x], gray, 3);
            input[y][x][3] = 255;
        }
    }
    pl_gpu gpu = renderer->vulkan->gpu;
    struct pl_frame image = rgb_frame(gpu, 40, 32, input);
    image.crop = (pl_rect2df){3, 3, 38, 30};
    struct pl_frame target = rgb_frame(gpu, 70, 54, NULL);
    uint8_t out[3][54][70][4];
    const enum UpUpscaler modes[] = {UP_SCALE_NIS, UP_SCALE_NIS_DEBLOCK, UP_SCALE_NIS};
    for (int i = 0; i < 3; i++) {
        up_video_renderer_set_upscaler(renderer, modes[i], 100);
        struct pl_render_params params = pl_render_default_params;
        configure_upscaling(renderer, &params, 40, 32, 0, true, &image);
        assert(pl_render_image(renderer->renderer, &image, &target, &params));
        assert(!pl_renderer_get_errors(renderer->renderer).errors);
        assert(pl_tex_download(gpu, pl_tex_transfer_params(
            .tex = target.planes[0].texture, .ptr = out[i])));
    }
    int vertical = out[0][34][10][0] - out[0][34][9][0];
    int horizontal = out[0][10][18][0] - out[0][9][18][0];
    assert(vertical >= 5 && horizontal >= 5);
    assert(abs(out[1][34][10][0] - out[1][34][9][0]) <= vertical / 2);
    assert(abs(out[1][10][18][0] - out[1][9][18][0]) <= horizontal / 2);
    for (int x = 0; x < 70; x++) {
        assert(abs(out[2][34][x][0] - out[0][34][x][0]) <= 2);
        if (x >= 20)
            assert(abs(out[1][34][x][0] - out[0][34][x][0]) <= 2);
    }
    pl_tex_destroy(gpu, &image.planes[0].texture);
    pl_tex_destroy(gpu, &target.planes[0].texture);
}

static void sharpen_soft_edge(void)
{
    pl_log log = pl_log_create(PL_API_VER, pl_log_params(
        .log_cb = pl_log_simple, .log_priv = stderr, .log_level = PL_LOG_WARN));
    pl_vulkan vk = pl_vulkan_create(log, pl_vulkan_params(.allow_software = true));
    assert(vk);
    UpVideoRenderer renderer = {.vulkan = vk, .renderer = pl_renderer_create(log, vk->gpu)};
    assert(renderer.renderer);
    deblock_before_nis(&renderer);
    uint8_t input[16][32][4], output[64][128][4];
    for (int y = 0; y < 16; y++) {
        for (int x = 0; x < 32; x++) {
            int gray = x < 15 ? 40 : x == 15 ? 89 : x == 16 ? 166 : 215;
            memset(input[y][x], gray, 3);
            input[y][x][3] = 255;
        }
    }
    struct pl_frame image = rgb_frame(vk->gpu, 32, 16, input);
    struct pl_frame target = rgb_frame(vk->gpu, 128, 64, NULL);
    const enum UpUpscaler modes[] = {
        UP_SCALE_AUTO, UP_SCALE_SHARP, UP_SCALE_FSR, UP_SCALE_FSR,
        UP_SCALE_NIS, UP_SCALE_NIS, UP_SCALE_AUTO,
    };
    const size_t count = sizeof(modes) / sizeof(*modes);
    int contrast[sizeof(modes) / sizeof(*modes)];
    for (size_t i = 0; i < count; i++) {
        up_video_renderer_set_upscaler(&renderer, modes[i], i % 2 ? 100 : 0);
        struct pl_render_params params = pl_render_default_params;
        configure_upscaling(&renderer, &params, 32, 16, 0, true, &image);
        assert(pl_render_image(renderer.renderer, &image, &target, &params));
        assert(!pl_renderer_get_errors(renderer.renderer).errors);
        assert(pl_tex_download(vk->gpu, pl_tex_transfer_params(
            .tex = target.planes[0].texture, .ptr = output)));
        contrast[i] = output[32][65][0] - output[32][62][0];
        assert(abs(output[32][16][0] - 40) <= 2 && abs(output[32][112][0] - 215) <= 2);
    }
    assert(contrast[1] > contrast[0] + 10);
    assert(contrast[3] > contrast[2] + 8);
    assert(contrast[5] > contrast[4] + 8);
    assert(abs(contrast[6] - contrast[0]) <= 2);
    pl_tex_destroy(vk->gpu, &image.planes[0].texture);
    pl_tex_destroy(vk->gpu, &target.planes[0].texture);

    // Cover a cropped, rotated picture with partial workgroups on both axes.
    image = rgb_frame(vk->gpu, 32, 16, input);
    image.rotation = PL_ROTATION_90;
    image.crop = (pl_rect2df){4, 0, 28, 16};
    target = rgb_frame(vk->gpu, 25, 41, NULL);
    for (unsigned mode = UP_SCALE_FSR; mode <= UP_SCALE_NIS_DEBLOCK; mode++) {
        up_video_renderer_set_upscaler(&renderer, mode, 50);
        struct pl_render_params params = pl_render_default_params;
        configure_upscaling(&renderer, &params, 32, 16, 0, true, &image);
        assert(pl_render_image(renderer.renderer, &image, &target, &params));
        assert(!pl_renderer_get_errors(renderer.renderer).errors);
        uint8_t rotated[41][25][4];
        assert(pl_tex_download(vk->gpu, pl_tex_transfer_params(
            .tex = target.planes[0].texture, .ptr = rotated)));
        for (int x = 0; x < 25; x++) {
            assert(abs(rotated[0][x][0] - 40) <= 3);
            assert(abs(rotated[40][x][0] - 215) <= 3);
            assert(rotated[19][x][0] < 115 && rotated[21][x][0] > 140);
        }
    }
    pl_tex_destroy(vk->gpu, &image.planes[0].texture);
    pl_tex_destroy(vk->gpu, &target.planes[0].texture);
    pl_renderer_destroy(&renderer.renderer);
    pl_mpv_user_shader_destroy(&renderer.sharpen);
    spatial_destroy(&renderer.spatial, vk->gpu);
    pl_vulkan_destroy(&vk);
    pl_log_destroy(&log);
}

int main(int argc, char **argv)
{
    if (argc == 2 && !strcmp(argv[1], "--upscale")) {
        sharpen_soft_edge();
        puts("Native renderer: Sharp, FSR 1, NIS, deblocking, rotation and switching back to Auto passed");
        return 0;
    }
    struct pl_frame cropped = {.crop = {.x1 = 720, .y1 = 480}};
    const UpVideoCrop crop = {720,480,0,112,720,372};
    apply_video_crop(&cropped,720,480,&crop);
    assert(cropped.crop.y0 == 112 && cropped.crop.y1 == 372);
    pl_rect2df rect = fitted_video_rect(&cropped,(AVRational){8,9},1920,1080,0);
    assert(fabs(pl_rect2df_aspect(&rect) - 640.0 / 260) < 0.00001);
    cropped.rotation = 1;
    rect = fitted_video_rect(&cropped,(AVRational){8,9},1920,1080,0);
    assert(fabs(pl_rect2df_aspect(&rect) - 260.0 / 640) < 0.00001);
    cropped.crop = (pl_rect2df) {.x1 = 1920,.y1 = 1080};
    apply_video_crop(&cropped,1920,1080,&crop);
    assert(cropped.crop.y0 == 0 && cropped.crop.y1 == 1080);
    deinterlacing();
    deinterlacing_reference_layout_changes();
    invisible_subtitles();
    bitmap_subtitles_survive_crop_and_fill();
    rotated_video();
    integer_scaled_video();
    upscaling();
    puts("Native renderer: subtitles, crop/fill, rotation, scaling, and deinterlacing passed");
    return 0;
}
