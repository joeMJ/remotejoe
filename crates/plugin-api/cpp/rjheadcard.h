// Kopfkarte für Seiten des Hauptfensters (Kern und Erweiterungen, gleicher Code):
//   darüber der Pfad (gedämpft),
//   Zeile 1: Symbol, Name mit Status-Plakette links, Adresse bzw. Netz oder Kennzahl rechts,
//   Zeile 2: Unterzeile links (bei Platzmangel mit „…“, voller Text beim Überfahren), Knöpfe rechts in derselben
//   Zeile; nur wenn das Fenster dafür zu schmal ist, rutschen die Knöpfe in eine dritte Zeile.
// Knöpfe: kleine Symbolknöpfe mit Beschreibung beim Überfahren (addTool), Trennstrich (addSeparator) oder kleine
// Knöpfe mit Symbol und Text (addButton, z. B. Zugangswege).
// Nur Kopfzeilen-Datei (inline), ohne Q_OBJECT: Kern und Erweiterungen übersetzen sie jeweils selbst.
#pragma once

#include <QtCore/QString>
#include <QtGui/QFont>
#include <QtGui/QFontMetrics>
#include <QtGui/QIcon>
#include <QtGui/QResizeEvent>
#include <QtCore/QCoreApplication>
#include <QtCore/QEvent>
#include <QtWidgets/QAbstractScrollArea>
#include <QtWidgets/QFrame>
#include <QtWidgets/QGridLayout>
#include <QtWidgets/QHBoxLayout>
#include <QtWidgets/QLabel>
#include <QtWidgets/QPushButton>
#include <QtWidgets/QStyle>
#include <QtWidgets/QToolButton>
#include <QtWidgets/QVBoxLayout>
#include <QtWidgets/QWidget>
#include <QtCore/QList>

#include <functional>

class RjHeadCard : public QWidget
{
public:
	explicit RjHeadCard(QWidget* parent = nullptr)
	  : QWidget(parent)
	{
		auto* v = new QVBoxLayout(this);
		v->setContentsMargins(0, 0, 0, 0);
		v->setSpacing(4);
		m_path = new QLabel(this);
		m_path->setObjectName(QStringLiteral("rjMuted"));
		m_path->setTextInteractionFlags(Qt::TextSelectableByMouse);
		m_path->setVisible(false);
		m_path->setSizePolicy(QSizePolicy::Ignored, QSizePolicy::Preferred);
		v->addWidget(m_path);
		m_frame = new QFrame(this);
		m_frame->setObjectName(QStringLiteral("rjCard"));
		v->addWidget(m_frame);
		m_grid = new QGridLayout(m_frame);
		m_grid->setContentsMargins(14, 10, 14, 10);
		m_grid->setHorizontalSpacing(12);
		m_grid->setVerticalSpacing(3);
		m_icon = new QLabel(m_frame);
		m_icon->setFixedSize(32, 32);
		m_icon->setVisible(false);
		auto* titleRow = new QHBoxLayout;
		titleRow->setSpacing(8);
		m_title = new QLabel(m_frame);
		QFont tf = m_title->font();
		tf.setPointSizeF(tf.pointSizeF() * 1.35);
		tf.setBold(true);
		m_title->setFont(tf);
		m_title->setTextInteractionFlags(Qt::TextSelectableByMouse);
		m_status = new QLabel(m_frame);
		m_status->setVisible(false);
		titleRow->addWidget(m_title);
		titleRow->addWidget(m_status, 0, Qt::AlignVCenter);
		titleRow->addStretch(1);
		m_address = new QLabel(m_frame);
		QFont af = m_address->font();
		af.setPointSizeF(af.pointSizeF() * 1.2);
		af.setBold(true);
		m_address->setFont(af);
		m_address->setTextInteractionFlags(Qt::TextSelectableByMouse);
		m_address->setAlignment(Qt::AlignRight | Qt::AlignVCenter);
		m_sub = new QLabel(m_frame);
		m_sub->setObjectName(QStringLiteral("rjMuted"));
		m_sub->setTextInteractionFlags(Qt::TextSelectableByMouse);
		// Keine Breitenforderung: die Unterzeile wird bei Platzmangel gekürzt (sonst wird die ganze Seite breiter).
		m_sub->setSizePolicy(QSizePolicy::Ignored, QSizePolicy::Preferred);
		m_sub->setMinimumWidth(60);
		m_actionsBox = new QWidget(m_frame);
		m_actions = new QHBoxLayout(m_actionsBox);
		m_actions->setContentsMargins(0, 0, 0, 0);
		m_actions->setSpacing(4);
		m_grid->addWidget(m_icon, 0, 0, 2, 1, Qt::AlignTop);
		m_grid->addLayout(titleRow, 0, 1);
		m_grid->addWidget(m_address, 0, 2, Qt::AlignRight | Qt::AlignVCenter);
		m_grid->setColumnStretch(1, 1);
		place(false);
	}

