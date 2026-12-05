#pragma once
// Eigene Symbole für Ziele und Ordner: Auswahlfenster (eingebaute Auswahl aus Font Awesome Free, CC BY 4.0, und
// eigene Dateien aus dem Ordner „symbole/“ des Datenordners) und Zeichnen einer Symbolangabe.
// Angaben: „fa:<Name>“ (eingebaut, „r-“ = Umrissform) oder „eigen:<Datei>“ (SVG/PNG des Anwenders).

#include <QColor>
#include <QJsonObject>
#include <QString>
#include <functional>

class QPainter;
class QRectF;
class QWidget;

/// Ordner der eigenen Symbole (aus den Einstellungen der Darstellung, siehe `symbols_dir`).
void rjSetSymbolsDir(const QString& dir);
QString rjSymbolsDir();

/// Farbe einer wählbaren Symbolfarbe im aktuellen Design (blue, green, …); ungültig, wenn unbekannt.
QColor rjIconSlotColor(const QString& slot);

/// Zeichnet die Angabe in `rect`: eingebaute Symbole in `color`, eigene Dateien unverändert. `false`, wenn die
/// Angabe ungültig ist oder die Datei fehlt (dann zeichnet der Aufrufer sein Standardsymbol).
bool rjPaintSymbol(QPainter* p, const QRectF& rect, const QString& spec, const QColor& color);

/// Lesbarer Name einer Angabe (für Knöpfe und Hinweise).
QString rjSymbolLabel(const QString& spec);

/// Auswahlfenster. `call` erreicht den Kern (Operation „symbols“); `current` ist die bisherige Angabe, `slot` die
/// gewählte Farbe (Vorschau). Liefert die neue Angabe oder einen leeren Text bei „Abbrechen“.
QString rjPickSymbol(QWidget* parent, const std::function<QJsonObject(const QJsonObject&)>& call, const QString& current, const QString& slot);

/// Namen der wählbaren Farben und ihre Anzeige (Reihenfolge wie im Kern).
struct RjColorSlot
{
	const char* name;
	const char* label;
};
extern const RjColorSlot kRjColorSlots[8];
