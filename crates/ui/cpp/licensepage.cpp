// Lizenz (Einstellungen → Lizenz) und der Hinweis nach dem Entsperren: Die Lizenz schaltet Erweiterungen frei;
// der Kern zeigt sie neutral (Namen der Erweiterungen aus ihrer Anmeldung).

#include "mainwindow.h"
#include "rjtextedit.h"
#include "settingstab.h"

#include "remotejoe-ui/src/bridge.cxxqt.h"

#include <QtCore/QCoreApplication>
#include <QtCore/QJsonArray>
#include <QtCore/QJsonDocument>
#include <QtCore/QJsonObject>
#include <QtCore/QProcess>
#include <QtCore/QProcessEnvironment>
#include <QtGui/QPainter>
#include <QtSvg/QSvgRenderer>
#include <QtWidgets/QApplication>
#include <QtWidgets/QFormLayout>
#include <QtWidgets/QFrame>
#include <QtWidgets/QGridLayout>
#include <QtWidgets/QHBoxLayout>
#include <QtWidgets/QLabel>
#include <QtWidgets/QPlainTextEdit>
#include <QtWidgets/QPushButton>
#include <QtWidgets/QTreeWidget>
#include <QtWidgets/QLineEdit>
#include <QtGui/QGuiApplication>
#include <QtGui/QClipboard>
#include <QtGui/QFontDatabase>
#include <QtCore/QTime>
#include "faicons.h"
#include <QtWidgets/QStatusBar>
#include <QtWidgets/QVBoxLayout>
#include <cmath>
#include <QtCore/QUrl>
#include <QtCore/QTimer>
#include <QtWidgets/QMessageBox>
#include <QtWidgets/QDialog>
#include <QtWidgets/QDialogButtonBox>
#include <QtWidgets/QFileDialog>
#include <QtWidgets/QScrollArea>
#include <QtCore/QFileInfo>
#include <QtCore/QStandardPaths>

namespace
{
QString T(RjBackend* b, const char* key)
{
	return b->text(QString::fromLatin1(key));
}

/// Gedämpfter Hinweistext unter einem Feld.
QLabel* hint(const QString& text, QWidget* parent)
{
	auto* l = new QLabel(text, parent);
	l->setObjectName(QStringLiteral("rjMuted"));
	l->setWordWrap(true);
	return l;
}
} // namespace

// Lizenz: Urkunde mit Siegel und Liste der Erweiterungen, darunter die Update-Quelle;
// das Feld zum Einfügen einer neuen Lizenz klappt erst auf Knopfdruck auf.
namespace
{
QPixmap licSvg(const QString& svg, int px, qreal dpr)
{
	QPixmap pm(QSize(px, px) * dpr);
	pm.fill(Qt::transparent);
	QPainter p(&pm);
	QSvgRenderer r(svg.toUtf8());
	r.render(&p, QRectF(0, 0, px * dpr, px * dpr));
	pm.setDevicePixelRatio(dpr);
	return pm;
}

QString sealSvg(const QString& c, bool ok)
{
	// Rosette (gezackter Ring) mit Haken bzw. leer; gestrichelt ohne Lizenz.
	QString pts;
	for (int i = 0; i < 24; ++i)
	{
		const double a = i * 3.14159265 / 12.0, rr = (i % 2) ? 40.0 : 46.0;
		pts += QStringLiteral("%1,%2 ").arg(50 + rr * std::cos(a), 0, 'f', 1).arg(50 + rr * std::sin(a), 0, 'f', 1);
	}
	return QStringLiteral("<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 100 100'>"
	                      "<polygon points='%1' fill='none' stroke='%2' stroke-width='3' %3/>"
	                      "<circle cx='50' cy='50' r='31' fill='none' stroke='%2' stroke-width='2'/>%4</svg>")
	    .arg(pts, c, ok ? QString() : QStringLiteral("stroke-dasharray='5 4'"),
	         ok ? QStringLiteral("<path d='M36 51 L46 61 L66 40' fill='none' stroke='%1' stroke-width='6' stroke-linecap='round' stroke-linejoin='round'/>").arg(c)
	            : QString());
}

QString markSvg(const QString& c, bool ok)
{
	return ok ? QStringLiteral("<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24'><circle cx='12' cy='12' r='9' fill='none' stroke='%1' stroke-width='2'/>"
	                           "<path d='M8 12.5 L11 15.5 L16.5 9' fill='none' stroke='%1' stroke-width='2' stroke-linecap='round' stroke-linejoin='round'/></svg>").arg(c)
	          : QStringLiteral("<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24'><rect x='5' y='11' width='14' height='9' rx='2' fill='none' stroke='%1' stroke-width='2'/>"
	                           "<path d='M8 11 V8 a4 4 0 0 1 8 0 V11' fill='none' stroke='%1' stroke-width='2'/></svg>").arg(c);
}
} // namespace

