#include "waysedit.h"

#include "remotejoe-ui/src/bridge.cxxqt.h"

#include <QtCore/QCoreApplication>
#include <QtCore/QEvent>
#include <QtCore/QJsonDocument>
#include <QtCore/QUuid>
#include <QtWidgets/QCheckBox>
#include <QtWidgets/QComboBox>
#include <QtWidgets/QFormLayout>
#include <QtWidgets/QFrame>
#include <QtWidgets/QGridLayout>
#include <QtWidgets/QHBoxLayout>
#include <QtWidgets/QLabel>
#include <QtWidgets/QLineEdit>
#include "cards.h"
#include <QtWidgets/QPushButton>
#include <QtWidgets/QVBoxLayout>

namespace
{
const char* const kProtocols[] = { "web", "ssh", "rdp", "vnc", "psrp", "telnet", "serial", "files" };

QString protocolLabel(const QString& p)
{
	if (p == QLatin1String("web"))
		return QStringLiteral("Web");
	if (p == QLatin1String("psrp"))
		return QStringLiteral("PowerShell");
	if (p == QLatin1String("telnet"))
		return QStringLiteral("Telnet");
	if (p == QLatin1String("serial"))
		return QStringLiteral("Konsole (seriell)");
	if (p == QLatin1String("files"))
		return QStringLiteral("Dateitransfer");
	return p.toUpper();
}
} // namespace

WaysEditor::WaysEditor(RjBackend* backend, const QJsonObject& data, QWidget* parent)
  : QWidget(parent)
  , m_backend(backend)
  , m_target(data.value(QStringLiteral("id")).toString())
  , m_mainLabel(data.value(QStringLiteral("main_way")).toString())
  , m_logins(data.value(QStringLiteral("way_logins")).toArray())
{
	auto T = [backend](const char* k) { return backend->text(QString::fromLatin1(k)); };
	auto* v = new QVBoxLayout(this);
	v->setContentsMargins(0, 0, 0, 0);
	auto* f = new QFormLayout;
	auto* main = new QLabel(m_mainLabel, this);
	f->addRow(T("ways.main"), main);
	m_openWith = new QComboBox(this);
	f->addRow(T("ways.open"), m_openWith);
	guardWheel(this);
	v->addLayout(f);
	auto* intro = new QLabel(T("ways.intro"), this);
	intro->setObjectName(QStringLiteral("rjMuted"));
	intro->setWordWrap(true);
	v->addWidget(intro);
	m_rows = new QVBoxLayout;
	m_rows->setSpacing(8);
	v->addLayout(m_rows);
	auto* buttons = new QHBoxLayout;
	auto* add = new QPushButton(T("ways.add"), this);
	m_addButton = add;
	auto* sug = new QPushButton(T("ways.suggest"), this);
	sug->setToolTip(T("ways.suggest.tip"));
	buttons->addWidget(add);
	buttons->addWidget(sug);
	buttons->addStretch(1);
	v->addLayout(buttons);
	m_hint = new QLabel(this);
	m_hint->setObjectName(QStringLiteral("rjMuted"));
	m_hint->setWordWrap(true);
	m_hint->hide();
	v->addWidget(m_hint);
	v->addStretch(1);

	m_loading = true;
	for (const QJsonValue& w : data.value(QStringLiteral("ways")).toArray())
		addRow(w.toObject());
	refreshOpenWith();
	const QString open = data.value(QStringLiteral("open_with")).toString();
	m_openWith->setCurrentIndex(qMax(0, m_openWith->findData(open.isEmpty() ? QStringLiteral("main") : open)));
	m_loading = false;

	connect(add, &QPushButton::clicked, this, [this] {
		QJsonObject w;
		w.insert(QStringLiteral("protocol"), QStringLiteral("web"));
		addRow(w);
		refreshOpenWith();
		emit changed();
	});
	connect(sug, &QPushButton::clicked, this, &WaysEditor::suggest);
	connect(m_openWith, &QComboBox::currentIndexChanged, this, [this] {
		if (!m_loading)
			emit changed();
	});
}

