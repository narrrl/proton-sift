# In-tree build, or pass --define 'prebuilt 1' after a locked release build.
%global debug_package %{nil}
%global _lto_cflags %{nil}
%{!?version: %global version 0.1.2}
%{!?package_release: %global package_release 1}
%{!?git_dir: %global git_dir %{getenv:PWD}}
%{!?binary: %global binary %{git_dir}/target/release/proton-sift}
Name: proton-sift
Version: %{version}
Release: %{package_release}%{?dist}
Summary: See what fills your Proton Drive and clean it up
License: MIT
URL: https://github.com/narrrl/proton-sift
ExclusiveArch: x86_64
BuildRequires: cargo
BuildRequires: rust >= 1.96
BuildRequires: gcc
BuildRequires: pkgconf-pkg-config
BuildRequires: dbus-devel
Requires: dbus-libs
Requires: polkit
Requires: fontconfig
Requires: libxkbcommon
Requires: libxkbcommon-x11
Requires: libX11
Requires: libXcursor
Requires: libXi
Requires: libXrandr
Requires: libwayland-client
Requires: libwayland-cursor
Requires: libwayland-egl
Requires: libglvnd-glx
Requires: libglvnd-egl
Requires: vulkan-loader
Requires: hicolor-icon-theme
Requires: xdg-utils
Requires: ca-certificates
Suggests: gnome-keyring

%description
Shows where the space in your Proton Drive went, finds big chunks and
duplicates, and cleans them up. Files are never downloaded.
Unofficial and not affiliated with Proton AG.

%prep
test -f "%{git_dir}/Cargo.toml"

%build
%if 0%{?prebuilt}
test -x "%{binary}"
%else
cd "%{git_dir}"
cargo build --release --locked -p sift-desktop --bin proton-sift
%endif

%install
bash "%{git_dir}/packaging/install.sh" "%{buildroot}" "%{binary}"

%files
/usr/bin/proton-sift
/usr/share/applications/io.narl.proton-sift.desktop
/usr/share/polkit-1/actions/io.narl.proton-sift.policy
/usr/share/icons/hicolor/scalable/apps/io.narl.proton-sift.svg
/usr/share/icons/hicolor/512x512/apps/io.narl.proton-sift.png
%license /usr/share/licenses/proton-sift/*
