#pragma once

#include <stddef.h>
#include <stdint.h>

typedef struct UpWindow UpWindow;
typedef struct UpAudioStream UpAudioStream;

enum UpEventType {
    UP_EVENT_NONE = 0,
    UP_EVENT_QUIT,
    UP_EVENT_WINDOW_CLOSE,
    UP_EVENT_WINDOW_RESIZED,
    UP_EVENT_WINDOW_EXPOSED,
    UP_EVENT_WINDOW_FOCUS_GAINED,
    UP_EVENT_WINDOW_FOCUS_LOST,
    UP_EVENT_MOUSE_MOTION,
    UP_EVENT_MOUSE_BUTTON_DOWN,
    UP_EVENT_MOUSE_BUTTON_UP,
    UP_EVENT_KEY_DOWN,
    UP_EVENT_MOUSE_LEAVE,
    UP_EVENT_TEXT_INPUT,
    UP_EVENT_DROP_FILE,
    UP_EVENT_DROP_TEXT,
    UP_EVENT_MOUSE_WHEEL,
    UP_EVENT_DROP_BEGIN,
    UP_EVENT_DROP_COMPLETE,
};

enum UpKey {
    UP_KEY_OTHER = 0,
    UP_KEY_Q,
    UP_KEY_J,
    UP_KEY_LEFT,
    UP_KEY_RIGHT,
    UP_KEY_F,
    UP_KEY_I,
    UP_KEY_SPACE,
    UP_KEY_S,
    UP_KEY_A,
    UP_KEY_C,
    UP_KEY_D,
    UP_KEY_Z,
    UP_KEY_COMMA,
    UP_KEY_PERIOD,
    UP_KEY_M,
    UP_KEY_L,
    UP_KEY_P,
    UP_KEY_UP,
    UP_KEY_DOWN,
    UP_KEY_RETURN,
    UP_KEY_ESCAPE,
    UP_KEY_BACKSPACE,
    UP_KEY_Y,
    UP_KEY_N,
    UP_KEY_U,
    UP_KEY_O,
    UP_KEY_V,
};

typedef struct UpEvent {
    enum UpEventType type;
    enum UpKey key;
    int repeat;
    float x;
    float y;
    uint8_t button;
    uint8_t clicks;
    uint16_t modifiers;
    char text[32];
    const char *drop_data; // SDL-owned until the next event pump.
} UpEvent;

enum UpModifier {
    UP_MOD_SHIFT = 1,
    UP_MOD_CTRL = 2,
};

#define UP_MOUSE_BUTTON_LEFT 1

int up_platform_init(void);
void up_platform_quit(void);
const char *up_platform_error(void);
const char *up_platform_audio_driver(void);
void up_platform_delay(uint32_t milliseconds);
void up_platform_wait(int milliseconds);
int up_platform_stop_process_group(uint32_t leader);
char *up_clipboard_text(void);
void up_clipboard_free(char *text);
void up_window_choose_file(UpWindow *window, void (*callback)(void *, const char *const *, int), void *data, int subtitles);
void up_window_set_title(UpWindow *window, const char *title);
void up_window_set_launcher(UpWindow *window, int active);
int up_platform_poll_event(UpEvent *event);
void up_platform_capture_mouse(int captured);
int up_platform_show_cursor(int visible);
int up_window_can_hide_cursor(UpWindow *window);
void up_platform_start_text_input(UpWindow *window, int started);

UpWindow *up_window_create(const char *title, int width, int height);
void up_window_destroy(UpWindow *window);
int up_window_size(UpWindow *window, int *width, int *height);
int up_window_pixel_size(UpWindow *window, int *width, int *height);
int up_window_set_minimum_size(UpWindow *window, int width, int height);
int up_window_set_fullscreen(UpWindow *window, int fullscreen);
float up_window_corner_scale(UpWindow *window);
float up_window_corner_radius(UpWindow *window);
#ifdef __APPLE__
int up_window_set_corner_radius(UpWindow *window, float radius);
#endif

UpAudioStream *up_audio_stream_create(int rate, int channels);
void up_audio_stream_destroy(UpAudioStream *stream);
int up_audio_stream_put(UpAudioStream *stream, const void *data, int bytes);
int up_audio_stream_queued(UpAudioStream *stream);
int up_audio_stream_resume(UpAudioStream *stream);
int up_audio_stream_pause(UpAudioStream *stream);
int up_audio_stream_paused(UpAudioStream *stream);
int up_audio_stream_set_gain(UpAudioStream *stream, float gain);
int up_audio_stream_clear(UpAudioStream *stream);
