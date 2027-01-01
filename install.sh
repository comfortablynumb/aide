#!/bin/sh
# Installs the latest release of AIDE on Linux or macOS.
#
#   ./install.sh                         latest release into ~/.local/bin
#   AIDE_VERSION=v0.2.0 ./install.sh     that release
#   AIDE_ARCHIVE=aide.tar.gz ./install.sh  a release you downloaded yourself
#   AIDE_DIR=/usr/local/bin ./install.sh another folder
#   AIDE_NO_MENU=1 ./install.sh          leave the applications menu alone
#
# On Linux AIDE is added to the applications menu of the desktop.
# On macOS the application goes to ~/Applications/AIDE.app (another folder:
# AIDE_APP_DIR=/Applications) and `aide` in the folder above starts it.
# Running the script again replaces both with the newer release.
#
# Needs curl and tar. The release is fetched with curl; with the GitHub CLI
# (`gh`) when it is installed and signed in, and with the token in
# GITHUB_TOKEN if there is one (both only spare GitHub's limit on anonymous
# requests).
set -eu

REPO="comfortablynumb/aide"
VERSION="${AIDE_VERSION:-latest}"
DIR="${AIDE_DIR:-$HOME/.local/bin}"
APP_DIR="${AIDE_APP_DIR:-$HOME/Applications}"

platform() {
    case "$(uname -s)-$(uname -m)" in
        Linux-x86_64) echo "linux-x86_64" ;;
        Darwin-arm64) echo "macos-arm64" ;;
        *) echo "no release is built for $(uname -s) $(uname -m)" >&2; exit 1 ;;
    esac
}

has_gh() {
    command -v gh > /dev/null 2>&1 && gh auth token > /dev/null 2>&1
}

# Downloads the archive of the release into folder $1 with the GitHub CLI.
save_with_gh() {
    if [ "$VERSION" = "latest" ]; then
        gh release download --repo "$REPO" --pattern "aide-*-$PLATFORM.tar.gz" --dir "$1"
    else
        gh release download "$VERSION" --repo "$REPO" --pattern "aide-*-$PLATFORM.tar.gz" --dir "$1"
    fi
}

api() {
    if [ -n "${GITHUB_TOKEN:-}" ]; then
        curl -fsSL -H "Authorization: Bearer $GITHUB_TOKEN" "$@"
    else
        curl -fsSL "$@"
    fi
}

# Downloads the archive of the release into folder $1 with curl.
save_with_curl() {
    release="releases/latest"

    if [ "$VERSION" != "latest" ]; then
        release="releases/tags/$VERSION"
    fi

    # In the answer every asset lists its "url" before its "name".
    asset=$(api "https://api.github.com/repos/$REPO/$release" | awk -v wanted="$PLATFORM.tar.gz" '
        /"url": ".*\/releases\/assets\// { gsub(/[",]/, "", $2); url = $2 }
        /"name": "aide-/ && index($0, wanted) { print url; exit }')

    if [ -z "$asset" ]; then
        echo "the release has no archive for $PLATFORM" >&2
        exit 1
    fi

    api -H "Accept: application/octet-stream" -o "$1/aide-release-$PLATFORM.tar.gz" "$asset"
}

PLATFORM=$(platform)
TEMP=$(mktemp -d)
trap 'rm -rf "$TEMP"' EXIT

if [ -n "${AIDE_ARCHIVE:-}" ]; then
    cp "$AIDE_ARCHIVE" "$TEMP/aide-archive-$PLATFORM.tar.gz"
elif has_gh; then
    save_with_gh "$TEMP"
else
    save_with_curl "$TEMP"
fi

# Puts the application bundle $1 in place of the installed one, and a
# command that starts it in the folder for commands.
install_app() {
    mkdir -p "$APP_DIR" "$DIR"
    rm -rf "$APP_DIR/AIDE.app"
    cp -R "$1" "$APP_DIR/AIDE.app"
    rm -f "$DIR/aide"
    printf '#!/bin/sh\nexec "%s/AIDE.app/Contents/MacOS/aide" "$@"\n' "$APP_DIR" > "$DIR/aide"
    chmod +x "$DIR/aide"
    echo "Installed AIDE to $APP_DIR/AIDE.app (command: $DIR/aide)"
    echo "Open it from there or with 'aide'; keep its icon in the Dock to pin it."
}

install_binary() {
    mkdir -p "$DIR"
    rm -f "$DIR/aide"
    cp "$1" "$DIR/aide"
    chmod +x "$DIR/aide"
    echo "Installed AIDE to $DIR/aide"

    # Releases before there was such an option refuse it.
    if [ -z "${AIDE_NO_MENU:-}" ] && "$DIR/aide" --add-to-menu > /dev/null 2>&1; then
        echo "Added AIDE to the applications menu."
    fi
}

tar -xzf "$TEMP"/aide-*-"$PLATFORM".tar.gz -C "$TEMP"
APP=$(find "$TEMP" -type d -name AIDE.app | head -n 1)
BINARY=$(find "$TEMP" -type f -name aide | head -n 1)

if [ -n "$APP" ]; then
    install_app "$APP"
elif [ -n "$BINARY" ]; then
    install_binary "$BINARY"
else
    echo "the archive holds no aide binary" >&2
    exit 1
fi

case ":$PATH:" in
    *":$DIR:"*) ;;
    *) echo "Add $DIR to your PATH to run it as 'aide'." ;;
esac
