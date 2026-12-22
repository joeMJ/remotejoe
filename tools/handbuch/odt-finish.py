#!/usr/bin/env python3
"""Schliff fuer ein mit pandoc erzeugtes Handbuch (ueber LibreOffice/UNO): Kapitelnummern,
Inhaltsverzeichnis, neue Seite vor Inhaltsverzeichnis und jedem Kapitel, Seitenzahl in der Fusszeile,
Kopfzeile \u201eremotejoe advanced\u201c fuer advanced-Kapitel; schreibt ODT und PDF.
Aufruf: odt-finish.py <eingabe.odt> <ausgabe.odt> <ausgabe.pdf> "<Titel der Fusszeile>" "<Version>" <kapitel|alle>
  kapitel: Kapitel/Abschnitte mit \u201e [advanced]\u201c am Ende der Ueberschrift werden gekennzeichnet
  alle:    jede Seite traegt die Kopfzeile (Erweiterungshandbuch)
Gestaltung zusaetzlich: Tabellen mit Gitter und schattierter Kopfzeile, Abstand um Bilder, abgesetzte
Ueberschriften, Symbol vor jeder Kapitelueberschrift (Ebene 1). Symbole: tools/handbuch/symbole.json und weitere
JSON-Dateien aus der Umgebungsvariable ODT_SYMBOLE (durch ":" getrennt); Werte = Dateiname in crates/ui/res/fa.
Hinter dem Inhaltsverzeichnis steht der rot umrandete Hinweis aus docs/handbuch/hinweis-verantwortung.md.
"""
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time

import uno
from com.sun.star.beans import PropertyValue
from com.sun.star.style.BreakType import PAGE_BEFORE
from com.sun.star.style.NumberingType import ARABIC
from com.sun.star.style.TabAlign import RIGHT
from com.sun.star.style import TabStop
from com.sun.star.table import BorderLine2
from com.sun.star.text.ControlCharacter import PARAGRAPH_BREAK
from com.sun.star.text.TextContentAnchorType import AS_CHARACTER


HEAD_FONT = "Inter"          # Ueberschriften fett in Navy
CODE_FONT = "DejaVu Sans Mono"
BODY_FONT = "Inter"
NAVY = 0x0B1F37   # Navy der Projektseite
GRID = 0xA7B1BF   # Gitterlinien der Tabellen
HEAD_BG = 0xE3E8EF   # Kopfzeile der Tabellen
HERE = os.path.dirname(os.path.abspath(__file__))
HINWEIS = os.path.join(HERE, "..", "..", "docs", "handbuch", "hinweis-verantwortung.md")   # Kasten hinter dem Inhaltsverzeichnis
ROT = 0xC62828
WARNDREIECK = ('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 58"><path d="M32 4 L60 53 L4 53 Z" fill="#FFD21F" '
               'stroke="#1A1A1A" stroke-width="4" stroke-linejoin="round"/><path d="M32 20 L32 37" stroke="#1A1A1A" '
               'stroke-width="6" stroke-linecap="round"/><circle cx="32" cy="46" r="3.4" fill="#1A1A1A"/></svg>')
FA_DIR = os.path.join(HERE, "..", "..", "crates", "ui", "res", "fa")


def pv(name, value):
    p = PropertyValue()
    p.Name, p.Value = name, value
    return p


src, dst_odt, dst_pdf = (os.path.abspath(a) for a in sys.argv[1:4])
FOOT_TITLE, FOOT_VERSION = sys.argv[4], sys.argv[5]
MODE = sys.argv[6] if len(sys.argv) > 6 else "kapitel"
MARK = " [advanced]"
HEAD_TEXT = "remotejoe advanced"
PAGE_WORD = "Seite"
profile = tempfile.mkdtemp(prefix="lo-profile-")
work = os.path.join(profile, "arbeit.odt")
shutil.copy(src, work)
src = work
port = 2002 + os.getpid() % 5000
proc = subprocess.Popen(
    ["soffice", "--headless", "--invisible", "--norestore", f"-env:UserInstallation=file://{profile}",
     f"--accept=socket,host=127.0.0.1,port={port};urp;"],
    stdout=subprocess.DEVNULL, stderr=None if os.environ.get("ODT_DEBUG") else subprocess.DEVNULL)
