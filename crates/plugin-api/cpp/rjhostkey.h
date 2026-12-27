// Warnkarte für einen geänderten Host-Schlüssel (Kern und Erweiterungen, gleicher Code). Hintergrundabfragen lehnen einen
// geänderten Schlüssel ab; der Fehlertext nennt Adresse und Fingerabdruck. `rjHostKeyCard` fragt den Kern, ob ein Fehlertext
// dazu gehört, und liefert dann die Karte mit altem und neuem Fingerabdruck und den Knöpfen:
//   übernehmen und wiederholen, nur dieses Mal (wahlweise), abbrechen.
// Wiederholen: `again(fingerabdruck)` – leer nach dem Übernehmen; sonst gehört der Fingerabdruck als `hostkey_once` in den
// Befehl, der den Vorgang neu beginnt. Nur für lesende Vorgänge anbieten.
// Nur Kopfzeilen-Datei (inline), ohne Q_OBJECT: Kern und Erweiterungen übersetzen sie jeweils selbst.
#pragma once

#include "rjhost.h"

#include <QtCore/QJsonDocument>
#include <QtCore/QJsonObject>
#include <QtCore/QString>
#include <QtCore/QTimer>
#include <QtWidgets/QFrame>
#include <QtWidgets/QHBoxLayout>
#include <QtWidgets/QLabel>
#include <QtWidgets/QPushButton>
#include <QtWidgets/QScrollArea>
#include <QtWidgets/QVBoxLayout>

#include <functional>

/// Beschriftungen und Verhalten der Karte.
struct RjHostKeyOptions
{
	/// Überschrift, %1 = Name bzw. Adresse des Geräts (Textschlüssel).
	QString title = QStringLiteral("hostkey.title");
	/// Knopf zum Übernehmen (Textschlüssel).
	QString accept = QStringLiteral("hostkey.accept.again");
	/// Knopf „nur dieses Mal“ (Textschlüssel); leer: nicht anbieten (Schreiben, Trockenlauf).
	QString once;
	/// Name des Geräts; leer: Adresse.
	QString name;
	/// Abbrechen; fehlt er, verschwindet nur die Karte.
	std::function<void()> cancel;
};

