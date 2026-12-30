PREFIX ?= $(HOME)/.local
CARGO ?= cargo
CODESIGN_IDENTITY ?= -

BINARY := undefined-player
DESKTOP_FILE := data/undefined-player.desktop
METAINFO := data/lv.apps.undefined-player.metainfo.xml
SOURCE_DATE_EPOCH ?= $(shell git log -1 --format=%ct 2>/dev/null || echo 0)
VERSION := $(shell awk -F'"' '/^version = / { print $$2; exit }' Cargo.toml)
ARCH ?= $(shell uname -m)
TARBALL_NAME := $(BINARY)-$(VERSION)-linux-$(ARCH)
TARBALL_BINARY ?= target/release/$(BINARY)
DMG_NAME := $(BINARY)-$(VERSION)-macos-$(ARCH).dmg
HOST_OS := $(shell uname -s)

.PHONY: all build check check-metadata check-packaging check-native check-vulkan check-metal check-upscale app dmg deb tarball install uninstall clean

all: build

build:
	$(CARGO) build --release --locked

app: build
	python3 packaging/macos/bundle.py --identity "$(CODESIGN_IDENTITY)"

dmg: app
	@set -eu; \
	stage=$$(mktemp -d target/dist/dmg.XXXXXX); \
	trap 'rm -rf "$$stage"' EXIT HUP INT TERM; \
	mkdir "$$stage/root"; \
	ditto "target/dist/Undefined Player.app" "$$stage/root/Undefined Player.app"; \
	ln -s /Applications "$$stage/root/Applications"; \
	hdiutil create -volname "Undefined Player" -srcfolder "$$stage/root" \
		-fs HFS+ -format UDZO "$$stage/image.dmg"; \
	hdiutil verify "$$stage/image.dmg"; \
	if [ "$(CODESIGN_IDENTITY)" != "-" ]; then \
		codesign --force --sign "$(CODESIGN_IDENTITY)" --timestamp "$$stage/image.dmg"; \
		codesign --verify --strict "$$stage/image.dmg"; \
	fi; \
	mv -f "$$stage/image.dmg" "target/dist/$(DMG_NAME)"; \
	echo "Built target/dist/$(DMG_NAME)"

check: check-native
	$(CARGO) fmt --check
	$(CARGO) test
	$(CARGO) clippy --all-targets -- -D warnings

ifneq ($(HOST_OS),Darwin)
check: check-metadata

check-metadata:
	desktop-file-validate $(DESKTOP_FILE)
	appstreamcli validate --no-net $(METAINFO)
endif

ifeq ($(HOST_OS),Darwin)
target/tests/video_color_macos_shader.h: native/video_color_macos.metal
	mkdir -p target/tests
	python3 -c 'import json; print("static const char video_color_shader[] = " + json.dumps(open("native/video_color_macos.metal").read()) + ";")' > $@

target/tests/video-color.o: native/video_color_macos.m native/video_color_macos.h target/tests/video_color_macos_shader.h
	$(CC) -std=c11 -O2 -Wall -Wextra -Werror -fobjc-arc -Itarget/tests \
		$(shell pkg-config --cflags sdl3 libavutil libswscale) -c $< -o $@

target/tests/video-upscaler.o: native/video_upscaler_macos.m native/video_upscaler_macos.h
	mkdir -p target/tests
	$(CC) -std=c11 -O2 -Wall -Wextra -Werror -fobjc-arc \
		$(shell pkg-config --cflags sdl3 libavutil libswscale) -c $< -o $@

target/tests/playback-macos.o: native/playback_macos.m native/playback_macos.h
	mkdir -p target/tests
	$(CC) -std=c11 -O2 -Wall -Wextra -Werror -fobjc-arc \
		$(shell pkg-config --cflags sdl3) -c $< -o $@

target/tests/video-renderer: native/video_renderer_macos_tests.c native/video_renderer_macos.c native/video_renderer.h native/window_shape.h native/ffmpeg_luma.h native/ffmpeg_compat.h target/tests/video-color.o target/tests/video-upscaler.o target/tests/playback-macos.o
	$(CC) -std=c11 -O2 -Wall -Wextra -Werror \
		$(shell pkg-config --cflags sdl3 pangocairo libavutil libswscale) \
		native/video_renderer_macos_tests.c target/tests/video-color.o target/tests/video-upscaler.o target/tests/playback-macos.o -o $@ \
		$(shell pkg-config --libs sdl3 pangocairo libavutil libswscale) \
		-framework VideoToolbox -framework CoreVideo -framework CoreMedia -framework Metal \
		-framework QuartzCore -framework Foundation -framework AVFoundation -framework AppKit -Wl,-dead_strip

