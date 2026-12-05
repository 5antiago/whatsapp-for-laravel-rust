#!/usr/bin/env bash
# Idempotent Cloud Agent bootstrap for whatsapp-for-laravel-rust.
# This repository is a Rust library (Laravel Rust). It has no PHP sources,
# Composer project, Node package, or database migrations.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "${ROOT}"

export DEBIAN_FRONTEND=noninteractive

if [ -d /usr/local/cargo ]; then
  export CARGO_HOME="${CARGO_HOME:-/usr/local/cargo}"
fi
if [ -d /usr/local/rustup ]; then
  export RUSTUP_HOME="${RUSTUP_HOME:-/usr/local/rustup}"
fi

as_root() {
  if [ "$(id -u)" -eq 0 ]; then
    "$@"
  else
    sudo -n "$@"
  fi
}

as_root apt-get update
as_root apt-get install -y --no-install-recommends \
  -o Dpkg::Options::=--force-confdef \
  -o Dpkg::Options::=--force-confold \
  build-essential \
  ca-certificates \
  curl \
  git \
  pkg-config \
  python3

if ! command -v rustup >/dev/null 2>&1; then
  curl --proto '=https' --tlsv1.2 -fsSL https://sh.rustup.rs \
    | sh -s -- -y --default-toolchain none --profile minimal
fi

if [ -n "${CARGO_HOME:-}" ] && [ -d "${CARGO_HOME}/bin" ]; then
  export PATH="${CARGO_HOME}/bin:${PATH}"
elif [ -d "${HOME}/.cargo/bin" ]; then
  export PATH="${HOME}/.cargo/bin:${PATH}"
fi

# Cargo.toml rust-version is 1.99. CI installs the 1.99.0 toolchain.
rustup toolchain install 1.99.0 --profile minimal --component rustfmt,clippy
rustup default 1.99.0

bin_dir="${CARGO_HOME:-${HOME}/.cargo}/bin"
for tool in rustup cargo rustc rustdoc rustfmt cargo-fmt cargo-clippy clippy-driver; do
  if [ -x "${bin_dir}/${tool}" ]; then
    as_root ln -sfn "${bin_dir}/${tool}" "/usr/local/bin/${tool}"
  fi
done

hash -r
rustc --version
cargo --version

cargo fetch --locked
cargo build --locked --all-targets --all-features

# `.env` is gitignored. Copy the example once, then fill an empty APP_KEY.
# Laravel Rust accepts `base64:` plus 32 random bytes (AES-256-CBC). The
# chatbot example does not require the key to boot. There is no migration
# directory and no database to migrate.
if [ ! -f .env ]; then
  cp .env.example .env
fi

if [ -f .env ] && ! grep -Eq '^[[:space:]]*(export[[:space:]]+)?APP_KEY=.+' .env; then
  key="$(python3 -c 'import os, base64; print("base64:" + base64.b64encode(os.urandom(32)).decode())')"
  python3 -c '
import sys
from pathlib import Path
key = sys.argv[1]
path = Path(".env")
text = path.read_text()
lines = text.splitlines(keepends=True)
done = False
out = []
for line in lines:
    stripped = line.lstrip()
    body = stripped[7:] if stripped.startswith("export ") else stripped
    if not done and body.startswith("APP_KEY="):
        newline = "\n" if line.endswith("\n") else ""
        prefix = "export " if stripped.startswith("export ") else ""
        out.append(f"{prefix}APP_KEY={key}{newline}")
        done = True
    else:
        out.append(line)
if not done:
    if out and not out[-1].endswith("\n"):
        out[-1] += "\n"
    out.append(f"APP_KEY={key}\n")
path.write_text("".join(out))
' "$key"
  unset key
fi