void SettingsTab::buildLicensePage(QVBoxLayout* v, QWidget* w)
{
	// Alles Veränderliche liegt in einem eigenen Kasten, der nach Lizenzeingabe, Entfernen und Downloads neu
	// aufgebaut wird (rebuildLicensePage); die Zeilen der Erweiterungen aktualisieren sich einzeln (licenseResult).
	m_licenseBox = new QWidget(w);
	auto* bl = new QVBoxLayout(m_licenseBox);
	bl->setContentsMargins(0, 0, 0, 0);
	v->addWidget(m_licenseBox);
	fillLicensePage();
	// Einfügen der Lizenz: fest, nie neu aufgebaut (sonst verlöre ein offenes Kontextmenü sein Eingabefeld).
	auto T = [this](const char* k) { return rjText(m_backend, k); };
	const QJsonObject j = QJsonDocument::fromJson(m_backend->lizenzJson().toUtf8()).object();
	const QString st = j.value(QStringLiteral("status")).toString();
	const QJsonObject l = j.value(QStringLiteral("lizenz")).toObject();
	// Neue Lizenz einfügen: aufklappbar (ohne Lizenz gleich offen); daneben „Lizenz entfernen“.
	auto* toggle = new QPushButton(T("settings.license.paste.toggle"), w);
	auto* removeBtn = new QPushButton(T("settings.license.remove"), w);
	removeBtn->setObjectName(QStringLiteral("licenseRemove"));
	removeBtn->setVisible(st != QLatin1String("fehlt"));
	m_licenseRemoveBtn = removeBtn;
	auto* pasteBox = new QWidget(w);
	auto* pb = new QVBoxLayout(pasteBox);
	pb->setContentsMargins(0, 0, 0, 0);
	auto* editBox = new RjPlainTextEdit(pasteBox);
	editBox->setPlaceholderText(QStringLiteral("-----BEGIN REMOTEJOE LIZENZ-----\n…\n-----END REMOTEJOE LIZENZ-----"));
	editBox->setMinimumHeight(120);
	pb->addWidget(editBox);
	auto* row = new QHBoxLayout;
	auto* apply = new QPushButton(T("settings.license.apply"), pasteBox);
	auto* result = new QLabel(pasteBox);
	result->setWordWrap(true);
	row->addWidget(apply);
	row->addWidget(result, 1);
	pb->addLayout(row);
	pasteBox->setVisible(l.isEmpty());
	auto* tl = new QHBoxLayout;
	tl->addWidget(toggle);
	tl->addWidget(removeBtn);
	tl->addStretch(1);
	v->addSpacing(4);
	v->addLayout(tl);
	v->addWidget(pasteBox);
	connect(toggle, &QPushButton::clicked, this, [pasteBox, editBox] {
		pasteBox->setVisible(!pasteBox->isVisible());
		if (pasteBox->isVisible())
			editBox->setFocus();
	});
	connect(removeBtn, &QPushButton::clicked, this, [this, T] {
		if (QMessageBox::question(this, T("settings.license.remove"), T("settings.license.remove.ask"), QMessageBox::Yes | QMessageBox::Cancel, QMessageBox::Cancel) != QMessageBox::Yes)
			return;
		const QJsonObject r = QJsonDocument::fromJson(this->edit({ { QStringLiteral("op"), QStringLiteral("lizenz_entfernen") } }).toUtf8()).object();
		if (r.contains(QStringLiteral("error")))
		{
			QMessageBox::warning(this, T("settings.license.remove"), r.value(QStringLiteral("error")).toString());
			return;
		}
		m_licenseRemoved = true;
		m_pluginLast.clear();
		emit status(T("settings.license.removed"));
		rebuildLicensePage();
	});
	connect(apply, &QPushButton::clicked, this, [this, editBox, result, T] {
		const QJsonObject r = QJsonDocument::fromJson(m_backend->lizenzSpeichern(editBox->toPlainText()).toUtf8()).object();
		if (r.contains(QStringLiteral("error")))
		{
			result->setText(T("settings.license.failed").arg(r.value(QStringLiteral("error")).toString()));
			return;
		}
		editBox->clear();
		const QString whoName = r.value(QStringLiteral("name")).toString();
		QString msg;
		if (r.value(QStringLiteral("abgelaufen")).toBool())
			msg = T("settings.license.saved.expired").arg(whoName, r.value(QStringLiteral("version_bis")).toString());
		else if (r.value(QStringLiteral("unbeschraenkt")).toBool())
			msg = T("settings.license.saved.unlimited").arg(whoName);
		else
			msg = T("settings.license.saved").arg(whoName, r.value(QStringLiteral("version_bis")).toString());
		// Download der Erweiterungen läuft an: Quelle merken, Fehler je Erweiterung (z. B. fehlende Oberfunktion) zeigen.
		const QJsonObject ext = r.value(QStringLiteral("erweiterungen")).toObject();
		m_pluginLast.clear();
		m_pluginSource = ext.value(QStringLiteral("quelle")).toString(m_pluginSource);
		for (const QJsonValue& e : ext.value(QStringLiteral("fehler")).toArray())
			m_pluginLast.insert(e.toObject().value(QStringLiteral("id")).toString(), QJsonObject{ { QStringLiteral("state"), QStringLiteral("error") }, { QStringLiteral("error"), e.toObject().value(QStringLiteral("error")).toString() } });
		m_licenseApplied = true;
		emit status(msg);
		rebuildLicensePage();
	});
	v->addWidget(hint(T("settings.license.hint"), w));
}

void SettingsTab::rebuildLicensePage()
{
	if (!m_licenseBox)
		return;
	// Nie unter einem offenen Menü oder Dialog neu aufbauen (deren Widgets wären sonst gelöscht): später erneut.
	if (QApplication::activePopupWidget() || QApplication::activeModalWidget())
	{
		if (!m_licenseRebuildPending)
		{
			m_licenseRebuildPending = true;
			QTimer::singleShot(400, this, [this] {
				m_licenseRebuildPending = false;
				rebuildLicensePage();
			});
		}
		return;
	}
	m_pluginState.clear();
	m_pluginRows.clear();
	m_licenseRestart = nullptr;
	const auto children = m_licenseBox->findChildren<QWidget*>(QString(), Qt::FindDirectChildrenOnly);
	for (QWidget* c : children)
	{
		m_licenseBox->layout()->removeWidget(c);
		c->deleteLater();
	}
	while (QLayoutItem* it = m_licenseBox->layout()->takeAt(0))
		delete it;
	m_extState.clear();
	if (m_extBox)
	{
		for (QWidget* c : m_extBox->findChildren<QWidget*>(QString(), Qt::FindDirectChildrenOnly))
		{
			m_extBox->layout()->removeWidget(c);
			c->deleteLater();
		}
		while (QLayoutItem* it = m_extBox->layout()->takeAt(0))
			delete it;
	}
	fillLicensePage();
	refreshSummaries();
}

// Statuszeile einer Erweiterung aus dem Lizenz-JSON (installiert, geladen, wartend, laufender Download, letzter
// Downloadstand) – herstellerneutral; Namen kommen aus den Manifesten.
QString SettingsTab::pluginStateText(const QString& id, const QJsonObject& j, const QJsonObject& mod) const
{
	auto T = [this](const char* k) { return rjText(m_backend, k); };
	const bool licensed = mod.value(QStringLiteral("lizenziert")).toBool();
	QJsonObject inst;
	for (const QJsonValue& e : j.value(QStringLiteral("installiert")).toArray())
		if (e.toObject().value(QStringLiteral("id")).toString() == id)
			inst = e.toObject();
	const QString version = inst.value(QStringLiteral("version")).toString();
	if (mod.value(QStringLiteral("abgeschaltet")).toBool())
		return T("settings.license.ext.switched_off").arg(version);
	for (const QJsonValue& r : j.value(QStringLiteral("laufend")).toArray())
		if (r.toString() == id)
			return T("settings.license.ext.downloading").arg(j.value(QStringLiteral("quelle")).toString(m_pluginSource));
	QJsonObject last = m_pluginLast.value(id);
	if (last.isEmpty())
		last = j.value(QStringLiteral("ergebnisse")).toObject().value(id).toObject();
	if (!last.isEmpty())
	{
		const QString st = last.value(QStringLiteral("state")).toString();
		if (st == QLatin1String("error"))
			return T("settings.license.ext.error").arg(last.value(QStringLiteral("error")).toString());
		if (st == QLatin1String("unavailable"))
			return T("settings.license.ext.unavailable");
		if (st == QLatin1String("incompatible"))
			return T("settings.license.ext.incompatible").arg(last.value(QStringLiteral("error")).toString());
		if (st == QLatin1String("installed"))
			return T("settings.license.ext.pending").arg(last.value(QStringLiteral("version")).toString());
		if (st == QLatin1String("available"))
			return T("settings.license.ext.available").arg(last.value(QStringLiteral("version")).toString());
	}
	if (inst.value(QStringLiteral("wartet")).toBool())
		return T("settings.license.ext.pending").arg(version);
	QStringList missing;
	for (const QJsonValue& m : mod.value(QStringLiteral("fehlt")).toArray())
		missing << QStringLiteral("„") + m.toString() + QStringLiteral("“");
	if (licensed && !missing.isEmpty())
		return T("settings.license.ext.missingdep").arg(missing.join(QStringLiteral(", ")));
	for (const QJsonValue& e : j.value(QStringLiteral("ladefehler")).toArray())
	{
		const QString pfad = e.toObject().value(QStringLiteral("pfad")).toString();
		if (pfad == id || pfad.contains(QStringLiteral("/") + id + QStringLiteral("/")) || pfad.contains(QStringLiteral("\\") + id + QStringLiteral("\\")))
			return T("settings.license.ext.error").arg(e.toObject().value(QStringLiteral("fehler")).toString());
	}
	if (inst.value(QStringLiteral("geladen")).toBool())
	{
		if (!licensed)
			return T("settings.license.ext.unlicensed").arg(version);
		if (last.value(QStringLiteral("state")).toString() == QLatin1String("uptodate"))
			return T("settings.license.ext.uptodate").arg(version);
		return T("settings.license.ext.loaded").arg(version);
	}
	if (!version.isEmpty())
		return licensed ? T("settings.license.ext.installed").arg(version) : version;
	if (licensed && j.value(QStringLiteral("status")).toString() == QLatin1String("gueltig"))
		return j.value(QStringLiteral("wartung_grund")).isString() ? T("settings.license.ext.nomaint") : T("settings.license.ext.notinstalled");
	return {};
}

