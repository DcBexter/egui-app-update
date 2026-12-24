#!/bin/sh
# Läuft als root in einem frischen Container, die Pakete liegen in /p: installieren, starten, entfernen,
# danach dasselbe Programm aus dem Archiv, dessen Bibliotheken noch vom Paket da sind.
set -eux
if command -v apt-get; then
  export DEBIAN_FRONTEND=noninteractive
  apt-get update -q
  apt-get install -qy xvfb xauth /p/*.deb >/dev/null
  remove='apt-get remove -qy'
elif command -v dnf; then
  dnf install -qy xorg-x11-server-Xvfb tar gzip /p/*.rpm
  remove='dnf remove -qy --no-autoremove'
else
  # ohne Schrift startet kein Fenster, und das Abbild bringt keine mit
  zypper -nq install --recommends --allow-unsigned-rpm xvfb-run dejavu-fonts tar gzip /p/*.rpm
  remove='zypper -nq remove'
fi
show() { # $1 Programm, $2 Bild
  # 24 Bit: openSUSE nimmt sonst 8, damit findet das Programm keine Grafik
  # shellcheck disable=SC2086 # mehrere Argumente
  xvfb-run -a -s '-screen 0 1280x1024x24' "$1" $ARGUMENTE --screenshot "$2"
  test -s "$2"
}
own() { if [ -f /packaging/pruefen.sh ]; then sh -eux /packaging/pruefen.sh "$1"; fi; }
own installiert
show "$PROGRAMM" /start/start.png
# so aktualisieren sich die Programme selbst (crates/egui-app-update)
if command -v rpm; then rpm -U --oldpackage --replacepkgs --nosignature /p/*.rpm; fi
$remove "$PROGRAMM"
test -z "$(find /usr -name "$PROGRAMM*")"
own entfernt
mkdir /tmp/archiv
tar -xzf /p/*.tar.gz -C /tmp/archiv
show "/tmp/archiv/bin/$PROGRAMM" /tmp/archiv.png
