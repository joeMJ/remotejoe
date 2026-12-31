#include "trustpage.h"

#include "faicons.h"
#include "formpopup.h"
#include "rjhost.h"

#include <QtCore/QCollator>
#include <QtCore/QDateTime>
#include <QtCore/QJsonArray>
#include <QtCore/QJsonDocument>
#include <QtCore/QPointer>
#include <QtCore/QTimer>
#include <QtWidgets/QApplication>
#include <QtWidgets/QComboBox>
#include <QtWidgets/QHeaderView>
#include <QtWidgets/QLineEdit>
#include <QtWidgets/QProgressBar>
#include <QtWidgets/QScrollArea>
#include <QtWidgets/QScrollBar>
#include <QtWidgets/QSpinBox>
#include <QtWidgets/QTabWidget>
#include <QtWidgets/QTableWidget>
#include <QtWidgets/QToolButton>

#include <algorithm>
#include <memory>

namespace
{
QJsonObject parse(const QString& s) { return QJsonDocument::fromJson(s.toUtf8()).object(); }

QString kindText(const TrustPage::Text& T, const QJsonObject& e)
{
	return T((QByteArray("trust.kind.") + e.value(QStringLiteral("kind")).toString().toLatin1()).constData());
}

QString address(const QJsonObject& e)
{
	const QString host = e.value(QStringLiteral("host")).toString();
	const int port = e.value(QStringLiteral("port")).toInt();
	if (port == 0)
		return host;
	return (host.contains(QLatin1Char(':')) ? QStringLiteral("[%1]:%2") : QStringLiteral("%1:%2")).arg(host).arg(port);
}

QStringList prints(const QJsonObject& e)
{
	QStringList l;
	if (const QString f = e.value(QStringLiteral("fingerprint")).toString(); !f.isEmpty())
		l << f;
	if (const QString f = e.value(QStringLiteral("fingerprint_md5")).toString(); !f.isEmpty())
		l << QStringLiteral("MD5 ") + f;
	return l;
}

/// Name des zugehörigen Ziels, sonst die Namen aller Ziele unter dieser Adresse.
QStringList names(const QJsonObject& e)
{
	if (const QString t = e.value(QStringLiteral("target_name")).toString(); !t.isEmpty())
		return { t };
	QStringList l;
	for (const QJsonValue& v : e.value(QStringLiteral("names")).toArray())
		l << v.toString();
	return l;
}

enum Col { ColKind, ColHost, ColName, ColPrint, ColDate, ColTools };

/// Umbruch im Fingerabdruck erlauben (sonst wäre die Spalte breiter als die Seite).
QString breakable(const QString& s)
{
	QString out;
	for (int i = 0; i < s.size(); ++i)
	{
		out += s.at(i);
		if (i % 3 == 2)
			out += QChar(0x200b);
	}
	return out;
}
} // namespace

