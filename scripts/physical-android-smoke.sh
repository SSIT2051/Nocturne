#!/usr/bin/env bash
# Install and launch the native APK on a physical Android device.
#
# Usage: scripts/physical-android-smoke.sh [path/to/app-debug.apk]
# Set ANDROID_SERIAL when more than one device is attached.
set -euo pipefail

APK="${1:-apps/android/app/build/outputs/apk/debug/app-debug.apk}"
PACKAGE="network.nocturne.app"
ACTIVITY="$PACKAGE/.MainActivity"

if ! command -v adb >/dev/null 2>&1; then
  echo "BLOCKED: adb is not installed" >&2
  exit 2
fi
if [ ! -f "$APK" ]; then
  echo "missing APK: $APK" >&2
  exit 2
fi

mapfile -t DEVICES < <(adb devices | awk '$2 == "device" { print $1 }')
if [ "${#DEVICES[@]}" -eq 0 ]; then
  echo "BLOCKED: no Android device is attached (adb devices is empty)" >&2
  exit 2
fi
if [ "${#DEVICES[@]}" -gt 1 ] && [ -z "${ANDROID_SERIAL:-}" ]; then
  echo "multiple devices attached; set ANDROID_SERIAL" >&2
  exit 2
fi
SERIAL="${ANDROID_SERIAL:-${DEVICES[0]}}"

if [ "$(adb -s "$SERIAL" shell getprop ro.kernel.qemu | tr -d '\r')" = "1" ]; then
  echo "BLOCKED: $SERIAL is an emulator, not a physical device" >&2
  exit 2
fi

adb -s "$SERIAL" install -r -g "$APK"
adb -s "$SERIAL" shell am force-stop "$PACKAGE"
adb -s "$SERIAL" logcat -c
adb -s "$SERIAL" shell am start -W -n "$ACTIVITY"
sleep 3
adb -s "$SERIAL" shell dumpsys activity activities \
  | grep -q "mResumedActivity.*$PACKAGE"
adb -s "$SERIAL" shell pidof "$PACKAGE" >/dev/null
if adb -s "$SERIAL" logcat -d -b crash | grep -q "$PACKAGE"; then
  echo "FAIL: $PACKAGE crashed on $SERIAL" >&2
  exit 1
fi
echo "PASS: $PACKAGE resumed on physical device $SERIAL"
