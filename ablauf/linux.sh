#!/bin/sh
# Baut .deb, .rpm und .tar.gz aus target/release und target/LIZENZEN.txt (lizenzen.py) nach dist.
# Mit TERMINAL kommen dieselben drei noch einmal nur mit dem Programm fürs Terminal dazu, ohne Fenster-Bibliotheken, für Server.
# Läuft im Ordner des Programms und bekommt alles über Variablen, siehe die Eingaben von rust-pakete.yml:
#   NAME PROGRAMM VERSION DEB_RECOMMENDS RPM_RECOMMENDS, wahlweise DATEI SECTION DATEIEN TERMINAL TERMINAL_DATEIEN
# Beschreibung und Adresse kommen aus Cargo.toml. packaging/entfernen.sh läuft beim Entfernen, siehe README.md daneben.
set -eu
: "${NAME:?}" "${PROGRAMM:?}" "${VERSION:?}" "${DEB_RECOMMENDS:?}" "${RPM_RECOMMENDS:?}"
# unter diesem Namen sucht die Update-Funktion das kleine Paket (crates/egui-app-update)
if [ "${TERMINAL:-$PROGRAMM-cli}" != "$PROGRAMM-cli" ]; then
  echo "::error::terminal muss $PROGRAMM-cli heißen, nicht $TERMINAL"
  exit 1
fi
datei=${DATEI:-$(echo "$NAME" | tr ' ' -)}
feld() { sed -n "s/^$1 = \"\(.*\)\"/\1/p" Cargo.toml | head -1; }
summary=$(feld description)
url=$(feld repository)
: "${summary:?description fehlt in Cargo.toml}" "${url:?repository fehlt in Cargo.toml}"
temp=$(mktemp -d)
trap 'rm -rf "$temp"' EXIT
mkdir -p dist

# Legt weitere Dateien nach $root. $1: je Zeile „Quelle Zielordner“
dateien() {
  echo "$1" | while read -r from to; do
    if [ -n "$from" ]; then
      case $to in */bin | */bin/) mode=755 ;; *) mode=644 ;; esac
      install -Dm$mode "$from" "$root/$to/$(basename "$from")"
    fi
  done
}

# packaging/entfernen.sh als Skript eines Pakets. Schlägt es fehl, lässt sich das Paket trotzdem entfernen.
# $1 Bedingung, $2 das Wort, das entfernen.sh bekommt
skript() {
  cat <<SKRIPT
#!/bin/sh
$1 || exit 0
set -- $2
(
$(cat packaging/entfernen.sh)
) || true
SKRIPT
}

# Packt $root/usr als .deb, .rpm und .tar.gz.
# $1 Name des Pakets, $2 Anfang der Dateinamen, $3 weitere Abhängigkeiten im .deb, $4 weitere Felder im .deb, $5 im .rpm
packen() {
  install -Dm644 LICENSE "$root/usr/share/doc/$1/copyright"
  install -Dm644 target/LIZENZEN.txt "$root/usr/share/doc/$1/LIZENZEN.txt"
  # die jüngste Fassung der C-Bibliothek, die eine der Dateien verlangt
  glibc=$(find "$root/usr" \( -path '*/bin/*' -o -name '*.so' \) -type f -exec objdump -T {} + |
    sed -n 's/.*GLIBC_\([0-9.]*\)).*/\1/p' | sort -Vu | tail -1)
  echo "$1: glibc ${glibc:?}"
  # shellcheck disable=SC2046 # bin, share und je nach Programm lib
  tar -C "$root/usr" --owner=0 --group=0 -czf "dist/$2-x86_64.tar.gz" $(ls "$root/usr")

  mkdir "$root/DEBIAN"
  cat > "$root/DEBIAN/control" <<CONTROL
Package: $1
Version: $VERSION
Architecture: amd64
Maintainer: DcBexter <2346602+DcBexter@users.noreply.github.com>
Section: ${SECTION:-utils}
Priority: optional
Homepage: $url
Installed-Size: $(du -sk "$root/usr" | cut -f1)
Depends: libc6 (>= $glibc), libgcc-s1$3
$4
Description: $summary
CONTROL
  vorher=''
  if [ -f packaging/entfernen.sh ]; then
    # „remove in-favour“: Das andere der beiden Pakete tritt an die Stelle, dann bleibt alles.
    # shellcheck disable=SC2016 # erst im Paket
    skript '[ "$*" = remove ]' entfernen > "$root/DEBIAN/prerm"
    # Vom abgelösten Paket bleibt ein Eintrag. Wer ihn später löscht, meint nicht die Daten des anderen.
    skript "[ \"\$1\" = purge ] && [ ! -e /usr/bin/$PROGRAMM ]" vollstaendig > "$root/DEBIAN/postrm"
    chmod 755 "$root/DEBIAN/prerm" "$root/DEBIAN/postrm"
    # 0: keine Aktualisierung. Löst das große das kleine ab, liegt es schon da, und der kurze Befehl ist kein Link mehr.
    # shellcheck disable=SC2016 # erst im Paket
    wenn='[ "$1" = 0 ]'
    if [ "$1" != "$PROGRAMM" ]; then wenn="$wenn && [ -L /usr/bin/$PROGRAMM ]"; fi
    vorher="%preun
$(skript "$wenn" entfernen | sed 's/%/%%/g')"
  fi
  dpkg-deb --root-owner-group --build "$root" "dist/$2-amd64.deb"

  # Fedora, openSUSE und Verwandte. Was die Programme beim Linken verlangen, trägt rpmbuild selbst ein.
  cat > "$temp/$1.spec" <<SPEC
Name: $1
Version: $VERSION
Release: 1
Summary: $summary
License: MIT
URL: $url
$5
%description
$summary
%install
cp -a $root/usr %{buildroot}/
$vorher
%files
$(cd "$root" && find usr -type d -path "*/$1*" | sed 's|^|%dir /|')
$(cd "$root" && find usr ! -type d ! -path 'usr/share/doc/*' | sed 's|^|/|')
%license /usr/share/doc/$1/copyright
%doc /usr/share/doc/$1/LIZENZEN.txt
SPEC
  rpmbuild -bb --quiet --target x86_64 --define "_topdir $temp/top" \
    --define "_rpmdir $PWD/dist" --define "_rpmfilename $2-x86_64.rpm" \
    --define "__os_install_post %{nil}" --define "_build_id_links none" "$temp/$1.spec"
}

