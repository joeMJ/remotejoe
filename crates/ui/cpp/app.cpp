#include "app.h"


#include "editor.h"
#include "mainwindow.h"
#include "settingstab.h"
#include "views.h"
#include <QtCore/QJsonArray>
#include <QtCore/QJsonDocument>
#include <QtWidgets/QMessageBox>
#include <QtCore/QJsonObject>
#include <QtWidgets/QDialog>
#include <QtWidgets/QPushButton>
#include "titlebar.h"
#include <QtWidgets/QTabBar>
#include "remotejoe-ui/src/bridge.cxxqt.h"

#include <QtCore/QCryptographicHash>
#include <QtWidgets/QScrollArea>
#include <QtWidgets/QScrollBar>
#include <QtCore/QDir>
#include <QtCore/QElapsedTimer>
#include <QtCore/QFile>
#include <QtCore/QLibraryInfo>
#include <QtCore/QLockFile>
#include <QtCore/QStandardPaths>
#include <QtCore/QThread>
#include <QtCore/QTimer>
#include <QtCore/QTranslator>
#include <QtGui/QGuiApplication>
#include <QtGui/QIcon>
#include <QtNetwork/QLocalServer>
#include <QtNetwork/QLocalSocket>
#include <QtWidgets/QApplication>
#include <QtWidgets/QStyle>
#include <QtWidgets/QAbstractItemView>
#include <QtWidgets/QComboBox>
#include <QtGui/QMouseEvent>
#include <QtCore/QPointer>
#include <QtWidgets/QLabel>
#include <QtWidgets/QMenu>
#include <QtWidgets/QPlainTextEdit>
#include <QtWidgets/QPushButton>
#include <QtWidgets/QTabWidget>
#include <cstdio>

