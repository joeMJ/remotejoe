// Mindestbreite für Spalten (Kern und Erweiterungen, gleicher Code): Spalten mit Adressen, Namen, Versionen und
// Status werden nie abgeschnitten. `rjFitColumns` misst Kopf und Inhalt der gewählten Spalten und setzt die Breite
// mindestens darauf; zieht der Anwender eine solche Spalte schmaler, springt sie auf die Mindestbreite zurück.
// Nach jedem Neufüllen der Tabelle erneut aufrufen. Nur Kopfzeilen-Datei (inline).
#pragma once

#include <QtCore/QObject>
#include <QtCore/QPointer>
#include <QtCore/QVariant>
#include <QtWidgets/QAbstractItemView>
#include <QtWidgets/QHeaderView>
#include <QtWidgets/QTableView>
#include <QtWidgets/QTreeView>
#include <QtWidgets/QWidget>

#include <QtCore/QList>

namespace rjcol
{
inline QHeaderView* header(QAbstractItemView* v)
{
	if (auto* t = qobject_cast<QTreeView*>(v))
		return t->header();
	if (auto* t = qobject_cast<QTableView*>(v))
		return t->horizontalHeader();
	return nullptr;
}
} // namespace rjcol

/// Mindestbreite für die Spalten `cols` (leer: alle) setzen; `cap` begrenzt sehr lange Inhalte (0: ohne Grenze).
inline void rjFitColumns(QAbstractItemView* view, const QList<int>& cols = {}, int cap = 520)
{
	QHeaderView* h = rjcol::header(view);
	if (!h || !view->model())
		return;
	const int n = view->model()->columnCount();
	QList<int> list = cols;
	if (list.isEmpty())
		for (int c = 0; c < n; ++c)
			list << c;
	QVariantList mins;
	for (int c = 0; c < n; ++c)
		mins << 0;
	for (int c : list)
	{
		if (c < 0 || c >= n || h->isSectionHidden(c))
			continue;
		int need = qMax(h->sectionSizeHint(c), 0);
		// Über die Basisklasse: dort öffentlich, in QTreeView/QTableView geschützt überschrieben.
		need = qMax(need, static_cast<const QAbstractItemView*>(view)->sizeHintForColumn(c));
		// Eingebettete Elemente (z. B. Knöpfe „SSH“, „Konsole“) zählen mit; die Standardmessung kennt nur Text.
		const int rows = qMin(view->model()->rowCount(), 500);
		for (int r = 0; r < rows; ++r)
			if (QWidget* w = view->indexWidget(view->model()->index(r, c)))
				need = qMax(need, w->sizeHint().width());
		need += 12;
		if (cap > 0)
			need = qMin(need, cap);
		mins[c] = need;
		if (h->sectionResizeMode(c) != QHeaderView::Stretch && h->sectionSize(c) < need)
			h->resizeSection(c, need);
	}
	h->setProperty("rjMinCols", mins);
	if (!h->property("rjMinColsHooked").toBool())
	{
		h->setProperty("rjMinColsHooked", true);
		QObject::connect(h, &QHeaderView::sectionResized, h, [h](int c, int, int now) {
			const QVariantList m = h->property("rjMinCols").toList();
			if (c >= 0 && c < m.size() && now < m.at(c).toInt() && h->sectionResizeMode(c) == QHeaderView::Interactive)
				h->resizeSection(c, m.at(c).toInt());
		});
	}
}
