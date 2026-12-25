#!/bin/sh
# sh ablauf/test_linux.sh unter Ubuntu mit docker, rpmbuild und Rust: baut ein Wegwerf-Programm wie rust-pakete.yml und
# probiert seine Pakete aus, einmal ohne und einmal mit eigenem Paket fürs Terminal.
set -eu
ablauf=$(realpath "$(dirname "$0")")
repo=$(dirname "$ablauf")
# unter HOME, denn nur das sieht das Abbild
ordner=$(mktemp -d "$HOME/test_linux.XXXXXX")
trap 'rm -rf "$ordner"' EXIT
cd "$ordner"

mkdir -p src/bin packaging
cp "$repo/rust-toolchain.toml" "$repo/Cargo.lock" "$repo/LICENSE" .
cp "$repo/packaging/icon.png" packaging/
echo '<svg xmlns="http://www.w3.org/2000/svg"/>' > packaging/icon.svg
printf '[Desktop Entry]\nType=Application\nName=Kleiner Test\nExec=kleiner-test\n' > packaging/kleiner-test.desktop
# schreibt nur auf, wann es läuft, das vergleicht pruefen.sh. Das % hätte in rpm eine eigene Bedeutung.
cat > packaging/entfernen.sh <<'ENTFERNEN'
echo "%{name}% $1" >> /tmp/entfernen
false
ENTFERNEN
cat > packaging/pruefen.sh <<'PRUEFEN'
gelaufen() { test "$(sort -u /tmp/entfernen)" = "$1"; }
case $1 in
installiert | gewechselt)
  test ! -e /tmp/entfernen
  # die weitere Datei des kleinen Pakets
  if [ "$TEIL" = klein ]; then test "$(stat -c '%u %a' /usr/share/kleiner-test-cli/zusatz.txt)" = '0 644'; fi
  ;;
entfernt)
  gelaufen '%{name}% entfernen'
  if command -v dpkg; then
    dpkg --purge kleiner-test kleiner-test-cli
    gelaufen '%{name}% entfernen
%{name}% vollstaendig'
  fi
  rm /tmp/entfernen
  ;;
esac
PRUEFEN
echo Zusatz > zusatz.txt
cat > Cargo.toml <<TOML
[package]
name = "kleiner-test"
description = "Only a test"
repository = "https://example.invalid"
version = "1.2.3"
edition = "2024"

[dependencies]
rust-bausteine = { path = "$repo/crates/rust-bausteine", features = ["update"] }
TOML
# Die Update-Funktion bringt C und Assembler mit (aws-lc-sys), das Abbild muss beides übersetzen und linken können.
cat > src/bin/kleiner-test-cli.rs <<'RUST'
use rust_bausteine::update::{self, Program};

fn main() {
    let program = Program {
        name: "Kleiner Test", about: "", repo: "https://github.com/x/x", version: "1.2.3", licence: "", exe: "", tar_gz: "", deb: "",
        rpm: "", licences: "", in_archive: "", packaged: "/usr/bin/kleiner-test-cli", companions: &[], start_args: &[],
        terminal: true, special: || None, translate: |text| text,
    };
    // die Adresse gibt es nicht: ohne Netz und mit Netz ein Fehler, aber kein Absturz
    println!("{:?}", update::download(&program, "https://example.invalid", 1).map(|data| data.len()));
}
RUST
# statt eines Fensters: schreibt wie die Programme nach --screenshot eine Datei
cat > src/main.rs <<'RUST'
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let at = args.iter().position(|arg| arg == "--screenshot").expect("--screenshot");
    std::fs::write(&args[at + 1], "Bild").unwrap();
}
RUST
# trägt das Programm in die kopierte Cargo.lock ein, sonst bleibt alles, wie es im Repo steht
cargo metadata --format-version 1 > /dev/null

export NAME='Kleiner Test' PROGRAMM=kleiner-test VERSION=1.2.3 DEB_RECOMMENDS=xdg-utils RPM_RECOMMENDS=xdg-utils
sh "$ablauf/linux-bauen.sh"
python3 "$ablauf/lizenzen.py" target/LIZENZEN.txt "$NAME"

for terminal in '' kleiner-test-cli; do
  rm -rf dist
  TERMINAL=$terminal TERMINAL_DATEIEN='zusatz.txt usr/share/kleiner-test-cli' sh "$ablauf/linux.sh"
  ls dist
  # ohne eigenes Paket fürs Terminal entstehen nur die drei Dateien, die es immer gab
  test "$(find dist -type f | wc -l)" = "$([ -z "$terminal" ] && echo 3 || echo 6)"
  # dort sucht die Update-Funktion das Programm, wenn sie das kleine Archiv lädt
  if [ -n "$terminal" ]; then tar -tzf dist/Kleiner-Test-cli-Linux-x86_64.tar.gz | grep -x "bin/$terminal"; fi
  for image in debian:12 almalinux:9; do
    IMAGE=$image TERMINAL=$terminal sh "$ablauf/linux-probe.sh"
  done
done
# ein anderer Name fürs Terminal: Das kleine Paket fände die Update-Funktion nicht
if TERMINAL=anders sh "$ablauf/linux.sh" >/dev/null; then exit 1; fi
