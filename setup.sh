#!/usr/bin/env bash
# Builds rusby and installs it to ~/.local/bin. Run it again (or `rusby update`) to update.
set -euo pipefail
cd "$(dirname "$(readlink -f "$0")")"

missing=()
command -v cargo >/dev/null || missing+=(cargo rustc)
command -v cc    >/dev/null || missing+=(gcc libc6-dev)
command -v curl  >/dev/null || missing+=(curl)
ls /usr/lib/x86_64-linux-gnu/libpcre2-8.so.0 >/dev/null 2>&1 || missing+=(libpcre2-8-0)
ls /usr/lib/x86_64-linux-gnu/libz3.so.4 >/dev/null 2>&1 || missing+=(libz3-4)

if [ ${#missing[@]} -gt 0 ]; then
  echo "Missing Debian packages: ${missing[*]}"
  read -r -p "Install them with sudo apt-get? [Y/n] " answer
  case "$answer" in [nN]*) exit 1 ;; esac
  sudo apt-get update
  sudo apt-get install -y --no-install-recommends "${missing[@]}"
fi

# tuned for the CPU of this machine, so build on every machine separately
RUSTFLAGS="${RUSTFLAGS:-} -C target-cpu=native" cargo build --release

bin="$HOME/.local/bin"
mkdir -p "$bin"
install -m 755 target/release/rusby "$bin/rusby"
echo "Installed $("$bin/rusby" --version) to $bin/rusby"

case ":$PATH:" in
  *":$bin:"*) ;;
  *) echo "Add this to your ~/.bashrc:  export PATH=\"\$HOME/.local/bin:\$PATH\"" ;;
esac
