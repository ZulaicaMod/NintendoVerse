#!/usr/bin/env bash
# Genera el ejecutable único: target/release/nintendo-emu
set -e
cargo test --workspace
cargo build --release -p emu-app
echo
echo "Listo → target/release/nintendo-emu"
echo "Ejecuta:  ./target/release/nintendo-emu   (abre http://localhost:8080)"
