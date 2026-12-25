#!/bin/sh
# Probiert die Pakete aus dist in Containern des Abbilds IMAGE aus. Jeder Teil bekommt einen frischen Container:
#   gross    das große Paket installieren, starten und entfernen, danach dasselbe Programm aus dem Archiv,
#            dessen Bibliotheken noch vom Paket da sind
#   klein    das Paket fürs Terminal: bringt keine Fenster-Bibliotheken mit, startet, lässt sich entfernen
#   wechsel  vom großen zum kleinen und zurück: Danach ist immer genau eines da, und es startet
# packaging/pruefen.sh läuft nach dem Installieren, nach dem Entfernen und wenn das große das kleine abgelöst hat, TEIL sagt ihm, wo es ist.
# Läuft im Ordner des Programms und braucht PROGRAMM, wahlweise ARGUMENTE und TERMINAL. Das Bild liegt danach in start.
set -eu
if [ -n "${IMAGE:-}" ]; then
  mkdir -p start
  for TEIL in gross ${TERMINAL:+klein wechsel}; do
    echo "::group::$IMAGE: $TEIL"
    docker run --rm -e TEIL="$TEIL" -e PROGRAMM -e ARGUMENTE -e TERMINAL -v "$PWD/dist:/p:ro" \
      -v "$PWD/packaging:/packaging:ro" -v "$PWD/start:/start" -v "$(realpath "$0"):/probe.sh:ro" "$IMAGE" sh /probe.sh
    echo '::endgroup::'
  done
  exit
fi

# ab hier als root im Container
set -x
if command -v apt-get; then
  export DEBIAN_FRONTEND=noninteractive
  apt-get update -q
  install='apt-get install -qy'
  remove='apt-get remove -qy'
  ext=deb
  bildschirm='xvfb xauth'
elif command -v dnf; then
  install='dnf install -qy'
  # dnf nähme die Bibliotheken mit, das Archiv braucht sie noch
  remove='rpm -e'
  ext=rpm
  bildschirm=xorg-x11-server-Xvfb
  # RHEL 10 hat kein Xvfb mehr, dort zeichnet Mutter in den Speicher
  if ! dnf -q list "$bildschirm"; then bildschirm='xwayland-run mutter'; fi
else
  install='zypper -nq install --recommends --allow-unsigned-rpm'
  remove='zypper -nq remove'
  ext=rpm
  # ohne Schrift startet kein Fenster, und das Abbild bringt keine mit
  bildschirm='xvfb-run dejavu-fonts'