TrustPage::TrustPage(Text text, Edit edit, QWidget* parent)
  : QWidget(parent)
  , m_text(std::move(text))
  , m_edit(std::move(edit))
{
	auto* v = new QVBoxLayout(this);
	auto* about = new QLabel(m_text("trust.about"), this);
	about->setWordWrap(true);
	v->addWidget(about);
	m_state = new QLabel(this);
	m_state->setObjectName(QStringLiteral("trustState"));
	m_state->setWordWrap(true);
	v->addWidget(m_state);
	auto* find = new QHBoxLayout;
	m_search = new QLineEdit(this);
	m_search->setObjectName(QStringLiteral("trustSearch"));
	m_search->setPlaceholderText(m_text("trust.search"));
	m_search->setAccessibleName(m_text("trust.search"));
	m_search->setClearButtonEnabled(true);
	find->addWidget(m_search, 1);
	m_count = new QLabel(this);
	m_count->setObjectName(QStringLiteral("trustCount"));
	find->addWidget(m_count);
	v->addLayout(find);
	// Unter dem Suchfeld: Erscheint der Hinweis, bleibt das Suchfeld an seiner Stelle.
	m_noMatch = new QLabel(m_text("trust.nomatch"), this);
	m_noMatch->setWordWrap(true);
	v->addWidget(m_noMatch);
	// Erst suchen, wenn das Tippen kurz ruht (die Liste kann lang sein).
	m_wait.setSingleShot(true);
	m_wait.setInterval(200);
	connect(m_search, &QLineEdit::textChanged, this, [this] { m_wait.start(); });
	connect(&m_wait, &QTimer::timeout, this, [this] {
		m_table->setRowCount(0);
		fill();
	});
	m_table = new QTableWidget(0, 6, this);
	m_table->setObjectName(QStringLiteral("trustTable"));
	m_table->setHorizontalHeaderLabels({ m_text("trust.col.kind"), m_text("trust.col.host"), m_text("trust.col.name"), m_text("trust.col.fp"), m_text("trust.col.date"), QString() });
	m_table->setEditTriggers(QAbstractItemView::NoEditTriggers);
	m_table->setSelectionBehavior(QAbstractItemView::SelectRows);
	m_table->setSelectionMode(QAbstractItemView::SingleSelection);
	m_table->setWordWrap(true);
	m_table->setTextElideMode(Qt::ElideNone);
	m_table->setVerticalScrollMode(QAbstractItemView::ScrollPerPixel);
	m_table->verticalHeader()->hide();
	m_table->horizontalHeader()->setSectionResizeMode(QHeaderView::ResizeToContents);
	m_table->horizontalHeader()->setSectionResizeMode(ColPrint, QHeaderView::Stretch);
	m_table->setMinimumHeight(320);
	connect(m_table->verticalScrollBar(), &QScrollBar::valueChanged, this, [this](int at) {
		if (m_table->rowCount() < m_view.size() && at > m_table->verticalScrollBar()->maximum() - 2 * m_table->height())
			more();
	});
	// Klick auf eine Spalte sortiert, ein weiterer kehrt um.
	m_table->horizontalHeader()->setSectionsClickable(true);
	m_table->horizontalHeader()->setSortIndicatorShown(true);
	m_table->horizontalHeader()->setSortIndicator(ColHost, Qt::AscendingOrder);
	connect(m_table->horizontalHeader(), &QHeaderView::sectionClicked, this, [this](int c) {
		if (c > ColDate)
		{
			m_table->horizontalHeader()->setSortIndicator(m_sort, m_order);
			return;
		}
		m_order = c == m_sort && m_order == Qt::AscendingOrder ? Qt::DescendingOrder : Qt::AscendingOrder;
		m_sort = c;
		m_table->horizontalHeader()->setSortIndicator(m_sort, m_order);
		m_table->setRowCount(0);
		fill();
	});
	connect(m_table->horizontalHeader(), &QHeaderView::sectionResized, m_table, [this](int i, int, int) {
		if (i == ColPrint)
			QTimer::singleShot(0, m_table, &QTableView::resizeRowsToContents);
	});
	v->addWidget(m_table, 1);
}

QJsonObject TrustPage::call(QJsonObject args)
{
	args.insert(QStringLiteral("op"), QStringLiteral("trust"));
	return parse(m_edit(args));
}

RjHostWindow* TrustPage::hostWindow() const
{
	for (QWidget* w : QApplication::topLevelWidgets())
		if (auto* h = dynamic_cast<RjHostWindow*>(w))
			return h;
	return nullptr;
}

void TrustPage::showEvent(QShowEvent* e)
{
	QWidget::showEvent(e);
	reload();
}

void TrustPage::clearOnLock()
{
	m_open = false;
	m_writable = false;
	m_rows.clear();
	m_search->clear();
	m_wait.stop();
	fill();
}

void TrustPage::reload(bool resetSearch)
{
	if (resetSearch)
	{
		m_search->clear();
		m_wait.stop();
	}
	const QJsonObject r = call({ { QStringLiteral("do"), QStringLiteral("list") } });
	m_rows.clear();
	for (const QJsonValue& v : r.value(QStringLiteral("rows")).toArray())
		m_rows << v.toObject();
	m_open = r.value(QStringLiteral("open")).toBool();
	m_writable = r.value(QStringLiteral("writable")).toBool();
	fill();
}

