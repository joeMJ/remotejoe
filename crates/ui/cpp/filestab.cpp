#include "filestab.h"

#include "faicons.h"

#include "remotejoe-ui/src/bridge.cxxqt.h"

#include <QtCore/QDateTime>
#include <QtCore/QDir>
#include <QtCore/QFileInfo>
#include <QtCore/QFileSystemWatcher>
#include <QtCore/QJsonDocument>
#include <QtCore/QMimeData>
#include <QtCore/QTimer>
#include <QtCore/QUrl>
#include <QtGui/QClipboard>
#include <QtGui/QDesktopServices>
#include <QtGui/QDragEnterEvent>
#include <QtGui/QFontDatabase>
#include <QtGui/QGuiApplication>
#include <QtGui/QKeyEvent>
#include <QtGui/QPainter>

#include <algorithm>
#include <QtWidgets/QApplication>
#include <QtWidgets/QButtonGroup>
#include <QtWidgets/QCheckBox>
#include <QtWidgets/QDialog>
#include <QtWidgets/QDialogButtonBox>
#include <QtGui/QFileSystemModel>
#include <QtWidgets/QFormLayout>
#include <QtWidgets/QGridLayout>
#include <QtWidgets/QGroupBox>
#include <QtWidgets/QHBoxLayout>
#include <QtWidgets/QHeaderView>
#include <QtWidgets/QLabel>
#include <QtWidgets/QLineEdit>
#include <QtWidgets/QMenu>
#include <QtWidgets/QPushButton>
#include <QtWidgets/QRadioButton>
#include <QtWidgets/QSplitter>
#include <QtWidgets/QStyledItemDelegate>
#include <QtWidgets/QTabBar>
#include <QtWidgets/QTabWidget>
#include <QtWidgets/QTextEdit>
#include <QtWidgets/QToolButton>
#include <QtWidgets/QTreeView>
#include <QtWidgets/QVBoxLayout>

namespace
{
const char* const kMime = "application/x-remotejoe-dateien";
constexpr int RoleEntry = Qt::UserRole;      // Eintrag (JSON) bzw. Pfad
constexpr int RoleSort = Qt::UserRole + 1;   // Sortierwert der Spalte
constexpr int RoleDir = Qt::UserRole + 2;    // Verzeichnis ja/nein
constexpr int RoleUp = Qt::UserRole + 3;     // Zeile „..“
constexpr int RoleRead = Qt::UserRole + 4;   // Knoten im entfernten Baum schon gelesen
constexpr int RoleProgress = Qt::UserRole + 5;
constexpr int RoleId = Qt::UserRole + 6;

QString humanSize(qint64 n)
{
	if (n < 1024)
		return QStringLiteral("%1 B").arg(n);
	const char* units[] = { "KB", "MB", "GB", "TB" };
	double v = double(n);
	int u = -1;
	while (v >= 1024.0 && u < 3)
	{
		v /= 1024.0;
		++u;
	}
	return QLocale(QLocale::German).toString(v, 'f', 1) + QLatin1Char(' ') + QLatin1String(units[u]);
}

QString fileType(const QString& name, bool dir)
{
	if (dir)
		return QStringLiteral("Verzeichnis");
	const int dot = name.lastIndexOf(QLatin1Char('.'));
	if (dot <= 0 || dot == name.size() - 1)
		return QStringLiteral("Datei");
	return name.mid(dot + 1).toLower() + QStringLiteral("-Datei");
}

QString when(qint64 secs)
{
	if (secs <= 0)
		return QString();
	return QDateTime::fromSecsSinceEpoch(secs).toString(QStringLiteral("dd.MM.yyyy HH:mm"));
}

QString permsText(const QJsonValue& v)
{
	if (!v.isDouble())
		return QString();
	const int m = v.toInt();
	QString s;
	const char* rwx = "rwx";
	for (int i = 8; i >= 0; --i)
		s += (m & (1 << i)) ? QLatin1Char(rwx[(8 - i) % 3]) : QLatin1Char('-');
	return QStringLiteral("%1 (%2)").arg(s, QStringLiteral("%1").arg(m & 07777, 4, 8, QLatin1Char('0')));
}

QString joinRemote(const QString& dir, const QString& name)
{
	if (dir.isEmpty())
		return name;
	return dir.endsWith(QLatin1Char('/')) ? dir + name : dir + QLatin1Char('/') + name;
}

QString parentRemote(const QString& path)
{
	if (path.isEmpty() || path == QLatin1String("/"))
		return QStringLiteral("/");
	QString p = path;
	while (p.size() > 1 && p.endsWith(QLatin1Char('/')))
		p.chop(1);
	const int i = p.lastIndexOf(QLatin1Char('/'));
	return i <= 0 ? QStringLiteral("/") : p.left(i);
}

QString remoteName(const QString& path)
{
	QString p = path;
	while (p.size() > 1 && p.endsWith(QLatin1Char('/')))
		p.chop(1);
	return p.mid(p.lastIndexOf(QLatin1Char('/')) + 1);
}

/// Ordnersymbol; noch nicht gelesene Ordner auf dem Server mit „?“-Kästchen davor (wie beim Vorbild).
QIcon folderIcon(bool unread)
{
	if (!unread)
		return faIcon(QStringLiteral("r-folder"), QColor(0xd9, 0x9a, 0x1e));
	QPixmap pm(36 * 2, 16 * 2);
	pm.setDevicePixelRatio(2.0);
	pm.fill(Qt::transparent);
	QPainter p(&pm);
	p.setRenderHint(QPainter::Antialiasing);
	const QColor muted = faMutedColor();
	p.setPen(QPen(muted, 1.0));
	p.drawRect(QRectF(1.5, 2.5, 11, 11));
	QFont f = p.font();
	f.setPixelSize(10);
	f.setBold(true);
	p.setFont(f);
	p.drawText(QRectF(1.5, 2.5, 11, 11), Qt::AlignCenter, QStringLiteral("?"));
	faPaint(&p, QRectF(18, 1, 16, 14), QStringLiteral("r-folder"), QColor(0xd9, 0x9a, 0x1e));
	p.end();
	return QIcon(pm);
}

/// Zeile einer Dateiliste: „..“ immer oben, Verzeichnisse vor Dateien, Größe und Zeit nach Zahlwert.
class FileItem : public QTreeWidgetItem
{
public:
	using QTreeWidgetItem::QTreeWidgetItem;
	bool operator<(const QTreeWidgetItem& o) const override
	{
		const Qt::SortOrder order = treeWidget() ? treeWidget()->header()->sortIndicatorOrder() : Qt::AscendingOrder;
		const bool asc = order == Qt::AscendingOrder;
		// „..“ und Verzeichnisse stehen in beiden Richtungen oben.
		if (data(0, RoleUp).toBool() != o.data(0, RoleUp).toBool())
			return asc ? data(0, RoleUp).toBool() : !data(0, RoleUp).toBool();
		if (data(0, RoleDir).toBool() != o.data(0, RoleDir).toBool())
			return asc ? data(0, RoleDir).toBool() : !data(0, RoleDir).toBool();
		const int c = treeWidget() ? treeWidget()->sortColumn() : 0;
		const QVariant a = data(c, RoleSort), b = o.data(c, RoleSort);
		if (a.isValid() && b.isValid() && a.typeId() == QMetaType::LongLong)
			return a.toLongLong() < b.toLongLong();
		return text(c).compare(o.text(c), Qt::CaseInsensitive) < 0;
	}
};

/// Fortschrittsbalken in der Spalte „Status“ der laufenden Einträge.
class ProgressDelegate : public QStyledItemDelegate
{
public:
	using QStyledItemDelegate::QStyledItemDelegate;
	void paint(QPainter* p, const QStyleOptionViewItem& opt, const QModelIndex& idx) const override
	{
		const QVariant v = idx.data(RoleProgress);
		if (!v.isValid() || v.toInt() < 0)
			return QStyledItemDelegate::paint(p, opt, idx);
		QStyleOptionViewItem o(opt);
		initStyleOption(&o, idx);
		const QString text = o.text;
		o.text.clear();
		QApplication::style()->drawControl(QStyle::CE_ItemViewItem, &o, p, o.widget);
		const QRect r = opt.rect.adjusted(4, 4, -4, -4);
		const int barW = qMin(110, r.width() / 3);
		const QRect bar(r.left(), r.top() + 1, barW, r.height() - 2);
		p->save();
		p->setRenderHint(QPainter::Antialiasing, false);
		p->setPen(opt.palette.color(QPalette::Mid));
		p->setBrush(opt.palette.color(QPalette::Base));
		p->drawRect(bar.adjusted(0, 0, -1, -1));
		QRect fill = bar.adjusted(1, 1, -1, -1);
		fill.setWidth(fill.width() * qBound(0, v.toInt(), 100) / 100);
		p->fillRect(fill, opt.palette.color(QPalette::Highlight));
		p->setPen(opt.state & QStyle::State_Selected ? opt.palette.color(QPalette::HighlightedText) : opt.palette.color(QPalette::Text));
		p->drawText(r.adjusted(barW + 8, 0, 0, 0), Qt::AlignVCenter | Qt::AlignLeft, text);
		p->restore();
	}
};

QTreeWidget* queueWidget(QWidget* parent)
{
	auto* t = new QTreeWidget(parent);
	t->setRootIsDecorated(false);
	t->setUniformRowHeights(true);
	t->setSelectionMode(QAbstractItemView::ExtendedSelection);
	t->setHeaderLabels({ QStringLiteral("Server/Lokale Datei"), QStringLiteral("Richtung"), QStringLiteral("Datei auf Server"), QStringLiteral("Größe"),
	                     QStringLiteral("Priorität"), QStringLiteral("Status") });
	t->setItemDelegateForColumn(5, new ProgressDelegate(t));
	t->setContextMenuPolicy(Qt::CustomContextMenu);
	t->header()->setStretchLastSection(true);
	t->setColumnWidth(0, 240);
	t->setColumnWidth(1, 100);
	t->setColumnWidth(2, 240);
	t->setColumnWidth(3, 80);
	t->setColumnWidth(4, 80);
	return t;
}

QString prioText(int p)
{
	static const char* names[] = { "Höchste", "Hoch", "Normal", "Niedrig", "Niedrigste" };
	return QString::fromUtf8(names[qBound(0, p, 4)]);
}

QJsonArray headerWidths(QTreeWidget* t)
{
	QJsonArray a;
	for (int i = 0; i < t->columnCount(); ++i)
		a.append(t->columnWidth(i));
	return a;
}

void applyWidths(QTreeView* t, const QJsonValue& v, int columns)
{
	const QJsonArray a = v.toArray();
	for (int i = 0; i < a.size() && i < columns; ++i)
		if (a.at(i).toInt() > 10)
			t->setColumnWidth(i, a.at(i).toInt());
}
} // namespace

// ---------------------------------------------------------------------------------------------------------------
// Dateiliste mit Ziehen und Ablegen

FilesList::FilesList(bool remote, QWidget* parent)
  : QTreeWidget(parent)
  , m_remote(remote)
{
	setRootIsDecorated(false);
	setUniformRowHeights(true);
	setSelectionMode(QAbstractItemView::ExtendedSelection);
	setDragEnabled(true);
	setAcceptDrops(true);
	setDropIndicatorShown(true);
	setDragDropMode(QAbstractItemView::DragDrop);
	setDefaultDropAction(Qt::CopyAction);
	setSortingEnabled(true);
	setContextMenuPolicy(Qt::CustomContextMenu);
	setAllColumnsShowFocus(true);
}

QStringList FilesList::mimeTypes() const
{
	return { QString::fromLatin1(kMime), QStringLiteral("text/uri-list") };
}

QMimeData* FilesList::mimeData(const QList<QTreeWidgetItem*>& items) const
{
	auto* md = new QMimeData;
	QJsonArray a;
	QList<QUrl> urls;
	for (QTreeWidgetItem* it : items)
	{
		if (it->data(0, RoleUp).toBool())
			continue;
		const QJsonObject e = it->data(0, RoleEntry).toJsonObject();
		a.append(e);
		if (!m_remote)
			urls << QUrl::fromLocalFile(e.value(QStringLiteral("path")).toString());
	}
	md->setData(QString::fromLatin1(kMime), QJsonDocument(QJsonObject{ { QStringLiteral("remote"), m_remote }, { QStringLiteral("items"), a } }).toJson(QJsonDocument::Compact));
	if (!urls.isEmpty())
		md->setUrls(urls);
	return md;
}

