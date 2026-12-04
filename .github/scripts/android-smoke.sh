#!/usr/bin/env bash
set -euo pipefail

APK=$(find apps/android/app/build/outputs/apk/debug -name '*.apk' | head -1)
test -n "$APK"
echo "installing $APK"
adb install -r "$APK"
adb shell am start -W -n network.nocturne.app/.MainActivity
sleep 5
adb shell pidof network.nocturne.app
adb shell dumpsys activity activities \
  | grep -E "mResumedActivity|topResumedActivity" \
  | grep -q network.nocturne.app
adb logcat -d -s AndroidRuntime:E > logcat.txt
if grep -q "Process: network.nocturne.app" logcat.txt; then
  cat logcat.txt
  exit 1
fi
echo "MainActivity resumed without an AndroidRuntime crash"
