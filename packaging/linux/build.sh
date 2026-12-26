#!/usr/bin/env bash
# Makes a Debian package and an archive from the programs of a release build.
#   packaging/linux/build.sh 8.0.0 x64|arm64 [folder of the programs]
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."
version=${1:?version}
case ${2:?x64 or arm64} in
    x64) debian=amd64 ;;
    arm64) debian=arm64 ;;
    *) echo "Unknown processor: $2" >&2; exit 1 ;;
esac
programs=${3:-target/release}
output=target/packages
mkdir -p "$output"
stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT

archive="$stage/ResourceMon-$version-linux-$2"
install -Dm755 -t "$archive" "$programs"/{resourcemon-desktop,resourcemon,resourcemon-mcp}
install -m644 -t "$archive" LICENSE THIRD-PARTY.html
tar -C "$stage" --owner=0 --group=0 -czf "$output/${archive##*/}.tar.gz" "${archive##*/}"

package="$stage/package"
install -d -m755 "$package"
install -Dm755 -t "$package/usr/bin" "$programs"/{resourcemon-desktop,resourcemon,resourcemon-mcp}
install -Dm644 -t "$package/usr/share/applications" packaging/linux/resourcemon.desktop
install -Dm644 crates/resourcemon-desktop/assets/icon.png \
    "$package/usr/share/icons/hicolor/256x256/apps/resourcemon.png"
install -Dm644 LICENSE "$package/usr/share/doc/resourcemon/copyright"
install -Dm644 -t "$package/usr/share/doc/resourcemon" THIRD-PARTY.html
install -d "$package/DEBIAN"
# The window opens its libraries while it runs, so that no tool can find them. The oldest libc is the one of the CI image.
cat > "$package/DEBIAN/control" <<CONTROL
Package: resourcemon
Version: $version
Architecture: $debian
Maintainer: Galen Blakeman
Section: utils
Priority: optional
Installed-Size: $(du -sk "$package/usr" | cut -f1)
Depends: libc6 (>= 2.35), libgcc-s1, libssl3t64 | libssl3, libegl1, libx11-6, libx11-xcb1, libxcursor1, libxi6, libxkbcommon0, libxkbcommon-x11-0
Recommends: libwayland-client0, libwayland-egl1, xdg-desktop-portal
Suggests: gnome-keyring | kwalletmanager
Homepage: https://github.com/galenblakeman/ResourceMon
Description: Lightweight system monitor
 Shows processors, memory, disks, networks, graphics adapters and processes.
 Has a desktop app, a command line and an MCP server for AI agents.
CONTROL
dpkg-deb --root-owner-group --build "$package" "$output/ResourceMon-$version-linux-$2.deb"
