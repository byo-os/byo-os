#include "style.h"

#include <QAbstractItemView>
#include <QApplication>
#include <QComboBox>
#include <QLineEdit>
#include <QMenu>
#include <QPainter>
#include <QPainterPath>
#include <QPushButton>
#include <QScrollBar>
#include <QStyleFactory>
#include <QStyleOption>
#include <QStylePlugin>
#include <QToolButton>

namespace {
constexpr int KNOB = 16;

bool has(const QStyleOption *option, QStyle::StateFlag state)
{
    return option->state.testFlag(state);
}
}

Style::Style() : QProxyStyle(QStyleFactory::create(QStringLiteral("Fusion")))
{
    connect(&m_look, &Look::changed, this, [] {
        const auto widgets = QApplication::allWidgets();
        for (QWidget *widget : widgets)
            widget->update();
    });
}

void Style::polish(QPalette &palette)
{
    // The platform theme may have noticed a change before this.
    m_look.read();
    palette = m_look.palette();
}

void Style::polish(QWidget *widget)
{
    QProxyStyle::polish(widget);
    if (qobject_cast<QAbstractButton *>(widget) || qobject_cast<QComboBox *>(widget)
        || qobject_cast<QScrollBar *>(widget) || qobject_cast<QSlider *>(widget))
        widget->setAttribute(Qt::WA_Hover);
    // Corners of menus are round, so there has to be nothing behind them.
    if (qobject_cast<QMenu *>(widget) || widget->inherits("QComboBoxPrivateContainer"))
        widget->setAttribute(Qt::WA_TranslucentBackground);
    auto *view = qobject_cast<QAbstractItemView *>(widget);
    const QWidget *around = view ? view->parentWidget() : nullptr;
    if (around && around->inherits("QComboBoxPrivateContainer")) {
        const auto *box = qobject_cast<QComboBox *>(around->parentWidget());
        if (box && !box->isEditable()) {
            // It is a menu, which PE_PanelMenu draws.
            QPalette palette;
            palette.setColor(QPalette::Window, Qt::transparent);
            palette.setColor(QPalette::Base, Qt::transparent);
            view->setPalette(palette);
            view->viewport()->setAutoFillBackground(false);
        }
    }
}

void Style::box(QPainter *painter, const QRectF &rect, qreal radius, const QColor &fill,
                const QColor &line, qreal width) const
{
    painter->save();
    painter->setRenderHint(QPainter::Antialiasing);
    const bool hasLine = line.alpha() > 0;
    const qreal half = hasLine ? width / 2 : 0;
    painter->setPen(hasLine ? QPen(line, width) : QPen(Qt::NoPen));
    painter->setBrush(fill.alpha() > 0 ? QBrush(fill) : QBrush(Qt::NoBrush));
    const QRectF inner = rect.adjusted(half, half, -half, -half);
    radius = qMin(radius - half, qMin(inner.width(), inner.height()) / 2);
    painter->drawRoundedRect(inner, radius, radius);
    painter->restore();
}

void Style::arrow(QPainter *painter, const QRectF &rect, Qt::ArrowType type,
                  const QColor &color) const
{
    painter->save();
    painter->setRenderHint(QPainter::Antialiasing);
    painter->translate(rect.center());
    painter->rotate(type == Qt::DownArrow ? 0
                        : type == Qt::UpArrow ? 180
                        : type == Qt::LeftArrow ? 90
                                                : -90);
    painter->setPen(QPen(color, 1.5, Qt::SolidLine, Qt::RoundCap, Qt::RoundJoin));
    painter->drawPolyline(QPolygonF({{-3.5, -1.75}, {0, 1.75}, {3.5, -1.75}}));
    painter->restore();
}

QColor Style::buttonColor(const QStyleOption *option, bool isPrimary) const
{
    const bool isDown = has(option, State_Sunken) || has(option, State_On);
    const bool isOver = has(option, State_MouseOver);
    if (!has(option, State_Enabled)) {
        QColor color = m_look.color("control");
        color.setAlphaF(0.4);
        return color;
    }
    if (isPrimary)
        return m_look.color(isDown ? "accent-pressed" : isOver ? "accent-hover" : "accent");
    return m_look.color(isDown ? "control-pressed" : isOver ? "control-hover" : "control");
}

void Style::button(QPainter *painter, const QRectF &rect, const QStyleOption *option,
                   bool isPrimary) const
{
    const qreal radius = m_look.size("control-radius");
    const bool isDown = has(option, State_Sunken) || has(option, State_On);
    if (isDown || !has(option, State_Enabled)) {
        box(painter, rect, radius, buttonColor(option, isPrimary));
        return;
    }
    const bool isOver = has(option, State_MouseOver);
    const char *line = isPrimary ? (isOver ? "accent-hover-line" : "accent-line")
                                 : (isOver ? "control-hover-line" : "control-line");
    box(painter, rect, radius, buttonColor(option, isPrimary), m_look.color(line));
    // A bit more light above than below, which one should hardly notice
    QLinearGradient shade(rect.topLeft(), rect.bottomLeft());
    shade.setColorAt(0, QColor(255, 255, 255, 8));
    shade.setColorAt(0.499, QColor(255, 255, 255, 0));
    shade.setColorAt(0.501, QColor(0, 0, 0, 0));
    shade.setColorAt(1, QColor(0, 0, 0, 8));
    painter->save();
    painter->setRenderHint(QPainter::Antialiasing);
    painter->setPen(Qt::NoPen);
    painter->setBrush(shade);
    painter->drawRoundedRect(rect, radius, radius);
    painter->restore();
}

