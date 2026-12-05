#!/usr/bin/env bash
# Sign release artifacts with the native tool for each platform.
#
# SIGN_MODE=auto (default) generates a local test identity when owner secrets are
# absent, so the pipeline can be exercised end to end. SIGN_MODE=owner signs only
# platforms with owner secrets and reports the rest as skipped. A test identity
# proves the signing and verification path; it is not trusted by Windows
# SmartScreen, Apple Gatekeeper or Android's update system.
#
# Usage: sign-platform-artifacts.sh [tag] [out-dir] [input-dir]
set -euo pipefail

TAG="${1:-v0.1.1-rc6}"
OUT="${2:-/tmp/nocturne-platform-signed}"
INPUT_DIR="${3:-}"
MODE="${SIGN_MODE:-auto}"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
mkdir -p "$OUT" "$WORK/assets"

need() { command -v "$1" >/dev/null || { echo "missing required tool: $1" >&2; exit 2; }; }
sha256() { sha256sum "$1" | cut -d' ' -f1; }
skip() {
  {
    echo "## $1"
    echo
    echo "Skipped: owner signing material is not configured."
    echo
  } >> "$REPORT"
  echo "Skipping $1: no owner signing material"
}

if [ -n "$INPUT_DIR" ]; then
  echo "Using local artifacts from $INPUT_DIR"
  cp -a "$INPUT_DIR"/. "$WORK/assets"/
else
  need gh
  echo "Downloading $TAG"
  gh release download "$TAG" -D "$WORK/assets" --clobber
fi

REPORT="$OUT/SIGNING-REPORT.md"
{
  echo "# Platform signing report"
  echo
  echo "- Release: \`$TAG\`"
  echo "- Generated: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
  echo "- Mode: \`$MODE\`"
  echo "- Identity: $([ "$MODE" = owner ] && echo 'owner-supplied release identity where configured' || echo 'owner identity when configured, local test identity otherwise')"
  echo
} > "$REPORT"

# ---------------------------------------------------------------- Android
if [ -z "${ANDROID_KEYSTORE_BASE64:-}" ] && [ "$MODE" = owner ]; then
  skip Android
else
  echo "Signing Android APK"
  need openssl
  need apksigner
  need zipalign
  need keytool
  if [ -n "${ANDROID_KEYSTORE_BASE64:-}" ]; then
    printf '%s' "$ANDROID_KEYSTORE_BASE64" | base64 -d > "$WORK/release.keystore"
    KEYSTORE="$WORK/release.keystore"
  else
    export ANDROID_KEYSTORE_PASSWORD="nocturne-test-store"
    export ANDROID_KEY_PASSWORD="nocturne-test-store"
    export ANDROID_KEY_ALIAS="nocturne-test"
    keytool -genkeypair -noprompt \
      -keystore "$WORK/test.keystore" -storetype PKCS12 \
      -alias "$ANDROID_KEY_ALIAS" -keyalg RSA -keysize 3072 -validity 3650 \
      -storepass "$ANDROID_KEYSTORE_PASSWORD" -keypass "$ANDROID_KEY_PASSWORD" \
      -dname "CN=Nocturne Test Release, O=Nocturne, C=US" >/dev/null 2>&1
    KEYSTORE="$WORK/test.keystore"
  fi

  APK_IN="$WORK/assets/app-universal-release-unsigned.apk"
  APK_ALIGNED="$WORK/app-aligned.apk"
  APK_OUT="$OUT/app-universal-release-signed.apk"
  zipalign -p -f 4 "$APK_IN" "$APK_ALIGNED"
  apksigner sign --ks "$KEYSTORE" --ks-key-alias "$ANDROID_KEY_ALIAS" \
    --ks-pass env:ANDROID_KEYSTORE_PASSWORD --key-pass env:ANDROID_KEY_PASSWORD \
    --out "$APK_OUT" "$APK_ALIGNED"
  apksigner verify --verbose --print-certs "$APK_OUT" > "$OUT/android-verify.txt"
  {
    echo "## Android"
    echo
    echo '```'
    head -12 "$OUT/android-verify.txt"
    echo '```'
    echo
    echo "- \`app-universal-release-signed.apk\` SHA-256: \`$(sha256 "$APK_OUT")\`"
    echo
  } >> "$REPORT"
