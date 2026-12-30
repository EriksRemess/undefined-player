// Headless integration test. Require Vulkan frames even during decoder drain.
#include "video_renderer.c"
#include <assert.h>

typedef struct {
    AVFormatContext *format;
    UpAvDecoder *decoder;
    AVPacket *packet;
} Reader;

static Reader open_reader(const char *file, UpVulkanDevice *device)
{
    Reader r = {.packet = av_packet_alloc()};
    assert(r.packet && avformat_open_input(&r.format, file, NULL, NULL) >= 0);
    assert(avformat_find_stream_info(r.format, NULL) >= 0);
    assert(r.format->nb_streams == 1);
    r.decoder = up_av_decoder_open((UpAvFormat *) r.format, 0, device, device != NULL);
    assert(r.decoder && !!up_av_decoder_uses_hardware(r.decoder) == !!device);
    return r;
}

static void close_reader(Reader *r)
{
    up_av_decoder_free(&r->decoder);
    av_packet_free(&r->packet);
    avformat_close_input(&r->format);
}

static UpAvFrame *next_frame(Reader *r)
{
    UpAvFrame *frame = NULL;
    for (;;) {
        int result = up_av_decoder_receive_frame(r->decoder, &frame);
        if (result == AVERROR_EOF)
            return NULL;
        if (result == 0)
            return frame;
        assert(result == AVERROR(EAGAIN));
        result = av_read_frame(r->format, r->packet);
        assert(result >= 0 || result == AVERROR_EOF);
        assert(up_av_decoder_send_packet(r->decoder,
            result < 0 ? NULL : (UpAvPacket *) r->packet) == 0);
        av_packet_unref(r->packet);
    }
}

static void compare_pixels(const AVFrame *a, const AVFrame *b)
{
    const AVPixFmtDescriptor *pa = av_pix_fmt_desc_get(a->format);
    const AVPixFmtDescriptor *pb = av_pix_fmt_desc_get(b->format);
    assert(pa && pb && pa->nb_components == 3 && pb->nb_components == 3);
    assert(pa->log2_chroma_w == 1 && pa->log2_chroma_h == 1);
    assert(pb->log2_chroma_w == 1 && pb->log2_chroma_h == 1);
    assert(a->width == b->width && a->height == b->height && a->width <= 8192);
    for (int c = 0; c < 3; ++c) {
        assert(pa->comp[c].depth == pb->comp[c].depth);
        const int w = c ? (a->width + 1) / 2 : a->width;
        const int h = c ? (a->height + 1) / 2 : a->height;
        uint16_t x[8192], y[8192];
        for (int j = 0; j < h; ++j) {
            av_read_image_line(x, (const uint8_t **) a->data, a->linesize, pa, 0, j, c, w, 0);
            av_read_image_line(y, (const uint8_t **) b->data, b->linesize, pb, 0, j, c, w, 0);
            assert(!memcmp(x, y, w * sizeof(*x)));
        }
    }
}

static uint8_t luma8(const UpLumaView *v, int x, int y)
{
    const uint8_t *p = v->data + (ptrdiff_t) y * v->stride + x * v->step;
    if (v->depth == 8)
        return *p;
    const unsigned value = v->big_endian ? p[0] * 256 + p[1] : p[1] * 256 + p[0];
    return value >> (v->shift + v->depth - 8);
}

static void compare_samples(UpAvFrame *frame, const UpLumaView *v)
{
    const int w = v->width, h = v->height, dim = FFMAX(w, h);
    assert(w >= 128 && h >= 260 && dim <= 8192);
    uint8_t edges[16384], grid[256], fields[65536];
    int full;
    assert(!up_vulkan_crop_edges(frame, edges, 2 * dim - 1, &full));
    assert(up_vulkan_crop_edges(frame, edges, sizeof(edges), &full));
    assert(full == v->full_range);
    for (int axis = 0; axis < 2; ++axis) {
        for (int x = 0; x < (axis ? h : w); ++x) {
            int peak = 0;
            for (int i = 0; i < 64; ++i) {
                int y = axis ? luma8(v, i * (w - 1) / 63, x) : luma8(v, x, i * (h - 1) / 63);
                peak = FFMAX(peak, y);
            }
            assert(peak == edges[dim * axis + x]);
        }
    }
    assert(!up_vulkan_crop_grid(frame, 1, 0, w, h, grid));
    assert(up_vulkan_crop_grid(frame, 7, 5, w - 13, h - 11, grid));
    for (int i = 0; i < 256; ++i)
        assert(grid[i] == luma8(v, 7 + (i % 16) * (w - 14) / 15, 5 + (i / 16) * (h - 12) / 15));

    assert(up_vulkan_field_samples(frame, fields));
    for (int i = 0; i < 65536; ++i) {
        int x = (i / 4 % 128) * (w - 1) / 127;
        int y = 1 + 2 * ((i / 512) * ((h - 4) / 2 - 1) / 127) + i % 4;
        assert(fields[i] == luma8(v, x, y));
    }
}

int main(int argc, char **argv)
{
    assert(argc > 1);
    UpVideoRenderer *renderer = create_vulkan_device(false);
    UpVulkanDevice *device = up_video_renderer_device(renderer);
    if (!device) {
        fprintf(stderr, "%s\n", up_video_renderer_error(renderer));
        up_video_renderer_destroy(renderer);
        return 1;
    }
    for (int i = 1; i < argc; ++i) {
        fprintf(stderr, "Testing %s\n", argv[i]);
        Reader sw = open_reader(argv[i], NULL);
        Reader hw = open_reader(argv[i], device);
        int count = 0;
        for (;;) {
            UpAvFrame *a = next_frame(&hw), *b = next_frame(&sw);
            assert(!!a == !!b);
            if (!a)
                break;
            assert(((AVFrame *) a)->format == AV_PIX_FMT_VULKAN);
            assert(!up_av_frame_is_hardware(b));
            assert(up_av_frame_timestamp(a) == up_av_frame_timestamp(b));
            UpAvFrame *copy = up_av_frame_clone(a);
            up_av_frame_free(&a);
            assert(copy);
            // Sample before downloading, so the shaders must synchronize with decode.
            UpLumaView reference, readback;
            assert(up_av_frame_luma(b, &reference));
            compare_samples(copy, &reference);
            up_av_frame_luma_free(&reference);
            assert(up_av_frame_luma(copy, &readback));
            compare_pixels((AVFrame *) readback.frame, (AVFrame *) b);
            up_av_frame_luma_free(&readback);
            up_av_frame_free(&copy);
            up_av_frame_free(&b);
            ++count;
        }
        assert(count > 0);
        fprintf(stderr, "%d matching frames, timestamps and luma samples\n", count);
        close_reader(&hw);
        close_reader(&sw);
    }
    up_video_renderer_destroy(renderer);
    return 0;
}