target/tests/media-controls: native/media_controls_macos_tests.m native/media_controls_macos.m native/media_controls_macos.h
	mkdir -p target/tests
	$(CC) -std=c11 -O2 -Wall -Wextra -Werror -fobjc-arc $< -o $@ \
		-framework AppKit -framework MediaPlayer -framework Foundation

target/tests/video-upscaler: native/video_upscaler_macos_tests.m native/video_upscaler_macos.m native/video_upscaler_macos.h native/macos_logging.h
	mkdir -p target/tests
	$(CC) -std=c11 -O2 -Wall -Wextra -Werror -fobjc-arc \
		$(shell pkg-config --cflags sdl3 libavutil libswscale) $< -o $@ \
		$(shell pkg-config --libs sdl3 libavutil libswscale) \
		-framework Foundation -framework VideoToolbox -framework CoreVideo -framework CoreMedia

target/tests/video-decoder: native/video_decoder_macos_tests.m native/video_decoder_macos.m native/video_decoder_macos.h
	mkdir -p target/tests
	$(CC) -std=c11 -O2 -Wall -Wextra -Werror -fobjc-arc \
		$(shell pkg-config --cflags libavformat libavcodec libavutil) $< -o $@ \
		$(shell pkg-config --libs libavformat libavcodec libavutil) \
		-framework Foundation -framework VideoToolbox -framework CoreVideo -framework CoreMedia

check-native: target/tests/video-renderer target/tests/media-controls target/tests/video-upscaler target/tests/video-decoder
	target/tests/video-renderer
	target/tests/media-controls
	target/tests/video-upscaler
	target/tests/video-decoder

# Requires a desktop/Metal GPU. Kept separate from CPU-only CI checks.
target/tests/playback-macos: native/playback_macos_tests.m native/playback_macos.m native/playback_macos.h
	mkdir -p target/tests
	$(CC) -std=c11 -O2 -Wall -Wextra -Werror -fobjc-arc \
		$(shell pkg-config --cflags sdl3) $< -o $@ \
		$(shell pkg-config --libs sdl3) \
		-framework AVFoundation -framework AppKit -framework QuartzCore -framework CoreMedia

target/tests/native-playback.mp4:
	mkdir -p target/tests
	ffmpeg -v error -f lavfi -i testsrc2=size=160x90:rate=30 -t 2 \
		-c:v libx264 -pix_fmt yuv420p -y $@

check-metal: target/tests/video-renderer target/tests/playback-macos target/tests/native-playback.mp4
	target/tests/video-renderer --metal
	target/tests/playback-macos target/tests/native-playback.mp4

check-upscale: target/tests/video-upscaler
	target/tests/video-upscaler --apple-ml
else
VULKAN_TESTS ?= h264 hevc10 vp9 av1
VULKAN_FFMPEG := libavformat libavcodec libavutil libswscale libswresample
ifdef FFMPEG_DIR
VULKAN_FLAGS = -I"$(FFMPEG_DIR)"
VULKAN_LIBS = $(foreach lib,$(VULKAN_FFMPEG),-L"$(FFMPEG_DIR)/$(lib)" \
	-Wl,-rpath,"$(FFMPEG_DIR)/$(lib)" -l$(lib:lib%=%))
else
VULKAN_FLAGS = $(shell pkg-config --cflags $(VULKAN_FFMPEG))
VULKAN_LIBS = $(shell pkg-config --libs $(VULKAN_FFMPEG))
endif

# Rebuild when switching FFMPEG_DIR or PKG_CONFIG_PATH between test runs.
.PHONY: target/tests/vulkan
target/tests/vulkan: native/vulkan_tests.c native/ffmpeg_compat.c
	mkdir -p target/tests
	$(CC) -std=c11 -O2 -Wall -Wextra -Werror -ffunction-sections -fdata-sections \
		$(VULKAN_FLAGS) $(shell pkg-config --cflags libplacebo sdl3 pangocairo glib-2.0) \
		$^ -o $@ $(VULKAN_LIBS) \
		$(shell pkg-config --libs libplacebo sdl3 pangocairo glib-2.0) -lm -Wl,--gc-sections

