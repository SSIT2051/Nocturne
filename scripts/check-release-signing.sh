#!/usr/bin/env bash
# Report whether the owner-supplied platform signing material is present.
# This does not sign anything and never prints secret values.
set -uo pipefail

missing=0
check() {
  local name="$1"
  if [ -n "${!name:-}" ]; then
    printf '  present  %s\n' "$name"
  else
    printf '  MISSING  %s\n' "$name"
    missing=1
  fi
}

echo "Android release signing"
check ANDROID_KEYSTORE_BASE64
check ANDROID_KEYSTORE_PASSWORD
check ANDROID_KEY_ALIAS
check ANDROID_KEY_PASSWORD
command -v apksigner >/dev/null && echo "  present  apksigner" || { echo "  MISSING  apksigner"; missing=1; }

echo "Windows release signing"
check WINDOWS_PFX_BASE64
check WINDOWS_PFX_PASSWORD
if command -v signtool >/dev/null || command -v osslsigncode >/dev/null; then
  echo "  present  signtool/osslsigncode"
else
  echo "  MISSING  signtool/osslsigncode"
  missing=1
fi

echo "macOS release signing and notarization"
check MACOS_CERTIFICATE_P12_BASE64
check MACOS_CERTIFICATE_PASSWORD
check APPLE_ID
check APPLE_TEAM_ID
check APPLE_APP_PASSWORD
if command -v codesign >/dev/null && command -v xcrun >/dev/null; then
  echo "  present  codesign/xcrun"
elif command -v rcodesign >/dev/null; then
  echo "  present  rcodesign (signing only; notarization needs macOS)"
else
  echo "  MISSING  codesign/xcrun or rcodesign"
  missing=1
fi

if [ "$missing" -ne 0 ]; then
  echo "BLOCKED: platform-native signing material is not configured"
  echo "run SIGN_MODE=owner ./scripts/sign-platform-artifacts.sh <tag> <out> after configuring it"
  exit 2
fi
echo "READY: platform-native signing material is configured"
echo "run SIGN_MODE=owner ./scripts/sign-platform-artifacts.sh <tag> <out>"