void SettingsTab::licenseResult(const QJsonObject& r)
{
	const QString id = r.value(QStringLiteral("id")).toString();
	if (id.isEmpty() || !m_licenseBox)
		return;
	m_pluginLast.insert(id, r);
	if (r.value(QStringLiteral("state")).toString() == QLatin1String("installed") && m_licenseRestart)
		m_licenseRestart->setVisible(true);
	{
		const QJsonObject j = QJsonDocument::fromJson(m_backend->lizenzJson().toUtf8()).object();
		const QString text = pluginStateText(id, j, m_pluginRows.value(id));
		if (QLabel* l = m_extState.value(id))
			l->setText(text);
		extLog(QStringLiteral("%1: %2").arg(m_pluginRows.value(id).value(QStringLiteral("name")).toString(id), text));
	}
	if (QLabel* l = m_pluginState.value(id))
	{
		const QJsonObject j = QJsonDocument::fromJson(m_backend->lizenzJson().toUtf8()).object();
		l->setText(pluginStateText(id, j, m_pluginRows.value(id)));
	}
	else if (!m_licenseRebuildPending)
	{
		m_licenseRebuildPending = true;
		QTimer::singleShot(0, this, [this] {
			m_licenseRebuildPending = false;
			rebuildLicensePage();
		});
	}
}