void TrustPage::fill()
{
	const QStringList words = m_search->text().split(QLatin1Char(' '), Qt::SkipEmptyParts);
	QList<QJsonObject> rows;
	for (const QJsonObject& e : std::as_const(m_rows))
	{
		const QString in = address(e) + QLatin1Char(' ') + names(e).join(QLatin1Char(' '));
		if (std::all_of(words.begin(), words.end(), [&in](const QString& w) { return in.contains(w, Qt::CaseInsensitive); }))
			rows << e;
	}
	// Zahlen der Größe nach: 192.0.2.9 vor 192.0.2.10.
	QCollator order;
	order.setNumericMode(true);
	order.setCaseSensitivity(Qt::CaseInsensitive);
	auto key = [this](const QJsonObject& e, int c) {
		return c == ColKind ? kindText(m_text, e) : c == ColName ? names(e).join(QLatin1Char(' ')) : c == ColPrint ? prints(e).join(QString()) : c == ColDate ? e.value(QStringLiteral("accepted")).toString() : address(e);
	};
	std::stable_sort(rows.begin(), rows.end(), [&](const QJsonObject& a, const QJsonObject& b) {
		const QString ka = key(a, m_sort), kb = key(b, m_sort);
		// Ohne Name bzw. Zeitpunkt immer ans Ende.
		if (ka.isEmpty() != kb.isEmpty())
			return kb.isEmpty();
		const int n = order.compare(ka, kb);
		if (n)
			return m_order == Qt::AscendingOrder ? n < 0 : n > 0;
		return order.compare(address(a), address(b)) < 0;
	});
	m_state->setText(!m_open ? m_text("trust.locked") : m_rows.isEmpty() ? m_text("trust.empty") : QString());
	m_noMatch->setVisible(m_open && !m_rows.isEmpty() && rows.isEmpty());
	m_state->setVisible(!m_state->text().isEmpty());
	m_search->setEnabled(m_open && !m_rows.isEmpty());
	m_count->setText(m_rows.isEmpty() ? QString() : words.isEmpty() ? (m_rows.size() == 1 ? m_text("trust.count.one") : m_text("trust.count").arg(m_rows.size())) : m_text("trust.count.of").arg(rows.size()).arg(m_rows.size()));
	const int at = m_table->verticalScrollBar()->value(), had = m_table->rowCount();
	m_view = rows;
	m_table->setRowCount(0);
	more();
	// Nach Ändern oder Löschen an derselben Stelle bleiben.
	while (m_table->rowCount() < qMin(had, int(m_view.size())))
		more();
	QTimer::singleShot(0, m_table, [t = m_table, at] { t->verticalScrollBar()->setValue(at); });
}

void TrustPage::more()
{
	// Stückweise: Tausende Zeilen auf einmal anzulegen dauert Sekunden. Der Rest folgt beim Rollen.
	const int from = m_table->rowCount(), to = qMin(int(m_view.size()), from + 200);
	const bool writable = m_writable;
	m_table->setRowCount(to);
	for (int i = from; i < to; ++i)
	{
		const QJsonObject e = m_view.at(i);
		// Viele Ziele unter einer Adresse: drei nennen, alle im Hinweis.
		const QStringList all = names(e);
		const QString who = all.size() > 3 ? all.mid(0, 3).join(QLatin1Char('\n')) + QLatin1Char('\n') + m_text("trust.name.more").arg(all.size() - 3) : all.join(QLatin1Char('\n'));
		QStringList shown;
		for (const QString& f : prints(e))
			shown << breakable(f);
		const QDateTime d = QDateTime::fromString(e.value(QStringLiteral("accepted")).toString(), QStringLiteral("yyyy-MM-dd HH:mm"));
		QString when = d.toString(QStringLiteral("dd.MM.yyyy HH:mm"));
		if (e.value(QStringLiteral("manual")).toBool())
			when += QLatin1Char('\n') + m_text("trust.manual");
		const QStringList cells{ kindText(m_text, e) + QLatin1Char('\n') + e.value(QStringLiteral("algorithm")).toString(), address(e), who, shown.join(QLatin1Char('\n')), when };
		for (int c = 0; c < cells.size(); ++c)
		{
			auto* it = new QTableWidgetItem(cells.at(c));
			it->setTextAlignment(Qt::AlignLeft | Qt::AlignTop);
			if (c == ColName)
				it->setToolTip(all.join(QLatin1Char('\n')));
			if (c == ColPrint)
			{
				const QString full = prints(e).join(QLatin1Char('\n'));
				it->setToolTip(full);
				it->setData(Qt::AccessibleTextRole, full);
			}
			m_table->setItem(i, c, it);
		}
		auto* box = new QWidget(m_table);
		auto* h = new QHBoxLayout(box);
		h->setContentsMargins(4, 2, 4, 2);
		h->setSpacing(2);
		auto button = [&](const char* icon, const char* tip) {
			auto* b = new QToolButton(box);
			b->setIcon(faIcon(QString::fromLatin1(icon)));
			b->setAutoRaise(true);
			b->setToolTip(m_text(tip));
			b->setAccessibleName(m_text(tip));
			b->setEnabled(writable);
			h->addWidget(b, 0, Qt::AlignTop);
			return b;
		};
		// Erst nach dem Klick handeln: Die Liste wird dabei neu aufgebaut, der Knopf also gelöscht.
		connect(button("pen-to-square", "trust.edit"), &QToolButton::clicked, this, [this, e] { QTimer::singleShot(0, this, [this, e] { change(e); }); });
		connect(button("trash-can", "trust.delete"), &QToolButton::clicked, this, [this, e] { QTimer::singleShot(0, this, [this, e] { remove(e); }); });
		m_table->setCellWidget(i, ColTools, box);
	}
	for (int i = from; i < to; ++i)
		m_table->resizeRowToContents(i);
}

