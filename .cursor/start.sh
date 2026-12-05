#!/usr/bin/env bash
# Per-boot readiness check. This crate is a library: tests use in-process
# Laravel apps and loopback HTTP, so no database or dev server is started.
# `cargo run --example chatbot` is the only long-running process. It validates
# Meta credentials at boot and is left stopped until those are configured.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "${ROOT}"

if [ -d /usr/local/cargo/bin ]; then
  export CARGO_HOME="${CARGO_HOME:-/usr/local/cargo}"
  export RUSTUP_HOME="${RUSTUP_HOME:-/usr/local/rustup}"
  export PATH="/usr/local/cargo/bin:${PATH}"
elif [ -d "${HOME}/.cargo/bin" ]; then
  export PATH="${HOME}/.cargo/bin:${PATH}"
fi

version="$(rustc --version)"
printf 'rustc: %s\n' "${version}"
printf 'cargo: %s\n' "$(cargo --version)"

case "${version}" in
  "rustc 1.99."*) ;;
  *)
    printf 'Expected Rust 1.99 (repository rust-version and CI pin 1.99.0), found: %s\n' "${version}" >&2
    exit 1
    ;;
esac

printf 'No session services to start.\n'