void Style::drawPrimitive(PrimitiveElement element, const QStyleOption *option,
                          QPainter *painter, const QWidget *widget) const
{
    const QRect rect = option->rect;
    const bool isEnabled = has(option, State_Enabled);
    switch (element) {
    case PE_PanelButtonCommand: {
        const auto *button = qstyleoption_cast<const QStyleOptionButton *>(option);
        const bool isDefault = button && button->features.testFlag(QStyleOptionButton::DefaultButton);
        const bool isFlat = button && button->features.testFlag(QStyleOptionButton::Flat);
        if (isFlat && !has(option, State_Sunken) && !has(option, State_On)) {
            if (has(option, State_MouseOver) && isEnabled)
                box(painter, rect, m_look.size("control-radius"), m_look.color("hover"));
            return;
        }
        this->button(painter, rect, option, isDefault);
        return;
    }
    case PE_PanelButtonTool: {
        const bool isDown = has(option, State_Sunken) || has(option, State_On);
        if (isDown || (has(option, State_MouseOver) && isEnabled))
            box(painter, rect, m_look.size("item-radius"), m_look.color(isDown ? "control" : "hover"));
        return;
    }
    case PE_FrameFocusRect:
        // It would be around what is selected in a list, too, where one sees it anyway.
        if (qobject_cast<const QAbstractItemView *>(widget))
            return;
        if (has(option, State_KeyboardFocusChange)) {
            QColor color = m_look.color("accent");
            color.setAlphaF(0.7);
            box(painter, rect, m_look.size("control-radius"), Qt::transparent, color, 2);
        }
        return;
    case PE_FrameDefaultButton:
        return;
    case PE_IndicatorCheckBox:
    case PE_IndicatorItemViewItemCheck:
    case PE_IndicatorRadioButton: {
        const bool isOn = has(option, State_On), isPartly = has(option, State_NoChange);
        const bool isOver = has(option, State_MouseOver) && isEnabled;
        const qreal side = qMin(rect.width(), rect.height());
        const QRectF place(rect.x() + (rect.width() - side) / 2.0,
                           rect.y() + (rect.height() - side) / 2.0, side, side);
        const qreal radius = element == PE_IndicatorRadioButton ? side / 2 : m_look.size("check-radius");
        painter->save();
        painter->setRenderHint(QPainter::Antialiasing);
        if (!isEnabled)
            painter->setOpacity(0.5);
        if (isOn || isPartly)
            box(painter, place, radius, m_look.color(isOver ? "accent-hover" : "accent"));
        else
            box(painter, place, radius, Qt::transparent,
                m_look.color(isOver ? "fg-muted" : "line-strong"), 2);
        const QColor mark = m_look.color("on-accent");
        const auto at = [&](qreal x, qreal y) {
            return QPointF(place.x() + x * side, place.y() + y * side);
        };
        if (isOn && element == PE_IndicatorRadioButton) {
            painter->setPen(Qt::NoPen);
            painter->setBrush(mark);
            painter->drawEllipse(place.center(), side * 0.2, side * 0.2);
        } else if (isOn || isPartly) {
            painter->setPen(QPen(mark, side * 0.09, Qt::SolidLine, Qt::RoundCap, Qt::RoundJoin));
            if (isPartly)
                painter->drawLine(at(0.28, 0.5), at(0.72, 0.5));
            else
                painter->drawPolyline(QPolygonF({at(0.3125, 0.4975), at(0.4375, 0.6225), at(0.6875, 0.3725)}));
        }
        painter->restore();
        return;
    }
    case PE_PanelLineEdit: {
        const auto *frame = qstyleoption_cast<const QStyleOptionFrame *>(option);
        // Those that are part of something else have none.
        if (frame && frame->lineWidth <= 0) {
            if (!widget || !widget->parentWidget() || !qobject_cast<const QLineEdit *>(widget)
                || !(widget->parentWidget()->inherits("QComboBox")
                     || widget->parentWidget()->inherits("QAbstractSpinBox")))
                painter->fillRect(rect, option->palette.brush(QPalette::Base));
            return;
        }
        proxy()->drawPrimitive(PE_FrameLineEdit, option, painter, widget);
        return;
    }
    case PE_FrameLineEdit: {
        const bool isActive = has(option, State_HasFocus) && isEnabled;
        box(painter, rect, m_look.size("control-radius"), m_look.color(isEnabled ? "field" : "surface"),
            m_look.color(isActive ? "accent" : "line"));
        return;
    }
    case PE_FrameGroupBox:
        box(painter, rect, m_look.size("card-radius"), m_look.color("raised"), m_look.color("line"));
        return;
    case PE_Frame:
        painter->save();
        painter->setPen(m_look.color("line"));
        painter->drawRect(rect.adjusted(0, 0, -1, -1));
        painter->restore();
        return;
    case PE_PanelMenu:
    case PE_FrameMenu:
        if (element == PE_PanelMenu)
            box(painter, rect, m_look.size("menu-radius"), m_look.color("raised"), m_look.color("line"));
        return;
    case PE_PanelTipLabel:
        box(painter, rect, 0, m_look.color("raised"), m_look.color("line"));
        return;
    case PE_FrameTabWidget:
        painter->save();
        painter->setPen(m_look.color("line"));
        painter->drawLine(rect.topLeft(), rect.topRight());
        painter->restore();
        return;
    case PE_FrameTabBarBase:
    case PE_FrameStatusBarItem:
        return;
    case PE_IndicatorArrowDown:
    case PE_IndicatorArrowUp:
    case PE_IndicatorArrowLeft:
    case PE_IndicatorArrowRight:
        arrow(painter, rect,
              element == PE_IndicatorArrowDown   ? Qt::DownArrow
                  : element == PE_IndicatorArrowUp ? Qt::UpArrow
                  : element == PE_IndicatorArrowLeft ? Qt::LeftArrow
                                                     : Qt::RightArrow,
              m_look.color(isEnabled ? "fg-muted" : "fg-faint"));
        return;
    case PE_IndicatorBranch:
        if (has(option, State_Children))
            arrow(painter, rect, has(option, State_Open) ? Qt::DownArrow : Qt::RightArrow,
                  m_look.color("fg-muted"));
        return;
    case PE_PanelItemViewItem: {
        const auto *item = qstyleoption_cast<const QStyleOptionViewItem *>(option);
        if (item && item->backgroundBrush.style() != Qt::NoBrush)
            painter->fillRect(rect, item->backgroundBrush);
        const bool isSelected = has(option, State_Selected);
        if (!isSelected && !has(option, State_MouseOver))
            return;
        const char *name = !isSelected        ? "hover"
            : has(option, State_Active) ? "selected"
                                        : "selected-inactive";
        // Those of a row together have round corners.
        const auto place = item ? item->viewItemPosition : QStyleOptionViewItem::OnlyOne;
        QRectF all = rect;
        if (place == QStyleOptionViewItem::Beginning || place == QStyleOptionViewItem::Middle)
            all.setRight(all.right() + 12);
        if (place == QStyleOptionViewItem::End || place == QStyleOptionViewItem::Middle)
            all.setLeft(all.left() - 12);
        painter->save();
        painter->setClipRect(rect, Qt::IntersectClip);
        box(painter, all, m_look.size("item-radius"), m_look.color(name));
        painter->restore();
        return;
    }
    case PE_PanelItemViewRow: {
        // Items draw what is selected themselves.
        const auto *item = qstyleoption_cast<const QStyleOptionViewItem *>(option);
        if (item && item->features.testFlag(QStyleOptionViewItem::Alternate))
            painter->fillRect(rect, option->palette.brush(QPalette::AlternateBase));
        return;
    }
    default:
        QProxyStyle::drawPrimitive(element, option, painter, widget);
    }
}

