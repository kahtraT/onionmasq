# Build a build-environment image which is used by CI, and optionally by developers.
# The output of this build ends up at "registry.0xacab.org/leap/tor/onionmasq".
# This does not build the onionmasq project itself.

FROM containers.torproject.org/tpo/tpa/base-images/golang:bookworm@sha256:e58e79d43ac986db83c518695dc2182098e5d7f1bc5d0135c41b135e8f871f08

ENV JAVA_HOME=/usr/lib/jvm/java-17-openjdk-amd64 \
    ANDROID_HOME="${PWD}/android-home" \
    ANDROID_COMPILE_SDK="34" \
    ANDROID_BUILD_TOOLS="34.0.0" \
    ANDROID_SDK_TOOLS="10406996" \
    ANDROID_NDK_VERSION="25.2.9519653" \
    ANDROID_NDK_SHA256="769ee342ea75f80619d985c2da990c48b3d8eaf45f48783a2d48870d04b46108" \
    ANDROID_CLT_SHA256="8919e8752979db73d8321e9babe2caedcc393750817c1a5f56c128ec442fb540" \
    ANDROID_NDK_RELNAME="r25c" \
    GOLANG_VERSION="1.21.1" \
    GOLANG_SHA256="b3075ae1ce5dab85f89bc7905d1632de23ca196bd8336afd93fa97434cfa55ae" \
    VENV_HOME="${PWD}/venv"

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
    build-essential openjdk-17-jdk cmake \
    lib32stdc++6 lib32z1 libssl-dev libclang-dev gcc-multilib \
    mesa-utils \
    openjdk-17-jre-headless \
    python3 python3-venv python3-pip && \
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
RUN curl -s --output ${ANDROID_HOME}/cmdline-tools.zip https://dl.google.com/android/repository/commandlinetools-linux-${ANDROID_SDK_TOOLS}_latest.zip \
    && cd $ANDROID_HOME \
    && echo "${ANDROID_CLT_SHA256} cmdline-tools.zip" | sha256sum --strict -c - \
    && unzip -qq -d cmdline-tools cmdline-tools.zip \
    && rm -f cmdline-tools.zip \
    && cd ..

# Accepting licences before using sdkmanager
RUN yes | sdkmanager --licenses \
    && sdkmanager --sdk_root=${ANDROID_HOME} "platforms;android-${ANDROID_COMPILE_SDK}" \
    && sdkmanager --sdk_root=${ANDROID_HOME} "platform-tools" \
    && sdkmanager --sdk_root=${ANDROID_HOME} "build-tools;${ANDROID_BUILD_TOOLS}" \
    && sdkmanager --sdk_root=${ANDROID_HOME} "emulator" \
    && sdkmanager --sdk_root=${ANDROID_HOME} "system-images;android-${ANDROID_COMPILE_SDK};google_apis;x86_64"

# Create Emulator
RUN echo no | avdmanager create avd --force --name "testApi${ANDROID_COMPILE_SDK}" --abi google_apis/x86_64 --package "system-images;android-${ANDROID_COMPILE_SDK};google_apis;x86_64"

# Install cargo-ndk
RUN cargo install cargo-ndk --version 2.12.6

# Install bindgen-cli
RUN cargo install bindgen-cli --version 0.71.1

# Install grcov
RUN cargo install grcov --version 0.9.1

# Create and enter virtual environment
RUN python3 -m venv ${VENV_HOME}
RUN bash -c "source ${VENV_HOME}/bin/activate && pip install beautifulsoup4 && pip install git+https://gitlab.torproject.org/tpo/core/chutney.git"