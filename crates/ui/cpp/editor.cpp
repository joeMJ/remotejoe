#include "editor.h"
#include "rjtone.h"
#include <QPainter>
#include <QToolButton>
#include "symbolpicker.h"
#include "rjtextedit.h"
#include "faicons.h"
#include <QtGui/QGuiApplication>
#include <QtGui/QClipboard>
#include <QtCore/QTime>
#include "waysedit.h"
#include "cards.h"
#include "rjpluginui.h"

RjHostBackend* PropertiesTab::hostBackend() const
{
	return rjHostBackend(m_backend);
}
#include "views.h"
#include "mainwindow.h"

#include "remotejoe-ui/src/bridge.cxxqt.h"

#include <QtCore/QJsonArray>
#include <QtCore/QJsonDocument>
#include <QtCore/QDir>
#include <QtCore/QFileInfo>
#include <QtCore/QStandardPaths>
#include <QtCore/QRegularExpression>
#include <QtWidgets/QMenu>
#include <QtWidgets/QBoxLayout>
#include <QtCore/QTimer>
#include <QtCore/QElapsedTimer>
#include <memory>
#include <QtWidgets/QProgressBar>
#include <QtWidgets/QStyle>
#include <QtGui/QDesktopServices>
#include <QtGui/QIcon>
#include <QtGui/QKeyEvent>
#include <QtGui/QPainter>
#include <QtGui/QPainterPath>
#include <QtGui/QShortcut>
#include <QtGui/QFileSystemModel>
#include <QtGui/QFontDatabase>
#include <QtWidgets/QButtonGroup>
#include <QtWidgets/QCheckBox>
#include <QtWidgets/QComboBox>
#include <QtWidgets/QCompleter>
#include <QtWidgets/QFileDialog>
#include <QtWidgets/QTabWidget>
#include <QtWidgets/QFontComboBox>
#include <QtWidgets/QDoubleSpinBox>
#include <QtWidgets/QSpinBox>
#include <QtWidgets/QFormLayout>
#include <QtWidgets/QGroupBox>
#include <QtCore/QProcess>
#include <QtCore/QProcessEnvironment>
#include <QtWidgets/QApplication>
#include <QtWidgets/QHBoxLayout>
#include <QtWidgets/QHeaderView>
#include <QtWidgets/QLabel>
#include <QtWidgets/QLineEdit>
#include <QtWidgets/QListWidget>
#include <QtWidgets/QPlainTextEdit>
#include <QtWidgets/QPushButton>
#include <QtWidgets/QRadioButton>
#include <QtWidgets/QScrollArea>
#include <QtWidgets/QSplitter>
#include <QtWidgets/QStackedWidget>
#include <QtWidgets/QTableWidget>
#include <QtWidgets/QToolButton>
#include <QtWidgets/QTreeWidget>
#include <QtWidgets/QVBoxLayout>

QString rjText(RjBackend* b, const char* key)
{
	return b->text(QString::fromLatin1(key));
}

namespace {

QJsonObject parse(const QString& s)
{
	return QJsonDocument::fromJson(s.toUtf8()).object();
}

QString S(const char* s)
{
	return QString::fromUtf8(s);
}

/// Kleines Verlaufsdiagramm (SNMP).
class Sparkline : public QWidget
{
public:
	Sparkline(const QString& title, const QJsonArray& values, const QString& unit, QWidget* parent)
	  : QWidget(parent)
	  , m_title(title)
	  , m_unit(unit)
	{
		for (const QJsonValue& v : values)
			m_values << v.toDouble();
		setMinimumSize(260, 56);
	}

protected:
	void paintEvent(QPaintEvent*) override
	{
		QPainter p(this);
		p.setRenderHint(QPainter::Antialiasing);
		p.fillRect(rect(), palette().base());
		p.setPen(palette().text().color());
		const QString last = m_values.isEmpty() ? QStringLiteral("–") : QString::number(m_values.last(), 'f', 1) + m_unit;
		p.drawText(rect().adjusted(4, 2, -4, -2), Qt::AlignTop | Qt::AlignLeft, m_title + QStringLiteral(": ") + last);
		if (m_values.size() < 2)
			return;
		double mx = 1;
		for (double v : m_values)
			mx = qMax(mx, v);
		const QRectF area = QRectF(rect()).adjusted(4, 20, -4, -4);
		QPainterPath path;
		for (int i = 0; i < m_values.size(); ++i)
		{
			const QPointF pt(area.left() + area.width() * i / (m_values.size() - 1), area.bottom() - area.height() * m_values[i] / mx);
			i == 0 ? path.moveTo(pt) : path.lineTo(pt);
		}
		p.setPen(QPen(palette().highlight().color(), 2));
		p.drawPath(path);
	}

private:
	QString m_title, m_unit;
	QVector<double> m_values;
};


QLabel* errorLabel(QWidget* parent)
{
	auto* l = new QLabel(parent);
	l->setObjectName(QStringLiteral("fieldError"));
	l->setWordWrap(true);
	l->hide();
	return l;
}

void setWarn(QLabel* l, const QString& text)
{
	l->setText(text);
	l->setVisible(!text.isEmpty());
}

const char* const kClip[] = { "off", "host_to_target", "target_to_host", "both" };

} // namespace

// ---------------------------------------------------------------- ActionBar

namespace {
/// Überschrift und Text aus einem Satzblock: der erste Satz (bis „?“, „.“, „!“ oder „:“ vor einem Leerraum bzw. am
/// Ende) wird zur Überschrift, der Rest zum Text. „?“ bleibt stehen, „.“ und „:“ entfallen in der Überschrift.
QPair<QString, QString> splitTitle(const QString& text)
{
	static const QRegularExpression end(QStringLiteral("[?.!:](?=\\s|$)"));
	const QRegularExpressionMatch m = end.match(text);
	if (!m.hasMatch())
		return { text.trimmed(), QString() };
	const int at = m.capturedStart();
	QString title = text.left(at + 1).trimmed();
	if (title.endsWith(QLatin1Char('.')) || title.endsWith(QLatin1Char(':')))
		title.chop(1);
	return { title, text.mid(at + 1).trimmed() };
}

/// Liegt der Fokus gerade in einer Sitzung (Terminal, Bild eines entfernten Rechners)? Dann nimmt ein Popup, das
/// ohne Bedienung erscheint, den Fokus nicht (#31: nichts reißt beim Tippen den Fokus).
bool focusInSession()
{
	for (QObject* o = QApplication::focusWidget(); o; o = o->parent())
	{
		const char* c = o->metaObject()->className();
		if (qstrcmp(c, "TerminalView") == 0 || qstrcmp(c, "SessionPane") == 0)
			return true;
	}
	return false;
}
} // namespace

ActionBar::ActionBar(RjBackend* backend, QWidget* parent)
  : QFrame(parent)
  , m_backend(backend)
{
	setObjectName(QStringLiteral("actionBar"));
	setAttribute(Qt::WA_NoSystemBackground);
	setFocusPolicy(Qt::StrongFocus);
	m_card = new QFrame(this);
	m_card->setObjectName(QStringLiteral("rjPopup"));
	m_card->setAttribute(Qt::WA_StyledBackground);
	m_card->setStyleSheet(QStringLiteral("QFrame#rjPopup{background:palette(window);border:1px solid palette(mid);border-radius:12px}"));
	auto* v = new QVBoxLayout(m_card);
	v->setContentsMargins(20, 18, 20, 14);
	v->setSpacing(8);
	auto* head = new QHBoxLayout;
	head->setSpacing(8);
	m_icon = new QLabel(m_card);
	m_title = new QLabel(m_card);
	m_title->setWordWrap(true);
	m_title->setTextFormat(Qt::PlainText);
	QFont tf = m_title->font();
	tf.setBold(true);
	tf.setPointSizeF(tf.pointSizeF() * 1.2);
	m_title->setFont(tf);
	head->addWidget(m_icon, 0, Qt::AlignTop);
	head->addWidget(m_title, 1);
	v->addLayout(head);
	m_label = new QLabel(m_card);
	m_label->setWordWrap(true);
	m_label->setTextFormat(Qt::PlainText);
	v->addWidget(m_label);
	m_field = new QLabel(m_card);
	m_field->setWordWrap(true);
	m_field->setTextFormat(Qt::PlainText);
	v->addWidget(m_field);
	m_line = new QLineEdit(m_card);
	v->addWidget(m_line);
	m_list = new QListWidget(m_card);
	m_list->setMinimumHeight(160);
	m_list->installEventFilter(this);
	v->addWidget(m_list);
	m_check = new QCheckBox(m_card);
	v->addWidget(m_check);
	m_field->setBuddy(m_line);
	m_row = new QHBoxLayout;
	m_row->setSpacing(8);
	m_row->addStretch(1);
	m_cancel = new QPushButton(rjText(backend, "bar.cancel"), m_card);
	connect(m_cancel, &QPushButton::clicked, this, [this] { finish(-1); });
	m_row->addWidget(m_cancel);
	// Weitere Knöpfe zwischen „Abbrechen“ und dem Hauptknopf: in umgekehrter Reihenfolge einfügen, der erste steht rechts.
	for (int i = 0; i < 3; ++i)
	{
		auto* b = new QPushButton(m_card);
		b->setAutoDefault(false);
		connect(b, &QPushButton::clicked, this, [this, i] { finish(i); });
		m_buttons << b;
	}
	for (int i = 2; i >= 0; --i)
		m_row->addWidget(m_buttons[i]);
	// Hauptknopf dunkel wie im Mockup.
	m_buttons[0]->setStyleSheet(QStringLiteral("QPushButton{background:palette(window-text);color:palette(window);border:1px solid palette(window-text);border-radius:6px;padding:6px 14px}"));
	m_cancel->setAutoDefault(false);
	v->addSpacing(6);
	v->addLayout(m_row);
	m_keys = new QLabel(m_card);
	m_keys->setForegroundRole(QPalette::PlaceholderText);
	QFont kf = m_keys->font();
	kf.setPointSizeF(kf.pointSizeF() * 0.85);
	m_keys->setFont(kf);
	v->addWidget(m_keys);
	// Enter im Eingabefeld: QLineEdit reicht die Taste weiter, `keyPressEvent` löst den Hauptknopf aus. Kein zusätzliches
	// `returnPressed` – sonst bestätigte derselbe Tastendruck auch ein Popup, das als Folge geöffnet wird.
	connect(m_list, &QListWidget::itemDoubleClicked, m_buttons[0], &QPushButton::click);
	setHost(parent);
	hide();
}

void ActionBar::setHost(QWidget* host)
{
	if (m_host)
		m_host->removeEventFilter(this);
	m_host = host;
	if (!host)
		return;
	if (parentWidget() != host)
		setParent(host);
	host->installEventFilter(this);
	if (isVisible())
		place();
}

void ActionBar::place()
{
	if (!m_host)
		return;
	setGeometry(m_host->rect());
	// Breite 440, bei langen Knopftexten so viel mehr, dass kein Text abgeschnitten wird.
	const QMargins cm = m_card->layout()->contentsMargins();
	const int w = qMin(qMax(440, m_row->sizeHint().width() + cm.left() + cm.right()), qMax(260, width() - 40));
	m_card->setFixedWidth(w);
	m_card->adjustSize();
	// Umbrechender Text: Höhe bei der tatsächlichen Breite (sizeHint rechnet mit einer anderen Breite und schneidet ab).
	const int need = m_card->layout() && m_card->layout()->hasHeightForWidth() ? qMax(m_card->sizeHint().height(), m_card->layout()->totalHeightForWidth(w)) : m_card->sizeHint().height();
	const int h = qMin(need, qMax(120, height() - 20));
	m_card->resize(w, h);
	m_card->move((width() - w) / 2, qMax(10, (height() - h) / 2));
	raise();
}

void ActionBar::paintEvent(QPaintEvent*)
{
	QPainter p(this);
	p.fillRect(rect(), QColor(0, 0, 0, 64));
}

bool ActionBar::eventFilter(QObject* o, QEvent* e)
{
	if (o == m_host && (e->type() == QEvent::Resize || e->type() == QEvent::Show) && isVisible())
	{
		place();
		if (e->type() == QEvent::Show)
			takeFocus();
	}
	if (o == m_list && e->type() == QEvent::KeyPress)
	{
		auto* k = static_cast<QKeyEvent*>(e);
		if (k->key() == Qt::Key_Return || k->key() == Qt::Key_Enter)
		{
			m_buttons[0]->click();
			return true;
		}
	}
	return QFrame::eventFilter(o, e);
}

void ActionBar::reset(const QString& text, const QString& title, const QString& icon, bool warn)
{
	// Ein noch offenes Popup, das ein neues verdrängt, gilt als abgebrochen (wer auf die Antwort wartet, hängt nicht).
	if (auto old = std::exchange(m_done, nullptr))
		QTimer::singleShot(0, this, [old] { old(-1); });
	m_cancel->setText(rjText(m_backend, "bar.cancel"));
	m_cancel->show();
	m_escape = m_cancel;
	if (!icon.isEmpty() || warn)
	{
		const QIcon ic = warn ? faIcon(QStringLiteral("triangle-exclamation"), QColor(0xb3, 0x74, 0x00)) : faIcon(icon, palette().color(QPalette::WindowText));
		m_icon->setPixmap(ic.pixmap(QSize(20, 20) * 1));
		m_icon->show();
	}
	else
		m_icon->hide();
	m_title->setText(title);
	m_label->setText(text);
	m_label->setVisible(!text.isEmpty());
	m_field->hide();
	m_line->hide();
	m_list->hide();
	m_check->hide();
	for (auto* b : m_buttons)
		b->hide();
	m_done = nullptr;
}

void ActionBar::open(QWidget* focus)
{
	// Tastenhinweis: Enter = Hauptknopf, Esc = Abbrechen (bei Hinweisen beides „Schließen“).
	if (m_buttons[0]->isVisibleTo(m_card))
		m_keys->setText(rjText(m_backend, "popup.keys").arg(m_buttons[0]->text().remove(QLatin1Char('&')), m_escape->text().remove(QLatin1Char('&'))));
	else
		m_keys->setText(rjText(m_backend, "popup.keys.close").arg(m_escape->text().remove(QLatin1Char('&'))));
	const bool fromSession = focusInSession();
	show();
	place();
	m_focusTarget = fromSession ? nullptr : focus;
	takeFocus();
	// Ein Popup beim Aufbau eines Tabs (z. B. „Warteschlange wiederherstellen“) verliert den Fokus sonst an den Tab oder
	// den Baum, und Enter/Esc gehen ins Leere: nach dem Aufbau nochmals holen.
	QTimer::singleShot(0, this, [this] { takeFocus(); });
	QTimer::singleShot(250, this, [this] { takeFocus(); });
}

void ActionBar::takeFocus()
{
	if (!m_focusTarget || !isVisible() || focusInSession())
		return;
	if (QWidget* f = QApplication::focusWidget(); f && isAncestorOf(f))
		return;
	m_focusTarget->setFocus(Qt::PopupFocusReason);
}

void ActionBar::finish(int i)
{
	m_focusTarget = nullptr;
	auto done = m_done;
	m_done = nullptr;
	hide();
	if (done)
		done(i);
	if (i < 0)
		emit cancelled();
}

void ActionBar::ask(const QString& text, const QStringList& buttons, std::function<void(int)> done, bool warn)
{
	const auto [title, body] = splitTitle(text);
	reset(body, title, QString(), warn);
	for (int i = 0; i < buttons.size() && i < m_buttons.size(); ++i)
	{
		m_buttons[i]->setText(buttons[i]);
		m_buttons[i]->show();
		// Ein eigener Knopf mit dem Text „Abbrechen“ ersetzt den allgemeinen (kein doppeltes „Abbrechen“), auch als Hauptknopf.
		if (QString(buttons[i]).remove(QLatin1Char('&')) == rjText(m_backend, "bar.cancel"))
		{
			m_cancel->hide();
			m_escape = m_buttons[i];
		}
	}
	if (buttons.isEmpty())
		m_cancel->setText(rjText(m_backend, "bar.close"));
	m_done = std::move(done);
	open(buttons.isEmpty() ? m_cancel : m_buttons[0]);
}

void ActionBar::prompt(const QString& text, const QString& value, std::function<void(const QString&)> done, const QString& title)
{
	reset(QString(), title.isEmpty() ? rjText(m_backend, "popup.title.input") : title, QStringLiteral("pen-to-square"), false);
	m_field->setText(text);
	m_field->setVisible(!text.isEmpty());
	m_field->setBuddy(m_line);
	m_line->setText(value);
	m_line->show();
	m_line->selectAll();
	m_buttons[0]->setText(rjText(m_backend, "bar.ok"));
	m_buttons[0]->show();
	m_done = [this, done](int i) {
		if (i == 0 && done)
			done(m_line->text());
	};
	open(m_line);
}

void ActionBar::choose(const QString& text, const QList<QPair<QString, QString>>& items, std::function<void(const QString&)> done,
                       const QString& checkText, std::function<void(const QString&, bool)> doneCheck, const QString& title)
{
	reset(QString(), title.isEmpty() ? rjText(m_backend, "popup.title.choose") : title, QString(), false);
	m_field->setText(text);
	m_field->setVisible(!text.isEmpty());
	m_field->setBuddy(m_list);
	m_list->clear();
	for (const auto& it : items)
	{
		auto* li = new QListWidgetItem(it.first, m_list);
		li->setData(Qt::UserRole, it.second);
		li->setToolTip(it.first);
	}
	if (m_list->count())
		m_list->setCurrentRow(0);
	m_list->show();
	if (!checkText.isEmpty())
	{
		m_check->setText(checkText);
		m_check->setChecked(false);
		m_check->show();
	}
	m_buttons[0]->setText(rjText(m_backend, "bar.ok"));
	m_buttons[0]->show();
	m_done = [this, done, doneCheck](int i) {
		if (i != 0)
			return;
		const QString v = m_list->currentItem() ? m_list->currentItem()->data(Qt::UserRole).toString() : QString();
		if (doneCheck)
			doneCheck(v, m_check->isChecked());
		else if (done)
			done(v);
	};
	open(m_list);
}

void ActionBar::selectValue(const QString& value)
{
	for (int i = 0; i < m_list->count(); ++i)
		if (m_list->item(i)->data(Qt::UserRole).toString() == value)
		{
			m_list->setCurrentRow(i);
			m_list->scrollToItem(m_list->item(i));
			return;
		}
}

void ActionBar::inform(const QString& text, bool warn, const QString& button)
{
	const auto [title, body] = splitTitle(text);
	reset(body, title, QString(), warn);
	m_cancel->setText(button.isEmpty() ? rjText(m_backend, "bar.close") : button);
	open(m_cancel);
}

void ActionBar::dismiss()
{
	m_done = nullptr;
	hide();
}

void ActionBar::keyPressEvent(QKeyEvent* e)
{
	if (e->key() == Qt::Key_Escape)
	{
		m_escape->click();
		return;
	}
	if (e->key() == Qt::Key_Return || e->key() == Qt::Key_Enter)
	{
		(m_buttons[0]->isVisibleTo(m_card) ? m_buttons[0] : m_escape)->click();
		return;
	}
	QFrame::keyPressEvent(e);
}

// ------------------------------------------------------------ PropertiesTab

PropertiesTab::PropertiesTab(RjBackend* backend, const QString& id, QWidget* parent)
  : QWidget(parent)
  , m_backend(backend)
  , m_id(id)
{
	setProperty("editor", true);
	setObjectName(QStringLiteral("propertiesTab"));
	for (RjPluginUi* p : rjPluginUis(m_backend))
		if (RjEditorPart* part = p->editorPart(this))
			m_parts.push_back(part);
	reload();
}

void PropertiesTab::addPluginPage(const QString& key, const char* label, const std::function<QWidget*()>& make)
{
	m_buildingPage = key;
	addPage(key, label, make());
}

QString PropertiesTab::edit(const QJsonObject& cmd)
{
	return m_backend->edit(QString::fromUtf8(QJsonDocument(cmd).toJson(QJsonDocument::Compact)));
}

QString PropertiesTab::title() const
{
	return m_data.value(QStringLiteral("name_check")).toObject().value(QStringLiteral("marked")).toString() + (isDirty() ? QStringLiteral(" •") : QString());
}

void PropertiesTab::setDetectedFields(const QJsonObject& e)
{
	if (!m_detectButton)
		return;
	m_detectButton->setEnabled(true);
	const QString error = e.value(QStringLiteral("error")).toString();
	if (!error.isEmpty())
	{
		m_detectStatus->setText(rjText(m_backend, "edit.web.detect.error").arg(error));
		return;
	}
	const QJsonObject f = e.value(QStringLiteral("fields")).toObject();
	const auto load = [&f](const char* key) {
		QList<QPair<QString, QString>> list;
		for (const QJsonValue& v : f.value(QLatin1String(key)).toArray())
			list.append({ v.toObject().value(QStringLiteral("label")).toString(), v.toObject().value(QStringLiteral("selector")).toString() });
		return list;
	};
	m_candidates[QStringLiteral("user_selector")] = load("users");
	m_candidates[QStringLiteral("password_selector")] = load("passwords");
	m_candidates[QStringLiteral("submit_selector")] = load("submits");
	const int u = m_candidates.value(QStringLiteral("user_selector")).size(), p = m_candidates.value(QStringLiteral("password_selector")).size(), s = m_candidates.value(QStringLiteral("submit_selector")).size();
	m_detectStatus->setText(u + p + s == 0 ? rjText(m_backend, "edit.web.detect.none") : rjText(m_backend, "edit.web.detect.found").arg(u).arg(p).arg(s));
}

void PropertiesTab::reload()
{
	m_data = parse(edit({ { QStringLiteral("op"), QStringLiteral("editor") }, { QStringLiteral("id"), m_id } }));
	const QString current = m_cats && m_cats->currentItem() ? m_cats->currentItem()->data(0, Qt::UserRole).toString() : QString();
	build();
	if (!current.isEmpty())
		selectCategory(current);
	emit titleChanged();
}

void PropertiesTab::addPage(const QString& key, const char* label, QWidget* page)
{
	auto* scroll = new QScrollArea(m_pages);
	scroll->setWidgetResizable(true);
	scroll->setFrameShape(QFrame::NoFrame);
	scroll->setWidget(page);
	// In der Karte: Hintergrund der Karte statt des Fensters.
	scroll->viewport()->setAutoFillBackground(false);
	page->setAutoFillBackground(false);
	m_pages->addWidget(scroll);
	auto* item = new QTreeWidgetItem(m_cats, QStringList(rjText(m_backend, label)));
	item->setData(0, Qt::UserRole, key);
	// Eintrag im Bereichsbaum: unter der aktuellen Gruppe (Ziel, Hauptweg) mit Symbol.
	if (m_areaTree)
		m_areaTree->addEntry(m_areaGroup, key, areaGlyph(key), rjText(m_backend, label).remove(QLatin1Char('&')));
}

QString PropertiesTab::areaSummary(const QString& key) const
{
	const QJsonObject& d = m_data;
	auto T = [this](const char* k) { return rjText(m_backend, k); };
	const QString kind = d.value(QStringLiteral("kind")).toString();
	if (key == QLatin1String("general"))
	{
		const QString desc = d.value(QStringLiteral("description")).toString();
		return desc.isEmpty() ? T("area.general") : desc;
	}
	if (key == QLatin1String("ways") && m_ways)
		return m_ways->summary();
	if (key == QLatin1String("connection"))
	{
		if (kind != QLatin1String("target"))
			return T("area.connection.folder");
		if (d.value(QStringLiteral("protocol")).toString() == QLatin1String("web") && !d.value(QStringLiteral("endpoint")).toString().isEmpty())
			return QStringLiteral("%1 · %2").arg(QStringLiteral("WEB"), d.value(QStringLiteral("endpoint")).toString());
		const QString port = d.value(QStringLiteral("port")).isNull() ? QString::number(d.value(QStringLiteral("default_port")).toInt()) : QString::number(d.value(QStringLiteral("port")).toInt());
		return QStringLiteral("%1 · %2:%3").arg(d.value(QStringLiteral("protocol")).toString().toUpper(), d.value(QStringLiteral("host")).toString(), port);
	}
	if (key == QLatin1String("credentials"))
	{
		const QJsonObject e = d.value(QStringLiteral("credential")).toObject().value(QStringLiteral("effective")).toObject();
		const QString state = e.value(QStringLiteral("state")).toString();
		if (state == QLatin1String("found"))
			return QStringLiteral("„%1“ · %2").arg(e.value(QStringLiteral("title")).toString(), e.value(QStringLiteral("origin")).toString());
		if (state == QLatin1String("none"))
			return T("area.cred.none");
		if (state == QLatin1String("ambiguous"))
			return T("area.cred.ambiguous");
		return T("area.cred.missing");
	}
	if (key == QLatin1String("tunnel"))
	{
		const QString t = d.value(QStringLiteral("tunnel")).toString();
		if (t == QLatin1String("none"))
			return T("area.tunnel.off");
		if (t == QLatin1String("inherit"))
			return d.contains(QStringLiteral("tunnel_effective")) ? d.value(QStringLiteral("tunnel_effective")).toString() : T("area.tunnel.none");
		for (const QJsonValue& v : d.value(QStringLiteral("tunnels")).toArray())
			if (v.toObject().value(QStringLiteral("id")).toString() == t)
				return v.toObject().value(QStringLiteral("name")).toString();
		return T("area.tunnel.none");
	}
	if (key == QLatin1String("tasks"))
	{
		int tasks = 0, macros = 0;
		for (const QJsonValue& v : d.value(QStringLiteral("tasks")).toArray())
			tasks += v.toObject().value(QStringLiteral("linked")).toBool() ? 1 : 0;
		for (const QJsonValue& v : d.value(QStringLiteral("macros")).toArray())
			macros += v.toObject().value(QStringLiteral("linked")).toBool() ? 1 : 0;
		return T("area.tasks").arg(tasks).arg(macros);
	}
	for (RjEditorPart* p : m_parts)
		if (const QString s = p->summary(key, d); !s.isEmpty())
			return s;
	if (key == QLatin1String("clipboard"))
	{
		if (kind == QLatin1String("target"))
			return T("area.clipboard.target");
		return m_backend->text(QStringLiteral("edit.clip.") + d.value(QStringLiteral("clipboard_effective")).toString());
	}
	if (key == QLatin1String("organisation"))
	{
		const QString notes = d.value(QStringLiteral("notes")).toString().section(QLatin1Char('\n'), 0, 0).trimmed();
		if (!notes.isEmpty())
			return notes;
		return T("area.organisation").arg(d.value(QStringLiteral("fields")).toObject().size());
	}
	if (key == QLatin1String("parent"))
	{
		const QString parent = d.value(QStringLiteral("parent")).toString();
		for (const QJsonValue& v : d.value(QStringLiteral("folders")).toArray())
			if (v.toObject().value(QStringLiteral("id")).toString() == parent)
				return v.toObject().value(QStringLiteral("path")).toString();
		return T("area.parent.root");
	}
	return QString();
}

void PropertiesTab::refreshAreas()
{
	if (!m_areaTree)
		return;
	auto T = [this](const char* k) { return rjText(m_backend, k); };
	const QString kind = m_data.value(QStringLiteral("kind")).toString();
	for (int i = 0; i < m_cats->topLevelItemCount(); ++i)
	{
		const QString key = m_cats->topLevelItem(i)->data(0, Qt::UserRole).toString();
		if (QTreeWidgetItem* it = m_areaTree->itemFor(key))
			it->setToolTip(0, areaSummary(key));
		bool changed = false;
		for (const QString& g : std::as_const(m_dirty))
			changed = changed || m_groupPage.value(g) == key;
		if (changed)
		{
			m_areaTree->setMark(key, T("area.pill.changed"), true);
			continue;
		}
		// Woher der Wert kommt: geerbt oder hier gesetzt (nur wo es Vererbung gibt).
		QString setting;
		if (key == QLatin1String("credentials"))
			setting = m_data.value(QStringLiteral("credential")).toObject().value(QStringLiteral("mode")).toString();
		else if (key == QLatin1String("tunnel"))
			setting = m_data.value(QStringLiteral("tunnel")).toString();
		else if (key == QLatin1String("clipboard") && kind != QLatin1String("target"))
			setting = m_data.value(QStringLiteral("clipboard")).toString();
		m_areaTree->setMark(key, setting == QLatin1String("inherit") ? T("area.pill.inherited") : QString());
	}
	// Weitere Wege: „geändert“, solange die Wege ungespeichert sind.
	const bool waysDirty = m_dirty.contains(QStringLiteral("ways"));
	for (const QJsonValue& v : m_data.value(QStringLiteral("ways")).toArray())
		m_areaTree->setMark(QStringLiteral("way:") + v.toObject().value(QStringLiteral("id")).toString(), waysDirty ? T("area.pill.changed") : QString(), true);
}

void PropertiesTab::selectCategory(const QString& key)
{
	for (int i = 0; i < m_cats->topLevelItemCount(); ++i)
		if (m_cats->topLevelItem(i)->data(0, Qt::UserRole).toString() == key)
			m_cats->setCurrentItem(m_cats->topLevelItem(i));
}

void PropertiesTab::track(QWidget* w, const QString& group)
{
	w->setProperty("rjGroup", group);
	if (!m_buildingPage.isEmpty() && !m_groupPage.contains(group))
		m_groupPage.insert(group, m_buildingPage);
	if (auto* l = qobject_cast<QLineEdit*>(w))
		connect(l, &QLineEdit::textEdited, this, [this, group, l] { markDirty(group, l); });
	else if (auto* c = qobject_cast<QComboBox*>(w))
	{
		connect(c, &QComboBox::currentIndexChanged, this, [this, group, c] { markDirty(group, c); });
		if (c->isEditable())
			connect(c, &QComboBox::editTextChanged, this, [this, group, c] { markDirty(group, c); });
	}
	else if (auto* b = qobject_cast<QAbstractButton*>(w))
		connect(b, &QAbstractButton::toggled, this, [this, group, b](bool on) {
			// Von Optionsknöpfen nur den gewählten hervorheben, der abgewählte verliert die Markierung.
			if (b->autoExclusive() && !on)
			{
				setMarked(b, false);
				markDirty(group);
			}
			else
				markDirty(group, b);
		});
	else if (auto* p = qobject_cast<QPlainTextEdit*>(w))
		connect(p, &QPlainTextEdit::textChanged, this, [this, group, p] { markDirty(group, p); });
	else if (auto* t = qobject_cast<QTableWidget*>(w))
		connect(t, &QTableWidget::itemChanged, this, [this, group, t] { markDirty(group, t); });
}

void PropertiesTab::setMarked(QWidget* w, bool on)
{
	if (w->property("rjDirty").toBool() == on)
		return;
	w->setProperty("rjDirty", on);
	if (qobject_cast<QAbstractButton*>(w) && !qobject_cast<QPushButton*>(w))
	{
		// Optionsknöpfe und Kästchen: nur die Textfarbe. Kein Stylesheet, sonst zeichnet Qt die Knöpfe selbst
		// (bei dunklen Schemata kaum sichtbar) und die Abstände ändern sich.
		QPalette p = w->palette();
		if (on)
			p.setColor(QPalette::WindowText, palette().color(QPalette::Highlight));
		else
			p = QPalette();
		w->setPalette(p);
		return;
	}
	w->style()->unpolish(w);
	w->style()->polish(w);
}

void PropertiesTab::markDirty(const QString& group, QWidget* changed)
{
	if (m_loading)
		return;
	const bool was = isDirty();
	m_dirty.insert(group);
	// Nur das tatsächlich geänderte Feld sichtbar markieren (gesperrte zeigt der Stil ohnehin ohne Rahmen).
	if (changed)
		setMarked(changed, true);
	m_dirtyLabel->show();
	refreshAreas();
	if (!was)
		emit titleChanged();
}

void PropertiesTab::clearDirty()
{
	m_dirty.clear();
	emit titleChanged();
}

