# Building and signing the Android APK

Done on the Singapore box, from source, with no prior state:

```
apt-get install openjdk-21-jdk-headless unzip
/opt/android-sdk/cmdline-tools/latest/bin/sdkmanager \
    "platform-tools" "build-tools;34.0.0" "platforms;android-34"
gradle assembleRelease          # 20m 49s on 0.6 vCPU
```

Output: `app-release-unsigned.apk`, 10,867,101 bytes.

## Signing

```
keytool -genkeypair -keystore /root/nocturne-release.jks -alias nocturne \
    -keyalg RSA -keysize 4096 -validity 10000 \
    -dname "CN=Nocturne, OU=Release, O=Nocturne, L=Singapore, C=SG"
zipalign -p -f 4 app-release-unsigned.apk app-release-aligned.apk
apksigner sign --ks nocturne-release.jks --ks-key-alias nocturne \
    --out app-release-signed.apk app-release-aligned.apk
```

Result: 10,889,452 bytes, `sha256 9665b9b7…3120e9`.

```
Verifies
Verified using v2 scheme (APK Signature Scheme v2): true
Verified using v3 scheme (APK Signature Scheme v3): true
Signer #1 SHA-256: f9fe082aab31917640451a0d47833a187a6723d9d14b7c3a3bd5f0c680843a6f
```

## This is a demo key, not a release key

The keystore lives at `/root/nocturne-release.jks` with a password I chose so
the build could finish. It is not secret, it is not backed up, and it must be
replaced before anyone installs this on a phone they care about. An APK signed
with it cannot later be updated by an APK signed with a different key.

## Not done

- No install on a physical device. `adb install` needs a phone.
- No Play Store upload; that needs an `.aab`, which is `bundleRelease`.
