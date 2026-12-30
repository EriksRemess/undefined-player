# undefined-player

A minimal video player for Linux/Wayland and macOS, with hardware decoding,
HDR, embedded and external subtitles, and keyboard controls.

## Installation

### Linux

Download the Debian package or binary tarball for your system from
[GitHub releases](https://github.com/EriksRemess/undefined-player/releases).
If the release includes `SHA256SUMS`, download it alongside the package and
run `sha256sum --check --ignore-missing SHA256SUMS` in the same directory.

On Debian or Ubuntu, install the package with its dependencies.

```sh
sudo apt install ./undefined-player_*.deb
```

For a per-user install, extract the tarball in a directory containing just
one version and run its installer.

```sh
tar -xzf undefined-player-*-linux-*.tar.gz
./undefined-player-*-linux-*/install.sh
```

The installer uses `~/.local`. The desktop launcher opens that copy directly.
To run `undefined-player` from a terminal, include `~/.local/bin` in your
`PATH`. Run the same installer with `--uninstall` to remove it.

Linux playback requires Wayland, Vulkan and PipeWire. Tarball users need
compatible FFmpeg 8+, SDL3, libplacebo, Wayland, Pango/Cairo and GIO libraries.

### macOS

[Build the app or DMG locally](DEVELOPMENT.md#macos-packaging-and-signing).
The release workflow currently publishes Linux packages only. Open the DMG
and drag **Undefined Player** to **Applications**. The app bundles FFmpeg and
its other required libraries.

Launch the app to choose a video, or use Finder’s **Open With → Undefined Player**.
**Command+O** opens another video. The app does not change your default player.

Hardware decoding supports H.264, HEVC, VP9, and AV1 where available. HDR10 and
HLG are supported; Dolby Vision dynamic metadata is not. On macOS 26+, supported
low-resolution SDR videos can use Apple ML 2× upscaling. Press **U** to compare.

## Playback

Launch Undefined Player on Linux to open a file, paste a link or drop a video
onto the window. During playback, **Ctrl+O** opens another file and **Ctrl+V**
plays a link from the clipboard. On macOS use **Command+O** and **Command+V**.
Press **Esc** to cancel a pending open.

**Space** pauses, **F** toggles fullscreen, **Left/Right** seeks, and **Q**
quits. Use **Up/Down** or scroll to adjust volume. **Shift+A** chooses audio
and **Shift+J** chooses subtitles. Drop a subtitle file onto a playing video
or use **Shift+S** to load it. **S** shows or hides subtitles.

On Linux, press **U** to try **Sharp** on soft, low-resolution video. Press it
again to compare with **Auto**. Choose **FSR 1** or **NIS** from the
[upscaler menu](USAGE.md#scaling-and-hdr) with **Shift+U**, then adjust
sharpness with **Shift+Up/Down**.

**Ctrl+Shift+P** opens the command palette. **Command+Shift+P** also works
on macOS.

The command-line player accepts a local file or HTTP(S) URL:

```sh
undefined-player ~/Videos/example.mp4
undefined-player 'https://example.com/video.m3u8'
undefined-player yt:dQw4w9WgXcQ
```

YouTube playback requires `yt-dlp` on `PATH`. There is no playlist queue.

## Documentation

- [Playback](USAGE.md) — shortcuts, streams, resume, cropping, and subtitles.
- [Configuration](CONFIGURATION.md) — rounded corners and audio language.
- [Development](DEVELOPMENT.md) — building, testing, packaging, and signing.

## License

[GNU General Public License, version 3 or later](LICENSE).
