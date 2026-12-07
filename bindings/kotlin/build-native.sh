#!/bin/sh
# Builds libgenui_jni (crates/genui-jni) for the Kotlin binding.
#
#   ./build-native.sh host      this machine, into native/host (what `gradle test` loads)
#   ./build-native.sh android   Android ABIs, into native/jniLibs/<abi>/libgenui_jni.so
#
# Android needs the NDK (ANDROID_NDK_HOME, or the newest under $ANDROID_HOME/ndk) and the
# Rust targets for each ABI; ABIs whose Rust target is not installed are skipped with a note.
# ANDROID_API (default 24) is the minimum API level the libraries link against.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
mode=${1:-host}

# Copies from <repo>/target, so a CARGO_TARGET_DIR elsewhere would copy a stale file.
unset CARGO_TARGET_DIR

case "$mode" in
host)
    (cd "$repo" && cargo build --locked --release -p genui-jni)
    case "$(uname -s)" in
    Darwin) lib=libgenui_jni.dylib ;;
    MINGW* | MSYS* | CYGWIN*) lib=genui_jni.dll ;;
    *) lib=libgenui_jni.so ;;
    esac
    mkdir -p "$here/native/host"
    cp "$repo/target/release/$lib" "$here/native/host/$lib"
    echo "built native/host/$lib"
    ;;
android)
    sdk=${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$HOME/Library/Android/sdk}}
    ndk=${ANDROID_NDK_HOME:-}
    if [ -z "$ndk" ] && [ -d "$sdk/ndk" ]; then
        ndk="$sdk/ndk/$(ls "$sdk/ndk" | sort -V | tail -n 1)"
    fi
    if [ -z "$ndk" ] || [ ! -d "$ndk" ]; then
        echo "no Android NDK: set ANDROID_NDK_HOME" >&2
        exit 1
    fi
    case "$(uname -s)" in
    Darwin) host_tag=darwin-x86_64 ;; # the NDK ships x86_64 binaries; they run under Rosetta on Apple silicon
    Linux) host_tag=linux-x86_64 ;;
    *) echo "unsupported build host for the NDK" >&2; exit 1 ;;
    esac
    bin="$ndk/toolchains/llvm/prebuilt/$host_tag/bin"
    api=${ANDROID_API:-24}
    installed=$(rustup target list --installed)
    built=0
    # rust target | Android ABI | clang target prefix
    for row in \
        "aarch64-linux-android arm64-v8a aarch64-linux-android" \
        "x86_64-linux-android x86_64 x86_64-linux-android" \
        "armv7-linux-androideabi armeabi-v7a armv7a-linux-androideabi" \
        "i686-linux-android x86 i686-linux-android"; do
        set -- $row
        target=$1 abi=$2 clang=$3
        if ! echo "$installed" | grep -qx "$target"; then
            echo "skipping $abi: rustup target add $target"
            continue
        fi
        env_target=$(echo "$target" | tr 'a-z-' 'A-Z_')
        # 16 KB page alignment: required for apps on Android 15+ devices with 16 KB pages.
        # NDK r28 defaults to it; the flag keeps older NDKs right too.
        (cd "$repo" && env \
            "CARGO_TARGET_${env_target}_LINKER=$bin/${clang}${api}-clang" \
            "CARGO_TARGET_${env_target}_RUSTFLAGS=-C link-arg=-Wl,-z,max-page-size=16384" \
            cargo build --locked --release -p genui-jni --target "$target")
        mkdir -p "$here/native/jniLibs/$abi"
        cp "$repo/target/$target/release/libgenui_jni.so" "$here/native/jniLibs/$abi/"
        echo "built native/jniLibs/$abi/libgenui_jni.so"
        built=$((built + 1))
    done
    if [ "$built" -eq 0 ]; then
        echo "no Android target installed" >&2
        exit 1
    fi
    ;;
*)
    echo "usage: $0 [host|android]" >&2
    exit 2
    ;;
esac
