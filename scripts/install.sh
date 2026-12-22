#!/usr/bin/env bash
set -euo pipefail

repo=vincentm65/bone
name=bone
dir="$HOME/.local/bin"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
version=latest
source=
link=0
desktop=1
tui_only=0

usage() {
  cat <<'EOF'
Install bone, or update it by running this again.

  curl -fsSL https://raw.githubusercontent.com/vincentm65/bone/main/scripts/install.sh | bash
  curl -fsSL https://raw.githubusercontent.com/vincentm65/bone/main/scripts/install.sh | bash -s -- --source

It downloads the newest release for this machine. Run from a git checkout
(scripts/install.sh), it builds that checkout instead.

  --version V   install release V instead of the newest
  --source      build from source: this checkout, or a clone it keeps in
                ~/.local/share/bone/src
  --tui-only    with --source: leave out the desktop app (no window-system
                libraries needed)
  --link        with --source: symlink to target/release instead of copying
  --name N      install as N instead of bone
  --dir D       install into D instead of ~/.local/bin
  --no-desktop  do not add Bone to the app menu (Applications on macOS)
EOF
}

while [ $# -gt 0 ]; do
  case "$1" in
    --version) version="${2#v}"; source=${source:-0}; shift 2 ;;
    --source) source=1; shift ;;
    --tui-only) tui_only=1; shift ;;
    --link) link=1; shift ;;
    --name) name="$2"; shift 2 ;;
    --dir) dir="$2"; shift 2 ;;
    --no-desktop) desktop=0; shift ;;
    -h|--help) usage; exit 0 ;;
    *) echo "unknown option: $1" >&2; exit 2 ;;
  esac
done

say() { printf '%s\n' "$*"; }
die() { printf 'bone install: %s\n' "$*" >&2; exit 1; }
have() { command -v "$1" >/dev/null 2>&1; }

checkout=
script="${BASH_SOURCE[0]:-}"
if [ -n "$script" ] && [ -f "$script" ]; then
  here="$(cd "$(dirname "$script")/.." && pwd)"
  if [ -f "$here/Cargo.toml" ] && [ -d "$here/runtime" ]; then checkout="$here"; fi
fi
if [ -z "$source" ]; then
  if [ -n "$checkout" ]; then source=1; else source=0; fi
fi

os="$(uname -s)"
case "$os" in
  Linux|Darwin) ;;
  *) die "this script is for Linux and macOS; on Windows use install.ps1 (see the README)" ;;
esac

fetch() {
  if have curl; then curl -fsSL --retry 2 -o "$2" "$1"
  elif have wget; then wget -qO "$2" "$1"
  else die "needs curl or wget to download bone"
  fi
}

put() {
  mkdir -p "$(dirname "$2")"
  cp "$1" "$2.new.$$"
  chmod 755 "$2.new.$$"
  mv -f "$2.new.$$" "$2"
}

sha256() {
  if have sha256sum; then sha256sum "$1" | awk '{print $1}'
  else shasum -a 256 "$1" | awk '{print $1}'
  fi
}

download() {
  local cpu
  case "$(uname -m)" in
    x86_64|amd64) cpu=x64 ;;
    aarch64|arm64) cpu=arm64 ;;
    *) die "there is no prebuilt bone for $(uname -m); build it with --source" ;;
  esac
  if [ "$os" = Darwin ] && [ "$(sysctl -n sysctl.proc_translated 2>/dev/null || true)" = 1 ]; then cpu=arm64; fi
  local plat asset base
  plat="$(printf '%s' "$os" | tr '[:upper:]' '[:lower:]')-$cpu"
  asset="bone-$plat.tar.gz"
  if [ "$version" = latest ]; then base="https://github.com/$repo/releases/latest/download"
  else base="https://github.com/$repo/releases/download/v$version"
  fi
  tmp="$(mktemp -d)"
  trap 'rm -rf "$tmp"' EXIT
  say "downloading bone ($version, $plat)"
  fetch "$base/$asset" "$tmp/$asset" || die "cannot download $base/$asset"
  fetch "$base/SHA256SUMS" "$tmp/SHA256SUMS" || die "cannot download $base/SHA256SUMS"
  local want
  want="$(awk -v f="$asset" '$2 == f || $2 == "*" f {print $1}' "$tmp/SHA256SUMS")"
  [ -n "$want" ] && [ "$want" = "$(sha256 "$tmp/$asset")" ] || die "$asset does not match its checksum; try again"
  mkdir "$tmp/x"
  tar -xzf "$tmp/$asset" -C "$tmp/x"
  put "$tmp/x/bone" "$dir/$name"
  put "$tmp/x/bone-gui" "$dir/bone-gui"
  gui="$dir/bone-gui"
  icons="$tmp/x/share"
}