namespace {

void pump(int ms)
{
	QElapsedTimer t;
	t.start();
	while (t.elapsed() < ms)
		QApplication::processEvents(QEventLoop::AllEvents, 20);
}

bool save(QWidget* w, const QString& dir, const QString& name)
{
	if (!w)
		return false;
	const QString path = QDir(dir).filePath(name);
	const bool ok = w->grab().save(path);
	std::fprintf(stderr, "Bildschirmfoto %s: %s\n", qPrintable(path), ok ? "gespeichert" : "fehlgeschlagen");
	return ok;
}

/// Bildschirmfotos der Hauptansichten mit Vorführdaten, danach Ende.
void screenshots(MainWindow& w, const QString& dir)
{
	QDir().mkpath(dir);
	pump(600);
	// In der Vorführung die tatsächlichen Menüaktionen, Tastenkürzel und das
	// Schließen während einer und zweier überlappender Aufgaben auslösen.
	if (qEnvironmentVariableIsSet("RJ_SHOT_MAINTENANCE"))
	{
		auto* backend = w.backendForScreenshot();
		if (backend->maintenanceActive())
			return;
		w.activateWindow();
		pump(100);
		for (int count : { 1, 2 })
		{
			backend->demoMaintenance(count);
			for (const QString& name : { QStringLiteral("lock"), QStringLiteral("quit"), QStringLiteral("open"), QStringLiteral("new"),
			                             QStringLiteral("close"), QStringLiteral("ctrl-l"), QStringLiteral("quit-key") })
			{
				// Nach dem letzten modalen Dialog die Aktivierung des Hauptfensters abwarten.
				w.activateWindow();
				QElapsedTimer activation;
				activation.start();
				do
					pump(20);
				while (!w.isActiveWindow() && activation.elapsed() < 1000);
				bool seen = false;
				QTimer check;
				check.setSingleShot(true);
				QObject::connect(&check, &QTimer::timeout, &w, [&] {
					if (auto* box = qobject_cast<QMessageBox*>(QApplication::activeModalWidget()))
					{
#ifdef Q_OS_MACOS
						seen = box->text() == backend->text(QStringLiteral("maintenance.blocked.title"))
						    && box->informativeText() == backend->text(QStringLiteral("maintenance.blocked"));
#else
						seen = box->text() == backend->text(QStringLiteral("maintenance.blocked"))
						    && box->windowTitle() == backend->text(QStringLiteral("maintenance.blocked.title"));
#endif
						if (seen)
							save(box, dir, QStringLiteral("maintenance-%1-%2.png").arg(count).arg(name));
						box->accept();
					}
				});
				check.start(30);
				if (name == QStringLiteral("close"))
					w.close();
				else if (name == QStringLiteral("ctrl-l") || name == QStringLiteral("quit-key"))
				{
					const QKeySequence keys = name == QStringLiteral("ctrl-l") ? QKeySequence(QStringLiteral("Ctrl+L")) : QKeySequence(QKeySequence::Quit);
					if (keys.isEmpty())
						continue;
					QKeyEvent key(QEvent::KeyPress, keys[0].key(), keys[0].keyboardModifiers());
					QApplication::sendEvent(&w, &key);
				}
				else
				{
					for (auto* a : w.findChildren<QAction*>())
						if (a->text() == backend->text(QStringLiteral("menu.file.") + name))
						{
							a->trigger();
							break;
						}
				}
				if (!seen || !w.isVisible() || !backend->maintenanceActive())
					return;
			}
		}
		backend->demoMaintenance(0);
		if (!backend->maintenanceActive())
			save(&w, dir, QStringLiteral("maintenance-complete.png"));
		return;
	}
	// Web-Sitzungen (RJ_DEMO_WEB): Seite im Tab, gerendert im Worker ohne eigenes Fenster.
	if (w.showWebTabForScreenshot())
	{
		pump(6000);
		save(&w, dir, QStringLiteral("web-tab.png"));
	}
	w.tabs()->setCurrentIndex(0);
	pump(300);
	save(&w, dir, QStringLiteral("hauptfenster-hell.png"));
	// Eingeklappter Baum (F9) als Dokumentationsbild.
	w.setTreeVisible(false);
	pump(500);
	save(&w, dir, QStringLiteral("hauptfenster-kompakt-ohne-baum.png"));
	w.setTreeVisible(true);
	pump(500);
	// Gelöste Stecknadel: Registerkarte „Ziele“ und aufgeklappter Zielbereich.
	w.flyoutForScreenshot(true, false);
	pump(400);
	save(&w, dir, QStringLiteral("ziele-eingeklappt.png"));
	w.flyoutForScreenshot(true, true);
	pump(400);
	save(&w, dir, QStringLiteral("ziele-aufgeklappt.png"));
	w.flyoutForScreenshot(false, false);
	pump(400);
	if (QWidget* hints = w.showFirstHints(true))
	{
		pump(300);
		save(&w, dir, QStringLiteral("ersthilfe.png"));
		delete hints; // sofort (deleteLater würde in pump nicht ausgeführt)
		pump(100);
	}
	// Dunkles Bild mit Catppuccin Macchiato (Vorgabe für Bildschirmfotos, siehe appearance.rs).
	qputenv("REMOTEJOE_THEME", "dark");
	qputenv("RJ_SHOT_DARK_THEME", "eingebaut:catppuccin-macchiato");
	w.applyTheme(true);
	pump(300);
	save(&w, dir, QStringLiteral("hauptfenster-dunkel.png"));
	qunsetenv("RJ_SHOT_DARK_THEME");
	qunsetenv("REMOTEJOE_THEME");
	w.applyTheme(false);
	// Nur zur Prüfung der Lizenzseite (RJ_SHOT_LIZENZ=hell|dunkel): Einstellungen → Lizenz, dann Ende.
	if (const QString lic = qEnvironmentVariable("RJ_SHOT_LIZENZ"); !lic.isEmpty())
	{
		if (lic == QLatin1String("dunkel"))
		{
			qputenv("REMOTEJOE_THEME", "dark");
			qputenv("RJ_SHOT_DARK_THEME", "eingebaut:catppuccin-macchiato");
			w.applyTheme(true);
			pump(300);
		}
		w.settingsForScreenshot(QStringLiteral("license"));
		pump(600);
		save(w.tabs()->currentWidget(), dir, QStringLiteral("lizenz-%1.png").arg(lic));
		return;
	}
	// Nur zur Prüfung „Erweiterungen aus Datei einspielen“ (RJ_SHOT_ERWEITERUNG_DATEI): Seite und Prüfdialog mit
	// Beispielergebnissen („passt“, „passt nicht“), dann Ende.
	if (qEnvironmentVariableIsSet("RJ_SHOT_ERWEITERUNG_DATEI"))
	{
		w.settingsForScreenshot(QStringLiteral("updates_ext"));
		pump(600);
		save(w.tabs()->currentWidget(), dir, QStringLiteral("erweiterungen-seite.png"));
		auto* st = qobject_cast<SettingsTab*>(w.tabs()->currentWidget());
		const auto check = [](const char* was, bool ok, const char* text) {
			return QJsonObject{ { QStringLiteral("was"), QString::fromUtf8(was) }, { QStringLiteral("ok"), ok }, { QStringLiteral("text"), QString::fromUtf8(text) } };
		};
		const auto paket = [&](const char* name, const char* datei, const char* inst, const char* neu, bool sigOk) {
			QJsonArray c{ check("Plattform", true, "linux-x86_64"), check("Signatur", sigOk, sigOk ? "gültig (Update-Schlüssel)" : "ungültig – Signatur oder Prüfsumme der Bibliothek"),
				          check("Programmversion", true, "braucht remotejoe 0.1.67 oder neuer"), check("Lizenz", true, "in der Lizenz enthalten"),
				          check("Installiert", true, (QString::fromUtf8(inst) + QStringLiteral(" → ") + QString::fromUtf8(neu)).toUtf8().constData()) };
			return QJsonObject{ { QStringLiteral("name"), QString::fromUtf8(name) }, { QStringLiteral("dateiname"), QString::fromUtf8(datei) },
				                { QStringLiteral("installiert"), QString::fromUtf8(inst) }, { QStringLiteral("neu"), QString::fromUtf8(neu) },
				                { QStringLiteral("ok"), sigOk }, { QStringLiteral("pruefungen"), c } };
		};
		const QJsonObject passt{ { QStringLiteral("ok"), true },
			                     { QStringLiteral("pakete"), QJsonArray{ paket("Erweiterung A", "remotejoe-a-1.3.0-linux-x86_64.tar.zst", "1.2.2", "1.3.0", true),
				                                                        paket("Erweiterung B", "remotejoe-b-1.3.0-linux-x86_64.tar.zst", "1.2.0", "1.3.0", true) } },
			                     { QStringLiteral("zusammenspiel"), QJsonObject{ { QStringLiteral("ok"), true }, { QStringLiteral("probleme"), QJsonArray{} } } } };
		const QJsonObject passtNicht{ { QStringLiteral("ok"), false },
			                          { QStringLiteral("pakete"), QJsonArray{ paket("Erweiterung A", "remotejoe-a-1.3.0-linux-x86_64.tar.zst", "1.2.2", "1.3.0", true) } },
			                          { QStringLiteral("zusammenspiel"),
				                        QJsonObject{ { QStringLiteral("ok"), false },
					                                 { QStringLiteral("probleme"), QJsonArray{ QStringLiteral("Erweiterung B 1.2.0 passt nicht zu Erweiterung A 1.3.0 (Anschlussstelle „adapter“: Fassung 1, angeboten wird 3) – beide aktualisieren") } },
					                                 { QStringLiteral("hinweis"), QStringLiteral("Passende Fassungen zusammengehöriger Erweiterungen gemeinsam auswählen und einspielen.") } } } };
		int n = 0;
		for (const QJsonObject& r : { passt, passtNicht })
		{
			if (!st)
				break;
			QDialog* dlg = st->fileCheckDialog(r, {});
			dlg->show();
			pump(400);
			auto* install = dlg->findChild<QPushButton*>(QStringLiteral("extFileInstall"));
			std::fprintf(stderr, "[prüfbild] Erweiterungen aus Datei (%s): Einspielen %s\n", n == 0 ? "passt" : "passt nicht", install && install->isEnabled() ? "aktiv" : "gesperrt");
			save(dlg, dir, n == 0 ? QStringLiteral("erweiterungen-datei-passt.png") : QStringLiteral("erweiterungen-datei-passt-nicht.png"));
			delete dlg;
			++n;
		}
		if (!st)
			std::fprintf(stderr, "[prüfbild] Erweiterungen aus Datei: Einstellungen nicht gefunden\n");
		return;
	}
	// Prüfung: Suche und Neuaufbau während der Suche lassen den Aufklappzustand ohne Suche unverändert.
	{
		const QStringList before = w.expandedIdsForCheck();
		w.setFilter(QStringLiteral("10."));
		pump(300);
		w.reloadTree();
		pump(100);
		w.setFilter(QString());
		pump(300);
		const QStringList after = w.expandedIdsForCheck();
		std::fprintf(stderr, "[prüfbild] Suche: aufgeklappt vorher %lld, nachher %lld, %s\n", static_cast<long long>(before.size()),
		             static_cast<long long>(after.size()), before == after ? "gleich" : "ABWEICHUNG");
	}
	// Prüfung: Die Suche klappt nur den Weg zu Treffern auf. Ein gefundener Ordner der obersten Ebene bleibt zu
	// (0 aufgeklappt); bei Zielen nur deren übergeordnete Ordner, nie der ganze Baum.
	{
		w.setFilter(QStringLiteral("Standort Nord"));
		pump(300);
		const qsizetype folderHit = w.expandedIdsForCheck().size();
		w.setFilter(QStringLiteral("ssh-001"));
		pump(300);
		const qsizetype targetHit = w.expandedIdsForCheck().size();
		w.setFilter(QString());
		pump(300);
		std::fprintf(stderr, "[prüfbild] Suche Ordner: aufgeklappt %lld (%s); Suche Ziel: aufgeklappt %lld\n", static_cast<long long>(folderHit),
		             folderHit == 0 ? "richtig" : "FALSCH", static_cast<long long>(targetHit));
	}
	w.setFilter(QStringLiteral("ssh-00"));
	pump(300);
	save(&w, dir, QStringLiteral("suche.png"));
	w.setFilter(QStringLiteral("proxmox-000"));
	w.expandFirstHypervisor();
	pump(300);
	save(&w, dir, QStringLiteral("hypervisor.png"));
	w.setFilter(QString());
	// Rückfragen als Leisten und Tabs im Hauptfenster.
	if (QWidget* p = w.showHostKeyQuestionForScreenshot(false))
	{
		pump(300);
		save(&w, dir, QStringLiteral("hostschluessel-unbekannt.png"));
		if (auto* r = p->findChild<QPushButton*>(QStringLiteral("securityReject")))
			r->click();
	}
	if (QWidget* p = w.showHostKeyQuestionForScreenshot(true))
	{
		pump(300);
		save(&w, dir, QStringLiteral("hostschluessel-geaendert.png"));
		if (auto* r = p->findChild<QPushButton*>(QStringLiteral("securityReject")))
			r->click();
	}
	w.showCredentialChoiceForScreenshot();
	pump(300);
	save(&w, dir, QStringLiteral("verbinden-zugangsdaten.png"));
	if (auto* t = w.findChild<ToolTab*>(QStringLiteral("credentialPrompt")))
	{
		w.tabs()->removeTab(w.tabs()->indexOf(t));
		t->deleteLater();
	}
	{
		// Vorführbericht (erfundene Namen) mit allen Bereichen der Vorschau.
		const QJsonObject report{
			{ QStringLiteral("folders"), 4 }, { QStringLiteral("targets"), 37 }, { QStringLiteral("credentials_in_source"), 15 },
			{ QStringLiteral("credentials_unique"), 3 }, { QStringLiteral("references"), 11 }, { QStringLiteral("encrypted_passwords"), 3 },
			{ QStringLiteral("encrypted_entries"),
			  QJsonArray{ QJsonArray{ QStringLiteral("target"), QStringLiteral("srv-01") }, QJsonArray{ QStringLiteral("target"), QStringLiteral("srv-02") },
			              QJsonArray{ QStringLiteral("credential"), QStringLiteral("Dienstkonto") } } },
			{ QStringLiteral("warnings"),
			  QJsonArray{ QStringLiteral("Ziel „srv⟦U+202E⟧gpj.exe“ enthält versteckte Zeichen (Schreibrichtung)"), QStringLiteral("Name „Drucker“ kommt in „Import/Büro“ 2× vor") } },
			{ QStringLiteral("skipped"), QJsonArray{ QJsonArray{ QStringLiteral("Fernwartung"), QStringLiteral("Verbindungstyp „TeamViewer“ wird nicht unterstützt") } } },
			{ QStringLiteral("unknown_fields"), QJsonArray{ QJsonArray{ QStringLiteral("AppVersion"), 39 }, QJsonArray{ QStringLiteral("MetaInformation"), 21 } } },
		};
		w.openImport(QStringLiteral("beispiel.rdm"), report, QString());
	}
	pump(300);
	if (auto* t = w.findChild<ToolTab*>(QStringLiteral("importTab")))
	{
		save(&w, dir, QStringLiteral("import-vorschau.png"));
		w.tabs()->removeTab(w.tabs()->indexOf(t));
		t->deleteLater();
	}
	w.mergeForFirstFolder();
	pump(300);
	if (auto* t = w.findChild<ToolTab*>(QStringLiteral("mergeTab")))
	{
		save(&w, dir, QStringLiteral("zusammenfassen.png"));
		w.tabs()->removeTab(w.tabs()->indexOf(t));
		t->deleteLater();
	}
	// „Fehler melden …“ (Hilfe-Menü) und die Seite Tastatur der Einstellungen.
	for (QAction* a : w.findChildren<QAction*>())
		if (a->text().remove(QLatin1Char('&')) == w.backend()->text(QStringLiteral("menu.help.issues")).remove(QLatin1Char('&')))
		{
			a->trigger();
			pump(400);
			save(&w, dir, QStringLiteral("fehler-melden.png"));
			if (auto* t = w.findChild<QWidget*>(QStringLiteral("reportTab")))
				w.closeToolTab(t);
			break;
		}
	w.openSettings(QStringLiteral("keys"));
	pump(400);
	save(&w, dir, QStringLiteral("einstellungen-tastatur.png"));
	// Module (nur mit dem jeweiligen Modul gebaut).
	w.moduleScreenshots(pump, [&](const QString& name) { save(&w, dir, name); });
	// Bearbeiten: Eigenschaften-Tab, Zugangsdaten-Auswahl, Hinzufügen-Menü, Entsperren.
	if (PropertiesTab* ed = w.openFirstTargetProperties())
	{
		pump(300);
		save(ed, dir, QStringLiteral("eigenschaften.png"));
		ed->selectCategory(QStringLiteral("connection"));
		pump(300);
		save(ed, dir, QStringLiteral("eigenschaften-verbindung.png"));
		ed->selectCategory(QStringLiteral("credentials"));
		if (auto* r = ed->findChild<QWidget*>(QStringLiteral("cred_named")))
			QMetaObject::invokeMethod(r, "click");
		pump(300);
		save(ed, dir, QStringLiteral("zugangsdaten-auswahl.png"));
		w.tabs()->removeTab(w.tabs()->indexOf(ed));
		ed->deleteLater();
	}
	// Web-Ziel: Anmeldefelder mit Automatik, Auswahl im Feld und „Felder erkennen“.
	if (PropertiesTab* web = w.openFirstTargetProperties(QStringLiteral("web")))
	{
		web->selectCategory(QStringLiteral("connection"));
		QJsonObject found{ { QStringLiteral("target"), web->nodeId() },
			               { QStringLiteral("fields"),
			                 QJsonObject{ { QStringLiteral("users"), QJsonArray{ QJsonObject{ { QStringLiteral("label"), QStringLiteral("Benutzername") }, { QStringLiteral("selector"), QStringLiteral("#username") } } } },
			                              { QStringLiteral("passwords"), QJsonArray{ QJsonObject{ { QStringLiteral("label"), QStringLiteral("Kennwort") }, { QStringLiteral("selector"), QStringLiteral("#password") } } } },
			                              { QStringLiteral("submits"), QJsonArray{ QJsonObject{ { QStringLiteral("label"), QStringLiteral("Anmelden") }, { QStringLiteral("selector"), QStringLiteral("#login") } } } } } } };
		web->setDetectedFields(found);
		pump(300);
		save(web, dir, QStringLiteral("web-verbindung.png"));
		w.tabs()->removeTab(w.tabs()->indexOf(web));
		web->deleteLater();
	}
	if (QMenu* m = w.popupAddMenu())
	{
		pump(300);
		save(m, dir, QStringLiteral("hinzufuegen-menue.png"));
		m->close();
	}
	// Kontextmenü des Baums: Abschnitt der Untermenüs (Ordner) und rot hinterlegte Kopier-Einträge (Ziel).
	for (const bool folder : { true, false })
	{
		const QString name = folder ? QStringLiteral("kontextmenue-ordner.png") : QStringLiteral("kontextmenue-ziel.png");
		QTimer::singleShot(500, [dir, name] {
			if (QWidget* p = QApplication::activePopupWidget())
			{
				save(p, dir, name);
				p->close();
			}
		});
		if (!w.popupFirstTreeMenu(folder))
			std::fprintf(stderr, "[prüfbild] Kontextmenü (%s): kein Eintrag gefunden\n", folder ? "Ordner" : "Ziel");
		pump(200);
	}
	QString extra;
	if (qEnvironmentVariableIsSet("RJ_TEST_WEB_PLACEHOLDER"))
	{
		// Nach dem Entsperren entsteht die Sitzungskarte ohne Bild des Workers.
		SessionPane pane(w.backend(), 0, QStringLiteral("Web"), QStringLiteral("web"));
		pane.resize(600, 400);
		pane.ensurePolished();
		auto picture = [&](const char* state) {
			pane.setState(QString::fromLatin1(state), QString());
			return pane.frame()->grab().toImage();
		};
		const auto down = picture("disconnected");
		const auto connecting = picture("connecting");
		const bool ok = !down.isNull() && !connecting.isNull() && down != connecting && picture("disconnected") == down;
		extra += QStringLiteral("web_getrennt=%1\n").arg(ok ? 1 : 0);
	}
	if (BulkAddTab* b = w.openBulkAdd(QString()))
	{
		b->hosts()->setPlainText(QStringLiteral("# Webserver Nord\nweb01.example.test\nweb02.example.test:2222\n\nweb 03\nweb04\u200B.example.test\n192.0.2.40\n"
		                                        "[2001:db8::5]:2200\nweb01.example.test"));
		b->refresh();
		pump(300);
		save(b, dir, QStringLiteral("mehrere-ziele.png"));
		if (auto* s = b->findChild<QLabel*>(QStringLiteral("bulkSummary")))
			extra += QStringLiteral("mehrere_ziele=") + s->text() + QLatin1Char('\n');
		w.tabs()->removeTab(w.tabs()->indexOf(b));
		b->deleteLater();
	}
	// Lange Tab-Titel werden gekürzt; die Symbole zeigen das Protokoll.
	if (w.tabs()->count() > 1)
	{
		const QString original = w.tabs()->tabText(1);
		w.tabs()->setTabText(1, QStringLiteral("Webseite mit sehr langem Namen – Verwaltung Server 02 im Rechenzentrum Nord"));
		pump(200);
		save(w.tabs(), dir, QStringLiteral("tabs-gekuerzt.png"));
		w.tabs()->setTabText(1, original);
	}
	w.showUnlock();
	pump(300);
	save(&w, dir, QStringLiteral("entsperren.png"));
	w.showNewVault();
	pump(300);
	save(&w, dir, QStringLiteral("kdbx-neu.png"));
	if (auto* o = w.findChild<QWidget*>(QStringLiteral("unlockOverlay")))
		o->hide();
	// Terminal-Einstellungen und Terminals im Schema Catppuccin Mocha.
	w.terminalSettingsForScreenshot(QStringLiteral("catppuccin-mocha"));
	pump(300);
	save(&w, dir, QStringLiteral("terminal-einstellungen.png"));
	w.tabs()->setCurrentIndex(0);
	pump(300);
	save(&w, dir, QStringLiteral("terminal-mocha.png"));
	w.macrosForScreenshot();
	pump(300);
	save(&w, dir, QStringLiteral("makro-editor.png"));
	w.tabs()->setCurrentIndex(0);
	pump(300);
	save(&w, dir, QStringLiteral("sitzung-makros.png"));
	w.showEmptyTreeForScreenshot();
	pump(300);
	save(&w, dir, QStringLiteral("leerer-baum.png"));
	w.setFilter(QString());
	// Update-Tab gegen eine lokale Attrappe (RJ_DEMO_UPDATE = Basisadresse).
	if (const QString base = qEnvironmentVariable("RJ_DEMO_UPDATE"); !base.isEmpty())
	{
		w.updateForScreenshot(base);
		pump(2500);
		save(&w, dir, QStringLiteral("update-tab.png"));
	}
	// Extras → Einstellungen (Kartenstil): Sperre und Zwischenablage, Darstellung; dann der Über-Dialog.
	w.settingsForScreenshot(QStringLiteral("lock"));
	pump(300);
	save(w.tabs()->currentWidget(), dir, QStringLiteral("einstellungen.png"));
	w.folderForScreenshot();
	pump(300);
	save(w.tabs()->currentWidget(), dir, QStringLiteral("ordner.png"));
	w.settingsForScreenshot(QStringLiteral("backup"));
	pump(300);
	save(w.tabs()->currentWidget(), dir, QStringLiteral("sicherung.png"));
	w.settingsForScreenshot(QStringLiteral("mcp"));
	pump(300);
	save(w.tabs()->currentWidget(), dir, QStringLiteral("claude.png"));
	w.appearanceForScreenshot();
	pump(300);
	save(w.tabs()->currentWidget(), dir, QStringLiteral("darstellung.png"));
	if (QWidget* about = w.aboutForScreenshot())
	{
		pump(300);
		save(about, dir, QStringLiteral("ueber.png"));
		about->close();
	}
	// Einstellungen → Updates → Programm-Updates.
	if (qEnvironmentVariableIsSet("RJ_SHOT_LEGAL"))
	{
		w.settingsForScreenshot(QStringLiteral("updates_program"));
		pump(400);
		save(w.tabs()->currentWidget(), dir, QStringLiteral("updates-programm.png"));
	}
	// Neuigkeiten (Releasenotes) als Tab.
	if (qEnvironmentVariableIsSet("RJ_SHOT_LEGAL"))
	{
		w.openNews();
		pump(400);
		save(w.tabs()->currentWidget(), dir, QStringLiteral("neuigkeiten.png"));
		// Releasenotes der Erweiterungen (nur, wenn sie im Datenordner liegen).
		w.openNews(true);
		pump(400);
		save(w.tabs()->currentWidget(), dir, QStringLiteral("neuigkeiten-erweiterungen.png"));
		// Prüfung: Beide Neuigkeiten-Tabs lassen sich über das Kreuz schließen (Signal tabCloseRequested).
		for (const char* name : { "newsTabExt", "newsTab" })
		{
			int idx = -1;
			for (int i = 0; i < w.tabs()->count(); ++i)
				if (w.tabs()->widget(i)->objectName() == QLatin1String(name))
					idx = i;
			if (idx < 0)
			{
				std::fprintf(stderr, "[prüfbild] Neuigkeiten schließen (%s): Tab nicht offen\n", name);
				continue;
			}
			emit w.tabs()->tabCloseRequested(idx);
			pump(200);
			bool still = false;
			for (int i = 0; i < w.tabs()->count(); ++i)
				still = still || w.tabs()->widget(i)->objectName() == QLatin1String(name);
			std::fprintf(stderr, "[prüfbild] Neuigkeiten schließen (%s): %s\n", name, still ? "FEHLER, Tab bleibt" : "geschlossen");
		}
		save(&w, dir, QStringLiteral("neuigkeiten-fenster.png"));
		// Schließen prüfen: das Kreuz löst tabCloseRequested aus.
		const int before = w.tabs()->count();
		emit w.tabs()->tabCloseRequested(w.tabs()->currentIndex());
		pump(200);
		std::fprintf(stderr, "[prüfbild] Neuigkeiten schließen: Tabs vorher %d, nachher %d\n", before, w.tabs()->count());
	}
	// Weitere Einstellungsbereiche als Prüfbilder (RJ_SHOT_AREAS=schluessel1,schluessel2,…), z. B. die der Erweiterungen.
	for (const QString& key : qEnvironmentVariable("RJ_SHOT_AREAS").split(QLatin1Char(','), Qt::SkipEmptyParts))
	{
		w.settingsForScreenshot(key);
		pump(300);
		save(w.tabs()->currentWidget(), dir, QStringLiteral("bereich-%1.png").arg(key));
	}
	// Leser der Rechtstexte: Übersicht der Bibliotheken Dritter und ein Lizenztext (Prüfbilder).
	if (qEnvironmentVariableIsSet("RJ_SHOT_LEGAL"))
	{
		auto* legal = new LegalDialog(w.backendForScreenshot(), { QStringLiteral("license"), QStringLiteral("third_party"), QStringLiteral("third_party_licenses") },
		                              QStringLiteral("third_party"), &w);
		legal->show();
		pump(500);
		save(legal, dir, QStringLiteral("rechtliches-uebersicht.png"));
		QMetaObject::invokeMethod(legal, "close");
		auto* legal2 = new LegalDialog(w.backendForScreenshot(), { QStringLiteral("license"), QStringLiteral("third_party"), QStringLiteral("third_party_licenses") },
		                               QStringLiteral("third_party_licenses"), &w);
		legal2->show();
		pump(500);
		save(legal2, dir, QStringLiteral("rechtliches-lizenztexte.png"));
		legal2->close();
	}
	w.tabs()->setCurrentIndex(0);
	// Ein Terminal-Tab als eigenes Fenster (kein Verlaufsbild: das wäre fast einfarbig und winzig als PNG).
	w.detachTabAt(w.tabs()->count() > 3 ? 3 : 1);
	pump(400);
	save(w.detachedWindow(), dir, QStringLiteral("abgerissenes-fenster.png"));
	QFile f(QDir(dir).filePath(QStringLiteral("messwerte.txt")));
	if (f.open(QIODevice::WriteOnly))
		f.write((QStringLiteral("erstes_zeichnen_ms=%1\nbaum_eintraege=%2\n").arg(w.firstPaintMs).arg(w.treeRowCount()) + extra).toUtf8());
	std::fprintf(stderr, "Erstes Zeichnen nach %lld ms, Baumeinträge: %d\n", (long long)w.firstPaintMs, w.treeRowCount());
}

// Einzelinstanz: Eine Sperrdatei im Laufzeitordner des Benutzers und ein lokaler Server.
// Ein zweiter Start meldet sich beim laufenden Programm (Fenster nach vorn) und endet.
// Je Datenordner eine Instanz: Mit REMOTEJOE_HOME (z. B. Testdaten) läuft eine eigene Instanz neben der normalen.
// Dieselbe Schlüsseldatenbank zweimal zu öffnen verhindert weiterhin deren eigene Sperre.
struct SingleInstance
{
	QLockFile lock;
	QLocalServer server;
	QString serverName;