void TrustPage::remove(const QJsonObject& e)
{
	RjHostWindow* w = hostWindow();
	if (!w)
		return;
	const QString text = m_text("trust.delete.ask").arg(kindText(m_text, e), address(e), breakable(prints(e).join(QLatin1Char('\n'))));
	w->confirm(text, { m_text("bar.delete.button") }, true, [guard = QPointer<TrustPage>(this), id = e.value(QStringLiteral("id"))](int b) {
		if (b != 0 || !guard)
			return;
		guard->call({ { QStringLiteral("do"), QStringLiteral("delete") }, { QStringLiteral("ids"), QJsonArray{ id } } });
		guard->reload();
	});
}

void TrustPage::change(const QJsonObject& e)
{
	RjHostWindow* w = hostWindow();
	if (!w)
		return;
	auto* p = new FormPopup(w->tabs(), m_text("trust.edit.title"), m_text("trust.edit.text").arg(kindText(m_text, e), breakable(prints(e).join(QLatin1Char('\n')))), m_text("trust.edit.ok"), m_text("bar.cancel"));
	auto* host = new QLineEdit(e.value(QStringLiteral("host")).toString(), p->card());
	auto* port = new QSpinBox(p->card());
	const int old = e.value(QStringLiteral("port")).toInt();
	port->setRange(old == 0 ? 0 : 1, 65535);
	port->setValue(old);
	p->form()->addRow(m_text("trust.edit.host"), host);
	p->form()->addRow(m_text("trust.edit.port"), port);
	p->accept = [guard = QPointer<TrustPage>(this), host, port, id = e.value(QStringLiteral("id"))]() -> QString {
		if (!guard)
			return {};
		const QJsonObject r = guard->call({ { QStringLiteral("do"), QStringLiteral("change") }, { QStringLiteral("id"), id }, { QStringLiteral("host"), host->text() }, { QStringLiteral("port"), port->value() } });
		if (r.contains(QStringLiteral("error")))
			return r.value(QStringLiteral("error")).toString();
		guard->reload();
		return {};
	};
	p->open(host);
}

