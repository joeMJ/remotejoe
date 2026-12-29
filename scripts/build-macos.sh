#!/usr/bin/env bash
# build-macos.sh – baut remotejoe für macOS (Apple Silicon) als remotejoe.app und .dmg, ad-hoc signiert.
#
# Aufruf:
#   scripts/build-macos.sh [--label <fassung>] [--ausgabe <ordner>] [--erweiterungen <ordner>] [--ohne-bau]
#     --label          Fassungsname im Paket (Vorgabe: <Version aus Cargo.toml>-beta.1-mac)
#     --ausgabe        Zielordner für remotejoe-<label>-macos-aarch64.dmg (Vorgabe: target/macos-paket/aus)
#     --erweiterungen  zusätzlich die Erweiterungen (plugins/) bauen und ihre Bibliotheken dorthin legen
#                      (Qt über @rpath aus der .app, Kennung @rpath/<name>, ad-hoc signiert; Packen und Signieren
#                      der Erweiterungspakete macht der Herausgeber)
#     --ohne-bau       vorhandene Programme aus target/macos-paket/release verwenden
#
# Voraussetzungen (Homebrew): rustup, qtbase, qtsvg, freerdp, llvm, pkgconf, cmake; Xcode-Befehlszeilenwerkzeuge.
# Die Programme enthalten keine Pfade des Bau-Rechners: Rust mit --remap-path-prefix, C/C++ mit
# -ffile-prefix-map; am Ende werden alle Mach-O-Dateien der .app nach Benutzerordner, Homebrew-Pfaden und
# LAN-Adressen durchsucht (Treffer brechen den Bau ab).
# Eigener Zielordner target/macos-paket: der Entwicklungsstand in target/ bleibt unberührt.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

LABEL=""
OUT=""
EXT_OUT=""
BUILD=1
while [ $# -gt 0 ]; do
    case "$1" in
        --label) LABEL="$2"; shift 2 ;;
        --ausgabe) OUT="$2"; shift 2 ;;
        --erweiterungen) EXT_OUT="$2"; shift 2 ;;
        --ohne-bau) BUILD=0; shift ;;
        *) echo "Unbekannter Schalter: $1" >&2; exit 2 ;;
    esac
done

schritt() { printf '\n== %s\n' "$*"; }
fehler() { printf 'FEHLER: %s\n' "$*" >&2; exit 1; }

[ "$(uname -s)" = Darwin ] || fehler "nur unter macOS"
[ "$(uname -m)" = arm64 ] || fehler "nur auf Apple Silicon (arm64)"
BREW="$(brew --prefix 2>/dev/null)" || fehler "Homebrew fehlt"
QTBIN="$BREW/opt/qtbase/bin"
[ -x "$QTBIN/macdeployqt" ] || fehler "macdeployqt fehlt (brew install qtbase)"
export QMAKE="${QMAKE:-$QTBIN/qmake}"
export LIBCLANG_PATH="${LIBCLANG_PATH:-$BREW/opt/llvm/lib}"
export PKG_CONFIG_PATH="$BREW/lib/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"

VERSION="$(sed -n '/^\[workspace.package\]/,/^\[/s/^version *= *"\(.*\)"/\1/p' Cargo.toml | head -1)"
[ -n "$VERSION" ] || fehler "Version in Cargo.toml nicht gefunden"
LABEL="${LABEL:-$VERSION-beta.1-mac}"
# RJ_BAUABLAGE verlegt alle Bauausgaben an einen anderen Ort (Vorgabe: target/ im Arbeitsbaum).
BAUABLAGE="${RJ_BAUABLAGE:-$ROOT/target}"
export CARGO_TARGET_DIR="$BAUABLAGE/macos-paket"
OUT="${OUT:-$CARGO_TARGET_DIR/aus}"
REL="$CARGO_TARGET_DIR/release"
STAGE="$CARGO_TARGET_DIR/stage"
APP="$STAGE/remotejoe.app"

# Pfade des Bau-Rechners in Programmen ersetzen (allgemein vor speziell; die letzte passende Zuordnung gilt).
CARGO_HOME_DIR="${CARGO_HOME:-$HOME/.cargo}"
MAPS=("$HOME=~" "$CARGO_HOME_DIR/registry/src=cargo-registry" "$ROOT=remotejoe" "$BREW=brew")
RUSTMAP=()
CMAP=()
for m in "${MAPS[@]}"; do
    RUSTMAP+=("--remap-path-prefix=$m")
    CMAP+=("-ffile-prefix-map=$m")