	SingleInstance()
		: lock(baseDir() + QStringLiteral("/remotejoe%1.lock").arg(homeSuffix()))
		, serverName(QStringLiteral("remotejoe-%1%2").arg(qEnvironmentVariable("USER", qEnvironmentVariable("USERNAME", QStringLiteral("benutzer"))), homeSuffix()))
	{
		lock.setStaleLockTime(0); // veraltet nur, wenn der Prozess nicht mehr läuft
	}

	/// Leer ohne REMOTEJOE_HOME, sonst „-“ und ein Kurzhash des Ordners.
	static QString homeSuffix()
	{
		const QString home = qEnvironmentVariable("REMOTEJOE_HOME").trimmed();
		if (home.isEmpty())
			return QString();
		const QString clean = QDir::cleanPath(QDir(home).absolutePath());
		return QStringLiteral("-") + QString::fromLatin1(QCryptographicHash::hash(clean.toUtf8(), QCryptographicHash::Sha256).toHex().left(10));
	}

	static QString baseDir()
	{
		QString dir = QStandardPaths::writableLocation(QStandardPaths::RuntimeLocation);
		if (dir.isEmpty())
			dir = QStandardPaths::writableLocation(QStandardPaths::TempLocation);
		QDir().mkpath(dir);
		return dir;
	}

