#!/bin/bash
# Signs target/packages/ResourceMon.app and packs it. build.sh ends with this, and the workflow repeats it with the certificate.
#   packaging/macos/sign.sh 8.0.0 x64|arm64
# SIGN_AS names a "Developer ID Application" certificate. Without it the signature is only good for this Mac.
# NOTARY_PROFILE names what "xcrun notarytool store-credentials" saved. With it, Apple checks the app before it is packed.
set -euo pipefail
cd "$(dirname "$0")/../.."
version=${1:?version}
processor=${2:?x64 or arm64}
output=target/packages
app="$output/ResourceMon.app"
archive="$output/ResourceMon-$version-macos-$processor.zip"
# So that a failure leaves no older package behind that looks finished.
rm -f "$archive"

identity=${SIGN_AS:--}
options=(--force --sign "$identity")
if [[ $identity != - ]]; then
    options+=(--options runtime --timestamp)
fi
# The inner programs first: the signature of the app covers them.
codesign "${options[@]}" "$app/Contents/MacOS/resourcemon" "$app/Contents/MacOS/resourcemon-mcp"
codesign "${options[@]}" "$app"
codesign --verify --strict --deep "$app"

if [[ -n ${NOTARY_PROFILE:-} ]]; then
    work=$(mktemp -d)
    trap 'rm -rf "$work"' EXIT
    ditto -c -k --keepParent "$app" "$work/ResourceMon.zip"
    # The tool can succeed although Apple refused the app, so only the status counts.
    xcrun notarytool submit "$work/ResourceMon.zip" --keychain-profile "$NOTARY_PROFILE" --wait --output-format json > "$work/answer.json" || true
    status=$(plutil -extract status raw -o - "$work/answer.json") || status='no answer'
    echo "Notarizing: $status"
    if [[ $status != Accepted ]]; then
        cat "$work/answer.json" >&2
        if id=$(plutil -extract id raw -o - "$work/answer.json"); then
            xcrun notarytool log "$id" --keychain-profile "$NOTARY_PROFILE" >&2 || true
        fi
        exit 1
    fi
    # Puts Apple's answer into the app, so that it opens on a Mac without a connection too.
    xcrun stapler staple "$app"
fi
ditto -c -k --keepParent "$app" "$archive"
