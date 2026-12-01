#!/usr/bin/env bash
# Baut die Handbücher aus Markdown (ODT + PDF) nach lokal/handbuch/: je Handbuch eine Fassung mit Version und
# „…_aktuell“. Gestaltung: tools/handbuch/odt-finish.py.
# Aufruf: tools/handbuch-bauen.sh
# Braucht: pandoc, soffice (LibreOffice), Schriften Inter und DejaVu Sans Mono.
set -euo pipefail
cd "$(dirname "$0")/.."
command -v pandoc >/dev/null || { echo "pandoc fehlt" >&2; exit 1; }
command -v soffice >/dev/null || { echo "soffice (LibreOffice) fehlt" >&2; exit 1; }
fonts=$(fc-list : family)
for f in "Inter" "DejaVu Sans Mono"; do
  grep -qix "$f\(,.*\)\?" <<<"$fonts" || { echo "Schrift \"$f\" fehlt: sudo apt install fonts-inter fonts-dejavu-core" >&2; exit 1; }
done
out_dir=lokal/handbuch
mkdir -p "$out_dir"
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
kern_version() { sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1; }

bau() { # <name> <quelle.md> <bilderordner> <ausgabe fuer die fusszeile> <version> <modus>
  local n=$1 src=$2 img=$3 title=$4 ver=$5 mode=$6
  [ -f "$src" ] || { echo "übersprungen: $src fehlt"; return; }
  rm -rf "$tmp/w" && mkdir -p "$tmp/w/bilder"
  cp "$src" "$tmp/w/$n.md"
  cp "$img"/* "$tmp/w/bilder/" 2>/dev/null || true
  (cd "$tmp/w" && pandoc "$n.md" -f markdown -t odt \
     -M author="Programmversion $ver" -M date="Stand: $(date +%d.%m.%Y)" -o roh.odt)
  local vfile; vfile=$(printf '%s' "$ver" | grep -o '[0-9][0-9.]*[0-9]' | head -1)
  local out="$out_dir/${n}_v${vfile}"
  python3 tools/handbuch/odt-finish.py "$tmp/w/roh.odt" "$out.odt" "$out.pdf" "$title" "Stand $(date +%d.%m.%Y)" "$mode"
  cp "$out.odt" "$out_dir/${n}_aktuell.odt"; cp "$out.pdf" "$out_dir/${n}_aktuell.pdf"
  echo "ok: $out.odt / .pdf (und ${n}_aktuell)"
}

bau de_remotejoe docs/handbuch/de_remotejoe.md docs/handbuch/bilder "remotejoe" "$(kern_version)" kapitel
# Das basic-Handbuch wird eingecheckt und kommt in die Pakete (Linux share/doc/remotejoe.pdf, Windows remotejoe.pdf):
# Menü → Hilfe → Handbuch. release.sh prüft, dass es jünger als seine Quellen ist.
cp "$out_dir/de_remotejoe_aktuell.pdf" docs/handbuch/de_remotejoe.pdf
echo "ok: docs/handbuch/de_remotejoe.pdf (einchecken)"