void Style::drawControl(ControlElement element, const QStyleOption *option, QPainter *painter,
                        const QWidget *widget) const
{
    const QRect rect = option->rect;
    const bool isEnabled = has(option, State_Enabled);
    switch (element) {
    case CE_PushButtonLabel:
        if (const auto *button = qstyleoption_cast<const QStyleOptionButton *>(option)) {
            QStyleOptionButton copy = *button;
            const bool isDefault = copy.features.testFlag(QStyleOptionButton::DefaultButton)
                && isEnabled && !copy.features.testFlag(QStyleOptionButton::Flat);
            copy.palette.setColor(QPalette::ButtonText,
                                  m_look.color(isDefault       ? "on-accent"
                                                   : isEnabled ? "fg"
                                                               : "fg-faint"));
            // Nothing moves if it is pressed.
            copy.state.setFlag(State_Sunken, false);
            copy.state.setFlag(State_On, false);
            return QProxyStyle::drawControl(element, &copy, painter, widget);
        }
        break;
    case CE_ProgressBar:
        if (const auto *bar = qstyleoption_cast<const QStyleOptionProgressBar *>(option)) {
            // Fusion asks itself, and not this, where they are.
            const std::pair<ControlElement, SubElement> parts[] = {
                {CE_ProgressBarGroove, SE_ProgressBarGroove},
                {CE_ProgressBarContents, SE_ProgressBarContents},
                {CE_ProgressBarLabel, SE_ProgressBarLabel},
            };
            for (const auto &[part, place] : parts) {
                QStyleOptionProgressBar copy = *bar;
                copy.rect = subElementRect(place, bar, widget);
                drawControl(part, &copy, painter, widget);
            }
            return;
        }
        break;
    case CE_ProgressBarGroove: {
        const QRectF track(rect.x(), rect.center().y() - m_look.size("track-size") / 2.0 + 0.5, rect.width(), m_look.size("track-size"));
        box(painter, rect.height() < rect.width() ? track : QRectF(rect), m_look.size("track-size"),
            m_look.color("control"));
        return;
    }
    case CE_ProgressBarContents: {
        const auto *bar = qstyleoption_cast<const QStyleOptionProgressBar *>(option);
        if (!bar || !(bar->state & State_Horizontal))
            break;
        QRectF track(rect.x(), rect.center().y() - m_look.size("track-size") / 2.0 + 0.5, rect.width(), m_look.size("track-size"));
        const double range = double(bar->maximum) - bar->minimum;
        if (range <= 0) // Nobody knows how long it takes.
            break;
        const double part = qBound(0.0, (double(bar->progress) - bar->minimum) / range, 1.0);
        if (part <= 0)
            return;
        const double width = qMax(double(m_look.size("track-size")), track.width() * part);
        const bool isReverse = (bar->direction == Qt::RightToLeft) != bar->invertedAppearance;
        if (isReverse)
            track.setLeft(track.right() - width);
        track.setWidth(width);
        box(painter, track, m_look.size("track-size"), m_look.color("accent"));
        return;
    }
    case CE_ProgressBarLabel:
        // There is no room for it in the bar, so it is next to it.
        if (const auto *bar = qstyleoption_cast<const QStyleOptionProgressBar *>(option)) {
            if (!bar->textVisible)
                return;
            painter->save();
            painter->setPen(m_look.color("fg-muted"));
            painter->drawText(rect, Qt::AlignRight | Qt::AlignVCenter, bar->text);
            painter->restore();
        }
        return;
    case CE_MenuEmptyArea:
    case CE_MenuTearoff:
    case CE_MenuVMargin:
    case CE_MenuHMargin:
        return;
    case CE_MenuItem: {
        const auto *item = qstyleoption_cast<const QStyleOptionMenuItem *>(option);
        if (!item)
            break;
        const int side = m_look.size("item-padding"), edge = m_look.size("menu-padding");
        if (item->menuItemType == QStyleOptionMenuItem::Separator) {
            if (!item->text.isEmpty()) {
                painter->setPen(m_look.color("fg-muted"));
                painter->drawText(rect.adjusted(edge + side, 0, -edge - side, 0), Qt::AlignLeft | Qt::AlignVCenter,
                                  item->text);
                return;
            }
            painter->fillRect(QRect(rect.x() + edge + side, rect.center().y(), rect.width() - 2 * (edge + side), 1),
                              m_look.color("line"));
            return;
        }
        const bool isChosen = has(option, State_Selected) && isEnabled;
        const QRect row = rect.adjusted(edge, 0, -edge, 0);
        if (isChosen)
            box(painter, row, m_look.size("item-radius"), m_look.color("highlight"));
        const QColor color = m_look.color(isEnabled ? "fg" : "fg-faint");
        const QColor faint = m_look.color(isEnabled ? "fg-muted" : "fg-faint");
        painter->save();
        painter->setFont(item->font);
        QRect content = row.adjusted(side, 0, -side, 0);
        const bool canCheck = item->checkType != QStyleOptionMenuItem::NotCheckable;
        if (item->menuHasCheckableItems) {
            if (canCheck && item->checked) {
                painter->setRenderHint(QPainter::Antialiasing);
                const QRectF mark(content.x(), content.center().y() - 6, 12, 12);
                const auto at = [&](qreal x, qreal y) {
                    return QPointF(mark.x() + x * 12, mark.y() + y * 12);
                };
                if (item->checkType == QStyleOptionMenuItem::Exclusive) {
                    painter->setPen(Qt::NoPen);
                    painter->setBrush(color);
                    painter->drawEllipse(mark.center(), 2.5, 2.5);
                } else {
                    painter->setPen(QPen(color, 1.5, Qt::SolidLine, Qt::RoundCap, Qt::RoundJoin));
                    painter->drawPolyline(
                        QPolygonF({at(0.12, 0.55), at(0.38, 0.8), at(0.88, 0.25)}));
                }
            }
            content.setLeft(content.left() + 12 + m_look.size("group-padding"));
        }
        if (item->maxIconWidth > 0) {
            if (!item->icon.isNull()) {
                const auto mode = isEnabled ? QIcon::Normal : QIcon::Disabled;
                item->icon.paint(painter,
                                 QRect(content.x(), content.center().y() - 8 + 1, 16, 16),
                                 Qt::AlignCenter, mode);
            }
            content.setLeft(content.left() + 16 + m_look.size("group-padding"));
        }
        const QStringList parts = item->text.split(QLatin1Char('\t'));
        int flags = Qt::AlignVCenter | Qt::TextSingleLine;
        flags |= proxy()->styleHint(SH_UnderlineShortcut, option, widget, nullptr)
            ? Qt::TextShowMnemonic
            : Qt::TextHideMnemonic;
        painter->setPen(color);
        painter->drawText(content, flags | Qt::AlignLeft, parts.value(0));
        if (item->menuItemType == QStyleOptionMenuItem::SubMenu) {
            arrow(painter, QRectF(content.right() - 8, content.y(), 12, content.height()),
                  Qt::RightArrow, faint);
        } else if (parts.size() > 1) {
            painter->setPen(faint);
            painter->drawText(content, flags | Qt::AlignRight, parts.value(1));
        }
        painter->restore();
        return;
    }
    case CE_MenuBarEmptyArea:
        painter->fillRect(rect, m_look.color("surface"));
        return;
    case CE_MenuBarItem: {
        const auto *item = qstyleoption_cast<const QStyleOptionMenuItem *>(option);
        if (!item)
            break;
        painter->fillRect(rect, m_look.color("surface"));
        if (has(option, State_Selected) || has(option, State_Sunken))
            box(painter, rect.adjusted(1, 1, -1, -1), m_look.size("item-radius"), m_look.color("control"));
        painter->save();
        painter->setPen(m_look.color(isEnabled ? "fg" : "fg-faint"));
        painter->drawText(rect, Qt::AlignCenter | Qt::TextHideMnemonic | Qt::TextSingleLine,
                          item->text);
        painter->restore();
        return;
    }
    case CE_TabBarTabShape: {
        const bool isChosen = has(option, State_Selected);
        if (isChosen || has(option, State_MouseOver))
            box(painter, rect.adjusted(2, 3, -2, -3), m_look.size("control-radius"),
                m_look.color(isChosen ? "control" : "hover"));
        return;
    }
    case CE_HeaderSection:
        painter->fillRect(rect, m_look.color("surface"));
        painter->fillRect(QRect(rect.left(), rect.bottom(), rect.width(), 1),
                          m_look.color("line"));
        return;
    case CE_ToolBar:
        painter->fillRect(rect, m_look.color("surface"));
        return;
    case CE_Splitter:
        if (rect.width() < rect.height())
            painter->fillRect(QRect(rect.center().x(), rect.y(), 1, rect.height()),
                              m_look.color("line"));
        else
            painter->fillRect(QRect(rect.x(), rect.center().y(), rect.width(), 1),
                              m_look.color("line"));
        return;
    case CE_ShapedFrame:
        if (const auto *frame = qstyleoption_cast<const QStyleOptionFrame *>(option)) {
            if (frame->frameShape == QFrame::HLine || frame->frameShape == QFrame::VLine) {
                const bool isFlat = frame->frameShape == QFrame::HLine;
                painter->fillRect(isFlat ? QRect(rect.x(), rect.center().y(), rect.width(), 1)
                                         : QRect(rect.center().x(), rect.y(), 1, rect.height()),
                                  m_look.color("line"));
                return;
            }
        }
        break;
    default:
        break;
    }
    QProxyStyle::drawControl(element, option, painter, widget);
}