try:
    ctx = uno.getComponentContext()
    resolver = ctx.ServiceManager.createInstanceWithContext("com.sun.star.bridge.UnoUrlResolver", ctx)
    for _ in range(100):
        try:
            remote = resolver.resolve(f"uno:socket,host=127.0.0.1,port={port};urp;StarOffice.ComponentContext")
            break
        except Exception:
            time.sleep(0.3)
    else:
        raise SystemExit("LibreOffice nicht erreichbar")
    desktop = remote.ServiceManager.createInstanceWithContext("com.sun.star.frame.Desktop", remote)
    doc = None
    for _ in range(20):
        doc = desktop.loadComponentFromURL(uno.systemPathToFileUrl(src), "_blank", 0, (pv("Hidden", True),))
        if doc is not None:
            break
        time.sleep(0.5)
    if doc is None:
        raise SystemExit(f"konnte {src} nicht laden")

    # Kapitelnummern 1 / 1.1 / 1.1.1
    rules = doc.ChapterNumberingRules
    # ListFormat zusaetzlich zu ParentNumbering: LibreOffice 24.2 zeigt die Nummern der Oberkapitel nur damit.
    formats = ("%1%", "%1%.%2%", "%1%.%2%.%3%")
    for lvl in range(3):
        uno.invoke(rules, "replaceByIndex", (lvl, uno.Any("[]com.sun.star.beans.PropertyValue", (
            pv("NumberingType", ARABIC), pv("ParentNumbering", lvl + 1), pv("Suffix", ""), pv("Prefix", ""),
            pv("ListFormat", formats[lvl])))))
    styles = doc.StyleFamilies.getByName("ParagraphStyles")
    for i, name in enumerate(("Heading 1", "Heading 2", "Heading 3"), start=1):
        if styles.hasByName(name):
            styles.getByName(name).OutlineLevel = i
    styles.getByName("Heading 1").BreakType = PAGE_BEFORE   # jedes Kapitel auf neuer Seite

    # Schriften: Ueberschriften wie die Wortmarke der Projektseite (Courier Prime Bold),
    # Fliesstext Inter (beide SIL Open Font License)
    def font(style, name, bold=None):
        if not styles.hasByName(style):
            return
        st = styles.getByName(style)
        for pre in ("CharFontName", "CharFontNameAsian", "CharFontNameComplex"):
            st.setPropertyValue(pre, name)
        if bold is not None:
            st.CharWeight = 150.0 if bold else 100.0
            st.CharColor = NAVY
            st.CharPosture = uno.Enum("com.sun.star.awt.FontSlant", "NONE")   # keine Kursivschrift in Ueberschriften
    font("Standard", BODY_FONT)
    for name in ("Text body", "First paragraph", "Body Text", "First Paragraph", "Compact", "Table Contents", "Footer", "Header",
                 "List 1", "List Bullet", "Definition", "Definition Term", "Definition Term", "Block Text", "Footnote"):
        font(name, BODY_FONT)
    for name in ("Title", "Subtitle", "Heading", "Heading 1", "Heading 2", "Heading 3", "Heading 4", "Contents Heading",
                 "Index Heading"):
        font(name, HEAD_FONT, bold=True)
    for name in ("Subtitle",):
        font(name, HEAD_FONT, bold=False)

    for name in ("Preformatted Text", "Source Code"):
        if styles.hasByName(name):
            st = styles.getByName(name)
            for pre in ("CharFontName", "CharFontNameAsian", "CharFontNameComplex"):
                st.setPropertyValue(pre, CODE_FONT)
            st.CharHeight = 7.5
            st.CharWeight = 100.0
            st.CharPosture = uno.Enum("com.sun.star.awt.FontSlant", "NONE")
            st.CharColor = 0x222222
            st.ParaBottomMargin = 0
    # Fusszeile: links Titel und Version, rechtsbuendig die Seitennummer, darueber eine Linie in Navy.
    # Zweite Seitenvorlage (ADV) mit gleicher Fusszeile und Kopfzeile „remotejoe advanced“ (rechtsbuendig, Navy).
    page_styles = doc.StyleFamilies.getByName("PageStyles")
    base_name = doc.CurrentController.getViewCursor().PageStyleName
    base = page_styles.getByName(base_name)
    # Vorhandene Seitenvorlage „Index“ von LibreOffice als Vorlage fuer advanced-Kapitel (eine neu eingefuegte
    # Seitenvorlage liess LibreOffice beim Zugriff wiederholt abstuerzen); Folgevorlage ist sie selbst.
    ADV = "Index"
    adv = page_styles.getByName(ADV)
    adv.FollowStyle = ADV
    for prop in ("Width", "Height", "LeftMargin", "RightMargin", "TopMargin", "BottomMargin"):
        adv.setPropertyValue(prop, base.getPropertyValue(prop))

    def navy_line():
        line = BorderLine2()
        line.Color, line.OuterLineWidth, line.LineWidth, line.LineStyle = NAVY, 18, 18, 0
        return line

    def right_tab(page):
        tab = TabStop()
        tab.Position = page.Width - page.LeftMargin - page.RightMargin
        tab.Alignment = RIGHT
        tab.FillChar = " "
        return tab

    def footer(page):
        page.FooterIsOn = True
        page.FooterHeight = 900
        page.FooterBodyDistance = 400
        page.FooterIsDynamicHeight = True
        page.FooterTopBorder = navy_line()
        page.FooterBorderDistance = 150
        foot = page.FooterText
        foot.setString("")
        cur = foot.createTextCursor()
        cur.CharFontName = BODY_FONT
        cur.CharHeight = 9
        cur.CharColor = 0x333333
        foot.insertString(cur, f"{FOOT_TITLE}  \u00b7  {FOOT_VERSION}\t{PAGE_WORD} ", False)
        field = doc.createInstance("com.sun.star.text.TextField.PageNumber")
        field.NumberingType = ARABIC
        foot.insertTextContent(foot.getEnd(), field, False)
        cur.ParaTabStops = (right_tab(page),)

    def header(page):
        page.HeaderIsOn = True
        page.HeaderIsDynamicHeight = True
        page.HeaderBodyDistance = 300
        page.HeaderBottomBorder = navy_line()
        page.HeaderBorderDistance = 100
        head = page.HeaderText
        head.setString("")
        cur = head.createTextCursor()
        for pre in ("CharFontName", "CharFontNameAsian", "CharFontNameComplex"):
            cur.setPropertyValue(pre, HEAD_FONT)
        cur.CharHeight = 9
        cur.CharWeight = 150.0
        cur.CharColor = NAVY
        cur.ParaTabStops = (right_tab(page),)
        head.insertString(cur, "\t" + HEAD_TEXT, False)

    footer(base)
    footer(adv)
    header(adv)
    if MODE == "alle":
        header(base)

    # Kennzeichnung „[advanced]“ in Ueberschriften: Ebene 1 -> Seitenvorlage ADV ab diesem Kapitel (das naechste
    # Kapitel ohne Kennzeichnung kehrt zur Grundvorlage zurueck); Ebene 2/3 -> sichtbare Kennzeichnung hinter der Ueberschrift.
    text = doc.Text
    enum = text.createEnumeration()
    in_adv = False
    while enum.hasMoreElements():
        par = enum.nextElement()
        if not par.supportsService("com.sun.star.text.Paragraph"):
            continue
        style = par.ParaStyleName
        if not style.startswith("Heading"):
            continue
        s = par.getString()
        marked = s.endswith(MARK)
        if marked:
            cur = text.createTextCursorByRange(par.getEnd())
            cur.goLeft(len(MARK), True)
            cur.setString("")
        if style == "Heading 1":
            if marked and MODE != "alle":
                par.PageDescName = ADV
                in_adv = True
            elif in_adv:
                par.PageDescName = base_name
                in_adv = False
        elif marked and MODE != "alle":
            cur = text.createTextCursorByRange(par.getEnd())
            text.insertString(cur, "  ", False)
            cur = text.createTextCursorByRange(par.getEnd())
            text.insertString(cur, "advanced", False)
            cur.goLeft(len("advanced"), True)
            cur.CharHeight = 8
            cur.CharColor = NAVY
            cur.CharWeight = 150.0

    # Ueberschriften absetzen: Ebene 1 mit Linie in Navy darunter, Ebene 2/3 mit mehr Abstand davor.
    def line(width, color):
        b = BorderLine2()
        b.Color, b.OuterLineWidth, b.LineWidth = color, width, width
        return b
    for name, top, bottom in (("Heading 1", 0, 350), ("Heading 2", 700, 200), ("Heading 3", 450, 150)):
        if styles.hasByName(name):
            st = styles.getByName(name)
            if top:
                st.ParaTopMargin = top
            st.ParaBottomMargin = bottom
    if styles.hasByName("Heading 1"):
        h1 = styles.getByName("Heading 1")
        h1.BottomBorder = line(35, NAVY)
        h1.BottomBorderDistance = 120

    # Tabellen: duennes Gitter, Kopfzeile hellgrau hinterlegt und fett, etwas Innenabstand.
    tables = doc.TextTables
    for i in range(tables.getCount()):
        t = tables.getByIndex(i)
        g = line(18, GRID)
        tb = t.TableBorder2
        for side in ("TopLine", "BottomLine", "LeftLine", "RightLine", "HorizontalLine", "VerticalLine"):
            setattr(tb, side, g)
            setattr(tb, "Is" + side + "Valid", True)
        tb.Distance, tb.IsDistanceValid = 100, True
        t.TableBorder2 = tb
        t.TopMargin, t.BottomMargin = 200, 250
        # Spaltenbreiten nach Inhalt (laengster Zellentext je Spalte), je Spalte mindestens 18 %, hoechstens 60 %.
        cols = t.getColumns().getCount()
        if 2 <= cols <= 4:
            longest = [1] * cols
            for name in t.getCellNames():
                col = ord(name.rstrip("0123456789")[-1]) - ord("A")
                if 0 <= col < cols:
                    longest[col] = max(longest[col], min(len(t.getCellByName(name).getString()), 160))
            share = [min(max(x / sum(longest), 0.18), 0.60) for x in longest]
            share = [x / sum(share) for x in share]
            total = t.TableColumnRelativeSum
            seps = list(t.TableColumnSeparators)
            if len(seps) == cols - 1:
                pos = 0
                for i, sep in enumerate(seps):
                    pos += int(share[i] * total)
                    sep.Position = pos
                t.TableColumnSeparators = tuple(seps)
        rows = t.getRows()
        if rows.getCount() > 0:
            rows.getByIndex(0).BackColor = HEAD_BG
            for name in t.getCellNames():
                cell = t.getCellByName(name)
                if name.rstrip("0123456789") and name[len(name.rstrip("0123456789")):] == "1":
                    cur = cell.createTextCursor()
                    cur.gotoEnd(True)
                    cur.CharWeight = 150.0

    # Bilder nicht direkt am Text: Abstand ueber und unter jedem Absatz mit Bild.
    graphics = doc.GraphicObjects
    for i in range(graphics.getCount()):
        try:
            anchor = graphics.getByIndex(i).getAnchor()
            cur = anchor.getText().createTextCursorByRange(anchor)
            cur.ParaTopMargin = max(cur.ParaTopMargin, 400)
            cur.ParaBottomMargin = max(cur.ParaBottomMargin, 400)
        except Exception:
            pass

    # Symbol vor jeder Kapitelueberschrift (Ebene 1), in Navy eingefaerbt.
    symbole = {}
    for f in [os.path.join(HERE, "symbole.json")] + [x for x in os.environ.get("ODT_SYMBOLE", "").split(":") if x]:
        if os.path.exists(f):
            symbole.update(json.load(open(f, encoding="utf-8")))
    provider = remote.ServiceManager.createInstanceWithContext("com.sun.star.graphic.GraphicProvider", remote)
    def symbol(name):
        quelle = os.path.join(FA_DIR, name + ".svg")
        if not os.path.exists(quelle):
            return None
        ziel = os.path.join(profile, "sym-" + name + ".svg")
        svg = open(quelle, encoding="utf-8").read().replace("<path ", '<path fill="#%06X" ' % NAVY)
        open(ziel, "w", encoding="utf-8").write(svg)
        return provider.queryGraphic((pv("URL", uno.systemPathToFileUrl(ziel)),))
    if symbole:
        text = doc.Text
        enum = text.createEnumeration()
        while enum.hasMoreElements():
            par = enum.nextElement()
            if not par.supportsService("com.sun.star.text.Paragraph") or par.ParaStyleName != "Heading 1":
                continue
            name = symbole.get(par.getString().strip())
            gr = symbol(name) if name else None
            if gr is None:
                continue
            obj = doc.createInstance("com.sun.star.text.TextGraphicObject")
            obj.Graphic = gr
            obj.AnchorType = AS_CHARACTER
            obj.Width, obj.Height = 650, 650
            obj.VertOrient = 2   # mittig zur Zeile
            text.insertString(text.createTextCursorByRange(par.getStart()), "  ", False)
            text.insertTextContent(text.createTextCursorByRange(par.getStart()), obj, False)

    # Inhaltsverzeichnis: vor dem ersten Kapitel einfuegen (pandocs eigenes bleibt aus), neue Seite davor
    text = doc.Text
    enum = text.createEnumeration()
    first = None
    while enum.hasMoreElements():
        par = enum.nextElement()
        if par.supportsService("com.sun.star.text.Paragraph") and par.ParaStyleName == "Heading 1":
            first = par
            break
    if first is not None:
        ix = doc.createInstance("com.sun.star.text.ContentIndex")
        ix.Title = "Inhaltsverzeichnis"
        ix.Level = 2
        ix.CreateFromOutline = True
        cur = text.createTextCursorByRange(first.getStart())
        text.insertTextContent(cur, ix, False)
        ix.update()
        # Seitenumbruch vor dem Verzeichnis, Kapitel 1 beginnt danach wieder neu (Stil Heading 1)
        cur2 = text.createTextCursorByRange(ix.Anchor.getStart())
        cur2.BreakType = PAGE_BEFORE

        # Hinweiskasten hinter dem Verzeichnis: Tabelle mit einer Zelle, eigene Seite, nicht teilbar.
        absaetze = [a.strip() for a in open(HINWEIS, encoding="utf-8").read().split("\n\n") if a.strip()]
        text.insertControlCharacter(text.createTextCursorByRange(first.getStart()), PARAGRAPH_BREAK, False)
        enum = text.createEnumeration()
        leer = None
        while enum.hasMoreElements():
            par = enum.nextElement()
            if par.supportsService("com.sun.star.text.Paragraph") and par.ParaStyleName == "Heading 1":
                leer = par
                break
        leer.ParaStyleName = "Standard"
        box = doc.createInstance("com.sun.star.text.TextTable")
        box.initialize(1, 1)
        text.insertTextContent(text.createTextCursorByRange(leer.getStart()), box, False)
        box.BreakType = PAGE_BEFORE
        box.Split = False
        box.getRows().getByIndex(0).IsSplitAllowed = False
        tb = box.TableBorder2
        for side in ("TopLine", "BottomLine", "LeftLine", "RightLine"):
            setattr(tb, side, line(88, ROT))
            setattr(tb, "Is" + side + "Valid", True)
        tb.Distance, tb.IsDistanceValid = 400, True
        box.TableBorder2 = tb
        zelle = box.getCellByName("A1")
        for n, a in enumerate(absaetze):
            if n:
                zelle.insertControlCharacter(zelle.getEnd(), PARAGRAPH_BREAK, False)
            kopf = a.startswith("# ")
            fett, rest = ("", a[2:]) if kopf else a[2:].split("**", 1) if a.startswith("**") else ("", a)
            for stueck, dick in ((fett, True), (rest, kopf)):
                if not stueck:
                    continue
                cur = zelle.createTextCursorByRange(zelle.getEnd())
                zelle.insertString(cur, stueck, False)
                cur = zelle.createTextCursorByRange(zelle.getEnd())
                cur.goLeft(len(stueck), True)
                cur.CharFontName = HEAD_FONT if kopf else BODY_FONT
                cur.CharWeight = 150.0 if dick else 100.0
                cur.CharHeight = 14 if kopf else 10.5
                cur.CharColor = ROT if kopf else 0x000000
                cur.ParaTopMargin = 0
                cur.ParaBottomMargin = 350 if kopf else 250 if n + 1 < len(absaetze) else 0
        svg = os.path.join(profile, "warndreieck.svg")
        open(svg, "w", encoding="utf-8").write(WARNDREIECK)
        obj = doc.createInstance("com.sun.star.text.TextGraphicObject")
        obj.Graphic = provider.queryGraphic((pv("URL", uno.systemPathToFileUrl(svg)),))
        obj.AnchorType = AS_CHARACTER
        obj.Width, obj.Height = 900, 816
        obj.VertOrient = 2   # mittig zur Zeile
        zelle.insertString(zelle.getStart(), "  ", False)
        zelle.insertTextContent(zelle.getStart(), obj, False)
    doc.refresh()
    idx = doc.DocumentIndexes
    for i in range(idx.getCount()):
        idx.getByIndex(i).update()

    doc.storeToURL(uno.systemPathToFileUrl(dst_odt), (pv("FilterName", "writer8"),))
    # Bilder im PDF als JPEG (Qualitaet 85) statt verlustfrei: deutlich kleinere Datei, Auflösung bleibt.
    # ODT_PDF_DPI (Vorgabe 150): Bildschirmfotos auf diese Aufloesung verkleinern (0 = nicht verkleinern).
    dpi = int(os.environ.get("ODT_PDF_DPI", "150") or 0)
    fd = uno.Any("[]com.sun.star.beans.PropertyValue",
                 (pv("UseLosslessCompression", False), pv("Quality", 85),
                  pv("ReduceImageResolution", dpi > 0), pv("MaxImageResolution", dpi or 300)))
    doc.storeToURL(uno.systemPathToFileUrl(dst_pdf), (pv("FilterName", "writer_pdf_Export"), pv("FilterData", fd)))
    doc.close(True)
finally:
    try:
        desktop.terminate()
    except Exception:
        pass
    proc.terminate()