void PropertiesTab::build()
{
	m_loading = true;
	m_dirty.clear();
	m_errors.clear();
	m_opts.clear();
	m_akEnabled = nullptr;
	m_akScript = nullptr;
	m_sharesEnabled = nullptr;
	m_shares = nullptr;
	m_akTrigger = nullptr;
	m_akWait = nullptr;
	m_akMax = nullptr;
	m_akReconnect = nullptr;
	m_akUser = nullptr;
	m_akPass = nullptr;
	delete layout();
	qDeleteAll(findChildren<QWidget*>(QString(), Qt::FindDirectChildrenOnly));
	auto* lay = new QVBoxLayout(this);
	lay->setContentsMargins(6, 6, 6, 6);
	m_bar = new ActionBar(m_backend, this);
	if (m_data.contains(QStringLiteral("error")))
	{
		lay->addWidget(new QLabel(rjText(m_backend, "edit.error").arg(m_data.value(QStringLiteral("error")).toString()), this));
		m_loading = false;
		return;
	}
	const QString kind = m_data.value(QStringLiteral("kind")).toString();
	const bool target = kind == QLatin1String("target");
	m_groupPage.clear();
	m_areaGroup = nullptr;
	m_targetGroup = nullptr;
	m_areaTree = nullptr;
	m_wayRemove = nullptr;
	m_selectedWay.clear();

	// Kopfkarte: was bearbeitet wird, Änderungsstand, Knöpfe.
	QVBoxLayout* hin = nullptr;
	auto* head = rjui::card(this, &hin);
	auto* hh = new QHBoxLayout;
	auto* hv = new QVBoxLayout;
	hv->setSpacing(2);
	auto* title = new QLabel(rjText(m_backend, "edit.head").arg(m_data.value(QStringLiteral("name")).toString()), head);
	QFont tf = title->font();
	tf.setPointSizeF(tf.pointSizeF() * 1.3);
	tf.setBold(true);
	title->setFont(tf);
	hv->addWidget(title);
	auto* sub = new QHBoxLayout;
	m_dirtyLabel = new QLabel(rjText(m_backend, "edit.dirty"), head);
	m_dirtyLabel->setObjectName(QStringLiteral("dirtyLabel"));
	m_dirtyLabel->hide();
	m_status = new QLabel(head);
	m_status->setObjectName(QStringLiteral("rjMuted"));
	m_status->setWordWrap(true);
	sub->addWidget(m_dirtyLabel);
	sub->addWidget(m_status, 1);
	hv->addLayout(sub);
	hh->addLayout(hv, 1);
	auto* saveB = new QPushButton(rjText(m_backend, "edit.save"), head);
	auto* discardB = new QPushButton(rjText(m_backend, "edit.discard"), head);
	saveB->setDefault(true);
	connect(saveB, &QPushButton::clicked, this, &PropertiesTab::saveAndClose);
	// Verwerfen: Änderungen verwerfen und den Tab schließen (wie Speichern ihn nach dem Speichern schließt).
	connect(discardB, &QPushButton::clicked, this, [this] {
		clearDirty();
		emit status(rjText(m_backend, "bar.discard"));
		emit saveClosed();
	});
	if (target)
	{
		auto* tplB = new QPushButton(rjText(m_backend, "edit.template"), head);
		connect(tplB, &QPushButton::clicked, this, &PropertiesTab::saveTemplate);
		hh->addWidget(tplB, 0, Qt::AlignTop);
	}
	hh->addWidget(discardB, 0, Qt::AlignTop);
	hh->addWidget(saveB, 0, Qt::AlignTop);
	hin->addLayout(hh);
	lay->addWidget(head);

	// Links die Bereiche, rechts die Karte des gewählten Bereichs.
	auto* body = new QHBoxLayout;
	body->setSpacing(10);
	QVBoxLayout* ain = nullptr;
	auto* areas = rjui::card(this, &ain);
	areas->setFixedWidth(280);
	// Bereichsbaum wie im Entwurf: Ziel, darunter je Zugangsweg ein Knoten; unten Weg hinzufügen bzw. entfernen.
	m_areaTree = new rjui::AreaTree(areas);
	m_areaTree->onSelect = [this](const QString& key, QTreeWidgetItem*) {
		if (key.startsWith(QLatin1String("way:")))
		{
			m_selectedWay = key.mid(4);
			selectCategory(QStringLiteral("ways"));
			m_areaTree->selectKey(key);
			if (m_ways)
				m_ways->focusWay(m_selectedWay);
			m_pageTitle->setText(m_areaTree->itemFor(key)->text(0).toUpper());
			if (m_wayRemove)
				m_wayRemove->setEnabled(true);
			return;
		}
		selectCategory(key);
	};
	ain->addWidget(m_areaTree, 1);
	QVBoxLayout* pin = nullptr;
	auto* pageCard = rjui::card(this, &pin);
	m_pageTitle = rjui::section(QString(), pageCard);
	pin->addWidget(m_pageTitle);
	m_cats = new QTreeWidget(this); // unsichtbar: hält die Auswahl (selectCategory, Neuaufbau)
	m_cats->hide();
	m_pages = new QStackedWidget(pageCard);
	pin->addWidget(m_pages, 1);
	body->addWidget(areas, 0);
	body->addWidget(pageCard, 1);
	lay->addLayout(body, 1);

	auto page = [this](const QString& key, const char* label, QWidget* (PropertiesTab::*make)()) {
		m_buildingPage = key;
		addPage(key, label, (this->*make)());
	};
	// Zwei Ebenen: oben das Ziel (Allgemein, Organisation, Übergeordnet), darunter der Hauptweg mit seinen
	// Bereichen (bei RDP eingerückt Zwischenablage und Freigaben), dann die weiteren Zugangswege je Weg.
	// Ordner behalten die flache Liste (dort gibt es keine Zugangswege), jeweils mit Symbolen.
	const QString proto = m_data.value(QStringLiteral("protocol")).toString();
	if (target)
	{
		addAreaHeader(QStringLiteral("server"), m_data.value(QStringLiteral("name")).toString());
		m_targetGroup = m_areaGroup;
	}
	page(QStringLiteral("general"), "edit.cat.general", &PropertiesTab::pageGeneral);
	for (RjEditorPart* p : m_parts)
		p->addPages();
	if (target)
	{
		page(QStringLiteral("organisation"), "edit.cat.organisation", &PropertiesTab::pageOrganisation);
		page(QStringLiteral("parent"), "edit.cat.parent", &PropertiesTab::pageParent);
		addAreaHeader(protocolGlyph(proto), (proto == QLatin1String("files") ? QStringLiteral("Dateitransfer") : proto.toUpper()) + QStringLiteral("  (") + rjText(m_backend, "edit.mainway") + QStringLiteral(")"));
	}
	page(QStringLiteral("connection"), "edit.cat.connection", &PropertiesTab::pageConnection);
	page(QStringLiteral("credentials"), "edit.cat.credentials", &PropertiesTab::pageCredentials);
	// Bereich „Tunnel“ vorerst abgeschaltet: Tunnel lassen sich noch nicht anlegen (pageTunnel bleibt für später).
	page(QStringLiteral("tasks"), "edit.cat.tasks", &PropertiesTab::pageTasks);
	// Dateitransfer hat keine Zwischenablage (Dateien gehen über die Karte selbst).
	if (proto != QLatin1String("files"))
		page(QStringLiteral("clipboard"), "edit.cat.clipboard", &PropertiesTab::pageClipboard);
	if (target && proto == QLatin1String("rdp"))
		page(QStringLiteral("shares"), "edit.cat.shares", &PropertiesTab::pageShares);
	if (target)
	{
		// Übersicht der Wege (Doppelklick, alle Wege) unter dem Ziel, dann je weiterer Weg ein Knoten.
		m_areaGroup = m_targetGroup;
		page(QStringLiteral("ways"), "edit.cat.ways", &PropertiesTab::pageWays);
		addWayRows();
	}
	else
	{
		page(QStringLiteral("organisation"), "edit.cat.organisation", &PropertiesTab::pageOrganisation);
		if (kind != QLatin1String("root"))
			page(QStringLiteral("parent"), "edit.cat.parent", &PropertiesTab::pageParent);
	}
	m_buildingPage.clear();
	if (target)
	{
		// Unten: Zugangsweg hinzufügen bzw. den gewählten entfernen.
		auto* buttons = new QHBoxLayout;
		auto* add = new QPushButton(faIcon(QStringLiteral("plus")), rjText(m_backend, "edit.way.add"), areas);
		m_wayRemove = new QPushButton(faIcon(QStringLiteral("r-trash-can")), QString(), areas);
		m_wayRemove->setToolTip(rjText(m_backend, "edit.way.remove"));
		m_wayRemove->setAccessibleName(m_wayRemove->toolTip());
		m_wayRemove->setEnabled(false);
		connect(add, &QPushButton::clicked, this, [this] {
			selectCategory(QStringLiteral("ways"));
			if (m_ways)
				m_ways->addWay();
		});
		connect(m_wayRemove, &QPushButton::clicked, this, [this] {
			if (!m_ways || m_selectedWay.isEmpty())
				return;
			m_ways->removeWay(m_selectedWay);
			if (QTreeWidgetItem* it = m_areaTree->itemFor(QStringLiteral("way:") + m_selectedWay))
				it->setHidden(true);
			m_selectedWay.clear();
			m_wayRemove->setEnabled(false);
			selectCategory(QStringLiteral("ways"));
		});
		buttons->addWidget(add);
		buttons->addStretch(1);
		buttons->addWidget(m_wayRemove);
		ain->addLayout(buttons);
	}
	connect(m_cats, &QTreeWidget::currentItemChanged, this, [this](QTreeWidgetItem* cur) {
		if (!cur)
			return;
		m_pages->setCurrentIndex(m_cats->indexOfTopLevelItem(cur));
		const QString key = cur->data(0, Qt::UserRole).toString();
		m_pageTitle->setText(cur->text(0).remove(QLatin1Char('&')).toUpper());
		if (m_areaTree)
			m_areaTree->selectKey(key);
		m_selectedWay.clear();
		if (m_wayRemove)
			m_wayRemove->setEnabled(false);
		// Bereich „Zugangswege“ direkt gewählt: alle Wege zeigen.
		if (key == QLatin1String("ways") && m_ways)
			m_ways->focusWay(QString());
	});
	m_cats->setCurrentItem(m_cats->topLevelItem(0));
	refreshAreas();
	updateCredentialMode();
	m_loading = false;
}

QWidget* PropertiesTab::pageWays()
{
	m_ways = new WaysEditor(m_backend, m_data);
	connect(m_ways, &WaysEditor::changed, this, [this] { markDirty(QStringLiteral("ways"), nullptr); });
	return m_ways;
}

QWidget* PropertiesTab::pageGeneral()
{
	auto* w = new QWidget;
	auto* f = new QFormLayout(w);
	m_name = new QLineEdit(m_data.value(QStringLiteral("name")).toString(), w);
	m_name->setAccessibleName(rjText(m_backend, "edit.name").remove(QLatin1Char('&')));
	m_nameWarn = errorLabel(w);
	const QJsonObject nc = m_data.value(QStringLiteral("name_check")).toObject();
	if (nc.value(QStringLiteral("issues")).toInt() > 0)
		setWarn(m_nameWarn, rjText(m_backend, "edit.charset.warn").arg(nc.value(QStringLiteral("marked")).toString()));
	connect(m_name, &QLineEdit::textEdited, this, [this](const QString& t) {
		const QJsonObject c = parse(edit({ { QStringLiteral("op"), QStringLiteral("check_text") }, { QStringLiteral("text"), t } }));
		setWarn(m_nameWarn, c.value(QStringLiteral("issues")).toInt() > 0 ? rjText(m_backend, "edit.charset.warn").arg(c.value(QStringLiteral("marked")).toString()) : QString());
	});
	track(m_name, QStringLiteral("name"));
	auto* nameLabel = new QLabel(rjText(m_backend, "edit.name"), w);
	nameLabel->setBuddy(m_name);
	f->addRow(nameLabel, m_name);
	f->addRow(QString(), m_nameWarn);
	m_errors.insert(QStringLiteral("name"), errorLabel(w));
	f->addRow(QString(), m_errors.value(QStringLiteral("name")));
	m_desc = new QLineEdit(m_data.value(QStringLiteral("description")).toString(), w);
	track(m_desc, QStringLiteral("description"));
	auto* dl = new QLabel(rjText(m_backend, "edit.description"), w);
	dl->setBuddy(m_desc);
	f->addRow(dl, m_desc);
	m_fav = new QCheckBox(rjText(m_backend, "edit.favorite"), w);
	m_fav->setChecked(m_data.value(QStringLiteral("favorite")).toBool());
	if (m_data.value(QStringLiteral("kind")).toString() == QLatin1String("root"))
		m_fav->setEnabled(false);
	track(m_fav, QStringLiteral("favorite"));
	f->addRow(QString(), m_fav);
	// Eigenes Symbol und Farbe (Ziel, Ordner); Ordner geben beides auf Wunsch an ihren Inhalt weiter.
	if (m_data.contains(QStringLiteral("icon")) && m_data.value(QStringLiteral("kind")).toString() != QLatin1String("root"))
	{
		const bool isFolder = m_data.value(QStringLiteral("kind")).toString() == QLatin1String("folder");
		m_iconSpec = m_data.value(QStringLiteral("icon")).toString();
		auto* row = new QWidget(w);
		auto* rl = new QHBoxLayout(row);
		rl->setContentsMargins(0, 0, 0, 0);
		m_iconBtn = new QToolButton(row);
		m_iconBtn->setToolButtonStyle(Qt::ToolButtonTextBesideIcon);
		m_iconBtn->setIconSize(QSize(20, 20));
		m_iconColor = new QComboBox(row);
		m_iconColor->addItem(rjText(m_backend, "edit.icon.color.default"), QString());
		for (const RjColorSlot& c : kRjColorSlots)
		{
			QPixmap sw(14, 14);
			sw.fill(rjIconSlotColor(QString::fromLatin1(c.name)).isValid() ? rjIconSlotColor(QString::fromLatin1(c.name)) : QColor("#888888"));
			m_iconColor->addItem(QIcon(sw), QString::fromUtf8(c.label), QString::fromLatin1(c.name));
		}
		m_iconColor->setCurrentIndex(qMax(0, m_iconColor->findData(m_data.value(QStringLiteral("icon_color")).toString())));
		auto refresh = [this] {
			QPixmap pm(20, 20);
			pm.fill(Qt::transparent);
			QPainter p(&pm);
			const QColor c = rjIconSlotColor(m_iconColor->currentData().toString()).isValid() ? rjIconSlotColor(m_iconColor->currentData().toString()) : faMutedColor();
			if (m_iconSpec.isEmpty() || !rjPaintSymbol(&p, QRectF(1, 1, 18, 18), m_iconSpec, c))
				faPaint(&p, QRectF(1, 1, 18, 18), QStringLiteral("circle-question"), QColor("#9e9e9e"));
			p.end();
			m_iconBtn->setIcon(QIcon(pm));
			m_iconBtn->setText(m_iconSpec.isEmpty() ? rjText(m_backend, "edit.icon.none") : rjSymbolLabel(m_iconSpec) + QStringLiteral(" …"));
		};
		auto* clear = new QToolButton(row);
		clear->setText(rjText(m_backend, "edit.icon.clear"));
		rl->addWidget(m_iconBtn);
		rl->addWidget(clear);
		rl->addWidget(m_iconColor);
		rl->addStretch(1);
		refresh();
		connect(m_iconBtn, &QToolButton::clicked, this, [this, refresh] {
			const QString pick = rjPickSymbol(this, [this](const QJsonObject& cmd) { return parse(edit(cmd)); }, m_iconSpec, m_iconColor->currentData().toString());
			if (pick.isEmpty() || pick == m_iconSpec)
				return;
			m_iconSpec = pick;
			refresh();
			markDirty(QStringLiteral("icon"), m_iconBtn);
		});
		connect(clear, &QToolButton::clicked, this, [this, refresh] {
			if (m_iconSpec.isEmpty())
				return;
			m_iconSpec.clear();
			refresh();
			markDirty(QStringLiteral("icon"), m_iconBtn);
		});
		connect(m_iconColor, &QComboBox::currentIndexChanged, this, [refresh] { refresh(); });
		track(m_iconColor, QStringLiteral("icon_color"));
		f->addRow(rjText(m_backend, "edit.icon"), row);
		if (isFolder)
		{
			m_iconInherit = new QCheckBox(rjText(m_backend, "edit.icon.inherit"), w);
			m_iconInherit->setChecked(m_data.value(QStringLiteral("icon_inherit")).toBool());
			m_iconInherit->setToolTip(rjText(m_backend, "edit.icon.inherit.tip"));
			track(m_iconInherit, QStringLiteral("icon_inherit"));
			f->addRow(QString(), m_iconInherit);
		}
	}
	// Einfachklick im Baum: Übersichtsseite für dieses Ziel nicht öffnen (nur Ziele).
	if (m_data.contains(QStringLiteral("no_overview")))
	{
		m_noOverview = new QCheckBox(rjText(m_backend, "edit.no_overview"), w);
		m_noOverview->setChecked(m_data.value(QStringLiteral("no_overview")).toBool());
		m_noOverview->setToolTip(rjText(m_backend, "edit.no_overview.tip"));
		track(m_noOverview, QStringLiteral("no_overview"));
		f->addRow(QString(), m_noOverview);
	}
	// Hypervisor: Gäste beim Aufklappen live abfragen (wie in den Einstellungen, immer, nie).
	if (m_data.contains(QStringLiteral("live_guests")))
	{
		m_liveGuests = new QComboBox(w);
		m_liveGuests->addItem(rjText(m_backend, "edit.live_guests.inherit"), QStringLiteral("inherit"));
		m_liveGuests->addItem(rjText(m_backend, "edit.live_guests.on"), QStringLiteral("on"));
		m_liveGuests->addItem(rjText(m_backend, "edit.live_guests.off"), QStringLiteral("off"));
		m_liveGuests->setCurrentIndex(qMax(0, m_liveGuests->findData(m_data.value(QStringLiteral("live_guests")).toString())));
		m_liveGuests->setToolTip(rjText(m_backend, "appearance.live_guests.tip"));
		track(m_liveGuests, QStringLiteral("live_guests"));
		f->addRow(rjText(m_backend, "edit.live_guests"), m_liveGuests);
	}
	// Inventar mit Anmeldung (SSH/PowerShell): geerbt, an, aus. Web-Ziele sind ohne eigene Festlegung aus.
	if (m_data.contains(QStringLiteral("inventory")))
	{
		m_inventory = new QComboBox(w);
		QString inherit = rjText(m_backend, "edit.inherit");
		if (m_data.contains(QStringLiteral("inventory_effective")))
			inherit += QStringLiteral(" (") + m_data.value(QStringLiteral("inventory_effective")).toString() + QLatin1Char(')');
		m_inventory->addItem(inherit, QStringLiteral("inherit"));
		m_inventory->addItem(rjText(m_backend, "edit.inventory.on"), QStringLiteral("on"));
		m_inventory->addItem(rjText(m_backend, "edit.inventory.off"), QStringLiteral("off"));
		m_inventory->setCurrentIndex(qMax(0, m_inventory->findData(m_data.value(QStringLiteral("inventory")).toString())));
		track(m_inventory, QStringLiteral("inventory"));
		auto* il = new QLabel(rjText(m_backend, "edit.inventory"), w);
		il->setBuddy(m_inventory);
		f->addRow(il, m_inventory);
		auto* ih = new QLabel(rjText(m_backend, "edit.inventory.hint"), w);
		ih->setObjectName(QStringLiteral("rjMuted"));
		ih->setWordWrap(true);
		f->addRow(QString(), ih);
	}
	if (m_data.value(QStringLiteral("kind")).toString() == QLatin1String("target"))
	{
		const QString protoKey = m_data.value(QStringLiteral("protocol")).toString();
		f->addRow(rjText(m_backend, "edit.protocol") + QLatin1Char(':'), new QLabel(protoKey == QLatin1String("files") ? QStringLiteral("Dateitransfer") : protoKey.toUpper(), w));
		const QJsonObject p = parse(m_backend->propertiesJson(m_id));
		f->addRow(rjText(m_backend, "edit.path") + QLatin1Char(':'), new QLabel(p.value(QStringLiteral("path")).toString(), w));
		if (p.contains(QStringLiteral("snmp")))
		{
			const QJsonObject s = p.value(QStringLiteral("snmp")).toObject();
			const QString light = s.value(QStringLiteral("light")).toString();
			const QString state = light == QLatin1String("green") ? S("grün") : light == QLatin1String("yellow") ? S("gelb") : light == QLatin1String("red") ? S("rot") : S("grau (keine Antwort)");
			f->addRow(QStringLiteral("SNMP:"), new QLabel(state, w));
			f->addRow(new Sparkline(QStringLiteral("CPU"), s.value(QStringLiteral("cpu")).toArray(), QStringLiteral(" %"), w));
			f->addRow(new Sparkline(QStringLiteral("Speicher"), s.value(QStringLiteral("mem")).toArray(), QStringLiteral(" %"), w));
			f->addRow(new Sparkline(QStringLiteral("Durchsatz ein"), s.value(QStringLiteral("in")).toArray(), QStringLiteral(" bit/s"), w));
			f->addRow(new Sparkline(QStringLiteral("Durchsatz aus"), s.value(QStringLiteral("out")).toArray(), QStringLiteral(" bit/s"), w));
		}
	}
	return w;
}

/// Dateitransfer: vier Unterreiter mit dem Wortlaut der Vorlage (Allgemein, Erweitert, Übertragungs-Einstellungen,
/// Zeichensatz). Server und Port wandern aus der Seite in den Reiter „Allgemein“; Benutzer und Passwort sind das
/// Anmeldeobjekt des Ziels.
void PropertiesTab::buildFilesOptions(QFormLayout* f, QWidget* w)
{
	const QJsonObject o = m_data.value(QStringLiteral("options")).toObject();
	auto* tabs = new QTabWidget(w);
	tabs->setObjectName(QStringLiteral("filesTabs"));
	auto page = [&](const char* title) {
		auto* pw = new QWidget(tabs);
		auto* pf = new QFormLayout(pw);
		tabs->addTab(pw, rjText(m_backend, title));
		return pf;
	};
	QFormLayout* general = page("edit.files.tab.general");
	QFormLayout* advanced = page("edit.files.tab.advanced");
	QFormLayout* transfer = page("edit.files.tab.transfer");
	QFormLayout* charset = page("edit.files.tab.charset");
	auto combo = [&](QFormLayout* into, const char* key, const char* label, const QList<QPair<const char*, const char*>>& items, const char* def) {
		auto* cb = new QComboBox(w);
		for (const auto& it : items)
			cb->addItem(rjText(m_backend, it.second), QString::fromLatin1(it.first));
		cb->setCurrentIndex(qMax(0, cb->findData(o.value(QString::fromLatin1(key)).toString(QString::fromLatin1(def)))));
		track(cb, QStringLiteral("options"));
		into->addRow(rjText(m_backend, label), cb);
		m_opts.insert(QString::fromLatin1(key), cb);
		return cb;
	};
	auto text = [&](QFormLayout* into, const char* key, const char* label, bool numeric, QWidget* extra = nullptr) {
		const QJsonValue v = o.value(QString::fromLatin1(key));
		auto* e = new QLineEdit(v.isDouble() ? QString::number(v.toInteger()) : v.toString(), w);
		e->setProperty("numeric", numeric);
		track(e, QStringLiteral("options"));
		if (extra)
		{
			auto* row = new QWidget(w);
			auto* h = new QHBoxLayout(row);
			h->setContentsMargins(0, 0, 0, 0);
			h->addWidget(e, 1);
			h->addWidget(extra);
			into->addRow(rjText(m_backend, label), row);
		}
		else
			into->addRow(rjText(m_backend, label), e);
		m_opts.insert(QString::fromLatin1(key), e);
		return e;
	};
	auto check = [&](QFormLayout* into, const char* key, const char* label) {
		auto* c = new QCheckBox(rjText(m_backend, label), w);
		c->setChecked(o.value(QString::fromLatin1(key)).toBool());
		track(c, QStringLiteral("options"));
		into->addRow(QString(), c);
		m_opts.insert(QString::fromLatin1(key), c);
		return c;
	};
	auto hint = [&](QFormLayout* into, const char* key) {
		auto* l = new QLabel(rjText(m_backend, key), w);
		l->setWordWrap(true);
		l->setObjectName(QStringLiteral("rjMuted"));
		into->addRow(QString(), l);
		return l;
	};
	// Allgemein: Protokoll, Server, Port, Verschlüsselung, Anonym.
	QComboBox* scheme = combo(general, "scheme", "edit.files.protocol", { { "sftp", "edit.files.scheme.sftp" }, { "ftp", "edit.files.scheme.ftp" } }, "sftp");
	auto move = [&](QWidget* field, const QString& label) {
		if (!field)
			return;
		const QFormLayout::TakeRowResult r = f->takeRow(field);
		QWidget* lw = r.labelItem ? r.labelItem->widget() : nullptr;
		delete r.labelItem;
		delete r.fieldItem;
		if (lw)
		{
			if (auto* ql = qobject_cast<QLabel*>(lw); ql && !label.isEmpty())
				ql->setText(label);
			general->addRow(lw, field);
		}
		else
			general->addRow(QString(), field);
	};
	move(m_host, rjText(m_backend, "edit.files.server"));
	move(m_hostWarn, QString());
	move(m_errors.value(QStringLiteral("host")), QString());
	move(m_port, QString());
	move(m_errors.value(QStringLiteral("port")), QString());
	QComboBox* enc = combo(general, "encryption", "edit.files.encryption",
	                       { { "tls_if_available", "edit.files.enc.tls_if_available" }, { "tls_required", "edit.files.enc.tls_required" }, { "plain", "edit.files.enc.plain" } }, "tls_if_available");
	QCheckBox* anon = check(general, "anonymous", "edit.files.anonymous");
	hint(general, "edit.files.login.hint");
	m_errors.insert(QStringLiteral("files"), errorLabel(w));
	general->addRow(QString(), m_errors.value(QStringLiteral("files")));
	// Erweitert: Standardverzeichnisse.
	auto* browse = new QPushButton(rjText(m_backend, "edit.files.browse"), w);
	QLineEdit* localDir = text(advanced, "local_dir", "edit.files.local_dir", false, browse);
	connect(browse, &QPushButton::clicked, this, [this, localDir] {
		const QString d = QFileDialog::getExistingDirectory(this, rjText(m_backend, "edit.files.local_dir"), localDir->text().isEmpty() ? QDir::homePath() : localDir->text());
		if (d.isEmpty())
			return;
		localDir->setText(QDir::toNativeSeparators(d));
		markDirty(QStringLiteral("options"), localDir);
	});
	text(advanced, "remote_dir", "edit.files.remote_dir", false)->setPlaceholderText(QStringLiteral("/"));
	// Übertragungs-Einstellungen.
	QComboBox* mode = combo(transfer, "transfer_mode", "edit.files.transfer_mode", { { "default", "edit.files.mode.default" }, { "active", "edit.files.mode.active" }, { "passive", "edit.files.mode.passive" } }, "default");
	hint(transfer, "edit.files.mode.hint");
	QCheckBox* limit = check(transfer, "limit_connections", "edit.files.limit");
	QLineEdit* max = text(transfer, "max_connections", "edit.files.max", true);
	max->setMaximumWidth(70);
	if (max->text().isEmpty())
		max->setText(QStringLiteral("1"));
	hint(transfer, "edit.files.limit.hint");
	// Zeichensatz.
	QComboBox* cs = combo(charset, "charset", "edit.files.charset.mode", { { "auto", "edit.files.charset.auto" }, { "utf8", "edit.files.charset.utf8" }, { "custom", "edit.files.charset.custom" } }, "auto");
	QLineEdit* csName = text(charset, "charset_name", "edit.files.charset.name", false);
	csName->setPlaceholderText(QStringLiteral("ISO-8859-15"));
	hint(charset, "edit.files.charset.hint");
	// Abhängigkeiten: FTP-Felder nur bei FTP, Port-Vorgabe je Protokoll, Verbindungszahl nur mit Begrenzung.
	auto sync = [this, scheme, enc, anon, mode, cs, csName, limit, max] {
		const bool ftp = scheme->currentData().toString() == QLatin1String("ftp");
		for (QWidget* x : { static_cast<QWidget*>(enc), static_cast<QWidget*>(anon), static_cast<QWidget*>(mode), static_cast<QWidget*>(cs) })
			x->setEnabled(ftp);
		csName->setEnabled(ftp && cs->currentData().toString() == QLatin1String("custom"));
		max->setEnabled(limit->isChecked());
		m_port->setPlaceholderText(rjText(m_backend, "edit.port.default").arg(ftp ? 21 : 22));
	};
	for (QComboBox* c : { scheme, cs })
		connect(c, &QComboBox::currentIndexChanged, this, sync);
	connect(limit, &QCheckBox::toggled, this, sync);
	sync();
	f->addRow(tabs);
}