	/// Pfad über der Karte (leer: ausgeblendet).
	void setPath(const QString& path)
	{
		m_path->setText(path);
		m_path->setVisible(!path.isEmpty());
	}
	void setIcon(const QIcon& icon)
	{
		m_icon->setPixmap(icon.pixmap(32, 32));
		m_icon->setVisible(!icon.isNull());
	}
	void setTitle(const QString& title) { m_title->setText(title); }
	/// Plakette hinter dem Namen; `kind`: ok, warn, err, off, accent (Darstellung wie die Plaketten des Kerns).
	void setStatus(const QString& text, const QString& kind = QStringLiteral("ok"))
	{
		m_status->setProperty("rjPill", kind);
		m_status->style()->unpolish(m_status);
		m_status->style()->polish(m_status);
		// Die Ränder der Plakette rechnet der Rahmen erst nach diesem Ereignis neu; sonst bliebe sie zu schmal.
		QEvent change(QEvent::StyleChange);
		QCoreApplication::sendEvent(m_status, &change);
		m_status->clear();
		m_status->setText(text);
		m_status->updateGeometry();
		m_status->setVisible(!text.isEmpty());
	}
	/// Rechts oben: Adresse bzw. Netz (ohne Port) oder eine Kennzahl; optional mit Symbol davor; Rich Text erlaubt.
	void setAddress(const QString& text, const QIcon& icon = QIcon())
	{
		if (icon.isNull())
			m_address->setText(text);
		else
		{
			m_addressIcon = icon;
			m_address->setText(text);
		}
		m_address->setVisible(!text.isEmpty());
		if (!icon.isNull())
		{
			if (!m_addressIconLabel)
			{
				m_addressIconLabel = new QLabel(m_frame);
				auto* h = new QHBoxLayout;
				h->setSpacing(6);
				m_grid->removeWidget(m_address);
				h->addWidget(m_addressIconLabel);
				h->addWidget(m_address);
				m_grid->addLayout(h, 0, 2, Qt::AlignRight | Qt::AlignVCenter);
			}
			const int px = m_address->fontMetrics().height();
			m_addressIconLabel->setPixmap(icon.pixmap(px, px));
		}
	}
	/// Unterzeile; bei Platzmangel gekürzt, der volle Text steht im Hinweis.
	void setSub(const QString& text)
	{
		m_subFull = text;
		elide();
	}
	QString sub() const { return m_subFull; }
	QHBoxLayout* actions() const { return m_actions; }
	QLabel* titleLabel() const { return m_title; }
	QLabel* subLabel() const { return m_sub; }
	QLabel* pathLabel() const { return m_path; }