void SettingsTab::fillLicensePage()
{
	QWidget* w = m_licenseBox;
	auto* v = static_cast<QVBoxLayout*>(m_licenseBox->layout());
	auto T = [this](const char* k) { return rjText(m_backend, k); };
	const QJsonObject j = QJsonDocument::fromJson(m_backend->lizenzJson().toUtf8()).object();
	const QString st = j.value(QStringLiteral("status")).toString();
	const QJsonObject l = j.value(QStringLiteral("lizenz")).toObject();
	const bool dark = w->palette().color(QPalette::Window).lightness() < 128;
	const qreal dpr = w->devicePixelRatioF();
	// Gemessene Farben (WCAG ≥ 4,5:1 auf hell bzw. dunkel).
	const QString green = dark ? QStringLiteral("#33d17a") : QStringLiteral("#1a7544");
	const QString orange = dark ? QStringLiteral("#ff7800") : QStringLiteral("#a64800");
	const QString grey = w->palette().color(QPalette::PlaceholderText).name();
	const bool valid = st == QLatin1String("gueltig");
	// Gesperrt: Signatur gültig, aber die Erweiterungen haben sich abgeschaltet (Sperre in den Erweiterungen).
	const bool gesperrt = valid && j.value(QStringLiteral("gesperrt")).toBool();
	const QString red = dark ? QStringLiteral("#ff6b6b") : QStringLiteral("#c62828");
	const QString col = gesperrt ? red : valid ? green : (st == QLatin1String("abgelaufen") || st == QLatin1String("ungueltig")) ? orange : grey;
	const QString wartungGrund = j.value(QStringLiteral("wartung_grund")).toString();
	if (const QString q = l.value(QStringLiteral("url")).toString(); !q.isEmpty())
		m_pluginSource = QUrl(q).host();

	// Neustart nötig: deutlich hervorgehoben, mit Knopf (wie „Jetzt neu starten“ nach einem Update).
	auto* pending = new QFrame(w);
	m_licenseRestart = pending;
	pending->setObjectName(QStringLiteral("rjLicenseRestart"));
	pending->setStyleSheet(QStringLiteral("QFrame#rjLicenseRestart { background: #e07000; border-radius: 6px; }"
	                                      "QFrame#rjLicenseRestart QLabel { color: #ffffff; font-weight: bold; }"));
	auto* pl = new QHBoxLayout(pending);
	pl->setContentsMargins(12, 8, 12, 8);
	auto* pendingText = new QLabel(T("settings.license.restart"), pending);
	pendingText->setWordWrap(true);
	auto* restart = new QPushButton(T("settings.license.restart.now"), pending);
	pl->addWidget(pendingText, 1);
	pl->addWidget(restart);
	bool anyInstalledResult = false;
	for (auto it = m_pluginLast.cbegin(); it != m_pluginLast.cend(); ++it)
		anyInstalledResult = anyInstalledResult || it.value().value(QStringLiteral("state")).toString() == QLatin1String("installed");
	// Installiert, aber in diesem Lauf nicht geladen (z. B. gerade heruntergeladen): erst der Neustart macht es aktiv.
	for (const QJsonValue& e : j.value(QStringLiteral("installiert")).toArray())
		if (const QJsonObject o = e.toObject(); valid && !o.value(QStringLiteral("version")).toString().isEmpty() && !o.value(QStringLiteral("geladen")).toBool())
			anyInstalledResult = true;
	const bool removed = j.value(QStringLiteral("entfernt")).toBool() || m_licenseRemoved;
	if (removed)
		pendingText->setText(T("settings.license.restart.removed"));
	pending->setVisible(j.value(QStringLiteral("neustart")).toBool() || j.value(QStringLiteral("erweiterung_wartet")).toBool() || anyInstalledResult || removed);
	connect(restart, &QPushButton::clicked, this, [this, pendingText, T] {
		MainWindow::closeWindowThen(this, [label = QPointer<QLabel>(pendingText), text = T("settings.license.restart.failed")] {
			QProcess p;
			p.setProgram(QCoreApplication::applicationFilePath());
			auto env = QProcessEnvironment::systemEnvironment();
			env.insert(QStringLiteral("RJ_RESTART_WAIT"), QStringLiteral("1"));
			p.setProcessEnvironment(env);
			if (p.startDetached())
				qApp->quit();
			else if (label)
				label->setText(text);
		});
	});
	v->addWidget(pending);

	// Urkunde: doppelter Rahmen (außen kräftig, innen fein), Siegel oben rechts.
	auto* outer = new QFrame(w);
	outer->setObjectName(QStringLiteral("rjLicCert"));
	outer->setStyleSheet(QStringLiteral("QFrame#rjLicCert { border: 2px %2 %1; border-radius: 10px; }"
	                                    "QFrame#rjLicCertIn { border: 1px %2 %1; border-radius: 7px; }"
	                                    "QFrame#rjLicRule { border: none; border-top: 1px dashed %1; }"
	                                    "QFrame#rjLicList { border: 1px solid palette(mid); border-radius: 6px; }")
	                         .arg(col, st == QLatin1String("fehlt") ? QStringLiteral("dashed") : QStringLiteral("solid")));
	auto* ol = new QVBoxLayout(outer);
	ol->setContentsMargins(4, 4, 4, 4);
	auto* inner = new QFrame(outer);
	inner->setObjectName(QStringLiteral("rjLicCertIn"));
	ol->addWidget(inner);
	auto* il = new QVBoxLayout(inner);
	il->setContentsMargins(16, 14, 16, 14);
	il->setSpacing(8);

	auto* head = new QHBoxLayout;
	auto* titles = new QVBoxLayout;
	titles->setSpacing(2);
	auto* state = new QLabel(gesperrt ? T("settings.license.cert.revoked") : valid ? T("settings.license.cert.valid") : st == QLatin1String("abgelaufen") ? T("settings.license.cert.expired")
	                                 : st == QLatin1String("ungueltig") ? T("settings.license.cert.invalid") : T("settings.license.cert.missing"), inner);
	state->setStyleSheet(QStringLiteral("color: %1; font-weight: bold;").arg(col == grey ? w->palette().color(QPalette::WindowText).name() : col));
	auto* product = new QLabel(m_backend->appEdition(), inner);
	QFont pf = product->font();
	pf.setPointSizeF(pf.pointSizeF() * 1.6);
	pf.setBold(true);
	product->setFont(pf);
	QString who;
	if (!l.isEmpty())
	{
		QStringList parts;
		for (const char* k : { "unternehmen", "name", "email" })
			if (const QString s = l.value(QString::fromLatin1(k)).toString(); !s.isEmpty())
				parts << s;
		who = parts.join(QStringLiteral(" · "));
	}
	else
		who = st == QLatin1String("ungueltig") ? j.value(QStringLiteral("fehler")).toString() : T("settings.license.cert.sub.basic");
	auto* sub = new QLabel(who, inner);
	sub->setObjectName(QStringLiteral("rjMuted"));
	sub->setWordWrap(true);
	sub->setTextInteractionFlags(Qt::TextSelectableByMouse);
	titles->addWidget(state);
	titles->addWidget(product);
	titles->addWidget(sub);
	if (gesperrt)
	{
		auto* rv = new QLabel(T("settings.license.revoked.text"), inner);
		rv->setWordWrap(true);
		rv->setStyleSheet(QStringLiteral("color: %1; font-weight: bold;").arg(red));
		titles->addWidget(rv);
	}
	head->addLayout(titles, 1);
	auto* seal = new QLabel(inner);
	// Gesperrt: Siegel ohne Haken und gestrichelt wie ohne Lizenz, Hinweis „Lizenz gesperrt“ statt „Signatur geprüft“.
	seal->setPixmap(licSvg(sealSvg(col, valid && !gesperrt), 72, dpr));
	seal->setToolTip(gesperrt ? T("settings.license.cert.revoked") : valid ? T("settings.license.seal.ok") : QString());
	head->addWidget(seal, 0, Qt::AlignTop);
	il->addLayout(head);

	if (!l.isEmpty())
	{
		auto* rule = new QFrame(inner);
		rule->setObjectName(QStringLiteral("rjLicRule"));
		rule->setFixedHeight(1);
		il->addWidget(rule);
		auto* grid = new QGridLayout;
		grid->setHorizontalSpacing(24);
		auto cell = [&](int c, const QString& label, const QString& value, const QString& badge) {
			auto* lab = new QLabel(label, inner);
			lab->setObjectName(QStringLiteral("rjMuted"));
			auto* row = new QHBoxLayout;
			row->setSpacing(8);
			auto* val = new QLabel(value, inner);
			QFont f = val->font();
			f.setBold(true);
			val->setFont(f);
			row->addWidget(val);
			if (!badge.isEmpty())
			{
				auto* b = new QLabel(badge, inner);
				b->setStyleSheet(QStringLiteral("color: %1; border: 1px solid %1; border-radius: 4px; padding: 0 6px;").arg(green));
				row->addWidget(b);
			}
			row->addStretch(1);
			grid->addWidget(lab, 0, c);
			grid->addLayout(row, 1, c);
		};
		const bool unlimited = l.value(QStringLiteral("unbeschraenkt")).toBool();
		cell(0, T("settings.license.f.validity"), unlimited ? T("settings.license.unlimited") : T("settings.license.f.until").arg(l.value(QStringLiteral("version_bis")).toString()),
		     unlimited && valid ? T("settings.license.badge.permanent") : QString());
		cell(1, T("settings.license.f.maint"), T(l.value(QStringLiteral("wartung")).toBool() ? "settings.license.f.maint.on" : "settings.license.f.maint.off")
		                                           .arg(l.value(QStringLiteral("wartung_bis")).toString()), QString());
		grid->setColumnStretch(0, 1);
		grid->setColumnStretch(1, 1);
		il->addLayout(grid);
	}

	// Erweiterungen: alle bekannten (auch künftige), lizenzierte mit Haken und Stand (Version, geladen, Download),
	// nicht lizenzierte ausgegraut mit Schloss.
	auto* modTitle = new QLabel(T("settings.license.modules"), inner);
	modTitle->setObjectName(QStringLiteral("rjMuted"));
	il->addSpacing(4);
	il->addWidget(modTitle);
	auto* list = new QFrame(inner);
	list->setObjectName(QStringLiteral("rjLicList"));
	auto* ll = new QGridLayout(list);
	ll->setContentsMargins(10, 4, 10, 4);
	ll->setHorizontalSpacing(8);
	ll->setVerticalSpacing(0);
	QJsonArray mods = l.value(QStringLiteral("module")).toArray();
	if (mods.isEmpty())
		mods = j.value(QStringLiteral("alle_module")).toArray();
	int rowNo = 0;
	for (const auto& m : mods)
	{
		const QJsonObject o = m.toObject();
		const QString id = o.value(QStringLiteral("id")).toString();
		const bool off = o.value(QStringLiteral("abgeschaltet")).toBool();
		const bool on = valid && o.value(QStringLiteral("lizenziert")).toBool() && !off;
		auto* icon = new QLabel(list);
		icon->setPixmap(licSvg(markSvg(on ? green : grey, on), 18, dpr));
		icon->setContentsMargins(0, 5, 0, 5);
		auto* name = new QLabel(o.value(QStringLiteral("name")).toString(), list);
		auto* stateL = new QLabel(T(off ? "settings.license.mod.switched_off" : on ? "settings.license.mod.on" : "settings.license.mod.off"), list);
		auto* detail = new QLabel(pluginStateText(id, j, o), list);
		detail->setWordWrap(true);
		detail->setObjectName(QStringLiteral("rjMuted"));
		detail->setTextInteractionFlags(Qt::TextSelectableByMouse);
		if (off)
		{
			icon->setPixmap(licSvg(markSvg(red, false), 18, dpr));
			stateL->setStyleSheet(QStringLiteral("color: %1; font-weight: bold;").arg(red));
		}
		else if (on)
			stateL->setStyleSheet(QStringLiteral("color: %1;").arg(green));
		else
		{
			name->setObjectName(QStringLiteral("rjMuted"));
			stateL->setObjectName(QStringLiteral("rjMuted"));
			name->setEnabled(false);
			stateL->setEnabled(false);
			detail->setEnabled(false);
		}
		ll->addWidget(icon, rowNo, 0);
		ll->addWidget(name, rowNo, 1);
		ll->addWidget(detail, rowNo, 2);
		ll->addWidget(stateL, rowNo, 3, Qt::AlignRight);
		m_pluginState.insert(id, detail);
		m_pluginRows.insert(id, o);
		++rowNo;
	}
	ll->setColumnStretch(1, 1);
	ll->setColumnStretch(2, 2);
	il->addWidget(list);
	if (!l.isEmpty())
	{
		auto* foot = new QLabel(T("settings.license.sig").arg(l.value(QStringLiteral("id")).toString()), inner);
		foot->setObjectName(QStringLiteral("rjMuted"));
		foot->setTextInteractionFlags(Qt::TextSelectableByMouse);
		il->addWidget(foot);
	}
	v->addWidget(outer);

	// Bezug, Kennwort und „Erweiterungen aktualisieren“ stehen unter Updates → Erweiterungen (nur mit Lizenz).
	fillExtensionsPage(j, l, valid);

	// Der Bereich „Neue Lizenz einfügen“ steht fest unter diesem Kasten (buildLicensePage) und wird nie neu
	// aufgebaut; hier nur, ob „Lizenz entfernen“ sichtbar ist.
	if (m_licenseRemoveBtn)
		m_licenseRemoveBtn->setVisible(st != QLatin1String("fehlt") && !j.value(QStringLiteral("entfernt")).toBool());
	if (m_licenseApplied && m_licenseRestart)
		m_licenseRestart->setVisible(true);
}

