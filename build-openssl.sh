#!/bin/bash

OPENSSL_VERSION=1.1.1n

API_LEVEL=21
EXPECTED_NDK_VERSION="20.1.5948944"
ROOT_DIR=`pwd`
OUT_DIR=$ROOT_DIR/external/openssl/out
BUILD_DIR=$ROOT_DIR/external/openssl/build/android
KERNEL="$(uname -s | tr '[:upper:]' '[:lower:]')"

if [[ -z $1 ]]; then
    BUILD_TARGETS="armeabi-v7a arm64-v8a x86 x86_64"
else
    BUILD_TARGETS=$1
fi

if [[ -z ${ANDROID_NDK} ]]; then
    echo "Error: Please set ANDROID_NDK environment variable"
    exit 1
fi

if [[ ! "${ANDROID_NDK##*/}" == $EXPECTED_NDK_VERSION ]]; then
    echo "Error: Please set ANDROID_NDK to the NDK file path of version $EXPECTED_NDK_VERSION"
    exit 1
fi

echo "creating openssl libs"
echo "specified targets: $BUILD_TARGETS"

cd  $ROOT_DIR/external/openssl
##### remove output-directory #####
rm -rf $OUT_DIR

##### export ndk directory. Required by openssl-build-scripts #####
export ANDROID_NDK

##### build-function #####
build_openssl() {
    TOOLCHAIN=$ANDROID_NDK/toolchains/llvm/prebuilt/$KERNEL-x86_64
    export PATH=$TOOLCHAIN/$TRIBLE/bin:$TOOLCHAIN/bin:"$PATH"
    make clean
    ./Configure $SSL_TARGET $OPTIONS -fuse-ld="$TOOLCHAIN/$TRIBLE/bin/ld" && \
    make && \
    make install DESTDIR=$DESTDIR || exit 128
}

##### set variables according to build-tagret #####
for build_target in $BUILD_TARGETS
do
    case $build_target in
    armeabi)
        TRIBLE="arm-linux-androideabi"
        TC_NAME="arm-linux-androideabi-4.9"
        OPTIONS="--target=armv5te-linux-androideabi -mthumb -fPIC -latomic -D__ANDROID_API__=$API_LEVEL"
        DESTDIR="$BUILD_DIR/armeabi"
        SSL_TARGET="android-arm"
    ;;
    armeabi-v7a)
        TRIBLE="arm-linux-androideabi"
        TC_NAME="arm-linux-androideabi-4.9"
        OPTIONS="--target=armv7a-linux-androideabi -Wl,--fix-cortex-a8 -fPIC -D__ANDROID_API__=$API_LEVEL"
        DESTDIR="$BUILD_DIR/armeabi-v7a"
        SSL_TARGET="android-arm"
    ;;
    x86)
        TRIBLE="i686-linux-android"
        TC_NAME="x86-4.9"
        OPTIONS="-fPIC -D__ANDROID_API__=${API_LEVEL}"
        DESTDIR="$BUILD_DIR/x86"
        SSL_TARGET="android-x86"
    ;;
    x86_64)
        TRIBLE="x86_64-linux-android"
        TC_NAME="x86_64-4.9"
        OPTIONS="-fPIC -D__ANDROID_API__=${API_LEVEL}"
        DESTDIR="$BUILD_DIR/x86_64"
        SSL_TARGET="android-x86_64"
    ;;
    arm64-v8a)
        TRIBLE="aarch64-linux-android"
        TC_NAME="aarch64-linux-android-4.9"
        OPTIONS="-fPIC -D__ANDROID_API__=${API_LEVEL}"
        DESTDIR="$BUILD_DIR/arm64-v8a"
        SSL_TARGET="android-arm64"
    ;;
    esac

    rm -rf $DESTDIR
    build_openssl

#### copy libraries and includes to output-directory #####
    mkdir -p $OUT_DIR/inc/$build_target
    cp -R $DESTDIR/usr/local/include/* $OUT_DIR/inc/$build_target
    mkdir -p $OUT_DIR/lib/$build_target
    cp -R $DESTDIR/usr/local/lib/*.so.1.1 $OUT_DIR/lib/$build_target
    find $OUT_DIR/lib/$build_target/. -type f -exec bash -c 'mv "$0" "${0%\.so.1.1}.so"' {} \;
done
