#pragma once

// Dateitransfer-Karte (Zieltyp bzw. Zugangsweg „Dateitransfer“, SFTP/FTP/FTPS): oben Knöpfe und Rückfragen, links
// der lokale Baum mit Dateiliste, rechts der entfernte, darunter Protokoll und Warteschlange mit fehlgeschlagenen
// und erfolgreichen Übertragungen. Die Verbindungen und die Warteschlange laufen im Kern (`ft_*`), die Karte fragt
// ihren Zustand im Takt ab.

#include "editor.h"

#include <QtCore/QHash>
#include <QtCore/QJsonArray>
#include <QtCore/QJsonObject>
#include <QtCore/QSet>
#include <QtWidgets/QTreeWidget>

#include <functional>

class QFileSystemModel;
class QFileSystemWatcher;
class QLabel;
class QLineEdit;
class QPushButton;
class QRadioButton;
class QCheckBox;
class QSplitter;
class QTabBar;
class QTabWidget;
class QTextEdit;
class QTimer;
class QToolButton;
class QTreeView;
class RjBackend;
class SecurityBar;

/// Dateiliste mit Ziehen und Ablegen zwischen lokaler und entfernter Seite (und aus dem Dateimanager).
class FilesList : public QTreeWidget
{
	Q_OBJECT
public:
	FilesList(bool remote, QWidget* parent);
	/// Abgelegt: lokale Pfade (von der lokalen Seite oder aus dem Dateimanager) bzw. entfernte Einträge
	/// (JSON-Liste mit path, dir, size, mtime).
	std::function<void(const QStringList& local, const QJsonArray& remote)> dropped;

protected:
	QMimeData* mimeData(const QList<QTreeWidgetItem*>& items) const override;
	QStringList mimeTypes() const override;
	void dragEnterEvent(QDragEnterEvent* e) override;
	void dragMoveEvent(QDragMoveEvent* e) override;
	void dropEvent(QDropEvent* e) override;

private:
	bool m_remote;
};

class FilesTab : public ToolTab
{
	Q_OBJECT
public:
	FilesTab(RjBackend* backend, quint64 card, const QString& key, const QString& title, QWidget* parent = nullptr);
	~FilesTab() override;
	quint64 card() const { return m_card; }
	QString key() const { return m_key; }
	QString title() const { return m_title; }
	/// Angaben für die Statusleiste unten rechts (wie bei Sitzungen): protocol, label, host, port, state, since, user.
	QJsonObject connInfo() const;
	/// Laufende oder wartende Übertragungen (für die Rückfrage beim Schließen).
	int busy() const;
	/// Vor dem Schließen: Zustand und offene Warteschlange merken, Verbindungen beenden.
	void finish();
	/// Laufende Übertragungen: in der Karte nachfragen, bei „Schließen“ `done` aufrufen.
	void askClose(std::function<void()> done);
	void wipeSecrets() override;

signals:
	void connInfoChanged();

private:
	QString call(const QJsonObject& cmd) const;
	QJsonObject callObj(const QJsonObject& cmd) const;
	QString T(const char* key) const;
	void poll();
	void handleResult(const QJsonObject& r);
	void handleQuestion(const QJsonObject& q);
	void showNextOverwrite();
	void appendLog(const QJsonArray& lines);
	void renderLog();
	void renderQueue(const QJsonArray& items);
	void setState(const QString& state, const QString& detail);
	void updateSummary(QTreeWidget* list, QLabel* label);

	// Lokale Seite.
	void setLocalDir(const QString& path, bool fromSync = false);
	void fillLocalList();
	QStringList selectedLocal() const;
	void localMenu(const QPoint& pos);
	void localMkdir(bool enter);
	void localDelete();
	void localRename();

