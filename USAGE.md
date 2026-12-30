# Playback

[README](README.md) · [Configuration](CONFIGURATION.md)

## Opening media

On Linux, start Undefined Player from the desktop or run `undefined-player`
without a source. Choose **Open file** or **Paste URL**, or drag a video onto
the window. **Enter** opens the file chooser. On macOS, launching the app
opens the native file chooser. Finder’s **Open With** works too.

To replace a video, drop another file or link onto the window, use the
command palette, or press **Ctrl+O** or **Ctrl+V** (**Command+O** or
**Command+V** on macOS). Paste accepts a single HTTP(S) URL or `yt:` shortcut.
The player only reads the clipboard when you request a paste.

The current video keeps playing while the next source opens. **Esc** cancels
the pending open. If opening fails, you can try another file or link without
losing your place. The latest request wins. The window, fullscreen state,
volume and mute settings carry over to the next video.

From the command line:

```sh
undefined-player ~/Videos/example.mp4
undefined-player 'https://example.com/video.mp4'
undefined-player 'https://www.youtube.com/watch?v=dQw4w9WgXcQ'
undefined-player yt:dQw4w9WgXcQ
```

The macOS app’s executable is
`/Applications/Undefined Player.app/Contents/MacOS/undefined-player`; installing
the app does not add `undefined-player` to `PATH`.

You can pause, change the volume or open another video while a seek is in
progress. Repeated jumps count from your last requested position. If you also
switch audio tracks, the player applies your latest choice at that position.

Add `--debug` for decoder/platform diagnostics or `--perf` for playback statistics.

## Streaming

YouTube requires `yt-dlp` on `PATH`. HLS playback prefers the highest available
decodable resolution, then frame rate and bitrate. Quality stays fixed during
playback. HTTP servers need byte-range support for reliable seeking. If a
source rejects a seek, the player shows **SEEK UNAVAILABLE** and keeps your place.

When the stream runs out of buffered media, the timeline waits for data.
**BUFFERING** appears for longer waits. You can still pause or open another
video. If the connection fails during playback, press **Enter** to retry
and keep the current pause state. **Space** or the desktop **Play** button
retries and resumes playback. You can pause while reconnecting or cancel
the retry with **Esc** or the desktop **Stop** button.

A retry reopens the original link and requests a fresh stream URL for YouTube.
The player keeps external subtitles and tries to restore matching tracks and
your position on seekable videos. Live streams and videos without a known
duration reopen at the position provided by the server.

## Keyboard shortcuts

| Key | Action |
| --- | --- |
| Ctrl+O | Open file |
| Ctrl+V | Play a link from the clipboard |
| Esc | Cancel a pending open, close the command palette or exit the idle launcher |
| Space | Pause/resume |
| F | Fullscreen |
| Left / Right | Seek −10 / +10 seconds |
| Up / Down or scroll | Raise or lower volume |
| , / . | Previous/next chapter |
| A | Next audio track |
| Shift+A | Choose an audio track |
| M | Mute or restore the last audible level |
| S | Show/hide subtitles |
| Shift+S | Load a subtitle file |
| J | Next subtitle track |
| Shift+J | Choose a subtitle track or turn subtitles off |
| C | Automatic crop |
| Z | Zoom to fill |
| D | Deinterlacing: Auto, On, Off |
| U | Compare Auto with the last manual upscaler on Linux, or toggle Apple ML on macOS |
| Shift+U | Choose an upscaler on Linux |
| Shift+Up / Shift+Down | Increase or decrease FSR or NIS sharpness on Linux |
| I | Media details and processing statistics |
| L | Loop |
| Q | Quit |
| Ctrl+Shift+P | Command palette |

On macOS, **Command+Shift+P** also opens the palette. Media keys work while other
apps have focus; previous/next navigate chapters or seek ten seconds when no
chapter is available. Linux desktop media controls use MPRIS. The player omits
URLs with credentials, query strings or fragments from MPRIS metadata. For
YouTube videos with a known ID, it shares the standard watch link.

## Command palette

Type to filter, use Up/Down to select, Enter to run or advance, and Escape to close.
Seek commands accept amounts or timestamps:

```text
seek forward 45
seek backward 2 minutes
jump 2:03
jump 1:02:03
```

Type `audio` or `subtitles` to see the tracks. Filter by language, name or
track number. For example, `audio commentary` finds a commentary track by
title and `subtitles 2` selects the second subtitle track. Selecting an audio
track here leaves your [saved language preference](CONFIGURATION.md) intact.

## Volume

The player starts at 100%. Up and Down adjust the volume by five percentage
points. Type `volume 37` in the palette to set an exact percentage from 0 to
100. **M** restores the last audible level even after setting volume to zero.
On Linux, desktop media controls can also read and change the player volume.

## Window and timeline

Drag the video area to move the window; drag an edge or corner to resize it.
Double-click the video area for fullscreen. Click or drag the bottom timeline
to seek. Hover a chapter marker to see its title.