QWidget* PropertiesTab::pageConnection()
{
	auto* w = new QWidget;
	auto* f = new QFormLayout(w);
	const bool target = m_data.value(QStringLiteral("kind")).toString() == QLatin1String("target");
	if (target)
	{
		const QString proto = m_data.value(QStringLiteral("protocol")).toString();
		m_host = new QLineEdit(m_data.value(QStringLiteral("host")).toString(), w);
		track(m_host, QStringLiteral("host"));
		m_hostWarn = errorLabel(w);
		connect(m_host, &QLineEdit::textEdited, this, [this](const QString& t) {
			const QJsonObject c = parse(edit({ { QStringLiteral("op"), QStringLiteral("check_text") }, { QStringLiteral("text"), t } }));
			setWarn(m_hostWarn, c.value(QStringLiteral("issues")).toInt() > 0 ? rjText(m_backend, "edit.charset.warn").arg(c.value(QStringLiteral("marked")).toString()) : QString());
		});
		auto* hl = new QLabel(rjText(m_backend, "edit.host"), w);
		hl->setBuddy(m_host);
		f->addRow(hl, m_host);
		f->addRow(QString(), m_hostWarn);
		m_errors.insert(QStringLiteral("host"), errorLabel(w));
		f->addRow(QString(), m_errors.value(QStringLiteral("host")));
		const QJsonValue port = m_data.value(QStringLiteral("port"));
		m_port = new QLineEdit(port.isDouble() ? QString::number(port.toInt()) : QString(), w);
		m_port->setPlaceholderText(rjText(m_backend, "edit.port.default").arg(m_data.value(QStringLiteral("default_port")).toInt()));
		track(m_port, QStringLiteral("port"));
		auto* pl = new QLabel(rjText(m_backend, "edit.port"), w);
		pl->setBuddy(m_port);
		f->addRow(pl, m_port);
		m_errors.insert(QStringLiteral("port"), errorLabel(w));
		f->addRow(QString(), m_errors.value(QStringLiteral("port")));
		if (proto == QLatin1String("serial"))
		{
			// Serielle Konsole: Host ist der Name der Schnittstelle; gefundene Schnittstellen zur Auswahl, kein Port.
			hl->setText(rjText(m_backend, "edit.serial.port"));
			m_host->setPlaceholderText(QStringLiteral("COM3 / /dev/ttyUSB0"));
			auto* row = new QWidget(w);
			auto* rl = new QHBoxLayout(row);
			rl->setContentsMargins(0, 0, 0, 0);
			auto* found = new QComboBox(row);
			found->setObjectName(QStringLiteral("serialPorts"));
			found->setMinimumWidth(220);
			auto* rescan = new QPushButton(rjText(m_backend, "edit.serial.rescan"), row);
			rl->addWidget(found, 1);
			rl->addWidget(rescan);
			auto fill = [this, found](const QJsonArray& ports) {
				found->clear();
				found->addItem(rjText(m_backend, "edit.serial.found").arg(ports.size()), QString());
				for (const QJsonValue& v : ports)
				{
					const QJsonObject o = v.toObject();
					const QString info = o.value(QStringLiteral("info")).toString();
					found->addItem(info.isEmpty() ? o.value(QStringLiteral("name")).toString() : QStringLiteral("%1 – %2").arg(o.value(QStringLiteral("name")).toString(), info), o.value(QStringLiteral("name")).toString());
				}
			};
			fill(m_data.value(QStringLiteral("serial_ports")).toArray());
			connect(found, &QComboBox::activated, this, [this, found](int i) {
				const QString n = found->itemData(i).toString();
				if (!n.isEmpty())
				{
					m_host->setText(n);
					markDirty(QStringLiteral("host"));
				}
			});
			connect(rescan, &QPushButton::clicked, this, [this, fill] {
				fill(parse(edit({ { QStringLiteral("op"), QStringLiteral("serial_ports") } })).value(QStringLiteral("ports")).toArray());
			});
			f->addRow(QString(), row);
			for (QWidget* x : { static_cast<QWidget*>(m_port), static_cast<QWidget*>(m_errors.value(QStringLiteral("port"))) })
				f->setRowVisible(x, false);
		}
		if (proto == QLatin1String("files"))
			buildFilesOptions(f, w);
		if (proto == QLatin1String("web"))
		{
			// Bei Web genügt die Adresse (URL); Host und Port werden daraus abgeleitet.
			for (QWidget* x : { static_cast<QWidget*>(m_host), static_cast<QWidget*>(m_hostWarn), static_cast<QWidget*>(m_errors.value(QStringLiteral("host"))),
			                    static_cast<QWidget*>(m_port), static_cast<QWidget*>(m_errors.value(QStringLiteral("port"))) })
				f->setRowVisible(x, false);
		}
		// Protokollspezifische Felder (Zwischenablage auf eigener Seite).
		const QJsonObject o = m_data.value(QStringLiteral("options")).toObject();
		auto text = [&](const char* key, const char* label) {
			const QString k = QString::fromLatin1(key);
			const QJsonValue v = o.value(k);
			auto* e = new QLineEdit(v.isDouble() ? QString::number(v.toInteger()) : v.toString(), w);
			e->setProperty("numeric", v.isDouble() || k == QLatin1String("width") || k == QLatin1String("height") || k == QLatin1String("keepalive_secs"));
			track(e, QStringLiteral("options"));
			f->addRow(rjText(m_backend, label), e);
			m_opts.insert(k, e);
			m_errors.insert(k, errorLabel(w));
			f->addRow(QString(), m_errors.value(k));
		};
		auto check = [&](const char* key, const char* label) {
			auto* c = new QCheckBox(rjText(m_backend, label), w);
			c->setChecked(o.value(QString::fromLatin1(key)).toBool());
			track(c, QStringLiteral("options"));
			f->addRow(QString(), c);
			m_opts.insert(QString::fromLatin1(key), c);
		};
		if (proto == QLatin1String("rdp") || proto == QLatin1String("hyperv"))
		{
			text("width", "edit.opt.width");
			text("height", "edit.opt.height");
			text("keyboard_layout", "edit.opt.keyboard_layout");
			check("ignore_certificate", "edit.opt.ignore_certificate");
			if (proto == QLatin1String("rdp"))
			{
				auto* g = new QComboBox(w);
				g->addItem(rjText(m_backend, "edit.opt.gfx.on"), QStringLiteral("on"));
				g->addItem(rjText(m_backend, "edit.opt.gfx.auto"), QStringLiteral("auto"));
				g->addItem(rjText(m_backend, "edit.opt.gfx.off"), QStringLiteral("off"));
				g->setCurrentIndex(qMax(0, g->findData(o.value(QStringLiteral("gfx")).toString(QStringLiteral("on")))));
				track(g, QStringLiteral("options"));
				f->addRow(rjText(m_backend, "edit.opt.gfx"), g);
				m_opts.insert(QStringLiteral("gfx"), g);
			}
		}
		else if (proto == QLatin1String("ssh"))
		{
			text("term", "edit.opt.term");
			text("keepalive_secs", "edit.opt.keepalive_secs");
			check("legacy_algorithms", "edit.opt.legacy_algorithms");
		}
		// VNC: „Nur ansehen“ und Bildeinstellungen (eigenständig, nicht an der Tastenfolge darunter hängend).
		if (proto == QLatin1String("vnc"))
		{
			check("view_only", "edit.opt.view_only");
			// Bild: bevorzugte Kodierung, Farbtiefe, Qualität und Komprimierung (Tight). Die Werte sind die Namen der
			// Einträge im Datenmodell; Vorgabewerte werden gespeichert, damit das Ziel sie ausdrücklich trägt.
			auto pick = [&](const char* key, const char* label, std::initializer_list<const char*> values, const char* def) {
				auto* cb = new QComboBox(w);
				for (const char* v : values)
					cb->addItem(rjText(m_backend, (QByteArray("edit.opt.vnc.") + key + "." + v).constData()), QString::fromLatin1(v));
				cb->setCurrentIndex(qMax(0, cb->findData(o.value(QString::fromLatin1(key)).toString(QString::fromLatin1(def)))));
				track(cb, QStringLiteral("options"));
				f->addRow(rjText(m_backend, label), cb);
				m_opts.insert(QString::fromLatin1(key), cb);
			};
			pick("encoding", "edit.opt.vnc.encoding", { "tight", "zrle", "hextile", "raw" }, "tight");
			pick("color_depth", "edit.opt.vnc.color_depth", { "full", "medium", "low" }, "full");
			pick("quality", "edit.opt.vnc.quality", { "lossless", "high", "medium", "low" }, "high");
			pick("compression", "edit.opt.vnc.compression", { "low", "medium", "high" }, "low");
			auto* vncHint = new QLabel(rjText(m_backend, "edit.opt.vnc.hint"), w);
			vncHint->setObjectName(QStringLiteral("rjMuted"));
			vncHint->setWordWrap(true);
			f->addRow(QString(), vncHint);
		}
		// Tastenfolge nach dem Verbinden: RDP (nicht Hyper-V-Konsole), SSH und VNC.
		if (proto == QLatin1String("rdp") || proto == QLatin1String("ssh") || proto == QLatin1String("vnc"))
		{
			const QJsonObject ak = o.value(QStringLiteral("auto_keys")).toObject();
			auto* head = new QLabel(rjText(m_backend, "edit.autokeys"), w);
			head->setObjectName(QStringLiteral("heading"));
			f->addRow(head);
			m_akEnabled = new QCheckBox(rjText(m_backend, "edit.autokeys.enabled"), w);
			m_akEnabled->setChecked(ak.value(QStringLiteral("enabled")).toBool());
			track(m_akEnabled, QStringLiteral("options"));
			f->addRow(QString(), m_akEnabled);
			m_akScript = new RjPlainTextEdit(ak.value(QStringLiteral("script")).toString(), w);
			m_akScript->setPlaceholderText(rjText(m_backend, "edit.autokeys.placeholder"));
			m_akScript->setTabChangesFocus(true);
			m_akScript->setMinimumHeight(110);
			m_akScript->setAccessibleName(rjText(m_backend, "edit.autokeys.script"));
			track(m_akScript, QStringLiteral("options"));
			f->addRow(rjText(m_backend, "edit.autokeys.script"), m_akScript);
			auto* example = new QPushButton(rjText(m_backend, "edit.autokeys.example"), w);
			example->setObjectName(QStringLiteral("autoKeysExample"));
			auto insertExample = [this](const QString& ex) {
				if (!m_akScript->toPlainText().trimmed().isEmpty())
					m_akScript->appendPlainText(QString());
				m_akScript->appendPlainText(ex);
				m_akScript->setFocus();
			};
			if (proto == QLatin1String("rdp"))
			{
				// RDP: Auswahl üblicher Fälle. Die Zeilen sind Ausgangspunkte; Wartezeiten und Klickpunkt hängen vom Ziel ab.
				auto* menu = new QMenu(example);
				for (const char* k : { "general", "rdp.session", "rdp.lock", "rdp.focus" })
				{
					const QString base = QStringLiteral("edit.autokeys.example.") + QLatin1String(k);
					const QString script = m_backend->text(base + QStringLiteral(".script"));
					connect(menu->addAction(m_backend->text(base + QStringLiteral(".title"))), &QAction::triggered, this, [insertExample, script] { insertExample(script); });
				}
				example->setMenu(menu);
			}
			else
				connect(example, &QPushButton::clicked, this, [this, insertExample] { insertExample(rjText(m_backend, "edit.autokeys.placeholder")); });
			f->addRow(QString(), example);
			// Erklärung: eingeklappt, weil sie lang ist. Je Abschnitt eine Tabelle, je Zeile ein Eintrag (Name fett,
			// dahinter die Erklärung); der Text lässt sich markieren und kopieren.
			auto* helpToggle = new QToolButton(w);
			helpToggle->setObjectName(QStringLiteral("autoKeysHelpToggle"));
			helpToggle->setCheckable(true);
			helpToggle->setAutoRaise(true);
			helpToggle->setToolButtonStyle(Qt::ToolButtonTextBesideIcon);
			helpToggle->setText(rjText(m_backend, "edit.autokeys.help.toggle"));
			f->addRow(QString(), helpToggle);
			QString html;
			for (const char* k : { "steps", "vars", "keys", "limits" })
			{
				const QString base = QStringLiteral("edit.autokeys.help.") + QLatin1String(k);
				html += QStringLiteral("<p style=\"margin:6px 0 2px 0\"><b>%1</b></p><table cellspacing=\"0\" cellpadding=\"2\">").arg(m_backend->text(base + QStringLiteral(".title")).toHtmlEscaped());
				// Je Zeile „Name|Erklärung“.
				for (const QString& line : m_backend->text(base).split(QLatin1Char('\n'), Qt::SkipEmptyParts))
				{
					const int bar = line.indexOf(QLatin1Char('|'));
					const QString name = (bar < 0 ? line : line.left(bar)).trimmed();
					const QString what = bar < 0 ? QString() : line.mid(bar + 1).trimmed();
					html += QStringLiteral("<tr><td style=\"padding-right:14px;white-space:nowrap\"><b>%1</b></td><td>%2</td></tr>").arg(name.toHtmlEscaped(), what.toHtmlEscaped());
				}
				html += QStringLiteral("</table>");
			}
			auto* help = new QLabel(html, w);
			help->setObjectName(QStringLiteral("autoKeysHelp"));
			help->setTextFormat(Qt::RichText);
			help->setWordWrap(true);
			help->setTextInteractionFlags(Qt::TextSelectableByMouse | Qt::TextSelectableByKeyboard);
			f->addRow(QString(), help);
			auto showHelp = [f, helpToggle, help](bool on) {
				helpToggle->setArrowType(on ? Qt::DownArrow : Qt::RightArrow);
				f->setRowVisible(help, on);
			};
			connect(helpToggle, &QToolButton::toggled, this, showHelp);
			showHelp(false);
			// VNC: Hinweis zur Anmeldung am Sperrbildschirm von macOS (Kennwortfeld ohne Fokus).
			if (proto == QLatin1String("vnc"))
			{
				auto* mac = new QLabel(rjText(m_backend, "edit.autokeys.vnc_mac"), w);
				mac->setWordWrap(true);
				mac->setObjectName(QStringLiteral("rjMuted"));
				mac->setTextInteractionFlags(Qt::TextSelectableByMouse);
				f->addRow(QString(), mac);
			}
			// Zweites Kennwort (z. B. Anmeldung an der Sitzung nach dem RDP-Kennwort): im Skript {cred:Sitzung:password}.
			{
				const QJsonObject aux = m_data.value(QStringLiteral("aux_credential")).toObject();
				auto* ah = new QLabel(rjText(m_backend, "edit.autokeys.aux"), w);
				ah->setObjectName(QStringLiteral("heading"));
				f->addRow(ah);
				m_akUser = new QLineEdit(aux.value(QStringLiteral("username")).toString(), w);
				m_akUser->setAccessibleName(rjText(m_backend, "edit.autokeys.aux.user"));
				track(m_akUser, QStringLiteral("aux"));
				f->addRow(rjText(m_backend, "edit.autokeys.aux.user"), m_akUser);
				m_akPass = new QLineEdit(w);
				m_akPass->setEchoMode(QLineEdit::Password);
				m_akPass->setAccessibleName(rjText(m_backend, "edit.autokeys.aux.password"));
				m_akPass->setPlaceholderText(aux.value(QStringLiteral("exists")).toBool() ? rjText(m_backend, "edit.cred.password.keep") : QString());
				track(m_akPass, QStringLiteral("aux"));
				f->addRow(rjText(m_backend, "edit.autokeys.aux.password"), m_akPass);
				auto* auxHelp = new QLabel(rjText(m_backend, "edit.autokeys.aux.help"), w);
				auxHelp->setWordWrap(true);
				auxHelp->setTextInteractionFlags(Qt::TextSelectableByMouse);
				f->addRow(QString(), auxHelp);
			}
			m_akTrigger = new QComboBox(w);
			m_akTrigger->addItem(rjText(m_backend, "edit.autokeys.trigger.quiet"), QStringLiteral("quiet"));
			m_akTrigger->addItem(rjText(m_backend, "edit.autokeys.trigger.delay"), QStringLiteral("delay"));
			m_akTrigger->setCurrentIndex(qMax(0, m_akTrigger->findData(ak.value(QStringLiteral("trigger")).toString(QStringLiteral("quiet")))));
			track(m_akTrigger, QStringLiteral("options"));
			f->addRow(rjText(m_backend, "edit.autokeys.trigger"), m_akTrigger);
			m_akWait = new QLineEdit(QString::number(ak.value(QStringLiteral("wait_ms")).toInt(3000)), w);
			m_akWait->setAccessibleName(rjText(m_backend, "edit.autokeys.wait"));
			track(m_akWait, QStringLiteral("options"));
			f->addRow(rjText(m_backend, "edit.autokeys.wait"), m_akWait);
			m_akMax = new QLineEdit(QString::number(ak.value(QStringLiteral("max_ms")).toInt(15000)), w);
			m_akMax->setAccessibleName(rjText(m_backend, "edit.autokeys.max"));
			track(m_akMax, QStringLiteral("options"));
			f->addRow(rjText(m_backend, "edit.autokeys.max"), m_akMax);
			// „Spätestens nach“ gilt nur beim Auslöser „ruhig“.
			auto syncMax = [this] { m_akMax->setEnabled(m_akTrigger->currentData().toString() == QLatin1String("quiet")); };
			connect(m_akTrigger, &QComboBox::currentIndexChanged, this, syncMax);
			syncMax();
			m_akReconnect = new QComboBox(w);
			m_akReconnect->addItem(rjText(m_backend, "edit.autokeys.reconnect.always"), QStringLiteral("always"));
			m_akReconnect->addItem(rjText(m_backend, "edit.autokeys.reconnect.first_only"), QStringLiteral("first_only"));
			m_akReconnect->addItem(rjText(m_backend, "edit.autokeys.reconnect.manual_only"), QStringLiteral("manual_only"));
			m_akReconnect->setCurrentIndex(qMax(0, m_akReconnect->findData(ak.value(QStringLiteral("on_reconnect")).toString(QStringLiteral("always")))));
			track(m_akReconnect, QStringLiteral("options"));
			f->addRow(rjText(m_backend, "edit.autokeys.reconnect"), m_akReconnect);
			m_errors.insert(QStringLiteral("auto_keys"), errorLabel(w));
			f->addRow(QString(), m_errors.value(QStringLiteral("auto_keys")));
		}
		else if (proto == QLatin1String("serial"))
		{
			// Parameter der Schnittstelle: alles frei wählbar; Vorlagen kommen aus den Erweiterungen (falls geladen).
			auto combo = [&](const char* key, const char* label, const QList<QPair<QString, QString>>& items, const QString& fallback) {
				auto* cb = new QComboBox(w);
				for (const auto& it : items)
					cb->addItem(rjText(m_backend, it.second.toLatin1().constData()), it.first);
				cb->setCurrentIndex(qMax(0, cb->findData(o.value(QString::fromLatin1(key)).toString(fallback))));
				track(cb, QStringLiteral("options"));
				f->addRow(rjText(m_backend, label), cb);
				m_opts.insert(QString::fromLatin1(key), cb);
				return cb;
			};
			const QJsonArray presets = m_data.value(QStringLiteral("serial_presets")).toArray();
			QComboBox* preset = nullptr;
			if (!presets.isEmpty())
			{
				preset = new QComboBox(w);
				preset->setObjectName(QStringLiteral("serialPreset"));
				preset->addItem(rjText(m_backend, "edit.serial.preset.none"), QJsonValue());
				for (const QJsonValue& v : presets)
					preset->addItem(v.toObject().value(QStringLiteral("name")).toString(), v.toObject());
				f->addRow(rjText(m_backend, "edit.serial.preset"), preset);
			}
			// Baudrate als Zahl (Serde erwartet eine Zahl, keine Zeichenkette), mit üblichen Werten als Vorschlag.
			auto* baud = new QLineEdit(QString::number(o.value(QStringLiteral("baud")).toInt(115200)), w);
			baud->setProperty("numeric", true);
			baud->setPlaceholderText(QStringLiteral("115200"));
			auto* baudList = new QCompleter({ QStringLiteral("9600"), QStringLiteral("19200"), QStringLiteral("38400"), QStringLiteral("57600"), QStringLiteral("115200") }, baud);
			baud->setCompleter(baudList);
			track(baud, QStringLiteral("options"));
			f->addRow(rjText(m_backend, "edit.serial.baud"), baud);
			m_opts.insert(QStringLiteral("baud"), baud);
			m_errors.insert(QStringLiteral("baud"), errorLabel(w));
			f->addRow(QString(), m_errors.value(QStringLiteral("baud")));
			auto* dataBits = new QLineEdit(QString::number(o.value(QStringLiteral("data_bits")).toInt(8)), w);
			dataBits->setProperty("numeric", true);
			dataBits->setMaximumWidth(60);
			track(dataBits, QStringLiteral("options"));
			f->addRow(rjText(m_backend, "edit.serial.data_bits"), dataBits);
			m_opts.insert(QStringLiteral("data_bits"), dataBits);
			QComboBox* parity = combo("parity", "edit.serial.parity", { { QStringLiteral("none"), QStringLiteral("edit.serial.parity.none") }, { QStringLiteral("even"), QStringLiteral("edit.serial.parity.even") }, { QStringLiteral("odd"), QStringLiteral("edit.serial.parity.odd") } }, QStringLiteral("none"));
			auto* stopBits = new QLineEdit(QString::number(o.value(QStringLiteral("stop_bits")).toInt(1)), w);
			stopBits->setProperty("numeric", true);
			stopBits->setMaximumWidth(60);
			track(stopBits, QStringLiteral("options"));
			f->addRow(rjText(m_backend, "edit.serial.stop_bits"), stopBits);
			m_opts.insert(QStringLiteral("stop_bits"), stopBits);
			QComboBox* flow = combo("flow", "edit.serial.flow", { { QStringLiteral("none"), QStringLiteral("edit.serial.flow.none") }, { QStringLiteral("hardware"), QStringLiteral("edit.serial.flow.hardware") }, { QStringLiteral("software"), QStringLiteral("edit.serial.flow.software") } }, QStringLiteral("none"));
			QComboBox* lineEnd = combo("line_end", "edit.serial.line_end", { { QStringLiteral("cr"), QStringLiteral("edit.serial.line_end.cr") }, { QStringLiteral("lf"), QStringLiteral("edit.serial.line_end.lf") }, { QStringLiteral("crlf"), QStringLiteral("edit.serial.line_end.crlf") } }, QStringLiteral("cr"));
			auto* hint = new QLabel(rjText(m_backend, "edit.serial.hint"), w);
			hint->setWordWrap(true);
			hint->setObjectName(QStringLiteral("rjMuted"));
			f->addRow(QString(), hint);
			if (preset)
				connect(preset, &QComboBox::activated, this, [this, preset, baud, dataBits, parity, stopBits, flow, lineEnd](int i) {
					const QJsonObject p = preset->itemData(i).toJsonObject();
					if (p.isEmpty())
						return;
					baud->setText(QString::number(p.value(QStringLiteral("baud")).toInt(115200)));
					dataBits->setText(QString::number(p.value(QStringLiteral("data_bits")).toInt(8)));
					stopBits->setText(QString::number(p.value(QStringLiteral("stop_bits")).toInt(1)));
					parity->setCurrentIndex(qMax(0, parity->findData(p.value(QStringLiteral("parity")).toString(QStringLiteral("none")))));
					flow->setCurrentIndex(qMax(0, flow->findData(p.value(QStringLiteral("flow")).toString(QStringLiteral("none")))));
					lineEnd->setCurrentIndex(qMax(0, lineEnd->findData(p.value(QStringLiteral("line_end")).toString(QStringLiteral("cr")))));
					markDirty(QStringLiteral("options"));
				});
		}
		else if (proto == QLatin1String("web") || proto == QLatin1String("proxmox"))
		{
			text("url", "edit.opt.url");
			// Ziele, die bisher nur einen Host haben: daraus ergibt sich der Vorschlag für die Adresse.
			if (proto == QLatin1String("web"))
				if (auto* ue = qobject_cast<QLineEdit*>(m_opts.value(QStringLiteral("url"))); ue && ue->text().isEmpty())
					ue->setPlaceholderText(m_data.value(QStringLiteral("default_url")).toString().isEmpty() ? QStringLiteral("https://rechner/") : m_data.value(QStringLiteral("default_url")).toString());
			check("ignore_certificate", "edit.opt.ignore_certificate");
			// Feldkennungen der Anmeldeseite: technische Angaben für Sonderfälle, keine Zugangsdaten. Eingeklappt,
			// solange nichts eingetragen ist (sonst hält man sie leicht für Benutzername und Kennwort).
			auto* advanced = new QToolButton(w);
			advanced->setObjectName(QStringLiteral("webLoginFields"));
			advanced->setCheckable(true);
			advanced->setAutoRaise(true);
			advanced->setToolButtonStyle(Qt::ToolButtonTextBesideIcon);
			advanced->setText(rjText(m_backend, "edit.web.advanced"));
			f->addRow(QString(), advanced);
			QList<QWidget*> advRows;
			auto* help = new QLabel(rjText(m_backend, "edit.web.help"), w);
			help->setWordWrap(true);
			f->addRow(QString(), help);
			advRows << help;
			text("user_selector", "edit.opt.user_selector");
			text("password_selector", "edit.opt.password_selector");
			text("submit_selector", "edit.opt.submit_selector");
			bool anySelector = false;
			for (const char* key : { "user_selector", "password_selector", "submit_selector" })
			{
				const QString k = QString::fromLatin1(key);
				if (auto* e = qobject_cast<QLineEdit*>(m_opts.value(k)))
				{
					advRows << e;
					anySelector = anySelector || !e->text().trimmed().isEmpty();
				}
				if (QWidget* err = m_errors.value(k))
					advRows << err;
			}
			for (const char* key : { "user_selector", "password_selector", "submit_selector" })
			{
				auto* e = qobject_cast<QLineEdit*>(m_opts.value(QString::fromLatin1(key)));
				if (!e)
					continue;
				e->setPlaceholderText(rjText(m_backend, "edit.web.auto"));
				// Pfeil im Feld: gefundene Elemente zur Auswahl (nach „Felder erkennen“).
				QAction* arrow = e->addAction(style()->standardIcon(QStyle::SP_ArrowDown), QLineEdit::TrailingPosition);
				arrow->setToolTip(rjText(m_backend, "edit.web.detect"));
				const QString k = QString::fromLatin1(key);
				connect(arrow, &QAction::triggered, this, [this, e, k] {
					QMenu menu(e);
					// Auswahl im Menü gilt wie eine Eingabe (sonst übernimmt „Speichern“ sie nicht).
					menu.addAction(rjText(m_backend, "edit.web.dropdown.auto"), [this, e] { e->clear(); markDirty(QStringLiteral("options"), e); });
					menu.addSeparator();
					const auto items = m_candidates.value(k);
					if (items.isEmpty())
						menu.addAction(rjText(m_backend, "edit.web.dropdown.empty"))->setEnabled(false);
					for (const auto& c : items)
					{
						QString label = c.first == c.second ? c.second : QStringLiteral("%1   (%2)").arg(c.first, c.second);
						menu.addAction(label, [this, e, sel = c.second] { e->setText(sel); markDirty(QStringLiteral("options"), e); });
					}
					menu.exec(e->mapToGlobal(QPoint(0, e->height())));
				});
			}
			if (proto == QLatin1String("web"))
			{
				m_detectButton = new QPushButton(rjText(m_backend, "edit.web.detect"), w);
				m_detectButton->setObjectName(QStringLiteral("detectFields"));
				m_detectStatus = new QLabel(w);
				m_detectStatus->setWordWrap(true);
				m_detectStatus->setObjectName(QStringLiteral("detectStatus"));
				f->addRow(QString(), m_detectButton);
				f->addRow(QString(), m_detectStatus);
				advRows << m_detectButton << m_detectStatus;
				connect(m_detectButton, &QPushButton::clicked, this, [this] {
					auto* urlEdit = qobject_cast<QLineEdit*>(m_opts.value(QStringLiteral("url")));
					auto* certCheck = qobject_cast<QCheckBox*>(m_opts.value(QStringLiteral("ignore_certificate")));
					const QJsonObject r = QJsonDocument::fromJson(m_backend->detectFields(m_id, urlEdit ? urlEdit->text().trimmed() : QString(), certCheck && certCheck->isChecked()).toUtf8()).object();
					if (r.contains(QStringLiteral("error")))
					{
						m_detectStatus->setText(rjText(m_backend, "edit.web.detect.error").arg(r.value(QStringLiteral("error")).toString()));
						return;
					}
					m_detectButton->setEnabled(false);
					m_detectStatus->setText(rjText(m_backend, "edit.web.detect.running"));
				});
			}
			auto show = [f, advanced, advRows](bool on) {
				advanced->setArrowType(on ? Qt::DownArrow : Qt::RightArrow);
				for (QWidget* r : advRows)
					f->setRowVisible(r, on);
			};
			connect(advanced, &QToolButton::toggled, this, show);
			advanced->setChecked(anySelector);
			show(anySelector);
		}
	}
	// PowerShell-Transport und SNMP (vererbbar).
	m_psrp = new QComboBox(w);
	m_psrp->addItem(rjText(m_backend, "edit.psrp.inherit"), QStringLiteral("inherit"));
	m_psrp->addItem(rjText(m_backend, "edit.psrp.auto"), QStringLiteral("auto"));
	m_psrp->addItem(rjText(m_backend, "edit.psrp.winrm_https"), QStringLiteral("winrm_https"));
	m_psrp->addItem(rjText(m_backend, "edit.psrp.winrm_http"), QStringLiteral("winrm_http"));
	m_psrp->addItem(rjText(m_backend, "edit.psrp.ssh"), QStringLiteral("ssh"));
	m_psrpAuth = new QComboBox(w);
	// Negotiate (NTLM) zuerst: Das ist die Vorgabe und die einzige Wahl für lokale Konten ohne Domäne.
	m_psrpAuth->addItem(QStringLiteral("NEGOTIATE (NTLM)"), QStringLiteral("ntlm"));
	m_psrpAuth->addItem(QStringLiteral("KERBEROS"), QStringLiteral("kerberos"));
	m_psrpAuth->addItem(QStringLiteral("BASIC"), QStringLiteral("basic"));
	m_psrpPort = new QLineEdit(w);
	m_psrpVerify = new QCheckBox(rjText(m_backend, "edit.psrp.verify"), w);
	m_psrpVerify->setChecked(true);
	const QJsonValue pt = m_data.value(QStringLiteral("psrp_transport"));
	if (pt.isObject())
	{
		const QJsonObject t = pt.toObject();
		const QString type = t.value(QStringLiteral("type")).toString();
		if (type == QLatin1String("ssh") || type == QLatin1String("auto"))
			m_psrp->setCurrentIndex(m_psrp->findData(type));
		else
		{
			m_psrp->setCurrentIndex(m_psrp->findData(t.value(QStringLiteral("https")).toBool(true) ? QStringLiteral("winrm_https") : QStringLiteral("winrm_http")));
			m_psrpAuth->setCurrentIndex(qMax(0, m_psrpAuth->findData(t.value(QStringLiteral("auth")).toString())));
			m_psrpVerify->setChecked(t.value(QStringLiteral("verify_certificate")).toBool(true));
		}
		if (t.value(QStringLiteral("port")).isDouble())
			m_psrpPort->setText(QString::number(t.value(QStringLiteral("port")).toInt()));
	}
	for (QWidget* x : { static_cast<QWidget*>(m_psrp), static_cast<QWidget*>(m_psrpAuth), static_cast<QWidget*>(m_psrpPort), static_cast<QWidget*>(m_psrpVerify) })
		track(x, QStringLiteral("psrp"));
	auto* psl = new QLabel(rjText(m_backend, "edit.psrp"), w);
	psl->setBuddy(m_psrp);
	f->addRow(psl, m_psrp);
	f->addRow(rjText(m_backend, "edit.psrp.auth"), m_psrpAuth);
	f->addRow(rjText(m_backend, "edit.port"), m_psrpPort);
	f->addRow(QString(), m_psrpVerify);
	{
		// PowerShell-Transport gilt für PowerShell- und Hyper-V-Ziele sowie als vererbbare Einstellung an Ordnern.
		const QString pn = target ? m_data.value(QStringLiteral("protocol")).toString() : QString();
		const bool showPs = !target || pn == QLatin1String("psrp") || pn == QLatin1String("hyperv");
		for (QWidget* x : { static_cast<QWidget*>(m_psrp), static_cast<QWidget*>(m_psrpAuth), static_cast<QWidget*>(m_psrpPort), static_cast<QWidget*>(m_psrpVerify) })
			f->setRowVisible(x, showPs);
	}
	// SNMP-Gerät: Feld entfernt (Geräte lassen sich im Kern nicht anlegen).
	if (!target)
	{
		auto* a1 = new QPushButton(rjText(m_backend, "edit.apply") + QStringLiteral(" (") + rjText(m_backend, "edit.psrp") + QLatin1Char(')'), w);
		connect(a1, &QPushButton::clicked, this, [this] { applyToChildren(QStringLiteral("psrp_transport"), rjText(m_backend, "edit.psrp")); });
		f->addRow(QString(), a1);
	}
	return w;
}

QWidget* PropertiesTab::pageCredentials()
{
	auto* w = new QWidget;
	auto* v = new QVBoxLayout(w);
	const QJsonObject c = m_data.value(QStringLiteral("credential")).toObject();
	const bool unlocked = m_data.value(QStringLiteral("unlocked")).toBool();
	m_credMode = new QButtonGroup(w);
	// „Vorhandener Datensatz“ nur noch für Objekte, die ihn schon nutzen; neu gibt es dafür Anmeldeobjekte.
	const bool legacyEntry = c.value(QStringLiteral("mode")).toString() == QLatin1String("entry");
	const char* modes[][2] = { { "inherit", "edit.cred.inherit" }, { "none", "edit.cred.none" }, { "login", "edit.cred.login" },
		                       { "direct", "edit.cred.direct" },   { "entry", "edit.cred.entry" }, { "named", "edit.cred.named" } };
	int id = 0;
	for (auto& m : modes)
	{
		if (!legacyEntry && QLatin1String(m[0]) == QLatin1String("entry"))
			continue;
		auto* r = new QRadioButton(rjText(m_backend, m[1]), w);
		r->setProperty("mode", QString::fromLatin1(m[0]));
		r->setObjectName(QStringLiteral("cred_") + QString::fromLatin1(m[0]));
		m_credMode->addButton(r, id++);
		v->addWidget(r);
		track(r, QStringLiteral("credential"));
		const QString mode = QString::fromLatin1(m[0]);
		if (mode == QLatin1String("login"))
		{
			m_loginBox = new QWidget(w);
			auto* f = new QFormLayout(m_loginBox);
			f->setContentsMargins(24, 0, 0, 0);
			auto* row = new QHBoxLayout;
			m_login = new QComboBox(m_loginBox);
			m_login->setObjectName(QStringLiteral("loginCombo"));
			rjui::searchable(m_login);
			for (const QJsonValue& e : c.value(QStringLiteral("logins")).toArray())
			{
				const QJsonObject o = e.toObject();
				const QString path = o.value(QStringLiteral("path")).toString();
				const QString user = o.value(QStringLiteral("username")).toString();
				m_login->addItem(o.value(QStringLiteral("name")).toString() + (user.isEmpty() ? QString() : QStringLiteral(" – ") + user) +
				                     (path.isEmpty() ? QString() : QStringLiteral("  (") + path + QLatin1Char(')')),
				                 o.value(QStringLiteral("id")).toString());
			}
			if (c.contains(QStringLiteral("login")))
				m_login->setCurrentIndex(qMax(0, m_login->findData(c.value(QStringLiteral("login")).toString())));
			track(m_login, QStringLiteral("credential"));
			row->addWidget(m_login, 1);
			auto* create = new QPushButton(rjText(m_backend, "login.new"), m_loginBox);
			connect(create, &QPushButton::clicked, this, [this] { emit openLogin(QString(), m_data.value(QStringLiteral("folder_for_new")).toString()); });
			row->addWidget(create);
			auto* ll = new QLabel(rjText(m_backend, "edit.cred.login.label"), m_loginBox);
			ll->setBuddy(m_login);
			f->addRow(ll, row);
			m_loginHint = new QLabel(rjText(m_backend, "edit.cred.login.none"), m_loginBox);
			m_loginHint->setWordWrap(true);
			f->addRow(QString(), m_loginHint);
			m_loginHint->setVisible(m_login->count() == 0);
			v->addWidget(m_loginBox);
		}
		else if (mode == QLatin1String("direct"))
		{
			m_directBox = new QWidget(w);
			auto* f = new QFormLayout(m_directBox);
			f->setContentsMargins(24, 0, 0, 0);
			m_user = new QLineEdit(c.value(QStringLiteral("username")).toString(), m_directBox);
			m_password = new QLineEdit(m_directBox);
			m_password->setEchoMode(QLineEdit::Password);
			m_password->setPlaceholderText(c.value(QStringLiteral("mode")).toString() == QLatin1String("direct") ? rjText(m_backend, "edit.cred.password.keep") : QString());
			m_password->setObjectName(QStringLiteral("passwordField"));
			m_pwWarn = errorLabel(m_directBox);
			// Kennwort wird nur geprüft und gemeldet, nie verändert.
			connect(m_password, &QLineEdit::textEdited, this, [this](const QString& t) {
				const QJsonObject r = parse(edit({ { QStringLiteral("op"), QStringLiteral("check_text") }, { QStringLiteral("text"), t } }));
				setWarn(m_pwWarn, r.value(QStringLiteral("issues")).toInt() > 0 ? rjText(m_backend, "edit.charset.warn.password") : QString());
			});
			track(m_user, QStringLiteral("credential"));
			track(m_password, QStringLiteral("credential"));
			auto* ul = new QLabel(rjText(m_backend, "edit.cred.username"), m_directBox);
			ul->setBuddy(m_user);
			auto* pl = new QLabel(rjText(m_backend, "edit.cred.password"), m_directBox);
			pl->setBuddy(m_password);
			f->addRow(ul, m_user);
			f->addRow(pl, m_password);
			f->addRow(QString(), m_pwWarn);
			v->addWidget(m_directBox);
		}
		else if (mode == QLatin1String("entry"))
		{
			m_entryBox = new QWidget(w);
			auto* f = new QFormLayout(m_entryBox);
			f->setContentsMargins(24, 0, 0, 0);
			m_entry = new QComboBox(m_entryBox);
			m_entry->setObjectName(QStringLiteral("entryCombo"));
			for (const QJsonValue& e : c.value(QStringLiteral("entries")).toArray())
			{
				const QJsonObject o = e.toObject();
				const QString group = o.value(QStringLiteral("group")).toString();
				m_entry->addItem(o.value(QStringLiteral("title")).toString() + (group.isEmpty() ? QString() : QStringLiteral("  (") + group + QLatin1Char(')')),
				                 o.value(QStringLiteral("uuid")).toString());
			}
			if (c.contains(QStringLiteral("entry")))
				m_entry->setCurrentIndex(qMax(0, m_entry->findData(c.value(QStringLiteral("entry")).toString())));
			track(m_entry, QStringLiteral("credential"));
			auto* el = new QLabel(rjText(m_backend, "edit.cred.entry.label"), m_entryBox);
			el->setBuddy(m_entry);
			f->addRow(el, m_entry);
			v->addWidget(m_entryBox);
		}
		else if (mode == QLatin1String("named"))
		{
			m_namedBox = new QWidget(w);
			auto* f = new QFormLayout(m_namedBox);
			f->setContentsMargins(24, 0, 0, 0);
			m_named = new QComboBox(m_namedBox);
			m_named->setEditable(true);
			for (const QJsonValue& n : c.value(QStringLiteral("names")).toArray())
				m_named->addItem(n.toString(), n.toString());
			m_named->setCurrentText(c.value(QStringLiteral("mode")).toString() == QLatin1String("named") ? c.value(QStringLiteral("name")).toString() : QString());
			track(m_named, QStringLiteral("credential"));
			auto* nl = new QLabel(rjText(m_backend, "edit.cred.named.label"), m_namedBox);
			nl->setBuddy(m_named);
			f->addRow(nl, m_named);
			v->addWidget(m_namedBox);
		}
	}
	const QString mode = c.value(QStringLiteral("mode")).toString(QStringLiteral("inherit"));
	for (auto* b : m_credMode->buttons())
		if (b->property("mode").toString() == mode)
			b->setChecked(true);
	connect(m_credMode, &QButtonGroup::idToggled, this, [this](int, bool on) {
		if (on)
			updateCredentialMode();
	});
	if (!unlocked)
	{
		auto* l = new QLabel(rjText(m_backend, "edit.cred.locked"), w);
		l->setWordWrap(true);
		v->addWidget(l);
		for (auto* b : m_credMode->buttons())
			if (b->property("mode") == QStringLiteral("direct") || b->property("mode") == QStringLiteral("entry") || b->property("mode") == QStringLiteral("login"))
				b->setEnabled(false);
	}
	// Woher der wirksame Wert kommt.
	const QJsonObject e = c.value(QStringLiteral("effective")).toObject();
	const QString st = e.value(QStringLiteral("state")).toString();
	QString eff;
	if (st == QLatin1String("found"))
		eff = rjText(m_backend, "edit.cred.effective.found").arg(e.value(QStringLiteral("title")).toString(), e.value(QStringLiteral("name")).toString(), e.value(QStringLiteral("origin")).toString());
	else if (st == QLatin1String("none"))
		eff = rjText(m_backend, "edit.cred.effective.none");
	else if (st == QLatin1String("ambiguous"))
	{
		QStringList names;
		for (const QJsonValue& n : e.value(QStringLiteral("names")).toArray())
			names << n.toString();
		eff = rjText(m_backend, "edit.cred.effective.ambiguous").arg(names.join(QStringLiteral(", ")));
	}
	else
		eff = rjText(m_backend, "edit.cred.effective.missing").arg(e.value(QStringLiteral("name")).toString(QStringLiteral("default")));
	m_credEffective = new QLabel(rjText(m_backend, "edit.cred.effective").arg(eff), w);
	m_credEffective->setObjectName(QStringLiteral("credEffective"));
	m_credEffective->setWordWrap(true);
	m_credEffective->setTextInteractionFlags(Qt::TextSelectableByMouse | Qt::TextSelectableByKeyboard);
	v->addWidget(m_credEffective);
	auto* reset = new QPushButton(rjText(m_backend, "edit.cred.reset"), w);
	connect(reset, &QPushButton::clicked, this, [this] { m_credMode->button(0)->setChecked(true); });
	auto* row = new QHBoxLayout;
	row->addWidget(reset);
	if (m_data.value(QStringLiteral("kind")).toString() != QLatin1String("target"))
	{
		auto* a = new QPushButton(rjText(m_backend, "edit.apply"), w);
		connect(a, &QPushButton::clicked, this, [this] { applyToChildren(QStringLiteral("credentials"), rjText(m_backend, "edit.cat.credentials")); });
		row->addWidget(a);
	}
	row->addStretch(1);
	v->addLayout(row);
	m_errors.insert(QStringLiteral("credential"), errorLabel(w));
	v->addWidget(m_errors.value(QStringLiteral("credential")));
	v->addStretch(1);
	return w;
}

void PropertiesTab::refreshLogins()
{
	if (!m_login)
		return;
	const QJsonObject r = parse(edit({ { QStringLiteral("op"), QStringLiteral("logins") } }));
	if (!r.contains(QStringLiteral("logins")))
		return;
	const QString current = m_login->currentData().toString();
	const QSignalBlocker block(m_login); // Auffrischen ist keine Änderung des Nutzers
	m_login->clear();
	for (const QJsonValue& e : r.value(QStringLiteral("logins")).toArray())
	{
		const QJsonObject o = e.toObject();
		const QString path = o.value(QStringLiteral("path")).toString();
		const QString user = o.value(QStringLiteral("username")).toString();
		m_login->addItem(o.value(QStringLiteral("name")).toString() + (user.isEmpty() ? QString() : QStringLiteral(" – ") + user) +
		                     (path.isEmpty() ? QString() : QStringLiteral("  (") + path + QLatin1Char(')')),
		                 o.value(QStringLiteral("id")).toString());
	}
	m_login->setCurrentIndex(qMax(0, m_login->findData(current)));
	if (m_loginHint)
		m_loginHint->setVisible(m_login->count() == 0);
}

void PropertiesTab::updateCredentialMode()
{
	if (!m_credMode)
		return;
	const QString mode = m_credMode->checkedButton() ? m_credMode->checkedButton()->property("mode").toString() : QString();
	m_directBox->setEnabled(mode == QLatin1String("direct"));
	m_user->setEnabled(mode == QLatin1String("direct"));
	m_password->setEnabled(mode == QLatin1String("direct"));
	if (m_entryBox)
		m_entryBox->setEnabled(mode == QLatin1String("entry"));
	if (m_loginBox)
		m_loginBox->setEnabled(mode == QLatin1String("login"));
	m_namedBox->setEnabled(mode == QLatin1String("named"));
}

