// Feste Text- und Statusfarben in hellen und dunklen Farbschemata. Farben im Code sind für hellen Grund gewählt; `rjInk` liefert
// auf dunklem Grund den helleren Partner. `rjRetone` färbt nach einem Palettenwechsel offene Seiten nach (das Hauptprogramm ruft
// es für alle Fenster auf, auch für die Seiten der Erweiterungen). Nur Kopfzeilen, keine Klassen der Schnittstelle.
#pragma once

#include <QtCore/QRegularExpression>
#include <QtCore/QSignalBlocker>
#include <QtCore/QString>
#include <functional>
#include <QtGui/QBrush>
#include <QtGui/QColor>
#include <QtGui/QGuiApplication>
#include <QtGui/QIcon>
#include <QtGui/QIconEngine>
#include <QtGui/QPainter>
#include <QtGui/QPalette>
#include <QtGui/QPixmap>
#include <QtGui/QTextBlock>
#include <QtGui/QTextCursor>
#include <QtGui/QTextDocument>
#include <QtWidgets/QLabel>
#include <QtWidgets/QListWidget>
#include <QtWidgets/QTableWidget>
#include <QtWidgets/QTextEdit>
#include <QtWidgets/QTreeWidget>

namespace rjtone
{
struct Pair
{
	QRgb light, dark;
};

/// Textfarben: heller Grund, dunkler Grund. Mehrere Partner sind erlaubt; beim Umrechnen gilt der erste.
inline constexpr Pair Inks[] = {
	{ 0xffc62828, 0xffef7070 }, { 0xffc62828, 0xffff6b6b }, { 0xffd32f2f, 0xfff27a7a }, { 0xffa32d2d, 0xffea8585 }, { 0xffb3261e, 0xfff28b82 }, { 0xffc03030, 0xffee7c7c },
	{ 0xffc02020, 0xfff07474 }, { 0xff791f1f, 0xfff0a0a0 }, { 0xff1565c0, 0xff7ab8f5 }, { 0xff0b5cad, 0xff6fb1f2 }, { 0xff185fa5, 0xff8cc0f2 }, { 0xff2a5aa0, 0xff8fb8ee },
	{ 0xff22528f, 0xff9cc3f0 }, { 0xff00796b, 0xff5fd0c0 }, { 0xff2e7d32, 0xff8fd694 }, { 0xff3b6d11, 0xffa5d06b }, { 0xff23793a, 0xff7fd69a }, { 0xff1b8a2a, 0xff7ddc8a },
	{ 0xff1a7544, 0xff33d17a }, { 0xffa64800, 0xffff7800 }, { 0xffa15c00, 0xfff0b054 }, { 0xffb26a00, 0xfff2b45e }, { 0xffba7517, 0xffefb050 }, { 0xff854f0b, 0xffe9b068 },
	{ 0xff9a5b08, 0xfff2c174 }, { 0xffc27c0e, 0xfff3b84a }, { 0xffc77700, 0xfff5b041 }, { 0xffc97b00, 0xfff0ad3c }, { 0xff8d6e63, 0xffc9aca2 }, { 0xff6d4c41, 0xffc7a59a },
	{ 0xff757575, 0xffa8a8a8 }, { 0xff808080, 0xffaaaaaa }, { 0xff6b6b6b, 0xffb0b0b0 }, { 0xff803caf, 0xffc79be6 },
	// Texte in Kästen.
	{ 0xff1f1f1f, 0xfff0f0f0 },
	{ 0xff555555, 0xffc4c4c4 },
	{ 0xff8c1d18, 0xfff2b0ab },
	{ 0xff8a1c14, 0xfff3b5b0 },
	{ 0xff7c1d1d, 0xfff4b6b6 },
	{ 0xff7a4706, 0xfff2cf98 },
	{ 0xff5d3503, 0xfff0d09c },
	{ 0xff6b5200, 0xfff0dc8c },
	{ 0xff4a3b00, 0xffefe2a6 },
	{ 0xff6b5a1e, 0xffd8c98a },
	{ 0xff22416e, 0xffa9c6ee },
	// Symbole im Baum und in Listen.
	{ 0xff1b6e20, 0xff8de292 },
	{ 0xff00838f, 0xff8ddbe2 },
	{ 0xff7a3e9d, 0xffc099d7 },
	{ 0xff8a5300, 0xffe2c08d },
	{ 0xff005f73, 0xff8dd4e2 },
	{ 0xffb03a00, 0xffe2a98d },
	{ 0xff3a4a8c, 0xff9aa6d5 },
	{ 0xff6a1b9a, 0xffc28de2 },
	{ 0xff00897b, 0xff8de2da },
	{ 0xff00695c, 0xff8de2d8 },
	{ 0xff5c6bc0, 0xff98a1d7 },
	{ 0xff37474f, 0xffabbcc4 },
	{ 0xff5f5e5a, 0xffb4b3ae }, { 0xffb37400, 0xfff0b548 },
};

/// Kästen und Tabellenzellen mit eigenem Grund (Prüfknöpfe, Stand-Plaketten, hervorgehobene Zeilen): Grund, Schrift und Rand.
inline constexpr Pair Boxes[] = {
	{ 0xffeaf3de, 0xff173404 }, { 0xff27500a, 0xffc0dd97 }, { 0xff97c459, 0xff639922 }, { 0xfffaeeda, 0xff412402 }, { 0xff633806, 0xfffac775 }, { 0xffef9f27, 0xffba7517 },
	{ 0xfffcebeb, 0xff501313 }, { 0xff791f1f, 0xfff7c1c1 }, { 0xffe6f1fb, 0xff0f2f4d }, { 0xff0c447c, 0xffb5d6f5 }, { 0xfffdf6c8, 0xff3d3600 }, { 0xff6e5a00, 0xffefe08a },
	{ 0xfff9dedc, 0xff4a1f1d },
	{ 0xffd98d87, 0xff8c4a45 },
	{ 0xffdde7f4, 0xff1d3350 },
	{ 0xffa9c0e0, 0xff4d6f9c },
	{ 0xfff8ecd6, 0xff43300f },
	{ 0xffe3c48a, 0xff8a6a2e },
	{ 0xffd99a3d, 0xffa8742a },
	{ 0xfff4f4f4, 0xff2a2a2a },
	{ 0xffd6d6d6, 0xff4c4c4c },
	{ 0xffc4c4c4, 0xff565656 },
	{ 0xfffbe3e1, 0xff4b211f },
	{ 0xffe2a09a, 0xff8f4f4a },
	{ 0xffdcefdf, 0xff1d3a24 },
	{ 0xff8cc79a, 0xff4f8a5c },
	{ 0xffe2a09b, 0xff8e4e49 },
	{ 0xffb9b9b9, 0xff5a5a5a },
	{ 0xfff2f7fd, 0xff1b2a3d },
	{ 0xffeef3fa, 0xff1e2a3a },
	{ 0xffc9d8ee, 0xff45597a },
	{ 0xfffffbe6, 0xff39330f },
	{ 0xffe3cf86, 0xff857530 },
	{ 0xfff9e1e1, 0xff4c2121 },
	{ 0xfffbeeb8, 0xff453a0c },
	{ 0xfff1f1f1, 0xff2b2b2b },
};

inline bool dark(const QPalette& p)
{
	return p.color(QPalette::Base).lightness() < 128;
}

template<std::size_t N>
QColor partner(const Pair (&table)[N], const QColor& c, bool toDark)
{
	for (const Pair& p : table)
		if ((toDark ? p.light : p.dark) == c.rgba())
			return QColor::fromRgba(toDark ? p.dark : p.light);
	return c;
}

/// Alle Farben `#rrggbb` eines Stylesheets oder HTML-Texts umrechnen.
template<std::size_t N>
QString swapped(const Pair (&table)[N], const QString& s, bool toDark)
{
	if (!s.contains(QLatin1Char('#')))
		return s;
	static const QRegularExpression re(QStringLiteral("#[0-9a-fA-F]{6}(?![0-9a-fA-F])"));
	QString out;
	qsizetype at = 0;
	for (auto i = re.globalMatch(s); i.hasNext();)
	{
		const auto m = i.next();
		const QColor c(m.captured());
		const QColor d = partner(table, c, toDark);
		out += s.mid(at, m.capturedStart() - at) + (d == c ? m.captured() : d.name());
		at = m.capturedEnd();
	}
	return out + s.mid(at);
}

/// Kasten mit Grund und Schrift: erst die Farben der Kästen, dann die übrigen Textfarben.
inline QString box(const QString& css, bool toDark)
{
	return swapped(Inks, swapped(Boxes, css, toDark), toDark);
}

inline bool hasGround(const QString& css)
{
	static const QRegularExpression ground(QStringLiteral("background(-color)?\\s*:\\s*#"));
	return css.contains(ground);
}

/// Steht das Widget auf einem Kasten mit festem Grund? Dessen Farben passen zueinander und bleiben. Kästen aus rjToneBox wechseln
/// mit und zählen nicht.
inline bool onFixedGround(const QWidget* w)
{
	for (; w; w = w->isWindow() ? nullptr : w->parentWidget())
	{
		if (w->property("rjTone").isValid())
			return false;
		if (hasGround(w->styleSheet()))
			return true;
	}
	return false;
}
/// Symbol, das bei jedem Zeichnen neu entsteht und so einem Palettenwechsel folgt.
class LiveIcon : public QIconEngine
{
public:
	explicit LiveIcon(std::function<QIcon()> make)
	  : m_make(std::move(make))
	{
	}
	void paint(QPainter* p, const QRect& rect, QIcon::Mode mode, QIcon::State state) override { m_make().paint(p, rect, Qt::AlignCenter, mode, state); }
	QPixmap pixmap(const QSize& size, QIcon::Mode mode, QIcon::State state) override { return m_make().pixmap(size, 1.0, mode, state); }
	QPixmap scaledPixmap(const QSize& size, QIcon::Mode mode, QIcon::State state, qreal scale) override { return m_make().pixmap(size / scale, scale, mode, state); }
	QSize actualSize(const QSize& size, QIcon::Mode mode, QIcon::State state) override { return m_make().actualSize(size, mode, state); }
	QIconEngine* clone() const override { return new LiveIcon(m_make); }

private:
	std::function<QIcon()> m_make;
};
} // namespace rjtone

