#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 KHWLGH
# SPDX-License-Identifier: GPL-3.0-only
set -euo pipefail

resolve_path() {
    local dir base
    dir=$(dirname -- "$1")
    base=$(basename -- "$1")
    printf '%s/%s\n' "$(CDPATH= cd -- "$dir" >/dev/null && pwd -P)" "$base"
}

binary=$(resolve_path "$1")
mkdir -p -- "$2"
stage=$(CDPATH= cd -- "$2" >/dev/null && pwd -P)
version=$3
base="$stage/laPower_${version}_$4"
root="$stage/AppDir"
icon=io.github.khwlgh.lapower
install -Dm755 "$binary" "$root/usr/bin/lapower"
install -Dm644 app/icons/icon.png "$root/usr/share/icons/hicolor/512x512/apps/$icon.png"
install -Dm644 -t "$root/usr/share/doc/lapower" LICENSE LICENSE.LGPL-3.0 COPYRIGHT
mkdir -p "$root/usr/share/applications"
cat > "$root/usr/share/applications/$icon.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=laPower
Comment=USB power monitoring and USB-PD analysis
Exec=lapower
Icon=$icon
Terminal=false
Categories=Utility;Electronics;
StartupWMClass=$icon
EOF
desktop-file-validate "$root/usr/share/applications/$icon.desktop"

cd "$stage"
mkdir -p debian
cat > debian/control <<EOF
Source: lapower
Section: utils
Priority: optional
Maintainer: KHWLGH <KHWLGH@users.noreply.github.com>

Package: lapower
Architecture: amd64
Description: USB power monitoring and USB-PD analysis
EOF
depends=$(dpkg-shlibdeps -O -e"$root/usr/bin/lapower")
test -n "$depends"
mkdir -p "$root/DEBIAN"
cat > "$root/DEBIAN/control" <<EOF
Package: lapower
Version: $version
Section: utils
Priority: optional
Architecture: amd64
Depends: ${depends#shlibs:Depends=}, libvulkan1
Maintainer: KHWLGH <KHWLGH@users.noreply.github.com>
Homepage: https://github.com/KHWLGH/laPower
Description: USB power monitoring and USB-PD analysis
EOF
dpkg-deb --root-owner-group --build "$root" "$base.deb"
test "$(dpkg-deb -f "$base.deb" Version)" = "$version"
mv "$root/DEBIAN" "$stage/deb-metadata"

cat > lapower.spec <<EOF
Name: lapower
Version: $version
Release: 1
Summary: USB power monitoring and USB-PD analysis
License: GPL-3.0-only
URL: https://github.com/KHWLGH/laPower
Requires: vulkan-loader
%global debug_package %{nil}
%global __os_install_post %{nil}

%description
Desktop power meter and USB-PD protocol analyzer for WITRN and POWER-Z.

%install
mkdir -p "%{buildroot}"
cp -a "%{_topdir}/AppDir/usr" "%{buildroot}/"

%files
/usr/bin/lapower
/usr/share/applications/$icon.desktop
/usr/share/icons/hicolor/512x512/apps/$icon.png
/usr/share/doc/lapower
EOF
rpmbuild -bb --define "_topdir $stage" --define "_rpmfilename lapower.rpm" lapower.spec
mv RPMS/lapower.rpm "$base.rpm"
test "$(rpm -qp --queryformat '%{VERSION}' "$base.rpm")" = "$version"

ln -s usr/bin/lapower "$root/AppRun"
ln -s "usr/share/applications/$icon.desktop" "$root/$icon.desktop"
ln -s "usr/share/icons/hicolor/512x512/apps/$icon.png" "$root/$icon.png"
APPIMAGE_EXTRACT_AND_RUN=1 ARCH=x86_64 VERSION="$version" appimagetool "$root" "$base.AppImage"
"$base.AppImage" --appimage-extract usr/bin/lapower
cmp "$binary" squashfs-root/usr/bin/lapower