QWidget* PropertiesTab::pageTunnel()
{
	auto* w = new QWidget;
	auto* f = new QFormLayout(w);
	m_tunnel = new QComboBox(w);
	m_tunnel->addItem(rjText(m_backend, "edit.inherit"), QStringLiteral("inherit"));
	m_tunnel->addItem(rjText(m_backend, "edit.none"), QStringLiteral("none"));
	for (const QJsonValue& t : m_data.value(QStringLiteral("tunnels")).toArray())
		m_tunnel->addItem(t.toObject().value(QStringLiteral("name")).toString(), t.toObject().value(QStringLiteral("id")).toString());
	m_tunnel->setCurrentIndex(qMax(0, m_tunnel->findData(m_data.value(QStringLiteral("tunnel")).toString())));
	track(m_tunnel, QStringLiteral("tunnel"));
	auto* l = new QLabel(rjText(m_backend, "edit.tunnel"), w);
	l->setBuddy(m_tunnel);
	f->addRow(l, m_tunnel);
	if (m_data.contains(QStringLiteral("tunnel_effective")))
		f->addRow(QString(), new QLabel(rjText(m_backend, "edit.effective").arg(m_data.value(QStringLiteral("tunnel_effective")).toString()), w));
	if (m_data.value(QStringLiteral("kind")).toString() != QLatin1String("target"))
	{
		auto* a = new QPushButton(rjText(m_backend, "edit.apply"), w);
		connect(a, &QPushButton::clicked, this, [this] { applyToChildren(QStringLiteral("tunnel"), rjText(m_backend, "edit.cat.tunnel")); });
		f->addRow(QString(), a);
	}
	return w;
}

QWidget* PropertiesTab::pageTasks()
{
	auto* w = new QWidget;
	auto* v = new QVBoxLayout(w);
	v->addWidget(new QLabel(rjText(m_backend, "edit.tasks.hint"), w));
	m_taskList = new QListWidget(w);
	m_taskList->setAccessibleName(rjText(m_backend, "edit.cat.tasks"));
	auto addItems = [&](const char* key, const QString& kind) {
		for (const QJsonValue& x : m_data.value(QString::fromLatin1(key)).toArray())
		{
			const QJsonObject o = x.toObject();
			auto* it = new QListWidgetItem((kind == QLatin1String("task") ? S("Aufgabe: ") : S("Makro: ")) + o.value(QStringLiteral("name")).toString(), m_taskList);
			it->setFlags(it->flags() | Qt::ItemIsUserCheckable);
			it->setCheckState(o.value(QStringLiteral("linked")).toBool() ? Qt::Checked : Qt::Unchecked);
			it->setData(Qt::UserRole, o.value(QStringLiteral("id")).toString());
			it->setData(Qt::UserRole + 1, kind);
			it->setData(Qt::UserRole + 2, o);
		}
	};
	addItems("tasks", QStringLiteral("task"));
	addItems("macros", QStringLiteral("macro"));
	connect(m_taskList, &QListWidget::itemChanged, this, [this] { markDirty(QStringLiteral("tasks"), m_taskList); });
	v->addWidget(m_taskList, 1);
	// Weitergabe über Schlagwörter: am Ordner „Makros für enthaltene Ziele“, an Ziel und Ordner „nicht erben“.
	{
		auto* mf = new QFormLayout;
		const bool folder = m_data.value(QStringLiteral("kind")).toString() != QLatin1String("target");
		if (folder)
		{
			QStringList tags;
			for (const QJsonValue& t : m_data.value(QStringLiteral("macro_tags")).toArray())
				tags << t.toString();
			m_macroTags = new QLineEdit(tags.join(QStringLiteral(", ")), w);
			m_macroTags->setPlaceholderText(rjText(m_backend, "edit.macro_tags.ph"));
			m_macroTags->setToolTip(rjText(m_backend, "edit.macro_tags.tip"));
			QStringList all;
			for (const QJsonValue& t : m_data.value(QStringLiteral("macro_all_tags")).toArray())
				all << t.toString();
			auto* comp = new QCompleter(all, m_macroTags);
			comp->setCaseSensitivity(Qt::CaseInsensitive);
			m_macroTags->setCompleter(comp);
			track(m_macroTags, QStringLiteral("macro_tags"));
			mf->addRow(rjText(m_backend, "edit.macro_tags"), m_macroTags);
		}
		m_macroTagsOff = new QCheckBox(rjText(m_backend, "edit.macro_tags_off"), w);
		m_macroTagsOff->setChecked(m_data.value(QStringLiteral("macro_tags_off")).toBool());
		track(m_macroTagsOff, QStringLiteral("macro_tags_off"));
		mf->addRow(QString(), m_macroTagsOff);
		v->addLayout(mf);
	}
	auto* f = new QFormLayout;
	m_taskName = new QLineEdit(w);
	m_taskKind = new QLineEdit(w);
	m_taskBody = new RjPlainTextEdit(w);
	m_taskBody->setMaximumHeight(120);
	auto* bodyLabel = new QLabel(rjText(m_backend, "edit.tasks.params"), w);
	f->addRow(rjText(m_backend, "edit.tasks.name"), m_taskName);
	f->addRow(rjText(m_backend, "edit.tasks.kind"), m_taskKind);
	f->addRow(bodyLabel, m_taskBody);
	v->addLayout(f);
	auto* apply = new QPushButton(rjText(m_backend, "edit.tasks.apply"), w);
	v->addWidget(apply);
	connect(m_taskList, &QListWidget::currentItemChanged, this, [this, bodyLabel](QListWidgetItem* it) {
		if (!it)
			return;
		const QJsonObject o = it->data(Qt::UserRole + 2).toJsonObject();
		const bool task = it->data(Qt::UserRole + 1).toString() == QLatin1String("task");
		m_taskName->setText(o.value(QStringLiteral("name")).toString());
		m_taskKind->setText(o.value(QStringLiteral("kind")).toString());
		m_taskKind->setEnabled(task);
		bodyLabel->setText(rjText(m_backend, task ? "edit.tasks.params" : "edit.tasks.steps"));
		if (task)
		{
			QStringList lines;
			const QJsonObject p = o.value(QStringLiteral("params")).toObject();
			for (auto i = p.begin(); i != p.end(); ++i)
				lines << i.key() + QLatin1Char('=') + i.value().toString();
			m_taskBody->setPlainText(lines.join(QLatin1Char('\n')));
		}
		else
			m_taskBody->setPlainText(QString::fromUtf8(QJsonDocument(o.value(QStringLiteral("steps")).toArray()).toJson(QJsonDocument::Indented)));
	});
	connect(apply, &QPushButton::clicked, this, [this] {
		QListWidgetItem* it = m_taskList->currentItem();
		if (!it)
			return;
		const bool task = it->data(Qt::UserRole + 1).toString() == QLatin1String("task");
		QJsonObject cmd{ { QStringLiteral("op"), task ? QStringLiteral("update_task") : QStringLiteral("update_macro") },
			             { QStringLiteral("id"), it->data(Qt::UserRole).toString() },
			             { QStringLiteral("name"), m_taskName->text() } };
		if (task)
		{
			cmd.insert(QStringLiteral("kind"), m_taskKind->text());
			QJsonObject params;
			for (const QString& line : m_taskBody->toPlainText().split(QLatin1Char('\n'), Qt::SkipEmptyParts))
			{
				const int eq = line.indexOf(QLatin1Char('='));
				if (eq > 0)
					params.insert(line.left(eq), line.mid(eq + 1));
			}
			cmd.insert(QStringLiteral("params"), params);
		}
		else
			cmd.insert(QStringLiteral("steps"), m_taskBody->toPlainText());
		const QJsonObject r = parse(edit(cmd));
		if (r.contains(QStringLiteral("error")))
			m_status->setText(rjText(m_backend, "edit.error").arg(r.value(QStringLiteral("error")).toString()));
		else
		{
			emit indexChanged();
			reload();
			selectCategory(QStringLiteral("tasks"));
		}
	});
	return w;
}


QWidget* PropertiesTab::pageShares()
{
	auto* w = new QWidget;
	auto* v = new QVBoxLayout(w);
	const QJsonObject o = m_data.value(QStringLiteral("options")).toObject();
	auto* intro = new QLabel(rjText(m_backend, "edit.shares.intro"), w);
	intro->setWordWrap(true);
	v->addWidget(intro);
	m_sharesEnabled = new QCheckBox(rjText(m_backend, "edit.shares.enabled"), w);
	m_sharesEnabled->setChecked(o.value(QStringLiteral("drives_enabled")).toBool());
	connect(m_sharesEnabled, &QCheckBox::toggled, this, [this] { markDirty(QStringLiteral("options"), m_sharesEnabled); });
	v->addWidget(m_sharesEnabled);
	m_shares = new QTableWidget(0, 2, w);
	m_shares->setHorizontalHeaderLabels({ rjText(m_backend, "edit.shares.col.name"), rjText(m_backend, "edit.shares.col.path") });
	m_shares->horizontalHeader()->setStretchLastSection(true);
	m_shares->verticalHeader()->hide();
	m_shares->setSelectionBehavior(QAbstractItemView::SelectRows);
	m_shares->setMinimumHeight(120);
	auto addRow = [this](const QString& name, const QString& path) {
		const int r = m_shares->rowCount();
		m_shares->insertRow(r);
		m_shares->setItem(r, 0, new QTableWidgetItem(name));
		m_shares->setItem(r, 1, new QTableWidgetItem(path));
		return r;
	};
	for (const QJsonValue& d : o.value(QStringLiteral("drives")).toArray())
		addRow(d.toObject().value(QStringLiteral("name")).toString(), d.toObject().value(QStringLiteral("path")).toString());
	connect(m_shares, &QTableWidget::itemChanged, this, [this] {
		if (!m_loading)
			markDirty(QStringLiteral("options"), m_shares);
	});
	v->addWidget(m_shares, 1);
	auto* row = new QHBoxLayout;
	auto* add = new QPushButton(rjText(m_backend, "edit.shares.add"), w);
	auto* del = new QPushButton(rjText(m_backend, "edit.shares.remove"), w);
	auto* choose = new QPushButton(rjText(m_backend, "edit.shares.choose"), w);
	row->addWidget(add);
	row->addWidget(choose);
	row->addWidget(del);
	row->addStretch(1);
	v->addLayout(row);
	connect(add, &QPushButton::clicked, this, [this, addRow] {
		const QString dir = QFileDialog::getExistingDirectory(this, rjText(m_backend, "edit.shares.choose.title"));
		if (dir.isEmpty())
			return;
		QString name = QFileInfo(dir).fileName();
		if (name.isEmpty())
			name = rjText(m_backend, "edit.shares.default.name");
		const int r = addRow(name.left(32), dir);
		m_shares->setCurrentCell(r, 0);
		markDirty(QStringLiteral("options"), m_shares);
	});
	connect(choose, &QPushButton::clicked, this, [this] {
		const int r = m_shares->currentRow();
		if (r < 0)
			return;
		const QString dir = QFileDialog::getExistingDirectory(this, rjText(m_backend, "edit.shares.choose.title"), m_shares->item(r, 1) ? m_shares->item(r, 1)->text() : QString());
		if (!dir.isEmpty())
			m_shares->item(r, 1)->setText(dir);
	});
	connect(del, &QPushButton::clicked, this, [this] {
		const int r = m_shares->currentRow();
		if (r < 0)
			return;
		m_shares->removeRow(r);
		markDirty(QStringLiteral("options"), m_shares);
	});
	m_errors.insert(QStringLiteral("drives"), errorLabel(w));
	v->addWidget(m_errors.value(QStringLiteral("drives")));
	auto* hint = new QLabel(rjText(m_backend, "edit.shares.hint"), w);
	hint->setObjectName(QStringLiteral("rjMuted"));
	hint->setWordWrap(true);
	v->addWidget(hint);
	v->addStretch(1);
	return w;
}

QWidget* PropertiesTab::pageClipboard()
{
	auto* w = new QWidget;
	auto* f = new QFormLayout(w);
	const bool target = m_data.value(QStringLiteral("kind")).toString() == QLatin1String("target");
	const QString proto = m_data.value(QStringLiteral("protocol")).toString();
	const QJsonObject o = m_data.value(QStringLiteral("options")).toObject();
	m_clip = new QComboBox(w);
	if (!target)
		m_clip->addItem(rjText(m_backend, "edit.inherit") + QStringLiteral(" (") +
		                  m_backend->text(QStringLiteral("edit.clip.") + m_data.value(QStringLiteral("clipboard_effective")).toString()) + QLatin1Char(')'),
		                QStringLiteral("inherit"));
	for (const char* c : kClip)
		m_clip->addItem(m_backend->text(QStringLiteral("edit.clip.") + QString::fromLatin1(c)), QString::fromLatin1(c));
	auto* cl = new QLabel(rjText(m_backend, "edit.clip.direction"), w);
	cl->setBuddy(m_clip);
	if (target)
	{
		if (proto == QLatin1String("ssh"))
		{
			delete m_clip;
			delete cl;
			m_clip = nullptr;
			auto* wr = new QCheckBox(rjText(m_backend, "edit.clip.osc52_write"), w);
			wr->setChecked(o.value(QStringLiteral("osc52_write")).toBool(true));
			auto* rd = new QCheckBox(rjText(m_backend, "edit.clip.osc52_read"), w);
			rd->setChecked(o.value(QStringLiteral("osc52_read")).toBool(false));
			track(wr, QStringLiteral("options"));
			track(rd, QStringLiteral("options"));
			m_opts.insert(QStringLiteral("osc52_write"), wr);
			m_opts.insert(QStringLiteral("osc52_read"), rd);
			f->addRow(QString(), wr);
			f->addRow(QString(), rd);
			return w;
		}
		if (o.contains(QStringLiteral("clipboard")) || proto == QLatin1String("rdp") || proto == QLatin1String("vnc") || proto == QLatin1String("hyperv"))
		{
			m_clip->setCurrentIndex(qMax(0, m_clip->findData(o.value(QStringLiteral("clipboard")).toString(QStringLiteral("both")))));
			track(m_clip, QStringLiteral("options"));
			f->addRow(cl, m_clip);
			if (proto == QLatin1String("rdp") || proto == QLatin1String("hyperv"))
			{
				const QJsonValue lim = o.value(QStringLiteral("clipboard_limit"));
				auto* e = new QLineEdit(lim.isDouble() ? QString::number(lim.toInteger()) : QString(), w);
				e->setProperty("numeric", true);
				track(e, QStringLiteral("options"));
				m_opts.insert(QStringLiteral("clipboard_limit"), e);
				f->addRow(rjText(m_backend, "edit.clip.limit"), e);
				m_errors.insert(QStringLiteral("clipboard_limit"), errorLabel(w));
				f->addRow(QString(), m_errors.value(QStringLiteral("clipboard_limit")));
			}
			if (proto == QLatin1String("rdp"))
			{
				// Dateien über die Zwischenablage: eigene Richtung (Vorgabe aus), eigenes Limit, Ablageordner.
				auto* head = new QLabel(rjText(m_backend, "edit.clip.files.head"), w);
				QFont hf = head->font();
				hf.setBold(true);
				head->setFont(hf);
				f->addRow(head);
				auto* fc = new QComboBox(w);
				for (const char* c : kClip)
					fc->addItem(m_backend->text(QStringLiteral("edit.clip.") + QString::fromLatin1(c)), QString::fromLatin1(c));
				fc->setCurrentIndex(qMax(0, fc->findData(o.value(QStringLiteral("clipboard_files")).toString(QStringLiteral("off")))));
				track(fc, QStringLiteral("options"));
				m_opts.insert(QStringLiteral("clipboard_files"), fc);
				f->addRow(rjText(m_backend, "edit.clip.files.direction"), fc);
				// Limit als Auswahl in MiB; gespeichert werden Bytes über ein verborgenes Zahlenfeld.
				auto* flim = new QComboBox(w);
				const qint64 cur = o.value(QStringLiteral("clipboard_files_limit")).toInteger(16 * 1024 * 1024);
				for (const int mib : { 16, 64, 256 })
					flim->addItem(QStringLiteral("%1 MiB").arg(mib), qint64(mib) * 1024 * 1024);
				if (flim->findData(cur) < 0)
					flim->addItem(QStringLiteral("%1 MiB").arg(QString::number(cur / (1024.0 * 1024.0), 'f', 1)), cur);
				flim->setCurrentIndex(flim->findData(cur));
				auto* flimEdit = new QLineEdit(QString::number(cur), w);
				flimEdit->setProperty("numeric", true);
				flimEdit->hide();
				track(flimEdit, QStringLiteral("options"));
				m_opts.insert(QStringLiteral("clipboard_files_limit"), flimEdit);
				f->addRow(rjText(m_backend, "edit.clip.files.limit"), flim);
				auto* hint = new QLabel(w);
				hint->setObjectName(QStringLiteral("rjMuted"));
				hint->setWordWrap(true);
				auto setHint = [this, hint, flim] { hint->setText(rjText(m_backend, "edit.clip.files.hint").arg(flim->currentData().toLongLong() / (1024 * 1024))); };
				setHint();
				connect(flim, &QComboBox::currentIndexChanged, this, [this, flim, flimEdit, setHint] {
					flimEdit->setText(QString::number(flim->currentData().toLongLong()));
					markDirty(QStringLiteral("options"), flimEdit);
					setHint();
				});
				f->addRow(QString(), hint);
				auto* dirRow = new QWidget(w);
				auto* dl = new QHBoxLayout(dirRow);
				dl->setContentsMargins(0, 0, 0, 0);
				auto* dirEdit = new QLineEdit(o.value(QStringLiteral("clipboard_files_dir")).toString(), dirRow);
				dirEdit->setPlaceholderText(rjText(m_backend, "edit.clip.files.dir.ph"));
				track(dirEdit, QStringLiteral("options"));
				m_opts.insert(QStringLiteral("clipboard_files_dir"), dirEdit);
				auto* choose = new QPushButton(rjText(m_backend, "edit.clip.files.choose"), dirRow);
				connect(choose, &QPushButton::clicked, this, [this, dirEdit] {
					const QString d = QFileDialog::getExistingDirectory(this, rjText(m_backend, "edit.clip.files.dir"), dirEdit->text());
					if (!d.isEmpty())
					{
						dirEdit->setText(d);
						markDirty(QStringLiteral("options"), dirEdit);
					}
				});
				dl->addWidget(dirEdit, 1);
				dl->addWidget(choose);
				f->addRow(rjText(m_backend, "edit.clip.files.dir"), dirRow);
			}
		}
		else
		{
			delete m_clip;
			delete cl;
			m_clip = nullptr;
			f->addRow(new QLabel(QStringLiteral("–"), w));
		}
		return w;
	}
	m_clip->setCurrentIndex(qMax(0, m_clip->findData(m_data.value(QStringLiteral("clipboard")).toString())));
	track(m_clip, QStringLiteral("clipboard"));
	f->addRow(cl, m_clip);
	auto* a = new QPushButton(rjText(m_backend, "edit.apply"), w);
	connect(a, &QPushButton::clicked, this, [this] { applyToChildren(QStringLiteral("clipboard"), rjText(m_backend, "edit.cat.clipboard")); });
	f->addRow(QString(), a);
	return w;
}

QWidget* PropertiesTab::pageOrganisation()
{
	auto* w = new QWidget;
	auto* v = new QVBoxLayout(w);
	auto* nl = new QLabel(rjText(m_backend, "edit.notes"), w);
	m_notes = new RjPlainTextEdit(m_data.value(QStringLiteral("notes")).toString(), w);
	m_notes->setTabChangesFocus(true);
	nl->setBuddy(m_notes);
	track(m_notes, QStringLiteral("notes"));
	v->addWidget(nl);
	v->addWidget(m_notes, 1);
	v->addWidget(new QLabel(rjText(m_backend, "edit.fields"), w));
	m_fields = new QTableWidget(0, 2, w);
	m_fields->setHorizontalHeaderLabels({ rjText(m_backend, "edit.fields.name"), rjText(m_backend, "edit.fields.value") });
	m_fields->horizontalHeader()->setStretchLastSection(true);
	m_fields->setTabKeyNavigation(false);
	const QJsonObject fields = m_data.value(QStringLiteral("fields")).toObject();
	for (auto i = fields.begin(); i != fields.end(); ++i)
	{
		const int r = m_fields->rowCount();
		m_fields->insertRow(r);
		m_fields->setItem(r, 0, new QTableWidgetItem(i.key()));
		m_fields->setItem(r, 1, new QTableWidgetItem(i.value().toString()));
	}
	track(m_fields, QStringLiteral("fields"));
	v->addWidget(m_fields, 1);
	auto* row = new QHBoxLayout;
	auto* add = new QPushButton(rjText(m_backend, "edit.fields.add"), w);
	auto* rem = new QPushButton(rjText(m_backend, "edit.fields.remove"), w);
	connect(add, &QPushButton::clicked, this, [this] {
		const int r = m_fields->rowCount();
		m_fields->insertRow(r);
		m_fields->setItem(r, 0, new QTableWidgetItem);
		m_fields->setItem(r, 1, new QTableWidgetItem);
		m_fields->setCurrentCell(r, 0);
		m_fields->editItem(m_fields->item(r, 0));
		markDirty(QStringLiteral("fields"), m_fields);
	});
	connect(rem, &QPushButton::clicked, this, [this] {
		if (m_fields->currentRow() >= 0)
		{
			m_fields->removeRow(m_fields->currentRow());
			markDirty(QStringLiteral("fields"), m_fields);
		}
	});
	row->addWidget(add);
	row->addWidget(rem);
	row->addStretch(1);
	v->addLayout(row);
	return w;
}

QWidget* PropertiesTab::pageParent()
{
	auto* w = new QWidget;
	auto* f = new QFormLayout(w);
	m_parent = new QComboBox(w);
	for (const QJsonValue& x : m_data.value(QStringLiteral("folders")).toArray())
		m_parent->addItem(x.toObject().value(QStringLiteral("path")).toString(), x.toObject().value(QStringLiteral("id")).toString());
	m_parent->setCurrentIndex(qMax(0, m_parent->findData(m_data.value(QStringLiteral("parent")).toString())));
	track(m_parent, QStringLiteral("parent"));
	auto* l = new QLabel(rjText(m_backend, "edit.parent"), w);
	l->setBuddy(m_parent);
	f->addRow(l, m_parent);
	return w;
}

QJsonObject PropertiesTab::collect() const
{
	QJsonObject f;
	const bool target = m_data.value(QStringLiteral("kind")).toString() == QLatin1String("target");
	if (m_dirty.contains(QStringLiteral("name")))
		f.insert(QStringLiteral("name"), m_name->text());
	if (m_dirty.contains(QStringLiteral("description")))
		f.insert(QStringLiteral("description"), m_desc->text());
	if (m_macroTags && m_dirty.contains(QStringLiteral("macro_tags")))
		f.insert(QStringLiteral("macro_tags"), m_macroTags->text());
	if (m_macroTagsOff && m_dirty.contains(QStringLiteral("macro_tags_off")))
		f.insert(QStringLiteral("macro_tags_off"), m_macroTagsOff->isChecked());
	for (RjEditorPart* p : m_parts)
		p->save(f);
	if (m_ways && m_dirty.contains(QStringLiteral("ways")))
	{
		f.insert(QStringLiteral("ways"), m_ways->ways());
		f.insert(QStringLiteral("open_with"), m_ways->openWith());
	}
	if (m_inventory && m_dirty.contains(QStringLiteral("inventory")))
		f.insert(QStringLiteral("inventory"), m_inventory->currentData().toString());
	if (m_noOverview && m_dirty.contains(QStringLiteral("no_overview")))
		f.insert(QStringLiteral("no_overview"), m_noOverview->isChecked());
	if (m_iconBtn && m_dirty.contains(QStringLiteral("icon")))
		f.insert(QStringLiteral("icon"), m_iconSpec);
	if (m_iconColor && m_dirty.contains(QStringLiteral("icon_color")))
		f.insert(QStringLiteral("icon_color"), m_iconColor->currentData().toString());
	if (m_iconInherit && m_dirty.contains(QStringLiteral("icon_inherit")))
		f.insert(QStringLiteral("icon_inherit"), m_iconInherit->isChecked());
	if (m_liveGuests && m_dirty.contains(QStringLiteral("live_guests")))
		f.insert(QStringLiteral("live_guests"), m_liveGuests->currentData().toString());
	if (target && m_dirty.contains(QStringLiteral("host")))
		f.insert(QStringLiteral("host"), m_host->text());
	if (target && m_dirty.contains(QStringLiteral("port")))
		f.insert(QStringLiteral("port"), m_port->text().isEmpty() ? QJsonValue() : QJsonValue(m_port->text()));
	if (target && m_dirty.contains(QStringLiteral("options")))
	{
		// Unbekannte Optionen bleiben erhalten.
		QJsonObject o = m_data.value(QStringLiteral("options")).toObject();
		for (auto i = m_opts.begin(); i != m_opts.end(); ++i)
		{
			if (auto* e = qobject_cast<QLineEdit*>(i.value()))
			{
				if (e->text().isEmpty())
					o.remove(i.key());
				else if (e->property("numeric").toBool())
				{
					bool ok = false;
					const qint64 n = e->text().toLongLong(&ok);
					o.insert(i.key(), ok ? QJsonValue(n) : QJsonValue(e->text()));
				}
				else
					o.insert(i.key(), e->text());
			}
			else if (auto* c = qobject_cast<QCheckBox*>(i.value()))
				o.insert(i.key(), c->isChecked());
			else if (auto* cb = qobject_cast<QComboBox*>(i.value()))
			{
				const QString v = cb->currentData().toString();
				if (v == QLatin1String("auto"))
					o.remove(i.key());
				else
					o.insert(i.key(), v);
			}
		}
		if (m_akScript)
		{
			QJsonObject ak = o.value(QStringLiteral("auto_keys")).toObject();
			ak.insert(QStringLiteral("enabled"), m_akEnabled->isChecked());
			ak.insert(QStringLiteral("script"), m_akScript->toPlainText());
			ak.insert(QStringLiteral("trigger"), m_akTrigger->currentData().toString());
			ak.insert(QStringLiteral("wait_ms"), m_akWait->text().trimmed().toLongLong());
			ak.insert(QStringLiteral("max_ms"), m_akMax->text().trimmed().toLongLong());
			ak.insert(QStringLiteral("on_reconnect"), m_akReconnect->currentData().toString());
			// Nichts anlegen, solange die Tastenfolge aus und leer ist.
			if (!m_akEnabled->isChecked() && m_akScript->toPlainText().trimmed().isEmpty())
				o.remove(QStringLiteral("auto_keys"));
			else
				o.insert(QStringLiteral("auto_keys"), ak);
		}
		if (m_clip)
			o.insert(QStringLiteral("clipboard"), m_clip->currentData().toString());
		if (m_shares)
		{
			// Ordnerfreigaben: Schalter und Liste; leere Zeilen entfallen, die Liste bleibt auch ausgeschaltet.
			QJsonArray ds;
			for (int r = 0; r < m_shares->rowCount(); ++r)
			{
				const QString name = m_shares->item(r, 0) ? m_shares->item(r, 0)->text().trimmed() : QString();
				const QString path = m_shares->item(r, 1) ? m_shares->item(r, 1)->text().trimmed() : QString();
				if (name.isEmpty() && path.isEmpty())
					continue;
				ds.append(QJsonObject{ { QStringLiteral("name"), name }, { QStringLiteral("path"), path } });
			}
			if (ds.isEmpty())
				o.remove(QStringLiteral("drives"));
			else
				o.insert(QStringLiteral("drives"), ds);
			if (m_sharesEnabled->isChecked() && !ds.isEmpty())
				o.insert(QStringLiteral("drives_enabled"), true);
			else
				o.remove(QStringLiteral("drives_enabled"));
		}
		f.insert(QStringLiteral("options"), o);
	}
	if (!target && m_clip && m_dirty.contains(QStringLiteral("clipboard")))
		f.insert(QStringLiteral("clipboard"), m_clip->currentData().toString());
	if (m_dirty.contains(QStringLiteral("tunnel")) && m_tunnel)
		f.insert(QStringLiteral("tunnel"), m_tunnel->currentData().toString());
	if (m_dirty.contains(QStringLiteral("snmp")) && m_snmp)
		f.insert(QStringLiteral("snmp"), m_snmp->currentData().toString());
	if (m_dirty.contains(QStringLiteral("psrp")))
	{
		const QString p = m_psrp->currentData().toString();
		if (p == QLatin1String("inherit"))
			f.insert(QStringLiteral("psrp_transport"), QStringLiteral("inherit"));
		else
		{
			QJsonObject t;
			if (p == QLatin1String("ssh") || p == QLatin1String("auto"))
				t.insert(QStringLiteral("type"), p);
			else
			{
				t.insert(QStringLiteral("type"), QStringLiteral("winrm"));
				t.insert(QStringLiteral("https"), p == QLatin1String("winrm_https"));
				t.insert(QStringLiteral("auth"), m_psrpAuth->currentData().toString());
				t.insert(QStringLiteral("verify_certificate"), m_psrpVerify->isChecked());
			}
			bool ok = false;
			const int port = m_psrpPort->text().toInt(&ok);
			if (ok && p != QLatin1String("auto"))
				t.insert(QStringLiteral("port"), port);
			f.insert(QStringLiteral("psrp_transport"), t);
		}
	}
	if (m_dirty.contains(QStringLiteral("notes")))
		f.insert(QStringLiteral("notes"), m_notes->toPlainText());
	if (m_dirty.contains(QStringLiteral("fields")))
	{
		QJsonObject fields;
		for (int r = 0; r < m_fields->rowCount(); ++r)
			if (m_fields->item(r, 0) && !m_fields->item(r, 0)->text().isEmpty())
				fields.insert(m_fields->item(r, 0)->text(), m_fields->item(r, 1) ? m_fields->item(r, 1)->text() : QString());
		f.insert(QStringLiteral("fields"), fields);
	}
	if (m_dirty.contains(QStringLiteral("tasks")))
	{
		QJsonArray tasks, macros;
		for (int i = 0; i < m_taskList->count(); ++i)
		{
			QListWidgetItem* it = m_taskList->item(i);
			if (it->checkState() != Qt::Checked)
				continue;
			(it->data(Qt::UserRole + 1).toString() == QLatin1String("task") ? tasks : macros).append(it->data(Qt::UserRole).toString());
		}
		f.insert(QStringLiteral("tasks"), tasks);
		f.insert(QStringLiteral("macros"), macros);
	}
	if (m_parent && m_dirty.contains(QStringLiteral("parent")))
		f.insert(QStringLiteral("parent"), m_parent->currentData().toString());
	QJsonObject cmd{ { QStringLiteral("op"), QStringLiteral("update") }, { QStringLiteral("id"), m_id }, { QStringLiteral("fields"), f }, { QStringLiteral("save"), true } };
	if (m_dirty.contains(QStringLiteral("credential")) && m_credMode->checkedButton())
	{
		const QString mode = m_credMode->checkedButton()->property("mode").toString();
		QJsonObject c{ { QStringLiteral("mode"), mode } };
		if (mode == QLatin1String("direct"))
		{
			c.insert(QStringLiteral("username"), m_user->text());
			// Kennwort unverändert (kein Trimmen); leer heißt „unverändert lassen“.
			if (!m_password->text().isEmpty())
				c.insert(QStringLiteral("password"), m_password->text());
		}
		else if (mode == QLatin1String("entry") && m_entry)
			c.insert(QStringLiteral("entry"), m_entry->currentData().toString());
		else if (mode == QLatin1String("login") && m_login)
			c.insert(QStringLiteral("login"), m_login->currentData().toString());
		else if (mode == QLatin1String("named"))
			c.insert(QStringLiteral("name"), m_named->currentText());
		cmd.insert(QStringLiteral("credential"), c);
	}
	if (m_akUser && m_akPass && m_dirty.contains(QStringLiteral("aux")))
	{
		QJsonObject a{ { QStringLiteral("name"), QStringLiteral("Sitzung") }, { QStringLiteral("username"), m_akUser->text() } };
		// Kennwort unverändert (kein Trimmen); leer heißt „unverändert lassen“.
		if (!m_akPass->text().isEmpty())
			a.insert(QStringLiteral("password"), m_akPass->text());
		cmd.insert(QStringLiteral("aux_credential"), a);
	}
	return cmd;
}

void PropertiesTab::showErrors(const QJsonObject& errors)
{
	for (auto* l : std::as_const(m_errors))
		setWarn(l, QString());
	QString first;
	for (auto i = errors.begin(); i != errors.end(); ++i)
	{
		if (auto* l = m_errors.value(i.key(), nullptr))
			setWarn(l, i.value().toString());
		if (first.isEmpty())
			first = i.key();
	}
	if (first == QLatin1String("name"))
		selectCategory(QStringLiteral("general"));
	else if (first == QLatin1String("clipboard_limit"))
		selectCategory(QStringLiteral("clipboard"));
	else if (first == QLatin1String("ways"))
		selectCategory(QStringLiteral("ways"));
	else if (!first.isEmpty())
		selectCategory(QStringLiteral("connection"));
	m_status->setText(rjText(m_backend, "edit.error").arg(errors.value(first).toString()));
}

void PropertiesTab::saveAndClose()
{
	// Ohne Änderungen schließt die Schaltfläche einfach den Tab.
	if (!isDirty())
	{
		emit saveClosed();
		return;
	}
	m_closeAfter = true;
	save();
}

void PropertiesTab::save()
{
	if (!isDirty())
		return;
	// Favorit ist eine eigene Aktion (gilt sofort).
	if (m_dirty.contains(QStringLiteral("favorite")))
		edit({ { QStringLiteral("op"), QStringLiteral("favorite") }, { QStringLiteral("id"), m_id }, { QStringLiteral("on"), m_fav->isChecked() } });
	QJsonObject cmd = collect();
	QString json = QString::fromUtf8(QJsonDocument(cmd).toJson(QJsonDocument::Compact));
	const QString res = m_backend->edit(json);
	// Puffer mit dem Kennwort überschreiben.
	json.fill(QLatin1Char(' '));
	if (m_password)
	{
		QString pw = m_password->text();
		pw.fill(QLatin1Char(' '));
		m_password->clear();
	}
	handleSaveResult(parse(res));
}

void PropertiesTab::handleSaveResult(const QJsonObject& r)
{
	if (r.contains(QStringLiteral("errors")))
	{
		m_closeAfter = false;
		showErrors(r.value(QStringLiteral("errors")).toObject());
		return;
	}
	if (r.contains(QStringLiteral("conflict")))
	{
		const QJsonObject c = r.value(QStringLiteral("conflict")).toObject();
		emit indexChanged();
		m_bar->ask(rjText(m_backend, "bar.conflict").arg(c.value(QStringLiteral("mine")).toInteger()).arg(c.value(QStringLiteral("theirs")).toInteger()),
		           { rjText(m_backend, "bar.conflict.mine"), rjText(m_backend, "bar.conflict.theirs"), rjText(m_backend, "bar.conflict.both") },
		           [this](int i) {
			           if (i < 0)
				           return;
			           const char* choice[] = { "mine", "theirs", "both" };
			           handleSaveResult(parse(edit({ { QStringLiteral("op"), QStringLiteral("save") }, { QStringLiteral("choice"), QString::fromLatin1(choice[i]) } })));
		           }, true);
		return;
	}
	if (r.contains(QStringLiteral("error")))
	{
		m_closeAfter = false;
		m_status->setText(rjText(m_backend, "edit.error").arg(r.value(QStringLiteral("error")).toString()));
		emit indexChanged();
		return;
	}
	reload();
	emit indexChanged();
	const QString msg = r.value(QStringLiteral("notice")).toString(rjText(m_backend, "status.saved"));
	m_status->setText(msg);
	emit status(msg);
	if (m_closeAfter)
	{
		m_closeAfter = false;
		emit saveClosed();
	}
}

