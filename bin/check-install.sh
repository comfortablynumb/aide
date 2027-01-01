#!/usr/bin/env bash
# Installs a program that was built here with the installer of this system,
# into folders of its own, twice (the second time as an upgrade), and checks
# what that made. Used by the CI.
#
#   bin/check-install.sh target/release/aide
#   bin/check-install.sh target/bundle/AIDE.app      on macOS
set -euo pipefail

BUILT="$1"
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT

expect() {
    [ -e "$1" ] || { echo "missing: $1" >&2; exit 1; }
}

# An archive like those of the releases, with the program in a folder.
mkdir -p "$WORK/aide-v0.0.0-check" "$WORK/home"
cp -R "$BUILT" "$WORK/aide-v0.0.0-check/"

check_windows() {
    local package program menu
    package=$(cygpath -w "$WORK/check.zip")
    program="$WORK/programs/aide.exe"
    menu="$WORK/home/Microsoft/Windows/Start Menu/Programs/AIDE.lnk"
    powershell -NoProfile -Command "Compress-Archive -Path '$(cygpath -w "$WORK/aide-v0.0.0-check")' -DestinationPath '$package'"

    for _ in first again; do
        APPDATA=$(cygpath -w "$WORK/home") powershell -NoProfile -ExecutionPolicy Bypass -File install.ps1 \
            -Archive "$package" -Dir "$(cygpath -w "$WORK/programs")" -NoPath
        expect "$program"
        expect "$menu"
    done
}

check_unix() {
    tar -czf "$WORK/check.tar.gz" -C "$WORK" aide-v0.0.0-check

    for _ in first again; do
        HOME="$WORK/home" XDG_DATA_HOME="" AIDE_ARCHIVE="$WORK/check.tar.gz" sh install.sh
        expect "$WORK/home/.local/bin/aide"
    done

    "$WORK/home/.local/bin/aide" --help > /dev/null

    if [ "$(uname -s)" = "Linux" ]; then
        expect "$WORK/home/.local/share/icons/hicolor/512x512/apps/aide.png"
        grep -q "^Exec=\"$WORK/home/.local/bin/aide\" %F\$" "$WORK/home/.local/share/applications/aide.desktop"
    else
        expect "$WORK/home/Applications/AIDE.app/Contents/MacOS/aide"
    fi
}

case "$(uname -s)" in
    MINGW* | MSYS* | CYGWIN*) check_windows ;;
    *) check_unix ;;
esac

echo "The installer works."
