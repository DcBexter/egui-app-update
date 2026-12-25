# Das Abbild, in dem linux-bauen.sh übersetzt. RHEL 9 hat unter den Systemen, für die es Pakete gibt, die älteste glibc (2.34).
# Bei 9 bleibt es: Mit 10 liefen die Programme nur noch auf Systemen ab glibc 2.39.
FROM almalinux:9@sha256:02df05719ef287ebd0df0a1eedb9172a00bd70703aed7b25660e426b8e0d6047
RUN dnf install -qy gcc gcc-c++ cmake make git perl-core
