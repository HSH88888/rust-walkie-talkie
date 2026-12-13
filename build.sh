#!/bin/sh
# Pure-Rust walkie-talkie: build both APKs without Gradle.
#
#   sh build.sh              # rust + java + APK for server and client
#   sh build.sh --no-rust    # reuse the .so files, rebuild the APK shell
#
# Toolchain: rustc aarch64-linux-android, Android SDK build-tools 34, JDK 17,
# NDK sysroot for libandroid/libaaudio/liblog.  No external crates anywhere.
set -eu

cd "$(dirname "$0")"
ROOT=$(pwd)

SDK=${ANDROID_SDK_ROOT:-/workspace/toolchain/android-sdk}
BT="$SDK/build-tools/34.0.0"
PLATFORM="$SDK/platforms/android-34/android.jar"
JDK=${JAVA_HOME:-/workspace/toolchain/jdk17}
CARGO_BIN=${CARGO_HOME:-/workspace/.cargo}/bin
NDK_LD="$SDK/ndk/aarch64-linux-android26-clang.sh"

VERSION=1.0.1
VCODE=2
KS=${KS:-/workspace/downloads/Walkie-signing-keystore.p12}
KS_PASS=${KS_PASS:-walkie2026}
KS_ALIAS=${KS_ALIAS:-walkie}

export PATH="$CARGO_BIN:$JDK/bin:$PATH"
export CARGO_HOME=${CARGO_HOME:-/workspace/.cargo}
export RUSTUP_HOME=${RUSTUP_HOME:-/workspace/.rustup}
export JAVA_HOME="$JDK"

BUILD=build
DIST=dist
rm -rf "$BUILD"
mkdir -p "$BUILD" "$DIST"

SO_SERVER=rust/target/aarch64-linux-android/release/libwalkie.so

if [ "${1:-}" != "--no-rust" ]; then
    echo "==> 1/5 Rust core + server/client libraries (arm64-v8a)"
    (
        cd rust
        CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$NDK_LD" \
        CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=/workspace/toolchain/cc-gnu.sh \
            cargo build --release --target aarch64-linux-android \
                -p walkie-app --no-default-features --features server
    )
    cp "$SO_SERVER" "$BUILD/libwalkie-server.so"
    (
        cd rust
        CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$NDK_LD" \
        CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=/workspace/toolchain/cc-gnu.sh \
            cargo build --release --target aarch64-linux-android \
                -p walkie-app --no-default-features --features client
    )
    cp "$SO_SERVER" "$BUILD/libwalkie-client.so"
else
    [ -f "$BUILD/libwalkie-server.so" ] || { echo "!! no cached .so"; exit 1; }
fi

build_one() {
    NAME=$1       # server | client
    PKG=$2        # com.hsh.walkie.server
    SO=$3
    OUT=$4

    echo "==> Java + APK for $NAME ($PKG)"
    rm -rf "$BUILD/$NAME"
    mkdir -p "$BUILD/$NAME/res" "$BUILD/$NAME/classes" "$BUILD/$NAME/dex"

    "$BT/aapt2" compile --dir "app/res-$NAME" -o "$BUILD/$NAME/res/resources.zip"
    "$BT/aapt2" link \
        -o "$BUILD/$NAME/base.apk" \
        -I "$PLATFORM" \
        --manifest "app/manifest-$NAME.xml" \
        -R "$BUILD/$NAME/res/resources.zip" \
        --java "$BUILD/$NAME/gen" \
        --min-sdk-version 26 \
        --target-sdk-version 34 \
        --version-code "$VCODE" \
        --version-name "$VERSION" \
        --auto-add-overlay

    "$JDK/bin/javac" -nowarn -source 8 -target 8 \
        -bootclasspath "$PLATFORM" -classpath "$PLATFORM" \
        -d "$BUILD/$NAME/classes" \
        app/java/com/hsh/walkie/MainActivity.java 2>"$BUILD/$NAME/javac.log" || {
            echo "!! javac failed"; grep -v '^Note:' "$BUILD/$NAME/javac.log" | head -20; exit 1; }

    find "$BUILD/$NAME/classes" -name '*.class' > "$BUILD/$NAME/classes.txt"
    "$BT/d8" --release --min-api 26 --lib "$PLATFORM" \
        --output "$BUILD/$NAME/dex" @"$BUILD/$NAME/classes.txt"

    python3 tools/pack_apk.py \
        "$BUILD/$NAME/base.apk" "$BUILD/$NAME/dex/classes.dex" "$SO" "$BUILD/$NAME/packed.apk"
    "$BT/zipalign" -f -p 4 "$BUILD/$NAME/packed.apk" "$BUILD/$NAME/aligned.apk"

    "$BT/apksigner" sign \
        --ks "$KS" --ks-pass "pass:$KS_PASS" --key-pass "pass:$KS_PASS" \
        --ks-key-alias "$KS_ALIAS" \
        --out "$DIST/$OUT" "$BUILD/$NAME/aligned.apk"
    "$BT/apksigner" verify --print-certs "$DIST/$OUT" | head -4
}

build_one server com.hsh.walkie.server "$BUILD/libwalkie-server.so" "WalkieServer-v$VERSION.apk"
build_one client com.hsh.walkie.client "$BUILD/libwalkie-client.so" "WalkieClient-v$VERSION.apk"

echo
for f in "$DIST"/Walkie*-v$VERSION.apk; do
    SZ=$(wc -c < "$f")
    echo "$(basename "$f")  ${SZ} bytes"
done