void Style::drawComplexControl(ComplexControl control, const QStyleOptionComplex *option,
                               QPainter *painter, const QWidget *widget) const
{
    const QRect rect = option->rect;
    const bool isEnabled = has(option, State_Enabled);
    switch (control) {
    case CC_ComboBox: {
        const auto *combo = qstyleoption_cast<const QStyleOptionComboBox *>(option);
        if (!combo)
            break;
        if (combo->editable)
            box(painter, rect, m_look.size("control-radius"), m_look.color("field"),
                m_look.color(has(option, State_HasFocus) ? "accent" : "line"));
        else if (combo->frame)
            button(painter, rect, option, false);
        const QRect at = proxy()->subControlRect(control, option, SC_ComboBoxArrow, widget);
        arrow(painter, at, Qt::DownArrow, m_look.color(isEnabled ? "fg-muted" : "fg-faint"));
        return;
    }
    case CC_SpinBox: {
        const auto *spin = qstyleoption_cast<const QStyleOptionSpinBox *>(option);
        if (!spin)
            break;
        if (spin->frame)
            box(painter, rect, m_look.size("control-radius"), m_look.color(isEnabled ? "field" : "surface"),
                m_look.color(has(option, State_HasFocus) ? "accent" : "line"));
        if (spin->buttonSymbols == QAbstractSpinBox::NoButtons)
            return;
        for (const auto part : {SC_SpinBoxUp, SC_SpinBoxDown}) {
            const QRect at = proxy()->subControlRect(control, option, part, widget);
            const bool isUp = part == SC_SpinBoxUp;
            const bool can = isEnabled
                && spin->stepEnabled.testFlag(isUp ? QAbstractSpinBox::StepUpEnabled
                                                   : QAbstractSpinBox::StepDownEnabled);
            if (can && option->activeSubControls == part)
                box(painter, at.adjusted(1, 1, -1, -1), 4, m_look.color("hover"));
            // 4 px from the middle, so that they are near to each other in high ones, too
            const int by = qMax(0, at.height() / 2 - 4);
            arrow(painter, at.translated(0, isUp ? by : -by), isUp ? Qt::UpArrow : Qt::DownArrow,
                  m_look.color(can ? "fg-muted" : "fg-faint"));
        }
        return;
    }
    case CC_Slider: {
        const auto *slider = qstyleoption_cast<const QStyleOptionSlider *>(option);
        if (!slider)
            break;
        const QRectF groove = proxy()->subControlRect(control, option, SC_SliderGroove, widget);
        const QRectF knob = proxy()->subControlRect(control, option, SC_SliderHandle, widget);
        const bool isWide = slider->orientation == Qt::Horizontal;
        QRectF track = groove;
        if (isWide)
            track = QRectF(groove.x(), groove.center().y() - m_look.size("track-size") / 2.0, groove.width(), m_look.size("track-size"));
        else
            track = QRectF(groove.center().x() - m_look.size("track-size") / 2.0, groove.y(), m_look.size("track-size"), groove.height());
        painter->save();
        if (!isEnabled)
            painter->setOpacity(0.5);
        box(painter, track, m_look.size("track-size"), m_look.color("control"));
        QRectF fill = track;
        if (isWide && !slider->upsideDown)
            fill.setRight(knob.center().x());
        else if (isWide)
            fill.setLeft(knob.center().x());
        else if (slider->upsideDown)
            fill.setTop(knob.center().y());
        else
            fill.setBottom(knob.center().y());
        const bool isOver = has(option, State_MouseOver) || has(option, State_Sunken);
        box(painter, fill, m_look.size("track-size"), m_look.color(isOver && isEnabled ? "accent-hover" : "accent"));
        const QRectF circle(knob.center().x() - KNOB / 2.0, knob.center().y() - KNOB / 2.0, KNOB,
                            KNOB);
        box(painter, circle.translated(0, 1), KNOB, QColor(0, 0, 0, 60));
        box(painter, circle, KNOB, Qt::white);
        painter->restore();
        return;
    }
    case CC_ScrollBar: {
        const auto *bar = qstyleoption_cast<const QStyleOptionSlider *>(option);
        if (!bar)
            break;
        if (widget && widget->parentWidget() && widget->parentWidget()->inherits("QAbstractScrollArea"))
            painter->fillRect(rect, option->palette.brush(QPalette::Base));
        if (bar->maximum <= bar->minimum)
            return;
        QRectF thumb = proxy()->subControlRect(control, option, SC_ScrollBarSlider, widget);
        thumb = bar->orientation == Qt::Horizontal ? thumb.adjusted(2, 3, -2, -3)
                                                   : thumb.adjusted(3, 2, -3, -2);
        const bool isIt = option->activeSubControls.testFlag(SC_ScrollBarSlider);
        QColor color = m_look.color("fg");
        color.setAlphaF(isIt && has(option, State_Sunken) ? 0.6
                            : has(option, State_MouseOver) ? 0.5
                                                           : 0.3);
        box(painter, thumb, 9999, color);
        return;
    }
    case CC_GroupBox: {
        const auto *group = qstyleoption_cast<const QStyleOptionGroupBox *>(option);
        if (!group)
            break;
        if (group->subControls.testFlag(SC_GroupBoxFrame)) {
            QStyleOptionFrame frame;
            frame.QStyleOption::operator=(*group);
            frame.rect = proxy()->subControlRect(control, option, SC_GroupBoxFrame, widget);
            if (!group->features.testFlag(QStyleOptionFrame::Flat))
                proxy()->drawPrimitive(PE_FrameGroupBox, &frame, painter, widget);
        }
        if (group->subControls.testFlag(SC_GroupBoxLabel) && !group->text.isEmpty()) {
            const QRect at = proxy()->subControlRect(control, option, SC_GroupBoxLabel, widget);
            painter->save();
            painter->setPen(m_look.color(isEnabled ? "fg" : "fg-faint"));
            painter->drawText(at, Qt::TextHideMnemonic | Qt::AlignLeft | Qt::AlignVCenter,
                              group->text);
            painter->restore();
        }
        if (group->subControls.testFlag(SC_GroupBoxCheckBox)) {
            QStyleOption check = *group;
            check.rect = proxy()->subControlRect(control, option, SC_GroupBoxCheckBox, widget);
            proxy()->drawPrimitive(PE_IndicatorCheckBox, &check, painter, widget);
        }
        return;
    }
    default:
        break;
    }
    QProxyStyle::drawComplexControl(control, option, painter, widget);
}