void PropertiesTab::applyToChildren(const QString& kind, const QString& label)
{
	if (isDirty())
	{
		m_status->setText(rjText(m_backend, "status.save_first"));
		return;
	}
	const QJsonObject p = parse(edit({ { QStringLiteral("op"), QStringLiteral("apply_preview") }, { QStringLiteral("id"), m_id }, { QStringLiteral("kind"), kind } }));
	const int n = p.value(QStringLiteral("count")).toInt();
	if (n == 0)
	{
		m_bar->ask(rjText(m_backend, "bar.apply.none"), {}, nullptr);
		return;
	}
	m_bar->ask(rjText(m_backend, "bar.apply").arg(label).arg(n), { rjText(m_backend, "bar.apply.button") }, [this, kind](int i) {
		if (i != 0)
			return;
		const QJsonObject r = parse(edit({ { QStringLiteral("op"), QStringLiteral("apply") }, { QStringLiteral("id"), m_id }, { QStringLiteral("kind"), kind } }));
		m_status->setText(r.contains(QStringLiteral("error")) ? r.value(QStringLiteral("error")).toString()
		                                                      : rjText(m_backend, "status.applied").arg(r.value(QStringLiteral("count")).toInt()));
		emit indexChanged();
	}, true);
}

void PropertiesTab::saveTemplate()
{
	const QString proto = m_data.value(QStringLiteral("protocol")).toString().toUpper();
	m_bar->prompt(rjText(m_backend, "bar.template"), m_data.value(QStringLiteral("name")).toString(), [this, proto](const QString& name) {
		m_bar->choose(rjText(m_backend, "bar.template.default").arg(proto) + QLatin1Char('?'),
		              { { S("Nein"), QStringLiteral("0") }, { S("Ja"), QStringLiteral("1") } }, [this, name](const QString& def) {
			              const QJsonObject r = parse(edit({ { QStringLiteral("op"), QStringLiteral("template_save") },
			                                                 { QStringLiteral("id"), m_id },
			                                                 { QStringLiteral("name"), name },
			                                                 { QStringLiteral("default"), def == QLatin1String("1") } }));
			              m_status->setText(r.contains(QStringLiteral("error")) ? r.value(QStringLiteral("error")).toString() : S("Vorlage gespeichert"));
		              }, QString(), nullptr, rjText(m_backend, "popup.title.template"));
	}, rjText(m_backend, "popup.title.template"));
}

void PropertiesTab::wipeSecrets()
{
	if (m_password)
	{
		QString pw = m_password->text();
		pw.fill(QLatin1Char(' '));
		m_password->clear();
	}
	if (m_ways)
		m_ways->wipeSecrets();
}

void PropertiesTab::requestClose(std::function<void()> close)
{
	if (!isDirty())
	{
		close();
		return;
	}
	m_bar->ask(rjText(m_backend, "bar.unsaved").arg(m_data.value(QStringLiteral("name")).toString()),
	           { rjText(m_backend, "bar.save"), rjText(m_backend, "bar.discard") }, [this, close](int i) {
		           if (i == 0)
		           {
			           save();
			           if (!isDirty())
				           close();
		           }
		           else if (i == 1)
			           close();
	           }, true);
}

// ------------------------------------------------------------------ SnmpTab

SnmpTab::SnmpTab(RjBackend* backend, QWidget* parent)
  : QWidget(parent)
  , m_backend(backend)
{
	setProperty("editor", true);
	setObjectName(QStringLiteral("snmpTab"));
	auto* split = new QHBoxLayout(this);
	auto* left = new QVBoxLayout;
	m_list = new QListWidget(this);
	m_list->setAccessibleName(rjText(backend, "snmp.title"));
	auto* add = new QPushButton(rjText(backend, "snmp.new"), this);
	auto* del = new QPushButton(rjText(backend, "snmp.delete"), this);
	left->addWidget(m_list, 1);
	left->addWidget(add);
	left->addWidget(del);
	split->addLayout(left, 1);
	auto* f = new QFormLayout;
	auto line = [&](const char* label, bool secret) {
		auto* e = new QLineEdit(this);
		if (secret)
			e->setEchoMode(QLineEdit::Password);
		auto* l = new QLabel(rjText(backend, label), this);
		l->setBuddy(e);
		f->addRow(l, e);
		return e;
	};
	m_name = line("snmp.name", false);
	m_host = line("edit.host", false);
	m_port = line("edit.port", false);
	m_port->setPlaceholderText(rjText(backend, "edit.port.default").arg(161));
	m_version = new QComboBox(this);
	m_version->addItem(QStringLiteral("v2c"), QStringLiteral("v2c"));
	m_version->addItem(QStringLiteral("v3"), QStringLiteral("v3"));
	f->addRow(rjText(backend, "snmp.version"), m_version);
	m_community = line("snmp.community", true);
	m_user = line("snmp.user", false);
	m_auth = new QComboBox(this);
	for (const char* a : { "sha1", "sha256", "md5" })
		m_auth->addItem(QString::fromLatin1(a).toUpper(), QString::fromLatin1(a));
	f->addRow(rjText(backend, "snmp.auth"), m_auth);
	m_authPw = line("snmp.auth_password", true);
	m_priv = new QComboBox(this);
	m_priv->addItem(QStringLiteral("AES-128"), QStringLiteral("aes128"));
	m_priv->addItem(QStringLiteral("DES"), QStringLiteral("des"));
	m_priv->addItem(rjText(backend, "snmp.priv.none"), QStringLiteral("none"));
	f->addRow(rjText(backend, "snmp.priv"), m_priv);
	m_privPw = line("snmp.priv_password", true);
	m_message = new QLabel(this);
	m_message->setWordWrap(true);
	f->addRow(m_message);
	auto* saveB = new QPushButton(rjText(backend, "edit.save"), this);
	f->addRow(QString(), saveB);
	split->addLayout(f, 2);
	auto updateVersion = [this] {
		const bool v3 = m_version->currentData().toString() == QLatin1String("v3");
		m_community->setEnabled(!v3);
		for (QWidget* w : { static_cast<QWidget*>(m_user), static_cast<QWidget*>(m_auth), static_cast<QWidget*>(m_authPw), static_cast<QWidget*>(m_priv),
		                    static_cast<QWidget*>(m_privPw) })
			w->setEnabled(v3);
		m_privPw->setEnabled(v3 && m_priv->currentData().toString() != QLatin1String("none"));
	};
	connect(m_version, &QComboBox::currentIndexChanged, this, updateVersion);
	connect(m_priv, &QComboBox::currentIndexChanged, this, updateVersion);
	connect(m_list, &QListWidget::currentRowChanged, this, &SnmpTab::showDevice);
	connect(add, &QPushButton::clicked, this, [this] {
		m_list->setCurrentRow(-1);
		showDevice(-1);
		m_name->setFocus();
	});
	connect(del, &QPushButton::clicked, this, [this] {
		if (m_current.isEmpty())
			return;
		edit({ { QStringLiteral("op"), QStringLiteral("snmp_delete") }, { QStringLiteral("id"), m_current } });
		edit({ { QStringLiteral("op"), QStringLiteral("save") } });
		reload();
	});
	connect(saveB, &QPushButton::clicked, this, &SnmpTab::save);
	updateVersion();
	reload();
}

QString SnmpTab::edit(const QJsonObject& cmd)
{
	return m_backend->edit(QString::fromUtf8(QJsonDocument(cmd).toJson(QJsonDocument::Compact)));
}

void SnmpTab::reload()
{
	m_devices = QJsonDocument::fromJson(edit({ { QStringLiteral("op"), QStringLiteral("snmp_list") } }).toUtf8()).array();
	m_list->clear();
	for (const QJsonValue& d : m_devices)
		m_list->addItem(d.toObject().value(QStringLiteral("name")).toString() + QStringLiteral("  (") + d.toObject().value(QStringLiteral("version")).toString() + QLatin1Char(')'));
	int row = -1;
	for (int i = 0; i < m_devices.size(); ++i)
		if (m_devices[i].toObject().value(QStringLiteral("id")).toString() == m_current)
			row = i;
	m_list->setCurrentRow(row);
	showDevice(row);
}

void SnmpTab::showDevice(int row)
{
	const QJsonObject d = row >= 0 && row < m_devices.size() ? m_devices[row].toObject() : QJsonObject();
	m_current = d.value(QStringLiteral("id")).toString();
	m_name->setText(d.value(QStringLiteral("name")).toString());
	m_host->setText(d.value(QStringLiteral("host")).toString());
	m_port->setText(d.value(QStringLiteral("port")).isDouble() ? QString::number(d.value(QStringLiteral("port")).toInt()) : QString());
	m_version->setCurrentIndex(qMax(0, m_version->findData(d.value(QStringLiteral("version")).toString(QStringLiteral("v2c")))));
	m_user->setText(d.value(QStringLiteral("username")).toString());
	m_auth->setCurrentIndex(qMax(0, m_auth->findData(d.value(QStringLiteral("auth_proto")).toString())));
	m_priv->setCurrentIndex(qMax(0, m_priv->findData(d.value(QStringLiteral("priv_proto")).toString())));
	// Kennwörter werden nie angezeigt; leer lassen heißt „unverändert“.
	const QString keep = m_current.isEmpty() ? QString() : rjText(m_backend, "edit.cred.password.keep");
	for (QLineEdit* e : { m_community, m_authPw, m_privPw })
	{
		e->clear();
		e->setPlaceholderText(keep);
	}
	m_message->clear();
}

void SnmpTab::save()
{
	QJsonObject cmd{ { QStringLiteral("op"), QStringLiteral("snmp_save") },
		             { QStringLiteral("name"), m_name->text() },
		             { QStringLiteral("host"), m_host->text() },
		             { QStringLiteral("version"), m_version->currentData().toString() },
		             { QStringLiteral("username"), m_user->text() },
		             { QStringLiteral("auth_proto"), m_auth->currentData().toString() },
		             { QStringLiteral("priv_proto"), m_priv->currentData().toString() } };
	if (!m_current.isEmpty())
		cmd.insert(QStringLiteral("id"), m_current);
	if (!m_port->text().isEmpty())
		cmd.insert(QStringLiteral("port"), m_port->text());
	// Kennwörter unverändert übergeben (kein Trimmen, keine Normalisierung).
	const char* keys[] = { "community", "auth_password", "priv_password" };
	QLineEdit* fields[] = { m_community, m_authPw, m_privPw };
	for (int i = 0; i < 3; ++i)
		if (!fields[i]->text().isEmpty())
			cmd.insert(QString::fromLatin1(keys[i]), fields[i]->text());
	QString json = QString::fromUtf8(QJsonDocument(cmd).toJson(QJsonDocument::Compact));
	const QJsonObject r = parse(m_backend->edit(json));
	json.fill(QLatin1Char(' '));
	wipeSecrets();
	if (r.contains(QStringLiteral("error")))
	{
		m_message->setText(rjText(m_backend, "edit.error").arg(r.value(QStringLiteral("error")).toString()));
		return;
	}
	m_current = r.value(QStringLiteral("id")).toString();
	reload();
	m_message->setText(rjText(m_backend, "status.saved"));
	emit status(rjText(m_backend, "status.saved"));
}

void SnmpTab::wipeSecrets()
{
	for (QLineEdit* e : { m_community, m_authPw, m_privPw })
	{
		QString t = e->text();
		t.fill(QLatin1Char(' '));
		e->clear();
	}
}

// ------------------------------------------------------------ MacroTab

namespace {
QJsonObject macroCall(RjBackend* b, const QJsonObject& o)
{
	return QJsonDocument::fromJson(b->edit(QString::fromUtf8(QJsonDocument(o).toJson(QJsonDocument::Compact))).toUtf8()).object();
}
}

MacroTab::MacroTab(RjBackend* backend, const QString& id, QWidget* parent)
  : QWidget(parent)
  , m_backend(backend)
  , m_id(id)
{
	setObjectName(QStringLiteral("macroTab"));
	auto* v = new QVBoxLayout(this);
	auto* top = new QFormLayout;
	m_name = new QLineEdit(this);
	top->addRow(new QLabel(rjText(backend, "macro.name"), this), m_name);
	// Schlagwörter (Vorschläge aus allen Makros) und „Passt für“ Sitzungs- und Geräteart.
	m_tags = new QLineEdit(this);
	m_tags->setPlaceholderText(rjText(backend, "macro.tags.ph"));
	top->addRow(new QLabel(rjText(backend, "macro.tags"), this), m_tags);
	auto checkRow = [this](const QList<QPair<QString, QString>>& items, QList<QCheckBox*>* out) {
		auto* row = new QWidget(this);
		auto* h = new QHBoxLayout(row);
		h->setContentsMargins(0, 0, 0, 0);
		for (const auto& [key, text] : items)
		{
			auto* c = new QCheckBox(text, row);
			c->setProperty("key", key);
			h->addWidget(c);
			out->append(c);
			connect(c, &QCheckBox::toggled, this, [this] {
				if (!m_loading)
					markDirty();
			});
		}
		h->addStretch(1);
		return row;
	};
	top->addRow(new QLabel(rjText(backend, "macro.fits.sessions"), this), checkRow({ { QStringLiteral("ssh"), QStringLiteral("SSH") }, { QStringLiteral("telnet"), QStringLiteral("Telnet") }, { QStringLiteral("serial"), rjText(backend, "macro.fits.serial") }, { QStringLiteral("vnc"), QStringLiteral("VNC") } }, &m_fitSessions));
	top->addRow(new QLabel(rjText(backend, "macro.fits.devices"), this), checkRow({ { QStringLiteral("server"), rjText(backend, "macro.fits.server") }, { QStringLiteral("switch"), rjText(backend, "macro.fits.switch") }, { QStringLiteral("netz"), rjText(backend, "macro.fits.netz") } }, &m_fitDevices));
	auto* fitsHint = new QLabel(rjText(backend, "macro.fits.hint"), this);
	fitsHint->setObjectName(QStringLiteral("rjMuted"));
	// Umbrechen: einzeilig machte der Hinweis das Hauptfenster rund 1500 px breit (#67).
	fitsHint->setWordWrap(true);
	top->addRow(QString(), fitsHint);
	connect(m_tags, &QLineEdit::textEdited, this, [this] {
		if (!m_loading)
			markDirty();
	});
	v->addLayout(top);
	auto* hint = new QLabel(rjText(backend, "macro.hint"), this);
	hint->setWordWrap(true);
	v->addWidget(hint);
	v->addWidget(new QLabel(rjText(backend, "macro.steps"), this));

	auto* mid = new QHBoxLayout;
	m_table = new QTableWidget(0, 3, this);
	m_table->setHorizontalHeaderLabels({ rjText(backend, "macro.col.nr"), rjText(backend, "macro.col.kind"), rjText(backend, "macro.col.content") });
	m_table->horizontalHeader()->setStretchLastSection(true);
	m_table->verticalHeader()->hide();
	m_table->setSelectionBehavior(QAbstractItemView::SelectRows);
	m_table->setSelectionMode(QAbstractItemView::SingleSelection);
	m_table->setEditTriggers(QAbstractItemView::NoEditTriggers);
	m_table->setMinimumHeight(150);
	mid->addWidget(m_table, 1);
	auto* side = new QVBoxLayout;
	auto* add = new QPushButton(rjText(backend, "macro.add"), this);
	auto* addMenu = new QMenu(add);
	addMenu->addAction(rjText(backend, "macro.add.send"), this, [this] { addStep(QStringLiteral("send")); });
	addMenu->addAction(rjText(backend, "macro.add.wait"), this, [this] { addStep(QStringLiteral("wait")); });
	addMenu->addAction(rjText(backend, "macro.add.pause"), this, [this] { addStep(QStringLiteral("pause")); });
	add->setMenu(addMenu);
	auto* up = new QPushButton(rjText(backend, "macro.up"), this);
	auto* down = new QPushButton(rjText(backend, "macro.down"), this);
	auto* rem = new QPushButton(rjText(backend, "macro.remove"), this);
	side->addWidget(add);
	side->addWidget(up);
	side->addWidget(down);
	side->addWidget(rem);
	side->addStretch(1);
	mid->addLayout(side);
	v->addLayout(mid);

	// Formulare je Schritt
	m_stack = new QStackedWidget(this);
	m_stack->addWidget(new QWidget(this)); // 0: nichts gewählt
	auto* sendPage = new QWidget(this);
	{
		auto* f = new QFormLayout(sendPage);
		m_sendText = new QLineEdit(sendPage);
		m_sendEnter = new QCheckBox(rjText(backend, "macro.send.enter"), sendPage);
		m_sendInsert = new QComboBox(sendPage);
		m_sendInsert->addItem(rjText(backend, "macro.send.insert"), QString());
		m_sendInsert->addItem(rjText(backend, "macro.send.ins.enter"), QStringLiteral("{key:enter}"));
		m_sendInsert->addItem(rjText(backend, "macro.send.ins.tab"), QStringLiteral("{key:tab}"));
		m_sendInsert->addItem(rjText(backend, "macro.send.ins.esc"), QStringLiteral("{key:esc}"));
		m_sendInsert->addItem(rjText(backend, "macro.send.ins.ctrlc"), QStringLiteral("{key:ctrl-c}"));
		m_sendInsert->addItem(rjText(backend, "macro.send.ins.pw"), QStringLiteral("{cred:password}"));
		m_sendInsert->addItem(rjText(backend, "macro.send.ins.user"), QStringLiteral("{cred:username}"));
		f->addRow(new QLabel(rjText(backend, "macro.send.text"), sendPage), m_sendText);
		f->addRow(QString(), m_sendEnter);
		f->addRow(QString(), m_sendInsert);
	}
	m_stack->addWidget(sendPage); // 1
	auto* waitPage = new QWidget(this);
	{
		auto* f = new QFormLayout(waitPage);
		m_waitKind = new QComboBox(waitPage);
		m_waitKind->addItem(rjText(backend, "macro.wait.text"), QStringLiteral("text"));
		m_waitKind->addItem(rjText(backend, "macro.wait.regex"), QStringLiteral("regex"));
		m_waitPattern = new QLineEdit(waitPage);
		m_waitTimeout = new QSpinBox(waitPage);
		m_waitTimeout->setRange(1, 600);
		m_waitTimeout->setSuffix(QStringLiteral(" s"));
		m_waitErrors = new RjPlainTextEdit(waitPage);
		m_waitErrors->setMaximumHeight(70);
		f->addRow(new QLabel(rjText(backend, "macro.wait.kind"), waitPage), m_waitKind);
		f->addRow(new QLabel(rjText(backend, "macro.wait.pattern"), waitPage), m_waitPattern);
		f->addRow(new QLabel(rjText(backend, "macro.wait.timeout"), waitPage), m_waitTimeout);
		f->addRow(new QLabel(rjText(backend, "macro.wait.errors"), waitPage), m_waitErrors);
	}
	m_stack->addWidget(waitPage); // 2
	auto* advPage = new QWidget(this);
	{
		auto* l = new QVBoxLayout(advPage);
		auto* t = new QLabel(rjText(backend, "macro.adv.hint"), advPage);
		t->setWordWrap(true);
		m_json = new RjPlainTextEdit(advPage);
		m_json->setMaximumHeight(140);
		m_jsonError = new QLabel(advPage);
		m_jsonError->setObjectName(QStringLiteral("fieldError"));
		l->addWidget(t);
		l->addWidget(m_json);
		l->addWidget(m_jsonError);
	}
	m_stack->addWidget(advPage); // 3
	auto* pausePage = new QWidget(this);
	{
		auto* f = new QFormLayout(pausePage);
		m_pauseMs = new QSpinBox(pausePage);
		m_pauseMs->setRange(50, 120000);
		m_pauseMs->setSingleStep(100);
		m_pauseMs->setSuffix(QStringLiteral(" ms"));
		f->addRow(new QLabel(rjText(backend, "macro.pause.ms"), pausePage), m_pauseMs);
		auto* h = new QLabel(rjText(backend, "macro.pause.hint"), pausePage);
		h->setWordWrap(true);
		h->setObjectName(QStringLiteral("rjMuted"));
		f->addRow(QString(), h);
	}
	m_stack->addWidget(pausePage); // 4
	v->addWidget(m_stack);

	m_linked = new QLabel(this);
	m_linked->setWordWrap(true);
	v->addWidget(m_linked);
	m_status = new QLabel(this);
	m_status->setWordWrap(true);
	m_status->setObjectName(QStringLiteral("fieldError"));
	v->addWidget(m_status);
	m_dirtyLabel = new QLabel(rjText(backend, "macro.dirty"), this);
	m_dirtyLabel->setObjectName(QStringLiteral("dirtyLabel"));
	m_dirtyLabel->hide();
	auto* buttons = new QHBoxLayout;
	auto* saveB = new QPushButton(rjText(backend, "macro.save"), this);
	auto* discardB = new QPushButton(rjText(backend, "macro.discard"), this);
	saveB->setDefault(true);
	buttons->addWidget(m_dirtyLabel);
	buttons->addStretch(1);
	buttons->addWidget(discardB);
	buttons->addWidget(saveB);
	v->addLayout(buttons);

	connect(m_name, &QLineEdit::textEdited, this, [this] {
		if (!m_loading)
		{
			markDirty();
			emit titleChanged();
		}
	});
	connect(m_table, &QTableWidget::currentCellChanged, this, [this](int row, int, int, int) { showStep(row); });
	connect(up, &QPushButton::clicked, this, [this] { moveStep(-1); });
	connect(down, &QPushButton::clicked, this, [this] { moveStep(1); });
	connect(rem, &QPushButton::clicked, this, &MacroTab::removeStep);
	connect(m_sendText, &QLineEdit::textEdited, this, &MacroTab::storeStep);
	connect(m_sendEnter, &QCheckBox::toggled, this, &MacroTab::storeStep);
	connect(m_sendInsert, &QComboBox::activated, this, [this](int i) {
		const QString ins = m_sendInsert->itemData(i).toString();
		if (!ins.isEmpty())
		{
			m_sendText->insert(ins);
			storeStep();
		}
		m_sendInsert->setCurrentIndex(0);
	});
	connect(m_waitKind, &QComboBox::activated, this, [this](int) { storeStep(); });
	connect(m_waitPattern, &QLineEdit::textEdited, this, &MacroTab::storeStep);
	connect(m_waitTimeout, &QSpinBox::valueChanged, this, [this](int) { storeStep(); });
	connect(m_pauseMs, &QSpinBox::valueChanged, this, [this](int) { storeStep(); });
	connect(m_waitErrors, &QPlainTextEdit::textChanged, this, [this] { storeStep(); });
	connect(m_json, &QPlainTextEdit::textChanged, this, [this] { storeStep(); });
	connect(saveB, &QPushButton::clicked, this, [this] {
		if (save())
			emit saved();
	});
	connect(discardB, &QPushButton::clicked, this, [this] {
		m_dirty = false;
		emit discarded();
	});
	load();
}

QString MacroTab::title() const
{
	const QString n = m_name->text().trimmed();
	return n.isEmpty() ? (m_origName.isEmpty() ? rjText(m_backend, "macro.title.default") : m_origName) : n;
}

void MacroTab::markDirty()
{
	m_dirty = true;
	m_dirtyLabel->show();
	m_status->clear();
}

void MacroTab::load()
{
	m_loading = true;
	const QJsonObject r = macroCall(m_backend, { { QStringLiteral("op"), QStringLiteral("macro_get") }, { QStringLiteral("id"), m_id } });
	m_origName = r.value(QStringLiteral("name")).toString();
	m_name->setText(m_origName);
	m_steps = r.value(QStringLiteral("steps")).toArray();
	QStringList tags;
	for (const QJsonValue& t : r.value(QStringLiteral("tags")).toArray())
		tags << t.toString();
	m_tags->setText(tags.join(QStringLiteral(", ")));
	QStringList all;
	for (const QJsonValue& t : r.value(QStringLiteral("all_tags")).toArray())
		all << t.toString();
	auto* comp = new QCompleter(all, m_tags);
	comp->setCaseSensitivity(Qt::CaseInsensitive);
	m_tags->setCompleter(comp);
	auto setChecks = [&r](const QList<QCheckBox*>& boxes, const char* key) {
		const QJsonArray on = r.value(QLatin1String(key)).toArray();
		for (QCheckBox* c : boxes)
			c->setChecked(on.contains(c->property("key").toString()));
	};
	setChecks(m_fitSessions, "sessions");
	setChecks(m_fitDevices, "devices");
	QStringList names;
	for (const QJsonValue& l : r.value(QStringLiteral("linked")).toArray())
		names << l.toObject().value(QStringLiteral("name")).toString();
	m_linked->setText(names.isEmpty() ? rjText(m_backend, "macro.unlinked") : rjText(m_backend, "macro.linked").arg(names.join(QStringLiteral(", "))));
	m_dirty = false;
	m_dirtyLabel->hide();
	m_loading = false;
	refreshTable(m_steps.isEmpty() ? -1 : 0);
}

QString MacroTab::summary(const QJsonObject& step) const
{
	const QString kind = step.value(QStringLiteral("step")).toString();
	if (kind == QLatin1String("send"))
	{
		QString t = step.value(QStringLiteral("text")).toString();
		t.replace(QStringLiteral("{key:enter}"), QStringLiteral(" ⏎"));
		t.replace(QStringLiteral("{cred:password}"), QStringLiteral("‹Kennwort›"));
		t.replace(QStringLiteral("{cred:username}"), QStringLiteral("‹Benutzer›"));
		return t;
	}
	if (kind == QLatin1String("wait"))
	{
		const QJsonObject pat = step.value(QStringLiteral("pattern")).toObject();
		const bool rx = pat.contains(QStringLiteral("regex"));
		const QString text = rx ? pat.value(QStringLiteral("regex")).toString() : pat.value(QStringLiteral("text")).toString();
		return QStringLiteral("%1%2%3 (%4 s)").arg(rx ? QStringLiteral("/") : QStringLiteral("„"), text, rx ? QStringLiteral("/") : QStringLiteral("“")).arg(step.value(QStringLiteral("timeout_ms")).toInt(15000) / 1000);
	}
	if (kind == QLatin1String("expect_any"))
		return QStringLiteral("%1 Zweige").arg(step.value(QStringLiteral("branches")).toArray().size());
	if (kind == QLatin1String("pause"))
		return QStringLiteral("%1 ms").arg(step.value(QStringLiteral("ms")).toInt());
	return QString::fromUtf8(QJsonDocument(step).toJson(QJsonDocument::Compact));
}

void MacroTab::refreshTable(int select)
{
	const bool was = m_loading;
	m_loading = true;
	m_table->setRowCount(0);
	for (int i = 0; i < m_steps.size(); ++i)
	{
		const QJsonObject st = m_steps[i].toObject();
		const QString kind = st.value(QStringLiteral("step")).toString();
		const QString kindText = kind == QLatin1String("send")         ? rjText(m_backend, "macro.kind.send")
		                         : kind == QLatin1String("wait")       ? rjText(m_backend, "macro.kind.wait")
		                         : kind == QLatin1String("expect_any") ? rjText(m_backend, "macro.kind.any")
		                         : kind == QLatin1String("pause")      ? rjText(m_backend, "macro.kind.pause")
		                                                               : rjText(m_backend, "macro.kind.other");
		m_table->insertRow(i);
		m_table->setItem(i, 0, new QTableWidgetItem(QString::number(i + 1)));
		m_table->setItem(i, 1, new QTableWidgetItem(kindText));
		m_table->setItem(i, 2, new QTableWidgetItem(summary(st)));
	}
	m_table->resizeColumnToContents(0);
	m_table->resizeColumnToContents(1);
	m_loading = was;
	if (select >= 0 && select < m_steps.size())
	{
		m_table->setCurrentCell(select, 2);
		showStep(select);
	}
	else
		showStep(-1);
}

void MacroTab::showStep(int row)
{
	if (m_loading)
		return;
	m_loading = true;
	if (row < 0 || row >= m_steps.size())
		m_stack->setCurrentIndex(0);
	else
	{
		const QJsonObject st = m_steps[row].toObject();
		const QString kind = st.value(QStringLiteral("step")).toString();
		if (kind == QLatin1String("send"))
		{
			QString t = st.value(QStringLiteral("text")).toString();
			const QString enter = QStringLiteral("{key:enter}");
			const bool e = t.endsWith(enter);
			if (e)
				t.chop(enter.size());
			m_sendText->setText(t);
			m_sendEnter->setChecked(e);
			m_stack->setCurrentIndex(1);
		}
		else if (kind == QLatin1String("wait"))
		{
			const QJsonObject pat = st.value(QStringLiteral("pattern")).toObject();
			const bool rx = pat.contains(QStringLiteral("regex"));
			m_waitKind->setCurrentIndex(rx ? 1 : 0);
			m_waitPattern->setText(rx ? pat.value(QStringLiteral("regex")).toString() : pat.value(QStringLiteral("text")).toString());
			m_waitTimeout->setValue(qBound(1, st.value(QStringLiteral("timeout_ms")).toInt(15000) / 1000, 600));
			QStringList errs;
			for (const QJsonValue& e : st.value(QStringLiteral("errors")).toArray())
			{
				const QJsonObject eo = e.toObject();
				errs << (eo.contains(QStringLiteral("regex")) ? eo.value(QStringLiteral("regex")).toString() : eo.value(QStringLiteral("text")).toString());
			}
			m_waitErrors->setPlainText(errs.join(QLatin1Char('\n')));
			m_stack->setCurrentIndex(2);
		}
		else if (kind == QLatin1String("pause"))
		{
			m_pauseMs->setValue(qBound(50, st.value(QStringLiteral("ms")).toInt(500), 120000));
			m_stack->setCurrentIndex(4);
		}
		else
		{
			m_json->setPlainText(QString::fromUtf8(QJsonDocument(st).toJson(QJsonDocument::Indented)));
			m_jsonError->clear();
			m_stack->setCurrentIndex(3);
		}
	}
	m_loading = false;
}

void MacroTab::storeStep()
{
	if (m_loading)
		return;
	const int row = m_table->currentRow();
	if (row < 0 || row >= m_steps.size())
		return;
	QJsonObject st = m_steps[row].toObject();
	const QString kind = st.value(QStringLiteral("step")).toString();
	if (kind == QLatin1String("send"))
		st.insert(QStringLiteral("text"), m_sendText->text() + (m_sendEnter->isChecked() ? QStringLiteral("{key:enter}") : QString()));
	else if (kind == QLatin1String("wait"))
	{
		const bool rx = m_waitKind->currentData().toString() == QLatin1String("regex");
		st.insert(QStringLiteral("pattern"), QJsonObject{ { rx ? QStringLiteral("regex") : QStringLiteral("text"), m_waitPattern->text() } });
		st.insert(QStringLiteral("timeout_ms"), m_waitTimeout->value() * 1000);
		QJsonArray errs;
		for (const QString& line : m_waitErrors->toPlainText().split(QLatin1Char('\n'), Qt::SkipEmptyParts))
			errs.append(QJsonObject{ { QStringLiteral("text"), line } });
		st.insert(QStringLiteral("errors"), errs);
	}
	else if (kind == QLatin1String("pause"))
		st.insert(QStringLiteral("ms"), m_pauseMs->value());
	else
	{
		QJsonParseError err;
		const QJsonDocument d = QJsonDocument::fromJson(m_json->toPlainText().toUtf8(), &err);
		if (err.error != QJsonParseError::NoError || !d.isObject())
		{
			m_jsonError->setText(rjText(m_backend, "macro.adv.bad").arg(err.errorString()));
			return;
		}
		m_jsonError->clear();
		st = d.object();
	}
	m_steps[row] = st;
	if (QTableWidgetItem* it = m_table->item(row, 2))
		it->setText(summary(st));
	markDirty();
}

void MacroTab::addStep(const QString& kind)
{
	QJsonObject st;
	if (kind == QLatin1String("send"))
		st = QJsonObject{ { QStringLiteral("step"), QStringLiteral("send") }, { QStringLiteral("text"), QString() } };
	else if (kind == QLatin1String("pause"))
		st = QJsonObject{ { QStringLiteral("step"), QStringLiteral("pause") }, { QStringLiteral("ms"), 500 } };
	else
		st = QJsonObject{ { QStringLiteral("step"), QStringLiteral("wait") },
			              { QStringLiteral("pattern"), QJsonObject{ { QStringLiteral("text"), QString() } } },
			              { QStringLiteral("errors"), QJsonArray() },
			              { QStringLiteral("timeout_ms"), 15000 } };
	const int at = m_table->currentRow() >= 0 ? m_table->currentRow() + 1 : m_steps.size();
	m_steps.insert(at, st);
	markDirty();
	refreshTable(at);
	(kind == QLatin1String("send") ? static_cast<QWidget*>(m_sendText) : kind == QLatin1String("pause") ? static_cast<QWidget*>(m_pauseMs) : static_cast<QWidget*>(m_waitPattern))->setFocus();
}

void MacroTab::moveStep(int delta)
{
	const int row = m_table->currentRow();
	const int to = row + delta;
	if (row < 0 || to < 0 || to >= m_steps.size())
		return;
	const QJsonValue v = m_steps[row];
	m_steps.removeAt(row);
	m_steps.insert(to, v);
	markDirty();
	refreshTable(to);
}

void MacroTab::removeStep()
{
	const int row = m_table->currentRow();
	if (row < 0 || row >= m_steps.size())
		return;
	m_steps.removeAt(row);
	markDirty();
	refreshTable(m_steps.isEmpty() ? -1 : qMin(row, int(m_steps.size()) - 1));
}

bool MacroTab::save()
{
	const QString name = m_name->text().trimmed();
	if (name.isEmpty())
	{
		m_status->setText(rjText(m_backend, "macro.err.name"));
		return false;
	}
	// Muster prüfen: leere Muster und ungültige reguläre Ausdrücke abfangen.
	for (int i = 0; i < m_steps.size(); ++i)
	{
		const QJsonObject st = m_steps[i].toObject();
		if (st.value(QStringLiteral("step")).toString() != QLatin1String("wait"))
			continue;
		const QJsonObject pat = st.value(QStringLiteral("pattern")).toObject();
		const bool rx = pat.contains(QStringLiteral("regex"));
		const QString text = rx ? pat.value(QStringLiteral("regex")).toString() : pat.value(QStringLiteral("text")).toString();
		if (text.isEmpty() || (rx && !QRegularExpression(text).isValid()))
		{
			m_table->setCurrentCell(i, 2);
			m_status->setText(QStringLiteral("%1 %2: %3").arg(rjText(m_backend, "macro.col.nr"), QString::number(i + 1), text.isEmpty() ? rjText(m_backend, "macro.wait.pattern") : QRegularExpression(text).errorString()));
			return false;
		}
	}
	auto checked = [](const QList<QCheckBox*>& boxes) {
		QJsonArray a;
		for (QCheckBox* c : boxes)
			if (c->isChecked())
				a.append(c->property("key").toString());
		return a;
	};
	const QJsonObject r = macroCall(m_backend, { { QStringLiteral("op"), QStringLiteral("update_macro") }, { QStringLiteral("id"), m_id }, { QStringLiteral("name"), name }, { QStringLiteral("steps"), m_steps },
	                                             { QStringLiteral("tags"), m_tags->text() }, { QStringLiteral("sessions"), checked(m_fitSessions) }, { QStringLiteral("devices"), checked(m_fitDevices) } });
	if (r.contains(QStringLiteral("error")))
	{
		m_status->setText(r.value(QStringLiteral("error")).toString());
		return false;
	}
	m_origName = name;
	m_dirty = false;
	m_dirtyLabel->hide();
	emit indexChanged();
	return true;
}

// ------------------------------------------------------------ TerminalSettingsTab

