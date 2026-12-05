# Platform signing pipeline proof

This records an end-to-end run of `scripts/sign-platform-artifacts.sh` against
the `v0.1.1-rc6` assets. The run used a locally generated **test identity** for
each platform. It proves that the native signing and verification path works;
it is not a trusted distribution identity.

## Command

```bash
./scripts/sign-platform-artifacts.sh v0.1.1-rc6 /tmp/nocturne-platform-signed
```

The script aligns and signs the universal APK with `apksigner`, signs the CLI,
NSIS installer and MSI with `osslsigncode`, and signs the macOS app bundle and
DMG with `rcodesign`. It writes `SIGNING-REPORT.md` and per-artifact
verification logs.

## Android

```text
Verifies
Verified using v2 scheme (APK Signature Scheme v2): true
Verified using v3 scheme (APK Signature Scheme v3): true
Number of signers: 1
Signer #1 certificate DN: CN=Nocturne Test Release, O=Nocturne, C=US
```

`app-universal-release-signed.apk` SHA-256:
`e4b5b1f3b292bcf2bf31bdb398d081371f98d33fda05eeb1c9873232aa73fb3e`

A rerun generates a fresh test key, so these hashes change. They identify the
recorded run, not a published artifact.

## Windows

`osslsigncode verify` reports one signature and a DigiCert timestamp on:

- `nocturne-signed.exe`
- `Nocturne_0.1.0_x64-setup-signed.exe`
- `Nocturne_0.1.0_x64_en-US-signed.msi`

The chain verification says `self-signed certificate` because the test
certificate is not trusted. With an owner Authenticode certificate the same
command produces a trusted chain.

## macOS

`rcodesign verify` on the signed main executable reports:

```text
no problems detected!
(we do not verify everything so please do not assume that the signature meets Apple standards)
```

`rcodesign` also writes a 2545-byte signature to the DMG. Gatekeeper
notarization was **not** performed because there is no Apple Developer ID or
notary credential in this environment. The script has the notarization path:
when `APPLE_ID`, `APPLE_TEAM_ID` and `APPLE_APP_PASSWORD` are set and `xcrun` is
available, it submits the signed DMG with `notarytool --wait`, staples the
ticket and validates it with `stapler`.

## Owner action

Set the secrets in `docs/release-signing.md` and run:

```bash
SIGN_MODE=owner ./scripts/sign-platform-artifacts.sh <tag> <out-dir>
```

`SIGN_MODE=owner` signs only platforms with secrets and reports the rest as
skipped. It never falls back to a test identity. The remaining blocker is the
owner's certificates, not the code path.
