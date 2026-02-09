#!/bin/sh
#
# Installs Rust cross-compilation toolchains for all supported architectures.
#
set -e
ONIONMASQ_MSRV="1.87.0"
TARGETS="armv7-linux-androideabi aarch64-linux-android i686-linux-android x86_64-linux-android"
rustup install $ONIONMASQ_MSRV
rustup target add $TARGETS
rustup default $ONIONMASQ_MSRV

# needed tool and the version is what we're using in CI and matches well with the current supply chain of deps
cargo install bindgen-cli --version 0.71.1