/// Symbol aus `make`, das der Palette folgt.
inline QIcon rjLiveIcon(std::function<QIcon()> make)
{
	return QIcon(new rjtone::LiveIcon(std::move(make)));
}

/// Textfarbe für den aktuellen Grund.
inline QColor rjInk(const QColor& c)
{
	return rjtone::dark(QGuiApplication::palette()) ? rjtone::partner(rjtone::Inks, c, true) : c;
}
inline QBrush rjInk(const QBrush& b)
{
	return b;
}
/// Stylesheet oder HTML-Text ohne eigenen festen Grund mit Textfarben für den aktuellen Grund.
inline QString rjInk(const QString& css)
{
	return rjtone::dark(QGuiApplication::palette()) ? rjtone::swapped(rjtone::Inks, css, true) : css;
}

/// Grund, Rand oder Schrift eines Kastens aus der Tabelle der Kästen für den aktuellen Grund.
inline QColor rjFill(const QColor& c)
{
	return rjtone::dark(QGuiApplication::palette()) ? rjtone::partner(rjtone::Boxes, c, true) : c;
}

/// Kasten mit eigenem Grund; `css` in den Farben für helle Schemata, leer = keiner.
inline void rjToneBox(QWidget* w, const QString& css)
{
	w->setProperty("rjTone", css);
	w->setStyleSheet(rjtone::dark(QGuiApplication::palette()) ? rjtone::box(css, true) : css);
}