QString SettingsTab::licenseSummary() const
{
	const QJsonObject j = QJsonDocument::fromJson(m_backend->lizenzJson().toUtf8()).object();
	const QString st = j.value(QStringLiteral("status")).toString();
	const QString bis = j.value(QStringLiteral("lizenz")).toObject().value(QStringLiteral("version_bis")).toString();
	if (st == QLatin1String("gueltig"))
		return j.value(QStringLiteral("lizenz")).toObject().value(QStringLiteral("unbeschraenkt")).toBool()
		           ? rjText(m_backend, "settings.license.sum.unlimited")
		           : rjText(m_backend, "settings.license.sum.valid").arg(bis);
	if (st == QLatin1String("abgelaufen"))
		return rjText(m_backend, "settings.license.sum.expired").arg(bis);
	return rjText(m_backend, "settings.license.sum.missing");
}

// Lizenz aus der Schlüsseldatenbank übernommen (gilt erst nach dem Neustart): orangefarbener Hinweis in der
// Statuszeile mit Knopf „remotejoe jetzt neu starten“ (gleicher Ablauf wie nach einem Update).
void MainWindow::licenseNoticeAfterUnlock()
{
	const QJsonObject j = QJsonDocument::fromJson(m_backend->lizenzJson().toUtf8()).object();
	if (!j.value(QStringLiteral("aus_kdbx")).toBool() || m_licenseNotice)
		return;
	m_licenseNotice = new QFrame(this);
	m_licenseNotice->setObjectName(QStringLiteral("rjLicenseRestart"));
	m_licenseNotice->setStyleSheet(QStringLiteral("QFrame#rjLicenseRestart { background: #e07000; border-radius: 4px; }"
	                                              "QFrame#rjLicenseRestart QLabel { color: #ffffff; font-weight: bold; }"));
	auto* lay = new QHBoxLayout(m_licenseNotice);
	lay->setContentsMargins(8, 2, 4, 2);
	auto* text = new QLabel(T(m_backend, "license.from_kdbx"), m_licenseNotice);
	auto* restart = new QPushButton(T(m_backend, "settings.license.restart.now"), m_licenseNotice);
	lay->addWidget(text, 1);
	lay->addWidget(restart);
	statusBar()->addPermanentWidget(m_licenseNotice, 1);
	connect(restart, &QPushButton::clicked, this, [this, text] {
		restartProgram([this, text] { text->setText(T(m_backend, "settings.license.restart.failed")); });
	});
}

void MainWindow::restartProgram(std::function<void()> failed)
{
	closeThen([failed] {
		QProcess p;
		p.setProgram(QCoreApplication::applicationFilePath());
		auto env = QProcessEnvironment::systemEnvironment();
		env.insert(QStringLiteral("RJ_RESTART_WAIT"), QStringLiteral("1"));
		p.setProcessEnvironment(env);
		if (p.startDetached())
			qApp->quit();
		else
			failed();
	});
}

