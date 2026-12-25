#!/bin/sh
# Übersetzt das Programm, in dessen Ordner es aufgerufen wird, im Abbild aus bauen/Dockerfile.
# Welche glibc das Programm mindestens braucht, bestimmt allein dieses Abbild und nicht der Runner.
set -eu
docker build -q -t bauen-almalinux9 "$(dirname "$0")/bauen"
# rustup, cargo und der Zwischenspeicher sind die des Runners, deshalb derselbe Benutzer und dieselben Pfade
docker run --rm -u "$(id -u):$(id -g)" -v "$HOME:$HOME" -w "$PWD" -e HOME -e RUSTUP_HOME -e CARGO_HOME \
  -e PATH="${CARGO_HOME:-$HOME/.cargo}/bin:/usr/bin" -e CARGO_TERM_COLOR -e CARGO_INCREMENTAL \
  bauen-almalinux9 cargo build --workspace --release --locked