done
# Durch 0x1F getrennt: Pfade mit Leerzeichen bleiben ganz.
export CARGO_ENCODED_RUSTFLAGS="$(IFS=$'\x1f'; echo "${RUSTMAP[*]}")"
export CFLAGS="${CMAP[*]} ${CFLAGS:-}"
export CXXFLAGS="${CMAP[*]} ${CXXFLAGS:-}"

if [ "$BUILD" = 1 ]; then
    schritt "Bauen (Release, Pfade bereinigt) nach $CARGO_TARGET_DIR"
    cargo build --release --workspace
    cargo build --release -p remotejoe-worker-web --features webview
    cargo build --release -p remotejoe-update-tool
fi

PROGS=(remotejoe rj-worker-ssh rj-worker-vnc rj-worker-rdp rj-worker-psrp rj-worker-web rj-askpass rj-mcp rj-update)
for p in "${PROGS[@]}"; do
    [ -x "$REL/$p" ] || fehler "$REL/$p fehlt (Bau unvollständig)"
done

schritt "remotejoe.app zusammenstellen"
rm -rf "$STAGE"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources" "$APP/Contents/Frameworks"
for p in "${PROGS[@]}"; do
    cp "$REL/$p" "$APP/Contents/MacOS/"
done

# Symbol aus den Logo-Bildern (iconutil).
ICONSET="$STAGE/remotejoe.iconset"
mkdir -p "$ICONSET"
L="$ROOT/assets/logo"
for s in 16 32 128 256 512; do
    cp "$L/remotejoe-$s.png" "$ICONSET/icon_${s}x${s}.png"
done
cp "$L/remotejoe-32.png" "$ICONSET/icon_16x16@2x.png"
cp "$L/remotejoe-64.png" "$ICONSET/icon_32x32@2x.png"
cp "$L/remotejoe-256.png" "$ICONSET/icon_128x128@2x.png"
cp "$L/remotejoe-512.png" "$ICONSET/icon_256x256@2x.png"
sips -s format png -z 1024 1024 "$L/remotejoe-original.jpg" --out "$ICONSET/icon_512x512@2x.png" >/dev/null
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/remotejoe.icns"
rm -rf "$ICONSET"

schritt "Qt und weitere Bibliotheken einbinden (macdeployqt)"
EXEC_ARGS=()
for p in "${PROGS[@]}"; do
    [ "$p" = remotejoe ] && continue
    EXEC_ARGS+=("-executable=$APP/Contents/MacOS/$p")