/// Karte zu bekannten Angaben (`host`, `port`, `key_type`, `fingerprint`, `previous`).
inline QFrame* rjHostKeyCardFor(RjHostBackend* backend, const QJsonObject& q, QWidget* parent, const RjHostKeyOptions& o, const std::function<void(const QString&)>& again)
{
	const QString host = q.value(QStringLiteral("host")).toString(), fp = q.value(QStringLiteral("fingerprint")).toString();
	const int port = q.value(QStringLiteral("port")).toInt(22);
	const QString address = port == 22 ? host : QStringLiteral("%1:%2").arg(host).arg(port);
	bool const unknown = q.value(QStringLiteral("unknown")).toBool();
	auto* f = new QFrame(parent);
	f->setObjectName(QStringLiteral("rjHostKeyCard"));
	f->setAccessibleName(backend->text(unknown ? QStringLiteral("hostkey.unknown.name") : QStringLiteral("hostkey.name")));
	f->setStyleSheet(QStringLiteral("QFrame#rjHostKeyCard { background: #f8ecd6; border: 1px solid #e3c48a; border-radius: 8px; } QFrame#rjHostKeyCard QLabel { color: #5c3605; background: transparent; }"));
	auto* v = new QVBoxLayout(f);
	v->setContentsMargins(14, 10, 14, 10);
	v->setSpacing(6);
	auto label = [&](const QString& t) {
		auto* l = new QLabel(t, f);
		l->setTextFormat(Qt::PlainText);
		l->setWordWrap(true);
		l->setTextInteractionFlags(Qt::TextSelectableByMouse | Qt::TextSelectableByKeyboard);
		v->addWidget(l);
		return l;
	};
	auto* title = label(backend->text(unknown ? QStringLiteral("hostkey.unknown.title") : o.title).arg(o.name.isEmpty() ? address : o.name));
	QFont bold = title->font();
	bold.setBold(true);
	title->setFont(bold);
	label(backend->text(unknown ? QStringLiteral("hostkey.unknown.why") : QStringLiteral("hostkey.why")));
	auto line = [&](const char* key, const QString& value) {
		if (!value.isEmpty())
			label(backend->text(QString::fromLatin1(key)) + QLatin1Char(' ') + value);
	};
	line("hostkey.address", address);
	line("hostkey.old", q.value(QStringLiteral("previous")).toString());
	line("hostkey.new", QStringLiteral("%1 (%2)").arg(fp, q.value(QStringLiteral("key_type")).toString()));
	auto* state = label(QString());
	state->hide();
	auto* row = new QHBoxLayout;
	row->setSpacing(8);
	auto button = [&](const QString& key) {
		auto* b = new QPushButton(backend->text(key), f);
		b->setAutoDefault(false);
		row->addWidget(b);
		return b;
	};
	auto* accept = button(o.accept);
	QPushButton* once = o.once.isEmpty() ? nullptr : button(o.once);
	auto* cancel = button(QStringLiteral("hostkey.cancel"));
	row->addStretch(1);
	v->addLayout(row);
	// Die Rückrufe bauen die Ansicht oft neu auf; die Karte darf dabei nicht mehr gebraucht werden.
	auto leave = [f](const std::function<void()>& then) {
		f->hide();
		f->deleteLater();
		if (then)
			QTimer::singleShot(0, f->parentWidget(), then);
	};
	QObject::connect(accept, &QPushButton::clicked, f, [=] {
		const QJsonObject cmd{ { QStringLiteral("op"), QStringLiteral("hostkey_accept") }, { QStringLiteral("host"), host }, { QStringLiteral("port"), port }, { QStringLiteral("fingerprint"), fp } };
		const QJsonObject r = QJsonDocument::fromJson(backend->edit(QString::fromUtf8(QJsonDocument(cmd).toJson(QJsonDocument::Compact))).toUtf8()).object();
		if (r.contains(QStringLiteral("error")))
		{
			state->setText(r.value(QStringLiteral("error")).toString());
			state->show();
			return;
		}
		leave([again] {
			if (again)
				again(QString());
		});
	});
	if (once)
		QObject::connect(once, &QPushButton::clicked, f, [=] {
			leave([again, fp] {
				if (again)
					again(fp);
			});
		});
	QObject::connect(cancel, &QPushButton::clicked, f, [leave, done = o.cancel] { leave(done); });
	cancel->setFocus();
	// In langen Ansichten in den sichtbaren Bereich holen.
	QTimer::singleShot(50, f, [f] {
		for (QWidget* p = f->parentWidget(); p; p = p->parentWidget())
			if (auto* a = qobject_cast<QScrollArea*>(p))
				return a->ensureWidgetVisible(f, 0, 12);
	});
	return f;
}

/// Karte, wenn `error` von einem geänderten Host-Schlüssel stammt; sonst nullptr.
inline QFrame* rjHostKeyCard(RjHostBackend* backend, const QString& error, QWidget* parent, const RjHostKeyOptions& o, const std::function<void(const QString&)>& again)
{
	// Fingerabdrücke stehen immer mit „SHA256:“ im Text; ohne ihn muss der Kern nicht gefragt werden.
	if (!error.contains(QLatin1String("SHA256:")))
		return nullptr;
	const QJsonObject cmd{ { QStringLiteral("op"), QStringLiteral("hostkey_question") }, { QStringLiteral("text"), error } };
	const QJsonObject q = QJsonDocument::fromJson(backend->edit(QString::fromUtf8(QJsonDocument(cmd).toJson(QJsonDocument::Compact))).toUtf8()).object().value(QStringLiteral("frage")).toObject();
	return q.isEmpty() ? nullptr : rjHostKeyCardFor(backend, q, parent, o, again);
}
