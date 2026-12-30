# Development

[Installation](README.md) · [Playback](USAGE.md) · [Configuration](CONFIGURATION.md)

## Build requirements

Rust 1.100+ and Cargo are required. Native libraries are discovered through
`pkg-config`.

### macOS

Install Xcode or command-line developer tools with the macOS 26 SDK or newer:

```sh
brew install pkgconf sdl3 ffmpeg pango
cargo build --release --locked
target/release/undefined-player ~/Movies/example.mp4
```

Deployment requirements also depend on the linked libraries. Apple ML upscaling
is runtime-gated to macOS 26+ and supported hardware.

### Linux

Requires a C compiler, `ar`, `pkg-config`, `wayland-scanner`, Wayland protocols,
SDL3, libplacebo 7+, Vulkan, Pango/Cairo, GIO, and FFmpeg 8+ development libraries.

Ubuntu 26.04:

```sh
sudo apt install build-essential binutils pkg-config \
  wayland-protocols libwayland-dev libvulkan-dev libsdl3-dev libplacebo-dev \
  libpango1.0-dev libcairo2-dev libglib2.0-dev libavformat-dev \
  libavcodec-dev libswresample-dev libswscale-dev libavutil-dev \
  ffmpeg desktop-file-utils appstream fonts-dejavu-core
```

Arch Linux:

```sh
sudo pacman -S --needed base-devel rust pkgconf wayland wayland-protocols \
  vulkan-headers sdl3 libplacebo pango cairo glib2 ffmpeg \
  desktop-file-utils appstream ttf-dejavu
```

Install the Vulkan driver appropriate for the GPU, then build and run:

```sh
cargo build --release --locked
target/release/undefined-player ~/Videos/example.mp4
```

### Custom dependencies

`PKG_CONFIG_PATH` selects alternate library installations. `FFMPEG_DIR` selects
an in-place shared FFmpeg build and adds its library directories to runtime
search paths. On Linux, `WAYLAND_PROTOCOLS_DIR` overrides protocol discovery:

```sh
FFMPEG_DIR=/path/to/ffmpeg \
WAYLAND_PROTOCOLS_DIR=/path/to/wayland-protocols \
cargo build --release --locked
```

`UP_VULKAN_DEVICE` passes a device selector to FFmpeg on Linux.

## Checks and diagnostics

```sh
make check
cargo build --release --locked
git diff --check
```

`make check` runs formatting checks, native tests, Rust tests, strict Clippy
checks, and offline Linux desktop entry and AppStream validation. Playback
tests generate fixtures with `ffmpeg` (including libx264 and libvpx-vp9)
and use dummy SDL drivers. Linux text tests require DejaVu fonts. No desktop
or GPU is needed for these checks.

The ignored `external_network_media_survives_long_pause` test uses `UP_TEST_URL`
and pauses for `UP_TEST_PAUSE_SECONDS` (600 by default).
Run `cargo test rejected_hls_segments -- --ignored` to check HTTP errors at the
end of a stream. Run `cargo test stalled_open_can_be_replaced -- --ignored`
to check cancellation against an HTTP server that accepts a connection and
never sends a response. Both tests use temporary loopback ports.

On Linux, `make check-vulkan` exercises the player's FFmpeg decoder and
libplacebo shaders on a Vulkan Video GPU without a window. The fixtures need
FFmpeg with libx264, libx265, libvpx-vp9 and libaom-av1. Each selected codec
must produce Vulkan frames. The check compares visible YUV samples, timestamps,
crop and field samples with software decoding. This example selects three
codecs and the first GPU.

```sh
UP_VULKAN_DEVICE=0 make check-vulkan VULKAN_TESTS="h264 hevc10 vp9"
```

On a Mac with a desktop and supported GPU:

```sh
make check-metal
make check-upscale
```

These exercise HDR luminance/tone mapping, scaled bob filtering, and live Apple
ML processing, including the 696×480 decoder-padding regression. Also smoke-test
Finder opening, Command+O, pause, seek, fullscreen, resizing, and subtitles.

`--perf` reports shown/dropped frames, decode/display times, and audio underruns.
`--debug` enables FFmpeg and platform diagnostics. Normal macOS startup sets
`CFLOG_FORCE_DISABLE_STDERR` unless explicitly configured, suppressing repeated
Apple ML compilation messages while preserving player errors.

## macOS packaging and signing

Requires Python 3.11+ at build time; the app has no Python dependency.

```sh
make app
make dmg
make dmg CODESIGN_IDENTITY='Developer ID Application: APPS SIA (9LZX4PF57K)'
```

- App: `target/dist/Undefined Player.app`
- DMG: `target/dist/undefined-player-VERSION-macos-ARCH.dmg`
- Bundle identifier: `lv.apps.undefined-player`

`CODESIGN_IDENTITY` also applies to `make app`; its default is `-` (ad-hoc).
Developer ID builds sign libraries first, then the app with hardened runtime
and secure timestamps, then the DMG. Signatures and disk-image checksums are
verified before replacing outputs. These targets do not install or notarize.