	/// Kleiner Symbolknopf mit Beschreibung beim Überfahren (und als Name für Bildschirmleser).
	QToolButton* addTool(const QIcon& icon, const QString& tip, const std::function<void()>& clicked)
	{
		auto* b = new QToolButton(m_actionsBox);
		b->setIcon(icon);
		b->setIconSize(QSize(16, 16));
		b->setToolTip(tip);
		b->setAccessibleName(tip);
		b->setAutoRaise(false);
		b->setFixedHeight(26);
		if (clicked)
			QObject::connect(b, &QToolButton::clicked, b, [clicked] { clicked(); });
		m_actions->addWidget(b);
		relayout();
		return b;
	}
	/// Kleiner Knopf mit Symbol und Text (z. B. Zugangsweg „SSH“).
	QPushButton* addButton(const QIcon& icon, const QString& text, const std::function<void()>& clicked)
	{
		auto* b = new QPushButton(icon, text, m_actionsBox);
		b->setIconSize(QSize(14, 14));
		if (clicked)
			QObject::connect(b, &QPushButton::clicked, b, [clicked] { clicked(); });
		m_actions->addWidget(b);
		relayout();
		return b;
	}
	/// Beliebiges Element in die Knopfleiste (z. B. ein Knopf mit Menü).
	void addWidget(QWidget* w)
	{
		w->setParent(m_actionsBox);
		m_actions->addWidget(w);
		relayout();
	}
	void addSeparator()
	{
		auto* s = new QFrame(m_actionsBox);
		s->setFrameShape(QFrame::VLine);
		s->setFrameShadow(QFrame::Plain);
		s->setFixedHeight(18);
		s->setObjectName(QStringLiteral("rjMuted"));
		m_actions->addSpacing(2);
		m_actions->addWidget(s);
		m_actions->addSpacing(2);
	}
	/// Eigenes Element rechts oben statt der Adresse (z. B. Segmentanzeige mit Symbol und Hinweis).
	void setAddressWidget(QWidget* w)
	{
		m_address->hide();
		w->setParent(m_frame);
		m_grid->addWidget(w, 0, 2, Qt::AlignRight | Qt::AlignVCenter);
	}
	/// Weitere Zeile unter der Unterzeile über die ganze Breite (z. B. Zustandszeilen); bleibt unter den Knöpfen.
	void addRow(QWidget* w)
	{
		w->setParent(m_frame);
		m_extra << w;
		placeExtra();
	}
	/// Alle Knöpfe entfernen (z. B. Zugangswege neu aufbauen).
	void clearActions()
	{
		while (QLayoutItem* it = m_actions->takeAt(0))
		{
			if (QWidget* w = it->widget())
				w->deleteLater();
			delete it;
		}
		relayout();
	}
	/// Breite des Textbereichs ab der die Knöpfe neben der Unterzeile Platz haben (für Tests).
	bool narrow() const { return m_narrow; }

protected:
	void resizeEvent(QResizeEvent* e) override
	{
		QWidget::resizeEvent(e);
		relayout();
	}

private:
	void place(bool narrow)
	{
		m_grid->removeWidget(m_sub);
		m_grid->removeWidget(m_actionsBox);
		for (QWidget* w : m_extra)
			m_grid->removeWidget(w);
		const int extra = int(m_extra.size());
		if (narrow)
		{
			// Schmal: Unterzeile, darunter die Knöpfe rechtsbündig, darunter die weiteren Zeilen.
			m_grid->addWidget(m_sub, 1, 1, 1, 2);
			m_grid->addWidget(m_actionsBox, 2, 1, 1, 2, Qt::AlignRight);
			for (int i = 0; i < extra; ++i)
				m_grid->addWidget(m_extra.at(i), 3 + i, 1, 1, 2);
		}
		else
		{
			// Breit: Unterzeile und weitere Zeilen links; die Knöpfe rechts unten, bündig mit der letzten Zeile.
			m_grid->addWidget(m_sub, 1, 1);
			for (int i = 0; i < extra; ++i)
				m_grid->addWidget(m_extra.at(i), 2 + i, 1);
			m_grid->addWidget(m_actionsBox, 1, 2, 1 + extra, 1, Qt::AlignRight | Qt::AlignBottom);
		}
		m_narrow = narrow;
	}
	void placeExtra()
	{
		place(m_narrow);
	}
	/// Sichtbare Breite: die des umgebenden Bildlaufbereichs (sonst wächst die Karte mit ihrem Inhalt mit und bricht
	/// nie um), ohne einen solchen die eigene.
	int visibleWidth() const
	{
		for (QWidget* p = parentWidget(); p; p = p->parentWidget())
			if (auto* sa = qobject_cast<QAbstractScrollArea*>(p))
				return qMin(width(), sa->viewport()->width() - 12);
		return width();
	}
	void relayout()
	{
		const int avail = visibleWidth() - 28 - (m_icon->isVisible() ? 44 : 0);
		const int need = m_actionsBox->sizeHint().width() + 12 + qMin(m_sub->fontMetrics().horizontalAdvance(m_subFull), 260);
		const bool narrow = m_actions->count() > 0 && avail > 0 && need > avail;
		if (narrow != m_narrow)
			place(narrow);
		elide();
	}
	void elide()
	{
		int w = m_sub->width();
		if (w <= 0)
			w = 600;
		const QString shown = m_sub->fontMetrics().elidedText(m_subFull, Qt::ElideRight, w);
		m_sub->setText(shown);
		m_sub->setToolTip(shown == m_subFull ? QString() : m_subFull);
	}

	QLabel* m_path = nullptr;
	QFrame* m_frame = nullptr;
	QGridLayout* m_grid = nullptr;
	QLabel* m_icon = nullptr;
	QLabel* m_title = nullptr;
	QLabel* m_status = nullptr;
	QLabel* m_address = nullptr;
	QLabel* m_addressIconLabel = nullptr;
	QIcon m_addressIcon;
	QLabel* m_sub = nullptr;
	QWidget* m_actionsBox = nullptr;
	QHBoxLayout* m_actions = nullptr;
	QList<QWidget*> m_extra;
	QString m_subFull;
	bool m_narrow = true;
};