namespace {

/// Vorschau: Beispieltext, Cursor, Auswahl und die 16 ANSI-Farben im gewählten Schema.
class TerminalPreview : public QWidget
{
public:
	explicit TerminalPreview(QWidget* parent)
	  : QWidget(parent)
	{
		setMinimumHeight(150);
		setSizePolicy(QSizePolicy::Expanding, QSizePolicy::Fixed);
	}
	void set(const QFont& font, const QColor& fg, const QColor& bg, const QColor& cursor, const QColor& selection, const QStringList& ansi)
	{
		m_font = font;
		m_fg = fg;
		m_bg = bg;
		m_cursor = cursor;
		m_sel = selection;
		m_ansi = ansi;
		update();
	}

protected:
	void paintEvent(QPaintEvent*) override
	{
		QPainter p(this);
		p.fillRect(rect(), m_bg);
		p.setFont(m_font);
		const QFontMetrics fm(m_font);
		const int ch = fm.height(), cw = qMax(1, fm.horizontalAdvance(QLatin1Char('M')));
		int y = 8 + fm.ascent();
		auto text = [&](int x, const QString& t, const QColor& c) {
			p.setPen(c);
			p.drawText(x, y, t);
			return x + fm.horizontalAdvance(t);
		};
		auto col = [&](int i, const QColor& dflt) { return i < m_ansi.size() ? QColor(m_ansi.at(i)) : dflt; };
		int x = 10;
		x = text(x, QStringLiteral("benutzer@rechner"), col(2, m_fg));
		x = text(x, QStringLiteral(":"), m_fg);
		x = text(x, QStringLiteral("~"), col(4, m_fg));
		x = text(x, QStringLiteral("$ ls --color=auto"), m_fg);
		y += ch;
		x = 10;
		x = text(x, QStringLiteral("Dokumente  "), col(4, m_fg));
		x = text(x, QStringLiteral("skript.sh  "), col(2, m_fg));
		x = text(x, QStringLiteral("archiv.tar  "), col(1, m_fg));
		text(x, QStringLiteral("notiz.txt"), m_fg);
		y += ch;
		x = 10;
		x = text(x, QStringLiteral("Fehler: "), col(1, m_fg));
		x = text(x, QStringLiteral("Verbindung "), col(3, m_fg));
		// Ausgewählter Text
		const QString selText = QStringLiteral("ausgewählt");
		p.fillRect(QRect(x, y - fm.ascent(), fm.horizontalAdvance(selText), ch), m_sel);
		x = text(x, selText, m_fg);
		x += cw;
		QColor cur = m_cursor;
		cur.setAlpha(160);
		p.fillRect(QRect(x, y - fm.ascent(), cw, ch), cur);
		// Farbstreifen
		y += ch;
		const int sw = qMax(14, cw * 2), top = y - fm.ascent() + 4;
		for (int i = 0; i < 16 && i < m_ansi.size(); ++i)
		{
			p.fillRect(QRect(10 + (i % 8) * (sw + 3), top + (i / 8) * (ch / 2 + 2), sw, ch / 2), QColor(m_ansi.at(i)));
		}
	}

private:
	QFont m_font;
	QColor m_fg, m_bg, m_cursor, m_sel;
	QStringList m_ansi;
};

}

TerminalSettingsTab::TerminalSettingsTab(RjBackend* backend, QWidget* parent)
  : QWidget(parent)
  , m_backend(backend)
{
	setObjectName(QStringLiteral("terminalSettings"));
	m_schemes = QJsonDocument::fromJson(m_backend->terminalSchemes().toUtf8()).array();
	auto* v = new QVBoxLayout(this);
	auto* hint = new QLabel(rjText(backend, "term.hint"), this);
	hint->setWordWrap(true);
	v->addWidget(hint);
	auto* f = new QFormLayout;
	m_system = new QCheckBox(rjText(backend, "term.font.system"), this);
	m_font = new QFontComboBox(this);
	m_font->setFontFilters(QFontComboBox::MonospacedFonts);
	m_size = new QSpinBox(this);
	m_size->setRange(6, 40);
	m_size->setSuffix(QStringLiteral(" pt"));
	m_scrollback = new QSpinBox(this);
	m_scrollback->setRange(100, 200000);
	m_scrollback->setSingleStep(1000);
	m_scrollback->setSuffix(rjText(backend, "term.scrollback.suffix"));
	m_scheme = new QComboBox(this);
	for (const QJsonValue& sv : std::as_const(m_schemes))
		m_scheme->addItem(sv.toObject().value(QStringLiteral("label")).toString(), sv.toObject().value(QStringLiteral("id")).toString());
	m_custom = new QLabel(rjText(backend, "term.custom"), this);
	m_custom->setObjectName(QStringLiteral("dirtyLabel"));
	m_custom->hide();
	f->addRow(QString(), m_system);
	f->addRow(new QLabel(rjText(backend, "term.font"), this), m_font);
	f->addRow(new QLabel(rjText(backend, "term.size"), this), m_size);
	f->addRow(new QLabel(rjText(backend, "term.scrollback"), this), m_scrollback);
	m_copyOnSelect = new QCheckBox(rjText(backend, "term.copy_on_select"), this);
	m_confirmPaste = new QCheckBox(rjText(backend, "term.confirm_paste"), this);
	f->addRow(QString(), m_copyOnSelect);
	f->addRow(QString(), m_confirmPaste);
	f->addRow(new QLabel(rjText(backend, "term.scheme"), this), m_scheme);
	f->addRow(QString(), m_custom);
	const char* keys[4] = { "fg", "bg", "cursor", "selection" };
	const char* labels[4] = { "term.fg", "term.bg", "term.cursor", "term.selection" };
	for (int i = 0; i < 4; ++i)
	{
		m_hex[i] = new QLineEdit(this);
		m_hex[i]->setMaxLength(7);
		m_hex[i]->setPlaceholderText(QStringLiteral("#rrggbb"));
		m_hex[i]->setMaximumWidth(110);
		m_swatch[i] = new QLabel(this);
		m_swatch[i]->setFixedSize(40, 20);
		auto* rowW = new QWidget(this);
		auto* rl = new QHBoxLayout(rowW);
		rl->setContentsMargins(0, 0, 0, 0);
		rl->addWidget(m_hex[i]);
		rl->addWidget(m_swatch[i]);
		rl->addStretch(1);
		f->addRow(new QLabel(rjText(backend, labels[i]), this), rowW);
		const QString key = QString::fromLatin1(keys[i]);
		connect(m_hex[i], &QLineEdit::editingFinished, this, [this, i, key] {
			if (!m_updating)
				send({ { key, m_hex[i]->text().trimmed() } });
		});
	}
	v->addLayout(f);
	m_preview = new TerminalPreview(this);
	v->addWidget(m_preview);
	m_message = new QLabel(this);
	m_message->setWordWrap(true);
	m_message->setObjectName(QStringLiteral("fieldError"));
	v->addWidget(m_message);
	auto* reset = new QPushButton(rjText(backend, "term.reset"), this);
	auto* row = new QHBoxLayout;
	row->addWidget(reset);
	row->addStretch(1);
	v->addLayout(row);
	v->addStretch(1);

	connect(m_system, &QCheckBox::toggled, this, [this](bool on) {
		if (m_updating)
			return;
		m_font->setEnabled(!on);
		send({ { QStringLiteral("font_family"), on ? QString() : m_font->currentFont().family() } });
	});
	connect(m_font, &QFontComboBox::currentFontChanged, this, [this](const QFont& font) {
		if (!m_updating && !m_system->isChecked())
			send({ { QStringLiteral("font_family"), font.family() } });
	});
	connect(m_size, &QSpinBox::valueChanged, this, [this](int value) {
		if (!m_updating)
			send({ { QStringLiteral("font_size"), value } });
	});
	connect(m_copyOnSelect, &QCheckBox::toggled, this, [this](bool on) {
		if (!m_updating)
			send({ { QStringLiteral("copy_on_select"), on } });
	});
	connect(m_confirmPaste, &QCheckBox::toggled, this, [this](bool on) {
		if (!m_updating)
			send({ { QStringLiteral("confirm_paste"), on } });
	});
	connect(m_scrollback, &QSpinBox::editingFinished, this, [this] {
		if (!m_updating)
			send({ { QStringLiteral("scrollback"), m_scrollback->value() } });
	});
	connect(m_scheme, &QComboBox::activated, this, [this](int i) {
		if (!m_updating)
			send({ { QStringLiteral("scheme"), m_scheme->itemData(i).toString() } });
	});
	connect(reset, &QPushButton::clicked, this, [this] {
		send({ { QStringLiteral("scheme"), QStringLiteral("standard-dunkel") },
		       { QStringLiteral("font_family"), QString() },
		       { QStringLiteral("font_size"), 11 },
		       { QStringLiteral("scrollback"), 10000 },
		       { QStringLiteral("copy_on_select"), true },
		       { QStringLiteral("confirm_paste"), true },
		       { QStringLiteral("fg"), QString() },
		       { QStringLiteral("bg"), QString() },
		       { QStringLiteral("cursor"), QString() },
		       { QStringLiteral("selection"), QString() } });
	});
	show(QJsonDocument::fromJson(m_backend->terminalSettings().toUtf8()).object());
}

void TerminalSettingsTab::send(const QJsonObject& change)
{
	const QJsonObject r = QJsonDocument::fromJson(m_backend->setTerminalSettings(QString::fromUtf8(QJsonDocument(change).toJson(QJsonDocument::Compact))).toUtf8()).object();
	if (r.contains(QStringLiteral("error")))
	{
		// Eingabe abgelehnt: Fehler zeigen, Anzeige auf den gültigen Stand zurücksetzen.
		const QString err = r.value(QStringLiteral("error")).toString();
		show(QJsonDocument::fromJson(m_backend->terminalSettings().toUtf8()).object());
		m_message->setText(err);
		return;
	}
	show(r);
}

void TerminalSettingsTab::show(const QJsonObject& s)
{
	m_updating = true;
	m_message->clear();
	const QString family = s.value(QStringLiteral("font_family")).toString();
	m_system->setChecked(family.isEmpty());
	m_font->setEnabled(!family.isEmpty());
	m_font->setCurrentFont(family.isEmpty() ? QFontDatabase::systemFont(QFontDatabase::FixedFont) : QFont(family));
	m_size->setValue(qRound(s.value(QStringLiteral("font_size")).toDouble(11.0)));
	m_scrollback->setValue(s.value(QStringLiteral("scrollback")).toInt(10000));
	m_copyOnSelect->setChecked(s.value(QStringLiteral("copy_on_select")).toBool(true));
	m_confirmPaste->setChecked(s.value(QStringLiteral("confirm_paste")).toBool(true));
	m_scheme->setCurrentIndex(qMax(0, m_scheme->findData(s.value(QStringLiteral("scheme")).toString())));
	m_custom->setVisible(s.value(QStringLiteral("custom")).toBool());
	const char* keys[4] = { "fg", "bg", "cursor", "selection" };
	for (int i = 0; i < 4; ++i)
	{
		const QString c = s.value(QString::fromLatin1(keys[i])).toString();
		m_hex[i]->setText(c);
		m_swatch[i]->setStyleSheet(QStringLiteral("background-color: %1; border: 1px solid gray;").arg(c));
	}
	QStringList ansi;
	for (const QJsonValue& sv : std::as_const(m_schemes))
		if (sv.toObject().value(QStringLiteral("id")).toString() == s.value(QStringLiteral("scheme")).toString())
			for (const QJsonValue& a : sv.toObject().value(QStringLiteral("ansi")).toArray())
				ansi << a.toString();
	QFont pf = family.isEmpty() ? QFontDatabase::systemFont(QFontDatabase::FixedFont) : QFont(family);
	pf.setStyleHint(QFont::Monospace);
	pf.setPointSizeF(s.value(QStringLiteral("font_size")).toDouble(11.0));
	static_cast<TerminalPreview*>(m_preview)->set(pf, QColor(s.value(QStringLiteral("fg")).toString()), QColor(s.value(QStringLiteral("bg")).toString()),
	                                              QColor(s.value(QStringLiteral("cursor")).toString()), QColor(s.value(QStringLiteral("selection")).toString()), ansi);
	m_updating = false;
	TerminalView::applyToAll(s);
}

// ------------------------------------------------------------ UnlockOverlay

UnlockOverlay::UnlockOverlay(RjBackend* backend, QWidget* parent)
  : QWidget(parent)
  , m_backend(backend)
{
	setObjectName(QStringLiteral("unlockOverlay"));
	setAttribute(Qt::WA_StyledBackground, true);
	setAutoFillBackground(false);
	// Großes Logo unten rechts (außerhalb des Layouts, unter der Eingabebox).
	m_logo = new QLabel(this);
	m_logo->setObjectName(QStringLiteral("unlockLogo"));
	m_logo->setAttribute(Qt::WA_TransparentForMouseEvents, true);
	m_logo->setAccessibleName(QStringLiteral("remotejoe"));
	auto* outer = new QVBoxLayout(this);
	auto* box = new QFrame(this);
	box->setObjectName(QStringLiteral("unlockBox"));
	box->setFrameShape(QFrame::StyledPanel);
	box->setMaximumWidth(620);
	box->setAutoFillBackground(true);
	outer->addStretch(1);
	auto* row = new QHBoxLayout;
	row->addStretch(1);
	row->addWidget(box, 3);
	row->addStretch(1);
	outer->addLayout(row);
	outer->addStretch(1);
	auto* v = new QVBoxLayout(box);
	m_title = new QLabel(rjText(backend, "unlock.title"), box);
	QFont tf = m_title->font();
	tf.setPointSizeF(tf.pointSizeF() * 1.4);
	tf.setBold(true);
	m_title->setFont(tf);
	v->addWidget(m_title);
	m_hint = new QLabel(box);
	m_hint->setWordWrap(true);
	m_hint->hide();
	v->addWidget(m_hint);
	m_form = new QFormLayout;
	auto* fs = new QFileSystemModel(this);
	fs->setRootPath(QString());
	m_path = new QLineEdit(box);
	m_path->setCompleter(new QCompleter(fs, this));
	m_browse = new QPushButton(rjText(backend, "unlock.browse"), box);
	auto* pathRow = new QWidget(box);
	auto* pl = new QHBoxLayout(pathRow);
	pl->setContentsMargins(0, 0, 0, 0);
	pl->addWidget(m_path, 1);
	pl->addWidget(m_browse);
	m_password = new QLineEdit(box);
	m_password->setEchoMode(QLineEdit::Password);
	m_password2 = new QLineEdit(box);
	m_password2->setEchoMode(QLineEdit::Password);
	m_useKey = new QCheckBox(rjText(backend, "unlock.usekey"), box);
	m_useKey->setToolTip(rjText(backend, "unlock.usekey.tip"));
	m_keyFile = new QLineEdit(box);
	m_keyFile->setCompleter(new QCompleter(fs, this));
	m_browseKey = new QPushButton(rjText(backend, "unlock.browse.key.button"), box);
	m_keyRow = new QWidget(box);
	auto* kl = new QHBoxLayout(m_keyRow);
	kl->setContentsMargins(0, 0, 0, 0);
	kl->addWidget(m_keyFile, 1);
	kl->addWidget(m_browseKey);
	m_makeKey = new QCheckBox(rjText(backend, "unlock.makekey"), box);
	m_remember = new QCheckBox(rjText(backend, "unlock.remember"), box);
	m_remember->setToolTip(rjText(backend, "unlock.remember.tip"));
	m_strength = new QLabel(box);
	m_strength->setWordWrap(true);
	auto addRow = [&](const char* label, QWidget* field, QWidget* buddy) {
		auto* l = new QLabel(rjText(backend, label), box);
		l->setBuddy(buddy);
		m_form->addRow(l, field);
	};
	addRow("unlock.file", pathRow, m_path);
	addRow("unlock.password", m_password, m_password);
	addRow("unlock.password2", m_password2, m_password2);
	m_form->addRow(QString(), m_useKey);
	addRow("unlock.keyfile", m_keyRow, m_keyFile);
	m_form->addRow(QString(), m_makeKey);
	m_form->addRow(QString(), m_remember);
	m_form->addRow(QString(), m_strength);
	v->addLayout(m_form);
	m_message = new QLabel(box);
	m_message->setWordWrap(true);
	v->addWidget(m_message);
	auto* buttons = new QHBoxLayout;
	m_switch = new QPushButton(box);
	m_switch->setFlat(true);
	buttons->addWidget(m_switch);
	buttons->addStretch(1);
	m_cancel = new QPushButton(rjText(backend, "unlock.cancel"), box);
	m_ok = new QPushButton(rjText(backend, "unlock.button"), box);
	m_ok->setDefault(true);
	buttons->addWidget(m_cancel);
	buttons->addWidget(m_ok);
	v->addLayout(buttons);
	connect(m_ok, &QPushButton::clicked, this, &UnlockOverlay::submit);
	connect(m_password, &QLineEdit::returnPressed, this, &UnlockOverlay::submit);
	connect(m_password2, &QLineEdit::returnPressed, this, &UnlockOverlay::submit);
	connect(m_cancel, &QPushButton::clicked, this, [this] {
		if (m_backend->requiresUnlock())
			return;
		hide();
		emit cancelled();
	});
	connect(m_browse, &QPushButton::clicked, this, &UnlockOverlay::browse);
	connect(m_browseKey, &QPushButton::clicked, this, &UnlockOverlay::browseKeyFile);
	connect(m_useKey, &QCheckBox::toggled, this, [this](bool on) {
		updateKeyRows();
		if (on)
			m_keyFile->setFocus();
	});
	connect(m_switch, &QPushButton::clicked, this, [this] { setMode(!m_create); });
	connect(m_password, &QLineEdit::textChanged, this, &UnlockOverlay::updateStrength);
	connect(m_password2, &QLineEdit::textChanged, this, &UnlockOverlay::updateStrength);
	connect(m_makeKey, &QCheckBox::toggled, this, [this](bool on) {
		// Vorschlag für den Ort der neuen Schlüsseldatei: neben der KDBX, Endung .key.
		if (on && m_keyFile->text().trimmed().isEmpty() && !m_path->text().trimmed().isEmpty())
		{
			const QFileInfo fi(m_path->text().trimmed());
			m_keyFile->setText(fi.dir().filePath(fi.completeBaseName() + QStringLiteral(".key")));
		}
	});
	setMode(false);
	if (parent)
		parent->installEventFilter(this);
	hide();
}

void UnlockOverlay::setMode(bool create)
{
	m_create = create;
	m_title->setText(rjText(m_backend, create ? "unlock.title.new" : "unlock.title"));
	m_ok->setText(rjText(m_backend, create ? "unlock.button.new" : "unlock.button"));
	m_switch->setText(rjText(m_backend, create ? "unlock.switch.open" : "unlock.switch.new"));
	m_form->setRowVisible(m_password2, create);
	m_form->setRowVisible(m_strength, create);
	m_keyFile->setPlaceholderText(create ? rjText(m_backend, "unlock.keyfile.hint.new") : QString());
	m_message->clear();
	m_password->clear();
	m_password2->clear();
	m_makeKey->setChecked(false);
	if (create)
	{
		m_useKey->setChecked(false);
		m_keyFile->clear();
	}
	else
		prefillKeyFile();
	updateKeyRows();
	m_hint->setText(create ? rjText(m_backend, "unlock.hint.new") : QString());
	m_hint->setVisible(create);
	updateStrength();
}

void UnlockOverlay::open(const QString& path, bool locked)
{
	m_locked = locked;
	m_path->setReadOnly(locked);
	setMode(false);
	m_switch->setVisible(!locked);
	if (!path.isEmpty())
	{
		m_path->setText(path);
		prefillKeyFile();
	}
	else if (!locked)
	{
		// Erster Start ohne bekannte KDBX: Öffnen oder neu anlegen anbieten.
		m_hint->setText(rjText(m_backend, "unlock.hint.first"));
		m_hint->show();
	}
	if (locked && m_backend->hasUnsavedChanges())
	{
		m_hint->setText(rjText(m_backend, "unlock.hint.unsaved"));
		m_hint->show();
	}
	m_cancel->setVisible(!locked);
	m_message->clear();
	setBusy(false);
	setGeometry(parentWidget()->rect());
	raise();
	show();
	(m_path->text().isEmpty() ? m_path : m_password)->setFocus();
}

void UnlockOverlay::openNew()
{
	if (m_backend->requiresUnlock())
	{
		open(m_backend->kdbxPath(), true);
		return;
	}
	m_locked = false;
	m_path->setReadOnly(false);
	setMode(true);
	m_switch->setVisible(true);
	m_cancel->setVisible(true);
	if (m_path->text().trimmed().isEmpty() || QFileInfo::exists(m_path->text().trimmed()))
	{
		// Vorschlag: der eine Ordner von remotejoe (~/remotejoe); bei alter Installation die Dokumente.
		const QString home = m_backend->homeDir();
		const QString base = home.isEmpty() ? QStandardPaths::writableLocation(QStandardPaths::DocumentsLocation) : home;
		m_path->setText(QDir(base).filePath(QStringLiteral("remotejoe.kdbx")));
	}
	m_useKey->setChecked(false);
	m_keyFile->clear();
	setBusy(false);
	setGeometry(parentWidget()->rect());
	raise();
	show();
	m_password->setFocus();
}

void UnlockOverlay::updateKeyRows()
{
	const bool on = m_useKey->isChecked();
	m_form->setRowVisible(m_keyRow, on);
	m_form->setRowVisible(m_makeKey, m_create && on);
	if (!on)
		m_makeKey->setChecked(false);
}

void UnlockOverlay::prefillKeyFile()
{
	const QString kf = m_backend->keyFileFor(m_path->text().trimmed());
	m_keyFile->setText(kf);
	m_useKey->setChecked(!kf.isEmpty());
	updateKeyRows();
}

void UnlockOverlay::browseKeyFile()
{
	const QFileInfo db(m_path->text().trimmed());
	const QString start = m_keyFile->text().trimmed().isEmpty() ? db.absolutePath() : m_keyFile->text().trimmed();
	const QString title = rjText(m_backend, "unlock.browse.key");
	const QString f = (m_create && m_makeKey->isChecked())
	                    ? QFileDialog::getSaveFileName(this, title, start, QString(), nullptr, QFileDialog::DontConfirmOverwrite)
	                    : QFileDialog::getOpenFileName(this, title, start);
	if (!f.isEmpty())
		m_keyFile->setText(f);
}

void UnlockOverlay::placeLogo()
{
	// Groß, aber nie über die Eingabebox: bei schmalen Fenstern ausblenden.
	const int side = qBound(128, qMin(width(), height()) / 3, 320);
	const int margin = 32;
	if (width() < 1000 || height() < 560)
	{
		m_logo->hide();
		return;
	}
	m_logo->setPixmap(QIcon(QStringLiteral(":/logo/remotejoe-512.png")).pixmap(side, side));
	m_logo->setGeometry(width() - side - margin, height() - side - margin, side, side);
	m_logo->lower();
	m_logo->show();
}

void UnlockOverlay::resizeEvent(QResizeEvent* e)
{
	QWidget::resizeEvent(e);
	placeLogo();
}

void UnlockOverlay::setBusy(bool busy, const QString& message)
{
	m_ok->setEnabled(!busy);
	m_password->setEnabled(!busy);
	m_password2->setEnabled(!busy);
	m_browse->setEnabled(!busy && !m_locked);
	m_useKey->setEnabled(!busy);
	m_keyFile->setEnabled(!busy);
	m_browseKey->setEnabled(!busy);
	m_switch->setEnabled(!busy);
	if (!message.isEmpty() || !busy)
		m_message->setText(message);
}

void UnlockOverlay::browse()
{
	const QString homeDir = m_backend->homeDir();
	const QString start = m_path->text().trimmed().isEmpty() ? (homeDir.isEmpty() ? QStandardPaths::writableLocation(QStandardPaths::DocumentsLocation) : homeDir) : m_path->text().trimmed();
	const QString filter = rjText(m_backend, "unlock.filter");
	if (m_create)
	{
		QString f = QFileDialog::getSaveFileName(this, rjText(m_backend, "unlock.browse.new"), start, filter, nullptr, QFileDialog::DontConfirmOverwrite);
		if (f.isEmpty())
			return;
		if (!f.endsWith(QStringLiteral(".kdbx"), Qt::CaseInsensitive))
			f += QStringLiteral(".kdbx");
		m_path->setText(f);
	}
	else
	{
		const QString f = QFileDialog::getOpenFileName(this, rjText(m_backend, "unlock.browse.open"), start, filter);
		if (!f.isEmpty())
			m_path->setText(f);
	}
}

void UnlockOverlay::updateStrength()
{
	if (!m_create)
		return;
	const QString p = m_password->text();
	QString t;
	if (!p.isEmpty())
	{
		if (!m_password2->text().isEmpty() && p != m_password2->text())
			t = rjText(m_backend, "unlock.err.mismatch");
		else if (p.size() < 12)
			t = rjText(m_backend, "unlock.strength.short");
		else
			t = rjText(m_backend, "unlock.strength.ok");
	}
	m_strength->setText(t);
}

void UnlockOverlay::submit()
{
	if (m_create)
	{
		const QString path = m_path->text().trimmed();
		QString pw = m_password->text();
		QString pw2 = m_password2->text();
		const bool useKey = m_useKey->isChecked();
		QString kf = useKey ? m_keyFile->text().trimmed() : QString();
		const bool make = useKey && m_makeKey->isChecked();
		auto wipe = [&] {
			pw.fill(QLatin1Char(' '));
			pw2.fill(QLatin1Char(' '));
		};
		if (path.isEmpty())
			m_message->setText(rjText(m_backend, "unlock.err.path"));
		else if (QFileInfo::exists(path))
			m_message->setText(rjText(m_backend, "unlock.err.exists"));
		else if (pw != pw2)
			m_message->setText(rjText(m_backend, "unlock.err.mismatch"));
		else if (pw.isEmpty() && kf.isEmpty() && !make)
			m_message->setText(rjText(m_backend, "unlock.err.empty"));
		else if (useKey && !make && kf.isEmpty())
			m_message->setText(rjText(m_backend, "unlock.err.keyfile.empty"));
		else if (useKey && !make && !QFileInfo(kf).isFile())
		{
			// Der Text wird nicht wiederholt: Dort steht manchmal versehentlich das Kennwort.
			m_keyFile->clear();
			m_message->setText(rjText(m_backend, "unlock.err.keyfile.missing"));
		}
		else
		{
			if (make && kf.isEmpty())
			{
				const QFileInfo fi(path);
				kf = fi.dir().filePath(fi.completeBaseName() + QStringLiteral(".key"));
			}
			setBusy(true, rjText(m_backend, "unlock.busy.new"));
			emit createRequested(path, pw, kf, make, m_remember->isChecked());
			m_password->clear();
			m_password2->clear();
		}
		wipe();
		return;
	}
	const QString kf = m_useKey->isChecked() ? m_keyFile->text().trimmed() : QString();
	if (m_useKey->isChecked() && kf.isEmpty())
	{
		m_message->setText(rjText(m_backend, "unlock.err.keyfile.empty"));
		return;
	}
	if (!kf.isEmpty() && !QFileInfo(kf).isFile())
	{
		// Der Text wird nicht wiederholt: Dort steht manchmal versehentlich das Kennwort.
		m_keyFile->clear();
		m_message->setText(rjText(m_backend, "unlock.err.keyfile.missing"));
		return;
	}
	QString pw = m_password->text();
	setBusy(true, rjText(m_backend, "unlock.busy"));
	emit unlockRequested(m_path->text(), pw, kf, m_remember->isChecked());
	pw.fill(QLatin1Char(' '));
	m_password->clear();
}

void UnlockOverlay::paintEvent(QPaintEvent*)
{
	// Deckt alles ab, auch Bilder laufender Sitzungen.
	QPainter p(this);
	p.fillRect(rect(), palette().window());
}

bool UnlockOverlay::eventFilter(QObject* o, QEvent* e)
{
	if (o == parentWidget() && e->type() == QEvent::Resize && isVisible())
		setGeometry(parentWidget()->rect());
	return QWidget::eventFilter(o, e);
}

// ---------------------------------------------------------------- BulkAddTab

BulkAddTab::BulkAddTab(RjBackend* backend, const QString& parentId, QWidget* parent)
  : ToolTab(parent)
  , m_backend(backend)
  , m_parent(parentId)
{
	setProperty("editor", true);
	setObjectName(QStringLiteral("bulkAddTab"));
	const QJsonObject info = parse(edit({ { QStringLiteral("op"), QStringLiteral("editor") }, { QStringLiteral("id"), parentId } }));
	if (m_parent.isEmpty())
		m_parent = info.value(QStringLiteral("id")).toString();
	const QJsonObject cred = info.value(QStringLiteral("credential")).toObject();
	auto* outer = new QVBoxLayout(this);
	QString folderName = info.value(QStringLiteral("name")).toString();
	if (folderName.isEmpty())
		folderName = rjText(backend, "bulk.root");
	auto* head = new QLabel(rjText(backend, "bulk.heading").arg(folderName), this);
	head->setObjectName(QStringLiteral("heading"));
	outer->addWidget(head);
	auto* split = new QSplitter(Qt::Vertical, this);
	outer->addWidget(split, 1);

	auto* left = new QWidget(split);
	auto* top = new QHBoxLayout(left);
	auto* hostsCol = new QVBoxLayout;
	auto* f = new QFormLayout;
	top->addLayout(hostsCol, 2);
	top->addLayout(f, 3);
	m_kind = new QComboBox(left);
	m_kind->setObjectName(QStringLiteral("bulkKind"));
	for (const char* k : { "rdp", "ssh", "vnc", "web", "proxmox", "hyperv", "psrp", "telnet", "serial", "files" })
		m_kind->addItem(rjText(backend, (QByteArray("add.") + k).constData()).remove(QLatin1Char('&')), QString::fromLatin1(k));
	auto* kl = new QLabel(rjText(backend, "bulk.kind"), left);
	kl->setBuddy(m_kind);
	f->addRow(kl, m_kind);
	m_hosts = new RjPlainTextEdit(left);
	m_hosts->setObjectName(QStringLiteral("bulkHosts"));
	m_hosts->setTabChangesFocus(true);
	m_hosts->setPlaceholderText(rjText(backend, "bulk.hosts.placeholder"));
	m_hosts->setAccessibleName(rjText(backend, "bulk.hosts").remove(QLatin1Char('&')));
	auto* hl = new QLabel(rjText(backend, "bulk.hosts"), left);
	hl->setBuddy(m_hosts);
	hostsCol->addWidget(hl);
	hostsCol->addWidget(m_hosts, 1);
	m_pattern = new QLineEdit(QStringLiteral("{host}"), left);
	m_pattern->setObjectName(QStringLiteral("bulkPattern"));
	m_pattern->setToolTip(rjText(backend, "bulk.pattern.tip"));
	auto* pl = new QLabel(rjText(backend, "bulk.pattern"), left);
	pl->setBuddy(m_pattern);
	f->addRow(pl, m_pattern);
	m_patternError = errorLabel(left);
	f->addRow(QString(), m_patternError);
	m_template = new QComboBox(left);
	m_template->setObjectName(QStringLiteral("bulkTemplate"));
	auto* tl = new QLabel(rjText(backend, "bulk.template"), left);
	tl->setBuddy(m_template);
	f->addRow(tl, m_template);

	auto* credBox = new QWidget(left);
	auto* cv = new QVBoxLayout(credBox);
	cv->setContentsMargins(0, 0, 0, 0);
	m_credMode = new QButtonGroup(credBox);
	const char* modes[][2] = { { "inherit", "edit.cred.inherit" }, { "none", "edit.cred.none" }, { "direct", "bulk.cred.direct" },
		                       { "entry", "edit.cred.entry" },     { "named", "edit.cred.named" } };
	int id = 0;
	for (auto& m : modes)
	{
		auto* r = new QRadioButton(rjText(backend, m[1]), credBox);
		r->setProperty("mode", QString::fromLatin1(m[0]));
		r->setObjectName(QStringLiteral("bulk_cred_") + QString::fromLatin1(m[0]));
		m_credMode->addButton(r, id++);
		cv->addWidget(r);
		const QString mode = QString::fromLatin1(m[0]);
		if (mode == QLatin1String("direct"))
		{
			m_directBox = new QWidget(credBox);
			auto* df = new QFormLayout(m_directBox);
			df->setContentsMargins(24, 0, 0, 0);
			m_user = new QLineEdit(m_directBox);
			m_password = new QLineEdit(m_directBox);
			m_password->setEchoMode(QLineEdit::Password);
			auto* ul = new QLabel(rjText(backend, "edit.cred.username"), m_directBox);
			ul->setBuddy(m_user);
			auto* pwl = new QLabel(rjText(backend, "edit.cred.password"), m_directBox);
			pwl->setBuddy(m_password);
			df->addRow(ul, m_user);
			df->addRow(pwl, m_password);
			cv->addWidget(m_directBox);
		}
		else if (mode == QLatin1String("entry"))
		{
			m_entryBox = new QWidget(credBox);
			auto* ef = new QFormLayout(m_entryBox);
			ef->setContentsMargins(24, 0, 0, 0);
			m_entry = new QComboBox(m_entryBox);
			for (const QJsonValue& e : cred.value(QStringLiteral("entries")).toArray())
			{
				const QJsonObject o = e.toObject();
				m_entry->addItem(o.value(QStringLiteral("title")).toString(), o.value(QStringLiteral("uuid")).toString());
			}
			auto* el = new QLabel(rjText(backend, "edit.cred.entry.label"), m_entryBox);
			el->setBuddy(m_entry);
			ef->addRow(el, m_entry);
			cv->addWidget(m_entryBox);
		}
		else if (mode == QLatin1String("named"))
		{
			m_namedBox = new QWidget(credBox);
			auto* nf = new QFormLayout(m_namedBox);
			nf->setContentsMargins(24, 0, 0, 0);
			m_named = new QComboBox(m_namedBox);
			m_named->setEditable(true);
			for (const QJsonValue& n : cred.value(QStringLiteral("names")).toArray())
				m_named->addItem(n.toString(), n.toString());
			auto* nl = new QLabel(rjText(backend, "edit.cred.named.label"), m_namedBox);
			nl->setBuddy(m_named);
			nf->addRow(nl, m_named);
			cv->addWidget(m_namedBox);
		}
	}
	m_credMode->button(0)->setChecked(true);
	if (!info.value(QStringLiteral("unlocked")).toBool())
		for (int i : { 2, 3 })
			m_credMode->button(i)->setEnabled(false);
	f->addRow(rjText(backend, "edit.cat.credentials"), credBox);

	auto* right = new QWidget(split);
	auto* rv = new QVBoxLayout(right);
	auto* prevLabel = new QLabel(rjText(backend, "bulk.preview"), right);
	m_preview = new QTableWidget(0, 4, right);
	m_preview->setObjectName(QStringLiteral("bulkPreview"));
	m_preview->setHorizontalHeaderLabels({ rjText(backend, "bulk.col.name"), rjText(backend, "bulk.col.host"), rjText(backend, "bulk.col.port"),
	                                       rjText(backend, "bulk.col.hints") });
	for (int c = 0; c < 3; ++c)
		m_preview->horizontalHeader()->setSectionResizeMode(c, QHeaderView::ResizeToContents);
	m_preview->horizontalHeader()->setSectionResizeMode(3, QHeaderView::Stretch);
	m_preview->setEditTriggers(QAbstractItemView::NoEditTriggers);
	m_preview->setSelectionBehavior(QAbstractItemView::SelectRows);
	m_preview->setWordWrap(true);
	m_preview->verticalHeader()->setVisible(true);
	m_preview->setAccessibleName(rjText(backend, "bulk.preview").remove(QLatin1Char('&')));
	prevLabel->setBuddy(m_preview);
	m_summary = new QLabel(right);
	m_summary->setObjectName(QStringLiteral("bulkSummary"));
	m_summary->setWordWrap(true);
	auto* buttons = new QHBoxLayout;
	m_create = new QPushButton(rjText(backend, "bulk.create"), right);
	m_create->setObjectName(QStringLiteral("bulkCreate"));
	m_create->setDefault(true);
	buttons->addStretch(1);
	buttons->addWidget(m_create);
	rv->addWidget(prevLabel);
	rv->addWidget(m_preview, 1);
	rv->addWidget(m_summary);
	rv->addLayout(buttons);
	split->setStretchFactor(0, 2);
	split->setStretchFactor(1, 3);

	m_timer = new QTimer(this);
	m_timer->setSingleShot(true);
	m_timer->setInterval(250);
	connect(m_timer, &QTimer::timeout, this, &BulkAddTab::refresh);
	auto later = [this] { m_timer->start(); };
	connect(m_hosts, &QPlainTextEdit::textChanged, this, later);
	connect(m_pattern, &QLineEdit::textChanged, this, later);
	connect(m_kind, &QComboBox::currentIndexChanged, this, [this] {
		fillTemplates();
		refresh();
	});
	connect(m_template, &QComboBox::currentIndexChanged, this, later);
	connect(m_credMode, &QButtonGroup::idToggled, this, [this](int, bool on) {
		if (on)
			updateCredentialMode();
	});
	connect(m_create, &QPushButton::clicked, this, &BulkAddTab::create);
	auto* sc = new QShortcut(QKeySequence(Qt::CTRL | Qt::Key_Return), this);
	connect(sc, &QShortcut::activated, this, &BulkAddTab::create);
	fillTemplates();
	updateCredentialMode();
	refresh();
}

