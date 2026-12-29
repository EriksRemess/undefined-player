#!/bin/sh
set -eu

name=$1
work=$(mktemp -d "$PWD/target/dist/check.XXXXXX")
trap 'rm -rf "$work"' EXIT HUP INT TERM
archive="target/dist/$name.tar.gz"
cp "$archive" "$work/first.tar.gz"
(umask 077 && make --no-print-directory tarball)
cmp "$work/first.tar.gz" "$archive"
tar -xzf "$archive" -C "$work"
installer=$work/$name/install.sh
stage="$work/package root"
prefix="$work/local prefix"

# Both installation paths must ship the same desktop integration files.
DESTDIR="$stage" PREFIX=/usr "$installer"
appstreamcli validate-tree --no-net "$stage"
test ! -e "$stage/usr/share/applications/mimeinfo.cache"
make --no-print-directory install DESTDIR="$work/source root" PREFIX=/usr
diff -r "$stage/usr" "$work/source root/usr"
version=$("$stage/usr/bin/undefined-player" --version)
test "$version" = "undefined-player $(awk -F'"' '/^version = / {print $2; exit}' Cargo.toml)"
make --no-print-directory uninstall DESTDIR="$work/source root" PREFIX=/usr
test -z "$(find "$work/source root" -type f -print -quit)"

# Updating or removing a user install must leave unrelated files alone.
DESTDIR='' PREFIX="$prefix" "$installer"
touch "$prefix/bin/other"
DESTDIR='' PREFIX="$prefix" "$installer"
desktop="$prefix/share/applications/undefined-player.desktop"
desktop-file-validate "$desktop"

# Exercise the desktop launch without a display or the player's bin on PATH.
cat >"$prefix/bin/undefined-player" <<'EOF'
#!/bin/sh
printf '%s\n' "$@" >"$LAUNCH_LOG"
EOF
clip="$work/example clip.mkv"
touch "$clip"
gio=$(command -v gio)
PATH="$work" LAUNCH_LOG="$work/launch" "$gio" launch "$desktop" "$clip"
for _ in $(seq 1 50); do
    test ! -s "$work/launch" || break
    sleep 0.05
done
test "$(cat "$work/launch")" = "$clip"
DESTDIR='' PREFIX="$prefix" "$installer" --uninstall
test -e "$prefix/bin/other"
test ! -e "$prefix/bin/undefined-player"
DESTDIR="$stage" PREFIX=/usr "$installer" --uninstall
test -z "$(find "$stage" -type f -print -quit)"

# Relative and empty prefixes must stay inside the staging root.
DESTDIR="$stage" PREFIX=usr "$installer"
test -x "$stage/usr/bin/undefined-player"
DESTDIR="$stage" PREFIX=usr "$installer" --uninstall
DESTDIR="$stage" PREFIX='' "$installer"
test -x "$stage/bin/undefined-player"
DESTDIR="$stage" PREFIX='' "$installer" --uninstall

# A broken update must not overwrite the previous executable.
reject_update() {
    if DESTDIR="$stage" PREFIX=/usr "$installer" 2>"$work/failed-install.log"; then
        echo 'Unexpectedly installed a broken package' >&2
        exit 1
    fi
    cmp "$work/previous" "$stage/usr/bin/undefined-player"
}

printf 'previous version' >"$work/previous"
cp "$work/previous" "$stage/usr/bin/undefined-player"
metadata=share/metainfo/lv.apps.undefined-player.metainfo.xml
mkdir "$stage/usr/$metadata"
reject_update
rmdir "$stage/usr/$metadata"
mv "$work/$name/$metadata" "$work/missing"
reject_update