	// true: Wir sind die erste Instanz.
	bool acquire()
	{
		// Neustart nach einem Update: warten, bis die alte Instanz beendet ist.
		if (lock.tryLock(qEnvironmentVariableIsSet("RJ_RESTART_WAIT") ? 15000 : 0))
		{
			QLocalServer::removeServer(serverName);
			server.setSocketOptions(QLocalServer::UserAccessOption);
			server.listen(serverName);
			return true;
		}
		return false;
	}

	// Sagt der laufenden Instanz Bescheid; false, wenn sie nicht antwortet.
	bool notifyRunning()
	{
		for (int i = 0; i < 20; ++i) // bis ca. 2 s: die erste Instanz startet evtl. noch
		{
			QLocalSocket s;
			s.connectToServer(serverName);
			if (s.waitForConnected(100))
			{
				s.write("raise\n");
				s.waitForBytesWritten(500);
				s.disconnectFromServer();
				return true;
			}
			QThread::msleep(100);
		}
		return false;
	}
};

/// Auswahllisten: Qt öffnet die Liste beim Drücken der Maustaste. Kommt das Loslassen spät (Taste etwas länger
/// gehalten, Remotedesktop mit Verzögerung), wertet Qt es als Auswahl bzw. als Klick daneben und schließt die
/// Liste sofort wieder – es sieht aus, als öffne sie sich nicht. Dieses erste Loslassen über dem Feld selbst wird
/// deshalb verworfen; danach bleibt die Liste offen, bis ein Eintrag gewählt oder daneben geklickt wird.
///
/// Schließt sich eine Liste innerhalb von 150 ms ohne jede Eingabe, stimmt etwas nicht (so war es, als der
/// Fokus-Haken für Web-Tabs das Listenfenster aktivierte, FrameView::setWeb); dann hält eine Falldatei der
/// Diagnose den Zustand fest (diag.h).
class ComboReleaseGuard : public QObject
{
public:
	using QObject::QObject;

protected:
	bool eventFilter(QObject* o, QEvent* e) override
	{
		switch (e->type())
		{
		case QEvent::Show:
			if (o->inherits("QComboBoxPrivateContainer"))
			{
				m_popup = static_cast<QWidget*>(o);
				m_armed = true;
				m_userInput = false;
				m_shown.start();
			}
			break;
		case QEvent::Hide:
			if (o == m_popup)
			{
				m_armed = false;
			}
			break;
		case QEvent::MouseButtonPress:
		case QEvent::MouseButtonDblClick:
		case QEvent::KeyPress:
			if (m_popup && m_popup->isVisible())
				m_userInput = true;
			break;
		case QEvent::MouseButtonRelease:
			if (m_armed)
			{
				m_armed = false;
				auto* combo = m_popup ? qobject_cast<QComboBox*>(m_popup->parentWidget()) : nullptr;
				const QPoint g = static_cast<QMouseEvent*>(e)->globalPosition().toPoint();
				if (combo && combo->rect().contains(combo->mapFromGlobal(g)))
				{
					return true;
				}
			}
			break;
		default:
			break;
		}
		return false;
	}

private:
	QPointer<QWidget> m_popup;
	bool m_armed = false;
	bool m_userInput = false;
	QElapsedTimer m_shown;
};

} // namespace