void FilesList::dragEnterEvent(QDragEnterEvent* e)
{
	if (e->source() == this)
		return e->ignore();
	if (e->mimeData()->hasFormat(QString::fromLatin1(kMime)) || (m_remote && e->mimeData()->hasUrls()))
		e->acceptProposedAction();
	else
		e->ignore();
}

void FilesList::dragMoveEvent(QDragMoveEvent* e)
{
	if (e->source() == this)
		return e->ignore();
	e->acceptProposedAction();
}

void FilesList::dropEvent(QDropEvent* e)
{
	if (e->source() == this || !dropped)
		return e->ignore();
	QStringList local;
	QJsonArray remote;
	if (e->mimeData()->hasFormat(QString::fromLatin1(kMime)))
	{
		const QJsonObject o = QJsonDocument::fromJson(e->mimeData()->data(QString::fromLatin1(kMime))).object();
		const bool fromRemote = o.value(QStringLiteral("remote")).toBool();
		if (fromRemote == m_remote)
			return e->ignore();
		for (const QJsonValue& v : o.value(QStringLiteral("items")).toArray())
		{
			if (fromRemote)
				remote.append(v);
			else
				local << v.toObject().value(QStringLiteral("path")).toString();
		}
	}
	else if (m_remote)
		for (const QUrl& u : e->mimeData()->urls())
			if (u.isLocalFile())
				local << u.toLocalFile();
	e->acceptProposedAction();
	dropped(local, remote);
}

// ---------------------------------------------------------------------------------------------------------------
// Karte

