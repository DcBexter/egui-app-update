#!/bin/sh
# Baut .deb, .rpm und .tar.gz aus target/release und target/LIZENZEN.txt (lizenzen.py) nach dist.
# Läuft im Ordner des Programms und bekommt alles über Variablen, siehe die Eingaben von rust-pakete.yml:
#   NAME PROGRAMM VERSION DEB_RECOMMENDS RPM_RECOMMENDS, wahlweise DATEI SECTION DATEIEN
# Beschreibung und Adresse kommen aus Cargo.toml.
set -eu
: "${NAME:?}" "${PROGRAMM:?}" "${VERSION:?}" "${DEB_RECOMMENDS:?}" "${RPM_RECOMMENDS:?}"
datei=${DATEI:-$(echo "$NAME" | tr ' ' -)}-Linux
feld() { sed -n "s/^$1 = \"\(.*\)\"/\1/p" Cargo.toml | head -1; }
summary=$(feld description)
url=$(feld repository)
: "${summary:?description fehlt in Cargo.toml}" "${url:?repository fehlt in Cargo.toml}"
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
chmod 755 "$root"

install -Dm755 "target/release/$PROGRAMM" "$root/usr/bin/$PROGRAMM"
echo "${DATEIEN:-}" | while read -r from to; do
  if [ -n "$from" ]; then
    case $to in */bin | */bin/) mode=755 ;; *) mode=644 ;; esac
    install -Dm$mode "$from" "$root/$to/$(basename "$from")"
  fi
done
install -Dm644 packaging/icon.png "$root/usr/share/icons/hicolor/256x256/apps/$PROGRAMM.png"
install -Dm644 packaging/icon.svg "$root/usr/share/icons/hicolor/scalable/apps/$PROGRAMM.svg"
install -Dm644 "packaging/$PROGRAMM.desktop" "$root/usr/share/applications/$PROGRAMM.desktop"
install -Dm644 LICENSE "$root/usr/share/doc/$PROGRAMM/copyright"
install -Dm644 target/LIZENZEN.txt "$root/usr/share/doc/$PROGRAMM/LIZENZEN.txt"
# die jüngste Fassung der C-Bibliothek, die eine der Dateien verlangt
glibc=$(find "$root/usr" \( -path '*/bin/*' -o -name '*.so' \) -type f -exec objdump -T {} + |
  sed -n 's/.*GLIBC_\([0-9.]*\)).*/\1/p' | sort -Vu | tail -1)
echo "glibc ${glibc:?}"
mkdir -p dist
# shellcheck disable=SC2046 # bin, share und je nach Programm lib
tar -C "$root/usr" --owner=0 --group=0 -czf "dist/$datei-x86_64.tar.gz" $(ls "$root/usr")

# Fenster- und Grafikbibliotheken lädt das Programm erst beim Start, ldd zeigt sie nicht.
mkdir "$root/DEBIAN"
cat > "$root/DEBIAN/control" <<CONTROL
Package: $PROGRAMM
Version: $VERSION
Architecture: amd64
Maintainer: DcBexter <2346602+DcBexter@users.noreply.github.com>
Section: ${SECTION:-utils}
Priority: optional
Homepage: $url
Installed-Size: $(du -sk "$root/usr" | cut -f1)
Depends: libc6 (>= $glibc), libgcc-s1, libwayland-client0, libwayland-cursor0, libwayland-egl1, libxkbcommon0, libxkbcommon-x11-0, libx11-6, libx11-xcb1, libxcursor1, libxi6, libegl1, libvulkan1
Recommends: $DEB_RECOMMENDS
Description: $summary
CONTROL
dpkg-deb --root-owner-group --build "$root" "dist/$datei-amd64.deb"

# Fedora, openSUSE und Verwandte. Namen von Bibliotheken statt Paketen: die heißen überall gleich.
rm -r "$root/DEBIAN"
spec="$root/$PROGRAMM.spec"
cat > "$spec" <<SPEC
Name: $PROGRAMM
Version: $VERSION
Release: 1
Summary: $summary
License: MIT
URL: $url
Requires: libwayland-client.so.0()(64bit), libwayland-cursor.so.0()(64bit), libwayland-egl.so.1()(64bit)
Requires: libxkbcommon.so.0()(64bit), libxkbcommon-x11.so.0()(64bit), libX11.so.6()(64bit), libX11-xcb.so.1()(64bit)
Requires: libXcursor.so.1()(64bit), libXi.so.6()(64bit), libEGL.so.1()(64bit), libvulkan.so.1()(64bit)
Recommends: $RPM_RECOMMENDS
%description
$summary
%install
cp -a $root/usr %{buildroot}/
%files
$(cd "$root" && find usr -type d -path "*/$PROGRAMM*" | sed 's|^|%dir /|')
$(cd "$root" && find usr -type f ! -path 'usr/share/doc/*' | sed 's|^|/|')
%license /usr/share/doc/$PROGRAMM/copyright
%doc /usr/share/doc/$PROGRAMM/LIZENZEN.txt
SPEC
rpmbuild -bb --quiet --target x86_64 --define "_topdir $root/top" \
  --define "_rpmdir $root/out" --define "_rpmfilename $datei-x86_64.rpm" \
  --define "__os_install_post %{nil}" --define "_build_id_links none" "$spec"
cp "$root/out/$datei-x86_64.rpm" dist/