target/tests/h264.mkv: encoder = libx264 -preset veryfast
target/tests/hevc10.mkv: encoder = libx265 -preset ultrafast -pix_fmt yuv420p10le -x265-params pools=2:log-level=error
target/tests/vp9.mkv: encoder = libvpx-vp9 -deadline realtime -cpu-used 7
target/tests/av1.mkv: encoder = libaom-av1 -cpu-used 8
target/tests/h264.mkv target/tests/hevc10.mkv target/tests/vp9.mkv target/tests/av1.mkv: Makefile
	mkdir -p target/tests
	ffmpeg -nostdin -v error -f lavfi -i testsrc2=size=480x270:rate=24 \
		-vf pad=544:318:32:24:black -frames:v 12 -threads 2 -c:v $(encoder) -y $@

check-vulkan: target/tests/vulkan $(VULKAN_TESTS:%=target/tests/%.mkv)
	$^

check-native:
	mkdir -p target/tests
	$(CC) -std=c11 -O2 -Wall -Wextra -Werror -ffunction-sections -fdata-sections \
		$(shell pkg-config --cflags libplacebo sdl3 pangocairo) \
		$(if $(FFMPEG_DIR),-I"$(FFMPEG_DIR)",$(shell pkg-config --cflags libavcodec libavutil)) \
		native/video_renderer_tests.c -o target/tests/video-renderer \
		$(shell pkg-config --libs libplacebo sdl3 pangocairo) -lm -Wl,--gc-sections
	target/tests/video-renderer
endif

deb:
	dpkg-buildpackage --build=binary --no-sign

ifeq ($(HOST_OS),Darwin)
check-packaging: dmg
	plutil -lint "target/dist/Undefined Player.app/Contents/Info.plist"
	"target/dist/Undefined Player.app/Contents/MacOS/undefined-player" --version

install: build
	install -d "$(DESTDIR)$(PREFIX)/bin"
	install -m755 target/release/$(BINARY) "$(DESTDIR)$(PREFIX)/bin/$(BINARY)"

uninstall:
	rm -f "$(DESTDIR)$(PREFIX)/bin/$(BINARY)"
else
install uninstall: export PREFIX := $(PREFIX)
install uninstall: export DESTDIR := $(DESTDIR)

install: build
	sh packaging/tarball/install.sh --from-build target/release/$(BINARY)

uninstall:
	sh packaging/tarball/install.sh --uninstall

tarball check-packaging: export TARBALL_NAME := $(TARBALL_NAME)
tarball: export TARBALL_BINARY := $(TARBALL_BINARY)
tarball: export SOURCE_DATE_EPOCH := $(SOURCE_DATE_EPOCH)
tarball: build
	@set -eu; umask 022; \
	name="$$TARBALL_NAME"; \
	case "$$name" in *[!A-Za-z0-9._+-]*) echo "Invalid archive name" >&2; exit 1;; esac; \
	case "$$SOURCE_DATE_EPOCH" in ''|*[!0-9]*) echo "Invalid SOURCE_DATE_EPOCH" >&2; exit 1;; esac; \
	date -u -d "@$$SOURCE_DATE_EPOCH" >/dev/null; \
	mkdir -p target/dist; \
	stage=$$(mktemp -d target/dist/tarball.XXXXXX); \
	trap 'rm -rf "$$stage"' EXIT HUP INT TERM; \
	dir="$$stage/$$name"; \
	DESTDIR="$$dir" PREFIX=/ sh packaging/tarball/install.sh --from-build "$$TARBALL_BINARY"; \
	install -m644 README.md USAGE.md CONFIGURATION.md DEVELOPMENT.md LICENSE packaging/tarball/INSTALL.txt "$$dir/"; \
	install -m644 debian/copyright "$$dir/COPYRIGHT"; \
	install -m755 packaging/tarball/install.sh "$$dir/install.sh"; \
	tar --sort=name --owner=0 --group=0 --numeric-owner --mtime="@$$SOURCE_DATE_EPOCH" \
		-czf "$$stage/archive.tar.gz" -C "$$stage" "$$name"; \
	mv -fT "$$stage/archive.tar.gz" "target/dist/$$name.tar.gz"; \
	echo "Built target/dist/$$name.tar.gz"

check-packaging: check-metadata tarball
	sh packaging/tarball/check.sh "$$TARBALL_NAME"
endif

clean:
	$(CARGO) clean