QString BulkAddTab::edit(const QJsonObject& cmd) const
{
	return m_backend->edit(QString::fromUtf8(QJsonDocument(cmd).toJson(QJsonDocument::Compact)));
}

void BulkAddTab::fillTemplates()
{
	const QString kind = m_kind->currentData().toString();
	const QSignalBlocker block(m_template);
	m_template->clear();
	m_template->addItem(rjText(m_backend, "bulk.template.default"), QString());
	for (const QJsonValue& v : QJsonDocument::fromJson(edit({ { QStringLiteral("op"), QStringLiteral("templates") } }).toUtf8()).array())
	{
		const QJsonObject o = v.toObject();
		if (o.value(QStringLiteral("protocol")).toString() == kind)
			m_template->addItem(o.value(QStringLiteral("name")).toString() + (o.value(QStringLiteral("is_default")).toBool() ? QStringLiteral(" ★") : QString()),
			                    o.value(QStringLiteral("id")).toString());
	}
}

void BulkAddTab::updateCredentialMode()
{
	const QString mode = m_credMode->checkedButton() ? m_credMode->checkedButton()->property("mode").toString() : QString();
	m_directBox->setVisible(mode == QLatin1String("direct"));
	m_entryBox->setVisible(mode == QLatin1String("entry"));
	m_namedBox->setVisible(mode == QLatin1String("named"));
}

QJsonObject BulkAddTab::command(const QString& op) const
{
	QJsonObject c{ { QStringLiteral("op"), op },
		           { QStringLiteral("parent"), m_parent },
		           { QStringLiteral("kind"), m_kind->currentData().toString() },
		           { QStringLiteral("text"), m_hosts->toPlainText() },
		           { QStringLiteral("pattern"), m_pattern->text() } };
	if (!m_template->currentData().toString().isEmpty())
		c.insert(QStringLiteral("template"), m_template->currentData().toString());
	return c;
}

void BulkAddTab::refresh()
{
	m_timer->stop();
	const QJsonObject r = parse(edit(command(QStringLiteral("bulk_preview"))));
	m_preview->setRowCount(0);
	if (r.contains(QStringLiteral("error")))
	{
		setWarn(m_patternError, r.value(QStringLiteral("error")).toString());
		m_summary->clear();
		m_create->setEnabled(false);
		return;
	}
	setWarn(m_patternError, QString());
	const QJsonArray rows = r.value(QStringLiteral("rows")).toArray();
	m_preview->setRowCount(rows.size());
	QStringList lines;
	for (int i = 0; i < rows.size(); ++i)
	{
		const QJsonObject o = rows[i].toObject();
		const bool valid = o.value(QStringLiteral("valid")).toBool();
		QStringList notes;
		for (const QJsonValue& e : o.value(QStringLiteral("errors")).toArray())
			notes << QStringLiteral("✗ ") + e.toString();
		for (const QJsonValue& h : o.value(QStringLiteral("hints")).toArray())
			notes << QStringLiteral("ℹ ") + h.toString();
		if (notes.isEmpty())
			notes << rjText(m_backend, "bulk.row.ok");
		const QString cells[] = { o.value(QStringLiteral("name")).toString(), o.value(QStringLiteral("host")).toString(),
			                      QString::number(o.value(QStringLiteral("port")).toInt()), notes.join(QLatin1Char('\n')) };
		for (int c = 0; c < 4; ++c)
		{
			auto* it = new QTableWidgetItem(cells[c]);
			if (!valid)
			{
				QFont fnt = it->font();
				fnt.setBold(c == 3);
				it->setFont(fnt);
			}
			m_preview->setItem(i, c, it);
		}
		m_preview->setVerticalHeaderItem(i, new QTableWidgetItem(QString::number(o.value(QStringLiteral("line")).toInt())));
	}
	m_preview->resizeRowsToContents();
	const int valid = r.value(QStringLiteral("valid")).toInt();
	const int invalid = r.value(QStringLiteral("invalid")).toInt();
	m_summary->setText(rjText(m_backend, "bulk.summary").arg(valid).arg(invalid).arg(r.value(QStringLiteral("limit")).toInt()));
	m_create->setEnabled(valid > 0);
}

void BulkAddTab::create()
{
	refresh();
	if (!m_create->isEnabled())
		return;
	QJsonObject c = command(QStringLiteral("bulk_add"));
	const QString mode = m_credMode->checkedButton()->property("mode").toString();
	QJsonObject cred{ { QStringLiteral("mode"), mode } };
	if (mode == QLatin1String("direct"))
	{
		cred.insert(QStringLiteral("username"), m_user->text());
		// Kennwort byte-genau weitergeben; das Feld wird danach geleert.
		cred.insert(QStringLiteral("password"), m_password->text());
	}
	else if (mode == QLatin1String("entry"))
		cred.insert(QStringLiteral("entry"), m_entry->currentData().toString());
	else if (mode == QLatin1String("named"))
		cred.insert(QStringLiteral("name"), m_named->currentText());
	c.insert(QStringLiteral("credential"), cred);
	QString raw = QString::fromUtf8(QJsonDocument(c).toJson(QJsonDocument::Compact));
	const QJsonObject r = parse(m_backend->edit(raw));
	raw.fill(QLatin1Char(' '));
	if (r.contains(QStringLiteral("error")))
	{
		m_summary->setText(rjText(m_backend, "bulk.failed").arg(r.value(QStringLiteral("error")).toString()));
		return;
	}
	wipeSecrets();
	const int created = r.value(QStringLiteral("created")).toArray().size();
	// Ungültige Zeilen bleiben stehen, die Vorschau zeigt ihre Fehler.
	m_hosts->setPlainText(r.value(QStringLiteral("remaining")).toString());
	refresh();
	const QJsonObject saved = parse(edit({ { QStringLiteral("op"), QStringLiteral("save") } }));
	const QString msg = rjText(m_backend, "bulk.done").arg(created);
	m_summary->setText(saved.value(QStringLiteral("saved")).toBool() ? msg : msg + QStringLiteral(" ") + rjText(m_backend, "bulk.not_saved"));
	emit indexChanged();
	emit status(msg);
}

void BulkAddTab::wipeSecrets()
{
	QString t = m_password->text();
	t.fill(QLatin1Char(' '));
	m_password->clear();
}

// ---------------------------------------------------------------- SecurityBar

SecurityBar::SecurityBar(RjBackend* backend, QWidget* parent)
  : QFrame(parent)
  , m_backend(backend)
{
	setObjectName(QStringLiteral("securityBar"));
	setFrameShape(QFrame::StyledPanel);
	auto* lay = new QVBoxLayout(this);
	lay->setContentsMargins(8, 6, 8, 6);
	m_title = new QLabel(this);
	m_title->setObjectName(QStringLiteral("securityTitle"));
	m_title->setWordWrap(true);
	m_details = new QLabel(this);
	m_details->setObjectName(QStringLiteral("securityDetails"));
	m_details->setWordWrap(true);
	m_details->setTextFormat(Qt::RichText);
	m_details->setTextInteractionFlags(Qt::TextSelectableByMouse | Qt::TextSelectableByKeyboard);
	m_details->setFocusPolicy(Qt::StrongFocus);
	m_checked = new QCheckBox(rjText(backend, "security.checked"), this);
	m_checked->setObjectName(QStringLiteral("securityChecked"));
	m_countdown = new QLabel(this);
	auto* buttons = new QHBoxLayout;
	m_reject = new QPushButton(rjText(backend, "security.reject"), this);
	m_reject->setObjectName(QStringLiteral("securityReject"));
	m_reject->setDefault(true);
	m_reject->setAutoDefault(true);
	m_accept = new QPushButton(rjText(backend, "security.accept"), this);
	m_accept->setObjectName(QStringLiteral("securityAccept"));
	m_accept->setAutoDefault(false);
	// Knöpfe links unter dem Text: Sie bleiben sichtbar, auch wenn der Tab schmal ist.
	buttons->addWidget(m_accept);
	buttons->addWidget(m_reject);
	buttons->addWidget(m_countdown, 1);
	lay->addWidget(m_title);
	lay->addWidget(m_details);
	lay->addWidget(m_checked);
	lay->addLayout(buttons);
	m_timer = new QTimer(this);
	m_timer->setInterval(1000);
	connect(m_timer, &QTimer::timeout, this, &SecurityBar::tick);
	connect(m_reject, &QPushButton::clicked, this, [this] { finish(false); });
	connect(m_accept, &QPushButton::clicked, this, [this] { finish(true); });
	connect(m_checked, &QCheckBox::toggled, m_accept, &QPushButton::setEnabled);
	hide();
}

void SecurityBar::showQuestion(int q, const QJsonObject& e, std::function<void(bool)> done)
{
	m_queue.append({ q, e, std::move(done) });
	if (m_current < 0)
		next();
}

void SecurityBar::next()
{
	if (m_queue.isEmpty())
	{
		m_current = -1;
		m_timer->stop();
		hide();
		return;
	}
	const Pending p = m_queue.takeFirst();
	m_current = p.q;
	m_done = p.done;
	const QJsonObject info = p.e.value(QStringLiteral("info")).toObject();
	const QString previous = info.value(QStringLiteral("previous")).toString();
	const bool changed = !previous.isEmpty();
	setProperty("changed", changed);
	style()->unpolish(this);
	style()->polish(this);
	m_title->setText((changed ? QStringLiteral("⚠ ") : QString()) + p.e.value(QStringLiteral("text")).toString());
	const QString fp = info.value(QStringLiteral("fingerprint")).toString();
	QString html;
	auto row = [&](const char* label, const QString& value, bool mono) {
		html += QStringLiteral("<tr><td style='padding-right:12px'>%1</td><td>%2</td></tr>")
		          .arg(rjText(m_backend, label).toHtmlEscaped(),
		               mono ? QStringLiteral("<code>") + value.toHtmlEscaped() + QStringLiteral("</code>") : value.toHtmlEscaped());
	};
	// Lange Fingerabdrücke in Zeilen umbrechen (16 Bytes bzw. 32 Zeichen je Zeile), damit die Leiste
	// nie breiter als der Tab wird.
	auto wrapped = [](const QString& v) {
		QStringList lines;
		const QStringList parts = v.split(QLatin1Char(':'));
		if (parts.size() > 16)
			for (int i = 0; i < parts.size(); i += 16)
				lines << parts.mid(i, 16).join(QLatin1Char(':'));
		else
			for (int i = 0; i < v.size(); i += 32)
				lines << v.mid(i, 32);
		QStringList esc;
		for (const QString& l : lines)
			esc << l.toHtmlEscaped();
		return QStringLiteral("<code>") + esc.join(QStringLiteral("<br>")) + QStringLiteral("</code>");
	};
	auto fpRow = [&](const char* label, const QString& value) {
		html += QStringLiteral("<tr><td style='padding-right:12px' valign='top'>%1</td><td>%2</td></tr>").arg(rjText(m_backend, label).toHtmlEscaped(), wrapped(value));
	};
	if (!fp.isEmpty())
	{
		const QString host = info.value(QStringLiteral("host")).toString();
		const int port = info.value(QStringLiteral("port")).toInt();
		if (!host.isEmpty())
			row("security.host", port > 0 ? host + QLatin1Char(':') + QString::number(port) : host, false);
		row("security.key_type", info.value(QStringLiteral("key_type")).toString(), true);
		fpRow(changed ? "security.fingerprint.new" : "security.fingerprint", fp);
		if (changed)
			fpRow("security.fingerprint.old", previous);
		html = QStringLiteral("<table>") + html + QStringLiteral("</table>");
	}
	else
		html = p.e.value(QStringLiteral("detail")).toString().toHtmlEscaped().replace(QLatin1Char('\n'), QStringLiteral("<br>"));
	m_details->setText(html);
	m_details->setAccessibleDescription(p.e.value(QStringLiteral("detail")).toString());
	// Geänderter Schlüssel: Annehmen erst nach ausdrücklicher Bestätigung.
	m_checked->setChecked(false);
	m_checked->setVisible(changed);
	m_accept->setEnabled(!changed);
	m_left = p.e.value(QStringLiteral("timeout_secs")).toInt();
	tick();
	if (m_left > 0)
		m_timer->start();
	show();
	m_reject->setFocus();
}

void SecurityBar::tick()
{
	if (m_current < 0)
		return;
	if (m_timer->isActive())
		--m_left;
	if (m_left <= 0 && m_timer->isActive())
	{
		finish(false);
		return;
	}
	m_countdown->setText(m_left > 0 ? rjText(m_backend, "security.countdown").arg(m_left) : QString());
}

void SecurityBar::finish(bool accept)
{
	auto done = m_done;
	m_done = nullptr;
	m_current = -1;
	m_timer->stop();
	if (done)
		done(accept);
	next();
}

void SecurityBar::closeQuestion(int q, const QString& reason)
{
	for (int i = 0; i < m_queue.size(); ++i)
		if (m_queue[i].q == q)
		{
			m_queue.removeAt(i);
			return;
		}
	if (q != m_current)
		return;
	m_done = nullptr;
	m_current = -1;
	m_timer->stop();
	emit closedWithoutAnswer(reason);
	next();
}

void SecurityBar::rejectAll()
{
	while (m_current >= 0)
		finish(false);
}

void SecurityBar::keyPressEvent(QKeyEvent* e)
{
	if (e->key() == Qt::Key_Escape && m_current >= 0)
	{
		finish(false);
		return;
	}
	QFrame::keyPressEvent(e);
}

// ----------------------------------------------------------- ConnectPromptTab

ConnectPromptTab::ConnectPromptTab(RjBackend* backend, const QString& targetId, const QString& title, QWidget* parent)
  : ToolTab(parent)
  , m_target(targetId)
  , m_title(title)
{
	setObjectName(QStringLiteral("connectPromptTab"));
	auto* lay = new QVBoxLayout(this);
	auto* head = new QLabel(rjText(backend, "prompt.heading").arg(title), this);
	head->setObjectName(QStringLiteral("heading"));
	m_message = new QLabel(this);
	m_message->setWordWrap(true);
	m_message->hide();
	m_bar = new ActionBar(backend, this);
	m_security = new SecurityBar(backend, this);
	lay->addWidget(head);
	lay->addWidget(m_message);
	lay->addWidget(m_security);
	lay->addStretch(1);
}

void ConnectPromptTab::setMessage(const QString& text)
{
	m_message->setText(text);
	m_message->setVisible(!text.isEmpty());
}

void ConnectPromptTab::wipeSecrets()
{
	m_security->rejectAll();
	m_bar->dismiss();
}

// ------------------------------------------------------------------ ImportTab

namespace {

// Aufklappbarer Bereich: Kopfzeile mit Pfeil, darunter der Inhalt.
QWidget* makeFold(const QString& title, QWidget* body, bool open, QWidget* parent)
{
	auto* box = new QWidget(parent);
	auto* l = new QVBoxLayout(box);
	l->setContentsMargins(0, 0, 0, 0);
	l->setSpacing(2);
	auto* btn = new QToolButton(box);
	btn->setText(title);
	btn->setCheckable(true);
	btn->setChecked(open);
	btn->setAutoRaise(true);
	btn->setToolButtonStyle(Qt::ToolButtonTextBesideIcon);
	btn->setArrowType(open ? Qt::DownArrow : Qt::RightArrow);
	QFont f = btn->font();
	f.setBold(true);
	btn->setFont(f);
	body->setParent(box);
	body->setVisible(open);
	QObject::connect(btn, &QToolButton::toggled, body, [btn, body](bool on) {
		body->setVisible(on);
		btn->setArrowType(on ? Qt::DownArrow : Qt::RightArrow);
	});
	l->addWidget(btn, 0, Qt::AlignLeft);
	l->addWidget(body);
	return box;
}

QListWidget* makeList(const QStringList& lines, const QString& accessibleName, QWidget* parent)
{
	auto* list = new QListWidget(parent);
	list->addItems(lines);
	list->setFixedHeight(qMin(220, list->sizeHintForRow(0) * int(lines.size()) + 2 * list->frameWidth() + 4));
	list->setAccessibleName(accessibleName);
	list->setEditTriggers(QAbstractItemView::NoEditTriggers);
	list->setWordWrap(true);
	return list;
}

} // namespace

ImportTab::ImportTab(RjBackend* backend, const QString& path, const QJsonObject& report, const QString& summary, QWidget* parent)
  : ToolTab(parent)
{
	setObjectName(QStringLiteral("importTab"));
	auto* lay = new QVBoxLayout(this);
	auto* head = new QLabel(rjText(backend, "import.heading").arg(path), this);
	head->setObjectName(QStringLiteral("heading"));
	head->setWordWrap(true);
	lay->addWidget(head);

	const auto num = [&report](const char* key) { return report.value(QLatin1String(key)).toInt(); };
	const auto strings = [](const QJsonArray& a) {
		QStringList out;
		for (const QJsonValue& v : a)
			out << v.toString();
		return out;
	};
	int withoutPassword = 0;

	if (report.isEmpty())
	{
		// Ohne strukturierten Bericht: der Text als Ganzes.
		auto* text = new RjPlainTextEdit(summary, this);
		text->setObjectName(QStringLiteral("importSummary"));
		text->setReadOnly(true);
		text->setAccessibleName(rjText(backend, "import.summary"));
		lay->addWidget(text, 1);
	}
	else
	{
		// Zahlenkopf.
		auto* counts = new QLabel(rjText(backend, "import.counts").arg(num("folders")).arg(num("targets")).arg(num("credentials_in_source")).arg(num("credentials_unique")).arg(num("references")), this);
		counts->setObjectName(QStringLiteral("importCounts"));
		counts->setWordWrap(true);
		lay->addWidget(counts);

		// Hinweisleiste: Kennwörter, die nicht mitkommen, stehen ganz oben.
		const QJsonArray entries = report.value(QStringLiteral("encrypted_entries")).toArray();
		withoutPassword = num("encrypted_passwords");
		if (withoutPassword > 0)
		{
			auto* notice = new QFrame(this);
			notice->setObjectName(QStringLiteral("importNotice"));
			notice->setFrameShape(QFrame::StyledPanel);
			notice->setStyleSheet(QStringLiteral("QFrame#importNotice { background: #fff4ce; border: 1px solid #c79100; border-radius: 4px; } "
			                                     "QFrame#importNotice QLabel { color: #3d2c00; background: transparent; }"));
			auto* nl = new QVBoxLayout(notice);
			auto* title = new QLabel(rjText(backend, "import.notice.title").arg(withoutPassword), notice);
			QFont f = title->font();
			f.setBold(true);
			title->setFont(f);
			auto* body = new QLabel(rjText(backend, "import.notice.body"), notice);
			body->setWordWrap(true);
			nl->addWidget(title);
			nl->addWidget(body);
			notice->setAccessibleName(title->text());
			lay->addWidget(notice);
		}

		// Einklappbare Bereiche.
		QStringList passwordLines;
		for (const QJsonValue& v : entries)
		{
			const QJsonArray pair = v.toArray();
			const bool credential = pair.at(0).toString() == QLatin1String("credential");
			passwordLines << QStringLiteral("%1 „%2“").arg(rjText(backend, credential ? "import.kind.credential" : "import.kind.target"), pair.at(1).toString());
		}
		QStringList skipped;
		for (const QJsonValue& v : report.value(QStringLiteral("skipped")).toArray())
			skipped << QStringLiteral("%1: %2").arg(v.toArray().at(0).toString(), v.toArray().at(1).toString());
		const QStringList warnings = strings(report.value(QStringLiteral("warnings")).toArray());
		QStringList unknown;
		for (const QJsonValue& v : report.value(QStringLiteral("unknown_fields")).toArray())
			unknown << QStringLiteral("%1 (%2×)").arg(v.toArray().at(0).toString()).arg(v.toArray().at(1).toInt());

		struct Section { const char* key; QStringList lines; bool open; };
		const Section sections[] = {
			{ "import.fold.passwords", passwordLines, true },
			{ "import.fold.warnings", warnings, warnings.size() <= 5 },
			{ "import.fold.skipped", skipped, false },
			{ "import.fold.unknown", unknown, false },
		};
		for (const Section& sec : sections)
		{
			if (sec.lines.isEmpty())
				continue;
			const QString title = rjText(backend, sec.key).arg(sec.lines.size());
			lay->addWidget(makeFold(title, makeList(sec.lines, title, this), sec.open, this));
		}
		lay->addStretch(1);
	}

	auto* buttons = new QHBoxLayout;
	auto* apply = new QPushButton(rjText(backend, "import.apply"), this);
	apply->setObjectName(QStringLiteral("importApply"));
	auto* cancel = new QPushButton(rjText(backend, "bar.cancel"), this);
	if (withoutPassword > 0)
	{
		auto* hint = new QLabel(rjText(backend, "import.apply.hint").arg(withoutPassword), this);
		hint->setObjectName(QStringLiteral("importApplyHint"));
		buttons->addWidget(hint);
	}
	buttons->addStretch(1);
	buttons->addWidget(apply);
	buttons->addWidget(cancel);
	lay->addLayout(buttons);
	connect(apply, &QPushButton::clicked, this, [this, backend] {
		emit status(backend->importApply());
		emit indexChanged();
		emit closeRequested();
	});
	connect(cancel, &QPushButton::clicked, this, &ToolTab::closeRequested);
}

// ---------------------------------------------------------------- PatchdayTab

PatchdayTab::PatchdayTab(RjBackend* backend, const QStringList& ids, QWidget* parent)
  : ToolTab(parent)
  , m_backend(backend)
  , m_ids(ids)
{
	setObjectName(QStringLiteral("patchdayTab"));
	auto* lay = new QVBoxLayout(this);
	m_table = new QTableWidget(0, 5, this);
	m_table->setHorizontalHeaderLabels({ rjText(backend, "patch.col.target"), rjText(backend, "patch.col.state"), rjText(backend, "patch.col.count"),
	                                     rjText(backend, "patch.col.progress"), QString() });
	m_table->horizontalHeader()->setSectionResizeMode(0, QHeaderView::Stretch);
	m_table->horizontalHeader()->setSectionResizeMode(1, QHeaderView::Stretch);
	m_table->setSelectionBehavior(QAbstractItemView::SelectRows);
	m_table->setEditTriggers(QAbstractItemView::NoEditTriggers);
	m_table->verticalHeader()->setDefaultSectionSize(30);
	m_table->setAccessibleName(rjText(backend, "patch.title"));
	m_log = new RjPlainTextEdit(this);
	m_log->setReadOnly(true);
	m_log->setMaximumHeight(160);
	m_log->setAccessibleName(rjText(backend, "patch.log"));
	m_bar = new ActionBar(backend, this);
	auto* buttons = new QHBoxLayout;
	auto* run = new QPushButton(rjText(backend, "patch.run"), this);
	run->setObjectName(QStringLiteral("patchRun"));
	auto* cancel = new QPushButton(rjText(backend, "patch.cancel_target"), this);
	buttons->addStretch(1);
	buttons->addWidget(run);
	buttons->addWidget(cancel);
	auto* hint = new QLabel(rjText(backend, "patch.dry_run"), this);
	hint->setWordWrap(true);
	lay->addWidget(hint);
	lay->addWidget(m_table, 1);
	lay->addWidget(m_log);
	lay->addLayout(buttons);
	connect(run, &QPushButton::clicked, this, [this] {
		m_bar->ask(m_ids.size() == 1 ? rjText(m_backend, "patch.run.confirm.one") : rjText(m_backend, "patch.run.confirm").arg(m_ids.size()), { rjText(m_backend, "patch.run.button") }, [this](int i) {
			if (i == 0)
				emit status(m_backend->startPatchday(QString::fromUtf8(QJsonDocument(QJsonArray::fromStringList(m_ids)).toJson(QJsonDocument::Compact)), true));
		});
	});
	auto cancelCurrent = [this] {
		const int r = m_table->currentRow();
		if (r >= 0)
			cancelRow(r);
	};
	connect(cancel, &QPushButton::clicked, this, cancelCurrent);
	auto* del = new QShortcut(QKeySequence(Qt::Key_Delete), m_table);
	del->setContext(Qt::WidgetShortcut);
	connect(del, &QShortcut::activated, this, cancelCurrent);
	connect(m_table, &QTableWidget::currentCellChanged, this, [this] {
		m_version = 0;
		refresh();
	});
	m_timer = new QTimer(this);
	connect(m_timer, &QTimer::timeout, this, &PatchdayTab::refresh);
	m_timer->start(250);
	refresh();
}

void PatchdayTab::cancelRow(int r)
{
	if (auto* it = m_table->item(r, 0))
		m_backend->cancelPatchTarget(it->data(Qt::UserRole).toString());
	m_version = 0;
	refresh();
}

void PatchdayTab::refresh()
{
	QElapsedTimer t;
	t.start();
	const QString selected =
	  m_table->currentRow() >= 0 && m_table->item(m_table->currentRow(), 0) ? m_table->item(m_table->currentRow(), 0)->data(Qt::UserRole).toString() : QString();
	QJsonObject cmd{ { QStringLiteral("op"), QStringLiteral("patchday") }, { QStringLiteral("since"), double(m_version) } };
	if (!selected.isEmpty())
		cmd.insert(QStringLiteral("selected"), selected);
	const QJsonObject v = parse(m_backend->edit(QString::fromUtf8(QJsonDocument(cmd).toJson(QJsonDocument::Compact))));
	if (v.value(QStringLiteral("unchanged")).toBool())
		return;
	m_version = qint64(v.value(QStringLiteral("version")).toDouble());
	const QJsonArray rows = v.value(QStringLiteral("rows")).toArray();
	if (m_table->rowCount() != rows.size())
		m_table->setRowCount(rows.size());
	for (int i = 0; i < rows.size(); ++i)
	{
		const QJsonObject r = rows[i].toObject();
		// Nur geänderte Zellen anfassen: ruhiges Bild auch bei vielen Zielen.
		auto set = [&](int col, const QString& text) {
			auto* it = m_table->item(i, col);
			if (!it)
			{
				it = new QTableWidgetItem;
				m_table->setItem(i, col, it);
			}
			if (it->text() != text)
				it->setText(text);
			return it;
		};
		set(0, r.value(QStringLiteral("name")).toString())->setData(Qt::UserRole, r.value(QStringLiteral("target")).toString());
		QString state = r.value(QStringLiteral("label")).toString();
		if (r.value(QStringLiteral("detail")).isString())
			state += QStringLiteral(": ") + r.value(QStringLiteral("detail")).toString();
		else if (r.value(QStringLiteral("last")).isString())
			state += QStringLiteral(" – ") + r.value(QStringLiteral("last")).toString();
		set(1, state);
		set(2, r.value(QStringLiteral("count")).isNull() ? QString() : QString::number(r.value(QStringLiteral("count")).toInt()));
		auto* bar = qobject_cast<QProgressBar*>(m_table->cellWidget(i, 3));
		if (!bar)
		{
			bar = new QProgressBar(m_table);
			m_table->setCellWidget(i, 3, bar);
		}
		if (bar->value() != r.value(QStringLiteral("percent")).toInt())
			bar->setValue(r.value(QStringLiteral("percent")).toInt());
		auto* stop = qobject_cast<QPushButton*>(m_table->cellWidget(i, 4));
		if (!stop)
		{
			stop = new QPushButton(rjText(m_backend, "bar.cancel"), m_table);
			stop->setAccessibleName(rjText(m_backend, "bar.cancel") + QStringLiteral(": ") + r.value(QStringLiteral("name")).toString());
			connect(stop, &QPushButton::clicked, this, [this, i] { cancelRow(i); });
			m_table->setCellWidget(i, 4, stop);
		}
		stop->setEnabled(!r.value(QStringLiteral("finished")).toBool());
		if (r.contains(QStringLiteral("log")))
		{
			QStringList log;
			for (const QJsonValue& l : r.value(QStringLiteral("log")).toArray())
				log << l.toString();
			if (m_log->toPlainText() != log.join(QLatin1Char('\n')))
				m_log->setPlainText(log.join(QLatin1Char('\n')));
		}
	}
	++refreshes;
	maxRefreshMs = qMax(maxRefreshMs, t.elapsed());
}

// ---------- CertCheckTab ----------

LoginTab::LoginTab(RjBackend* backend, const QString& id, const QString& folder, QWidget* parent)
  : ToolTab(parent)
  , m_backend(backend)
  , m_id(id)
{
	auto T = [backend](const char* k) { return backend->text(QString::fromLatin1(k)); };
	setObjectName(QStringLiteral("loginTab"));
	auto* lay = new QVBoxLayout(this);
	lay->setContentsMargins(12, 8, 12, 12);
	lay->setSpacing(10);
	// Kopfkarte: Name der Anmeldung, Kurzzeile, Knöpfe.
	QVBoxLayout* in = nullptr;
	auto* head = rjui::card(this, &in);
	auto* hh = new QHBoxLayout;
	hh->setSpacing(12);
	m_icon = new QLabel(head);
	m_icon->setFixedSize(36, 36);
	hh->addWidget(m_icon, 0, Qt::AlignTop);
	auto* hv = new QVBoxLayout;
	hv->setSpacing(2);
	m_headTitle = new QLabel(head);
	QFont tf = m_headTitle->font();
	tf.setPointSizeF(tf.pointSizeF() * 1.3);
	tf.setBold(true);
	m_headTitle->setFont(tf);
	m_used = new QLabel(head);
	m_used->setObjectName(QStringLiteral("rjMuted"));
	m_used->setWordWrap(true);
	hv->addWidget(m_headTitle);
	hv->addWidget(m_used);
	hh->addLayout(hv, 1);
	m_delete = new QPushButton(T("login.delete"), head);
	auto* close = new QPushButton(T("edit.discard"), head);
	auto* save = new QPushButton(T("edit.save"), head);
	save->setDefault(true);
	hh->addWidget(m_delete, 0, Qt::AlignTop);
	hh->addWidget(close, 0, Qt::AlignTop);
	hh->addWidget(save, 0, Qt::AlignTop);
	in->addLayout(hh);
	auto* info = new QLabel(T("login.info"), head);
	info->setObjectName(QStringLiteral("rjMuted"));
	info->setWordWrap(true);
	in->addWidget(info);
	lay->addWidget(head);
	// Karte mit den Feldern.
	auto* body = rjui::card(this, &in);
	in->addWidget(rjui::section(T("edit.cat.credentials"), body));
	auto* form = new QFormLayout;
	m_name = new QLineEdit(body);
	m_folder = new QComboBox(body);
	m_user = new QLineEdit(body);
	m_user->setPlaceholderText(T("login.user.hint"));
	m_password = new QLineEdit(body);
	m_password->setEchoMode(QLineEdit::Password);
	m_password->setObjectName(QStringLiteral("passwordField"));
	form->addRow(T("login.name"), m_name);
	form->addRow(T("login.folder"), m_folder);
	form->addRow(T("edit.cred.username"), m_user);
	form->addRow(T("edit.cred.password"), m_password);
	in->addLayout(form);
	m_error = new QLabel(body);
	m_error->setObjectName(QStringLiteral("fieldError"));
	m_error->setWordWrap(true);
	in->addWidget(m_error);
	lay->addWidget(body);
	lay->addStretch(1);
	connect(save, &QPushButton::clicked, this, [this] { this->save(); });
	connect(close, &QPushButton::clicked, this, [this] { emit closeRequested(); });
	connect(m_delete, &QPushButton::clicked, this, [this] { remove(); });
	connect(m_name, &QLineEdit::textChanged, this, [this](const QString& t) {
		m_headTitle->setText(t.trimmed().isEmpty() ? m_backend->text(QStringLiteral("login.title.new")) : t);
		emit titleChanged();
	});
	connect(m_name, &QLineEdit::returnPressed, this, [this] { this->save(); });
	load(folder);
}

QString LoginTab::edit(const QJsonObject& cmd) const
{
	return m_backend->edit(QString::fromUtf8(QJsonDocument(cmd).toJson(QJsonDocument::Compact)));
}

void LoginTab::load(const QString& folder)
{
	auto T = [this](const char* k) { return m_backend->text(QString::fromLatin1(k)); };
	const QJsonObject r = parse(edit({ { QStringLiteral("op"), QStringLiteral("logins") } }));
	m_folder->clear();
	m_folder->addItem(T("login.folder.root"), r.value(QStringLiteral("root")).toString());
	for (const QJsonValue& f : r.value(QStringLiteral("folders")).toArray())
	{
		const QJsonObject o = f.toObject();
		if (o.value(QStringLiteral("id")).toString() != r.value(QStringLiteral("root")).toString())
			m_folder->addItem(o.value(QStringLiteral("path")).toString(), o.value(QStringLiteral("id")).toString());
	}
	QJsonObject me;
	for (const QJsonValue& l : r.value(QStringLiteral("logins")).toArray())
		if (l.toObject().value(QStringLiteral("id")).toString() == m_id)
			me = l.toObject();
	const bool existing = !me.isEmpty();
	if (!existing)
		m_id.clear();
	m_name->setText(me.value(QStringLiteral("name")).toString());
	m_user->setText(me.value(QStringLiteral("username")).toString());
	const QString f = existing ? me.value(QStringLiteral("folder")).toString() : folder;
	m_folder->setCurrentIndex(qMax(0, m_folder->findData(f)));
	m_password->clear();
	m_password->setPlaceholderText(existing ? T("edit.cred.password.keep") : QString());
	m_delete->setVisible(existing);
	const int used = me.value(QStringLiteral("used")).toInt();
	{
		QStringList parts;
		if (!m_user->text().isEmpty())
			parts << m_user->text();
		parts << m_folder->currentText();
		parts << (existing ? T("login.used.short").arg(used) : T("login.new.info"));
		m_delete->setToolTip(T("login.used").arg(used));
		m_used->setText(parts.join(QStringLiteral(" · ")));
	}
	m_headTitle->setText(m_name->text().trimmed().isEmpty() ? T("login.title.new") : m_name->text());
	const bool unlocked = r.value(QStringLiteral("unlocked")).toBool();
	m_error->setText(unlocked ? QString() : T("edit.cred.locked"));
	for (QWidget* w : { static_cast<QWidget*>(m_user), static_cast<QWidget*>(m_password) })
		w->setEnabled(unlocked);
	if (m_name->text().isEmpty())
		m_name->setFocus();
}

