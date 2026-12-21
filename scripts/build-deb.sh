#!/bin/sh
set -eu
umask 022

cd "$(dirname "$0")/.."

version=$(awk -F '"' '/^version = "/ { print $2; exit }' Cargo.toml)
architecture=$(dpkg --print-architecture)
target=$(rustc -vV | awk '/^host: / { print $2 }')

npm run ui:build
cargo build --locked --release --features custom-protocol --target "$target" --target-dir target

staging=$(mktemp -d)
trap 'rm -rf "$staging"' EXIT
trap 'exit 1' HUP INT TERM

package="$staging/debian/workbench"
launcher=io.github.ganauntaran3.Workbench.desktop
install -Dm755 "target/$target/release/workbench" "$package/usr/bin/workbench"
install -Dm644 "desktop/$launcher" "$package/usr/share/applications/$launcher"
install -Dm644 icons/128x128.png "$package/usr/share/icons/hicolor/128x128/apps/io.github.ganauntaran3.Workbench.png"
mkdir -p "$package/DEBIAN"

cat > "$staging/debian/control" <<'EOF'
Source: workbench
Section: utils
Priority: optional
Maintainer: Gana Untaran <ganauntaran3@users.noreply.github.com>

Package: workbench
Architecture: any
Description: Personal engineering dashboard
EOF

dependencies=$(
    cd "$staging"
    dpkg-shlibdeps -O -e debian/workbench/usr/bin/workbench
)

cat > "$package/DEBIAN/control" <<EOF
Package: workbench
Version: $version
Architecture: $architecture
Section: utils
Priority: optional
Maintainer: Gana Untaran <ganauntaran3@users.noreply.github.com>
Depends: ${dependencies#shlibs:Depends=}, xdg-utils
Description: Personal engineering dashboard
 A desktop app for your agenda, tasks, pull requests, and journal.
EOF

mkdir -p target/deb
dpkg-deb --root-owner-group --build "$package" "target/deb/workbench_${version}_${architecture}.deb"