Controls fade after 1.5 seconds without mouse movement or when the window loses
focus. The cursor hides after 1.5 seconds of inactivity in fullscreen.
On supported Linux desktops, right-click opens the compositor’s window menu.

## Resume

Local videos and non-live YouTube videos with a known duration remember their
position. At the resume prompt, **Y** resumes and **N** starts over. Quitting
before answering preserves the saved position; reaching the end removes it.
Changed local files do not reuse old positions. YouTube positions follow the
video ID across different link formats.

Positions are stored in `$XDG_STATE_HOME/undefined-player/resume`, falling back
to `~/.local/state/undefined-player/resume` when the variable is unset or relative.
These paths apply on both Linux and macOS. A symbolic link to an existing
resume file stays in place. The player keeps the lock file beside the target.

## Crop and zoom

**C** detects stable black borders. Dark scenes delay detection; while paused,
the current frame is scanned. Bars needed to preserve the video’s aspect ratio
can remain.

**Z** fills the window without stretching, enabling autocrop and trimming the
remaining picture. Press it again to restore the previous crop setting.
The **I** panel shows `FIT`, `FILL`, or `FILL (DETECTING)`.

## Deinterlacing

**Auto** combines picture analysis with interlacing flags. **On** assumes
top-field-first for unmarked video; **Off** disables filtering. Changes apply
while paused, and output retains the source frame rate.

Linux uses GPU YADIF when adjacent frames are available, otherwise bob filtering.
macOS uses spatial bob: GPU filtering for hardware/HDR frames and CPU filtering
for software SDR frames.

## Scaling and HDR

By default, small square-pixel videos up to 640×480 (480×640 in portrait) use
integer scaling when they fit. Zoom-to-fill bypasses this policy.

On Linux, press **U** to compare **Sharp** with **Auto**. Pause with **Space**
to compare the same frame. Use **Shift+U**, Up/Down and Enter to choose another
filter, or type a command such as `upscale spline36` in the palette. **U** then
switches between that choice and **Auto**, even after opening another video.
The player starts in **Auto** each time you launch it.

| Linux upscaler | When to use it |
| --- | --- |
| Auto | Integer scaling for small videos as above, Lanczos Sharp for other sources through 1080p, and libplacebo defaults above that |
| Sharp | Soft animation or line art. Boosts local edge contrast before Lanczos Sharp scaling |
| FSR 1 | AMD FidelityFX Super Resolution. Try this for gentle sharpening along edges |
| NIS | NVIDIA Image Scaling. Try this for stronger outlines on soft video |
| NIS + Deblock | Blocky MPEG‑2 or DVD footage. Softens faint 8×8 block boundaries before NIS sharpens the picture |
| Lanczos | Crisp detail in live action |
| Spline36 | A smoother alternative for detailed footage |
| Bilinear | Low GPU cost and a softer picture |
| Nearest | Hard pixel edges for pixel art |

For **FSR 1** and **NIS**, press **Shift+Up/Down** to change sharpness in
five-point steps, even while paused. FSR and NIS start at 50% and remember
separate settings until you quit. **NIS + Deblock** shares the NIS setting,
so you can compare them at the same strength. Choose it with **Shift+U** or
type `upscale deblock` in the palette. Try lowering sharpness if you still
see halos. Deblocking can soften faint details that align with the block grid.

Both run in the player's Vulkan renderer on compatible GPUs from any vendor.
They enlarge SDR video up to 2× per axis. Lanczos Sharp handles any remaining
enlargement, HDR video and fallback if the selected shader is unavailable.

Manual filters use the available space while preserving aspect ratio. They only
apply when enlarging the picture. **I** shows the active filter or why it is
inactive. Linux HDR output requires an HDR-enabled compositor.

On macOS, HDR10 and HLG use the display’s available HDR brightness, with tone
mapping for SDR displays.

On macOS 26+, Apple ML can enlarge supported 8-bit SDR video by 2×
while preserving its display aspect ratio. **U** toggles it; **I** shows its status.
Interlaced video is deinterlaced before enhancement according to the **D** setting.
Initialization runs in the background. HDR or unsupported formats,
sources above 1920×1080, integer-scaled video, and shrinking windows bypass it.
Some dimensions within that limit are also unsupported by Apple’s runtime.

## Subtitles

For a local video such as `movie.mkv`, the player looks beside it for
`movie.srt`, `movie.vtt`, `movie.ass` and `movie.ssa`. These files and embedded
tracks start hidden. **S** shows the selected track. **J** cycles through tracks.

Use **Shift+S** or drop a local subtitle file onto the video to show it
immediately. This also works with streamed videos. You can drop a video and
its subtitles together. Open the same subtitle file again to reload edits.
Each video supports up to 16 external files of up to 8 MiB each.

DVD/PGS bitmap subtitles retain their placement. Text and ASS dialogue
use a bold monospace font with Unicode support. Overlapping lines appear
together until each expires. The player ignores advanced ASS styling and skips
individual cues that the subtitle decoder reports as invalid.