FilesTab::FilesTab(RjBackend* backend, quint64 card, const QString& key, const QString& title, QWidget* parent)
  : ToolTab(parent)
  , m_backend(backend)
  , m_card(card)
  , m_key(key)
  , m_title(title)
{
	setObjectName(QStringLiteral("filesTab"));
	m_info = callObj({ { QStringLiteral("op"), QStringLiteral("ft_info") } });
	m_saved = callObj({ { QStringLiteral("op"), QStringLiteral("ft_state_get") }, { QStringLiteral("key"), m_key } });
	auto* lay = new QVBoxLayout(this);
	lay->setContentsMargins(4, 4, 4, 4);
	lay->setSpacing(4);

	// Kopfzeile.
	auto* head = new QHBoxLayout;
	head->setSpacing(6);
	m_connect = new QPushButton(faIcon(QStringLiteral("link-slash")), T("files.disconnect"), this);
	m_refresh = new QPushButton(faIcon(QStringLiteral("arrows-rotate")), T("files.refresh"), this);
	m_transfer = new QPushButton(faIcon(QStringLiteral("arrow-right-arrow-left")), T("files.transfer"), this);
	m_transfer->setToolTip(T("files.transfer.tip"));
	m_queueToggle = new QPushButton(faIcon(QStringLiteral("hourglass-half")), T("files.queue.stop"), this);
	// Schalter als gewöhnliche Knöpfe, die eingerastet bleiben: gleiche Höhe wie die übrigen Knöpfe der Kopfleiste.
	m_compare = new QPushButton(faIcon(QStringLiteral("table-columns")), T("files.compare"), this);
	m_compare->setCheckable(true);
	m_compare->setToolTip(T("files.compare.tip"));
	m_sync = new QPushButton(faIcon(QStringLiteral("link")), T("files.sync"), this);
	m_sync->setCheckable(true);
	m_sync->setToolTip(T("files.sync.tip"));
	m_infoLabel = new QLabel(this);
	m_infoLabel->setObjectName(QStringLiteral("rjMuted"));
	// Lange Angaben dürfen das Fenster nicht verbreitern: die Zeile schrumpft, der volle Text steht im Hinweis.
	m_infoLabel->setSizePolicy(QSizePolicy::Ignored, QSizePolicy::Preferred);
	m_infoLabel->setAlignment(Qt::AlignRight | Qt::AlignVCenter);
	m_infoLabel->setTextInteractionFlags(Qt::TextSelectableByMouse);
	for (QWidget* b : { static_cast<QWidget*>(m_connect), static_cast<QWidget*>(m_refresh), static_cast<QWidget*>(m_transfer), static_cast<QWidget*>(m_queueToggle),
	                    static_cast<QWidget*>(m_compare), static_cast<QWidget*>(m_sync) })
		head->addWidget(b);
	head->addStretch(1);
	head->addWidget(m_infoLabel);
	lay->addLayout(head);

	m_bar = new ActionBar(backend, this);
	m_security = new SecurityBar(backend, this);
	lay->addWidget(m_security);

	// Rückfrage „Zieldatei existiert bereits“.
	m_owBar = new QFrame(this);
	m_owBar->setObjectName(QStringLiteral("actionBar"));
	m_owBar->setFrameShape(QFrame::StyledPanel);
	{
		auto* v = new QVBoxLayout(m_owBar);
		m_owText = new QLabel(m_owBar);
		QFont f = m_owText->font();
		f.setBold(true);
		m_owText->setFont(f);
		m_owDetail = new QLabel(m_owBar);
		m_owDetail->setTextFormat(Qt::RichText);
		m_owDetail->setTextInteractionFlags(Qt::TextSelectableByMouse);
		v->addWidget(m_owText);
		v->addWidget(m_owDetail);
		auto* grid = new QGridLayout;
		auto* group = new QButtonGroup(m_owBar);
		const QList<QPair<QString, const char*>> choices = { { QStringLiteral("overwrite"), "files.ow.overwrite" }, { QStringLiteral("newer"), "files.ow.newer" },
			                                                 { QStringLiteral("size"), "files.ow.size" },           { QStringLiteral("resume"), "files.ow.resume" },
			                                                 { QStringLiteral("rename"), "files.ow.rename" },       { QStringLiteral("skip"), "files.ow.skip" } };
		int n = 0;
		for (const auto& c : choices)
		{
			auto* r = new QRadioButton(T(c.second), m_owBar);
			r->setProperty("policy", c.first);
			group->addButton(r);
			grid->addWidget(r, n / 2, n % 2);
			m_owChoices << r;
			++n;
		}
		m_owChoices.first()->setChecked(true);
		m_owName = new QLineEdit(m_owBar);
		m_owName->setPlaceholderText(T("files.ow.name"));
		m_owName->setEnabled(false);
		grid->addWidget(m_owName, 3, 0, 1, 2);
		v->addLayout(grid);
		auto* bottom = new QHBoxLayout;
		m_owAlways = new QCheckBox(T("files.ow.always"), m_owBar);
		auto* ok = new QPushButton(T("files.ow.ok"), m_owBar);
		ok->setDefault(true);
		bottom->addWidget(m_owAlways);
		bottom->addStretch(1);
		bottom->addWidget(ok);
		v->addLayout(bottom);
		for (QRadioButton* r : m_owChoices)
			connect(r, &QRadioButton::toggled, this, [this, r](bool on) {
				if (r->property("policy").toString() == QLatin1String("rename"))
				{
					m_owName->setEnabled(on);
					m_owAlways->setEnabled(!on);
					if (on)
						m_owName->setFocus();
				}
			});
		connect(ok, &QPushButton::clicked, this, [this] {
			QString policy = QStringLiteral("skip");
			for (QRadioButton* r : m_owChoices)
				if (r->isChecked())
					policy = r->property("policy").toString();
			if (policy == QLatin1String("rename") && m_owName->text().trimmed().isEmpty())
			{
				m_owName->setFocus();
				return;
			}
			call({ { QStringLiteral("op"), QStringLiteral("ft_answer") }, { QStringLiteral("question"), m_owCurrent }, { QStringLiteral("accept"), true },
			       { QStringLiteral("policy"), policy }, { QStringLiteral("name"), m_owName->text().trimmed() }, { QStringLiteral("always"), m_owAlways->isChecked() } });
			m_owCurrent = -1;
			showNextOverwrite();
		});
	}
	m_owBar->hide();
	lay->addWidget(m_owBar);

	// Lokale Seite.
	auto* localBox = new QWidget(this);
	{
		auto* v = new QVBoxLayout(localBox);
		v->setContentsMargins(0, 0, 0, 0);
		v->setSpacing(2);
		auto* row = new QHBoxLayout;
		auto* l = new QLabel(T("files.local"), localBox);
		QFont f = l->font();
		f.setBold(true);
		l->setFont(f);
		m_localPath = new QLineEdit(localBox);
		m_localPath->setObjectName(QStringLiteral("filesLocalPath"));
		row->addWidget(l);
		row->addWidget(m_localPath, 1);
		v->addLayout(row);
		m_localSplit = new QSplitter(Qt::Vertical, localBox);
		m_localModel = new QFileSystemModel(this);
		m_localModel->setFilter(QDir::AllDirs | QDir::Drives | QDir::NoDotAndDotDot | QDir::Hidden);
		m_localModel->setRootPath(QString());
		m_localTree = new QTreeView(m_localSplit);
		m_localTree->setModel(m_localModel);
		for (int c = 1; c < m_localModel->columnCount(); ++c)
			m_localTree->hideColumn(c);
		m_localTree->setHeaderHidden(true);
		m_localTree->setUniformRowHeights(true);
		m_localList = new FilesList(false, m_localSplit);
		m_localList->setObjectName(QStringLiteral("filesLocalList"));
		m_localList->setHeaderLabels({ T("files.col.name"), T("files.col.size"), T("files.col.type"), T("files.col.mtime") });
		m_localList->setColumnWidth(0, 240);
		m_localList->setColumnWidth(1, 90);
		m_localList->setColumnWidth(2, 90);
		m_localSplit->addWidget(m_localTree);
		m_localSplit->addWidget(m_localList);
		m_localSplit->setStretchFactor(0, 1);
		m_localSplit->setStretchFactor(1, 2);
		v->addWidget(m_localSplit, 1);
		m_localStatus = new QLabel(localBox);
		m_localStatus->setObjectName(QStringLiteral("rjMuted"));
		v->addWidget(m_localStatus);
	}
	// Entfernte Seite.
	auto* remoteBox = new QWidget(this);
	{
		auto* v = new QVBoxLayout(remoteBox);
		v->setContentsMargins(0, 0, 0, 0);
		v->setSpacing(2);
		auto* row = new QHBoxLayout;
		auto* l = new QLabel(T("files.remote"), remoteBox);
		QFont f = l->font();
		f.setBold(true);
		l->setFont(f);
		m_remotePath = new QLineEdit(remoteBox);
		m_remotePath->setObjectName(QStringLiteral("filesRemotePath"));
		row->addWidget(l);
		row->addWidget(m_remotePath, 1);
		v->addLayout(row);
		m_remoteSplit = new QSplitter(Qt::Vertical, remoteBox);
		m_remoteTree = new QTreeWidget(m_remoteSplit);
		m_remoteTree->setHeaderHidden(true);
		m_remoteTree->setUniformRowHeights(true);
		auto* root = new QTreeWidgetItem(m_remoteTree, { QStringLiteral("/") });
		root->setData(0, RoleEntry, QStringLiteral("/"));
		root->setIcon(0, folderIcon(true));
		root->setChildIndicatorPolicy(QTreeWidgetItem::ShowIndicator);
		m_remoteList = new FilesList(true, m_remoteSplit);
		m_remoteList->setObjectName(QStringLiteral("filesRemoteList"));
		m_remoteList->setHeaderLabels({ T("files.col.name"), T("files.col.size"), T("files.col.type"), T("files.col.mtime"), T("files.col.perms"), T("files.col.owner") });
		m_remoteList->setColumnWidth(0, 240);
		m_remoteList->setColumnWidth(1, 90);
		m_remoteList->setColumnWidth(2, 90);
		m_remoteList->setColumnWidth(3, 130);
		m_remoteList->setColumnWidth(4, 120);
		m_remoteSplit->addWidget(m_remoteTree);
		m_remoteSplit->addWidget(m_remoteList);
		m_remoteSplit->setStretchFactor(0, 1);
		m_remoteSplit->setStretchFactor(1, 2);
		v->addWidget(m_remoteSplit, 1);
		m_remoteStatus = new QLabel(remoteBox);
		m_remoteStatus->setObjectName(QStringLiteral("rjMuted"));
		v->addWidget(m_remoteStatus);
	}
	m_sideSplit = new QSplitter(Qt::Horizontal, this);
	m_sideSplit->addWidget(localBox);
	m_sideSplit->addWidget(remoteBox);
	m_sideSplit->setStretchFactor(0, 1);
	m_sideSplit->setStretchFactor(1, 1);
	m_sideSplit->setChildrenCollapsible(false);
	// Mittellinie: Anteil merken, wenn sie gezogen wird; bei jeder Größenänderung wieder anwenden.
	m_sideSplit->installEventFilter(this);
	connect(m_sideSplit, &QSplitter::splitterMoved, this, [this] {
		const QList<int> s = m_sideSplit->sizes();
		const int total = s.value(0) + s.value(1);
		if (total > 0)
			m_sideRatio = qBound(0.15, double(s.value(0)) / total, 0.85);
	});
	// Baum und Liste beider Seiten gekoppelt: die Spaltenköpfe stehen immer auf einer Höhe.
	connect(m_localSplit, &QSplitter::splitterMoved, this, [this] { m_remoteSplit->setSizes(m_localSplit->sizes()); });
	connect(m_remoteSplit, &QSplitter::splitterMoved, this, [this] { m_localSplit->setSizes(m_remoteSplit->sizes()); });

	// Protokoll mit Reitern „Protokoll“ und „Nur Fehler“ (beide zeigen dieselbe Ansicht, gefiltert).
	auto* logBox = new QWidget(this);
	{
		auto* v = new QVBoxLayout(logBox);
		v->setContentsMargins(0, 0, 0, 0);
		v->setSpacing(0);
		m_logTabs = new QTabBar(logBox);
		m_logTabs->setDocumentMode(true);
		m_logTabs->setDrawBase(false);
		m_logTabs->addTab(T("files.log"));
		m_logTabs->addTab(T("files.log.errors"));
		m_log = new QTextEdit(logBox);
		m_log->setReadOnly(true);
		m_log->setObjectName(QStringLiteral("filesLog"));
		m_log->setFont(QFontDatabase::systemFont(QFontDatabase::FixedFont));
		m_log->setLineWrapMode(QTextEdit::NoWrap);
		m_log->document()->setMaximumBlockCount(3000);
		v->addWidget(m_logTabs, 0, Qt::AlignLeft);
		v->addWidget(m_log, 1);
		connect(m_logTabs, &QTabBar::currentChanged, this, [this] { renderLog(); });
	}

	// Warteschlange.
	m_queueTabs = new QTabWidget(this);
	m_queueTabs->setDocumentMode(true);
	m_queueList = queueWidget(this);
	m_failedList = queueWidget(this);
	m_doneList = queueWidget(this);
	m_queueTabs->addTab(m_queueList, T("files.queue").arg(0));
	m_queueTabs->addTab(m_failedList, T("files.queue.failed").arg(0));
	m_queueTabs->addTab(m_doneList, T("files.queue.done").arg(0));

	m_mainSplit = new QSplitter(Qt::Vertical, this);
	m_mainSplit->addWidget(m_sideSplit);
	m_mainSplit->addWidget(logBox);
	m_mainSplit->addWidget(m_queueTabs);
	m_mainSplit->setStretchFactor(0, 5);
	m_mainSplit->setStretchFactor(1, 1);
	m_mainSplit->setStretchFactor(2, 1);
	lay->addWidget(m_mainSplit, 1);

	m_watcher = new QFileSystemWatcher(this);
	m_timer = new QTimer(this);
	m_timer->setInterval(200);

	// Verdrahtung.
	connect(m_timer, &QTimer::timeout, this, &FilesTab::poll);
	connect(m_connect, &QPushButton::clicked, this, [this] {
		const bool connected = m_state == QLatin1String("verbunden") || m_state == QLatin1String("verbinde");
		call({ { QStringLiteral("op"), connected ? QStringLiteral("ft_disconnect") : QStringLiteral("ft_connect") } });
		if (!connected && !m_remoteDir.isEmpty())
			requestList(m_remoteDir);
	});
	connect(m_refresh, &QPushButton::clicked, this, [this] {
		fillLocalList();
		if (!m_remoteDir.isEmpty())
			requestList(m_remoteDir);
	});
	connect(m_transfer, &QPushButton::clicked, this, &FilesTab::transferSelection);
	connect(m_queueToggle, &QPushButton::clicked, this, [this] { queueAction(m_queueRunning ? QStringLiteral("stop") : QStringLiteral("start")); });
	connect(m_compare, &QPushButton::toggled, this, [this] { applyCompare(); });
	connect(m_sync, &QPushButton::toggled, this, [this](bool on) {
		m_syncLocalBase = on ? m_localDir : QString();
		m_syncRemoteBase = on ? m_remoteDir : QString();
		if (on)
			emit status(T("files.sync.on").arg(QDir::toNativeSeparators(m_localDir), m_remoteDir));
	});
	connect(m_localPath, &QLineEdit::returnPressed, this, [this] { setLocalDir(QDir::fromNativeSeparators(m_localPath->text().trimmed())); });
	connect(m_remotePath, &QLineEdit::returnPressed, this, [this] { setRemoteDir(m_remotePath->text().trimmed()); });
	connect(m_localTree, &QTreeView::clicked, this, [this](const QModelIndex& i) { setLocalDir(m_localModel->filePath(i)); });
	connect(m_remoteTree, &QTreeWidget::itemClicked, this, [this](QTreeWidgetItem* it) { setRemoteDir(it->data(0, RoleEntry).toString()); });
	connect(m_remoteTree, &QTreeWidget::itemExpanded, this, [this](QTreeWidgetItem* it) {
		if (!it->data(0, RoleRead).toBool())
			requestList(it->data(0, RoleEntry).toString());
	});
	auto activateLocal = [this](QTreeWidgetItem* it) {
		if (!it)
			return;
		if (it->data(0, RoleUp).toBool())
			return setLocalDir(QFileInfo(m_localDir).dir().absolutePath() == m_localDir ? m_localDir : QDir(m_localDir).absoluteFilePath(QStringLiteral("..")));
		const QJsonObject e = it->data(0, RoleEntry).toJsonObject();
		if (e.value(QStringLiteral("dir")).toBool())
			setLocalDir(e.value(QStringLiteral("path")).toString());
		else
			upload({ e.value(QStringLiteral("path")).toString() }, true);
	};
	auto activateRemote = [this](QTreeWidgetItem* it) {
		if (!it)
			return;
		if (it->data(0, RoleUp).toBool())
			return setRemoteDir(parentRemote(m_remoteDir));
		const QJsonObject e = it->data(0, RoleEntry).toJsonObject();
		if (e.value(QStringLiteral("dir")).toBool())
			setRemoteDir(e.value(QStringLiteral("path")).toString());
		else
			download(QJsonArray{ e }, true);
	};
	connect(m_localList, &QTreeWidget::itemDoubleClicked, this, activateLocal);
	connect(m_remoteList, &QTreeWidget::itemDoubleClicked, this, activateRemote);
	connect(m_localList, &QWidget::customContextMenuRequested, this, &FilesTab::localMenu);
	connect(m_remoteList, &QWidget::customContextMenuRequested, this, &FilesTab::remoteMenu);
	auto selStatus = [this](FilesList* list, QLabel* label) {
		connect(list, &QTreeWidget::itemSelectionChanged, this, [this, list, label] { updateSummary(list, label); });
	};
	selStatus(m_localList, m_localStatus);
	selStatus(m_remoteList, m_remoteStatus);
	m_localList->dropped = [this](const QStringList&, const QJsonArray& remote) { download(remote, true); };
	m_remoteList->dropped = [this](const QStringList& local, const QJsonArray&) { upload(local, true); };
	for (QTreeWidget* q : { m_queueList, m_failedList, m_doneList })
		connect(q, &QWidget::customContextMenuRequested, this, [this, q](const QPoint& p) { queueMenu(q, p); });
	for (QWidget* w : { static_cast<QWidget*>(m_localList), static_cast<QWidget*>(m_remoteList), static_cast<QWidget*>(m_localTree), static_cast<QWidget*>(m_remoteTree) })
		w->installEventFilter(this);
	connect(m_watcher, &QFileSystemWatcher::fileChanged, this, [this](const QString& path) {
		// Editoren schreiben oft in mehreren Schritten oder ersetzen die Datei: kurz warten, dann vergleichen.
		QTimer::singleShot(600, this, [this, path] {
			if (!m_edited.contains(path) || m_editAsking.contains(path))
				return;
			if (!m_watcher->files().contains(path) && QFileInfo::exists(path))
				m_watcher->addPath(path);
			const qint64 stamp = QFileInfo(path).lastModified().toMSecsSinceEpoch();
			if (stamp == m_editedStamp.value(path))
				return;
			m_editedStamp.insert(path, stamp);
			m_editAsking.insert(path);
			const QString remote = m_edited.value(path);
			m_bar->ask(T("files.edit.changed").arg(QFileInfo(path).fileName(), remote), { T("files.edit.upload"), T("files.edit.keep") }, [this, path, remote](int i) {
				m_editAsking.remove(path);
				if (i != 0)
					return;
				const QJsonObject item{ { QStringLiteral("dir"), QStringLiteral("up") }, { QStringLiteral("local"), path }, { QStringLiteral("remote"), remote },
					                    { QStringLiteral("is_dir"), false }, { QStringLiteral("size"), QFileInfo(path).size() }, { QStringLiteral("policy"), QStringLiteral("overwrite") } };
				call({ { QStringLiteral("op"), QStringLiteral("ft_enqueue") }, { QStringLiteral("items"), QJsonArray{ item } }, { QStringLiteral("start"), true } });
			}, true);
		});
	});

	// Anfangszustand.
	m_infoLabel->setText(QStringLiteral("%1 · %2").arg(m_info.value(QStringLiteral("label")).toString(), T("files.state.connecting")));
	loadState();
	QString startLocal = m_saved.value(QStringLiteral("local_dir")).toString();
	if (startLocal.isEmpty() || !QFileInfo(startLocal).isDir())
		startLocal = m_info.value(QStringLiteral("local_dir")).toString();
	if (startLocal.isEmpty() || !QFileInfo(startLocal).isDir())
		startLocal = QDir::homePath();
	setLocalDir(startLocal);
	if (m_info.value(QStringLiteral("active_mode")).toBool())
		appendLog(QJsonArray{ QJsonObject{ { QStringLiteral("seq"), 0 }, { QStringLiteral("t"), QDateTime::currentSecsSinceEpoch() }, { QStringLiteral("k"), QStringLiteral("status") },
			                               { QStringLiteral("m"), T("files.active.hint") } } });
	// Gespeicherte Warteschlange vom letzten Schließen anbieten.
	const QJsonArray savedQueue = m_saved.value(QStringLiteral("queue")).toArray();
	if (!savedQueue.isEmpty())
		m_bar->ask(savedQueue.size() == 1 ? T("files.queue.restore.one") : T("files.queue.restore").arg(savedQueue.size()), { T("files.queue.restore.yes"), T("files.queue.restore.no") }, [this, savedQueue](int i) {
			// Esc/„Abbrechen“: nur das Popup schließen; die gespeicherte Warteschlange bleibt für später.
			if (i < 0)
				return;
			if (i == 0)
				call({ { QStringLiteral("op"), QStringLiteral("ft_queue") }, { QStringLiteral("action"), QStringLiteral("import") }, { QStringLiteral("items"), savedQueue } });
			m_saved.remove(QStringLiteral("queue"));
			saveState();
		});
	m_timer->start();
	poll();
}

FilesTab::~FilesTab()
{
	if (!m_closed)
		finish();
}

QString FilesTab::T(const char* key) const
{
	return m_backend->text(QString::fromLatin1(key));
}

QString FilesTab::call(const QJsonObject& cmd) const
{
	QJsonObject c = cmd;
	c.insert(QStringLiteral("card"), qint64(m_card));
	return m_backend->edit(QString::fromUtf8(QJsonDocument(c).toJson(QJsonDocument::Compact)));
}

QJsonObject FilesTab::callObj(const QJsonObject& cmd) const
{
	return QJsonDocument::fromJson(call(cmd).toUtf8()).object();
}

QJsonObject FilesTab::connInfo() const
{
	QJsonObject i{ { QStringLiteral("protocol"), QStringLiteral("files") },
		           { QStringLiteral("label"), m_info.value(QStringLiteral("scheme")).toString() },
		           { QStringLiteral("host"), m_info.value(QStringLiteral("host")).toString() },
		           { QStringLiteral("port"), m_info.value(QStringLiteral("port")).toInt() },
		           { QStringLiteral("state"), m_state == QLatin1String("verbunden") ? QStringLiteral("connected") : m_state == QLatin1String("verbinde") ? QStringLiteral("connecting") : QStringLiteral("disconnected") },
		           { QStringLiteral("user"), m_info.value(QStringLiteral("user")).toString() } };
	if (m_since > 0)
		i.insert(QStringLiteral("since"), double(m_since));
	return i;
}