void WaysEditor::addRow(const QJsonObject& w)
{
	auto T = [this](const char* k) { return m_backend->text(QString::fromLatin1(k)); };
	auto* box = new QFrame(this);
	box->setObjectName(QStringLiteral("rjTile"));
	auto* g = new QGridLayout(box);
	g->setContentsMargins(8, 8, 8, 8);
	g->setHorizontalSpacing(8);
	g->setVerticalSpacing(6);
	Row r;
	r.box = box;
	r.id = w.value(QStringLiteral("id")).toString();
	if (r.id.isEmpty())
		r.id = QUuid::createUuid().toString(QUuid::WithoutBraces);
	r.protocol = new QComboBox(box);
	for (const char* p : kProtocols)
		r.protocol->addItem(protocolLabel(QString::fromLatin1(p)), QString::fromLatin1(p));
	r.protocol->setCurrentIndex(qMax(0, r.protocol->findData(w.value(QStringLiteral("protocol")).toString(QStringLiteral("web")))));
	r.name = new QLineEdit(w.value(QStringLiteral("name")).toString(), box);
	r.name->setPlaceholderText(T("ways.name.ph"));
	r.host = new QLineEdit(w.value(QStringLiteral("host")).toString(), box);
	r.host->setPlaceholderText(T("ways.host.ph"));
	r.port = new QLineEdit(w.value(QStringLiteral("port")).isDouble() ? QString::number(w.value(QStringLiteral("port")).toInt()) : QString(), box);
	r.port->setPlaceholderText(T("ways.port.ph"));
	r.port->setMaximumWidth(110);
	r.credential = new QComboBox(box);
	rjui::searchable(r.credential);
	r.credential->addItem(T("ways.cred.target"), QStringLiteral("target"));
	r.credential->addItem(T("ways.cred.own"), QStringLiteral("own"));
	for (const QJsonValue& l : m_logins)
		r.credential->addItem(T("ways.cred.login").arg(l.toObject().value(QStringLiteral("name")).toString()), l.toObject().value(QStringLiteral("id")).toString());
	r.credential->addItem(T("ways.cred.none"), QStringLiteral("none"));
	const QJsonValue cred = w.value(QStringLiteral("credential"));
	r.credential->setCurrentIndex(qMax(0, r.credential->findData(cred.isString() ? cred.toString() : QStringLiteral("target"))));
	// Eigene Zugangsdaten: Benutzer und Kennwort direkt am Weg (eigener KDBX-Eintrag).
	r.ownBox = new QWidget(box);
	auto* oh = new QHBoxLayout(r.ownBox);
	oh->setContentsMargins(0, 0, 0, 0);
	r.user = new QLineEdit(w.value(QStringLiteral("username")).toString(), r.ownBox);
	r.user->setPlaceholderText(T("ways.own.user"));
	r.pass = new QLineEdit(r.ownBox);
	r.pass->setEchoMode(QLineEdit::Password);
	r.pass->setPlaceholderText(cred.toString() == QLatin1String("own") ? T("ways.own.pass.keep") : T("ways.own.pass"));
	oh->addWidget(r.user, 1);
	oh->addWidget(r.pass, 1);
	r.ownBox->setVisible(r.credential->currentData().toString() == QLatin1String("own"));
	// Protokoll-Optionen (wie unter „Verbindung“ beim Hauptweg), aufklappbar.
	r.optToggle = new QPushButton(T("ways.options"), box);
	r.optToggle->setCheckable(true);
	r.optBox = new QWidget(box);
	new QFormLayout(r.optBox);
	r.optBox->setVisible(false);
	buildOptions(r, w.value(QStringLiteral("options")).toObject());
	auto* remove = new QPushButton(T("ways.remove"), box);
	auto lab = [box](const QString& t) { return new QLabel(t, box); };
	g->addWidget(lab(T("ways.protocol")), 0, 0);
	g->addWidget(r.protocol, 0, 1);
	g->addWidget(lab(T("ways.name")), 0, 2);
	g->addWidget(r.name, 0, 3);
	g->addWidget(remove, 0, 4);
	g->addWidget(lab(T("ways.host")), 1, 0);
	g->addWidget(r.host, 1, 1, 1, 3);
	g->addWidget(r.port, 1, 4);
	g->addWidget(lab(T("ways.cred")), 2, 0);
	g->addWidget(r.credential, 2, 1, 1, 4);
	g->addWidget(r.ownBox, 3, 1, 1, 4);
	g->addWidget(r.optToggle, 4, 0);
	g->addWidget(r.optBox, 5, 0, 1, 5);
	g->setColumnStretch(3, 1);
	m_rows->addWidget(box);
	m_list.append(r);

	auto changed = [this] {
		if (m_loading)
			return;
		refreshOpenWith();
		emit this->changed();
	};
	connect(r.protocol, &QComboBox::currentIndexChanged, this, changed);
	connect(r.credential, &QComboBox::currentIndexChanged, this, changed);
	connect(r.credential, &QComboBox::currentIndexChanged, this, [r] { r.ownBox->setVisible(r.credential->currentData().toString() == QLatin1String("own")); });
	connect(r.user, &QLineEdit::textEdited, this, changed);
	connect(r.pass, &QLineEdit::textEdited, this, changed);
	connect(r.name, &QLineEdit::textEdited, this, changed);
	connect(r.host, &QLineEdit::textEdited, this, changed);
	connect(r.port, &QLineEdit::textEdited, this, changed);
	connect(remove, &QPushButton::clicked, this, [this, box] { removeRow(box); });
	connect(r.optToggle, &QPushButton::toggled, r.optBox, &QWidget::setVisible);
	// Anderes Protokoll: andere Optionen (Werte des alten Protokolls gelten dafür nicht).
	connect(r.protocol, &QComboBox::currentIndexChanged, this, [this, box] {
		for (Row& x : m_list)
			if (x.box == box)
				buildOptions(x, QJsonObject());
	});
	guardWheel(box);
}

