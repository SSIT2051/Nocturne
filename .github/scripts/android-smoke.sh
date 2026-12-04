#!/usr/bin/env bash
set -euo pipefail

APK=$(find apps/android/app/build/outputs/apk/debug -name '*.apk' | head -1)
test -n "$APK"

for _ in $(seq 1 60); do
  adb shell service check package 2>/dev/null | grep -q found && break
  sleep 5
done

installed=0
for _ in 1 2 3; do
  if adb install -r "$APK"; then
    installed=1
    break
  fi
  sleep 20
done
test "$installed" = 1
adb shell pm path network.nocturne.app

adb shell am start -n network.nocturne.app/.MainActivity
for _ in $(seq 1 12); do
  adb shell pidof network.nocturne.app >/dev/null 2>&1 && break
  sleep 5
done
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