int FilesTab::busy() const
{
	return m_closed ? 0 : m_pending;
}

void FilesTab::finish()
{
	if (m_closed)
		return;
	// Offene Einträge merken und beim nächsten Öffnen anbieten.
	const QJsonObject ex = callObj({ { QStringLiteral("op"), QStringLiteral("ft_queue") }, { QStringLiteral("action"), QStringLiteral("export") } });
	const QJsonArray items = ex.value(QStringLiteral("items")).toArray();
	// Noch nicht beantwortete gespeicherte Einträge (Popup mit Esc geschlossen) bleiben vorn erhalten.
	QJsonArray open = m_saved.value(QStringLiteral("queue")).toArray();
	for (const QJsonValue& v : items)
		open.append(v);
	if (!open.isEmpty())
		m_saved.insert(QStringLiteral("queue"), open);
	saveState();
	m_timer->stop();
	m_security->rejectAll();
	call({ { QStringLiteral("op"), QStringLiteral("ft_close") } });
	m_closed = true;
}

void FilesTab::askClose(std::function<void()> done)
{
	const int n = busy();
	m_bar->ask((n == 1 ? T("files.close.busy.one") : T("files.close.busy").arg(n)), { T("files.close.yes") }, [done](int i) {
		if (i == 0 && done)
			done();
	}, true);
}

void FilesTab::wipeSecrets()
{
	m_security->rejectAll();
	if (!m_closed)
		finish();
}

/// Statuszeile unter einer Liste: Markierung („1 Datei ausgewählt …“) oder der ganze Inhalt.
void FilesTab::updateSummary(QTreeWidget* list, QLabel* label)
{
	int files = 0, dirs = 0;
	qint64 bytes = 0;
	const QList<QTreeWidgetItem*> sel = list->selectedItems();
	const bool selection = std::any_of(sel.begin(), sel.end(), [](QTreeWidgetItem* it) { return !it->data(0, RoleUp).toBool(); });
	for (int i = 0; i < list->topLevelItemCount(); ++i)
	{
		QTreeWidgetItem* it = list->topLevelItem(i);
		if (it->data(0, RoleUp).toBool() || (selection && !it->isSelected()))
			continue;
		const QJsonObject e = it->data(0, RoleEntry).toJsonObject();
		if (e.value(QStringLiteral("dir")).toBool())
			++dirs;
		else
		{
			++files;
			bytes += qint64(e.value(QStringLiteral("size")).toDouble());
		}
	}
	QStringList parts;
	if (files > 0 || dirs == 0)
		parts << (files == 1 ? T("files.n.file") : T("files.n.files").arg(files));
	if (dirs > 0)
		parts << (dirs == 1 ? T("files.n.dir") : T("files.n.dirs").arg(dirs));
	const QString what = parts.join(T("files.and"));
	label->setText(selection ? T("files.selected.n").arg(what, humanSize(bytes)) : T("files.summary.n").arg(what, humanSize(bytes)));
}

void FilesTab::setState(const QString& state, const QString& detail)
{
	const bool changed = state != m_state;
	m_state = state;
	m_detail = detail;
	const bool connected = state == QLatin1String("verbunden") || state == QLatin1String("verbinde");
	m_connect->setText(connected ? T("files.disconnect") : T("files.connect"));
	m_connect->setIcon(faIcon(connected ? QStringLiteral("link-slash") : QStringLiteral("plug")));
	QString st = state == QLatin1String("verbunden") ? T("files.state.connected")
	           : state == QLatin1String("verbinde")  ? T("files.state.connecting")
	           : state == QLatin1String("fehler")    ? T("files.state.error").arg(detail)
	                                                 : T("files.state.disconnected");
	const QString user = m_info.value(QStringLiteral("user")).toString();
	m_infoLabel->setText(QStringLiteral("%1 · %2%3").arg(m_info.value(QStringLiteral("label")).toString(), user.isEmpty() ? QString() : T("files.login").arg(user) + QStringLiteral(" · "), st));
	m_infoLabel->setToolTip(m_infoLabel->text());
	if (changed)
		emit connInfoChanged();
}

void FilesTab::poll()
{
	if (m_closed)
		return;
	const QJsonObject r = callObj({ { QStringLiteral("op"), QStringLiteral("ft_poll") }, { QStringLiteral("log_seq"), qint64(m_logSeq) }, { QStringLiteral("queue_rev"), qint64(m_queueRev) } });
	if (r.contains(QStringLiteral("error")))
	{
		// Karte im Kern beendet (z. B. Sperren).
		m_closed = true;
		m_timer->stop();
		m_security->rejectAll();
		setState(QStringLiteral("getrennt"), QString());
		m_connect->setEnabled(false);
		m_infoLabel->setText(m_infoLabel->text() + QStringLiteral(" · ") + T("files.closed"));
		return;
	}
	const qint64 since = qint64(r.value(QStringLiteral("since")).toDouble());
	if (since != m_since)
	{
		m_since = since;
		emit connInfoChanged();
	}
	const QString state = r.value(QStringLiteral("state")).toString();
	if (state != m_state || r.value(QStringLiteral("detail")).toString() != m_detail)
		setState(state, r.value(QStringLiteral("detail")).toString());
	const QString home = r.value(QStringLiteral("home")).toString();
	if (!home.isEmpty() && m_home.isEmpty())
	{
		m_home = home;
		QString start = m_saved.value(QStringLiteral("remote_dir")).toString();
		if (start.isEmpty())
			start = m_info.value(QStringLiteral("remote_dir")).toString();
		if (start.isEmpty())
			start = home;
		setRemoteDir(start);
	}
	appendLog(r.value(QStringLiteral("log")).toArray());
	for (const QJsonValue& v : r.value(QStringLiteral("results")).toArray())
		handleResult(v.toObject());
	for (const QJsonValue& v : r.value(QStringLiteral("notices")).toArray())
		emit status(v.toString());
	for (const QJsonValue& v : r.value(QStringLiteral("questions")).toArray())
	{
		const QJsonObject q = v.toObject();
		const qint64 id = q.value(QStringLiteral("id")).toInteger();
		if (m_asked.contains(id))
			continue;
		m_asked.insert(id);
		handleQuestion(q);
	}
	m_queueRunning = r.value(QStringLiteral("queue_running")).toBool();
	m_pending = r.value(QStringLiteral("queue_pending")).toInt();
	m_queueToggle->setText(m_queueRunning ? T("files.queue.stop") : T("files.queue.start"));
	m_queueToggle->setIcon(faIcon(m_queueRunning ? QStringLiteral("hourglass-half") : QStringLiteral("play")));
	if (r.contains(QStringLiteral("queue")))
	{
		m_queueRev = quint64(r.value(QStringLiteral("queue_rev")).toInteger());
		renderQueue(r.value(QStringLiteral("queue")).toArray());
	}
	// Fortschritt nur ein paarmal je Sekunde abfragen, sonst gemächlich.
	m_timer->setInterval(m_pending > 0 || m_state == QLatin1String("verbinde") ? 200 : 400);
}

void FilesTab::handleQuestion(const QJsonObject& q)
{
	const QString kind = q.value(QStringLiteral("kind")).toString();
	const qint64 id = q.value(QStringLiteral("id")).toInteger();
	if (kind == QLatin1String("overwrite"))
	{
		m_owQueue.append(q);
		showNextOverwrite();
		return;
	}
	QJsonObject e{ { QStringLiteral("text"), q.value(QStringLiteral("text")) },
		           { QStringLiteral("detail"), q.value(QStringLiteral("detail")) },
		           { QStringLiteral("timeout_secs"), m_backend->questionTimeout() },
		           { QStringLiteral("info"), QJsonObject{ { QStringLiteral("kind"), kind },
		                                                  { QStringLiteral("host"), q.value(QStringLiteral("host")) },
		                                                  { QStringLiteral("port"), q.value(QStringLiteral("port")) },
		                                                  { QStringLiteral("key_type"), q.value(QStringLiteral("key_type")) },
		                                                  { QStringLiteral("fingerprint"), q.value(QStringLiteral("fingerprint")) },
		                                                  { QStringLiteral("previous"), q.value(QStringLiteral("previous")) } } } };
	m_security->showQuestion(int(id), e, [this, id](bool accept) {
		call({ { QStringLiteral("op"), QStringLiteral("ft_answer") }, { QStringLiteral("question"), id }, { QStringLiteral("accept"), accept } });
	});
}

void FilesTab::showNextOverwrite()
{
	if (m_owCurrent >= 0)
		return;
	if (m_owQueue.isEmpty())
	{
		m_owBar->hide();
		return;
	}
	const QJsonObject q = m_owQueue.takeFirst();
	m_owCurrent = q.value(QStringLiteral("id")).toInteger();
	const bool up = q.value(QStringLiteral("up")).toBool();
	const QString target = q.value(QStringLiteral("target")).toString();
	m_owText->setText(T("files.ow.title"));
	auto line = [](const QString& label, const QString& path, qint64 size, qint64 mtime) {
		return QStringLiteral("<tr><td style='padding-right:10px'><b>%1</b></td><td>%2</td><td style='padding-left:10px'>%3</td><td style='padding-left:10px'>%4</td></tr>")
		  .arg(label.toHtmlEscaped(), path.toHtmlEscaped(), humanSize(size), when(mtime));
	};
	m_owDetail->setText(QStringLiteral("<table>") +
	                    line(T("files.ow.source"), q.value(QStringLiteral("source")).toString(), qint64(q.value(QStringLiteral("src_size")).toDouble()), qint64(q.value(QStringLiteral("src_mtime")).toDouble())) +
	                    line(T("files.ow.target"), target, qint64(q.value(QStringLiteral("dst_size")).toDouble()), qint64(q.value(QStringLiteral("dst_mtime")).toDouble())) +
	                    QStringLiteral("</table>") + (up ? T("files.ow.upload") : T("files.ow.download")));
	const QString base = up ? remoteName(target) : QFileInfo(target).fileName();
	m_owName->setText(base);
	m_owBar->show();
}

void FilesTab::appendLog(const QJsonArray& lines)
{
	if (lines.isEmpty())
		return;
	const bool onlyErrors = m_logTabs && m_logTabs->currentIndex() == 1;
	QStringList html;
	for (const QJsonValue& v : lines)
	{
		const QJsonObject l = v.toObject();
		m_logSeq = qMax<quint64>(m_logSeq, quint64(l.value(QStringLiteral("seq")).toInteger()));
		m_logLines.append(l);
		if (onlyErrors && l.value(QStringLiteral("k")).toString() != QLatin1String("fehler"))
			continue;
		const QString k = l.value(QStringLiteral("k")).toString();
		// Farben je Art, im dunklen Schema heller (sonst kaum lesbar).
		const bool dark = palette().color(QPalette::Base).lightness() < 128;
		const QString color = k == QLatin1String("fehler")    ? (dark ? QStringLiteral("#ef7070") : QStringLiteral("#c62828"))
		                    : k == QLatin1String("befehl")    ? (dark ? QStringLiteral("#7ab8f5") : QStringLiteral("#1565c0"))
		                    : k == QLatin1String("antwort")   ? (dark ? QStringLiteral("#5fd0c0") : QStringLiteral("#00796b"))
		                                                      : (dark ? QStringLiteral("#8fd694") : QStringLiteral("#2e7d32"));
		const QString label = k == QLatin1String("fehler") ? T("files.log.k.error") : k == QLatin1String("befehl") ? T("files.log.k.command") : k == QLatin1String("antwort") ? T("files.log.k.answer") : T("files.log.k.status");
		const QString t = QDateTime::fromSecsSinceEpoch(qint64(l.value(QStringLiteral("t")).toDouble())).toString(QStringLiteral("HH:mm:ss"));
		html << QStringLiteral("<span style='white-space:pre'><span style='color:#8a8a8a'>%1</span>  <span style='color:%2'>%3</span>%4</span>")
		          .arg(t, color, (label + QLatin1Char(':')).leftJustified(10, QLatin1Char(' ')).toHtmlEscaped(), l.value(QStringLiteral("m")).toString().toHtmlEscaped());
	}
	while (m_logLines.size() > 3000)
		m_logLines.removeFirst();
	for (const QString& h : html)
		m_log->append(h);
	if (!html.isEmpty())
	{
		m_log->moveCursor(QTextCursor::End);
		m_log->moveCursor(QTextCursor::StartOfLine);
		m_log->ensureCursorVisible();
	}
}