QRect Style::subControlRect(ComplexControl control, const QStyleOptionComplex *option,
                            SubControl part, const QWidget *widget) const
{
    const QRect rect = option->rect;
    const auto visual = [&](const QRect &r) { return visualRect(option->direction, rect, r); };
    if (control == CC_ComboBox) {
        const QRect arrow(rect.right() - 26, rect.y(), 22, rect.height());
        if (part == SC_ComboBoxArrow)
            return visual(arrow);
        if (part == SC_ComboBoxEditField)
            return visual(QRect(rect.x() + m_look.size("field-padding") - 1, rect.y() + 2,
                                arrow.x() - rect.x() - m_look.size("field-padding") - 1,
                                rect.height() - 4));
    }
    if (control == CC_SpinBox) {
        const auto *spin = qstyleoption_cast<const QStyleOptionSpinBox *>(option);
        const bool hasButtons = !spin || spin->buttonSymbols != QAbstractSpinBox::NoButtons;
        const int width = hasButtons ? 22 : 0, half = (rect.height() - 4) / 2;
        const int x = rect.right() - width - 1;
        if (part == SC_SpinBoxUp)
            return hasButtons ? visual(QRect(x, rect.y() + 2, width, half)) : QRect();
        if (part == SC_SpinBoxDown)
            return hasButtons ? visual(QRect(x, rect.y() + 2 + half, width, half)) : QRect();
        if (part == SC_SpinBoxEditField)
            return visual(QRect(rect.x() + 6, rect.y() + 2, rect.width() - width - 10,
                                rect.height() - 4));
    }
    if (control == CC_GroupBox && part == SC_GroupBoxFrame) {
        const auto *group = qstyleoption_cast<const QStyleOptionGroupBox *>(option);
        const bool hasTitle = group && !group->text.isEmpty();
        // The title is above it.
        return rect.adjusted(0, hasTitle ? option->fontMetrics.height() + 4 : 0, 0, 0);
    }
    if (control == CC_ScrollBar) {
        // Without buttons at the ends
        const auto *bar = qstyleoption_cast<const QStyleOptionSlider *>(option);
        if (bar) {
            const bool isWide = bar->orientation == Qt::Horizontal;
            const int length = isWide ? rect.width() : rect.height();
            const qint64 range = qint64(bar->maximum) - bar->minimum;
            int size = length;
            if (range > 0) {
                size = int(qint64(bar->pageStep) * length / (range + bar->pageStep));
                size = qBound(qMin(28, length), size, length);
            }
            const int start = sliderPositionFromValue(bar->minimum, bar->maximum,
                                                      bar->sliderPosition, length - size,
                                                      bar->upsideDown);
            const auto place = [&](int from, int to) {
                return visual(isWide ? QRect(rect.x() + from, rect.y(), to - from, rect.height())
                                     : QRect(rect.x(), rect.y() + from, rect.width(), to - from));
            };
            switch (part) {
            case SC_ScrollBarAddLine:
            case SC_ScrollBarSubLine:
                return {};
            case SC_ScrollBarGroove:
                return rect;
            case SC_ScrollBarSlider:
                return place(start, start + size);
            case SC_ScrollBarSubPage:
                return place(0, start);
            case SC_ScrollBarAddPage:
                return place(start + size, length);
            default:
                break;
            }
        }
    }
    return QProxyStyle::subControlRect(control, option, part, widget);
}