done
"$QTBIN/macdeployqt" "$APP" -always-overwrite "${EXEC_ARGS[@]}"
# macdeployqt schreibt die Kennung mancher nur indirekt eingebundener Bibliotheken nicht um (z. B. libbrotlicommon).
for lib in "$APP/Contents/Frameworks"/*.dylib; do
    [ -f "$lib" ] || continue
    if otool -D "$lib" | tail -n +2 | grep -q "^$BREW/"; then
        chmod u+w "$lib"
        install_name_tool -id "@executable_path/../Frameworks/$(basename "$lib")" "$lib" 2>/dev/null
    fi
done

macho_files() { find "$APP/Contents" -type f \( -perm -u+x -o -name '*.dylib' \) -print0 | xargs -0 file | grep 'Mach-O' | cut -d: -f1; }
rpaths() { otool -l "$1" | awk '/LC_RPATH/{r=1} r&&/ path /{print $2; r=0}'; }
# Suchpfade (rpath): keine Homebrew-Ordner; die Programme suchen im Frameworks-Ordner der .app. Darüber finden auch
# die Erweiterungen (Verweise @rpath/Qt…) das eingebundene Qt statt eines zweiten von außen.
while IFS= read -r f; do
    for r in $(rpaths "$f"); do
        case "$r" in "$BREW"*) chmod u+w "$f"; install_name_tool -delete_rpath "$r" "$f" 2>/dev/null ;; esac
    done
done < <(macho_files)
for p in "${PROGS[@]}"; do
    f="$APP/Contents/MacOS/$p"
    rpaths "$f" | grep -qx '@executable_path/../Frameworks' || install_name_tool -add_rpath "@executable_path/../Frameworks" "$f" 2>/dev/null
done

# Mindestfassung: die höchste Mindestfassung aller eingebundenen Dateien (Homebrew baut für das laufende System).
MINOS="11.0"
while IFS= read -r f; do
    v="$(otool -l "$f" 2>/dev/null | awk '/LC_BUILD_VERSION/{b=1} b&&/minos/{print $2; exit}')"
    [ -n "$v" ] && MINOS="$(printf '%s\n%s\n' "$MINOS" "$v" | sort -t. -k1,1n -k2,2n -k3,3n | tail -1)"
done < <(macho_files)

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key><string>de</string>
  <key>CFBundleExecutable</key><string>remotejoe</string>
  <key>CFBundleIconFile</key><string>remotejoe</string>
  <key>CFBundleIdentifier</key><string>org.remotejoe.remotejoe</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleName</key><string>remotejoe</string>
  <key>CFBundleDisplayName</key><string>remotejoe</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>CFBundleGetInfoString</key><string>remotejoe $LABEL</string>
  <key>LSMinimumSystemVersion</key><string>$MINOS</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSPrincipalClass</key><string>NSApplication</string>
  <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
  <key>NSLocalNetworkUsageDescription</key><string>remotejoe verbindet sich mit Geräten und Servern im lokalen Netz (SSH, RDP, VNC, Web).</string>
</dict>
</plist>
PLIST
printf 'APPL????' > "$APP/Contents/PkgInfo"
printf '%s\n' "$LABEL" > "$APP/Contents/Resources/VERSION"
# Deutsche Texte von Qt (Standarddialoge, Programm-Menü „Ausblenden“, „Beenden“): aus Homebrews qttranslations.
QM="$BREW/opt/qttranslations/share/qt/translations"
if [ -f "$QM/qtbase_de.qm" ]; then
    mkdir -p "$APP/Contents/Resources/translations"
    cp "$QM/qtbase_de.qm" "$APP/Contents/Resources/translations/"
else
    echo "WARNUNG: $QM/qtbase_de.qm fehlt (brew install qttranslations) – Qt-Texte und Programm-Menü bleiben englisch" >&2
fi
# Handbuch (Hilfe > Handbuch): wie unter Linux das eingecheckte PDF.
[ -f "$ROOT/docs/handbuch/de_remotejoe.pdf" ] || fehler "docs/handbuch/de_remotejoe.pdf fehlt"
cp "$ROOT/docs/handbuch/de_remotejoe.pdf" "$APP/Contents/Resources/remotejoe.pdf"

schritt "Prüfen: keine Homebrew-Pfade in den Verweisen"
BAD=0
while IFS= read -r f; do
    if otool -L "$f" | tail -n +2 | grep -q "$BREW"; then
        echo "  Homebrew-Verweis in ${f#$STAGE/}:"; otool -L "$f" | tail -n +2 | grep "$BREW" | sed 's/^/    /'
        BAD=1
    fi
    if rpaths "$f" | grep -q "^$BREW"; then
        echo "  Homebrew-Suchpfad in ${f#$STAGE/}: $(rpaths "$f" | grep "^$BREW" | tr '\n' ' ')"
        BAD=1
    fi
done < <(macho_files)
[ "$BAD" = 0 ] || fehler "Verweise auf $BREW in der .app"

schritt "Ad-hoc signieren"
codesign --force --deep --sign - "$APP"
codesign --verify --deep --strict "$APP"

schritt "Prüfen: keine Pfade, Namen, Adressen oder Leck-Muster in den eigenen Dateien"
# Geprüft wird nur, was auf dem Bau-Rechner entsteht: die eigenen Programme (Contents/MacOS), Info.plist,
# Resources (VERSION, Handbuch, Symbol) und die Signatur. Die fertig von Homebrew übernommenen Bibliotheken
# (Contents/Frameworks, Contents/PlugIns) und die Qt-Übersetzung (Resources/translations) werden nicht
# durchsucht: Sie enthalten eigene Texte wie PEM-Kopfzeilen oder Hilfebeispiele, die die Muster treffen,
# aber nichts von diesem Rechner.
eigene_dateien() {
    find "$1" -type f \
        -not -path "$1/Contents/Frameworks/*" \
        -not -path "$1/Contents/PlugIns/*" \
        -not -path "$1/Contents/Resources/translations/*" \
        -print0
}
PATTERNS=("$HOME" "/Users/$(id -un)" "$(scutil --get LocalHostName 2>/dev/null || hostname -s)")
# Leck-Muster wie beim Windows-Bau und bei der Veröffentlichung, aus tools/publish-github.sh (liegt nur im
# Entwicklungs-Repo). Ohne diese Datei wird nicht gebaut.
PUB="$ROOT/tools/publish-github.sh"
[ -f "$PUB" ] || fehler "tools/publish-github.sh fehlt: ohne Leck-Muster kein Bau"
LEAK="$(sed -n "s/^LEAK_RE='\(.*\)'\$/\1/p" "$PUB")"
LEAK_NEW="$(sed -n "s/^LEAK_NEW_RE='\(.*\)'\$/\1/p" "$PUB")"
[ -n "$LEAK" ] && [ -n "$LEAK_NEW" ] || fehler "Leck-Muster in tools/publish-github.sh nicht gefunden"
# grep muss \b als Wortgrenze verstehen, sonst greifen die Adressmuster nicht.
printf 'ab cd\n' | grep -qE '\bcd\b' || fehler "grep versteht \\b nicht"
# Gegenprobe: eine Adresse, die die Muster treffen, in UTF-16LE muss der Auszug finden, sonst prüft das Skript diese
# Texte nicht. Die Adresse entsteht erst hier, damit sie nicht wörtlich in dieser Datei steht.
printf 'Gegenprobe %s.%s' 10 1.2.3 | iconv -f UTF-8 -t UTF-16LE > "$STAGE/gegenprobe.bin"
python3 - "$STAGE/gegenprobe.bin" <<'PY' | grep -qiE -- "$LEAK_NEW" || fehler "Gegenprobe gescheitert: UTF-16-Texte werden nicht erkannt"
import re, sys
data = open(sys.argv[1], "rb").read()
for m in re.finditer(rb"(?:[\x20-\x7e]\x00){4,}", data):
    print(m.group().decode("utf-16-le"))
PY

# Prüft eine Datei; gibt Treffer aus und liefert 1 bei Treffer. Bricht ab, wenn grep nicht arbeiten kann.
pruefe_datei() {
    local f="$1" name="$2" t="$STAGE/pruef-strings.txt" rc hit=0 pat
    strings -a "$f" > "$t" 2>/dev/null || fehler "strings fehlgeschlagen: $name"
    # Texte in UTF-16 (Qt legt Oberflächentexte so ab); Apples strings kennt dafür keine Option.
    python3 - "$f" >> "$t" <<'PY' || fehler "UTF-16-Auszug fehlgeschlagen: $name"
import re, sys
data = open(sys.argv[1], "rb").read()
for enc, pat in (("utf-16-le", rb"(?:[\x20-\x7e]\x00){4,}"), ("utf-16-be", rb"(?:\x00[\x20-\x7e]){4,}")):
    for m in re.finditer(pat, data):
        print(m.group().decode(enc))
PY
    for pat in "${PATTERNS[@]}"; do
        [ -n "$pat" ] || continue
        rc=0; grep -qF -- "$pat" "$t" || rc=$?
        [ "$rc" -le 1 ] || fehler "Prüfung nicht ausführbar (grep $rc): $name"
        if [ "$rc" = 0 ]; then echo "  Treffer „$pat“ in $name"; hit=1; fi
    done
    rc=0; grep -nE -- "$LEAK" "$t" > "$t.treffer" || rc=$?
    [ "$rc" -le 1 ] || fehler "Prüfung nicht ausführbar (grep $rc): $name"
    rc=0; grep -inE -- "$LEAK_NEW" "$t" >> "$t.treffer" || rc=$?
    [ "$rc" -le 1 ] || fehler "Prüfung nicht ausführbar (grep $rc): $name"
    if [ -s "$t.treffer" ]; then
        echo "  Leck-Muster in $name:"; head -5 "$t.treffer" | cut -c1-160 | sed 's/^/    /'; hit=1
    fi
    return "$hit"
}

BAD=0
while IFS= read -r -d '' f; do
    pruefe_datei "$f" "${f#$STAGE/}" || BAD=1
done < <(eigene_dateien "$APP")
[ "$BAD" = 0 ] || fehler "Angaben des Bau-Rechners oder Leck-Muster in der .app"

schritt "Abbild (.dmg)"
mkdir -p "$OUT"
DMG="$OUT/remotejoe-$LABEL-macos-aarch64.dmg"
DMGSRC="$STAGE/dmg"
mkdir -p "$DMGSRC"
cp -R "$APP" "$DMGSRC/"
ln -s /Applications "$DMGSRC/Programme"
# Hinweistext zum Installieren und zum ersten Start (deutsch und englisch, reiner Text) neben der App; Inhalt wie
# docs/INSTALLATION.md. Die Leck-Suche prüft ihn wie die eigenen Dateien.
cp "$ROOT/scripts/Installieren-macos.txt" "$DMGSRC/Installieren.txt"
pruefe_datei "$DMGSRC/Installieren.txt" "Installieren.txt" || fehler "Angaben des Bau-Rechners oder Leck-Muster in Installieren.txt"
rm -f "$DMG"
hdiutil create -quiet -volname "remotejoe $LABEL" -srcfolder "$DMGSRC" -fs HFS+ -format UDZO -ov "$DMG"
# Eigene Dateien im fertigen Abbild prüfen (eingehängt, nur lesend, nicht im Finder); bei Treffer wird es gelöscht.
MNT="$STAGE/dmg-pruefen"
mkdir -p "$MNT"
hdiutil attach -quiet -nobrowse -readonly -noautoopen -mountpoint "$MNT" "$DMG"
BAD=0
printf 'remotejoe %s\n' "$LABEL" > "$STAGE/volname.txt"
pruefe_datei "$STAGE/volname.txt" "Name des Abbilds" || BAD=1
while IFS= read -r -d '' f; do
    pruefe_datei "$f" "dmg:${f#$MNT/}" || BAD=1
done < <(eigene_dateien "$MNT/remotejoe.app")
[ -f "$MNT/Installieren.txt" ] || BAD=1
pruefe_datei "$MNT/Installieren.txt" "dmg:Installieren.txt" || BAD=1
hdiutil detach -quiet "$MNT"
[ "$BAD" = 0 ] || { rm -f "$DMG"; fehler "Angaben des Bau-Rechners oder Leck-Muster im Abbild (.dmg gelöscht)"; }
(cd "$OUT" && shasum -a 256 "$(basename "$DMG")" > "$(basename "$DMG").sha256")
echo "  $DMG"
echo "  Mindestfassung macOS $MINOS"

if [ -n "$EXT_OUT" ]; then
    schritt "Erweiterungen (plugins/, eigene Sperrdatei)"
    EXT_TARGET="$BAUABLAGE/macos-paket-erweiterungen"
    (cd "$ROOT/plugins" && CARGO_TARGET_DIR="$EXT_TARGET" cargo build --release --workspace --locked)
    mkdir -p "$EXT_OUT"
    for lib in "$EXT_TARGET"/release/librj_*_plugin.dylib; do
        name="$(basename "$lib")"
        dst="$EXT_OUT/$name"
        cp "$lib" "$dst"
        chmod u+w "$dst"
        install_name_tool -id "@rpath/$name" "$dst"
        # Qt kommt aus der .app (Contents/Frameworks über den rpath des Programms), nie ein zweites Mal von außen.
        otool -L "$dst" | tail -n +2 | awk '{print $1}' | grep "^$BREW/" | while read -r dep; do
            fw="$(printf '%s' "$dep" | sed -n 's#.*/\([^/]*\.framework/.*\)$#\1#p')"
            [ -n "$fw" ] || fehler "$name verweist auf $dep (keine Qt-Bibliothek)"
            install_name_tool -change "$dep" "@rpath/$fw" "$dst"
        done
        # Eigene Suchpfade der Erweiterung haben beim Auflösen von @rpath Vorrang vor denen des Programms: Ein
        # Homebrew-Suchpfad zöge ein zweites Qt in den Prozess. Darum entfernen.
        for r in $(rpaths "$dst"); do
            case "$r" in "$BREW"*) install_name_tool -delete_rpath "$r" "$dst" 2>/dev/null ;; esac
        done
        codesign --force --sign - "$dst"
        if otool -L "$dst" | grep -q "$BREW"; then fehler "$name verweist noch auf $BREW"; fi
        if rpaths "$dst" | grep -q "^$BREW"; then fehler "$name hat noch einen Suchpfad unter $BREW"; fi
        pruefe_datei "$dst" "$name" || fehler "Angaben des Bau-Rechners oder Leck-Muster in $name"
        echo "  $dst"
    done
    (cd "$EXT_OUT" && shasum -a 256 librj_*_plugin.dylib > SHA256SUMS)
fi

schritt "Fertig"
