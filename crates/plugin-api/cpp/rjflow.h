// Umbrechende Zeile (Kern und Erweiterungen, gleicher Code): Knöpfe, Kacheln oder Plaketten stehen nebeneinander und
// rutschen bei schmalen Fenstern in die nächste Zeile, statt die Seite zu verbreitern. Elemente mit `addRight`
// stehen rechtsbündig (wie nach `addStretch` in einer QHBoxLayout); mit `setFill(true)` teilen sich die Elemente jeder
// Zeile die freie Breite (Kacheln). Nur Kopfzeilen-Datei (inline).
#pragma once

#include <QtCore/QList>
#include <QtCore/QRect>
#include <QtGui/QResizeEvent>
#include <QtWidgets/QLayout>
#include <QtWidgets/QWidget>

class RjFlowRow : public QWidget
{
public:
	explicit RjFlowRow(QWidget* parent = nullptr, int spacing = 6)
	  : QWidget(parent)
	  , m_spacing(spacing)
	{
		setSizePolicy(QSizePolicy::Preferred, QSizePolicy::Fixed);
	}

	void addLeft(QWidget* w) { add(w, false); }
	void addRight(QWidget* w) { add(w, true); }
	/// Freie Breite je Zeile auf die Elemente verteilen (nur linke Elemente).
	void setFill(bool on)
	{
		m_fill = on;
		relayout();
	}

	QSize minimumSizeHint() const override
	{
		int w = 0;
		for (const Item& i : m_items)
			if (!i.w->isHidden())
				w = qMax(w, i.w->minimumSizeHint().expandedTo(i.w->minimumSize()).width());
		return QSize(w, layoutRows(qMax(w, width()), false));
	}
	QSize sizeHint() const override
	{
		int w = 0;
		for (const Item& i : m_items)
			if (!i.w->isHidden())
				w += hint(i.w).width() + m_spacing;
		return QSize(qMax(0, w - m_spacing), layoutRows(qMax(1, width()), false));
	}
	bool hasHeightForWidth() const override { return true; }
	int heightForWidth(int w) const override { return layoutRows(w, false); }

	/// Nach dem Ein- oder Ausblenden von Elementen aufrufen.
	void relayout()
	{
		const int h = layoutRows(qMax(1, width()), true);
		if (h != minimumHeight() || h != maximumHeight())
		{
			setMinimumHeight(h);
			setMaximumHeight(h);
		}
	}

protected:
	void resizeEvent(QResizeEvent* e) override
	{
		QWidget::resizeEvent(e);
		relayout();
	}
	bool event(QEvent* e) override
	{
		// Ein- oder ausgeblendete Kinder (z. B. bedingte Knöpfe) neu anordnen.
		if (e->type() == QEvent::LayoutRequest)
			relayout();
		return QWidget::event(e);
	}

private:
	struct Item
	{
		QWidget* w;
		bool right;
	};
	QList<Item> m_items;
	int m_spacing;
	bool m_fill = false;

	static QSize hint(QWidget* w) { return w->sizeHint().expandedTo(w->minimumSize()).boundedTo(w->maximumSize()); }

	void add(QWidget* w, bool right)
	{
		w->setParent(this);
		w->show();
		m_items.append({ w, right });
		relayout();
	}

	// Zeilen bilden: linke Elemente fließen, rechte folgen als Block; passt der Block nicht mehr in die letzte Zeile,
	// beginnt er eine eigene (rechtsbündig). Gibt die Gesamthöhe zurück.
	int layoutRows(int width, bool apply) const
	{
		QList<QList<QWidget*>> rows;
		QList<QWidget*> cur;
		int x = 0;
		auto push = [&] {
			if (!cur.isEmpty())
				rows.append(cur);
			cur.clear();
			x = 0;
		};
		QList<QWidget*> rights;
		int rightW = 0;
		for (const Item& i : m_items)
		{
			if (i.w->isHidden())
				continue;
			const int w = qMin(hint(i.w).width(), width);
			if (i.right)
			{
				rights << i.w;
				rightW += w + (rights.size() > 1 ? m_spacing : 0);
				continue;
			}
			if (!cur.isEmpty() && x + m_spacing + w > width)
				push();
			x += (cur.isEmpty() ? 0 : m_spacing) + w;
			cur << i.w;
		}
		const bool rightsOwnRow = !rights.isEmpty() && (cur.isEmpty() ? false : x + m_spacing * 3 + rightW > width);
		push();
		const int leftRows = int(rows.size());
		int y = 0;
		for (int r = 0; r < leftRows; ++r)
		{
			const QList<QWidget*>& row = rows.at(r);
			const bool withRights = r == leftRows - 1 && !rights.isEmpty() && !rightsOwnRow;
			int h = 0, used = 0;
			for (QWidget* w : row)
			{
				h = qMax(h, hint(w).height());
				used += qMin(hint(w).width(), width);
			}
			if (withRights)
				for (QWidget* w : rights)
					h = qMax(h, hint(w).height());
			used += m_spacing * qMax(0, int(row.size()) - 1);
			const int avail = width - (withRights ? rightW + m_spacing * 3 : 0);
			const int extra = m_fill && avail > used ? (avail - used) / qMax(1, int(row.size())) : 0;
			if (apply)
			{
				int xx = 0;
				for (QWidget* w : row)
				{
					const int ww = qMin(hint(w).width(), width) + extra;
					w->setGeometry(QRect(xx, y + (h - hint(w).height()) / 2, ww, m_fill ? h : hint(w).height()));
					xx += ww + m_spacing;
				}
				if (withRights)
					placeRights(rights, width, y, h);
			}
			y += h + m_spacing;
		}
		if (!rights.isEmpty() && (rightsOwnRow || leftRows == 0))
		{
			// Rechter Block in eigener Zeile; ist er breiter als die Zeile, fließt er selbst rechtsbündig weiter.
			QList<QList<QWidget*>> rrows;
			QList<QWidget*> rc;
			int rx = 0;
			for (QWidget* w : rights)
			{
				const int ww = qMin(hint(w).width(), width);
				if (!rc.isEmpty() && rx + m_spacing + ww > width)
				{
					rrows << rc;
					rc.clear();
					rx = 0;
				}
				rx += (rc.isEmpty() ? 0 : m_spacing) + ww;
				rc << w;
			}
			rrows << rc;
			for (const QList<QWidget*>& row : rrows)
			{
				int h = 0;
				for (QWidget* w : row)
					h = qMax(h, hint(w).height());
				if (apply)
					placeRights(row, width, y, h);
				y += h + m_spacing;
			}
		}
		return qMax(0, y - m_spacing);
	}

	void placeRights(const QList<QWidget*>& row, int width, int y, int h) const
	{
		int xx = width;
		for (int k = int(row.size()) - 1; k >= 0; --k)
		{
			QWidget* w = row.at(k);
			const int ww = qMin(hint(w).width(), width);
			xx -= ww;
			w->setGeometry(QRect(xx, y + (h - hint(w).height()) / 2, ww, hint(w).height()));
			xx -= m_spacing;
		}
	}
};