void MainWindow::pluginStartGuard()
{
	const QJsonObject j = QJsonDocument::fromJson(edit({ { QStringLiteral("op"), QStringLiteral("plugins_safe_mode") } }).toUtf8()).object();
	if (!j.value(QStringLiteral("aktiv")).toBool())
	{
		// Stabiler Start: nach 30 s die Startmarke entfernen (beim regulären Beenden geschieht das ohnehin).
		QTimer::singleShot(30000, this, [this] { edit({ { QStringLiteral("op"), QStringLiteral("plugins_start_ok") } }); });
		return;
	}
	if (m_safeModeNotice)
		return;
	QStringList last;
	for (const QJsonValue& v : j.value(QStringLiteral("zuletzt")).toArray())
		last << v.toString();
	const bool crash = j.value(QStringLiteral("grund")).toString() == QLatin1String("absturz");
	const QString msg = crash ? T(m_backend, "plugins.safe.crash").arg(last.isEmpty() ? QStringLiteral("–") : last.join(QStringLiteral(", ")))
	                          : T(m_backend, "plugins.safe.requested");
	m_safeModeNotice = new QFrame(this);
	m_safeModeNotice->setObjectName(QStringLiteral("rjSafeMode"));
	m_safeModeNotice->setStyleSheet(QStringLiteral("QFrame#rjSafeMode { background: #e07000; border-radius: 4px; }"
	                                               "QFrame#rjSafeMode QLabel { color: #ffffff; font-weight: bold; }"));
	auto* lay = new QHBoxLayout(m_safeModeNotice);
	lay->setContentsMargins(8, 2, 4, 2);
	auto* text = new QLabel(msg, m_safeModeNotice);
	text->setWordWrap(true);
	text->setToolTip(T(m_backend, "plugins.safe.folder").arg(j.value(QStringLiteral("ordner")).toString()));
	auto* restart = new QPushButton(T(m_backend, "plugins.safe.restart"), m_safeModeNotice);
	restart->setObjectName(QStringLiteral("safeModeRestart"));
	auto* update = new QPushButton(T(m_backend, "plugins.safe.update"), m_safeModeNotice);
	update->setObjectName(QStringLiteral("safeModeUpdate"));
	lay->addWidget(text, 1);
	lay->addWidget(restart);
	lay->addWidget(update);
	statusBar()->addPermanentWidget(m_safeModeNotice, 1);
	qWarning("remotejoe: %s", qPrintable(msg));
	connect(restart, &QPushButton::clicked, this, [this, text] {
		restartProgram([this, text] { text->setText(T(m_backend, "settings.license.restart.failed")); });
	});
	connect(update, &QPushButton::clicked, this, [this] { openSettings(QStringLiteral("updates_ext")); });
}

QWidget* SettingsTab::pageExtensions()
{
	auto T = [this](const char* k) { return rjText(m_backend, k); };
	auto* w = new QWidget;
	auto* v = new QVBoxLayout(w);
	m_extBox = new QWidget(w);
	auto* bl = new QVBoxLayout(m_extBox);
	bl->setContentsMargins(0, 0, 0, 0);
	v->addWidget(m_extBox);
	// Protokoll bleibt beim Neuaufbau erhalten.
	auto* head = new QLabel(T("update.sec.log").toUpper(), w);
	head->setObjectName(QStringLiteral("rjMuted"));
	QFont hf = head->font();
	hf.setPointSizeF(hf.pointSizeF() * 0.85);
	hf.setWeight(QFont::DemiBold);
	head->setFont(hf);
	head->setContentsMargins(0, 10, 0, 2);
	v->addWidget(head);
	m_extLog = new RjPlainTextEdit(w);
	m_extLog->setReadOnly(true);
	m_extLog->setFont(QFontDatabase::systemFont(QFontDatabase::FixedFont));
	m_extLog->setMinimumHeight(110);
	m_extLog->setPlaceholderText(T("update.log.empty"));
	v->addWidget(m_extLog, 1);
	auto* copyRow = new QHBoxLayout;
	auto* copy = new QPushButton(faIcon(QStringLiteral("r-copy")), T("update.log.copy"), w);
	connect(copy, &QPushButton::clicked, this, [this] { QGuiApplication::clipboard()->setText(m_extLog->toPlainText()); });
	copyRow->addWidget(copy);
	copyRow->addStretch(1);
	v->addLayout(copyRow);
	return w;
}

void SettingsTab::extLog(const QString& text)
{
	if (m_extLog && !text.isEmpty())
		m_extLog->appendPlainText(QTime::currentTime().toString(QStringLiteral("HH:mm:ss")) + QStringLiteral("  ") + text);
}

