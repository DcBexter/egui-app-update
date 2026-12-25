#!/bin/sh
# Läuft als root in einem frischen Container, die Pakete liegen in /p. Ein Container prüft jeweils einen Teil:
#   TEIL=gross (Standard): das große Paket installieren, starten, entfernen, danach dasselbe Programm aus dem Archiv,
#                          dessen Bibliotheken noch vom Paket da sind.
#   TEIL=klein:            das Paket fürs Terminal (TERMINAL) in einem Container ohne das große Paket installieren,
#                          prüfen, dass es keine Fenster-Bibliothek verlangt, mit --help starten und entfernen.
#   TEIL=wechsel:          erst das große Paket, dann das fürs Terminal, mit dpkg/rpm und dem Paketverwalter.
#                          Danach gilt genau einer der beiden Zustände, kein halb installiertes System.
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
# Das große Paket und das kleine fürs Terminal liegen beide in /p. Ein Muster ohne Treffer bliebe als Wort stehen,
# daher nur vorhandene Dateien nehmen.
big='' small='' archiv=''
for file in /p/*."$ext"; do
  [ -f "$file" ] || continue
  case $file in *-cli-*) small=$file ;; *) big=$file ;; esac
done
for file in /p/*.tar.gz; do
  [ -f "$file" ] || continue
  case $file in *-cli-*) ;; *) archiv=$file ;; esac
done

if [ "${TEIL:-gross}" = klein ]; then
  test -n "$small" || { echo 'Kein Paket fürs Terminal in /p' >&2; exit 1; }
  $install "$small" >/dev/null
  # kein Fenster: keine Bibliothek davon darf das Terminal-Programm verlangen
  if ldd "/usr/bin/$TERMINAL" | grep -E 'libX11|libxcb|libwayland|libxkbcommon|libEGL|libGL|libxcursor|libXi'; then
    echo 'Das Paket fürs Terminal verlangt eine Fenster-Bibliothek' >&2
    exit 1
  fi
  "/usr/bin/$TERMINAL" --help
  test "$(readlink "/usr/bin/$PROGRAMM")" = "$TERMINAL"
  $remove "$TERMINAL"
  test ! -e "/usr/bin/$TERMINAL"
  test ! -e "/usr/bin/$PROGRAMM"
  exit 0
fi

if [ "${TEIL:-gross}" = wechsel ]; then
  # Wer das große Programm hat und das Paket fürs Terminal nimmt, darf danach nicht mit kaputtem System dastehen:
  # entweder ist das große Programm weg und das Terminal-Programm läuft, oder das große bleibt und das kleine fehlt.
  if [ -z "$big" ] || [ -z "$small" ]; then echo 'Pakete fehlen in /p' >&2; exit 1; fi
  installiert() { # $1 Paketname, Rückgabe 0 wenn installiert
    if command -v dpkg >/dev/null 2>&1; then
      dpkg -s "$1" 2>/dev/null | grep -q '^Status: install ok installed'
    else
      rpm -q "$1" >/dev/null 2>&1
    fi
  }
  $install "$big" >/dev/null
  test -x "/usr/bin/$PROGRAMM"
  # Direkt mit dpkg oder rpm darf das kleine Paket das große nicht stillschweigend überschreiben
  if command -v dpkg >/dev/null 2>&1; then low='dpkg -i'; else low='rpm -i'; fi
  if $low "$small" >/dev/null 2>&1; then
    echo "$low hat das Paket fürs Terminal neben dem großen installiert" >&2
    exit 1
  fi
  installiert "$PROGRAMM" || { echo 'Das große Programm fehlt nach dem Fehlversuch' >&2; exit 1; }
  test -x "/usr/bin/$PROGRAMM"
  # Über den Paketverwalter: apt entfernt das große dabei (Conflicts), dnf und zypper brechen ab. Beides ist gültig,
  # geprüft wird nur, dass danach genau einer der beiden Zustände gilt.
  if $install "$small" >/dev/null 2>&1; then
    if installiert "$PROGRAMM"; then
      echo 'Das große Programm blieb neben dem Paket fürs Terminal installiert' >&2
      exit 1
    fi
    installiert "$TERMINAL" || { echo 'Das Paket fürs Terminal fehlt nach dem Wechsel' >&2; exit 1; }
    "/usr/bin/$TERMINAL" --help
    test "$(readlink "/usr/bin/$PROGRAMM")" = "$TERMINAL"
    test ! -e "/usr/share/applications/$PROGRAMM.desktop"
    echo "Wechsel: das große Paket wurde entfernt, das Terminal-Programm läuft"
  else
    installiert "$PROGRAMM" || { echo 'Das große Programm fehlt nach abgelehntem Wechsel' >&2; exit 1; }
    test -x "/usr/bin/$PROGRAMM"
    echo 'Wechsel: der Paketverwalter hat abgebrochen, das große Programm läuft weiter'
  fi
  exit 0
fi

test -n "$big" || { echo 'Kein Paket des Programms in /p' >&2; exit 1; }
test -n "$archiv" || { echo 'Kein Archiv des Programms in /p' >&2; exit 1; }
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
  "$TERMINAL" --help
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
  "/tmp/archiv/bin/$TERMINAL" --help
fi
