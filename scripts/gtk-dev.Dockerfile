FROM ubuntu:26.04

# Reproducible GTK4/libadwaita build environment for `wrone-settings`.
# The host deliberately has no sudo and no GTK development headers; Docker is
# the supported way to compile the optional `gui` feature (W-022).
ENV DEBIAN_FRONTEND=noninteractive

RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      ca-certificates \
      dbus \
      fonts-dejavu-core \
      gcc \
      libadwaita-1-dev \
      libc6-dev \
      libgtk-4-dev \
      pkg-config \
      xvfb \
 && rm -rf /var/lib/apt/lists/*