root=$temp/gross
install -Dm755 "target/release/$PROGRAMM" "$root/usr/bin/$PROGRAMM"
if [ -n "${TERMINAL:-}" ]; then install -Dm755 "target/release/$TERMINAL" "$root/usr/bin/$TERMINAL"; fi
dateien "${DATEIEN:-}"
install -Dm644 packaging/icon.png "$root/usr/share/icons/hicolor/256x256/apps/$PROGRAMM.png"
install -Dm644 packaging/icon.svg "$root/usr/share/icons/hicolor/scalable/apps/$PROGRAMM.svg"
install -Dm644 "packaging/$PROGRAMM.desktop" "$root/usr/share/applications/$PROGRAMM.desktop"
# Fenster- und Grafikbibliotheken lädt das Programm erst beim Start, beim Linken sieht sie keiner.
deb_fenster=', libwayland-client0, libwayland-cursor0, libwayland-egl1, libxkbcommon0, libxkbcommon-x11-0, libx11-6, libx11-xcb1, libxcursor1, libxi6, libegl1'
deb="Recommends: $DEB_RECOMMENDS"
# Namen von Bibliotheken statt Paketen: die heißen überall gleich
rpm="Requires: libwayland-client.so.0()(64bit), libwayland-cursor.so.0()(64bit), libwayland-egl.so.1()(64bit)
Requires: libxkbcommon.so.0()(64bit), libxkbcommon-x11.so.0()(64bit), libX11.so.6()(64bit), libX11-xcb.so.1()(64bit)
Requires: libXcursor.so.1()(64bit), libXi.so.6()(64bit), libEGL.so.1()(64bit)
Recommends: $RPM_RECOMMENDS"
if [ -n "${TERMINAL:-}" ]; then
  # Das große Paket tritt an die Stelle des kleinen, denn es enthält alles daraus.
  deb="$deb
Conflicts: $TERMINAL
Replaces: $TERMINAL"
  # Obsoletes ohne Version, obwohl rpmbuild davor warnt: Das große löst jedes kleine ab, auch ein gleich altes oder neueres.
  rpm="$rpm
Obsoletes: $TERMINAL"
fi
packen "$PROGRAMM" "$datei-Linux" "$deb_fenster" "$deb" "$rpm"

if [ -n "${TERMINAL:-}" ]; then
  root=$temp/klein
  install -Dm755 "target/release/$TERMINAL" "$root/usr/bin/$TERMINAL"
  # der kurze Befehl
  ln -s "$TERMINAL" "$root/usr/bin/$PROGRAMM"
  dateien "${TERMINAL_DATEIEN:-}"
  # Umgekehrt ersetzt das kleine das große nicht: Sonst wäre das Fenster weg, ohne dass jemand gefragt wurde.
  packen "$TERMINAL" "$datei-cli-Linux" '' "Conflicts: $PROGRAMM" "Conflicts: $PROGRAMM"
fi