namespace {
/// „Bitte warten“ mit Fortschrittsbalken über dem ganzen Fenster; solange es steht, ist die Bedienung gesperrt.
class WaitPopup : public QFrame
{
public:
	WaitPopup(QWidget* host, const QString& title)
	  : QFrame(host)
	  , m_host(host)
	  , m_card(new QFrame(this))
	  , m_text(new QLabel(m_card))
	  , m_bar(new QProgressBar(m_card))
	{
		setObjectName(QStringLiteral("trustWait"));
		setAttribute(Qt::WA_NoSystemBackground);
		setFocusPolicy(Qt::StrongFocus);
		m_card->setObjectName(QStringLiteral("rjPopup"));
		m_card->setAttribute(Qt::WA_StyledBackground);
		m_card->setStyleSheet(QStringLiteral("QFrame#rjPopup{background:palette(window);border:1px solid palette(mid);border-radius:12px}"));
		auto* v = new QVBoxLayout(m_card);
		v->setContentsMargins(20, 18, 20, 18);
		v->setSpacing(10);
		auto* head = new QLabel(title, m_card);
		QFont f = head->font();
		f.setBold(true);
		f.setPointSizeF(f.pointSizeF() * 1.2);
		head->setFont(f);
		v->addWidget(head);
		m_text->setWordWrap(true);
		v->addWidget(m_text);
		m_bar->setAccessibleName(title);
		v->addWidget(m_bar);
		qApp->installEventFilter(this);
		show();
		place();
		setFocus(Qt::OtherFocusReason);
	}
	void step(const QString& text, int done, int total)
	{
		m_text->setText(text);
		m_bar->setRange(0, qMax(1, total));
		m_bar->setValue(done);
		place();
	}

protected:
	void paintEvent(QPaintEvent*) override
	{
		QPainter p(this);
		p.fillRect(rect(), QColor(0, 0, 0, 64));
	}
	bool eventFilter(QObject* o, QEvent* e) override
	{
		if (o == m_host && e->type() == QEvent::Resize)
			place();
		switch (e->type())
		{
		case QEvent::Close:
			// Fenster nicht mitten in der Übernahme schließen.
			if (o != m_host)
				return false;
			e->ignore();
			return true;
		case QEvent::KeyPress:
		case QEvent::KeyRelease:
		case QEvent::Shortcut:
		case QEvent::ShortcutOverride:
		case QEvent::MouseButtonPress:
		case QEvent::MouseButtonRelease:
		case QEvent::MouseButtonDblClick:
		case QEvent::Wheel:
		case QEvent::ContextMenu:
			return o->isWidgetType() || o->isWindowType();
		default:
			return false;
		}
	}

private:
	void place()
	{
		setGeometry(m_host->rect());
		const int w = qMin(480, qMax(260, width() - 40));
		m_card->setFixedWidth(w);
		m_card->layout()->activate();
		m_card->resize(w, m_card->layout()->hasHeightForWidth() ? m_card->layout()->totalHeightForWidth(w) : m_card->sizeHint().height());
		m_card->move((width() - w) / 2, qMax(10, (height() - m_card->height()) / 2));
		raise();
	}
	QWidget* m_host;
	QFrame* m_card;
	QLabel* m_text;
	QProgressBar* m_bar;
};

/// Übernahme in Schritten mit Fortschritt, danach Abschluss oder Fehler als Popup; `then` nach dessen Schließen.
void runImport(QWidget* win, const TrustPage::Text& T, const TrustPage::Edit& edit, const QJsonArray& mine, const std::function<void()>& then)
{
	auto call = [edit](const char* what, const QJsonArray& ids = {}) {
		return parse(edit({ { QStringLiteral("op"), QStringLiteral("trust") }, { QStringLiteral("do"), QString::fromLatin1(what) }, { QStringLiteral("mine"), ids } }));
	};
	QPointer<WaitPopup> wait = new WaitPopup(win, T("trust.import.wait"));
	auto finish = [win, T, then, wait](const QString& title, const QString& text) {
		delete wait.data();
		auto* p = new FormPopup(win, title, text, T("trust.import.close"), QString());
		p->setObjectName(QStringLiteral("trustImportResult"));
		QObject::connect(p, &QObject::destroyed, win, [then, win] { QTimer::singleShot(0, win, then); });
		p->open(p);
	};
	auto failed = [T, finish](const QString& why) { finish(T("trust.import.failed"), T("trust.import.failed.text").arg(why)); };
	const QJsonObject b = call("import_begin", mine);
	if (b.contains(QStringLiteral("error")))
	{
		failed(b.value(QStringLiteral("error")).toString());
		return;
	}
	const int total = b.value(QStringLiteral("total")).toInt();
	wait->step(T("trust.import.step").arg(0).arg(total), 0, total);
	auto* timer = new QTimer(wait);
	QObject::connect(timer, &QTimer::timeout, wait, [=] {
		const QJsonObject r = call("import_step");
		if (r.contains(QStringLiteral("error")))
		{
			timer->stop();
			QTimer::singleShot(0, win, [failed, r] { failed(r.value(QStringLiteral("error")).toString()); });
			return;
		}
		const int done = r.value(QStringLiteral("done")).toInt();
		wait->step(T("trust.import.step").arg(done).arg(total), done, total);
		if (done < total)
			return;
		timer->stop();
		wait->step(T("trust.import.saving"), total, total);
		// Der Text soll zu sehen sein, bevor das Speichern den Faden belegt.
		QTimer::singleShot(80, win, [=] {
			const QJsonObject s = call("import_save");
			if (s.contains(QStringLiteral("error")))
			{
				failed(s.value(QStringLiteral("error")).toString());
				return;
			}
			// Die Entsperrung liegt vor der Übernahme. Erst jetzt ist der neue
			// Bestand gespeichert und für die offene Einstellungsseite verfügbar.
			for (auto* page : win->findChildren<TrustPage*>())
				page->reload();
			const int n = s.value(QStringLiteral("added")).toInt();
			finish(T("trust.import.done"), n == 1 ? T("trust.import.done.one") : T("trust.import.done.text").arg(n));
		});
	});
	timer->start(15);
}
} // namespace