void FilesTab::renderLog()
{
	const QJsonArray lines = m_logLines;
	m_logLines = QJsonArray();
	m_log->clear();
	appendLog(lines);
}

void FilesTab::renderQueue(const QJsonArray& items)
{
	auto keep = [this](QTreeWidget* list) {
		QSet<quint64> sel;
		for (QTreeWidgetItem* it : list->selectedItems())
			sel.insert(it->data(0, RoleId).toULongLong());
		return sel;
	};
	const QSet<quint64> selQ = keep(m_queueList), selF = keep(m_failedList), selD = keep(m_doneList);
	for (QTreeWidget* l : { m_queueList, m_failedList, m_doneList })
	{
		l->setUpdatesEnabled(false);
		l->clear();
	}
	const QString host = m_info.value(QStringLiteral("host")).toString();
	int nq = 0, nf = 0, nd = 0;
	for (const QJsonValue& v : items)
	{
		const QJsonObject i = v.toObject();
		const QString st = i.value(QStringLiteral("status")).toString();
		QTreeWidget* list = st == QLatin1String("done") ? m_doneList : (st == QLatin1String("failed") || st == QLatin1String("skipped")) ? m_failedList : m_queueList;
		(list == m_doneList ? nd : list == m_failedList ? nf : nq)++;
		const bool up = i.value(QStringLiteral("up")).toBool();
		const qint64 size = qint64(i.value(QStringLiteral("size")).toDouble());
		const qint64 done = qint64(i.value(QStringLiteral("done")).toDouble());
		auto* it = new QTreeWidgetItem(list);
		it->setData(0, RoleId, i.value(QStringLiteral("id")).toVariant());
		it->setText(0, QStringLiteral("%1 · %2").arg(host, QDir::toNativeSeparators(i.value(QStringLiteral("local")).toString())));
		it->setToolTip(0, QDir::toNativeSeparators(i.value(QStringLiteral("local")).toString()));
		it->setIcon(0, faIcon(i.value(QStringLiteral("is_dir")).toBool() ? QStringLiteral("r-folder") : QStringLiteral("r-file-lines")));
		it->setText(1, up ? T("files.dir.up") : T("files.dir.down"));
		it->setToolTip(1, up ? T("files.dir.up.tip") : T("files.dir.down.tip"));
		it->setText(2, i.value(QStringLiteral("remote")).toString());
		it->setToolTip(2, i.value(QStringLiteral("remote")).toString());
		it->setText(3, i.value(QStringLiteral("is_dir")).toBool() ? QString() : humanSize(size));
		it->setText(4, prioText(i.value(QStringLiteral("priority")).toInt()));
		if (st == QLatin1String("running"))
		{
			const int pct = size > 0 ? int(done * 100 / size) : 0;
			const qint64 speed = qint64(i.value(QStringLiteral("speed")).toDouble());
			QString text = QStringLiteral("%1 %").arg(pct);
			if (speed > 0)
			{
				const qint64 left = (size - done) / qMax<qint64>(1, speed);
				text += QStringLiteral(" · %1/s · %2").arg(humanSize(speed), T("files.left").arg(left / 60).arg(left % 60, 2, 10, QLatin1Char('0')));
			}
			it->setText(5, text);
			it->setData(5, RoleProgress, pct);
		}
		else
		{
			it->setData(5, RoleProgress, -1);
			it->setText(5, st == QLatin1String("waiting") ? T("files.st.waiting") : st == QLatin1String("done") ? T("files.st.done") : st == QLatin1String("skipped") ? T("files.st.skipped") : i.value(QStringLiteral("error")).toString());
			if (st == QLatin1String("failed"))
				it->setForeground(5, palette().color(QPalette::Base).lightness() < 128 ? QColor(0xef, 0x70, 0x70) : QColor(0xc6, 0x28, 0x28));
		}
		const quint64 id = i.value(QStringLiteral("id")).toVariant().toULongLong();
		if ((list == m_queueList && selQ.contains(id)) || (list == m_failedList && selF.contains(id)) || (list == m_doneList && selD.contains(id)))
			it->setSelected(true);
	}
	for (QTreeWidget* l : { m_queueList, m_failedList, m_doneList })
		l->setUpdatesEnabled(true);
	// Ein Eintrag ist fertig oder gescheitert (auch abgebrochen): beide Listen auffrischen, damit neue, ersetzte
	// oder entfernte Dateien sichtbar sind.
	if (nd != m_lastDone || nf != m_lastFailed || nq < m_lastQueued)
	{
		fillLocalList();
		if (!m_remoteDir.isEmpty())
			requestList(m_remoteDir);
	}
	m_lastDone = nd;
	m_lastFailed = nf;
	m_lastQueued = nq;
	m_queueTabs->setTabText(0, T("files.queue").arg(nq));
	m_queueTabs->setTabText(1, T("files.queue.failed").arg(nf));
	m_queueTabs->setTabText(2, T("files.queue.done").arg(nd));
}

// ---------------------------------------------------------------------------------------------------------------
// Lokale Seite

void FilesTab::setLocalDir(const QString& path, bool fromSync)
{
	QString p = QDir::cleanPath(path);
	if (p.isEmpty() || !QFileInfo(p).isDir())
	{
		emit status(T("files.local.missing").arg(QDir::toNativeSeparators(path)));
		m_localPath->setText(QDir::toNativeSeparators(m_localDir));
		return;
	}
	p = QFileInfo(p).absoluteFilePath();
	m_localDir = p;
	m_localPath->setText(QDir::toNativeSeparators(p));
	const QModelIndex idx = m_localModel->index(p);
	if (idx.isValid())
	{
		m_localTree->setCurrentIndex(idx);
		m_localTree->scrollTo(idx);
		m_localTree->expand(idx);
	}
	fillLocalList();
	if (m_sync->isChecked() && !fromSync)
	{
		const QString rel = QDir(m_syncLocalBase).relativeFilePath(p);
		if (rel.startsWith(QLatin1String("..")))
		{
			m_sync->setChecked(false);
			emit status(T("files.sync.off"));
		}
		else
			setRemoteDir(rel == QLatin1String(".") ? m_syncRemoteBase : joinRemote(m_syncRemoteBase, rel), true);
	}
}

void FilesTab::fillLocalList()
{
	m_localList->setSortingEnabled(false);
	m_localList->clear();
	QDir d(m_localDir);
	const bool isRoot = d.isRoot();
	if (!isRoot)
	{
		auto* up = new FileItem(m_localList, { QStringLiteral("..") });
		up->setData(0, RoleUp, true);
		up->setIcon(0, folderIcon(false));
	}
	int files = 0, dirs = 0;
	qint64 total = 0;
	const QFileInfoList list = d.entryInfoList(QDir::AllEntries | QDir::NoDotAndDotDot | QDir::Hidden | QDir::System, QDir::DirsFirst | QDir::IgnoreCase | QDir::Name);
	for (const QFileInfo& fi : list)
	{
		const bool dir = fi.isDir();
		auto* it = new FileItem(m_localList);
		it->setText(0, fi.fileName());
		it->setIcon(0, dir ? folderIcon(false) : faIcon(QStringLiteral("r-file-lines")));
		it->setData(0, RoleDir, dir);
		it->setData(0, RoleEntry, QJsonObject{ { QStringLiteral("path"), fi.absoluteFilePath() }, { QStringLiteral("name"), fi.fileName() }, { QStringLiteral("dir"), dir },
		                                       { QStringLiteral("size"), dir ? 0 : fi.size() }, { QStringLiteral("mtime"), fi.lastModified().toSecsSinceEpoch() } });
		if (!dir)
		{
			it->setText(1, humanSize(fi.size()));
			it->setData(1, RoleSort, qint64(fi.size()));
			it->setTextAlignment(1, Qt::AlignRight | Qt::AlignVCenter);
			++files;
			total += fi.size();
		}
		else
			++dirs;
		it->setText(2, fileType(fi.fileName(), dir));
		it->setText(3, when(fi.lastModified().toSecsSinceEpoch()));
		it->setData(3, RoleSort, qint64(fi.lastModified().toSecsSinceEpoch()));
	}
	m_localList->setSortingEnabled(true);
	updateSummary(m_localList, m_localStatus);
	applyCompare();
}

QStringList FilesTab::selectedLocal() const
{
	QStringList out;
	for (QTreeWidgetItem* it : m_localList->selectedItems())
		if (!it->data(0, RoleUp).toBool())
			out << it->data(0, RoleEntry).toJsonObject().value(QStringLiteral("path")).toString();
	return out;
}

void FilesTab::localMenu(const QPoint& pos)
{
	QTreeWidgetItem* at = m_localList->itemAt(pos);
	const QStringList sel = selectedLocal();
	const bool one = sel.size() == 1;
	const bool oneDir = one && at && at->data(0, RoleDir).toBool();
	QMenu m(this);
	m.addAction(faIcon(QStringLiteral("upload")), T("files.m.upload"), this, [this, sel] { upload(sel, true); })->setEnabled(!sel.isEmpty());
	m.addAction(faIcon(QStringLiteral("list-check")), T("files.m.queue"), this, [this, sel] { upload(sel, false); })->setEnabled(!sel.isEmpty());
	m.addAction(faIcon(QStringLiteral("up-right-from-square")), T("files.m.open"), this, [sel] {
		for (const QString& p : sel)
			QDesktopServices::openUrl(QUrl::fromLocalFile(p));
	})->setEnabled(!sel.isEmpty());
	m.addAction(faIcon(QStringLiteral("r-folder-open")), T("files.m.enter"), this, [this, sel] { setLocalDir(sel.first()); })->setEnabled(oneDir);
	m.addSeparator();
	m.addAction(faIcon(QStringLiteral("folder-plus")), T("files.m.mkdir"), this, [this] { localMkdir(false); });
	m.addAction(faIcon(QStringLiteral("folder-tree")), T("files.m.mkdir.enter"), this, [this] { localMkdir(true); });
	m.addAction(faIcon(QStringLiteral("arrows-rotate")), T("files.m.refresh") + QStringLiteral("\tF5"), this, [this] { fillLocalList(); });
	m.addSeparator();
	m.addAction(faIcon(QStringLiteral("trash-can")), T("files.m.delete") + QStringLiteral("\tEntf"), this, [this] { localDelete(); })->setEnabled(!sel.isEmpty());
	m.addAction(faIcon(QStringLiteral("i-cursor")), T("files.m.rename") + QStringLiteral("\tF2"), this, [this] { localRename(); })->setEnabled(one);
	m.exec(m_localList->viewport()->mapToGlobal(pos));
}

void FilesTab::localMkdir(bool enter)
{
	m_bar->prompt(T("files.p.mkdir").arg(QDir::toNativeSeparators(m_localDir)), T("files.p.mkdir.default"), [this, enter](const QString& name) {
		const QString n = name.trimmed();
		if (n.isEmpty() || n.contains(QLatin1Char('/')) || n.contains(QLatin1Char('\\')))
			return emit status(T("files.badname"));
		const QString p = QDir(m_localDir).absoluteFilePath(n);
		if (!QDir().mkpath(p))
			return emit status(T("files.local.mkdir.failed").arg(QDir::toNativeSeparators(p)));
		if (enter)
			setLocalDir(p);
		else
			fillLocalList();
	}, T("popup.title.mkdir"));
}

void FilesTab::localDelete()
{
	const QStringList sel = selectedLocal();
	if (sel.isEmpty())
		return;
	m_bar->ask(T("files.q.delete.local").arg(sel.size()), { T("files.delete.yes"), T("files.cancel") }, [this, sel](int i) {
		if (i != 0)
			return;
		QStringList failed;
		// In den Papierkorb (rückholbar); geht das nicht, bleibt die Datei.
		for (const QString& p : sel)
			if (!QFile::moveToTrash(p))
				failed << QDir::toNativeSeparators(p);
		if (!failed.isEmpty())
			emit status(T("files.local.delete.failed").arg(failed.join(QStringLiteral(", "))));
		fillLocalList();
	}, true);
}