/// Offene Seiten unter `root` nach einem Palettenwechsel nachfärben: Einträge von Listen, Tabellen und Bäumen, Texte, Links und
/// einfarbige Symbole, deren Farbe beim Aufbau festgelegt wurde.
inline void rjRetone(QWidget* root, const QPalette& before, const QPalette& now)
{
	const bool dark = rjtone::dark(now), turned = dark != rjtone::dark(before);
	auto role = [&](const QColor& c) -> QColor {
		for (auto g : { QPalette::Active, QPalette::Disabled })
			for (auto r : { QPalette::Text, QPalette::WindowText, QPalette::ButtonText, QPalette::PlaceholderText, QPalette::Link, QPalette::Highlight })
				if (before.color(g, r).rgba() == c.rgba())
					return now.color(g, r);
		return c;
	};
	auto ink = [&](const QColor& c) -> QColor {
		if (turned)
			if (const QColor p = rjtone::partner(rjtone::Inks, c, dark); p != c)
				return p;
		return role(c);
	};
	// Neuer Grund eines Eintrags aus der Tabelle der Kästen; ungültig = unverändert.
	auto fill = [&](const QBrush& bg) -> QColor {
		if (!turned || bg.style() == Qt::NoBrush)
			return QColor();
		const QColor c = rjtone::partner(rjtone::Boxes, bg.color(), dark);
		return c == bg.color() ? QColor() : c;
	};
	// Neue Textfarbe eines Eintrags; ungültig = unverändert. Einträge mit anderem deckendem Grund bleiben.
	auto item = [&](const QBrush& fg, const QBrush& bg) -> QColor {
		if (fg.style() == Qt::NoBrush)
			return QColor();
		if (bg.style() != Qt::NoBrush && bg.color().alpha() == 255)
		{
			if (!fill(bg).isValid())
				return QColor();
			if (const QColor c = rjtone::partner(rjtone::Boxes, fg.color(), dark); c != fg.color())
				return c;
		}
		const QColor c = ink(fg.color());
		return c == fg.color() ? QColor() : c;
	};
	QList<QWidget*> all = root->findChildren<QWidget*>();
	all.prepend(root);
	for (QWidget* w : std::as_const(all))
	{
		if (const QVariant box = w->property("rjTone"); box.isValid())
		{
			rjToneBox(w, box.toString());
			continue;
		}
		if (const QString css = w->styleSheet(); turned && css.contains(QLatin1Char('#')) && !rjtone::hasGround(css))
			if (const QString n = rjtone::swapped(rjtone::Inks, css, dark); n != css && !rjtone::onFixedGround(w))
				w->setStyleSheet(n);
		if (auto* t = qobject_cast<QTableWidget*>(w))
		{
			const QSignalBlocker quiet(t);
			for (int r = 0; r < t->rowCount(); ++r)
				for (int c = 0; c < t->columnCount(); ++c)
					if (QTableWidgetItem* i = t->item(r, c))
					{
						const QColor n = item(i->foreground(), i->background()), g = fill(i->background());
						if (n.isValid())
							i->setForeground(n);
						if (g.isValid())
							i->setBackground(g);
					}
		}
		else if (auto* t = qobject_cast<QTreeWidget*>(w))
		{
			const QSignalBlocker quiet(t);
			for (QTreeWidgetItemIterator i(t); *i; ++i)
				for (int c = 0; c < t->columnCount(); ++c)
				{
					const QColor n = item((*i)->foreground(c), (*i)->background(c)), g = fill((*i)->background(c));
					if (n.isValid())
						(*i)->setForeground(c, n);
					if (g.isValid())
						(*i)->setBackground(c, g);
				}
		}
		else if (auto* t = qobject_cast<QListWidget*>(w))
		{
			const QSignalBlocker quiet(t);
			for (int r = 0; r < t->count(); ++r)
				if (const QColor n = item(t->item(r)->foreground(), t->item(r)->background()); n.isValid())
					t->item(r)->setForeground(n);
		}
		else if (auto* e = qobject_cast<QTextEdit*>(w); e && e->isReadOnly() && turned)
		{
			// Protokolle: Farben einzelner Stellen.
			for (QTextBlock b = e->document()->begin(); b.isValid(); b = b.next())
				for (auto f = b.begin(); !f.atEnd(); ++f)
				{
					const QTextFragment part = f.fragment();
					const QTextCharFormat had = part.charFormat();
					if (had.foreground().style() == Qt::NoBrush || had.background().style() != Qt::NoBrush)
						continue;
					const QColor n = rjtone::partner(rjtone::Inks, had.foreground().color(), dark);
					if (n == had.foreground().color())
						continue;
					QTextCursor c(e->document());
					c.setPosition(part.position());
					c.setPosition(part.position() + part.length(), QTextCursor::KeepAnchor);
					QTextCharFormat fmt;
					fmt.setForeground(n);
					c.mergeCharFormat(fmt);
				}
		}
		else if (auto* l = qobject_cast<QLabel*>(w))
		{
			if (const QPixmap px = l->pixmap(); !px.isNull())
			{
				// Einfarbiges Symbol in einer Farbe der alten Palette.
				const QImage im = px.toImage().convertToFormat(QImage::Format_ARGB32);
				// Farbe des deckendsten Pixels; halb durchsichtige Ränder sind gerundet.
				QRgb one = 0;
				for (int y = 0, best = 200; y < im.height(); ++y)
					for (int x = 0; x < im.width(); ++x)
						if (const QRgb p = im.pixel(x, y); qAlpha(p) > best)
						{
							best = qAlpha(p);
							one = p | 0xff000000;
						}
				bool mono = one != 0;
				for (int y = 0; mono && y < im.height(); ++y)
					for (int x = 0; mono && x < im.width(); ++x)
						if (const QRgb p = im.pixel(x, y); qAlpha(p) > 200)
						{
							const QRgb q = p | 0xff000000;
							mono = qAbs(qRed(q) - qRed(one)) < 4 && qAbs(qGreen(q) - qGreen(one)) < 4 && qAbs(qBlue(q) - qBlue(one)) < 4;
						}
				if (const QColor had = QColor::fromRgba(one), n = ink(had); mono && n != had && !rjtone::onFixedGround(l))
				{
					QPixmap tinted = px;
					QPainter p(&tinted);
					p.setCompositionMode(QPainter::CompositionMode_SourceIn);
					p.fillRect(QRect(QPoint(), tinted.deviceIndependentSize().toSize() + QSize(1, 1)), n);
					p.end();
					l->setPixmap(tinted);
				}
				continue;
			}
			const QString had = l->text();
			if (had.isEmpty() || l->textFormat() == Qt::PlainText || !had.contains(QLatin1Char('<')))
				continue;
			const QString text = turned && !rjtone::onFixedGround(l) ? rjtone::swapped(rjtone::Inks, had, dark) : had;
			// Links nehmen ihre Farbe nur beim Setzen des Texts aus der Palette.
			if (text != had || had.contains(QLatin1String("<a ")))
			{
				l->clear();
				l->setText(text);
			}
		}
	}
}
