#!/bin/sh
# Läuft als root in einem frischen Container, die Pakete liegen in /p: installieren, starten, entfernen,
# danach dasselbe Programm aus dem Archiv, dessen Bibliotheken noch vom Paket da sind.
# Danach das kleine Paket fürs Terminal (TERMINAL): ohne Fenster-Bibliotheken, startet mit --version, wird entfernt.
# Ohne GUI=ja (RHEL 10 hat kein Xvfb) startet das Programm nur im Terminal.
set -eux
if command -v apt-get; then
  export DEBIAN_FRONTEND=noninteractive
  apt-get update -q
  install='apt-get install -qy'
  remove='apt-get remove -qy'
  gui='xvfb xauth'
  ext=deb
elif command -v dnf; then
  install='dnf install -qy'
  # dnf würde die Bibliotheken mit entfernen, das Archiv braucht sie danach noch
  remove='rpm -e'
  gui='xorg-x11-server-Xvfb'
  ext=rpm
else
  # ohne Schrift startet kein Fenster, und das Abbild bringt keine mit
  install='zypper -nq install --recommends --allow-unsigned-rpm'
  remove='zypper -nq remove'
  gui='xvfb-run dejavu-fonts'
  ext=rpm
fi
$install tar gzip >/dev/null
# das große Paket und das kleine fürs Terminal liegen beide in /p, sie passen nicht zusammen
big='' small='' archiv=''
for file in /p/*."$ext"; do
  case $file in *-cli-*) small=$file ;; *) big=$file ;; esac
done
for file in /p/*.tar.gz; do
  case $file in *-cli-*) ;; *) archiv=$file ;; esac
done
if [ "${GUI:-}" = ja ]; then
  # 24 Bit: openSUSE nimmt sonst 8, damit findet das Programm keine Grafik
  # shellcheck disable=SC2086 # mehrere Pakete
  $install $gui >/dev/null
fi
show() { # $1 Programm, $2 Bild
  # shellcheck disable=SC2086 # mehrere Argumente
  xvfb-run -a -s '-screen 0 1280x1024x24' "$1" $ARGUMENTE --screenshot "$2"
  test -s "$2"
}
own() { if [ -f /packaging/pruefen.sh ]; then sh -eux /packaging/pruefen.sh "$1"; fi; }
$install "$big" >/dev/null
own installiert
if [ "${GUI:-}" = ja ]; then
  show "$PROGRAMM" /start/start.png
elif [ -n "${TERMINAL:-}" ]; then
  "$TERMINAL" --version
fi
# so aktualisieren sich die Programme selbst (crates/egui-app-update)
if command -v rpm; then rpm -U --oldpackage --replacepkgs --nosignature "$big"; fi
$remove "$PROGRAMM"
test -z "$(find /usr -name "$PROGRAMM*")"
own entfernt
mkdir /tmp/archiv
tar -xzf "$archiv" -C /tmp/archiv
if [ "${GUI:-}" = ja ]; then
  show "/tmp/archiv/bin/$PROGRAMM" /tmp/archiv.png
elif [ -n "${TERMINAL:-}" ]; then
  "/tmp/archiv/bin/$TERMINAL" --version
fi
if [ -n "${TERMINAL:-}" ]; then
  $install "$small" >/dev/null
  # kein Fenster: keine Bibliothek davon darf das Terminal-Programm verlangen
  if ldd "/usr/bin/$TERMINAL" | grep -E 'libX11|libxcb|libwayland|libxkbcommon|libEGL|libGL|libxcursor|libXi'; then
    echo 'Das Paket fürs Terminal verlangt eine Fenster-Bibliothek' >&2
    exit 1
  fi
  "/usr/bin/$TERMINAL" --version
  test "$(readlink "/usr/bin/$PROGRAMM")" = "$TERMINAL"
  $remove "$TERMINAL"
  test ! -e "/usr/bin/$TERMINAL"
fi