void WaysEditor::buildOptions(Row& r, const QJsonObject& o)
{
	auto T = [this](const char* k) { return m_backend->text(QString::fromLatin1(k)); };
	auto* f = static_cast<QFormLayout*>(r.optBox->layout());
	while (f->rowCount() > 0)
		f->removeRow(0);
	const QString p = r.protocol->currentData().toString();
	auto changed = [this] {
		if (!m_loading)
			emit this->changed();
	};
	auto text = [&](const char* key, const char* label, bool numeric) {
		const QJsonValue v = o.value(QString::fromLatin1(key));
		auto* e = new QLineEdit(v.isDouble() ? QString::number(v.toInteger()) : v.toString(), r.optBox);
		e->setProperty("optkey", QString::fromLatin1(key));
		e->setProperty("numeric", numeric);
		connect(e, &QLineEdit::textEdited, this, changed);
		f->addRow(T(label), e);
	};
	auto check = [&](const char* key, const char* label) {
		auto* c = new QCheckBox(T(label), r.optBox);
		c->setChecked(o.value(QString::fromLatin1(key)).toBool());
		c->setProperty("optkey", QString::fromLatin1(key));
		connect(c, &QCheckBox::toggled, this, changed);
		f->addRow(QString(), c);
	};
	auto combo = [&](const char* key, const char* label, const QList<QPair<const char*, const char*>>& items, const char* def) {
		auto* c = new QComboBox(r.optBox);
		for (const auto& it : items)
			c->addItem(T(it.second), QString::fromLatin1(it.first));
		c->setCurrentIndex(qMax(0, c->findData(o.value(QString::fromLatin1(key)).toString(QString::fromLatin1(def)))));
		c->setProperty("optkey", QString::fromLatin1(key));
		connect(c, &QComboBox::currentIndexChanged, this, changed);
		f->addRow(T(label), c);
	};
	const QList<QPair<const char*, const char*>> clip = { { "both", "edit.clip.both" }, { "host_to_target", "edit.clip.host_to_target" }, { "target_to_host", "edit.clip.target_to_host" }, { "off", "edit.clip.off" } };
	if (p == QLatin1String("rdp"))
	{
		combo("gfx", "edit.opt.gfx", { { "on", "edit.opt.gfx.on" }, { "auto", "edit.opt.gfx.auto" }, { "off", "edit.opt.gfx.off" } }, "on");
		text("width", "edit.opt.width", true);
		text("height", "edit.opt.height", true);
		text("keyboard_layout", "edit.opt.keyboard_layout", false);
		combo("clipboard", "edit.clip.direction", clip, "both");
		check("ignore_certificate", "edit.opt.ignore_certificate");
	}
	else if (p == QLatin1String("ssh"))
	{
		text("term", "edit.opt.term", false);
		text("keepalive_secs", "edit.opt.keepalive_secs", true);
		check("legacy_algorithms", "edit.opt.legacy_algorithms");
	}
	else if (p == QLatin1String("vnc"))
	{
		combo("clipboard", "edit.clip.direction", clip, "both");
		check("view_only", "edit.opt.view_only");
		// Bildeinstellungen wie beim Hauptweg (Werte = Namen im Datenmodell).
		combo("encoding", "edit.opt.vnc.encoding", { { "tight", "edit.opt.vnc.encoding.tight" }, { "zrle", "edit.opt.vnc.encoding.zrle" }, { "hextile", "edit.opt.vnc.encoding.hextile" }, { "raw", "edit.opt.vnc.encoding.raw" } }, "tight");
		combo("color_depth", "edit.opt.vnc.color_depth", { { "full", "edit.opt.vnc.color_depth.full" }, { "medium", "edit.opt.vnc.color_depth.medium" }, { "low", "edit.opt.vnc.color_depth.low" } }, "full");
		combo("quality", "edit.opt.vnc.quality", { { "lossless", "edit.opt.vnc.quality.lossless" }, { "high", "edit.opt.vnc.quality.high" }, { "medium", "edit.opt.vnc.quality.medium" }, { "low", "edit.opt.vnc.quality.low" } }, "high");
		combo("compression", "edit.opt.vnc.compression", { { "low", "edit.opt.vnc.compression.low" }, { "medium", "edit.opt.vnc.compression.medium" }, { "high", "edit.opt.vnc.compression.high" } }, "low");
	}
	else if (p == QLatin1String("web"))
	{
		text("user_selector", "edit.opt.user_selector", false);
		text("password_selector", "edit.opt.password_selector", false);
		text("submit_selector", "edit.opt.submit_selector", false);
		check("ignore_certificate", "edit.opt.ignore_certificate");
	}
	else if (p == QLatin1String("files"))
	{
		// Dateitransfer als weiterer Weg (z. B. an einem SSH-Ziel): Vorgabe SFTP mit Server, Port und Anmeldeobjekt
		// des Ziels; eigene Standardverzeichnisse, Übertragungsmodus, Verbindungszahl und Zeichensatz.
		combo("scheme", "edit.files.protocol", { { "sftp", "edit.files.scheme.sftp" }, { "ftp", "edit.files.scheme.ftp" } }, "sftp");
		combo("encryption", "edit.files.encryption", { { "tls_if_available", "edit.files.enc.tls_if_available" }, { "tls_required", "edit.files.enc.tls_required" }, { "plain", "edit.files.enc.plain" } }, "tls_if_available");
		check("anonymous", "edit.files.anonymous");
		text("local_dir", "edit.files.local_dir", false);
		text("remote_dir", "edit.files.remote_dir", false);
		combo("transfer_mode", "edit.files.transfer_mode", { { "default", "edit.files.mode.default" }, { "active", "edit.files.mode.active" }, { "passive", "edit.files.mode.passive" } }, "default");
		check("limit_connections", "edit.files.limit");
		text("max_connections", "edit.files.max", true);
		combo("charset", "edit.files.charset.mode", { { "auto", "edit.files.charset.auto" }, { "utf8", "edit.files.charset.utf8" }, { "custom", "edit.files.charset.custom" } }, "auto");
		text("charset_name", "edit.files.charset.name", false);
	}
	if (f->rowCount() == 0)
		f->addRow(new QLabel(T("ways.options.none"), r.optBox));
	guardWheel(r.optBox);
}