void FilesTab::localRename()
{
	const QStringList sel = selectedLocal();
	if (sel.size() != 1)
		return;
	const QFileInfo fi(sel.first());
	m_bar->prompt(T("files.p.rename").arg(fi.fileName()), fi.fileName(), [this, fi](const QString& name) {
		const QString n = name.trimmed();
		if (n.isEmpty() || n == fi.fileName())
			return;
		if (n.contains(QLatin1Char('/')) || n.contains(QLatin1Char('\\')))
			return emit status(T("files.badname"));
		if (!QFile::rename(fi.absoluteFilePath(), fi.dir().absoluteFilePath(n)))
			emit status(T("files.local.rename.failed").arg(fi.fileName()));
		fillLocalList();
	}, T("popup.title.rename"));
}

// ---------------------------------------------------------------------------------------------------------------
// Entfernte Seite

void FilesTab::requestList(const QString& path)
{
	const QJsonObject r = callObj({ { QStringLiteral("op"), QStringLiteral("ft_list") }, { QStringLiteral("path"), path } });
	if (r.contains(QStringLiteral("req")))
		m_listReqs.insert(quint64(r.value(QStringLiteral("req")).toInteger()), path);
	if (path == m_remoteDir)
		m_remoteStatus->setText(T("files.reading").arg(path));
}

void FilesTab::setRemoteDir(const QString& path, bool fromSync)
{
	QString p = path.trimmed();
	if (p.isEmpty())
		return;
	if (p.size() > 1)
		while (p.endsWith(QLatin1Char('/')))
			p.chop(1);
	const QString before = m_remoteDir;
	m_remoteDir = p;
	m_remotePath->setText(p);
	if (QTreeWidgetItem* n = remoteNode(p, true))
	{
		m_remoteTree->setCurrentItem(n);
		m_remoteTree->scrollToItem(n);
	}
	if (m_remoteCache.contains(p))
		fillRemoteList(p, m_remoteCache.value(p));
	else
		m_remoteList->clear();
	requestList(p);
	if (m_sync->isChecked() && !fromSync && before != p)
	{
		// Pfad relativ zum Ausgangspunkt auf dem Server; außerhalb davon endet der synchronisierte Wechsel.
		const QString base = m_syncRemoteBase;
		QString rel;
		bool inside = true;
		if (p == base)
			rel.clear();
		else if (base == QLatin1String("/") && p.startsWith(QLatin1Char('/')))
			rel = p.mid(1);
		else if (p.startsWith(base + QLatin1Char('/')))
			rel = p.mid(base.size() + 1);
		else
			inside = false;
		if (!inside)
		{
			m_sync->setChecked(false);
			emit status(T("files.sync.off"));
			return;
		}
		const QString target = rel.isEmpty() ? m_syncLocalBase : QDir(m_syncLocalBase).absoluteFilePath(rel);
		if (!QFileInfo(target).isDir())
		{
			m_sync->setChecked(false);
			emit status(T("files.sync.missing").arg(QDir::toNativeSeparators(target)));
			return;
		}
		setLocalDir(target, true);
	}
}

QTreeWidgetItem* FilesTab::remoteNode(const QString& path, bool create)
{
	QTreeWidgetItem* node = m_remoteTree->topLevelItem(0);
	if (!path.startsWith(QLatin1Char('/')))
		return nullptr;
	QString acc;
	for (const QString& part : path.split(QLatin1Char('/'), Qt::SkipEmptyParts))
	{
		acc += QLatin1Char('/') + part;
		QTreeWidgetItem* found = nullptr;
		for (int i = 0; i < node->childCount(); ++i)
			if (node->child(i)->text(0) == part)
				found = node->child(i);
		if (!found)
		{
			if (!create)
				return nullptr;
			found = new QTreeWidgetItem(node, { part });
			found->setData(0, RoleEntry, acc);
			found->setIcon(0, folderIcon(true));
			found->setChildIndicatorPolicy(QTreeWidgetItem::ShowIndicator);
			node->sortChildren(0, Qt::AscendingOrder);
		}
		node->setExpanded(true);
		node = found;
	}
	return node;
}

void FilesTab::fillRemoteList(const QString& path, const QJsonArray& entries)
{
	m_remoteCache.insert(path, entries);
	// Baum: Unterordner eintragen, als gelesen markieren.
	if (QTreeWidgetItem* n = remoteNode(path, true))
	{
		n->setData(0, RoleRead, true);
		n->setIcon(0, folderIcon(false));
		QSet<QString> dirs;
		for (const QJsonValue& v : entries)
			if (v.toObject().value(QStringLiteral("dir")).toBool())
				dirs.insert(v.toObject().value(QStringLiteral("name")).toString());
		for (int i = n->childCount() - 1; i >= 0; --i)
			if (!dirs.contains(n->child(i)->text(0)))
				delete n->takeChild(i);
		for (const QString& d : dirs)
		{
			bool have = false;
			for (int i = 0; i < n->childCount(); ++i)
				have = have || n->child(i)->text(0) == d;
			if (!have)
			{
				const QString cp = joinRemote(path, d);
				auto* c = new QTreeWidgetItem(n, { d });
				c->setData(0, RoleEntry, cp);
				const bool read = m_remoteCache.contains(cp);
				c->setData(0, RoleRead, read);
				c->setIcon(0, folderIcon(!read));
				c->setChildIndicatorPolicy(QTreeWidgetItem::ShowIndicator);
			}
		}
		n->sortChildren(0, Qt::AscendingOrder);
		if (dirs.isEmpty())
			n->setChildIndicatorPolicy(QTreeWidgetItem::DontShowIndicatorWhenChildless);
	}
	if (path != m_remoteDir)
		return;
	m_remoteList->setUpdatesEnabled(false);
	m_remoteList->setSortingEnabled(false);
	m_remoteList->clear();
	if (path != QLatin1String("/"))
	{
		auto* up = new FileItem(m_remoteList, { QStringLiteral("..") });
		up->setData(0, RoleUp, true);
		up->setIcon(0, folderIcon(false));
	}
	int files = 0, dirs = 0;
	qint64 total = 0;
	QList<QTreeWidgetItem*> batch;
	batch.reserve(entries.size());
	for (const QJsonValue& v : entries)
	{
		QJsonObject e = v.toObject();
		const QString name = e.value(QStringLiteral("name")).toString();
		const bool dir = e.value(QStringLiteral("dir")).toBool();
		const qint64 size = qint64(e.value(QStringLiteral("size")).toDouble());
		const qint64 mtime = qint64(e.value(QStringLiteral("mtime")).toDouble());
		e.insert(QStringLiteral("path"), joinRemote(path, name));
		auto* it = new FileItem;
		it->setText(0, name);
		it->setIcon(0, dir ? folderIcon(false) : faIcon(e.value(QStringLiteral("link")).toBool() ? QStringLiteral("link") : QStringLiteral("r-file-lines")));
		it->setData(0, RoleDir, dir);
		it->setData(0, RoleEntry, e);
		if (!dir)
		{
			it->setText(1, humanSize(size));
			it->setData(1, RoleSort, size);
			it->setTextAlignment(1, Qt::AlignRight | Qt::AlignVCenter);
			++files;
			total += size;
		}
		else
			++dirs;
		it->setText(2, fileType(name, dir));
		it->setText(3, when(mtime));
		it->setData(3, RoleSort, mtime);
		it->setText(4, permsText(e.value(QStringLiteral("perms"))));
		const QString owner = e.value(QStringLiteral("owner")).toString(), group = e.value(QStringLiteral("group")).toString();
		it->setText(5, group.isEmpty() ? owner : owner + QLatin1Char(' ') + group);
		batch << it;
	}
	// Große Verzeichnisse: in einem Zug einfügen (schneller als einzeln), Sortierung erst danach.
	m_remoteList->addTopLevelItems(batch);
	m_remoteList->setSortingEnabled(true);
	m_remoteList->setUpdatesEnabled(true);
	updateSummary(m_remoteList, m_remoteStatus);
	applyCompare();
}

QJsonArray FilesTab::selectedRemote() const
{
	QJsonArray out;
	for (QTreeWidgetItem* it : m_remoteList->selectedItems())
		if (!it->data(0, RoleUp).toBool())
			out.append(it->data(0, RoleEntry).toJsonObject());
	return out;
}

void FilesTab::remoteMenu(const QPoint& pos)
{
	const QJsonArray sel = selectedRemote();
	const bool one = sel.size() == 1;
	const bool oneDir = one && sel.first().toObject().value(QStringLiteral("dir")).toBool();
	const bool oneFile = one && !oneDir;
	const bool connected = m_state == QLatin1String("verbunden");
	QMenu m(this);
	m.addAction(faIcon(QStringLiteral("download")), T("files.m.download"), this, [this, sel] { download(sel, true); })->setEnabled(!sel.isEmpty());
	m.addAction(faIcon(QStringLiteral("list-check")), T("files.m.queue"), this, [this, sel] { download(sel, false); })->setEnabled(!sel.isEmpty());
	m.addAction(faIcon(QStringLiteral("r-folder-open")), T("files.m.enter"), this, [this, sel] { setRemoteDir(sel.first().toObject().value(QStringLiteral("path")).toString()); })->setEnabled(oneDir);
	m.addAction(faIcon(QStringLiteral("pen-to-square")), T("files.m.view"), this, [this] { remoteView(); })->setEnabled(oneFile);
	m.addSeparator();
	m.addAction(faIcon(QStringLiteral("folder-plus")), T("files.m.mkdir"), this, [this] { remoteMkdir(false); })->setEnabled(connected);
	m.addAction(faIcon(QStringLiteral("folder-tree")), T("files.m.mkdir.enter"), this, [this] { remoteMkdir(true); })->setEnabled(connected);
	m.addAction(faIcon(QStringLiteral("file-circle-plus")), T("files.m.mkfile"), this, [this] { remoteMkfile(); })->setEnabled(connected);
	m.addAction(faIcon(QStringLiteral("arrows-rotate")), T("files.m.refresh") + QStringLiteral("\tF5"), this, [this] { requestList(m_remoteDir); });
	m.addSeparator();
	m.addAction(faIcon(QStringLiteral("trash-can")), T("files.m.delete") + QStringLiteral("\tEntf"), this, [this] { remoteDelete(); })->setEnabled(!sel.isEmpty());
	m.addAction(faIcon(QStringLiteral("i-cursor")), T("files.m.rename") + QStringLiteral("\tF2"), this, [this] { remoteRename(); })->setEnabled(one);
	m.addAction(faIcon(QStringLiteral("link")), T("files.m.urls"), this, [this] { copyUrls(); })->setEnabled(!sel.isEmpty());
	m.addAction(faIcon(QStringLiteral("user-lock")), T("files.m.chmod"), this, [this] { remoteChmod(); })->setEnabled(!sel.isEmpty());
	m.exec(m_remoteList->viewport()->mapToGlobal(pos));
}

void FilesTab::handleResult(const QJsonObject& r)
{
	const quint64 req = quint64(r.value(QStringLiteral("req")).toInteger());
	const QString op = r.value(QStringLiteral("op")).toString();
	if (op == QLatin1String("list"))
	{
		const QString asked = m_listReqs.take(req);
		if (r.contains(QStringLiteral("error")))
		{
			const QString p = asked.isEmpty() ? r.value(QStringLiteral("path")).toString() : asked;
			if (p == m_remoteDir)
				m_remoteStatus->setText(T("files.list.failed").arg(r.value(QStringLiteral("error")).toString()));
			if (QTreeWidgetItem* n = remoteNode(p, false))
				n->setChildIndicatorPolicy(QTreeWidgetItem::DontShowIndicatorWhenChildless);
			return;
		}
		fillRemoteList(r.value(QStringLiteral("path")).toString(), r.value(QStringLiteral("entries")).toArray());
		return;
	}
	auto done = m_reqDone.take(req);
	if (r.contains(QStringLiteral("error")))
		emit status(r.value(QStringLiteral("error")).toString().section(QLatin1Char('\n'), 0, 0));
	if (done)
		done(r);
}

void FilesTab::remoteMkdir(bool enter)
{
	m_bar->prompt(T("files.p.mkdir").arg(m_remoteDir), T("files.p.mkdir.default"), [this, enter](const QString& name) {
		const QString n = name.trimmed();
		if (n.isEmpty())
			return;
		const QString p = n.startsWith(QLatin1Char('/')) ? n : joinRemote(m_remoteDir, n);
		const QJsonObject r = callObj({ { QStringLiteral("op"), QStringLiteral("ft_mkdir") }, { QStringLiteral("path"), p }, { QStringLiteral("enter"), enter } });
		m_reqDone.insert(quint64(r.value(QStringLiteral("req")).toInteger()), [this, p, enter](const QJsonObject& res) {
			if (res.contains(QStringLiteral("error")))
				return;
			m_remoteCache.remove(parentRemote(p));
			if (enter)
				setRemoteDir(p);
			else
				requestList(m_remoteDir);
		});
	}, T("popup.title.mkdir"));
}