QRect Style::subElementRect(SubElement element, const QStyleOption *option,
                            const QWidget *widget) const
{
    if (element == SE_ProgressBarGroove || element == SE_ProgressBarContents
        || element == SE_ProgressBarLabel) {
        const auto *bar = qstyleoption_cast<const QStyleOptionProgressBar *>(option);
        if (bar && (bar->state & State_Horizontal)) {
            const bool hasText = bar->textVisible && !bar->text.isEmpty();
            const int width = hasText ? bar->fontMetrics.horizontalAdvance(QStringLiteral("100%")) + 10
                                      : 0;
            const QRect rect = option->rect;
            const QRect label(rect.right() - width + 1, rect.y(), width, rect.height());
            const QRect track(rect.x(), rect.y(), rect.width() - width, rect.height());
            return visualRect(option->direction, rect,
                              element == SE_ProgressBarLabel ? label : track);
        }
    }
    if (element == SE_LineEditContents) {
        const auto *frame = qstyleoption_cast<const QStyleOptionFrame *>(option);
        if (frame && frame->lineWidth > 0)
            return option->rect.adjusted(m_look.size("field-padding") - 3, 2, 3 - m_look.size("field-padding"), -2);
    }
    return QProxyStyle::subElementRect(element, option, widget);
}

QSize Style::sizeFromContents(ContentsType type, const QStyleOption *option, const QSize &size,
                              const QWidget *widget) const
{
    QSize result = QProxyStyle::sizeFromContents(type, option, size, widget);
    switch (type) {
    case CT_PushButton: {
        const auto *button = qstyleoption_cast<const QStyleOptionButton *>(option);
        if (button && !button->text.isEmpty())
            result.setWidth(qMax(size.width() + 2 * m_look.size("control-padding"), 72));
        result.setHeight(qMax(size.height() + 4, m_look.size("control-size")));
        return result;
    }
    case CT_LineEdit:
        result.setHeight(qMax(size.height() + 2, m_look.size("control-size")));
        return result;
    case CT_ComboBox:
        return {size.width() + 42, qMax(size.height() + 4, m_look.size("control-size"))};
    case CT_SpinBox:
        // Its size is that of the field in it, which already has space around it.
        return {size.width() + 24, qMax(option->fontMetrics.height() + 4, m_look.size("control-size"))};
    case CT_MenuItem: {
        const auto *item = qstyleoption_cast<const QStyleOptionMenuItem *>(option);
        if (!item)
            return result;
        if (item->menuItemType == QStyleOptionMenuItem::Separator)
            return {result.width(), item->text.isEmpty() ? 1 + 2 * m_look.size("menu-padding") : m_look.size("item-size")};
        const QFontMetrics metrics(item->font);
        const QStringList parts = item->text.split(QLatin1Char('\t'));
        int width = metrics.size(Qt::TextShowMnemonic, parts.value(0)).width()
            + 2 * (m_look.size("item-padding") + m_look.size("menu-padding"));
        if (parts.size() > 1)
            width += metrics.horizontalAdvance(parts.value(1)) + 32;
        else if (item->menuItemType == QStyleOptionMenuItem::SubMenu)
            width += 32;
        width += item->menuHasCheckableItems ? 12 + m_look.size("group-padding") : 0;
        width += item->maxIconWidth > 0 ? 16 + m_look.size("group-padding") : 0;
        return {qMax(width, 132), qMax(m_look.size("item-size"), metrics.height() + 8)};
    }
    case CT_MenuBarItem:
        return {size.width() + 16, qMax(size.height() + 6, 26)};
    case CT_TabBarTab:
        return {result.width() + 8, qMax(result.height(), m_look.size("control-size"))};
    case CT_ItemViewItem:
        result.setHeight(result.height() + 4);
        return result;
    default:
        return result;
    }
}

