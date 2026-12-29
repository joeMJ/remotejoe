#!/usr/bin/env bash
# Packt die Programme aus dem Unterordner release von CARGO_TARGET_DIR (Standard: target):
#   scripts/package-linux.sh <version> <ausgabeordner>
# Voraussetzung: cargo build --release, cargo build --release -p remotejoe-worker-web --features webview
# und cargo build --release -p remotejoe-update-tool (liefert rj-update). Ergebnis im Ausgabeordner:
#   remotejoe-<version>-linux-x86_64[-ubuntu2404].tar.zst und SHA256SUMS (ohne Signatur; die setzt der Herausgeber
#   lokal, siehe docs/UPDATE.md). Es gibt eine Fassung; Erweiterungen kommen getrennt als Pakete
#   (rj-update packen-plugin). Installation im Benutzerkonto mit install.sh.
set -euo pipefail
# Relative Cargo-Pfade gelten ab dem Aufrufverzeichnis, auch nach dem cd.
case "${CARGO_TARGET_DIR:-}" in
    '') REL=target/release ;;
    /*) REL="$CARGO_TARGET_DIR/release" ;;
    *)  REL="$PWD/$CARGO_TARGET_DIR/release" ;;
esac
cd "$(dirname "$0")/.."
VERSION="${1:?Version fehlt (z. B. 1.2.3)}"
OUT="${2:?Ausgabeordner fehlt}"

PROGRAMS=(remotejoe rj-worker-ssh rj-worker-rdp rj-worker-vnc rj-worker-psrp rj-worker-web rj-askpass rj-mcp)
for p in "${PROGRAMS[@]}"; do
    [ -x "$REL/$p" ] || { echo "Fehlt: $REL/$p – erst bauen (siehe Kopf dieses Skripts)." >&2; exit 1; }
done
[ -x "$REL/rj-update" ] || { echo "Fehlt: $REL/rj-update" >&2; exit 1; }

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
for p in "${PROGRAMS[@]}"; do
    install -m 0755 "$REL/$p" "$STAGE/$p"
    strip --strip-unneeded "$STAGE/$p" 2>/dev/null || true
done
mkdir -p "$STAGE/share/icons"
for f in assets/logo/remotejoe-*.png; do
    install -m 0644 "$f" "$STAGE/share/icons/$(basename "$f")"
done
install -m 0644 packaging/linux/remotejoe.desktop "$STAGE/share/remotejoe.desktop.in"
install -m 0644 LICENSE NOTICE THIRD_PARTY.md THIRD_PARTY_LICENSES.txt "$STAGE/"
# Handbuch (PDF, gebaut mit tools/handbuch-bauen.sh und eingecheckt): Menü → Hilfe → Handbuch.
[ -f docs/handbuch/de_remotejoe.pdf ] || { echo "Fehlt: docs/handbuch/de_remotejoe.pdf (tools/handbuch-bauen.sh, dann einchecken)" >&2; exit 1; }
mkdir -p "$STAGE/share/doc"
install -m 0644 docs/handbuch/de_remotejoe.pdf "$STAGE/share/doc/remotejoe.pdf"
printf '%s\n' "$VERSION" > "$STAGE/VERSION"

# Plattformkennung aus dem Bauumfeld (Ubuntu 24.04 bekommt „-ubuntu2404“).
PLATFORM="$("$REL/rj-update" plattform)"
mkdir -p "$OUT"
"$REL/rj-update" packen-ohne-signatur "$STAGE" "$VERSION" "$PLATFORM" "$OUT"
ls -l "$OUT"
