#!/bin/sh
set -eu

if [ -n "${DESTDIR:-}" ]; then
    prefix=${PREFIX-"$HOME/.local"}
    case "/$prefix/" in
        */../*) echo "PREFIX must stay inside DESTDIR" >&2; exit 2 ;;
    esac
    root=${DESTDIR%/}/${prefix#/}
else
    root=${PREFIX:-"$HOME/.local"}
fi
program=bin/undefined-player
manual=share/man/man1/undefined-player.1
desktop=share/applications/undefined-player.desktop
icon=share/icons/hicolor/scalable/apps/undefined-player.svg
metadata=share/metainfo/lv.apps.undefined-player.metainfo.xml

case "$#:${1:-}" in
    0:)
        here=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
        binary="$here/$program"
        page="$here/$manual"
        entry="$here/$desktop"
        image="$here/$icon"
        metainfo="$here/$metadata"
        ;;
    2:--from-build)
        binary=$2
        page=data/undefined-player.1
        entry=data/undefined-player.desktop
        image=data/undefined-player.svg
        metainfo=data/lv.apps.undefined-player.metainfo.xml
        ;;
    1:--uninstall) ;;
    *)
        echo "Usage: $0 [--uninstall]" >&2
        exit 2
        ;;
esac

for path in "$program" "$manual" "$desktop" "$icon" "$metadata"; do
    if [ -d "$root/$path" ]; then
        echo "Expected a file at $root/$path, found a directory" >&2
        exit 1
    fi
done

if [ "${1:-}" = --uninstall ]; then
    rm -f -- "$root/$program" "$root/$manual" "$root/$desktop" "$root/$icon" "$root/$metadata"
else
    for source in "$binary" "$page" "$entry" "$image" "$metainfo"; do
        if [ ! -f "$source" ] || [ ! -r "$source" ]; then
            echo "Missing or unreadable package file: $source" >&2
            exit 1
        fi
    done
    if [ -z "${DESTDIR:-}" ]; then
        bindir=$(realpath -m -- "$root/bin")
        # Desktop entries unescape strings before applying Exec quoting.
        quoted=$(printf '%s' "$bindir" | sed 's/[\\"$`]/\\&/g; s/\\/\\\\/g; s/%/%%/g')
        plain=$(printf '%s' "$bindir" | sed 's/\\/\\\\/g')
        case "$bindir" in
            *[[:cntrl:]]*) echo "Invalid control character in install path" >&2; exit 2 ;;
            # GLib checks the command before expanding %% to a literal percent.
            *%*) launch="/usr/bin/env -C \"$quoted\" ./undefined-player" ;;
            *) launch="\"$quoted/undefined-player\"" ;;
        esac
        launcher=$(mktemp)
        trap 'rm -f -- "$launcher"' EXIT HUP INT TERM
        while IFS= read -r line; do
            case "$line" in
                Exec=*) printf 'Exec=%s %%f\n' "$launch" ;;
                TryExec=*) printf 'TryExec=%s/undefined-player\n' "$plain" ;;
                *) printf '%s\n' "$line" ;;
            esac
        done <"$entry" >"$launcher"
        entry=$launcher
    fi
    install -DTm644 -- "$page" "$root/$manual"
    install -DTm644 -- "$entry" "$root/$desktop"
    install -DTm644 -- "$image" "$root/$icon"
    install -DTm644 -- "$metainfo" "$root/$metadata"
    install -DTm755 -- "$binary" "$root/$program"
    if [ -z "${DESTDIR:-}" ]; then
        printf 'Installed undefined-player under %s\n' "$root"
    fi
fi

if [ -z "${DESTDIR:-}" ] && [ -d "$root/share/applications" ] &&
    command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$root/share/applications"
fi
