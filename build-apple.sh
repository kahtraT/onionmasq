#!/usr/bin/env sh

cbindgen --crate onionmasq-apple --lang c --output libonionmasq_apple.h

export MACOSX_DEPLOYMENT_TARGET=11.0

cargo build --package onionmasq-apple --target aarch64-apple-darwin
cargo build --package onionmasq-apple --target x86_64-apple-darwin

mkdir -p target/universal-macos/debug

lipo target/aarch64-apple-darwin/debug/libonionmasq_apple.a \
  target/x86_64-apple-darwin/debug/libonionmasq_apple.a \
  -create -output target/universal-macos/debug/libonionmasq_apple.macos.a

exit

# TODO: smoltcp.phy-raw_socket currently doesn't compile for iOS. See https://github.com/smoltcp-rs/smoltcp/issues/595

if [ "$(uname -p)" = "arm" ]; then
  SIM_TARGET=aarch64-apple-ios-sim
else
  SIM_TARGET=x86_64-apple-ios
fi

cargo build --package onionmasq-apple --target aarch64-apple-ios
cargo build --package onionmasq-apple --target $SIM_TARGET

mkdir -p target/universal-ios/debug

lipo target/aarch64-apple-ios/debug/libonionmasq_apple.a \
  target/$SIM_TARGET/debug/libonionmasq_apple.a \
  -create -output target/universal-ios/debug/libonionmasq_apple.ios.a