	// Entfernte Seite.
	void setRemoteDir(const QString& path, bool fromSync = false);
	void requestList(const QString& path);
	void fillRemoteList(const QString& path, const QJsonArray& entries);
	QTreeWidgetItem* remoteNode(const QString& path, bool create);
	QJsonArray selectedRemote() const;
	void remoteMenu(const QPoint& pos);
	void remoteMkdir(bool enter);
	void remoteMkfile();
	void remoteDelete();
	void remoteRename();
	void remoteChmod();
	void remoteView();
	void copyUrls();

	// Übertragen.
	void download(const QJsonArray& entries, bool start, const QString& targetDir = QString());
	void upload(const QStringList& paths, bool start, const QString& targetDir = QString());
	void transferSelection();
	void queueMenu(QTreeWidget* list, const QPoint& pos);
	QList<quint64> selectedQueueIds(QTreeWidget* list) const;
	void queueAction(const QString& action, const QList<quint64>& ids = {}, int priority = -1);

	// Vergleich und Gemerktes.
	void applyCompare();
	void loadState();
	void saveState();
	bool keyNav(QObject* o, QKeyEvent* e);
	bool eventFilter(QObject* o, QEvent* e) override;

	RjBackend* m_backend;
	quint64 m_card;
	QString m_key;
	QString m_title;
	QJsonObject m_info;
	QString m_state;
	QString m_detail;
	qint64 m_since = 0;
	quint64 m_logSeq = 0;
	quint64 m_queueRev = ~0ULL;
	bool m_closed = false;
	bool m_queueRunning = false;
	int m_lastDone = 0;
	int m_lastFailed = 0;
	int m_lastQueued = 0;
	int m_pending = 0;
	QTimer* m_timer;

	QPushButton* m_connect;
	QPushButton* m_refresh;
	QPushButton* m_transfer;
	QPushButton* m_queueToggle;
	QPushButton* m_compare;
	QPushButton* m_sync;
	QLabel* m_infoLabel;
	SecurityBar* m_security;
	ActionBar* m_bar;

	// Rückfrage bei vorhandener Datei (Leiste in der Karte).
	QFrame* m_owBar;
	QLabel* m_owText;
	QLabel* m_owDetail;
	QList<QRadioButton*> m_owChoices;
	QLineEdit* m_owName;
	QCheckBox* m_owAlways;
	QList<QJsonObject> m_owQueue;
	qint64 m_owCurrent = -1;
	QSet<qint64> m_asked;

	QSplitter* m_mainSplit;
	QSplitter* m_sideSplit;
	/// Anteil der lokalen Seite (Vorgabe: genau die Hälfte); bleibt bei jeder Fenstergröße erhalten.
	double m_sideRatio = 0.5;
	void applySideRatio();
	QSplitter* m_localSplit;
	QSplitter* m_remoteSplit;

	QLineEdit* m_localPath;
	QTreeView* m_localTree;
	QFileSystemModel* m_localModel;
	FilesList* m_localList;
	QLabel* m_localStatus;
	QString m_localDir;

	QLineEdit* m_remotePath;
	QTreeWidget* m_remoteTree;
	FilesList* m_remoteList;
	QLabel* m_remoteStatus;
	QString m_remoteDir;
	QString m_home;
	QHash<QString, QJsonArray> m_remoteCache;
	QHash<quint64, QString> m_listReqs;
	QHash<quint64, std::function<void(const QJsonObject&)>> m_reqDone;

	QTabBar* m_logTabs;
	QTextEdit* m_log;
	QJsonArray m_logLines;

	QTabWidget* m_queueTabs;
	QTreeWidget* m_queueList;
	QTreeWidget* m_failedList;
	QTreeWidget* m_doneList;

	// Synchronisierter Verzeichniswechsel: Ausgangspunkte beider Seiten.
	QString m_syncLocalBase;
	QString m_syncRemoteBase;

	// Ansehen/Bearbeiten: lokale Kopie → Datei auf dem Server.
	QFileSystemWatcher* m_watcher;
	QHash<QString, QString> m_edited;
	QHash<QString, qint64> m_editedStamp;
	QSet<QString> m_editAsking;

	QJsonObject m_saved;
};