`packaging/macos/bundle.py` copies non-system dylibs and license notices, rewrites
load paths, and creates the icon and plist. The minimum OS follows the bundled
Mach-O libraries; architecture follows the build. Fontconfig uses bundled
configuration and macOS font directories. The DMG contains an Applications
shortcut. Document declarations register an alternate viewer, not a default.

## Linux packaging

`make install` installs the binary, manual page, desktop entry, icon and
AppStream metadata under `~/.local`. Use `make uninstall` to remove them.
Set `PREFIX` for a different install location. Direct installs write the
absolute path to the executable into the desktop entry. A nonempty
`DESTDIR` keeps the entry relocatable and skips desktop database updates.
On macOS, these targets handle only the CLI binary.

Build a Debian package against distribution-provided dependencies:

```sh
sudo apt build-dep .
make deb
sudo apt install ../undefined-player_*.deb
```

CI uses Ubuntu 26.04 native libraries and Rustup's stable toolchain. With Rust
1.100+ installed through Rustup, select the same build profile:

```sh
sudo apt-get build-dep -P pkg.undefined-player.rustup .
DEB_BUILD_PROFILES=pkg.undefined-player.rustup make deb
```

This profile omits only the distribution's Cargo and rustc packages. Cargo still
enforces the minimum Rust version. Other dependencies must meet `debian/control`
requirements; use direct Cargo builds for custom source-installed native
libraries that Debian's package manager cannot resolve.

`make tarball` creates a Linux archive under `target/dist` with a per-user
installer. It requires compatible shared libraries on the destination system.
GNU tar normalizes ownership, order and timestamps. Set `SOURCE_DATE_EPOCH`
to override the last commit time. A source tree without Git history uses
the Unix epoch. Do not redistribute builds using FFmpeg’s `--enable-nonfree`
configuration.

`make check-packaging` rebuilds and compares the Linux archives, runs the
packaged binary and validates the installed AppStream data. It tests both
installers in temporary directories and uses `gio launch` with a stand-in
executable to check the desktop entry without a display. On macOS the same
target builds and verifies the app and DMG, checks the plist and runs the
bundled executable.

## Rust conventions

- Keep application policy in Rust and native adapters focused on platform/library calls.
- Make FFI wrappers safe when they can establish every precondition themselves.
  Document caller obligations with `# Safety` on unsafe APIs and explain ownership,
  lifetimes, and synchronization at raw-pointer boundaries.
- Use named fields for cross-module data whose tuple positions are ambiguous.
- Use typed errors when callers need different recovery paths (such as audio-track
  selection). Display-only failures can use the application’s string-based `Result<T>` alias.
- Prefer pattern matching for expected absence. Use `expect` with the invariant
  when a failure indicates a programming error.
- Reject poisoned state in normal operations. Cleanup may recover only when needed
  to release resources safely, with the reason documented at the recovery site.

## Architecture

| Area | Modules |
| --- | --- |
| Window, launcher and opening requests | `main.rs`, `app.rs`, `loader.rs`, `macos_app.rs`, `native/app_macos.m` |
| Playback and timing | `playback.rs`, `clock.rs`, `presentation.rs` |
| Command search and argument steps | `palette.rs` |
| Demux, decode, buffering | `media.rs`, `decoder.rs`, `worker.rs`, `read_ahead.rs` |
| Audio and subtitles | `audio.rs`, `volume.rs`, `subtitles.rs`, `external.rs` |
| Window, controls, overlays | `window.rs`, `geometry.rs`, `overlay.rs`, `pixel_font.rs` |
| Video analysis and geometry | `autocrop.rs`, `deinterlace.rs`, `luma.rs`, `zoom.rs` |
| Settings and resume | `config.rs`, `resume.rs` |
| Streams and metadata | `source.rs`, `hls.rs`, `youtube.rs`, `metadata.rs`, `chapters.rs`, `artwork.rs` |
| Desktop media controls | `mpris.rs` (Linux), `mpris_macos.rs` (macOS), shared `mpris_types.rs` |

### Rendering

Linux uses `native/video_renderer.c` with Vulkan/libplacebo. macOS uses
`native/video_renderer_macos.c` with SDL/Metal and optional VideoToolbox decoding.
Linux checks Vulkan decode queues and enabled codec extensions before opening a
decoder. For known 4:2:0 profiles it also queries format and size support. This
avoids reopening a stream when the device already rules out hardware decoding.
Incomplete metadata and inconclusive queries defer to FFmpeg. Unsupported
hardware decode falls back to software.
Local AV1 video above 4K in MP4/MOV uses AVFoundation when it has no embedded
subtitles and at most one AAC audio track. Native startup failure retains FFmpeg.
High-resolution 8-bit SDR AV1 with av1C configuration uses a bounded, four-frame
asynchronous VideoToolbox queue on the FFmpeg path.

The macOS color shader samples NV12/P010 surfaces directly, decoding PQ/HLG and
mapping BT.2020/P3 into linear BT.709. HDR reference white is 203 nits; MaxCLL
precedes mastering metadata, with a 1000-nit fallback. Metal fences retain
decoder surfaces through GPU completion. Software HDR and unusual surfaces use
P010 upload and compute conversion; software SDR uses RGBA8.