void FilesTab::remoteMkfile()
{
	m_bar->prompt(T("files.p.mkfile").arg(m_remoteDir), QString(), [this](const QString& name) {
		const QString n = name.trimmed();
		if (n.isEmpty())
			return;
		const QString p = n.startsWith(QLatin1Char('/')) ? n : joinRemote(m_remoteDir, n);
		const QJsonObject r = callObj({ { QStringLiteral("op"), QStringLiteral("ft_mkfile") }, { QStringLiteral("path"), p } });
		m_reqDone.insert(quint64(r.value(QStringLiteral("req")).toInteger()), [this](const QJsonObject&) { requestList(m_remoteDir); });
	}, T("popup.title.mkfile"));
}

void FilesTab::remoteDelete()
{
	const QJsonArray sel = selectedRemote();
	if (sel.isEmpty())
		return;
	m_bar->ask(T("files.q.delete.remote").arg(sel.size()), { T("files.delete.yes"), T("files.cancel") }, [this, sel](int i) {
		if (i != 0)
			return;
		QJsonArray paths;
		for (const QJsonValue& v : sel)
			paths.append(QJsonObject{ { QStringLiteral("path"), v.toObject().value(QStringLiteral("path")) }, { QStringLiteral("dir"), v.toObject().value(QStringLiteral("dir")) } });
		const QJsonObject r = callObj({ { QStringLiteral("op"), QStringLiteral("ft_delete") }, { QStringLiteral("paths"), paths } });
		m_reqDone.insert(quint64(r.value(QStringLiteral("req")).toInteger()), [this](const QJsonObject&) { requestList(m_remoteDir); });
	}, true);
}

void FilesTab::remoteRename()
{
	const QJsonArray sel = selectedRemote();
	if (sel.size() != 1)
		return;
	const QString from = sel.first().toObject().value(QStringLiteral("path")).toString();
	const QString old = remoteName(from);
	m_bar->prompt(T("files.p.rename").arg(old), old, [this, from, old](const QString& name) {
		const QString n = name.trimmed();
		if (n.isEmpty() || n == old)
			return;
		const QString to = n.startsWith(QLatin1Char('/')) ? n : joinRemote(parentRemote(from), n);
		const QJsonObject r = callObj({ { QStringLiteral("op"), QStringLiteral("ft_rename") }, { QStringLiteral("from"), from }, { QStringLiteral("to"), to } });
		m_reqDone.insert(quint64(r.value(QStringLiteral("req")).toInteger()), [this](const QJsonObject&) { requestList(m_remoteDir); });
	}, T("popup.title.rename"));
}

void FilesTab::remoteChmod()
{
	const QJsonArray sel = selectedRemote();
	if (sel.isEmpty())
		return;
	bool anyDir = false;
	int mode = -1;
	for (const QJsonValue& v : sel)
	{
		const QJsonObject e = v.toObject();
		anyDir = anyDir || e.value(QStringLiteral("dir")).toBool();
		if (mode < 0 && e.value(QStringLiteral("perms")).isDouble())
			mode = e.value(QStringLiteral("perms")).toInt() & 0777;
	}
	if (mode < 0)
		mode = anyDir ? 0755 : 0644;
	// Dialog wie beim Vorbild: Kästchen je Besitzer, Gruppe, Öffentlich und der Zahlenwert.
	QDialog dlg(this);
	dlg.setWindowTitle(T("files.chmod.title"));
	auto* v = new QVBoxLayout(&dlg);
	auto* intro = new QLabel(sel.size() == 1 ? T("files.chmod.one").arg(remoteName(sel.first().toObject().value(QStringLiteral("path")).toString())) : T("files.chmod.many").arg(sel.size()), &dlg);
	intro->setWordWrap(true);
	v->addWidget(intro);
	QList<QCheckBox*> boxes;
	const char* groups[] = { "files.chmod.owner", "files.chmod.group", "files.chmod.public" };
	const char* bits[] = { "files.chmod.read", "files.chmod.write", "files.chmod.exec" };
	for (int g = 0; g < 3; ++g)
	{
		auto* box = new QGroupBox(T(groups[g]), &dlg);
		auto* h = new QHBoxLayout(box);
		for (int b = 0; b < 3; ++b)
		{
			auto* c = new QCheckBox(T(bits[b]), box);
			c->setProperty("bit", 1 << (8 - (g * 3 + b)));
			c->setChecked(mode & (1 << (8 - (g * 3 + b))));
			h->addWidget(c);
			boxes << c;
		}
		v->addWidget(box);
	}
	auto* numRow = new QHBoxLayout;
	auto* numLabel = new QLabel(T("files.chmod.numeric"), &dlg);
	auto* num = new QLineEdit(QStringLiteral("%1").arg(mode, 3, 8, QLatin1Char('0')), &dlg);
	num->setMaximumWidth(80);
	num->setInputMask(QStringLiteral("9999"));
	numRow->addWidget(numLabel);
	numRow->addWidget(num);
	numRow->addStretch(1);
	v->addLayout(numRow);
	QCheckBox* recurse = nullptr;
	QRadioButton *all = nullptr, *onlyFiles = nullptr, *onlyDirs = nullptr;
	if (anyDir)
	{
		recurse = new QCheckBox(T("files.chmod.recurse"), &dlg);
		v->addWidget(recurse);
		all = new QRadioButton(T("files.chmod.all"), &dlg);
		onlyFiles = new QRadioButton(T("files.chmod.files"), &dlg);
		onlyDirs = new QRadioButton(T("files.chmod.dirs"), &dlg);
		all->setChecked(true);
		for (QRadioButton* r : { all, onlyFiles, onlyDirs })
		{
			r->setEnabled(false);
			v->addWidget(r);
			connect(recurse, &QCheckBox::toggled, r, &QWidget::setEnabled);
		}
	}
	auto* hint = new QLabel(T("files.chmod.hint"), &dlg);
	hint->setObjectName(QStringLiteral("rjMuted"));
	hint->setWordWrap(true);
	v->addWidget(hint);
	auto* buttons = new QDialogButtonBox(QDialogButtonBox::Ok | QDialogButtonBox::Cancel, &dlg);
	buttons->button(QDialogButtonBox::Ok)->setText(T("files.ow.ok"));
	buttons->button(QDialogButtonBox::Cancel)->setText(T("files.cancel"));
	v->addWidget(buttons);
	bool syncing = false;
	auto fromBoxes = [&] {
		if (syncing)
			return;
		syncing = true;
		int m = num->text().toInt(nullptr, 8) & ~0777;
		for (QCheckBox* c : boxes)
			if (c->isChecked())
				m |= c->property("bit").toInt();
		num->setText(QStringLiteral("%1").arg(m, 3, 8, QLatin1Char('0')));
		syncing = false;
	};
	auto fromNum = [&] {
		if (syncing)
			return;
		syncing = true;
		const int m = num->text().trimmed().toInt(nullptr, 8);
		for (QCheckBox* c : boxes)
			c->setChecked(m & c->property("bit").toInt());
		syncing = false;
	};
	for (QCheckBox* c : boxes)
		connect(c, &QCheckBox::toggled, &dlg, fromBoxes);
	connect(num, &QLineEdit::textEdited, &dlg, fromNum);
	connect(buttons, &QDialogButtonBox::accepted, &dlg, &QDialog::accept);
	connect(buttons, &QDialogButtonBox::rejected, &dlg, &QDialog::reject);
	if (dlg.exec() != QDialog::Accepted)
		return;
	bool ok = false;
	const int value = num->text().trimmed().toInt(&ok, 8);
	if (!ok)
		return;
	QJsonArray paths;
	for (const QJsonValue& x : sel)
		paths.append(QJsonObject{ { QStringLiteral("path"), x.toObject().value(QStringLiteral("path")) }, { QStringLiteral("dir"), x.toObject().value(QStringLiteral("dir")) } });
	const QString apply = onlyFiles && onlyFiles->isChecked() ? QStringLiteral("files") : onlyDirs && onlyDirs->isChecked() ? QStringLiteral("dirs") : QStringLiteral("all");
	const QJsonObject r = callObj({ { QStringLiteral("op"), QStringLiteral("ft_chmod") }, { QStringLiteral("paths"), paths }, { QStringLiteral("mode"), value },
	                                { QStringLiteral("recurse"), recurse && recurse->isChecked() }, { QStringLiteral("apply"), apply } });
	m_reqDone.insert(quint64(r.value(QStringLiteral("req")).toInteger()), [this](const QJsonObject&) { requestList(m_remoteDir); });
}

void FilesTab::remoteView()
{
	const QJsonArray sel = selectedRemote();
	if (sel.size() != 1 || sel.first().toObject().value(QStringLiteral("dir")).toBool())
		return;
	const QString remote = sel.first().toObject().value(QStringLiteral("path")).toString();
	const QJsonObject r = callObj({ { QStringLiteral("op"), QStringLiteral("ft_view") }, { QStringLiteral("remote"), remote } });
	m_reqDone.insert(quint64(r.value(QStringLiteral("req")).toInteger()), [this](const QJsonObject& res) {
		if (res.contains(QStringLiteral("error")))
			return;
		const QString local = res.value(QStringLiteral("local")).toString();
		m_edited.insert(local, res.value(QStringLiteral("remote")).toString());
		m_editedStamp.insert(local, QFileInfo(local).lastModified().toMSecsSinceEpoch());
		m_watcher->addPath(local);
		QDesktopServices::openUrl(QUrl::fromLocalFile(local));
		emit status(T("files.edit.opened").arg(QFileInfo(local).fileName()));
	});
}

void FilesTab::copyUrls()
{
	QStringList urls;
	for (const QJsonValue& v : selectedRemote())
	{
		QUrl u;
		u.setScheme(m_info.value(QStringLiteral("url_scheme")).toString());
		u.setHost(m_info.value(QStringLiteral("host")).toString());
		const int port = m_info.value(QStringLiteral("port")).toInt();
		const bool sftp = u.scheme() == QLatin1String("sftp");
		if (port > 0 && port != (sftp ? 22 : 21))
			u.setPort(port);
		const QString user = m_info.value(QStringLiteral("user")).toString();
		if (!user.isEmpty() && user != QLatin1String("anonymous"))
			u.setUserName(user);
		u.setPath(v.toObject().value(QStringLiteral("path")).toString());
		urls << u.toString(QUrl::FullyEncoded);
	}
	QGuiApplication::clipboard()->setText(urls.join(QLatin1Char('\n')));
	emit status(T("files.urls.copied").arg(urls.size()));
}

// ---------------------------------------------------------------------------------------------------------------
// Übertragen

void FilesTab::download(const QJsonArray& entries, bool start, const QString& targetDir)
{
	if (entries.isEmpty())
		return;
	const QString dir = targetDir.isEmpty() ? m_localDir : targetDir;
	QJsonArray items;
	for (const QJsonValue& v : entries)
	{
		const QJsonObject e = v.toObject();
		const QString remote = e.value(QStringLiteral("path")).toString();
		const QString name = remoteName(remote);
		if (name.isEmpty() || name == QLatin1String("..") || name == QLatin1String("."))
			continue;
		items.append(QJsonObject{ { QStringLiteral("dir"), QStringLiteral("down") }, { QStringLiteral("local"), QDir(dir).absoluteFilePath(name) }, { QStringLiteral("remote"), remote },
		                          { QStringLiteral("is_dir"), e.value(QStringLiteral("dir")).toBool() }, { QStringLiteral("size"), e.value(QStringLiteral("size")) }, { QStringLiteral("mtime"), e.value(QStringLiteral("mtime")) } });
	}
	call({ { QStringLiteral("op"), QStringLiteral("ft_enqueue") }, { QStringLiteral("items"), items }, { QStringLiteral("start"), start } });
	if (!start)
		emit status(T("files.queued").arg(items.size()));
	// Nach dem Herunterladen die lokale Liste auffrischen (sobald die Warteschlange leer ist).
	QTimer::singleShot(1500, this, [this] { fillLocalList(); });
}

