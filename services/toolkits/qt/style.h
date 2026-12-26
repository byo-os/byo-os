#pragma once

#include "look.h"

#include <QProxyStyle>

// Draws controls as the controls daemon does, with the same colors, corners and sizes, which come
// from the compositor. What isn't here is as in Fusion.
class Style : public QProxyStyle {
    Q_OBJECT

public:
    Style();

    void polish(QWidget *widget) override;
    void polish(QPalette &palette) override;
    void polish(QApplication *app) override { QProxyStyle::polish(app); }
    void unpolish(QWidget *widget) override { QProxyStyle::unpolish(widget); }

    void drawPrimitive(PrimitiveElement element, const QStyleOption *option, QPainter *painter,
                       const QWidget *widget) const override;
    void drawControl(ControlElement element, const QStyleOption *option, QPainter *painter,
                     const QWidget *widget) const override;
    void drawComplexControl(ComplexControl control, const QStyleOptionComplex *option,
                            QPainter *painter, const QWidget *widget) const override;
    QRect subControlRect(ComplexControl control, const QStyleOptionComplex *option,
                         SubControl part, const QWidget *widget) const override;
    QRect subElementRect(SubElement element, const QStyleOption *option,
                         const QWidget *widget) const override;
    QSize sizeFromContents(ContentsType type, const QStyleOption *option, const QSize &size,
                           const QWidget *widget) const override;
    int pixelMetric(PixelMetric metric, const QStyleOption *option,
                    const QWidget *widget) const override;
    int styleHint(StyleHint hint, const QStyleOption *option, const QWidget *widget,
                  QStyleHintReturn *data) const override;

private:
    void box(QPainter *painter, const QRectF &rect, qreal radius, const QColor &fill,
             const QColor &line = Qt::transparent, qreal width = 1) const;
    void arrow(QPainter *painter, const QRectF &rect, Qt::ArrowType type,
               const QColor &color) const;
    void button(QPainter *painter, const QRectF &rect, const QStyleOption *option,
                bool isPrimary) const;
    QColor buttonColor(const QStyleOption *option, bool isPrimary) const;

    Look m_look;
};