void WaysEditor::guardWheel(QWidget* root)
{
	for (QComboBox* c : root->findChildren<QComboBox*>())
	{
		c->setFocusPolicy(Qt::StrongFocus);
		c->removeEventFilter(this);
		c->installEventFilter(this);
	}
}

bool WaysEditor::eventFilter(QObject* o, QEvent* e)
{
	if (e->type() == QEvent::Wheel)
		if (auto* c = qobject_cast<QComboBox*>(o); c && !c->hasFocus() && c->parentWidget())
		{
			QCoreApplication::sendEvent(c->parentWidget(), e);
			return true;
		}
	return QWidget::eventFilter(o, e);
}

void WaysEditor::removeRow(QWidget* box)
{
	for (int i = 0; i < m_list.size(); ++i)
		if (m_list.at(i).box == box)
		{
			m_list.removeAt(i);
			break;
		}
	box->deleteLater();
	refreshOpenWith();
	emit changed();
}

void WaysEditor::refreshOpenWith()
{
	const QString cur = m_openWith->currentData().toString();
	const bool was = m_loading;
	m_loading = true;
	m_openWith->clear();
	m_openWith->addItem(m_backend->text(QStringLiteral("ways.open.main")).arg(m_mainLabel), QStringLiteral("main"));
	for (const Row& r : std::as_const(m_list))
	{
		const QString label = r.name->text().trimmed().isEmpty() ? r.protocol->currentText() : r.name->text().trimmed();
		m_openWith->addItem(label, r.id);
	}
	m_openWith->setCurrentIndex(qMax(0, m_openWith->findData(cur.isEmpty() ? QStringLiteral("main") : cur)));
	m_loading = was;
}

