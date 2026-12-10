#!/usr/bin/env bash
set -euo pipefail

version=0.32.0
output_dir=${1:?usage: install-cargo-dist.sh <output-dir>}
kernel=$(uname -s)
machine=$(uname -m)
zip_archive=false

case "$kernel/$machine" in
  Linux/x86_64)
    target=x86_64-unknown-linux-gnu
    sha256=eb52f9fae0d0506774e9f1801c1168f87fa2c87a45e2d64d3ae7c89401929946
    ;;
  Linux/aarch64)
    target=aarch64-unknown-linux-gnu
    sha256=d29bcffeb3f8b0c517b4ce0dd2470926ed5cb0bb29d78c6bdd5f88d76ee14a6a
    ;;
  Darwin/x86_64)
    target=x86_64-apple-darwin
    sha256=6243464a8389e006b9256ee548bc795638f1a17113c1b6669c0e05ce89fd05c5
    ;;
  Darwin/arm64)
    target=aarch64-apple-darwin
    sha256=aa343b2ff78ec2981f17a65140250c5ad6062c74072163f68c5c2686d94763a7
    ;;
  MSYS_NT*/x86_64|MINGW*/x86_64)
    target=x86_64-pc-windows-msvc
    sha256=26e845cabff12a92911ce960af73a86c8f9b2b2d9072b01dfe5b662acf044fa3
    zip_archive=true
    ;;
  *)
    printf 'unsupported cargo-dist platform %s/%s\n' "$kernel" "$machine" >&2
    exit 1
    ;;
esac

if [[ $zip_archive == true ]]; then
  asset="cargo-dist-$target.zip"
  binary=dist.exe
else
  asset="cargo-dist-$target.tar.xz"
  binary=dist
fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
archive="$tmp/$asset"
curl --proto '=https' --tlsv1.2 -LsSf -o "$archive" "https://github.com/axodotdev/cargo-dist/releases/download/v$version/$asset"
if command -v sha256sum >/dev/null 2>&1; then
  actual=$(sha256sum "$archive" | awk '{print $1}')
elif command -v shasum >/dev/null 2>&1; then
  actual=$(shasum -a 256 "$archive" | awk '{print $1}')
else
  printf 'sha256sum or shasum is required\n' >&2
  exit 1
fi
if [[ $actual != "$sha256" ]]; then
  printf 'cargo-dist archive checksum mismatch: got %s\n' "$actual" >&2
  exit 1
fi

mkdir -p "$tmp/extract" "$output_dir"
if [[ $zip_archive == true ]]; then
  if command -v unzip >/dev/null 2>&1; then
    unzip -q "$archive" -d "$tmp/extract"
  elif command -v powershell.exe >/dev/null 2>&1 && command -v cygpath >/dev/null 2>&1; then
    archive_windows=$(cygpath -w "$archive")
    extract_windows=$(cygpath -w "$tmp/extract")
    powershell.exe -NoProfile -NonInteractive -Command "Expand-Archive -LiteralPath '$archive_windows' -DestinationPath '$extract_windows' -Force"
  else
    printf 'unzip or PowerShell Expand-Archive is required\n' >&2
    exit 1
  fi
  install -m 755 "$tmp/extract/dist.exe" "$output_dir/$binary"
else
  tar -xJf "$archive" -C "$tmp/extract"
  install -m 755 "$tmp/extract/cargo-dist-$target/dist" "$output_dir/$binary"
fi
