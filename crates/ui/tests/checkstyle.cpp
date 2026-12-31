// Eigenständige Qt-Probe. Mit Qt6Widgets bauen und mit -platform offscreen starten.
#include "../cpp/checkstyle.h"
#include <QtWidgets/QApplication>
#include <QtWidgets/QCheckBox>
#include <QtWidgets/QTreeWidget>

static void check(bool dark, bool faint = false)
{
	QPalette pal = qApp->style()->standardPalette();
	pal.setColor(QPalette::Base, dark ? QColor("#141414") : QColor("#ffffff"));
	pal.setColor(QPalette::Text, dark ? Qt::white : Qt::black);
	pal.setColor(QPalette::Disabled, QPalette::Text, dark ? QColor("#aaaaaa") : QColor("#555555"));
	// Auch bei sehr blasser Systemfarbe müssen gesperrte Felder unterscheidbar bleiben.
	if (faint)
		pal.setColor(QPalette::Disabled, QPalette::Text, dark ? QColor("#474747") : QColor("#bebebe"));
	pal.setColor(QPalette::Highlight, dark ? QColor("#3d8fe0") : QColor("#0b5cad"));
	qApp->setPalette(pal);
	QCheckBox box;
	box.setTristate(true);
	box.show();
	QTreeWidget tree;
	tree.setHeaderHidden(true);
	tree.setIconSize(QSize(16, 16));
	auto* row = new QTreeWidgetItem(&tree, { QStringLiteral("Test") });
	QPixmap mark(16, 16);
	mark.fill(Qt::red);
	QIcon icon(mark);
	icon.addPixmap(mark, QIcon::Selected);
	row->setIcon(0, icon);
	tree.show();
	qApp->processEvents();

	QImage enabledEmpty;
	for (bool enabled : { true, false })
	{
		box.setEnabled(enabled);
		for (auto state : { Qt::Unchecked, Qt::PartiallyChecked, Qt::Checked })
		{
			box.setCheckState(state);
			QStyleOptionButton opt;
			opt.initFrom(&box);
			const QRect area = box.style()->subElementRect(QStyle::SE_CheckBoxIndicator, &opt, &box);
			const QImage image = box.grab(area).toImage();
			if (state == Qt::Unchecked)
			{
				if (enabled)
					enabledEmpty = image;
				else if (image == enabledEmpty)
					qFatal("Sperre am leeren Feld nicht erkennbar: dunkel=%d", dark);
			}
			if (state == Qt::PartiallyChecked)
			{
				// Der Strich liegt mittig und lässt oberhalb und unterhalb den Grund frei.
				for (int part : { 1, 2, 3 })
				{
					const int gray = qGray(image.pixel(image.width() / 2, part * image.height() / 4));
					if ((qAbs(gray - qGray(pal.base().color().rgb())) > 35) != (part == 2))
						qFatal("Teilauswahl ohne klaren Strich: dunkel=%d aktiv=%d", dark, enabled);
				}
			}
			int ink = 0, border = 0;
			const int inset = qCeil(2 * image.devicePixelRatio());
			const QRect inside = image.rect().adjusted(inset, inset, -inset, -inset);
			for (int y = 0; y < image.height(); ++y)
				for (int x = 0; x < image.width(); ++x)
					if (qAbs(qGray(image.pixel(x, y)) - qGray(pal.base().color().rgb())) > 35)
						(inside.contains(x, y) ? ink : border)++;
			if (!border || (state == Qt::Unchecked ? ink != 0 : ink < 4 || ink > inside.width() * inside.height() * 3 / 4))
				qFatal("Kontrollfeld nicht lesbar: dunkel=%d aktiv=%d Zustand=%d", dark, enabled, int(state));
		}
	}

	for (bool selected : { false, true })
	{
		row->setSelected(selected);
		QImage empty;
		for (auto state : { Qt::Unchecked, Qt::Checked })
		{
			row->setCheckState(0, state);
			qApp->processEvents();
			const auto image = tree.viewport()->grab(tree.visualItemRect(row)).toImage();
			int red = 0;
			for (int y = 0; y < image.height(); ++y)
				for (int x = 0; x < image.width(); ++x)
					if (image.pixelColor(x, y) == QColor(Qt::red))
						++red;
			if (red < 100 || image == empty)
				qFatal("Baumsymbol oder Haken fehlt: dunkel=%d Auswahl=%d", dark, selected);
			empty = image;
		}
	}
}

int main(int argc, char** argv)
{
	QApplication app(argc, argv);
	app.setStyle(new CheckStyle);
	app.setStyleSheet(QStringLiteral("QTreeView::item { min-height: 24px; padding: 0 2px; }"));
	check(false);
	check(true);
	check(false, true);
	check(true, true);
}
