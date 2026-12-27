#pragma once
// Eingabeformular als Popup im Hauptfenster (abgedunkelter Hintergrund, Karte in der Mitte) – im Aussehen wie die
// Popups des Programms, aber mit mehreren Feldern. Enter löst den Hauptknopf aus, Esc bricht ab. Ein Fehler steht in der
// Karte, das Formular bleibt dann offen.

#include <QtGui/QKeyEvent>
#include <QtGui/QPainter>
#include <QtWidgets/QFormLayout>
#include <QtWidgets/QFrame>
#include <QtWidgets/QHBoxLayout>
#include <QtWidgets/QLabel>
#include <QtWidgets/QPushButton>
#include <QtWidgets/QVBoxLayout>

#include <functional>

class FormPopup : public QFrame
{
public:
	FormPopup(QWidget* host, const QString& title, const QString& text, const QString& ok, const QString& cancel)
	  : QFrame(host)
	  , m_host(host)
	{
		setObjectName(QStringLiteral("formPopup"));
		setAttribute(Qt::WA_NoSystemBackground);
		setAttribute(Qt::WA_DeleteOnClose);
		setFocusPolicy(Qt::StrongFocus);
		m_card = new QFrame(this);
		m_card->setObjectName(QStringLiteral("rjPopup"));
		m_card->setAttribute(Qt::WA_StyledBackground);
		m_card->setStyleSheet(QStringLiteral("QFrame#rjPopup{background:palette(window);border:1px solid palette(mid);border-radius:12px}"));
		auto* v = new QVBoxLayout(m_card);
		v->setContentsMargins(20, 18, 20, 14);
		v->setSpacing(8);
		auto* head = new QLabel(title, m_card);
		head->setWordWrap(true);
		QFont tf = head->font();
		tf.setBold(true);
		tf.setPointSizeF(tf.pointSizeF() * 1.2);
		head->setFont(tf);
		v->addWidget(head);
		auto* l = new QLabel(text, m_card);
		l->setWordWrap(true);
		l->setTextFormat(Qt::PlainText);
		v->addWidget(l);
		m_form = new QFormLayout;
		v->addLayout(m_form);
		m_error = new QLabel(m_card);
		m_error->setObjectName(QStringLiteral("fieldError"));
		m_error->setWordWrap(true);
		m_error->hide();
		v->addWidget(m_error);
		v->addSpacing(6);
		auto* row = new QHBoxLayout;
		row->addStretch(1);
		auto* no = new QPushButton(cancel, m_card);
		// Reine Meldung: nur ein Knopf.
		no->setHidden(cancel.isEmpty());
		no->setAutoDefault(false);
		m_ok = new QPushButton(ok, m_card);
		m_ok->setAutoDefault(false);
		m_ok->setStyleSheet(QStringLiteral("QPushButton{background:palette(window-text);color:palette(window);border:1px solid palette(window-text);border-radius:6px;padding:6px 14px}"));
		row->addWidget(no);
		row->addWidget(m_ok);
		v->addLayout(row);
		connect(no, &QPushButton::clicked, this, [this] { close(); });
		connect(m_ok, &QPushButton::clicked, this, [this] {
			const QString e = accept ? accept() : QString();
			if (e.isEmpty())
			{
				close();
				return;
			}
			m_error->setText(e);
			m_error->show();
			place();
		});
		host->installEventFilter(this);
	}
	/// Übernehmen: leer = fertig (Popup schließt), sonst der Fehlertext.
	std::function<QString()> accept;
	QFormLayout* form() const { return m_form; }
	QWidget* card() const { return m_card; }
	void open(QWidget* focus)
	{
		show();
		place();
		focus->setFocus(Qt::OtherFocusReason);
	}

protected:
	void paintEvent(QPaintEvent*) override
	{
		QPainter p(this);
		p.fillRect(rect(), QColor(0, 0, 0, 64));
	}
	void keyPressEvent(QKeyEvent* e) override
	{
		if (e->key() == Qt::Key_Escape)
			close();
		else if (e->key() == Qt::Key_Return || e->key() == Qt::Key_Enter)
			m_ok->click();
		// Alle anderen Tasten bleiben im Popup.
		e->accept();
	}
	/// Tab bleibt im Popup: Felder und Knöpfe der Karte reihum.
	bool focusNextPrevChild(bool next) override
	{
		QList<QWidget*> l;
		for (QWidget* w : m_card->findChildren<QWidget*>())
			if (w->isVisible() && w->isEnabled() && (w->focusPolicy() & Qt::TabFocus) && !(w->parentWidget() != m_card))
				l << w;
		if (l.isEmpty())
			return true;
		int i = -1;
		for (int k = 0; k < l.size(); ++k)
			if (l.at(k)->hasFocus())
				i = k;
		l.at((i + (next ? 1 : int(l.size()) - 1) + (i < 0 && !next ? 1 : 0)) % l.size())->setFocus(next ? Qt::TabFocusReason : Qt::BacktabFocusReason);
		return true;
	}
	bool eventFilter(QObject* o, QEvent* e) override
	{
		if (o == m_host && e->type() == QEvent::Resize)
			place();
		return QFrame::eventFilter(o, e);
	}

private:
	void place()
	{
		setGeometry(m_host->rect());
		const int w = qMin(560, qMax(260, width() - 40));
		m_card->setFixedWidth(w);
		m_card->layout()->activate();
		const int need = m_card->layout()->hasHeightForWidth() ? m_card->layout()->totalHeightForWidth(w) : m_card->sizeHint().height();
		m_card->resize(w, qMin(need, qMax(120, height() - 20)));
		m_card->move((width() - m_card->width()) / 2, qMax(10, (height() - m_card->height()) / 2));
		raise();
	}
	QWidget* m_host;
	QFrame* m_card;
	QFormLayout* m_form;
	QLabel* m_error;
	QPushButton* m_ok;
};
