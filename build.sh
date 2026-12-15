#!/usr/bin/env bash
# Genera el ejecutable único: target/release/nintendoverse
set -e
cargo test --workspace
cargo build --release -p nintendoverse
echo
echo "Listo → target/release/nintendoverse"
echo "Ejecuta:  ./target/release/nintendoverse   (abre la ventana de NintendoVerse)"