fi

# ---------------------------------------------------------------- Windows
if [ -z "${WINDOWS_PFX_BASE64:-}" ] && [ "$MODE" = owner ]; then
  skip Windows
else
  echo "Signing Windows binaries"
  need openssl
  need osslsigncode
  if [ -n "${WINDOWS_PFX_BASE64:-}" ]; then
    printf '%s' "$WINDOWS_PFX_BASE64" | base64 -d > "$WORK/release.pfx"
    PFX="$WORK/release.pfx"
    PFX_PASS="$WINDOWS_PFX_PASSWORD"
  else
    PFX_PASS="nocturne-test-pfx"
    openssl req -x509 -newkey rsa:3072 -nodes -days 3650 \
      -keyout "$WORK/win.key" -out "$WORK/win.crt" \
      -subj "/CN=Nocturne Test Code Signing/O=Nocturne/C=US" >/dev/null 2>&1
    openssl pkcs12 -export -out "$WORK/test.pfx" \
      -inkey "$WORK/win.key" -in "$WORK/win.crt" \
      -passout "pass:$PFX_PASS" >/dev/null 2>&1
    PFX="$WORK/test.pfx"
  fi

  for name in nocturne.exe Nocturne_0.1.0_x64-setup.exe Nocturne_0.1.0_x64_en-US.msi; do
    src="$WORK/assets/$name"
    [ -f "$src" ] || continue
    signed="$OUT/${name%.*}-signed.${name##*.}"
    if ! osslsigncode sign -pkcs12 "$PFX" -pass "$PFX_PASS" -h sha256 \
      -n "Nocturne" -i "https://nocturne.network" \
      -ts http://timestamp.digicert.com \
      -in "$src" -out "$signed" >/dev/null 2>&1; then
      if ! osslsigncode sign -pkcs12 "$PFX" -pass "$PFX_PASS" -h sha256 \
        -n "Nocturne" -i "https://nocturne.network" \
        -in "$src" -out "$signed" >/dev/null 2>&1; then
        {
          echo "### $(basename "$src")"
          echo
          echo "Not signed by osslsigncode; this artifact format is not supported."
          echo
        } >> "$REPORT"
        continue
      fi
    fi
    osslsigncode verify -in "$signed" > "$OUT/windows-$(basename "$signed").verify.txt" 2>&1 || true
    {
      echo "### $(basename "$signed")"
      echo
      echo '```'
      grep -E "Signature verification|Number of signatures|Signer|Subject|Result" "$OUT/windows-$(basename "$signed").verify.txt" | head -12 || true
      echo '```'
      echo
      echo "- SHA-256: \`$(sha256 "$signed")\`"
      echo
    } >> "$REPORT"
  done
fi

# ---------------------------------------------------------------- macOS
if [ -z "${MACOS_CERTIFICATE_P12_BASE64:-}" ] && [ "$MODE" = owner ]; then
  skip macOS
