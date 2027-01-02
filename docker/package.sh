#!/bin/bash
# SPDX-License-Identifier: Apache-2.0
# Run in the vanilla Compose service with the release engine mounted at /engine.
set -euo pipefail

version=${1:?expected a release version}
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
arch=$(dpkg --print-architecture)
if [[ "$arch" != "${2:?expected a Debian architecture}" || "$PG_MAJOR" != 19 ]]; then
    echo "Expected PostgreSQL 19 on $2, found PostgreSQL $PG_MAJOR on $arch" >&2
    exit 1
fi
case "$arch" in
    amd64) linux_arch=x86_64 ;;
    arm64) linux_arch=arm64 ;;
    *) echo "Unsupported architecture: $arch" >&2; exit 1 ;;
esac

# Use the same PGXS build and engine install as the regression suite.
export DESTDIR=/tmp/package
. "$KB_SRC/test/build.sh"
lib="$DESTDIR$(pg_config --pkglibdir)"
strip --strip-unneeded "$lib/pg_knowledge_base.so" "$lib/libkb_engine.so"

package=postgresql-19-pg-knowledge-base
install -Dm644 "$KB_SRC/README.md" "$DESTDIR/usr/share/doc/$package/README.md"
mkdir "$DESTDIR/DEBIAN"
cat > "$DESTDIR/DEBIAN/control" <<CONTROL
Package: $package
Version: $version-1
Architecture: $arch
Section: database
Priority: optional
Maintainer: pg_knowledge_base maintainers <igor-suhorukov@users.noreply.github.com>
Depends: postgresql-19, libc6 (>= 2.41), libgcc-s1, libssl3t64
Homepage: https://github.com/igor-suhorukov/pg_knowledge_base
Description: RDF storage and SPARQL queries for PostgreSQL 19
 Includes the PostgreSQL extension and its matching Oxigraph engine.
CONTROL

dpkg-deb --root-owner-group --build "$DESTDIR" "$KB_WORK/${package}_${version}-1_${arch}.deb"
tar --owner=0 --group=0 -C "$DESTDIR" -czf \
    "$KB_WORK/pg_knowledge_base-${version}-pg19-linux-${linux_arch}.tar.gz" usr
