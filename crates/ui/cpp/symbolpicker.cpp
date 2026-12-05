#include "symbolpicker.h"

#include "faicons.h"

#include <QDesktopServices>
#include <QJsonArray>
#include <QDateTime>
#include <QDialog>
#include <QDialogButtonBox>
#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QHBoxLayout>
#include <QHash>
#include <QLabel>
#include <QLineEdit>
#include <QListWidget>
#include <QPainter>
#include <QPixmap>
#include <QPushButton>
#include <QSvgRenderer>
#include <QTabWidget>
#include <QUrl>
#include <QVBoxLayout>

const RjColorSlot kRjColorSlots[8] = {
	{ "blue", "Blau" }, { "green", "Grün" }, { "purple", "Lila" }, { "orange", "Orange" },
	{ "teal", "Türkis" }, { "red", "Rot" }, { "pink", "Rosa" }, { "yellow", "Gelb" },
};

namespace
{
QString g_symbolsDir;

/// Eigene Datei des Anwenders als Bild (einmal je Datei und Größe gelesen; neu bei geänderter Datei).
QPixmap ownPixmap(const QString& file, int size)
{
	static QHash<QString, QPixmap> cache;
	const QString path = QDir(g_symbolsDir).filePath(file);
	const QFileInfo fi(path);
	if (g_symbolsDir.isEmpty() || !fi.isFile())
		return QPixmap();
	const QString key = path + QLatin1Char('|') + QString::number(size) + QLatin1Char('|') + QString::number(fi.lastModified().toSecsSinceEpoch());
	auto it = cache.find(key);
	if (it != cache.end())
		return *it;
	QPixmap pm;
	if (file.endsWith(QLatin1String(".svg"), Qt::CaseInsensitive))
	{
		QSvgRenderer r(path);
		if (r.isValid())
		{
			pm = QPixmap(size, size);
			pm.fill(Qt::transparent);
			QPainter p(&pm);
			QSizeF s = r.defaultSize();
			if (s.isEmpty())
				s = QSizeF(size, size);
			s.scale(size, size, Qt::KeepAspectRatio);
			r.render(&p, QRectF((size - s.width()) / 2, (size - s.height()) / 2, s.width(), s.height()));
		}
	}
	else
	{
		QPixmap raw(path);
		if (!raw.isNull())
			pm = raw.scaled(size, size, Qt::KeepAspectRatio, Qt::SmoothTransformation);
	}
	cache.insert(key, pm);
	return pm;
}

/// Eingebaute Auswahl aus „:/fa/symbole.txt“ (Gruppe, Name), einmal gelesen.
const QList<QPair<QString, QString>>& builtin()
{
	static QList<QPair<QString, QString>> list;
	if (list.isEmpty())
	{
		QFile f(QStringLiteral(":/fa/symbole.txt"));
		if (f.open(QIODevice::ReadOnly))
			for (const QByteArray& l : f.readAll().split('\n'))
			{
				const QString s = QString::fromUtf8(l).trimmed();
				if (s.isEmpty() || s.startsWith(QLatin1Char('#')))
					continue;
				const int tab = s.indexOf(QLatin1Char('\t'));
				if (tab > 0)
					list.append({ s.left(tab), s.mid(tab + 1) });
			}
	}
	return list;
}

QPixmap specPixmap(const QString& spec, const QColor& color, int size)
{
	QPixmap pm(size, size);
	pm.fill(Qt::transparent);
	QPainter p(&pm);
	if (!rjPaintSymbol(&p, QRectF(2, 2, size - 4, size - 4), spec, color))
		faPaint(&p, QRectF(2, 2, size - 4, size - 4), QStringLiteral("circle-question"), QColor("#9e9e9e"));
	return pm;
}
} // namespace

void rjSetSymbolsDir(const QString& dir)
{
	g_symbolsDir = dir;
}

QString rjSymbolsDir()
{
	return g_symbolsDir;
}

