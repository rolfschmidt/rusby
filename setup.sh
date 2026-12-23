#!/usr/bin/env bash
# Builds rusby and installs it to ~/.local/bin. Run it again (or `rusby update`) to update.
set -euo pipefail
cd "$(dirname "$(readlink -f "$0")")"

# The tool for the second build below has to fit to the compiler, so its package is named after the version.
llvm_version() { rustc -vV 2>/dev/null | sed -n 's/^LLVM version: \([0-9]*\).*/\1/p'; }
find_profdata() { command -v "llvm-profdata-$(llvm_version)" || command -v llvm-profdata || true; }

missing=()
command -v cargo >/dev/null || missing+=(cargo rustc)
command -v cc    >/dev/null || missing+=(gcc libc6-dev)
command -v curl  >/dev/null || missing+=(curl)
ls /usr/lib/x86_64-linux-gnu/libpcre2-8.so.0 >/dev/null 2>&1 || missing+=(libpcre2-8-0)
ls /usr/lib/x86_64-linux-gnu/libz3.so.4 >/dev/null 2>&1 || missing+=(libz3-4)
llvm=""
if [ -z "${FAST:-}" ] && [ -z "$(find_profdata)" ]; then llvm=llvm; fi

if [ ${#missing[@]} -gt 0 ] || [ -n "$llvm" ]; then
  echo "Missing Debian packages: ${missing[*]} $llvm"
  read -r -p "Install them with sudo apt-get? [Y/n] " answer
  case "$answer" in [nN]*) exit 1 ;; esac
  sudo apt-get update
  if [ ${#missing[@]} -gt 0 ]; then sudo apt-get install -y --no-install-recommends "${missing[@]}"; fi
  # rusby also works without this one, it is only slower then
  if [ -n "$llvm" ]; then sudo apt-get install -y --no-install-recommends "llvm-$(llvm_version)" || echo "Without llvm rusby is about a quarter slower."; fi
fi

# tuned for the CPU of this machine, so build on every machine separately
flags="${RUSTFLAGS:-} -C target-cpu=native"
# First a version that counts what is used most, it runs the tests. Then the compiler builds rusby for that, which makes it
# about a quarter faster. FAST=1 leaves it out.
profdata=$(find_profdata)
if [ -z "${FAST:-}" ] && [ -n "$profdata" ]; then
  dir="$PWD/target/profile"
  rm -rf "$dir/data"
  if RUSTFLAGS="$flags -C profile-generate=$dir/data" cargo build --release --target-dir "$dir"; then
    for t in tests/*.rsb; do "$dir/release/rusby" "$t" > /dev/null 2>&1 || true; done
    if "$profdata" merge -o "$dir/rusby.profdata" "$dir/data"; then flags="$flags -C profile-use=$dir/rusby.profdata"; fi
  fi
fi
RUSTFLAGS="$flags" cargo build --release

bin="$HOME/.local/bin"
mkdir -p "$bin"
install -m 755 target/release/rusby "$bin/rusby"
echo "Installed $("$bin/rusby" --version) to $bin/rusby"

case ":$PATH:" in
  *":$bin:"*) ;;
  *) echo "Add this to your ~/.bashrc:  export PATH=\"\$HOME/.local/bin:\$PATH\"" ;;
esac
