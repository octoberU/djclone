# Builds and tests the game for Linux on any computer with Docker, see docs/linux.md.
FROM ubuntu:22.04
ENV DEBIAN_FRONTEND=noninteractive
# The last two lines are for `--capture` and for starting the game in `xvfb-run`.
RUN apt-get update && apt-get install -y --no-install-recommends \
  ca-certificates curl gcc git libasound2-dev libc6-dev pkg-config python3 xz-utils \
  fontconfig fonts-dejavu-core fonts-liberation mesa-vulkan-drivers \
  libx11-6 libx11-xcb1 libxcursor1 libxi6 libxkbcommon-x11-0 libxrandr2 xauth xvfb
RUN curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal -c clippy,rustfmt --default-toolchain 1.99.1
ENV PATH=/root/.cargo/bin:$PATH CARGO_TARGET_DIR=/target
WORKDIR /src
