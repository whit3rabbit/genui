#!/bin/sh
# Runs the JUnit suite (src/test) on a connected Android device or emulator, on ART, through
# app_process: no APK, no Android Gradle plugin. Checks the JNI shim and the Kotlin code
# under Android's runtime and Bionic, which `gradle test` on the JVM does not.
#
#   ./android-test.sh            # needs adb, the SDK build-tools (d8), and `gradle` (or $GRADLE)
#
# Builds the .so files with build-native.sh android first.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
sdk=${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$HOME/Library/Android/sdk}}
gradle=${GRADLE:-gradle}
adb=${ADB:-$sdk/platform-tools/adb}
d8="$sdk/build-tools/$(ls "$sdk/build-tools" | sort -V | tail -n 1)/d8"
remote=/data/local/tmp/genui-test
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

"$here/build-native.sh" android
# An emulator that is still booting answers adb but cannot start app_process yet.
"$adb" wait-for-device shell 'while [ "$(getprop sys.boot_completed)" != 1 ]; do sleep 2; done'
abi=$("$adb" shell getprop ro.product.cpu.abi | tr -d '\r')
so="$here/native/jniLibs/$abi/libgenui_jni.so"
[ -f "$so" ] || { echo "no library for the device's ABI $abi" >&2; exit 1; }

# Class directories become jars, since d8 takes jars and class files, not directories.
(cd "$here" && "$gradle" -q printTestClasspath) > "$work/classpath"
inputs=""
n=0
while IFS= read -r entry; do
    [ -e "$entry" ] || continue
    if [ -d "$entry" ]; then
        n=$((n + 1))
        jar cf "$work/dir$n.jar" -C "$entry" .
        entry="$work/dir$n.jar"
    fi
    inputs="$inputs $entry"
done < "$work/classpath"
# shellcheck disable=SC2086
"$d8" --release --min-api 24 --output "$work/tests.zip" $inputs

"$adb" shell rm -rf "$remote"
"$adb" shell mkdir -p "$remote/lib"
"$adb" push "$work/tests.zip" "$remote/" > /dev/null
"$adb" push "$so" "$remote/lib/" > /dev/null
"$adb" push "$repo/crates/genui-lang/tests/fixtures" "$remote/" > /dev/null

echo "running on $("$adb" shell getprop ro.product.model | tr -d '\r') ($abi, API $("$adb" shell getprop ro.build.version.sdk | tr -d '\r'))"
"$adb" shell "CLASSPATH=$remote/tests.zip app_process \
    -Djava.library.path=$remote/lib -Dgenui.fixtures=$remote/fixtures \
    /system/bin org.junit.runner.JUnitCore io.github.whit3rabbit.genui.GenuiTest"
