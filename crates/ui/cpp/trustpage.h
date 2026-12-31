#pragma once
// Einstellungen → Sicherheit → „Bekannte Host keys und Zertifikate“: alles, was der Anwender als vertrauenswürdig
// angenommen hat (Liste in der Schlüsseldatenbank), mit Stift und Tonne je Eintrag. Dazu das Popup nach dem Entsperren, das
// die Dateien älterer Fassungen einmal übernimmt.

#include <QtCore/QJsonObject>
#include <QtCore/QTimer>
#include <QtWidgets/QWidget>

#include <functional>

class QLabel;
class QLineEdit;
class QTableWidget;
class RjHostWindow;

class TrustPage : public QWidget
{
	Q_OBJECT
public:
	using Edit = std::function<QString(const QJsonObject&)>;
	using Text = std::function<QString(const char*)>;
	TrustPage(Text text, Edit edit, QWidget* parent = nullptr);
	/// Bestand neu lesen und zeigen.
	void reload(bool resetSearch = false);
	void clearOnLock();

	/// Nach dem Entsperren: Bestand dieses Arbeitsplatzes zur Übernahme anbieten. `then` läuft danach (auch ohne Popup).
	static void offerImport(RjHostWindow* w, const Text& text, const Edit& edit, const std::function<void()>& then);

protected:
	void showEvent(QShowEvent* e) override;

private:
	QJsonObject call(QJsonObject args);
	void change(const QJsonObject& entry);
	void remove(const QJsonObject& entry);
	RjHostWindow* hostWindow() const;
	Text m_text;
	Edit m_edit;
	/// Tabelle aus dem gelesenen Bestand füllen (Suche, Sortierung).
	void fill();
	/// Die nächsten Zeilen anfügen.
	void more();
	QLabel* m_state;
	QLabel* m_noMatch;
	QLineEdit* m_search;
	QLabel* m_count;
	QTimer m_wait;
	QList<QJsonObject> m_rows;
	/// Gefiltert und sortiert.
	QList<QJsonObject> m_view;
	bool m_open = false;
	bool m_writable = false;
	int m_sort = 1;
	Qt::SortOrder m_order = Qt::AscendingOrder;
	QTableWidget* m_table;
};
