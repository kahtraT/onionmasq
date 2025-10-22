# Build a build-environment image in CI
# The output of this build ends up at containers.torproject.org/tpo/core/onionmasq
# This does not build the onionmasq project itself.

FROM containers.torproject.org/tpo/tpa/base-images/golang:trixie

ENV JAVA_HOME=/usr/lib/jvm/java-21-openjdk-amd64 \
    ANDROID_HOME="${PWD}/android-home" \
    ANDROID_COMPILE_SDK="36" \
    ANDROID_BUILD_TOOLS="35.0.0" \
    ANDROID_CLT="13114758" \
    ANDROID_CLT_SHA256="7ec965280a073311c339e571cd5de778b9975026cfcbe79f2b1cdcb1e15317ee" \
    ANDROID_NDK_VERSION="27.3.13750724" \
    ANDROID_NDK_SHA256="601246087a682d1944e1e16dd85bc6e49560fe8b6d61255be2829178c8ed15d9" \
    ANDROID_NDK_RELNAME="r27d"

# Computed NDK paths based on ANDROID_NDK_VERSION
ENV ANDROID_NDK_HOME="${ANDROID_HOME}/ndk/${ANDROID_NDK_VERSION}" \
    LLVM_PREBUILD="${ANDROID_NDK_VERSION}/toolchains/llvm/prebuilt/linux-x86_64/bin"
ENV ANDROID_NDK="${ANDROID_NDK_HOME}"
# ensure GL compatibility
ENV ANDROID_EMULATOR_USE_SYSTEM_LIBS=1

# Search paths
ENV PATH="/root/.cargo/bin:/usr/local/go/bin:${JAVA_HOME}/bin:${ANDROID_NDK}:${ANDROID_HOME}/cmdline-tools/cmdline-tools/bin/:${PATH}"

# Workaround for a dpkg configuration failure (openjdk-17-jre-headless without manpage directory)
RUN mkdir -p /usr/share/man/man1

# Install remaining package dependencies
RUN DEBIAN_FRONTEND=noninteractive apt-get -qy update && apt-get -yq install \
    apt-utils bash unzip curl git pkg-config coturn uuid dnsmasq iproute2 dnsutils tor \
    build-essential openjdk-21-jdk cmake \
    lib32stdc++6 lib32z1 libssl-dev libclang-dev gcc-multilib \
    mesa-utils \
    openjdk-21-jre-headless \
    python3 python3-pip && \
  apt-get clean && rm -rf /var/lib/apt/lists/*

# Get Rust
RUN curl https://sh.rustup.rs -sSf | bash -s -- -y

RUN rustup install "stable" \
    && rustup default stable \
    && rustup target add armv7-linux-androideabi aarch64-linux-android i686-linux-android x86_64-linux-android \
    && rustup component add llvm-tools \
    && rustup show

# Get Android ndk
RUN install -d $ANDROID_HOME \
    && cd $ANDROID_HOME \
    && curl -s --output ndk.zip https://dl.google.com/android/repository/android-ndk-${ANDROID_NDK_RELNAME}-linux.zip \
    && echo "${ANDROID_NDK_SHA256} ndk.zip" | sha256sum --strict -c - \
    && unzip -qq -d ndk ndk.zip \
    && rm -f ndk.zip \
    && mv ndk/android-ndk-${ANDROID_NDK_RELNAME}/ ndk/${ANDROID_NDK_VERSION}/ \
    && cd ..

# Get Android sdk
RUN curl -s --output ${ANDROID_HOME}/cmdline-tools.zip https://dl.google.com/android/repository/commandlinetools-linux-${ANDROID_CLT_TOOLS}_latest.zip \
    && cd $ANDROID_HOME \
    && echo "${ANDROID_CLT_SHA256} cmdline-tools.zip" | sha256sum --strict -c - \
    && unzip -qq -d cmdline-tools cmdline-tools.zip \
    && rm -f cmdline-tools.zip \
    && cd ..

# Accepting licences before using sdkmanager
RUN yes | ${ANDROID_HOME}/cmdline-tools/bin/sdkmanager --sdk_root=${ANDROID_HOME} --licenses \
    && ${ANDROID_HOME}/cmdline-tools/bin/sdkmanager --sdk_root=${ANDROID_HOME} "platforms;android-${ANDROID_COMPILE_SDK}" \
    && ${ANDROID_HOME}/cmdline-tools/bin/sdkmanager --sdk_root=${ANDROID_HOME} "platform-tools" \
    && ${ANDROID_HOME}/cmdline-tools/bin/sdkmanager --sdk_root=${ANDROID_HOME} "build-tools;${ANDROID_BUILD_TOOLS}" \
    && ${ANDROID_HOME}/cmdline-tools/bin/sdkmanager --sdk_root=${ANDROID_HOME} "emulator" \
    && ${ANDROID_HOME}/cmdline-tools/bin/sdkmanager --sdk_root=${ANDROID_HOME} "system-images;android-${ANDROID_COMPILE_SDK};google_apis;x86_64"

# Create Emulator
RUN echo no | ${ANDROID_HOME}/cmdline-tools/bin/avdmanager create avd --force --name "testApi${ANDROID_COMPILE_SDK}" --abi google_apis/x86_64 --package "system-images;android-${ANDROID_COMPILE_SDK};google_apis;x86_64"

RUN cargo install cargo-ndk --version 3.4.0

# Install bindgen-cli
RUN /usr/bin/cargo install bindgen-cli --version 0.71.1

# Install grcov
RUN /usr/bin/cargo install grcov --version 0.10.0

# Install python dependencies
RUN /usr/bin/python3 -m pip install --break-system-packages beautifulsoup4
RUN /usr/bin/python3 -m pip install --break-system-packages git+https://gitlab.torproject.org/tpo/core/chutney.git