needs() {
  local missing="" lib
  if [ "$os" = Linux ] && [ "$tui_only" = 0 ] && have cc; then
    for lib in libxkbcommon.so.0 libxkbcommon-x11.so.0 libxcb.so.1; do
      case "$(cc -print-file-name="$lib")" in
        /*) ;;
        *) tui_only=1 ;;
      esac
    done
    [ "$tui_only" = 0 ] || say "building bone without the desktop app: this machine has no libxkbcommon-x11 (install it and run this again to add the app)"
  fi
  [ -n "$checkout" ] || have git || missing="$missing
  git: install it with your package manager"
  if ! have cargo; then
    missing="$missing
  Rust: curl --proto '=https' -sSf https://sh.rustup.rs | sh"
  else
    local minor
    minor="$(rustc --version 2>/dev/null | awk '{print $2}' | cut -d. -f2)" || minor=""
    [ "$tui_only" = 1 ] || [ "${minor:-0}" -ge 95 ] || missing="$missing
  Rust 1.95 or newer (you have 1.${minor:-?}): rustup update"
  fi
  if [ "$os" = Darwin ]; then
    xcode-select -p >/dev/null 2>&1 || missing="$missing
  the Xcode command line tools: xcode-select --install"
  else
    { have cc || have gcc || have clang; } && have make || missing="$missing
  a C compiler and make: sudo apt install build-essential, sudo dnf install gcc make, or sudo pacman -S base-devel"
  fi
  [ -z "$missing" ] || die "building bone needs:$missing
Install them, then run this again. Or leave out --source to download a ready-made bone."
}

build() {
  needs
  local src="$checkout"
  if [ -z "$src" ]; then
    src="$data/bone/src"
    if [ -d "$src/.git" ]; then
      say "updating $src"
      git -C "$src" pull --ff-only --quiet
    else
      say "cloning bone into $src"
      git clone --quiet "https://github.com/$repo.git" "$src"
    fi
  fi
  local features=""
  [ "$tui_only" = 0 ] || features=--no-default-features
  cargo build --release --locked -p bone $features --manifest-path "$src/Cargo.toml"
  local bin="$src/target/release/bone"
  if [ "$link" = 1 ]; then
    mkdir -p "$dir"
    ln -sfn "$bin" "$dir/$name"
  else
    put "$bin" "$dir/$name"
  fi
  gui=""
  [ "$tui_only" = 1 ] || gui="$dir/$name"
  icons="$src/crates/bone-gui/assets"
}

exec_quote() {
  printf '"%s"' "$(printf '%s' "$1" | sed -e 's/[\\"`$]/\\&/g' -e 's/%/%%/g')"
}

sh_quote() {
  printf "'%s'" "$(printf '%s' "$1" | sed "s/'/'\\\\''/g")"
}

linux_entry() {
  [ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}${XDG_CURRENT_DESKTOP:-}" ] || return 0
  local apps="$data/applications" icon="$data/icons/hicolor/512x512/apps/bone-agent.png"
  mkdir -p "$apps" "$(dirname "$icon")"
  cp "$icons/icon-512.png" "$icon"
  cat > "$apps/bone-agent.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Bone
Comment=AI coding agent
Exec=env $(exec_quote "PATH=$PATH") $(exec_quote "$gui") --gui
Icon=bone-agent
Terminal=false
Categories=Development;
StartupWMClass=bone
EOF
  have update-desktop-database && update-desktop-database "$apps" >/dev/null 2>&1 || true
  say "added Bone to your app menu"
}

mac_app() {
  local app="$HOME/Applications/Bone.app"
  if [ -e "$app" ] && ! grep -q com.vincentm65.bone "$app/Contents/Info.plist" 2>/dev/null; then
    say "left $app alone: it is another app"
    return 0
  fi
  local v
  v="$("$dir/$name" --version | awk '{print $2}')"
  rm -rf "$app"
  mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
  cp "$icons/icon.icns" "$app/Contents/Resources/bone.icns"
  cat > "$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Bone</string>
  <key>CFBundleDisplayName</key><string>Bone</string>
  <key>CFBundleIdentifier</key><string>com.vincentm65.bone</string>
  <key>CFBundleExecutable</key><string>bone</string>
  <key>CFBundleIconFile</key><string>bone</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$v</string>
  <key>CFBundleVersion</key><string>$v</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
EOF
  {
    echo '#!/bin/sh'
    echo "export PATH=$(sh_quote "$PATH")"
    echo 'cd "$HOME"'
    echo "exec $(sh_quote "$gui") --gui \"\$@\""
  } > "$app/Contents/MacOS/bone"
  chmod 755 "$app/Contents/MacOS/bone"
  say "added Bone to Applications: open it from Spotlight, Launchpad or Applications"
}

if [ "$source" = 1 ]; then build; else download; fi
installed="$("$dir/$name" --version)" || die "$dir/$name is installed but does not run here (see the error above)"
if [ "$desktop" = 1 ] && [ -n "$gui" ]; then
  if [ "$os" = Darwin ]; then mac_app; else linux_entry; fi
fi
say "installed $installed as $dir/$name"
case ":$PATH:" in
  *":$dir:"*) ;;
  *)
    line="export PATH=$(sh_quote "$dir"):\"\$PATH\""
    case "${SHELL##*/}:$os" in
      zsh:*) rc="${ZDOTDIR:-$HOME}/.zshrc" ;;
      bash:Darwin) rc="$HOME/.bash_profile" ;;
      bash:*) rc="$HOME/.bashrc" ;;
      *) rc="" ;;
    esac
    if [ -z "$rc" ]; then
      say "note: $dir is not on your PATH; add it in your shell's startup file"
    else
      grep -qxF "$line" "$rc" 2>/dev/null || printf '\n%s\n' "$line" >> "$rc"
      say "added $dir to your PATH in $rc: open a new terminal, or run"
      say "  $line"
    fi ;;
esac