void SettingsTab::fillExtensionsPage(const QJsonObject& j, const QJsonObject& l, bool valid)
{
	// Nur mit eingespielter Lizenz sichtbar.
	if (auto it = m_areas.find(QStringLiteral("updates_ext")); it != m_areas.end())
		it->item->setHidden(l.isEmpty());
	if (!m_extBox || l.isEmpty())
		return;
	auto T = [this](const char* k) { return rjText(m_backend, k); };
	QWidget* w = m_extBox;
	auto* v = static_cast<QVBoxLayout*>(m_extBox->layout());
	auto section = [&](const QString& text) {
		auto* h = new QLabel(text.toUpper(), w);
		h->setObjectName(QStringLiteral("rjMuted"));
		QFont f = h->font();
		f.setPointSizeF(f.pointSizeF() * 0.85);
		f.setWeight(QFont::DemiBold);
		h->setFont(f);
		h->setContentsMargins(0, 10, 0, 2);
		v->addWidget(h);
	};
	const bool dark = w->palette().color(QPalette::Window).lightness() < 128;
	const QString green = dark ? QStringLiteral("#33d17a") : QStringLiteral("#1a7544");
	const QString orange = dark ? QStringLiteral("#ff7800") : QStringLiteral("#a64800");
	const QString wartungGrund = j.value(QStringLiteral("wartung_grund")).toString();
	const bool maint = valid && l.value(QStringLiteral("wartung")).toBool();

	// Bezug: Quelle, Kennwort (eigenes im Schlüsselbund oder das der Lizenz), Wartung.
	section(T("ext.sec.source"));
	auto* f = new QFormLayout;
	auto* url = new QLabel(l.value(QStringLiteral("url")).toString(), w);
	url->setTextInteractionFlags(Qt::TextSelectableByMouse);
	url->setWordWrap(true);
	f->addRow(T("settings.license.f.url"), url);
	{
		auto* pwRow = new QHBoxLayout;
		const bool own = l.value(QStringLiteral("kennwort_eigen")).toBool();
		const bool have = own || l.value(QStringLiteral("kennwort")).toBool();
		auto* badge = new QLabel(T(own ? "ext.pw.own" : have ? "ext.pw.license" : "settings.license.f.pw.none"), w);
		badge->setStyleSheet(QStringLiteral("color: %1; border: 1px solid %1; border-radius: 4px; padding: 0 6px;").arg(have ? green : orange));
		auto* pw = new QLineEdit(w);
		pw->setEchoMode(QLineEdit::Password);
		pw->setPlaceholderText(T("ext.pw.new"));
		auto* save = new QPushButton(T("ext.pw.save"), w);
		auto* reset = new QPushButton(faIcon(QStringLiteral("rotate-left")), T("ext.pw.reset"), w);
		reset->setEnabled(own);
		pwRow->addWidget(badge);
		pwRow->addWidget(pw, 1);
		pwRow->addWidget(save);
		pwRow->addWidget(reset);
		f->addRow(T("settings.license.f.pw"), pwRow);
		connect(save, &QPushButton::clicked, this, [this, pw, T] {
			const QJsonObject r = QJsonDocument::fromJson(this->edit({ { QStringLiteral("op"), QStringLiteral("plugins_pw_set") }, { QStringLiteral("kennwort"), pw->text() } }).toUtf8()).object();
			pw->clear();
			extLog(r.contains(QStringLiteral("error")) ? r.value(QStringLiteral("error")).toString() : T("ext.pw.saved"));
			rebuildLicensePage();
		});
		connect(reset, &QPushButton::clicked, this, [this, T] {
			const QJsonObject r = QJsonDocument::fromJson(this->edit({ { QStringLiteral("op"), QStringLiteral("plugins_pw_reset") } }).toUtf8()).object();
			extLog(r.contains(QStringLiteral("error")) ? r.value(QStringLiteral("error")).toString() : T("ext.pw.resetdone"));
			rebuildLicensePage();
		});
	}
	auto* mt = new QLabel(T(l.value(QStringLiteral("wartung")).toBool() ? "settings.license.f.maint.on" : "settings.license.f.maint.off").arg(l.value(QStringLiteral("wartung_bis")).toString()), w);
	mt->setStyleSheet(QStringLiteral("color: %1;").arg(maint ? green : orange));
	f->addRow(T("settings.license.f.maint"), mt);
	v->addLayout(f);

	// Stand je lizenzierter Erweiterung.
	section(T("ext.sec.state"));
	auto* grid = new QGridLayout;
	grid->setHorizontalSpacing(12);
	QJsonArray mods = l.value(QStringLiteral("module")).toArray();
	int row = 0;
	for (const QJsonValue& m : mods)
	{
		const QJsonObject o = m.toObject();
		if (!o.value(QStringLiteral("lizenziert")).toBool())
			continue;
		const QString id = o.value(QStringLiteral("id")).toString();
		auto* icon = new QLabel(w);
		icon->setPixmap(faIcon(QStringLiteral("puzzle-piece")).pixmap(16, 16));
		auto* name = new QLabel(o.value(QStringLiteral("name")).toString(), w);
		auto* state = new QLabel(pluginStateText(id, j, o), w);
		state->setObjectName(QStringLiteral("rjMuted"));
		if (o.value(QStringLiteral("abgeschaltet")).toBool())
			state->setStyleSheet(QStringLiteral("color: %1; font-weight: bold;").arg(w->palette().color(QPalette::Window).lightness() < 128 ? QStringLiteral("#ff6b6b") : QStringLiteral("#c62828")));
		state->setWordWrap(true);
		state->setTextInteractionFlags(Qt::TextSelectableByMouse);
		grid->addWidget(icon, row, 0);
		grid->addWidget(name, row, 1);
		grid->addWidget(state, row, 2);
		m_extState.insert(id, state);
		m_pluginRows.insert(id, o);
		++row;
	}
	grid->setColumnStretch(2, 1);
	v->addLayout(grid);

	auto* urow = new QHBoxLayout;
	auto* updateBtn = new QPushButton(faIcon(QStringLiteral("download")), T("settings.license.update"), w);
	updateBtn->setObjectName(QStringLiteral("pluginsUpdate"));
	if (!maint)
	{
		updateBtn->setEnabled(false);
		updateBtn->setToolTip(wartungGrund);
	}
	urow->addWidget(updateBtn);
	// „Jetzt suchen“: nur nachsehen, nichts herunterladen (Ergebnis je Erweiterung in der Liste oben).
	auto* checkBtn = new QPushButton(faIcon(QStringLiteral("magnifying-glass")), T("settings.license.check"), w);
	checkBtn->setObjectName(QStringLiteral("pluginsCheck"));
	checkBtn->setToolTip(T("settings.license.check.tip"));
	if (!maint)
	{
		checkBtn->setEnabled(false);
		checkBtn->setToolTip(wartungGrund);
	}
	urow->addWidget(checkBtn);
	// Für den Fall, dass der Download nicht klappt: Pakete aus Dateien (gleiche Prüfungen, nur mit Wartung).
	auto* fileBtn = new QPushButton(faIcon(QStringLiteral("file-import")), T("ext.file.button"), w);
	fileBtn->setObjectName(QStringLiteral("pluginsFromFile"));
	if (!maint)
	{
		fileBtn->setEnabled(false);
		fileBtn->setToolTip(wartungGrund);
	}
	urow->addWidget(fileBtn);
	connect(fileBtn, &QPushButton::clicked, this, [this] { pluginsFromFile(); });
	urow->addStretch(1);
	// Neustart jederzeit (z. B. nach dem Einspielen aus Datei oder zum Nachladen einer Erweiterung).
	auto* restartBtn = new QPushButton(faIcon(QStringLiteral("arrows-rotate")), T("settings.license.restart.button"), w);
	restartBtn->setObjectName(QStringLiteral("pluginsRestart"));
	restartBtn->setToolTip(T("settings.license.restart.button.tip"));
	connect(restartBtn, &QPushButton::clicked, this, [this, T] {
		MainWindow::closeWindowThen(this, [self = QPointer<SettingsTab>(this), text = T("settings.license.restart.failed")] {
			QProcess p;
			p.setProgram(QCoreApplication::applicationFilePath());
			auto env = QProcessEnvironment::systemEnvironment();
			env.insert(QStringLiteral("RJ_RESTART_WAIT"), QStringLiteral("1"));
			p.setProcessEnvironment(env);
			if (p.startDetached())
				qApp->quit();
			else if (self)
				self->extLog(text);
		});
	});
	urow->addWidget(restartBtn);
	v->addLayout(urow);
	// Notausgang, falls eine Erweiterung den Start verhindert: Ordner nennen, den man herausverschieben kann.
	{
		const QJsonObject sm = QJsonDocument::fromJson(this->edit({ { QStringLiteral("op"), QStringLiteral("plugins_safe_mode") } }).toUtf8()).object();
		auto* rescue = new QLabel(T("plugins.safe.folder").arg(sm.value(QStringLiteral("ordner")).toString()), w);
		rescue->setObjectName(QStringLiteral("rjMuted"));
		rescue->setWordWrap(true);
		rescue->setTextInteractionFlags(Qt::TextSelectableByMouse);
		v->addWidget(rescue);
	}
	if (!maint && !wartungGrund.isEmpty())
	{
		auto* why = new QLabel(wartungGrund, w);
		why->setObjectName(QStringLiteral("rjMuted"));
		why->setWordWrap(true);
		v->addWidget(why);
	}
	auto sync = [this, T](const char* op, const char* startedKey) {
		const QJsonObject r = QJsonDocument::fromJson(this->edit({ { QStringLiteral("op"), QString::fromLatin1(op) } }).toUtf8()).object();
		if (r.contains(QStringLiteral("error")))
		{
			extLog(r.value(QStringLiteral("error")).toString());
			return;
		}
		m_pluginLast.clear();
		const QJsonArray started = r.value(QStringLiteral("gestartet")).toArray();
		extLog(started.isEmpty() ? T("settings.license.update.none") : T(startedKey).arg(r.value(QStringLiteral("quelle")).toString()));
		for (const QJsonValue& e : r.value(QStringLiteral("fehler")).toArray())
		{
			const QJsonObject eo = e.toObject();
			m_pluginLast.insert(eo.value(QStringLiteral("id")).toString(), QJsonObject{ { QStringLiteral("state"), QStringLiteral("error") }, { QStringLiteral("error"), eo.value(QStringLiteral("error")).toString() } });
			extLog(QStringLiteral("%1: %2").arg(eo.value(QStringLiteral("id")).toString(), eo.value(QStringLiteral("error")).toString()));
		}
		rebuildLicensePage();
	};
	connect(updateBtn, &QPushButton::clicked, this, [sync] { sync("plugins_update", "settings.license.update.started"); });
	connect(checkBtn, &QPushButton::clicked, this, [sync] { sync("plugins_check", "settings.license.check.started"); });
}