bool rjPaintSymbol(QPainter* p, const QRectF& rect, const QString& spec, const QColor& color)
{
	if (spec.startsWith(QLatin1String("fa:")))
	{
		const QString name = spec.mid(3);
		if (!faHas(name))
			return false;
		faPaint(p, rect, name, color);
		return true;
	}
	if (spec.startsWith(QLatin1String("eigen:")))
	{
		const QString file = spec.mid(6);
		if (file.contains(QLatin1Char('/')) || file.contains(QLatin1Char('\\')) || file.startsWith(QLatin1Char('.')))
			return false;
		const qreal dpr = p->device() ? p->device()->devicePixelRatioF() : 1.0;
		const QPixmap pm = ownPixmap(file, int(qMax(rect.width(), rect.height()) * dpr));
		if (pm.isNull())
			return false;
		p->setRenderHint(QPainter::SmoothPixmapTransform);
		p->drawPixmap(rect, pm, QRectF(pm.rect()));
		return true;
	}
	return false;
}

QString rjSymbolLabel(const QString& spec)
{
	if (spec.startsWith(QLatin1String("fa:")))
		return spec.mid(3);
	if (spec.startsWith(QLatin1String("eigen:")))
		return spec.mid(6);
	return QString();
}

QString rjPickSymbol(QWidget* parent, const std::function<QJsonObject(const QJsonObject&)>& call, const QString& current, const QString& slot)
{
	QDialog d(parent);
	d.setWindowTitle(QStringLiteral("Symbol wählen"));
	d.resize(760, 560);
	auto* lay = new QVBoxLayout(&d);
	auto* search = new QLineEdit(&d);
	search->setPlaceholderText(QStringLiteral("Suchen (z. B. server, netz, drucker) …"));
	search->setClearButtonEnabled(true);
	lay->addWidget(search);
	auto* tabs = new QTabWidget(&d);
	lay->addWidget(tabs, 1);
	const QColor color = rjIconSlotColor(slot).isValid() ? rjIconSlotColor(slot) : faMutedColor();
	auto grid = [&](QWidget* parentW) {
		auto* lw = new QListWidget(parentW);
		lw->setViewMode(QListView::IconMode);
		lw->setIconSize(QSize(32, 32));
		lw->setGridSize(QSize(108, 72));
		lw->setResizeMode(QListView::Adjust);
		lw->setMovement(QListView::Static);
		lw->setWordWrap(true);
		lw->setUniformItemSizes(true);
		return lw;
	};
	// Eingebaut: erst beim Öffnen gezeichnet (keine Ladezeit beim Programmstart).
	auto* builtinList = grid(tabs);
	for (const auto& [group, name] : builtin())
	{
		auto* it = new QListWidgetItem(QIcon(specPixmap(QStringLiteral("fa:") + name, color, 32)), name, builtinList);
		it->setData(Qt::UserRole, QStringLiteral("fa:") + name);
		it->setData(Qt::UserRole + 1, group);
		it->setToolTip(group + QStringLiteral(" · ") + name);
	}
	tabs->addTab(builtinList, QStringLiteral("Eingebaut (Font Awesome Free)"));
	// Eigene Symbole.
	auto* ownPage = new QWidget(tabs);
	auto* ol = new QVBoxLayout(ownPage);
	auto* ownInfo = new QLabel(ownPage);
	ownInfo->setWordWrap(true);
	ownInfo->setTextInteractionFlags(Qt::TextSelectableByMouse);
	ol->addWidget(ownInfo);
	auto* ownList = grid(ownPage);
	ol->addWidget(ownList, 1);
	auto* orow = new QHBoxLayout;
	auto* openDir = new QPushButton(QStringLiteral("Ordner öffnen"), ownPage);
	auto* reread = new QPushButton(QStringLiteral("Neu einlesen"), ownPage);
	orow->addWidget(openDir);
	orow->addWidget(reread);
	orow->addStretch(1);
	ol->addLayout(orow);
	tabs->addTab(ownPage, QStringLiteral("Eigene Symbole"));
	auto fillOwn = [=](bool create) {
		const QJsonObject r = call({ { QStringLiteral("op"), QStringLiteral("symbols") }, { QStringLiteral("create"), create } });
		const QString dir = r.value(QStringLiteral("dir")).toString();
		if (!dir.isEmpty())
			rjSetSymbolsDir(dir);
		ownList->clear();
		for (const QJsonValue& v : r.value(QStringLiteral("files")).toArray())
		{
			const QString f = v.toString();
			auto* it = new QListWidgetItem(QIcon(specPixmap(QStringLiteral("eigen:") + f, color, 32)), f, ownList);
			it->setData(Qt::UserRole, QStringLiteral("eigen:") + f);
		}
		ownInfo->setText(QStringLiteral("SVG- oder PNG-Dateien in diesem Ordner erscheinen hier: %1<br>Sie werden nie mit remotejoe weitergegeben; fehlt eine Datei auf einem anderen Rechner, gilt das normale Symbol.").arg(dir.toHtmlEscaped()));
	};
	fillOwn(false);
	QObject::connect(openDir, &QPushButton::clicked, &d, [=] {
		fillOwn(true);
		QDesktopServices::openUrl(QUrl::fromLocalFile(rjSymbolsDir()));
	});
	QObject::connect(reread, &QPushButton::clicked, &d, [=] { fillOwn(false); });
	// Vorschau auf hellem und dunklem Grund.
	auto* prev = new QHBoxLayout;
	auto* light = new QLabel(&d);
	auto* dark = new QLabel(&d);
	for (QLabel* l : { light, dark })
	{
		l->setFixedSize(56, 56);
		l->setAlignment(Qt::AlignCenter);
		l->setAutoFillBackground(true);
	}
	light->setStyleSheet(QStringLiteral("background:#f5f5f5; border:1px solid #c8c8c8; border-radius:6px;"));
	dark->setStyleSheet(QStringLiteral("background:#1e1e2e; border:1px solid #45475a; border-radius:6px;"));
	auto* chosen = new QLabel(&d);
	prev->addWidget(new QLabel(QStringLiteral("Vorschau:"), &d));
	prev->addWidget(light);
	prev->addWidget(dark);
	prev->addWidget(chosen, 1);
	lay->addLayout(prev);
	QString pick = current;
	auto showPreview = [&, light, dark, chosen](const QString& spec) {
		pick = spec;
		light->setPixmap(specPixmap(spec, rjIconSlotColor(slot).isValid() ? rjIconSlotColor(slot) : QColor("#37474f"), 40));
		dark->setPixmap(specPixmap(spec, rjIconSlotColor(slot).isValid() ? rjIconSlotColor(slot) : QColor("#cdd6f4"), 40));
		chosen->setText(rjSymbolLabel(spec));
	};
	if (!current.isEmpty())
		showPreview(current);
	for (QListWidget* lw : { builtinList, ownList })
	{
		QObject::connect(lw, &QListWidget::currentItemChanged, &d, [&](QListWidgetItem* it) {
			if (it)
				showPreview(it->data(Qt::UserRole).toString());
		});
		QObject::connect(lw, &QListWidget::itemDoubleClicked, &d, [&](QListWidgetItem* it) {
			showPreview(it->data(Qt::UserRole).toString());
			d.accept();
		});
	}
	QObject::connect(search, &QLineEdit::textChanged, &d, [=](const QString& t) {
		const QString q = t.trimmed().toLower();
		for (QListWidget* lw : { builtinList, ownList })
			for (int i = 0; i < lw->count(); ++i)
			{
				QListWidgetItem* it = lw->item(i);
				it->setHidden(!q.isEmpty() && !it->text().toLower().contains(q) && !it->data(Qt::UserRole + 1).toString().toLower().contains(q));
			}
	});
	auto* bb = new QDialogButtonBox(QDialogButtonBox::Ok | QDialogButtonBox::Cancel, &d);
	QObject::connect(bb, &QDialogButtonBox::accepted, &d, &QDialog::accept);
	QObject::connect(bb, &QDialogButtonBox::rejected, &d, &QDialog::reject);
	lay->addWidget(bb);
	auto* lic = new QLabel(QStringLiteral("Eingebaute Symbole: Font Awesome Free 6.7.2 von Fonticons, Inc., CC BY 4.0."), &d);
	lic->setObjectName(QStringLiteral("rjMuted"));
	lay->addWidget(lic);
	if (d.exec() != QDialog::Accepted)
		return QString();
	return pick;
}