void TrustPage::offerImport(RjHostWindow* w, const Text& T, const Edit& edit, const std::function<void()>& then)
{
	const QJsonObject r = parse(edit({ { QStringLiteral("op"), QStringLiteral("trust") }, { QStringLiteral("do"), QStringLiteral("import_info") } }));
	const QJsonArray counts = r.value(QStringLiteral("counts")).toArray(), conflicts = r.value(QStringLiteral("conflicts")).toArray();
	if (counts.isEmpty() && conflicts.isEmpty())
	{
		then();
		return;
	}
	// Je Herkunft ein Absatz: Dateien dieses Arbeitsplatzes, danach die Listen der Erweiterungen.
	QString text, last;
	bool files = !conflicts.isEmpty(), first = true;
	for (const QJsonValue& v : counts)
	{
		const QJsonObject c = v.toObject();
		const QJsonValue o = c.value(QStringLiteral("origin"));
		const QString from = o.isNull() || o.isUndefined() ? T("trust.import.files") : o.toString().isEmpty() ? T("trust.import.extension") : o.toString();
		files = files || o.isNull() || o.isUndefined();
		if (first || from != last)
			text += QStringLiteral("\n\n") + T("trust.import.from").arg(from);
		first = false;
		last = from;
		text += QStringLiteral("\n• %1: %2").arg(kindText(T, c)).arg(c.value(QStringLiteral("count")).toInt());
	}
	text.prepend(T(files ? "trust.import.text" : "trust.import.text.extension"));
	if (!conflicts.isEmpty())
		text += QStringLiteral("\n\n") + (conflicts.size() == 1 ? T("trust.import.conflict.one") : T("trust.import.conflicts").arg(conflicts.size()));
	// Über dem ganzen Fenster, auch über dem Baum.
	auto* p = new FormPopup(w->widget(), T("trust.import.title"), text, T("trust.import.ok"), T("trust.import.later"));
	p->setObjectName(QStringLiteral("trustImport"));
	QList<QPair<QString, QComboBox*>> choice;
	QFormLayout* f = p->form();
	QWidget* in = p->card();
	if (conflicts.size() > 4)
	{
		// Viele Widersprüche: eigener Rollbereich, damit die Knöpfe sichtbar bleiben.
		auto* s = new QScrollArea(p->card());
		in = new QWidget(s);
		f = new QFormLayout(in);
		s->setWidget(in);
		s->setWidgetResizable(true);
		s->setFrameShape(QFrame::NoFrame);
		s->setFixedHeight(240);
		p->form()->addRow(s);
	}
	for (const QJsonValue& v : conflicts)
	{
		const QJsonObject mine = v.toObject().value(QStringLiteral("mine")).toObject(), db = v.toObject().value(QStringLiteral("database")).toObject();
		auto* c = new QComboBox(in);
		auto brief = [](const QJsonObject& e) {
			const QString s = e.value(QStringLiteral("fingerprint")).toString();
			return s.size() > 26 ? s.left(25) + QChar(0x2026) : s;
		};
		c->addItem(T("trust.import.database").arg(brief(db)));
		c->addItem(T("trust.import.mine").arg(brief(mine)));
		c->setItemData(0, prints(db).join(QLatin1Char('\n')), Qt::ToolTipRole);
		c->setItemData(1, prints(mine).join(QLatin1Char('\n')), Qt::ToolTipRole);
		auto* l = new QLabel(kindText(T, mine) + QLatin1Char('\n') + address(mine), in);
		f->addRow(l, c);
		choice.append({ mine.value(QStringLiteral("id")).toString(), c });
	}
	auto started = std::make_shared<bool>(false);
	QWidget* win = w->widget();
	p->accept = [=]() -> QString {
		QJsonArray ids;
		for (const auto& [id, c] : choice)
			if (c->currentIndex() == 1)
				ids << id;
		*started = true;
		QTimer::singleShot(0, win, [=] { runImport(win, T, edit, ids, then); });
		return {};
	};
	QObject::connect(p, &QObject::destroyed, win, [=] {
		if (!*started)
			QTimer::singleShot(0, win, then);
	});
	p->open(p);
}
