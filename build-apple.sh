#!/usr/bin/env sh

cbindgen --crate onionmasq-apple --lang c --output libonionmasq_apple.h

export MACOSX_DEPLOYMENT_TARGET=11.0

cargo build --package onionmasq-apple --target aarch64-apple-darwin
cargo build --package onionmasq-apple --target x86_64-apple-darwin

mkdir -p target/universal-macos/debug

lipo target/aarch64-apple-darwin/debug/libonionmasq_apple.a \
  target/x86_64-apple-darwin/debug/libonionmasq_apple.a \
  -create -output target/universal-macos/debug/libonionmasq_apple.macos.a

cargo build --package onionmasq-apple --target aarch64-apple-ios
cargo build --package onionmasq-apple --target aarch64-apple-ios-sim
cargo build --package onionmasq-apple --target x86_64-apple-ios

mkdir -p target/universal-ios/debug

lipo target/aarch64-apple-ios-sim/debug/libonionmasq_apple.a \
  target/x86_64-apple-ios/debug/libonionmasq_apple.a \
  -create -output target/universal-ios/debug/libonionmasq_apple.iossim.a
