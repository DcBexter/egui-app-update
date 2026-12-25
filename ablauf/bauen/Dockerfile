# Abbild zum Bauen der Linux-Pakete. Die Version ist auf den Digest gepinnt, Renovate hebt ihn an (Dockerfile-Manager, Standard).
# glibc 2.34 ist die älteste, die RHEL 9 und 10 und alle neueren Systeme haben.
FROM almalinux:9@sha256:02df05719ef287ebd0df0a1eedb9172a00bd70703aed7b25660e426b8e0d6047
RUN dnf install -qy gcc gcc-c++ cmake make git perl-core && dnf clean all