Linux deinterlacing uses YADIF with valid adjacent frames and bob otherwise.
macOS uses spatial bob. Seeks and format/timestamp discontinuities invalidate
temporal references. Progressive hardware frames bypass interlace analysis.

Apple ML sessions initialize asynchronously. Enhancement preserves source SAR,
crop, rotation, and color metadata. Incompatible decoder padding is copied into
Apple’s required pixel-buffer pool. Interlaced frames use NV12 bob before ML;
enlarged output bypasses the renderer’s bob. Paused results are cached.

Shared hit regions keep controls and resizing aligned. macOS content dragging
uses ordinary SDL events because Cocoa draggable hit regions consume clicks
and motion. Rounded masks follow size/scale changes and are disabled fullscreen.
The app keeps one window and renderer across playback sessions. A background
worker resolves links, opens FFmpeg and buffers media with audio paused.
Only one open and one pending replacement can exist at a time. A newer
request interrupts the worker and replaces any pending request. Cancelled
results are discarded, even when the worker finished just before cancellation.

The main thread switches sessions after preparation succeeds. It releases
the old decoder, audio, desktop controls and resume state before starting
the next session. AVFoundation candidates defer initial buffering until the
main thread tries native playback. The app joins the opener before releasing
the renderer’s shared hardware device and shutting down SDL.

Volume belongs to the window. The audio control applies the current gain to
each new SDL stream, including streams created during decoder fallback.
AVFoundation uses the same gain on the main thread.

External subtitle files are read in the background. FFmpeg receives a bounded
byte slice and a specific subtitle demuxer. The subtitle timeline uses time
relative to the video start, independent of the embedded packet queues.
Backward seeks use the latest cue end through each index to find overlapping
lines that are still visible.

### Buffering and synchronization

FFmpeg seeks and audio track changes run on the decode worker. The event loop
keeps one request in flight and combines further jumps and track choices into
one follow-up request. The worker publishes the result between the old and new
frames on the same channel. Playback discards earlier frames only on success.
The frame limit also applies while a request is pending, so the receiver must
read the result even when the presentation queue is full.

The event loop can pause SDL audio without waiting for the demuxer. A rejected
seek retains the previous clock, audio queue and subtitles. AVFoundation
controls stay on the main thread.

During network playback, a busy decoder stalls the wall clock only when
the current frame has expired, the video queue is empty and SDL has no audio
playing. The buffering notice waits 300 ms to avoid flashing during short
reads. A worker error keeps the window open for a user-initiated retry.
`stream.rs` retains the original link. The loader matches the selected audio
track before buffering so a reordered live playlist needs no extra seek.
A successful retry transfers external subtitles and restores matching
embedded tracks. Opening another source supersedes the retry.

The decode worker yields after an 8 ms work budget. Linux Vulkan decoding allows
24 frames across decoder and handoff queues to retain decode-ahead at 4K/8K.
Software decoding and VideoToolbox use a 256 MiB estimate, bounded to 4–24 frames.
These limits include the current and previous presentation frames; codec
reference pictures are additional. Seek completion counts both queues to avoid
deadlocking when audio starts later than video.

Demuxing targets a 250 ms audio lead. Compressed video read-ahead is bounded to
256 packets or 32 MiB, plus one packet. When video is over 250 ms late, catch-up
skips non-keyframes until a current keyframe; long GOPs can therefore freeze
the picture when decoding cannot keep pace.

Invalid video packets after playback starts flush the video decoder and skip
dependent packets until the next keyframe. Recovery must produce a valid frame
within 4096 video packets and before EOF; startup and other decoder errors remain
fatal so hardware fallback still works.

Local-file buffering retains 4 MiB behind and reads 4 MiB ahead. Seeks invalidate
in-flight reads; shutdown joins workers before freeing their state. Network
reads use timeouts and the decoder’s interrupt token. HLS segment prefetching
is bounded, with native handling for encrypted and byte-range resources.

Autocrop runs on owned frame references in a background worker. Seek/toggle
changes discard stale results. On Linux, Vulkan shaders sample the luma plane
for autocrop above 2560×1440 pixels and for interlace detection on flagged
frames of at least 1280×720 pixels. Both thresholds use total pixel count.
They return row and column maxima, a 16×16 brightness grid or groups of four
adjacent scan lines. The workers compile shaders before reserving decoder
images and release them before downloading the results. Unsupported formats
and sampling failures retain the FFmpeg readback path. VideoToolbox locks
decoder planes read-only for luma sampling.

## CI and releases

Pushes to `main` update the `tip` prerelease. A release tag must match the
Cargo version with a leading `v`. Keep the Debian changelog and AppStream
release history up to date when preparing a version. Pull requests do not
trigger the workflow.

CI checks the macOS bundle and DMG, tests Arch Linux and builds Debian
packages and tarballs on Ubuntu 26.04. It verifies the Linux packages
against `SHA256SUMS` after artifact download and publishes them with the
checksum file. The macOS artifacts stay local to the build job.
