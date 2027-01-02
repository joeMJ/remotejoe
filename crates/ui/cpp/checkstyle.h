#ifndef RJ_CHECKSTYLE_H
#define RJ_CHECKSTYLE_H

#include <QtGui/QPainter>
#include <QtWidgets/QProxyStyle>
#include <QtWidgets/QStyleOption>

// Eine gemeinsame Darstellung für Kontrollfelder und Modellzeilen. Eine
// ::indicator-Regel im Stylesheet verdeckt unter Qt 6.5 ausgewählte Symbole.
class CheckStyle final : public QProxyStyle
{
public:
	CheckStyle() : QProxyStyle(QStringLiteral("Fusion")) {}

	void drawPrimitive(PrimitiveElement element, const QStyleOption* option, QPainter* painter,
	                   const QWidget* widget = nullptr) const override
	{
		if (element == PE_IndicatorBranch && option->state.testFlag(State_Children)
		    && option->state.testFlag(State_Selected))
		{
			painter->save();
			painter->setRenderHint(QPainter::Antialiasing);
			painter->translate(QRectF(option->rect).center());
			if (option->state.testFlag(State_Open))
				painter->rotate(90);
			else if (option->direction == Qt::RightToLeft)
				painter->rotate(180);
			painter->setPen(Qt::NoPen);
			painter->setBrush(option->palette.highlightedText());
			painter->drawPolygon(QPolygonF{ QPointF(-3, -5), QPointF(3, 0), QPointF(-3, 5) });
			painter->restore();
			return;
		}
		if (element != PE_IndicatorCheckBox && element != PE_IndicatorItemViewItemCheck)
		{
			QProxyStyle::drawPrimitive(element, option, painter, widget);
			return;
		}

		const auto state = option->state;
		const auto group = state & State_Enabled ? QPalette::Active : QPalette::Disabled;
		const QColor base = option->palette.color(group, QPalette::Base);
		QColor ink = option->palette.color(group, QPalette::Text);
		// Auch bei selbst gewählten oder gedämpften Farben muss das Zeichen erkennbar bleiben.
		if (qAbs(qGray(base.rgb()) - qGray(ink.rgb())) < 90)
		{
			const int contrast = qGray(base.rgb()) < 128 ? 255 : 0;
			// Bei blassen Systemfarben die Sperre auch nach der Kontrastkorrektur erkennbar lassen.
			const int gray = group == QPalette::Disabled ? (3 * contrast + qGray(base.rgb())) / 4 : contrast;
			ink = QColor(gray, gray, gray);
		}

		painter->save();
		painter->setRenderHint(QPainter::Antialiasing);
		const QRectF rect(option->rect);
		const qreal side = qMin(rect.width(), rect.height());
		painter->translate(rect.center());
		painter->scale(side / 14, side / 14);
		painter->setBrush(base);
		painter->setPen(QPen(ink, 1));
		painter->drawRoundedRect(QRectF(-6.5, -6.5, 13, 13), 2, 2);
		painter->setPen(QPen(ink, 2, Qt::SolidLine, Qt::RoundCap, Qt::RoundJoin));
		if (state & State_NoChange)
			painter->drawLine(QPointF(-3.5, 0), QPointF(3.5, 0));
		else if (state & State_On)
			painter->drawPolyline(QPolygonF{ QPointF(-4, 0), QPointF(-1.5, 3), QPointF(4, -3.5) });
		painter->restore();
	}
};

#endif