void LoginTab::setName(const QString& name)
{
	m_name->setText(name);
	m_headTitle->setText(name);
	emit titleChanged();
}

void LoginTab::save()
{
	QJsonObject cmd{ { QStringLiteral("op"), QStringLiteral("login_save") }, { QStringLiteral("name"), m_name->text() },
		             { QStringLiteral("folder"), m_folder->currentData().toString() }, { QStringLiteral("username"), m_user->text() } };
	if (!m_id.isEmpty())
		cmd.insert(QStringLiteral("id"), m_id);
	// Kennwort unverändert (kein Trimmen); leer heißt „unverändert lassen“.
	if (!m_password->text().isEmpty())
		cmd.insert(QStringLiteral("password"), m_password->text());
	const QJsonObject r = parse(edit(cmd));
	if (r.contains(QStringLiteral("error")))
	{
		m_error->setText(r.value(QStringLiteral("error")).toString());
		return;
	}
	m_id = r.value(QStringLiteral("id")).toString();
	// Gespeichert: in die Schlüsseldatenbank schreiben wie beim Speichern eines Ziels.
	edit({ { QStringLiteral("op"), QStringLiteral("save") } });
	emit indexChanged();
	emit status(m_backend->text(QStringLiteral("login.saved")).arg(m_name->text()));
	// Gespeichert: Tab schließen (wie die Einstellungen).
	emit closeRequested();
}

void LoginTab::remove()
{
	if (m_id.isEmpty())
		return;
	const QJsonObject r = parse(edit({ { QStringLiteral("op"), QStringLiteral("login_delete") }, { QStringLiteral("id"), m_id } }));
	if (r.contains(QStringLiteral("error")))
	{
		m_error->setText(r.value(QStringLiteral("error")).toString());
		return;
	}
	edit({ { QStringLiteral("op"), QStringLiteral("save") } });
	emit indexChanged();
	emit status(m_backend->text(QStringLiteral("login.deleted")).arg(m_name->text()));
	emit closeRequested();
}

QString LoginTab::tabTitle() const
{
	const QString n = m_name ? m_name->text().trimmed() : QString();
	return n.isEmpty() ? m_backend->text(QStringLiteral("login.title")) : m_backend->text(QStringLiteral("login.tab")).arg(n);
}

void LoginTab::setIcon(const QIcon& icon)
{
	m_icon->setPixmap(icon.pixmap(32, 32));
}

void LoginTab::wipeSecrets()
{
	m_password->clear();
}

CertCheckTab::CertCheckTab(RjBackend* backend, const QStringList& ids, QWidget* parent)
  : ToolTab(parent)
  , m_backend(backend)
  , m_ids(ids)
{
	auto T = [backend](const char* k) { return backend->text(QString::fromLatin1(k)); };
	setObjectName(QStringLiteral("certCheckTab"));
	auto* lay = new QVBoxLayout(this);
	auto* head = new QLabel(T("certcheck.title"), this);
	head->setObjectName(QStringLiteral("heading"));
	lay->addWidget(head);
	auto* info = new QLabel(T("certcheck.info"), this);
	info->setWordWrap(true);
	lay->addWidget(info);
	m_table = new QTableWidget(0, 6, this);
	m_table->setHorizontalHeaderLabels({ T("certcheck.col.target"), T("certcheck.col.protocol"), T("certcheck.col.address"), T("certcheck.col.kind"),
	                                     T("certcheck.col.fingerprint"), T("certcheck.col.state") });
	m_table->setEditTriggers(QAbstractItemView::NoEditTriggers);
	m_table->setSelectionBehavior(QAbstractItemView::SelectRows);
	m_table->verticalHeader()->hide();
	for (int c = 0; c < 4; ++c)
		m_table->horizontalHeader()->setSectionResizeMode(c, QHeaderView::ResizeToContents);
	m_table->horizontalHeader()->setSectionResizeMode(4, QHeaderView::Interactive);
	m_table->horizontalHeader()->setSectionResizeMode(5, QHeaderView::Stretch);
	m_table->setColumnWidth(4, 420);
	lay->addWidget(m_table, 1);
	m_state = new QLabel(this);
	m_state->setWordWrap(true);
	m_state->setTextInteractionFlags(Qt::TextSelectableByMouse | Qt::TextSelectableByKeyboard);
	lay->addWidget(m_state);
	auto* row = new QHBoxLayout;
	m_accept = new QPushButton(T("certcheck.accept"), this);
	m_again = new QPushButton(T("certcheck.again"), this);
	auto* close = new QPushButton(T("certcheck.close"), this);
	m_ext = new QCheckBox(T("certcheck.extensions"), this);
	m_ext->setObjectName(QStringLiteral("certcheckExtensions"));
	m_ext->setToolTip(T("certcheck.extensions.tip"));
	row->addWidget(m_accept);
	row->addWidget(m_again);
	row->addWidget(m_ext);
	row->addStretch(1);
	row->addWidget(close);
	lay->addLayout(row);
	connect(m_accept, &QPushButton::clicked, this, &CertCheckTab::acceptNew);
	connect(m_again, &QPushButton::clicked, this, &CertCheckTab::start);
	connect(m_ext, &QCheckBox::toggled, this, [this] {
		if (m_again->isEnabled())
			start();
	});
	connect(close, &QPushButton::clicked, this, &ToolTab::closeRequested);
	start();
}

QString CertCheckTab::edit(const QJsonObject& cmd) const
{
	return m_backend->edit(QString::fromUtf8(QJsonDocument(cmd).toJson(QJsonDocument::Compact)));
}

void CertCheckTab::start()
{
	m_table->setRowCount(0);
	m_accept->setEnabled(false);
	const QJsonObject r = parse(edit({ { QStringLiteral("op"), QStringLiteral("cert_check_start") }, { QStringLiteral("ids"), QJsonArray::fromStringList(m_ids) }, { QStringLiteral("extensions"), m_ext && m_ext->isChecked() } }));
	if (r.contains(QStringLiteral("error")))
	{
		m_state->setText(r.value(QStringLiteral("error")).toString());
		m_again->setEnabled(true);
		return;
	}
	m_again->setEnabled(false);
	const int total = r.value(QStringLiteral("count")).toInt();
	m_state->setText(m_backend->text(QStringLiteral("certcheck.busy")).arg(0).arg(total));
	if (!m_progress)
	{
		m_progress = new QTimer(this);
		m_progress->setInterval(500);
		connect(m_progress, &QTimer::timeout, this, [this] {
			const QJsonObject p = parse(edit({ { QStringLiteral("op"), QStringLiteral("cert_check_progress") } }));
			m_state->setText(m_backend->text(QStringLiteral("certcheck.busy")).arg(p.value(QStringLiteral("done")).toInt()).arg(p.value(QStringLiteral("total")).toInt()));
		});
	}
	m_progress->start();
}

void CertCheckTab::handleResult(const QJsonObject& r)
{
	if (m_progress)
		m_progress->stop();
	m_again->setEnabled(true);
	fill(r.value(QStringLiteral("rows")).toArray());
}

void CertCheckTab::fill(const QJsonArray& rows)
{
	auto T = [this](const char* k) { return m_backend->text(QString::fromLatin1(k)); };
	m_table->setRowCount(rows.size());
	QMap<QString, int> count;
	for (int i = 0; i < rows.size(); ++i)
	{
		const QJsonObject o = rows.at(i).toObject();
		const QString state = o.value(QStringLiteral("state")).toString();
		const QString detail = o.value(QStringLiteral("detail")).toString();
		++count[state];
		QString text;
		if (state == QLatin1String("new"))
			text = T("certcheck.state.new");
		else if (state == QLatin1String("known"))
			text = T("certcheck.state.known");
		else if (state == QLatin1String("changed"))
			text = T("certcheck.state.changed").arg(detail);
		else if (state == QLatin1String("unreachable"))
			text = T("certcheck.state.unreachable").arg(detail);
		else if (state == QLatin1String("saved"))
			text = T("certcheck.state.saved");
		else if (state == QLatin1String("valid"))
			text = T("certcheck.state.valid");
		else
			text = T("certcheck.state.skipped").arg(detail);
		const QStringList cells = { o.value(QStringLiteral("name")).toString(), o.value(QStringLiteral("protocol")).toString().toUpper(),
			                        o.value(QStringLiteral("address")).toString(), o.value(QStringLiteral("kind")).toString(),
			                        o.value(QStringLiteral("fingerprint")).toString(), text };
		for (int c = 0; c < cells.size(); ++c)
		{
			auto* it = new QTableWidgetItem(cells.at(c));
			it->setToolTip(cells.at(c));
			if (state == QLatin1String("changed"))
			{
				it->setForeground(rjInk(QColor(0xc0, 0x20, 0x20)));
				QFont f = it->font();
				f.setBold(true);
				it->setFont(f);
			}
			m_table->setItem(i, c, it);
		}
	}
	const int fresh = count.value(QStringLiteral("new"));
	m_accept->setEnabled(fresh > 0);
	m_accept->setText(T("certcheck.accept.n").arg(fresh));
	m_state->setText(T("certcheck.summary")
	                   .arg(fresh)
	                   .arg(count.value(QStringLiteral("known")) + count.value(QStringLiteral("saved")) + count.value(QStringLiteral("valid")))
	                   .arg(count.value(QStringLiteral("changed")))
	                   .arg(count.value(QStringLiteral("unreachable")) + count.value(QStringLiteral("skipped"))));
}

void CertCheckTab::acceptNew()
{
	// Läuft im Hintergrund; das Ergebnis kommt als Ereignis (handleAccept).
	const QJsonObject j = parse(edit({ { QStringLiteral("op"), QStringLiteral("cert_check_accept") } }));
	m_accept->setEnabled(false);
	m_again->setEnabled(false);
	const int total = j.value(QStringLiteral("count")).toInt();
	m_state->setText(m_backend->text(QStringLiteral("certcheck.accepting")).arg(0).arg(total));
	if (!m_acceptProgress)
	{
		m_acceptProgress = new QTimer(this);
		m_acceptProgress->setInterval(500);
		connect(m_acceptProgress, &QTimer::timeout, this, [this] {
			const QJsonObject p = parse(edit({ { QStringLiteral("op"), QStringLiteral("cert_check_progress") } }));
			m_state->setText(m_backend->text(QStringLiteral("certcheck.accepting")).arg(p.value(QStringLiteral("done")).toInt()).arg(p.value(QStringLiteral("total")).toInt()));
		});
	}
	m_acceptProgress->start();
}

void CertCheckTab::handleAccept(const QJsonObject& r)
{
	if (m_acceptProgress)
		m_acceptProgress->stop();
	m_again->setEnabled(true);
	fill(r.value(QStringLiteral("rows")).toArray());
	QString msg = m_backend->text(QStringLiteral("certcheck.saved")).arg(r.value(QStringLiteral("saved")).toInt());
	const QJsonArray errors = r.value(QStringLiteral("errors")).toArray();
	for (const QJsonValue& e : errors)
		msg += QStringLiteral("\n") + e.toString();
	m_state->setText(m_state->text() + QStringLiteral("\n") + msg);
	emit status(msg.section(QLatin1Char('\n'), 0, 0));
}

// ---------- UpdateTab ----------

UpdateTab::UpdateTab(RjBackend* backend, QWidget* parent)
  : ToolTab(parent)
  , m_backend(backend)
{
	auto T = [backend](const char* k) { return backend->text(QString::fromLatin1(k)); };
	auto* lay = new QVBoxLayout(this);
	lay->setSpacing(6);
	m_bar = new ActionBar(backend, this);
	// Abschnittskopf wie im Entwurf: klein, gedämpft, in Großbuchstaben.
	auto section = [this, lay](const QString& text) {
		auto* l = new QLabel(text.toUpper(), this);
		l->setObjectName(QStringLiteral("rjMuted"));
		QFont f = l->font();
		f.setPointSizeF(f.pointSizeF() * 0.85);
		f.setWeight(QFont::DemiBold);
		l->setFont(f);
		l->setContentsMargins(0, 10, 0, 2);
		lay->addWidget(l);
	};
	// Version: installiert, neueste Veröffentlichung, Knöpfe.
	section(T("update.sec.version"));
	m_current = new QLabel(this);
	m_found = new QLabel(this);
	m_state = new QLabel(this);
	m_state->setWordWrap(true);
	m_state->setTextInteractionFlags(Qt::TextSelectableByMouse | Qt::TextSelectableByKeyboard);
	lay->addWidget(m_current);
	lay->addWidget(m_found);
	auto* row = new QHBoxLayout;
	m_check = new QPushButton(faIcon(QStringLiteral("magnifying-glass")), T("update.check"), this);
	m_install = new QPushButton(faIcon(QStringLiteral("download")), T("update.install"), this);
	m_later = new QPushButton(T("update.later"), this);
	m_later->hide();
	m_cancel = new QPushButton(T("update.cancel"), this);
	m_restart = new QPushButton(faIcon(QStringLiteral("rotate")), T("update.restart"), this);
	auto* news = new QPushButton(faIcon(QStringLiteral("r-lightbulb")), T("update.news"), this);
	connect(news, &QPushButton::clicked, this, [this] { QMetaObject::invokeMethod(window(), "openNews"); });
	m_install->setEnabled(false);
	m_cancel->hide();
	m_restart->hide();
	for (auto* b : { m_check, m_install, m_cancel, m_restart, news })
		row->addWidget(b);
	row->addStretch(1);
	lay->addLayout(row);
	lay->addWidget(m_state);
	auto* notesLabel = new QLabel(T("update.notes"), this);
	m_notesLabel = notesLabel;
	notesLabel->setObjectName(QStringLiteral("rjMuted"));
	m_notes = new RjPlainTextEdit(this);
	m_notes->setReadOnly(true);
	m_notes->setMaximumHeight(140);
	notesLabel->setBuddy(m_notes);
	lay->addWidget(notesLabel);
	lay->addWidget(m_notes);
	// „Änderungen“ nur, wenn eine neuere Version gefunden wurde.
	connect(m_notes, &QPlainTextEdit::textChanged, this, [this] {
		const bool any = !m_notes->toPlainText().isEmpty();
		m_notes->setVisible(any);
		m_notesLabel->setVisible(any);
	});
	m_notes->hide();
	notesLabel->hide();
	// Automatisch suchen: beim Programmstart, in regelmäßigen Abständen.
	section(T("update.sec.auto"));
	m_onStart = new QCheckBox(T("update.on_start"), this);
	lay->addWidget(m_onStart);
	{
		auto* pr = new QHBoxLayout;
		m_periodic = new QCheckBox(T("update.periodic"), this);
		m_every = new QSpinBox(this);
		m_every->setRange(1, 999);
		m_unit = new QComboBox(this);
		for (const char* u : { "stunden", "tage", "wochen" })
			m_unit->addItem(T((QByteArray("update.unit.") + u).constData()), QString::fromLatin1(u));
		pr->addWidget(m_periodic);
		pr->addWidget(m_every);
		pr->addWidget(m_unit);
		pr->addStretch(1);
		lay->addLayout(pr);
	}
	// Verbindung: Proxy (gilt auch für Erweiterungen).
	section(T("update.sec.conn"));
	auto* proxyRow = new QHBoxLayout;
	auto* proxyLabel = new QLabel(T("update.proxy"), this);
	m_proxyMode = new QComboBox(this);
	m_proxyMode->addItem(T("update.proxy.auto"), QStringLiteral("auto"));
	m_proxyMode->addItem(T("update.proxy.none"), QStringLiteral("none"));
	m_proxyMode->addItem(T("update.proxy.manual"), QStringLiteral("manual"));
	proxyLabel->setBuddy(m_proxyMode);
	m_proxy = new QLineEdit(this);
	m_proxy->setPlaceholderText(T("update.proxy.ph"));
	m_proxy->setVisible(false);
	proxyRow->addWidget(proxyLabel);
	proxyRow->addWidget(m_proxyMode);
	proxyRow->addWidget(m_proxy, 1);
	proxyRow->addStretch(0);
	lay->addLayout(proxyRow);
	auto* both = new QLabel(T("update.proxy.both"), this);
	both->setObjectName(QStringLiteral("rjMuted"));
	lay->addWidget(both);
	// Protokoll: jede Meldung der Suche und Installation mit Uhrzeit, zum Kopieren.
	section(T("update.sec.log"));
	m_log = new RjPlainTextEdit(this);
	m_log->setReadOnly(true);
	m_log->setFont(QFontDatabase::systemFont(QFontDatabase::FixedFont));
	m_log->setMinimumHeight(110);
	m_log->setPlaceholderText(T("update.log.empty"));
	lay->addWidget(m_log, 1);
	auto* copyRow = new QHBoxLayout;
	auto* copy = new QPushButton(faIcon(QStringLiteral("r-copy")), T("update.log.copy"), this);
	connect(copy, &QPushButton::clicked, this, [this] { QGuiApplication::clipboard()->setText(m_log->toPlainText()); });
	copyRow->addWidget(copy);
	copyRow->addStretch(1);
	lay->addLayout(copyRow);
	connect(m_periodic, &QCheckBox::toggled, this, [this] { saveSettings(); });
	connect(m_every, &QSpinBox::editingFinished, this, [this] { saveSettings(); });
	connect(m_unit, &QComboBox::currentIndexChanged, this, [this] { saveSettings(); });
	connect(m_onStart, &QCheckBox::toggled, this, [this] { saveSettings(); });
	connect(m_proxyMode, &QComboBox::currentIndexChanged, this, [this] {
		const bool manual = m_proxyMode->currentData().toString() == QLatin1String("manual");
		m_proxy->setVisible(manual);
		// Manuell wird erst mit einer Eingabe gespeichert.
		if (!manual || !m_proxy->text().trimmed().isEmpty())
			saveSettings();
	});
	connect(m_proxy, &QLineEdit::editingFinished, this, [this] { saveSettings(); });
	connect(m_check, &QPushButton::clicked, this, [this] { check(); });
	connect(m_install, &QPushButton::clicked, this, [this] { install(false); });
	connect(m_later, &QPushButton::clicked, this, [this] { emit closeRequested(); });
	connect(m_cancel, &QPushButton::clicked, this, [this] {
		m_backend->edit(QStringLiteral("{\"op\":\"update_cancel\"}"));
		setBusy(false, m_backend->text(QStringLiteral("update.cancelled")));
	});
	m_progressTimer = new QTimer(this);
	m_progressTimer->setInterval(300);
	connect(m_progressTimer, &QTimer::timeout, this, [this] { showProgress(); });
	connect(m_restart, &QPushButton::clicked, this, [this] {
		if (m_applyReady)
		{
			apply();
			return;
		}
		// Erst schließen (fragt bei ungespeicherten Änderungen nach); bei „Abbrechen“ bleibt alles, wie es ist.
		MainWindow::closeWindowThen(this, [self = QPointer<UpdateTab>(this), program = m_program] {
			// Neue Fassung starten; sie wartet, bis diese Instanz ihre Sperre freigibt.
			QProcess p;
			p.setProgram(program);
			auto env = QProcessEnvironment::systemEnvironment();
			env.insert(QStringLiteral("RJ_RESTART_WAIT"), QStringLiteral("1"));
			p.setProcessEnvironment(env);
			if (p.startDetached())
				qApp->quit();
			else if (self)
				self->logState(self->m_backend->text(QStringLiteral("update.restart.failed")));
		});
	});
	refresh();
}

void UpdateTab::refresh()
{
	const QJsonObject s = QJsonDocument::fromJson(m_backend->edit(QStringLiteral("{\"op\":\"update_status\"}")).toUtf8()).object();
	const QSignalBlocker block(m_onStart);
	m_onStart->setChecked(s.value(QStringLiteral("check_on_start")).toBool());
	{
		const QSignalBlocker b2(m_periodic), b3(m_every), b4(m_unit);
		m_periodic->setChecked(s.value(QStringLiteral("periodic")).toBool());
		m_every->setValue(qMax(1, s.value(QStringLiteral("every")).toInt(1)));
		m_unit->setCurrentIndex(qMax(0, m_unit->findData(s.value(QStringLiteral("unit")).toString(QStringLiteral("tage")))));
	}
	{
		const QSignalBlocker b1(m_proxyMode);
		const QString p = s.value(QStringLiteral("proxy")).toString().trimmed();
		const QString mode = p.isEmpty() || p == QLatin1String("auto") ? QStringLiteral("auto") : p == QLatin1String("none") ? QStringLiteral("none") : QStringLiteral("manual");
		m_proxyMode->setCurrentIndex(qMax(0, m_proxyMode->findData(mode)));
		m_proxy->setText(mode == QLatin1String("manual") ? p : QString());
		m_proxy->setVisible(mode == QLatin1String("manual"));
	}
	m_current->setText(m_backend->text(QStringLiteral("update.current")).arg(s.value(QStringLiteral("current")).toString(), s.value(QStringLiteral("platform")).toString()));
	m_pageOnly = s.value(QStringLiteral("page_only")).toBool();
	m_msi = s.value(QStringLiteral("msi")).toBool();
	if (m_pageOnly)
		m_install->setText(m_backend->text(QStringLiteral("update.open_page")));
	else if (m_msi)
		m_install->setText(m_backend->text(QStringLiteral("update.msi.download")));
	if (m_msi && !s.value(QStringLiteral("ready")).toString().isEmpty())
	{
		m_applyReady = true;
		m_restart->setText(m_backend->text(QStringLiteral("update.apply")));
		m_restart->show();
	}
	const QJsonObject f = s.value(QStringLiteral("found")).toObject();
	if (!f.isEmpty())
	{
		m_found->setText(m_backend->text(QStringLiteral("update.found")).arg(f.value(QStringLiteral("version")).toString()));
		m_notes->setPlainText(f.value(QStringLiteral("notes")).toString());
		m_install->setEnabled(true);
	}
	else
		m_found->setText(m_backend->text(QStringLiteral("update.found.none")));
	if (s.value(QStringLiteral("package_managed")).toBool())
		m_state->setText(m_backend->text(QStringLiteral("update.package_managed")));
	else if (s.value(QStringLiteral("development")).toBool())
		m_state->setText(m_backend->text(QStringLiteral("update.development")));
}

void UpdateTab::saveSettings()
{
	QJsonObject o;
	o.insert(QStringLiteral("op"), QStringLiteral("update_settings"));
	o.insert(QStringLiteral("check_on_start"), m_onStart->isChecked());
	o.insert(QStringLiteral("periodic"), m_periodic->isChecked());
	o.insert(QStringLiteral("every"), m_every->value());
	o.insert(QStringLiteral("unit"), m_unit->currentData().toString());
	const QString mode = m_proxyMode->currentData().toString();
	o.insert(QStringLiteral("proxy"), mode == QLatin1String("manual") ? m_proxy->text().trimmed() : mode);
	const QJsonObject r = QJsonDocument::fromJson(m_backend->edit(QString::fromUtf8(QJsonDocument(o).toJson(QJsonDocument::Compact))).toUtf8()).object();
	if (r.contains(QStringLiteral("error")))
		logState(r.value(QStringLiteral("error")).toString());
	else if (mode == QLatin1String("manual"))
		logState(m_backend->text(QStringLiteral("update.proxy.saved")));
}

void UpdateTab::setBusy(bool busy, const QString& text)
{
	m_check->setEnabled(!busy);
	m_install->setEnabled(!busy && m_install->isEnabled());
	m_cancel->setVisible(busy);
	if (!text.isEmpty())
		logState(text);
}

void UpdateTab::check()
{
	const QJsonObject r = QJsonDocument::fromJson(m_backend->edit(QStringLiteral("{\"op\":\"update_check\"}")).toUtf8()).object();
	if (r.contains(QStringLiteral("error")))
	{
		logState(r.value(QStringLiteral("error")).toString());
		return;
	}
	setBusy(true, m_backend->text(QStringLiteral("update.checking")));
}

void UpdateTab::install(bool confirm)
{
	const QJsonObject r = QJsonDocument::fromJson(m_backend->edit(QStringLiteral("{\"op\":\"update_install\",\"confirm\":%1}").arg(confirm ? QStringLiteral("true") : QStringLiteral("false"))).toUtf8()).object();
	const QString state = r.value(QStringLiteral("state")).toString();
	if (r.contains(QStringLiteral("error")))
		logState(r.value(QStringLiteral("error")).toString());
	else if (state == QLatin1String("confirm"))
		m_bar->ask(m_backend->text(QStringLiteral("update.confirm")).arg(r.value(QStringLiteral("sessions")).toInt()), { m_backend->text(QStringLiteral("update.confirm.yes")) },
		           [this](int b) {
			           if (b == 0)
				           install(true);
		           });
	else if (state == QLatin1String("package"))
		logState(m_backend->text(QStringLiteral("update.package_managed.hint")).arg(r.value(QStringLiteral("url")).toString()));
	else if (state == QLatin1String("development"))
		logState(m_backend->text(QStringLiteral("update.development.hint")).arg(r.value(QStringLiteral("url")).toString()));
	else if (state == QLatin1String("page"))
	{
		// Windows: Release-Seite im Standardbrowser; die Adresse bleibt zum Kopieren stehen.
		const QString url = r.value(QStringLiteral("url")).toString();
		const bool opened = QDesktopServices::openUrl(QUrl(url));
		logState(m_backend->text(opened ? QStringLiteral("update.page.opened") : QStringLiteral("update.page.failed")).arg(url));
	}
	else if (state == QLatin1String("downloading"))
	{
		// Windows: MSI wird geladen und geprüft; Fortschritt aus dem Zustand.
		setBusy(true);
		showProgress();
		m_progressTimer->start();
	}
	else
		setBusy(true, m_backend->text(QStringLiteral("update.installing")));
}

void UpdateTab::showProgress()
{
	const QJsonObject s = QJsonDocument::fromJson(m_backend->edit(QStringLiteral("{\"op\":\"update_status\"}")).toUtf8()).object();
	const double mb = 1024.0 * 1024.0;
	const double got = s.value(QStringLiteral("progress")).toDouble() / mb, total = s.value(QStringLiteral("total")).toDouble() / mb;
	m_state->setText(m_backend->text(QStringLiteral("update.downloading")).arg(QString::number(got, 'f', 1), QString::number(total, 'f', 1)));
}

void UpdateTab::apply()
{
	// Offene Sitzungen werden mit dem Beenden getrennt: vorher fragen.
	const QJsonObject s = QJsonDocument::fromJson(m_backend->edit(QStringLiteral("{\"op\":\"update_status\"}")).toUtf8()).object();
	const int open = s.value(QStringLiteral("sessions")).toInt();
	auto go = [this] {
		// Erst schließen (fragt bei ungespeicherten Änderungen nach), dann den Hilfsprozess starten: Er installiert,
		// sobald remotejoe beendet ist. Bei „Abbrechen“ bleibt alles, wie es ist.
		MainWindow::closeWindowThen(this, [self = QPointer<UpdateTab>(this), backend = m_backend, w = QPointer<QWidget>(window())] {
			const QJsonObject r = QJsonDocument::fromJson(backend->edit(QStringLiteral("{\"op\":\"update_apply\",\"confirm\":true}")).toUtf8()).object();
			if (r.value(QStringLiteral("state")).toString() == QLatin1String("applying"))
			{
				qApp->quit();
				return;
			}
			// Nicht startbar: Fenster wieder zeigen, Grund nennen.
			if (w)
				w->show();
			if (self)
				self->logState(backend->text(QStringLiteral("update.error")).arg(r.value(QStringLiteral("error")).toString()));
		});
	};
	// Windows Installer beschäftigt (eine andere Installation läuft): warten und dann selbst starten, höchstens
	// so lange wie der Hilfsprozess (msi.rs, WAIT_MINUTES); „Nicht warten“ bricht ab.
	auto start = [this, go] {
		const QJsonObject b = QJsonDocument::fromJson(m_backend->edit(QStringLiteral("{\"op\":\"update_installer_busy\"}")).toUtf8()).object();
		if (!b.value(QStringLiteral("busy")).toBool())
		{
			go();
			return;
		}
		const int minutes = b.value(QStringLiteral("minuten")).toInt(10);
		auto* timer = new QTimer(this);
		timer->setInterval(5000);
		auto deadline = std::make_shared<QElapsedTimer>();
		deadline->start();
		logState(m_backend->text(QStringLiteral("update.wait.busy")));
		m_bar->ask(m_backend->text(QStringLiteral("update.wait.busy")), { m_backend->text(QStringLiteral("update.wait.stop")) }, [this, timer](int) {
			timer->stop();
			timer->deleteLater();
			logState(m_backend->text(QStringLiteral("update.wait.stopped")));
		});
		connect(timer, &QTimer::timeout, this, [this, timer, deadline, minutes, go] {
			const QJsonObject b = QJsonDocument::fromJson(m_backend->edit(QStringLiteral("{\"op\":\"update_installer_busy\"}")).toUtf8()).object();
			if (!b.value(QStringLiteral("busy")).toBool())
			{
				timer->stop();
				timer->deleteLater();
				m_bar->dismiss();
				go();
			}
			else if (deadline->elapsed() > qint64(minutes) * 60 * 1000)
			{
				timer->stop();
				timer->deleteLater();
				m_bar->dismiss();
				logState(m_backend->text(QStringLiteral("update.wait.timeout")).arg(minutes));
			}
		});
		timer->start();
	};
	if (open > 0)
		m_bar->ask(m_backend->text(QStringLiteral("update.apply.confirm")).arg(open), { m_backend->text(QStringLiteral("update.apply")) }, [start](int b) {
			if (b == 0)
				start();
		}, true);
	else
		start();
}

void UpdateTab::handleResult(const QString& kind, const QJsonObject& r)
{
	setBusy(false);
	m_progressTimer->stop();
	const QString state = r.value(QStringLiteral("state")).toString();
	if (state == QLatin1String("error"))
	{
		logState(m_backend->text(QStringLiteral("update.error")).arg(r.value(QStringLiteral("error")).toString()));
		return;
	}
	if (kind == QLatin1String("update_check"))
	{
		if (state == QLatin1String("newer"))
		{
			const QJsonObject f = r.value(QStringLiteral("found")).toObject();
			m_found->setText(m_backend->text(QStringLiteral("update.found")).arg(f.value(QStringLiteral("version")).toString()));
			m_notes->setPlainText(f.value(QStringLiteral("notes")).toString());
			m_install->setEnabled(true);
			// Windows: Veröffentlichung ohne MSI → Release-Seite wie ohne MSI-Installation.
			if (r.contains(QStringLiteral("no_msi")))
			{
				m_pageOnly = true;
				m_install->setText(m_backend->text(QStringLiteral("update.open_page")));
			}
			logState(m_backend->text(QStringLiteral("update.newer"))
			                 + (m_pageOnly ? QLatin1Char(' ') + m_backend->text(QStringLiteral("update.windows.hint")) : QString()));
			m_install->setFocus();
		}
		else
		{
			// Aktuell: die gefundene (= neueste) Version zeigen statt „–“.
			const QString latest = r.value(QStringLiteral("latest")).toString();
			m_found->setText(latest.isEmpty() ? m_backend->text(QStringLiteral("update.found.none")) : m_backend->text(QStringLiteral("update.found")).arg(latest));
			m_notes->clear();
			m_install->setEnabled(false);
			logState(m_backend->text(QStringLiteral("update.uptodate")).arg(latest));
		}
	}
	else if (state == QLatin1String("ready"))
	{
		// Windows: MSI geladen, Prüfsumme und Signaturen geprüft.
		m_applyReady = true;
		m_install->setEnabled(false);
		logState(m_backend->text(QStringLiteral("update.ready")).arg(r.value(QStringLiteral("version")).toString()));
		m_restart->setText(m_backend->text(QStringLiteral("update.apply")));
		m_restart->show();
		m_restart->setFocus();
	}
	else if (state == QLatin1String("installed"))
	{
		m_program = r.value(QStringLiteral("program")).toString();
		m_install->setEnabled(false);
		logState(m_backend->text(QStringLiteral("update.installed")).arg(r.value(QStringLiteral("version")).toString(), r.value(QStringLiteral("old")).toString()));
		m_restart->show();
		m_restart->setFocus();
	}
}

void UpdateTab::logState(const QString& text)
{
	m_state->setText(text);
	if (!text.isEmpty() && m_log)
		m_log->appendPlainText(QTime::currentTime().toString(QStringLiteral("HH:mm:ss")) + QStringLiteral("  ") + text);
}

QString PropertiesTab::areaGlyph(const QString& key)
{
	static const QHash<QString, QString> map = {
		{ QStringLiteral("general"), QStringLiteral("circle-info") }, { QStringLiteral("connection"), QStringLiteral("plug") },
		{ QStringLiteral("ways"), QStringLiteral("r-window-restore") }, { QStringLiteral("credentials"), QStringLiteral("key") },
		{ QStringLiteral("tunnel"), QStringLiteral("route") }, { QStringLiteral("tasks"), QStringLiteral("list-check") },
		{ QStringLiteral("clipboard"), QStringLiteral("r-clipboard") }, { QStringLiteral("shares"), QStringLiteral("share-nodes") },
		{ QStringLiteral("organisation"), QStringLiteral("tag") }, { QStringLiteral("parent"), QStringLiteral("folder-tree") },
	};
	return map.value(key, QStringLiteral("sliders"));
}

QString PropertiesTab::protocolGlyph(const QString& protocol)
{
	static const QHash<QString, QString> map = {
		{ QStringLiteral("rdp"), QStringLiteral("display") }, { QStringLiteral("ssh"), QStringLiteral("terminal") },
		{ QStringLiteral("vnc"), QStringLiteral("desktop") }, { QStringLiteral("web"), QStringLiteral("globe") },
		{ QStringLiteral("psrp"), QStringLiteral("code") }, { QStringLiteral("proxmox"), QStringLiteral("cubes") },
		{ QStringLiteral("hyperv"), QStringLiteral("layer-group") }, { QStringLiteral("telnet"), QStringLiteral("keyboard") },
		{ QStringLiteral("serial"), QStringLiteral("plug") }, { QStringLiteral("files"), QStringLiteral("arrow-right-arrow-left") },
	};
	return map.value(protocol, QStringLiteral("plug"));
}

void PropertiesTab::addAreaHeader(const QString& glyph, const QString& text)
{
	if (m_areaTree)
		m_areaGroup = m_areaTree->addGroup(glyph, text);
}

void PropertiesTab::addWayRows()
{
	if (!m_areaTree)
		return;
	// Je weiterer Weg ein Knoten (Symbol des Protokolls, Name); Klick zeigt nur diesen Weg.
	for (const QJsonValue& v : m_data.value(QStringLiteral("ways")).toArray())
	{
		const QJsonObject w = v.toObject();
		const QString id = w.value(QStringLiteral("id")).toString();
		const QString proto = w.value(QStringLiteral("protocol")).toString();
		QString name = w.value(QStringLiteral("name")).toString();
		if (name.isEmpty())
			name = proto.toUpper();
		QString host = w.value(QStringLiteral("host")).toString();
		if (host.isEmpty())
			host = m_data.value(QStringLiteral("host")).toString();
		QTreeWidgetItem* it = m_areaTree->addGroup(protocolGlyph(proto), name, nullptr, QStringLiteral("way:") + id);
		it->setToolTip(0, host);
	}
}