QJsonArray WaysEditor::ways() const
{
	QJsonArray out;
	for (const Row& r : m_list)
	{
		QJsonObject w;
		w.insert(QStringLiteral("id"), r.id);
		w.insert(QStringLiteral("name"), r.name->text().trimmed());
		w.insert(QStringLiteral("protocol"), r.protocol->currentData().toString());
		w.insert(QStringLiteral("host"), r.host->text().trimmed());
		w.insert(QStringLiteral("port"), r.port->text().trimmed());
		w.insert(QStringLiteral("credential"), r.credential->currentData().toString());
		// Optionen: nur die Felder des Formulars; der Rest (z. B. eine Tastenfolge) bleibt im Backend erhalten.
		QJsonObject opts;
		for (QWidget* x : r.optBox->findChildren<QWidget*>())
		{
			const QString key = x->property("optkey").toString();
			if (key.isEmpty())
				continue;
			if (auto* e = qobject_cast<QLineEdit*>(x))
			{
				bool ok = false;
				const qlonglong n = e->text().trimmed().toLongLong(&ok);
				if (e->text().trimmed().isEmpty())
					opts.insert(key, QJsonValue::Null);
				else
					opts.insert(key, e->property("numeric").toBool() && ok ? QJsonValue(n) : QJsonValue(e->text().trimmed()));
			}
			else if (auto* c = qobject_cast<QCheckBox*>(x))
				opts.insert(key, c->isChecked());
			else if (auto* c = qobject_cast<QComboBox*>(x))
				opts.insert(key, c->currentData().toString());
		}
		w.insert(QStringLiteral("options"), opts);
		if (r.credential->currentData().toString() == QLatin1String("own"))
		{
			w.insert(QStringLiteral("username"), r.user->text());
			// Kennwort byte-genau; leer = unverändert.
			if (!r.pass->text().isEmpty())
				w.insert(QStringLiteral("password"), r.pass->text());
		}
		out.append(w);
	}
	return out;
}

QString WaysEditor::openWith() const
{
	return m_openWith->currentData().toString();
}

QString WaysEditor::summary() const
{
	if (m_list.isEmpty())
		return m_backend->text(QStringLiteral("area.ways.none")).arg(m_mainLabel);
	QStringList names;
	for (const Row& r : m_list)
		names << (r.name->text().trimmed().isEmpty() ? r.protocol->currentText() : r.name->text().trimmed());
	return m_backend->text(QStringLiteral("area.ways")).arg(m_mainLabel, names.join(QStringLiteral(", ")));
}

void WaysEditor::suggest()
{
	// Angebotene Dienste aus der Übersicht (Portprüfung): Web auf 4343/443/80, SSH 22, RDP 3389, VNC 5900.
	const QJsonObject r = QJsonDocument::fromJson(
	                          m_backend->edit(QString::fromUtf8(QJsonDocument(QJsonObject{ { QStringLiteral("op"), QStringLiteral("ways_suggest") }, { QStringLiteral("id"), m_target } }).toJson(QJsonDocument::Compact))).toUtf8())
	                          .object();
	if (r.contains(QStringLiteral("error")))
	{
		m_hint->setText(r.value(QStringLiteral("error")).toString());
		m_hint->show();
		return;
	}
	int added = 0;
	for (const QJsonValue& v : r.value(QStringLiteral("ways")).toArray())
	{
		const QJsonObject w = v.toObject();
		// Schon vorhanden (gleiches Protokoll und gleiche Adresse)? Dann nicht doppelt.
		bool dup = false;
		for (const Row& x : std::as_const(m_list))
			if (x.protocol->currentData().toString() == w.value(QStringLiteral("protocol")).toString() && x.host->text().trimmed() == w.value(QStringLiteral("host")).toString())
				dup = true;
		if (dup)
			continue;
		addRow(w);
		++added;
	}
	refreshOpenWith();
	m_hint->setText(added ? m_backend->text(QStringLiteral("ways.suggest.added")).arg(added) : m_backend->text(QStringLiteral("ways.suggest.none")));
	m_hint->show();
	if (added)
		emit changed();
}

void WaysEditor::wipeSecrets()
{
	for (const Row& r : std::as_const(m_list))
	{
		QString pw = r.pass->text();
		pw.fill(QLatin1Char(' '));
		r.pass->clear();
	}
}

void WaysEditor::focusWay(const QString& id)
{
	m_focus = id;
	for (const Row& r : m_list)
		r.box->setVisible(id.isEmpty() || r.id == id);
}

void WaysEditor::addWay()
{
	focusWay(QString());
	if (m_addButton)
		m_addButton->click();
}

void WaysEditor::removeWay(const QString& id)
{
	for (const Row& r : m_list)
		if (r.id == id)
		{
			removeRow(r.box);
			return;
		}
}
