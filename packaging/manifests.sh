#!/bin/bash
# Writes the files that WinGet and Homebrew need for a version, from its packages. Publishes nothing.
#   packaging/manifests.sh 8.3.0 release target/manifests
set -euo pipefail
version=${1:?version}
packages=${2:?the folder with the packages of the release}
output=${3:?the folder to write to}
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
page=https://github.com/galenblakeman/ResourceMon
from="$page/releases/download/v$version"
about="A light system monitor with history, a command line and an MCP server"

hash() {
    sha256sum -- "$packages/$1" | cut -d' ' -f1
}

id=GalenBlakeman.ResourceMon
winget="$output/winget/manifests/g/GalenBlakeman/ResourceMon/$version"
mkdir -p "$winget" "$output/homebrew/Casks"

manifest() {
    echo "# yaml-language-server: \$schema=https://aka.ms/winget-manifest.$1.1.10.0.schema.json"
    echo "PackageIdentifier: $id"
    echo "PackageVersion: $version"
}

x64=$(hash "ResourceMon-$version-Setup-x64.exe")
arm64=$(hash "ResourceMon-$version-Setup-arm64.exe")
{
    manifest version
    cat <<YAML
DefaultLocale: en-US
ManifestType: version
ManifestVersion: 1.10.0
YAML
} > "$winget/$id.yaml"
{
    manifest installer
    # The product code is the AppId of packaging/windows/ResourceMon.iss.
    cat <<YAML
MinimumOSVersion: 10.0.0.0
InstallerType: inno
Scope: user
UpgradeBehavior: install
Commands:
- resourcemon
- resourcemon-mcp
ProductCode: '{3B8B3844-60A2-48FA-AEAA-5072743B972D}_is1'
Installers:
- Architecture: x64
  InstallerUrl: $from/ResourceMon-$version-Setup-x64.exe
  InstallerSha256: ${x64^^}
- Architecture: arm64
  InstallerUrl: $from/ResourceMon-$version-Setup-arm64.exe
  InstallerSha256: ${arm64^^}
ManifestType: installer
ManifestVersion: 1.10.0
YAML
} > "$winget/$id.installer.yaml"
{
    manifest defaultLocale
    cat <<YAML
PackageLocale: en-US
Publisher: Galen Blakeman
PublisherUrl: https://github.com/galenblakeman
PackageName: ResourceMon
PackageUrl: $page
License: MIT
LicenseUrl: $page/blob/v$version/LICENSE
PrivacyUrl: $page/blob/main/docs/PRIVACY.md
ShortDescription: $about
Tags:
- cli
- mcp
- monitoring
- system-monitor
ReleaseNotesUrl: $page/releases/tag/v$version
ManifestType: defaultLocale
ManifestVersion: 1.10.0
YAML
} > "$winget/$id.locale.en-US.yaml"

cat > "$output/homebrew/Casks/resourcemon.rb" <<RUBY
cask "resourcemon" do
  arch arm: "arm64", intel: "x64"

  version "$version"
  sha256 arm:   "$(hash "ResourceMon-$version-macos-arm64.zip")",
         intel: "$(hash "ResourceMon-$version-macos-x64.zip")"

  url "$page/releases/download/v#{version}/ResourceMon-#{version}-macos-#{arch}.zip"
  name "ResourceMon"
  desc "Light system monitor with history, a command-line tool and an MCP server"
  homepage "$page"

  auto_updates true
  depends_on :macos

  app "ResourceMon.app"
  binary "#{appdir}/ResourceMon.app/Contents/MacOS/resourcemon"
  binary "#{appdir}/ResourceMon.app/Contents/MacOS/resourcemon-mcp"
end
RUBY