int Style::pixelMetric(PixelMetric metric, const QStyleOption *option, const QWidget *widget) const
{
    switch (metric) {
    case PM_LayoutHorizontalSpacing:
    case PM_LayoutVerticalSpacing:
    case PM_CheckBoxLabelSpacing:
    case PM_RadioButtonLabelSpacing:
        return m_look.size("group-padding");
    case PM_IndicatorWidth:
    case PM_IndicatorHeight:
    case PM_ExclusiveIndicatorWidth:
    case PM_ExclusiveIndicatorHeight:
        // Rows of lists are lower.
        return qobject_cast<const QAbstractItemView *>(widget) ? 16 : m_look.size("check-size");
    case PM_SliderThickness:
    case PM_SliderControlThickness:
        return 20;
    case PM_SliderLength:
        return KNOB;
    case PM_ScrollBarExtent:
        return 12;
    case PM_ScrollBarSliderMin:
        return 28;
    case PM_ButtonShiftHorizontal:
    case PM_ButtonShiftVertical:
    case PM_MenuPanelWidth:
    case PM_MenuHMargin:
    case PM_TabBarBaseHeight:
    case PM_TabBarBaseOverlap:
    case PM_TabBarTabShiftVertical:
        return 0;
    case PM_MenuVMargin:
        return 5;
    case PM_SubMenuOverlap:
        return -2;
    case PM_SplitterWidth:
        return 5;
    case PM_SmallIconSize:
    case PM_ButtonIconSize:
        return 16;
    default:
        return QProxyStyle::pixelMetric(metric, option, widget);
    }
}