void FilesTab::upload(const QStringList& paths, bool start, const QString& targetDir)
{
	if (paths.isEmpty())
		return;
	const QString dir = targetDir.isEmpty() ? m_remoteDir : targetDir;
	if (dir.isEmpty())
		return emit status(T("files.not.connected"));
	QJsonArray items;
	for (const QString& p : paths)
	{
		const QFileInfo fi(p);
		items.append(QJsonObject{ { QStringLiteral("dir"), QStringLiteral("up") }, { QStringLiteral("local"), fi.absoluteFilePath() }, { QStringLiteral("remote"), joinRemote(dir, fi.fileName()) },
		                          { QStringLiteral("is_dir"), fi.isDir() }, { QStringLiteral("size"), fi.isDir() ? 0 : fi.size() }, { QStringLiteral("mtime"), fi.lastModified().toSecsSinceEpoch() } });
	}
	call({ { QStringLiteral("op"), QStringLiteral("ft_enqueue") }, { QStringLiteral("items"), items }, { QStringLiteral("start"), start } });
	if (!start)
		emit status(T("files.queued").arg(items.size()));
}

void FilesTab::transferSelection()
{
	// Richtung nach der zuletzt bedienten Seite: lokal markiert → hochladen, sonst herunterladen.
	const QWidget* f = QApplication::focusWidget();
	const bool localFocus = f && (f == m_localList || m_localList->isAncestorOf(f) || f == m_localTree);
	if (localFocus || (selectedRemote().isEmpty() && !selectedLocal().isEmpty()))
		upload(selectedLocal(), true);
	else
		download(selectedRemote(), true);
}

QList<quint64> FilesTab::selectedQueueIds(QTreeWidget* list) const
{
	QList<quint64> ids;
	for (QTreeWidgetItem* it : list->selectedItems())
		ids << it->data(0, RoleId).toULongLong();
	return ids;
}

void FilesTab::queueAction(const QString& action, const QList<quint64>& ids, int priority)
{
	QJsonArray a;
	for (quint64 id : ids)
		a.append(qint64(id));
	QJsonObject c{ { QStringLiteral("op"), QStringLiteral("ft_queue") }, { QStringLiteral("action"), action }, { QStringLiteral("ids"), a } };
	if (priority >= 0)
		c.insert(QStringLiteral("priority"), priority);
	call(c);
}

void FilesTab::queueMenu(QTreeWidget* list, const QPoint& pos)
{
	const QList<quint64> ids = selectedQueueIds(list);
	QMenu m(this);
	if (list == m_queueList)
	{
		m.addAction(faIcon(QStringLiteral("play")), T("files.queue.start"), this, [this] { queueAction(QStringLiteral("start")); })->setEnabled(!m_queueRunning);
		m.addAction(faIcon(QStringLiteral("hourglass-half")), T("files.queue.stop"), this, [this] { queueAction(QStringLiteral("stop")); })->setEnabled(m_queueRunning);
		m.addSeparator();
		QMenu* prio = m.addMenu(T("files.queue.priority"));
		for (int p = 0; p <= 4; ++p)
			prio->addAction(prioText(p), this, [this, ids, p] { queueAction(QStringLiteral("priority"), ids, p); });
		prio->setEnabled(!ids.isEmpty());
		m.addAction(faIcon(QStringLiteral("xmark")), T("files.queue.cancel"), this, [this, ids] { queueAction(QStringLiteral("cancel"), ids); })->setEnabled(!ids.isEmpty());
		m.addAction(faIcon(QStringLiteral("r-trash-can")), T("files.queue.remove"), this, [this, ids] { queueAction(QStringLiteral("remove"), ids); })->setEnabled(!ids.isEmpty());
		m.addSeparator();
		m.addAction(faIcon(QStringLiteral("eraser")), T("files.queue.clear"), this, [this] { queueAction(QStringLiteral("clear")); });
	}
	else if (list == m_failedList)
	{
		m.addAction(faIcon(QStringLiteral("rotate")), T("files.queue.retry"), this, [this, ids] {
			queueAction(QStringLiteral("retry"), ids);
			queueAction(QStringLiteral("start"));
		})->setEnabled(!ids.isEmpty());
		m.addAction(faIcon(QStringLiteral("rotate")), T("files.queue.retry.all"), this, [this] {
			queueAction(QStringLiteral("retry"));
			queueAction(QStringLiteral("start"));
		});
		m.addAction(faIcon(QStringLiteral("r-trash-can")), T("files.queue.remove"), this, [this, ids] { queueAction(QStringLiteral("remove"), ids); })->setEnabled(!ids.isEmpty());
		m.addAction(faIcon(QStringLiteral("eraser")), T("files.queue.clear.failed"), this, [this] { queueAction(QStringLiteral("clear_failed")); });
	}
	else
	{
		m.addAction(faIcon(QStringLiteral("r-trash-can")), T("files.queue.remove"), this, [this, ids] { queueAction(QStringLiteral("remove"), ids); })->setEnabled(!ids.isEmpty());
		m.addAction(faIcon(QStringLiteral("eraser")), T("files.queue.clear.done"), this, [this] { queueAction(QStringLiteral("clear_success")); });
	}
	m.exec(list->viewport()->mapToGlobal(pos));
}

// ---------------------------------------------------------------------------------------------------------------
// Vergleich, Tastatur, Gemerktes

void FilesTab::applyCompare()
{
	const bool on = m_compare->isChecked();
	QHash<QString, QJsonObject> left, right;
	auto collect = [](QTreeWidget* list, QHash<QString, QJsonObject>& into) {
		for (int i = 0; i < list->topLevelItemCount(); ++i)
		{
			QTreeWidgetItem* it = list->topLevelItem(i);
			if (!it->data(0, RoleUp).toBool())
				into.insert(it->text(0), it->data(0, RoleEntry).toJsonObject());
		}
	};
	collect(m_localList, left);
	collect(m_remoteList, right);
	const QColor onlyOne(255, 193, 7, 70), differs(244, 67, 54, 60), newer(76, 175, 80, 60);
	auto paint = [&](QTreeWidget* list, const QHash<QString, QJsonObject>& mine, const QHash<QString, QJsonObject>& other) {
		for (int i = 0; i < list->topLevelItemCount(); ++i)
		{
			QTreeWidgetItem* it = list->topLevelItem(i);
			QBrush b;
			if (on && !it->data(0, RoleUp).toBool())
			{
				const QJsonObject a = mine.value(it->text(0));
				if (!other.contains(it->text(0)))
					b = onlyOne;
				else if (!a.value(QStringLiteral("dir")).toBool())
				{
					const QJsonObject o = other.value(it->text(0));
					if (qint64(a.value(QStringLiteral("size")).toDouble()) != qint64(o.value(QStringLiteral("size")).toDouble()))
						b = differs;
					else if (qint64(a.value(QStringLiteral("mtime")).toDouble()) > qint64(o.value(QStringLiteral("mtime")).toDouble()) + 60)
						b = newer;
				}
			}
			for (int c = 0; c < list->columnCount(); ++c)
				it->setBackground(c, b);
		}
	};
	paint(m_localList, left, right);
	paint(m_remoteList, right, left);
	m_compare->setToolTip(on ? T("files.compare.legend") : T("files.compare.tip"));
}

bool FilesTab::keyNav(QObject* o, QKeyEvent* e)
{
	const bool local = o == m_localList || o == m_localTree;
	const bool list = o == m_localList || o == m_remoteList;
	switch (e->key())
	{
	case Qt::Key_F5:
		local ? fillLocalList() : requestList(m_remoteDir);
		return true;
	case Qt::Key_Backspace:
		if (local)
			setLocalDir(QDir(m_localDir).absoluteFilePath(QStringLiteral("..")));
		else
			setRemoteDir(parentRemote(m_remoteDir));
		return true;
	case Qt::Key_Delete:
		if (!list)
			return false;
		local ? localDelete() : remoteDelete();
		return true;
	case Qt::Key_F2:
		if (!list)
			return false;
		local ? localRename() : remoteRename();
		return true;
	case Qt::Key_Return:
	case Qt::Key_Enter:
		if (!list)
			return false;
		if (auto* l = static_cast<QTreeWidget*>(o); l->currentItem())
			emit l->itemDoubleClicked(l->currentItem(), 0);
		return true;
	default:
		return false;
	}
}

void FilesTab::applySideRatio()
{
	const QList<int> s = m_sideSplit->sizes();
	const int total = s.value(0) + s.value(1);
	if (total > 0)
	{
		const int left = int(total * m_sideRatio + 0.5);
		m_sideSplit->setSizes({ left, total - left });
	}
	m_remoteSplit->setSizes(m_localSplit->sizes());
}

bool FilesTab::eventFilter(QObject* o, QEvent* e)
{
	// Erst nach der eigenen Aufteilung des Teilers anwenden (sonst überschreibt er den Anteil wieder).
	if (o == m_sideSplit && (e->type() == QEvent::Resize || e->type() == QEvent::Show))
		QMetaObject::invokeMethod(this, [this] { applySideRatio(); }, Qt::QueuedConnection);
	if (e->type() == QEvent::KeyPress && keyNav(o, static_cast<QKeyEvent*>(e)))
		return true;
	return ToolTab::eventFilter(o, e);
}

void FilesTab::loadState()
{
	const QJsonObject s = m_saved;
	applyWidths(m_localList, s.value(QStringLiteral("cols_local")), m_localList->columnCount());
	applyWidths(m_remoteList, s.value(QStringLiteral("cols_remote")), m_remoteList->columnCount());
	for (QTreeWidget* q : { m_queueList, m_failedList, m_doneList })
		applyWidths(q, s.value(QStringLiteral("cols_queue")), q->columnCount());
	auto split = [&](QSplitter* sp, const char* key) {
		const QByteArray b = QByteArray::fromBase64(s.value(QString::fromLatin1(key)).toString().toLatin1());
		if (!b.isEmpty())
			sp->restoreState(b);
	};
	split(m_mainSplit, "split_main");
	m_sideRatio = qBound(0.15, s.value(QStringLiteral("side_ratio")).toDouble(0.5), 0.85);
	split(m_localSplit, "split_local");
	m_remoteSplit->setSizes(m_localSplit->sizes());
	auto sort = [&](QTreeWidget* l, const char* key) {
		const QJsonObject o = s.value(QString::fromLatin1(key)).toObject();
		l->sortByColumn(o.value(QStringLiteral("col")).toInt(0), o.value(QStringLiteral("desc")).toBool() ? Qt::DescendingOrder : Qt::AscendingOrder);
	};
	sort(m_localList, "sort_local");
	sort(m_remoteList, "sort_remote");
	m_compare->setChecked(s.value(QStringLiteral("compare")).toBool());
}

void FilesTab::saveState()
{
	QJsonObject s = m_saved;
	s.insert(QStringLiteral("local_dir"), m_localDir);
	if (!m_remoteDir.isEmpty())
		s.insert(QStringLiteral("remote_dir"), m_remoteDir);
	s.insert(QStringLiteral("cols_local"), headerWidths(m_localList));
	s.insert(QStringLiteral("cols_remote"), headerWidths(m_remoteList));
	s.insert(QStringLiteral("cols_queue"), headerWidths(m_queueList));
	s.insert(QStringLiteral("split_main"), QString::fromLatin1(m_mainSplit->saveState().toBase64()));
	s.insert(QStringLiteral("side_ratio"), m_sideRatio);
	s.insert(QStringLiteral("split_local"), QString::fromLatin1(m_localSplit->saveState().toBase64()));
	s.remove(QStringLiteral("split_side"));
	s.remove(QStringLiteral("split_remote"));
	s.insert(QStringLiteral("sort_local"), QJsonObject{ { QStringLiteral("col"), m_localList->sortColumn() }, { QStringLiteral("desc"), m_localList->header()->sortIndicatorOrder() == Qt::DescendingOrder } });
	s.insert(QStringLiteral("sort_remote"), QJsonObject{ { QStringLiteral("col"), m_remoteList->sortColumn() }, { QStringLiteral("desc"), m_remoteList->header()->sortIndicatorOrder() == Qt::DescendingOrder } });
	s.insert(QStringLiteral("compare"), m_compare->isChecked());
	m_saved = s;
	m_backend->edit(QString::fromUtf8(QJsonDocument(QJsonObject{ { QStringLiteral("op"), QStringLiteral("ft_state_set") }, { QStringLiteral("key"), m_key }, { QStringLiteral("state"), s } }).toJson(QJsonDocument::Compact)));
}