// Dieselbe Systempalette wie in applyTheme, ohne die vom Benutzer gesetzte App-Palette.
bool rjSystemDark()
{
	auto* app = qobject_cast<QApplication*>(QCoreApplication::instance());
	return app && app->thread() == QThread::currentThread()
	       && QApplication::style()->standardPalette().color(QPalette::Base).lightness() < 128;
}

std::int32_t rjRunApplication()
{
	MainWindow::startClock.start();
	static int argc = 1;
	static char name[] = "remotejoe";
	static char* argv[] = { name, nullptr };
	QApplication app(argc, argv);
	app.installEventFilter(new ComboReleaseGuard(&app));
	QApplication::setApplicationName(QStringLiteral("remotejoe"));
	QGuiApplication::setDesktopFileName(QStringLiteral("remotejoe"));
	{
		// Programmsymbol (Logo) in allen Größen, aus der eingebetteten Ressource.
		QIcon icon;
		for (const int size : { 16, 24, 32, 48, 64, 128, 256, 512 })
			icon.addFile(QStringLiteral(":/logo/remotejoe-%1.png").arg(size), QSize(size, size));
		QApplication::setWindowIcon(icon);
	}
	// Deutsche Texte für Qt-Standarddialoge („Ja“/„Nein“ statt „Yes“/„No“): aus der Qt-Installation bzw. unter
	// Windows aus dem Ordner „translations“ neben dem Programm (windeployqt --translations de legt qt_de.qm dort ab).
	static QTranslator qtDe;
#ifdef Q_OS_MACOS
	// macOS: aus der .app (Contents/Resources/translations, legt scripts/build-macos.sh ab); auch das Programm-Menü
	// („Ausblenden“, „Beenden“) kommt von dort.
	const QStringList dirs{ QCoreApplication::applicationDirPath() + QStringLiteral("/../Resources/translations"), QLibraryInfo::path(QLibraryInfo::TranslationsPath) };
#else
	const QStringList dirs{ QLibraryInfo::path(QLibraryInfo::TranslationsPath), QCoreApplication::applicationDirPath() + QStringLiteral("/translations") };
#endif
	bool translated = false;
	for (const QString& dir : dirs)
		for (const QString& qm : { QStringLiteral("qtbase_de"), QStringLiteral("qt_de") })
			if (!translated && qtDe.load(qm, dir))
				translated = QApplication::installTranslator(&qtDe);
	// Schalter aus der Befehlszeile hier selbst lesen (vom Rust-Teil, rjCliArgs): main.rs setzt sie zwar auch als Umgebung
	// (RJ_DEMO, RJ_SCREENSHOTS), doch unter Windows sieht die C-Laufzeit (qEnvironmentVariable) eine vom Rust-Teil
	// gesetzte Variable nicht, und QCoreApplication::arguments() kennt nur den Platzhalter aus rjRunApplication.
	const QStringList args = QString(rjCliArgs()).split(QLatin1Char('\n'), Qt::SkipEmptyParts);
	QString shots = qEnvironmentVariable("RJ_SCREENSHOTS");
	if (const int i = args.indexOf(QStringLiteral("--screenshots")); shots.isEmpty() && i >= 0 && i + 1 < args.size())
		shots = args.at(i + 1);
	const bool demo = !shots.isEmpty() || qEnvironmentVariableIsSet("RJ_DEMO") || args.contains(QStringLiteral("--demo"));
	// Vorführung und Bildschirmfotos dürfen parallel laufen; sie öffnen keine echte Datenbank.
	static SingleInstance single;
	const bool useSingle = !demo && !qEnvironmentVariableIsSet("RJ_ALLOW_MULTIPLE");
	if (useSingle && !single.acquire())
	{
		if (single.notifyRunning())
			std::fprintf(stderr, "remotejoe läuft bereits; das vorhandene Fenster wird nach vorn geholt.\n");
		else
			std::fprintf(stderr, "remotejoe läuft bereits (Sperre %s), reagiert aber nicht. Zweite Instanz wird nicht gestartet.\n", qPrintable(single.lock.fileName()));
		return 1;
	}
	RjBackend backend;
	backend.init(demo);
	MainWindow w(&backend);
	w.applyTheme(qEnvironmentVariable("REMOTEJOE_THEME") == QLatin1String("dark"));
	// --fenster-zuruecksetzen: gespeicherte Größe und Lage ignorieren (Standardgröße, Mitte des Bildschirms).
	if (!demo && !qEnvironmentVariableIsSet("RJ_RESET_WINDOW") && !args.contains(QStringLiteral("--fenster-zuruecksetzen")))
		w.restoreWindowState();
	else if (!demo)
		w.resetWindow();
	// Nur noch die Platzsparvariante (Tabs in der Titelzeile); beim Start ist der Baum immer ausgeklappt.
	w.setTreeVisible(true);
	w.setCompact(true);
	// Favoriten, Stecknadel und Verzögerungen des Zielbereichs aus der Darstellung.
	w.applyTreePrefs();
	// Standardgröße (1280 × 800) oder gespeicherte Größe nie größer als der sichtbare Bildschirmbereich.
	if (!demo)
		w.fitToScreen();
	w.show();
	// Neue Version: Neuigkeiten einmal zeigen (nicht im Vorführmodus).
	if (!demo)
		QTimer::singleShot(400, &w, [&w] {
			w.showNewsIfNew();
			w.showExtNewsIfNew();
			w.showFirstHints();
		});
	if (!demo)
		QTimer::singleShot(0, &w, [&w] { w.fitToScreen(); });
	// Absturzwächter der Erweiterungen: Leiste bei einem Start ohne Erweiterungen, sonst Startmarke nach 30 s entfernen.
	if (!demo)
		w.pluginStartGuard();
	// Echter Start: zuerst die Entsperrmaske für die Schlüsseldatenbank.
	if (!demo)
	{
		w.showUnlock();
		w.tryKeyringUnlock();
	}
	if (useSingle)
		QObject::connect(&single.server, &QLocalServer::newConnection, &w, [&w] {
			while (QLocalSocket* c = single.server.nextPendingConnection())
			{
				c->deleteLater();
				w.setWindowState((w.windowState() & ~Qt::WindowMinimized) | Qt::WindowActive);
				w.show();
				w.raise();
				w.activateWindow();
			}
		});
	if (!shots.isEmpty())
	{
		screenshots(w, shots);
		return 0;
	}
	return app.exec();
}
