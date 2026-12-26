#!/usr/bin/env bash
set -euo pipefail

main() {
  fail() {
    printf 'Error: %s\n' "$1" >&2
    exit 1
  }

  fetch() {
    if command -v curl >/dev/null 2>&1; then
      case "$1" in
        https://*) curl -fsSL --proto-redir =https "$1" -o "$2" ;;
        *) curl -fsSL "$1" -o "$2" ;;
      esac
    elif command -v wget >/dev/null 2>&1; then
      wget -qO "$2" "$1"
    else
      fail "curl or wget is required to download the program."
    fi
  }

  os=$(uname -s 2>/dev/null || true)
  arch=$(uname -m 2>/dev/null || true)

  case "$os" in
    Darwin)
      case "$arch" in
        arm64|aarch64) target="aarch64-apple-darwin" ;;
        x86_64|amd64) target="x86_64-apple-darwin" ;;
        *) fail "Unsupported processor: $arch. This installer supports 64-bit Intel and Apple silicon Macs." ;;
      esac
      ;;
    Linux)
      case "$arch" in
        x86_64|amd64) target="x86_64-unknown-linux-musl" ;;
        aarch64|arm64) target="aarch64-unknown-linux-musl" ;;
        *) fail "Unsupported processor: $arch. This installer supports 64-bit Intel and ARM Linux." ;;
      esac
      ;;
    *)
      fail "Unsupported system: $os. On Windows, run install.ps1 in PowerShell."
      ;;
  esac

  releases="https://github.com/VajraM-dev/treg-sales-pipeline-plugin/releases"
  case "${PIPELINE_VERSION:-}" in
    '') base="$releases/latest/download" ;;
    v*) base="$releases/download/$PIPELINE_VERSION" ;;
    *) base="$releases/download/v$PIPELINE_VERSION" ;;
  esac
  base="${PIPELINE_BASE_URL:-$base}"
  base="${base%/}"

  case "$base" in
    https://*) ;;
    http://127.0.0.1|http://127.0.0.1/*|http://127.0.0.1:*|http://localhost|http://localhost/*|http://localhost:*) ;;
    *) fail "The download address must use HTTPS." ;;
  esac

  file="pipeline-$target.tar.gz"
  tmp=$(mktemp -d 2>/dev/null || mktemp -d -t pipeline)
  trap 'rm -rf "$tmp"' EXIT
  trap 'exit 130' INT
  trap 'exit 143' TERM

  archive="$tmp/$file"
  fetch "$base/$file" "$archive" || fail "Could not download $file."

  if [ -n "${PIPELINE_SHA256:-}" ]; then
    expected="$PIPELINE_SHA256"
  else
    sums="$tmp/SHA256SUMS"
    fetch "$base/SHA256SUMS" "$sums" || fail "Could not download SHA256SUMS."
    expected=$(awk -v f="$file" '{ n=$2; sub(/^\*/, "", n); if (n==f) { print $1; exit } }' "$sums" | tr -d '\r\n')
    [ -n "$expected" ] || fail "The checksum file has no entry for $file."
  fi

  expected=$(printf '%s' "$expected" | tr 'A-F' 'a-f' | tr -d '\r\n')
  if ! [[ "$expected" =~ ^[0-9a-f]{64}$ ]]; then
    fail "The expected checksum is not a valid SHA-256 value."
  fi

  if command -v sha256sum >/dev/null 2>&1; then
    actual=$(sha256sum "$archive" | awk '{ print $1 }')
  elif command -v shasum >/dev/null 2>&1; then
    actual=$(shasum -a 256 "$archive" | awk '{ print $1 }')
  else
    actual=$(openssl dgst -sha256 "$archive" | awk '{ print $NF }')
  fi
  actual=$(printf '%s' "$actual" | tr 'A-F' 'a-f')

  if [ "$actual" != "$expected" ]; then
    rm -f "$archive"
    fail "The download did not match its checksum. Nothing was installed."
  fi

  unpack="$tmp/unpack"
  mkdir -p "$unpack"
  tar -xzf "$archive" -C "$unpack" || fail "Could not unpack $file."
  bin=$(find "$unpack" -type f -name pipeline -print | head -n 1 || true)
  [ -n "$bin" ] || fail "The download did not contain the pipeline program."

  dest="$HOME/.local/bin"
  mkdir -p "$dest"
  staged="$dest/.pipeline.tmp.$$"
  cp "$bin" "$staged" || fail "Could not copy the pipeline program into $dest."
  chmod +x "$staged"
  if ! mv -f "$staged" "$dest/pipeline"; then
    rm -f "$staged"
    fail "Could not install the pipeline program into $dest."
  fi
  printf 'Installed pipeline to %s.\n' "$dest/pipeline"

  case "${SHELL:-}" in
    *zsh) profile="$HOME/.zshrc" ;;
    *bash)
      if [ "$os" = "Darwin" ]; then
        profile="$HOME/.bash_profile"
      else
        profile="$HOME/.bashrc"
      fi
      ;;
    *)
      if [ -f "$HOME/.zshrc" ]; then
        profile="$HOME/.zshrc"
      elif [ -f "$HOME/.bashrc" ]; then
        profile="$HOME/.bashrc"
      else
        profile="$HOME/.profile"
      fi
      ;;
  esac

  if [ -f "$profile" ] && grep -Fq '.local/bin' "$profile"; then
    printf 'PATH already includes %s in %s. Nothing changed.\n' "$dest" "$profile"
  else
    if [ -s "$profile" ]; then
      printf '\n' >> "$profile"
    fi
    printf '# Added by the Sales Pipeline installer\n' >> "$profile"
    # shellcheck disable=SC2016 # The profile must hold the variables, not their values.
    printf 'export PATH="$HOME/.local/bin:$PATH"\n' >> "$profile"
    printf 'Added %s to PATH in %s. Open a new terminal to use it.\n' "$dest" "$profile"
  fi
}

main "$@"