void SettingsTab::pluginsFromFile()
{
	auto T = [this](const char* k) { return rjText(m_backend, k); };
	const QStringList files = QFileDialog::getOpenFileNames(this, T("ext.file.title"), QStandardPaths::writableLocation(QStandardPaths::DownloadLocation), T("ext.file.filter"));
	if (files.isEmpty())
		return;
	auto list = [&files] {
		QJsonArray a;
		for (const QString& f : files)
			a.append(f);
		return a;
	};
	const QJsonObject r = QJsonDocument::fromJson(edit({ { QStringLiteral("op"), QStringLiteral("plugins_file_check") }, { QStringLiteral("dateien"), list() } }).toUtf8()).object();
	if (r.contains(QStringLiteral("error")))
	{
		extLog(r.value(QStringLiteral("error")).toString());
		return;
	}
	QDialog* dlg = fileCheckDialog(r, files);
	if (dlg->exec() != QDialog::Accepted)
	{
		delete dlg;
		return;
	}
	delete dlg;
	const QJsonObject done = QJsonDocument::fromJson(edit({ { QStringLiteral("op"), QStringLiteral("plugins_file_install") }, { QStringLiteral("dateien"), list() } }).toUtf8()).object();
	if (done.contains(QStringLiteral("error")))
	{
		extLog(done.value(QStringLiteral("error")).toString());
		return;
	}
	for (const QJsonValue& e : done.value(QStringLiteral("eingespielt")).toArray())
	{
		const QJsonObject o = e.toObject();
		const QString id = o.value(QStringLiteral("id")).toString();
		m_pluginLast.insert(id, o);
		extLog(T("ext.file.done").arg(m_pluginRows.value(id).value(QStringLiteral("name")).toString(id), o.value(QStringLiteral("version")).toString(),
		                               QFileInfo(o.value(QStringLiteral("datei")).toString()).fileName()));
	}
	rebuildLicensePage();
}

QDialog* SettingsTab::fileCheckDialog(const QJsonObject& r, const QStringList& files)
{
	Q_UNUSED(files)
	auto T = [this](const char* k) { return rjText(m_backend, k); };
	const bool dark = palette().color(QPalette::Window).lightness() < 128;
	const QString green = dark ? QStringLiteral("#33d17a") : QStringLiteral("#1a7544");
	const QString orange = dark ? QStringLiteral("#ff7800") : QStringLiteral("#a64800");
	auto* dlg = new QDialog(this);
	dlg->setObjectName(QStringLiteral("extFileCheck"));
	dlg->setWindowTitle(T("ext.file.title"));
	dlg->resize(640, 600);
	auto* outer = new QVBoxLayout(dlg);
	auto* scroll = new QScrollArea(dlg);
	scroll->setWidgetResizable(true);
	scroll->setFrameShape(QFrame::NoFrame);
	auto* body = new QWidget(scroll);
	auto* v = new QVBoxLayout(body);
	v->setContentsMargins(0, 0, 0, 0);
	auto line = [&](bool ok, const QString& text) {
		auto* l = new QLabel(QStringLiteral("<span style=\"color:%1\">%2</span> %3").arg(ok ? green : orange, ok ? QStringLiteral("✓") : QStringLiteral("✗"), text.toHtmlEscaped()), body);
		l->setWordWrap(true);
		l->setTextInteractionFlags(Qt::TextSelectableByMouse);
		l->setContentsMargins(16, 0, 0, 0);
		v->addWidget(l);
	};
	for (const QJsonValue& pv : r.value(QStringLiteral("pakete")).toArray())
	{
		const QJsonObject p = pv.toObject();
		const QString inst = p.value(QStringLiteral("installiert")).toString();
		const QString neu = p.value(QStringLiteral("neu")).toString();
		auto* head = new QLabel(QStringLiteral("<b>%1</b>&nbsp;&nbsp;%2").arg(p.value(QStringLiteral("name")).toString().toHtmlEscaped(),
		                                                                     neu.isEmpty() ? QString() : (inst.isEmpty() ? T("ext.file.new").arg(neu) : T("ext.file.update").arg(inst, neu)).toHtmlEscaped()),
		                        body);
		head->setContentsMargins(0, 8, 0, 0);
		v->addWidget(head);
		auto* file = new QLabel(p.value(QStringLiteral("dateiname")).toString(), body);
		file->setObjectName(QStringLiteral("rjMuted"));
		file->setContentsMargins(16, 0, 0, 0);
		v->addWidget(file);
		for (const QJsonValue& cv : p.value(QStringLiteral("pruefungen")).toArray())
		{
			const QJsonObject c = cv.toObject();
			line(c.value(QStringLiteral("ok")).toBool(), QStringLiteral("%1: %2").arg(c.value(QStringLiteral("was")).toString(), c.value(QStringLiteral("text")).toString()));
		}
	}
	const QJsonObject z = r.value(QStringLiteral("zusammenspiel")).toObject();
	auto* zh = new QLabel(QStringLiteral("<b>%1</b>").arg(T("ext.file.together").toHtmlEscaped()), body);
	zh->setContentsMargins(0, 12, 0, 0);
	v->addWidget(zh);
	const QJsonArray probs = z.value(QStringLiteral("probleme")).toArray();
	if (probs.isEmpty())
		line(true, T("ext.file.together.ok"));
	for (const QJsonValue& pr : probs)
		line(false, pr.toString());
	if (!probs.isEmpty())
	{
		auto* hint = new QLabel(z.value(QStringLiteral("hinweis")).toString(), body);
		hint->setWordWrap(true);
		hint->setContentsMargins(16, 4, 0, 0);
		v->addWidget(hint);
	}
	v->addStretch(1);
	scroll->setWidget(body);
	outer->addWidget(scroll, 1);
	const bool ok = r.value(QStringLiteral("ok")).toBool();
	auto* sum = new QLabel(T(ok ? "ext.file.ok" : "ext.file.notok"), dlg);
	sum->setWordWrap(true);
	sum->setStyleSheet(QStringLiteral("color: %1; font-weight: bold;").arg(ok ? green : orange));
	outer->addWidget(sum);
	auto* box = new QDialogButtonBox(dlg);
	auto* install = box->addButton(T("ext.file.install"), QDialogButtonBox::AcceptRole);
	install->setObjectName(QStringLiteral("extFileInstall"));
	install->setEnabled(ok);
	box->addButton(T("ext.file.cancel"), QDialogButtonBox::RejectRole);
	connect(box, &QDialogButtonBox::accepted, dlg, &QDialog::accept);
	connect(box, &QDialogButtonBox::rejected, dlg, &QDialog::reject);
	outer->addWidget(box);
	return dlg;
}