else
  echo "Signing macOS app and DMG"
  need openssl
  need rcodesign
  need 7z
  MAC_KEY_ARGS=()
  MAC_TS=(--timestamp-url none)
  if [ -n "${MACOS_CERTIFICATE_P12_BASE64:-}" ]; then
    printf '%s' "$MACOS_CERTIFICATE_P12_BASE64" | base64 -d > "$WORK/mac.p12"
    MAC_KEY_ARGS=(--p12-file "$WORK/mac.p12" --p12-password "$MACOS_CERTIFICATE_PASSWORD")
    MAC_TS=(--timestamp-url http://timestamp.apple.com/ts01)
  else
    openssl req -x509 -newkey rsa:3072 -nodes -days 3650 \
      -keyout "$WORK/mac.key" -out "$WORK/mac.crt" \
      -subj "/CN=Nocturne Test Apple Signing/O=Nocturne/C=US" >/dev/null 2>&1
    cat "$WORK/mac.key" "$WORK/mac.crt" > "$WORK/mac.pem"
    MAC_KEY_ARGS=(--pem-source "$WORK/mac.pem")
  fi

  DMG_IN="$WORK/assets/Nocturne_0.1.0_aarch64.dmg"
  7z x -y "$DMG_IN" -o"$WORK/dmg" >/dev/null
  APP="$WORK/dmg/Nocturne/Nocturne.app"
  rcodesign sign "${MAC_KEY_ARGS[@]}" "${MAC_TS[@]}" \
    --code-signature-flags runtime "$APP" > "$OUT/macos-app-sign.txt" 2>&1
  rcodesign verify "$APP/Contents/MacOS/nocturne-desktop" > "$OUT/macos-app-verify.txt" 2>&1 || true
  rcodesign print-signature-info "$APP" > "$OUT/macos-app-signature-info.txt" 2>&1 || true
  rcodesign sign "${MAC_KEY_ARGS[@]}" "${MAC_TS[@]}" \
    "$DMG_IN" "$OUT/Nocturne_0.1.0_aarch64-signed.dmg" > "$OUT/macos-dmg-sign.txt" 2>&1 || true
  if [ -f "$OUT/Nocturne_0.1.0_aarch64-signed.dmg" ]; then
    rcodesign print-signature-info "$OUT/Nocturne_0.1.0_aarch64-signed.dmg" > "$OUT/macos-dmg-signature-info.txt" 2>&1 || true
  fi

  NOTARY="not requested"
  if [ -n "${APPLE_ID:-}" ] && [ -n "${APPLE_TEAM_ID:-}" ] && [ -n "${APPLE_APP_PASSWORD:-}" ] \
    && command -v xcrun >/dev/null 2>&1 && [ -f "$OUT/Nocturne_0.1.0_aarch64-signed.dmg" ]; then
    echo "Submitting the DMG to Apple notary service"
    xcrun notarytool submit "$OUT/Nocturne_0.1.0_aarch64-signed.dmg" \
      --apple-id "$APPLE_ID" --team-id "$APPLE_TEAM_ID" \
      --password "$APPLE_APP_PASSWORD" --wait > "$OUT/macos-notarize.txt" 2>&1
    xcrun stapler staple "$OUT/Nocturne_0.1.0_aarch64-signed.dmg" >> "$OUT/macos-notarize.txt" 2>&1
    xcrun stapler validate "$OUT/Nocturne_0.1.0_aarch64-signed.dmg" >> "$OUT/macos-notarize.txt" 2>&1
    NOTARY="submitted, stapled and validated"
  fi
  tar -czf "$OUT/Nocturne_0.1.0_aarch64-signed.app.tar.gz" -C "$WORK/dmg/Nocturne" Nocturne.app
  {
    echo "## macOS"
    echo
    echo '```'
    head -20 "$OUT/macos-app-verify.txt"
    echo '```'
    echo
    echo "Signature metadata is in macos-app-signature-info.txt and macos-dmg-signature-info.txt."
    echo
    echo "- \`Nocturne_0.1.0_aarch64-signed.app.tar.gz\` SHA-256: \`$(sha256 "$OUT/Nocturne_0.1.0_aarch64-signed.app.tar.gz")\`"
    if [ -f "$OUT/Nocturne_0.1.0_aarch64-signed.dmg" ]; then
      echo "- \`Nocturne_0.1.0_aarch64-signed.dmg\` SHA-256: \`$(sha256 "$OUT/Nocturne_0.1.0_aarch64-signed.dmg")\`"
    fi
    echo
    echo "Apple notarization: $NOTARY."
    echo
  } >> "$REPORT"
fi

echo "Wrote $REPORT"
cat "$REPORT"
