# Platform-native release signing

The tag workflow publishes checksums, GitHub build provenance and keyless
Sigstore bundles. Those prove which workflow built an artifact; they do not
replace the operating-system trust chains. Windows, macOS and Android still
need owner-supplied signing certificates.

Run the readiness check before a release:

```bash
./scripts/check-release-signing.sh
```

It prints only whether each secret and tool is present. It never prints a
secret value. A non-zero exit means the release is still keyless-only.

## Required material

| Platform | Secrets | Tool |
| --- | --- | --- |
| Android | `ANDROID_KEYSTORE_BASE64`, `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS`, `ANDROID_KEY_PASSWORD` | `apksigner` from Android build-tools |
| Windows | `WINDOWS_PFX_BASE64`, `WINDOWS_PFX_PASSWORD` | `signtool` on Windows, or `osslsigncode` |
| macOS | `MACOS_CERTIFICATE_P12_BASE64`, `MACOS_CERTIFICATE_PASSWORD`, `APPLE_ID`, `APPLE_TEAM_ID`, `APPLE_APP_PASSWORD` | `codesign` and `xcrun notarytool` |

## Signing commands

Android, after decoding the keystore to `release.keystore`:

```bash
apksigner sign --ks release.keystore \
  --ks-key-alias "$ANDROID_KEY_ALIAS" \
  --ks-pass env:ANDROID_KEYSTORE_PASSWORD \
  --key-pass env:ANDROID_KEY_PASSWORD \
  --out app-release-signed.apk app-universal-release-unsigned.apk
apksigner verify --print-certs app-release-signed.apk
```

Windows, after decoding the PFX:

```powershell
signtool sign /fd SHA256 /f release.pfx /p $env:WINDOWS_PFX_PASSWORD `
  /tr http://timestamp.digicert.com /td SHA256 nocturne.exe
signtool verify /pa /v nocturne.exe
```

macOS, inside the signing job:

```bash
codesign --force --options runtime --timestamp \
  --sign "Developer ID Application: ..." Nocturne.app
xcrun notarytool submit Nocturne.dmg \
  --apple-id "$APPLE_ID" --team-id "$APPLE_TEAM_ID" \
  --password "$APPLE_APP_PASSWORD" --wait
xcrun stapler staple Nocturne.dmg
```

## Pipeline proof and current status

`scripts/sign-platform-artifacts.sh` performs the steps above. A full local run
against `v0.1.1-rc6` signed and verified the APK, the Windows CLI/installer/MSI
and the macOS app/DMG with generated test identities. See
[`platform-signing-proof.md`](platform-signing-proof.md).

The repository still has no owner certificates, so a trusted release cannot be
produced. `scripts/check-release-signing.sh` exits `2` with every required
secret marked `MISSING`. This is an external blocker, not a code gap: adding
certificates to the repository would be a secret leak.

Use `SIGN_MODE=owner` in CI or locally. It signs only the platforms whose
secrets are present and skips the rest; it never substitutes a test identity.