int Style::styleHint(StyleHint hint, const QStyleOption *option, const QWidget *widget,
                     QStyleHintReturn *data) const
{
    switch (hint) {
    case SH_ComboBox_Popup: {
        // A menu, with the chosen one where the box is
        const auto *box = qstyleoption_cast<const QStyleOptionComboBox *>(option);
        return !box || !box->editable;
    }
    case SH_ComboBox_PopupFrameStyle: {
        const auto *box = qobject_cast<const QComboBox *>(widget);
        return box && box->isEditable() ? QFrame::StyledPanel | QFrame::Plain : QFrame::NoFrame;
    }
    case SH_EtchDisabledText:
    case SH_DitherDisabledText:
    case SH_UnderlineShortcut:
    case SH_ScrollBar_Transient:
        return 0;
    case SH_Slider_AbsoluteSetButtons:
        // It goes to where one clicks.
        return Qt::LeftButton;
    case SH_Menu_SubMenuPopupDelay:
        return 150;
    case SH_Menu_MouseTracking:
    case SH_MenuBar_MouseTracking:
    case SH_ItemView_ShowDecorationSelected:
        return 1;
    default:
        return QProxyStyle::styleHint(hint, option, widget, data);
    }
}

class StylePlugin : public QStylePlugin {
    Q_OBJECT
    Q_PLUGIN_METADATA(IID QStyleFactoryInterface_iid FILE "style.json")

public:
    QStyle *create(const QString &key) override
    {
        return key.compare(QLatin1String("byo"), Qt::CaseInsensitive) == 0 ? new Style : nullptr;
    }
};

#include "style.moc"