fi
gross='' klein='' archiv=''
for datei in /p/*; do
  case ${TERMINAL:+terminal}$datei in
    terminal*-cli-Linux-*."$ext") klein=$datei ;;
    terminal*-cli-Linux-*) ;;
    *."$ext") gross=$datei ;;
    *.tar.gz) archiv=$datei ;;
  esac
done

test -n "$gross"
test -n "$archiv"

show() { # $1 Programm, $2 Bild
  rm -f "$2"
  if command -v xvfb-run; then
    # 24 Bit: openSUSE nimmt sonst 8, damit findet das Programm keine Grafik
    # shellcheck disable=SC2086 # mehrere Argumente
    xvfb-run -a -s '-screen 0 1280x1024x24' "$1" ${ARGUMENTE:-} --screenshot "$2"
  else
    # shellcheck disable=SC2086
    xwfb-run -c mutter -- "$1" ${ARGUMENTE:-} --screenshot "$2"
  fi
  test -s "$2"
}
own() { if [ -f /packaging/pruefen.sh ]; then sh -eux /packaging/pruefen.sh "$1"; fi; }
da() { if [ $ext = deb ]; then dpkg -s "$1" | grep -x 'Status: install ok installed'; else rpm -q "$1"; fi; }
nur() { # Paket $1 ist da und startet, Paket $2 ist weg
  da "$1"
  if da "$2"; then exit 1; fi
  "$TERMINAL" --help >/dev/null
  if [ "$1" = "$PROGRAMM" ]; then show "$PROGRAMM" /tmp/bild.png; else "$PROGRAMM" --help >/dev/null; fi
}
gewechselt() { # das große hat das kleine abgelöst: wie nur, und was packaging/entfernen.sh wegnähme, ist noch da
  nur "$1" "$2"
  # der Rest, der vom abgelösten Paket in der Liste steht
  if [ $ext = deb ]; then dpkg --purge "$2"; fi
  own gewechselt
}
scheitert() { # der Befehl darf nicht gehen, und zwar weil sich die beiden Pakete ausschließen
  if "$@" >/tmp/ausgabe 2>&1; then cat /tmp/ausgabe; exit 1; fi
  cat /tmp/ausgabe
  grep -iE 'conflict|obsolete' /tmp/ausgabe
}

case $TEIL in
gross)
  # shellcheck disable=SC2086 # mehrere Pakete
  $install tar gzip $bildschirm "$gross" >/dev/null
  own installiert
  show "$PROGRAMM" /start/start.png
  # so aktualisieren sich die Programme selbst (crates/egui-app-update)
  if [ $ext = rpm ]; then rpm -U --oldpackage --replacepkgs --nosignature "$gross"; fi
  $remove "$PROGRAMM"
  test -z "$(find /usr -name "$PROGRAMM*")"
  own entfernt
  mkdir /tmp/archiv
  tar -xzf "$archiv" -C /tmp/archiv
  show "/tmp/archiv/bin/$PROGRAMM" /tmp/archiv.png
  ;;
klein)
  $install "$klein" >/dev/null
  "$TERMINAL" --help >/dev/null
  # der kurze Befehl
  "$PROGRAMM" --help >/dev/null
  # daran erkennt die Update-Funktion, dass sie wieder das kleine Paket laden muss (crates/egui-app-update)
  if [ $ext = deb ]; then
    dpkg-query -S "/usr/bin/$TERMINAL" | grep "^$TERMINAL:"
  else
    test "$(rpm -qf --queryformat '%{NAME}' "/usr/bin/$TERMINAL")" = "$TERMINAL"
  fi
  # Fenster-Bibliotheken: weder gelinkt noch als Abhängigkeit mitgekommen
  if { ldd "/usr/bin/$TERMINAL"; ldconfig -p; } | grep -E 'libX|libxcb|libxkb|libwayland|libEGL|libGL'; then exit 1; fi
  # erst danach: pruefen.sh darf selbst etwas installieren
  own installiert
  $remove "$TERMINAL"
  test -z "$(find /usr -name "$PROGRAMM*")"
  own entfernt
  ;;
wechsel)
  # shellcheck disable=SC2086
  $install $bildschirm "$gross" >/dev/null
  nur "$PROGRAMM" "$TERMINAL"
  own installiert
  if [ $ext = deb ]; then
    scheitert dpkg -i "$klein"
  else
    scheitert rpm -i --nosignature "$klein"
    scheitert rpm -U --nosignature "$klein"
    # shellcheck disable=SC2086 # Befehl mit Argumenten
    scheitert $install "$klein"
  fi
  nur "$PROGRAMM" "$TERMINAL"
  $remove "$PROGRAMM"
  own entfernt
  if [ $ext = deb ]; then dpkg -i "$klein"; else rpm -i --nosignature "$klein"; fi
  nur "$TERMINAL" "$PROGRAMM"
  own installiert
  if [ $ext = deb ]; then
    dpkg -i "$gross"
    gewechselt "$PROGRAMM" "$TERMINAL"
    # apt entfernt das andere dafür zuerst wie jedes Paket, entfernen.sh läuft also. Beim großen fragt es vorher.
    $install "$klein" >/dev/null
    nur "$TERMINAL" "$PROGRAMM"
    $remove "$TERMINAL"
  else
    # nur -U beachtet Obsoletes
    scheitert rpm -i --nosignature "$gross"
    nur "$TERMINAL" "$PROGRAMM"
    rpm -U --nosignature "$gross"
    gewechselt "$PROGRAMM" "$TERMINAL"
    $remove "$PROGRAMM"
  fi
  own entfernt
  $install "$klein" >/dev/null
  nur "$TERMINAL" "$PROGRAMM"
  own installiert
  $install "$gross" >/dev/null
  if [ $ext = deb ]; then nur "$PROGRAMM" "$TERMINAL"; else gewechselt "$PROGRAMM" "$TERMINAL"; fi
  ;;
esac
