// The dialogs of the platform for colors and fonts. See “Dialogs” in `platforms/WIDGETS.md`.
#include "dialogs.h"

#include "host.h"
#include "scene.h"

#include <QApplication>
#include <QColorDialog>
#include <QFontDatabase>
#include <QFontDialog>
#include <QMouseEvent>
#include <QSignalBlocker>

namespace {

const QString MONOSPACE = QStringLiteral("monospace");

/// `#rrggbb` or `#rrggbbaa`, which Qt has the other way around
QColor colorOf(const QString &text)
{
    if (text.size() != 9)
        return QColor(text);
    QColor color(text.left(7));
    bool isNumber = false;
    color.setAlpha(text.mid(7).toInt(&isNumber, 16));
    return isNumber ? color : QColor();
}

QString hexOf(const QColor &color)
{
    const QString hex = color.name(QColor::HexRgb);
    return color.alpha() == 255 ? hex : hex + QStringLiteral("%1").arg(color.alpha(), 2, 16, QLatin1Char('0'));
}

/// The fonts of the system have no names of their own here.
QString familyOf(const QString &said)
{
    if (said.isEmpty())
        return QApplication::font().family();
    return said == MONOSPACE ? QFontDatabase::systemFont(QFontDatabase::FixedFont).family() : said;
}

QFont fontOf(const Props &props)
{
    const auto number = [&](const char *name, double usual) {
        bool isNumber = false;
        const double number = props.value(QLatin1String(name)).toDouble(&isNumber);
        return isNumber && number > 0 ? number : usual;
    };
    QFont font(familyOf(props.value(QStringLiteral("family"))));
    font.setPointSizeF(number("size", 14));
    font.setWeight(QFont::Weight(qBound(1, qRound(number("weight", QFont::Normal)), 1000)));
    font.setItalic(is(props, "italic"));
    if (props.contains(QStringLiteral("stretch")))
        font.setStretch(qBound(1, qRound(number("stretch", QFont::Unstretched)), 4000));
    return font;
}

Props propsOf(const QFont &font, const Props &said)
{
    QString family = font.family();
    // It may be the one without a name, of which only the size is another one now.
    for (const QString &name : {said.value(QStringLiteral("family")), QString(), MONOSPACE}) {
        if (familyOf(name) == family) {
            family = name;
            break;
        }
    }
    Props props{{QStringLiteral("family"), family},
                {QStringLiteral("size"), QString::number(font.pointSizeF())},
                {QStringLiteral("weight"), QString::number(int(font.weight()))}};
    if (font.italic())
        props.insert(QStringLiteral("italic"), QStringLiteral("true"));
    if (font.stretch() != QFont::AnyStretch && font.stretch() != QFont::Unstretched)
        props.insert(QStringLiteral("stretch"), QString::number(font.stretch()));
    return props;
}

Props chosenIn(const QDialog &dialog, const Props &said)
{
    if (const auto *colors = qobject_cast<const QColorDialog *>(&dialog)) {
        const bool isOver = dialog.result() == QDialog::Accepted;
        return {{QStringLiteral("value"), hexOf(isOver ? colors->selectedColor() : colors->currentColor())}};
    }
    const auto &fonts = static_cast<const QFontDialog &>(dialog);
    return propsOf(dialog.result() == QDialog::Accepted ? fonts.selectedFont() : fonts.currentFont(), said);
}

} // namespace

bool Dialogs::isPicker(const Dialog &says)
{
    return says.kind == QLatin1String("color") || says.kind == QLatin1String("font");
}

void Dialogs::makePicker(Shown &shown, QWidget *in)
{
    const NodeId id = shown.says.id;
    const Props &props = shown.says.props;
    // One that stays open needs no buttons, as what someone chooses counts at once.
    const bool isPanel = is(props, "modeless");
    if (shown.says.kind == QLatin1String("color")) {
        auto *dialog = new QColorDialog(in);
        shown.dialog = dialog;
        dialog->setOption(QColorDialog::ShowAlphaChannel, is(props, "alpha"));
        dialog->setOption(QColorDialog::NoButtons, isPanel);
        if (isPanel)
            connect(dialog, &QColorDialog::currentColorChanged, this, [this, id] { picks(id); });
    } else {
        auto *dialog = new QFontDialog(in);
        shown.dialog = dialog;
        dialog->setOption(QFontDialog::MonospacedFonts, is(props, "only-monospaced"));
        dialog->setOption(QFontDialog::NoButtons, isPanel);
        if (isPanel)
            connect(dialog, &QFontDialog::currentFontChanged, this, [this, id] { picks(id); });
    }
    connect(shown.dialog, &QDialog::finished, this, [this, id](int result) {
        const auto it = m_all.find(id);
        if (it == m_all.end())
            return;
        if (result != QDialog::Accepted)
            return leave(id);
        const Props chosen = chosenIn(*it->second.dialog, it->second.says.props);
        remove(id);
        m_host.say(id, QStringLiteral("select"), chosen, false);
    });
    fillPicker(shown, {});
}

void Dialogs::fillPicker(Shown &shown, const Props &before)
{
    const Props &props = shown.says.props;
    QDialog *dialog = shown.dialog;
    dialog->setWindowTitle(props.value(QStringLiteral("title")));
    // What is chosen there stays, unless the app says something else.
    const QSignalBlocker blocker(dialog);
    if (auto *colors = qobject_cast<QColorDialog *>(dialog)) {
        const QString value = props.value(QStringLiteral("value"));
        if (value != before.value(QStringLiteral("value")) && value != hexOf(colors->currentColor()))
            colors->setCurrentColor(colorOf(value));
        return;
    }
    auto *fonts = static_cast<QFontDialog *>(dialog);
    const QFont font = fontOf(props);
    if ((before.isEmpty() || font != fontOf(before)) && font != fonts->currentFont())
        fonts->setCurrentFont(font);
}

void Dialogs::picks(NodeId id)
{
    // Until the button is up, it is only on its way.
    const bool isHeld = QGuiApplication::mouseButtons() != Qt::NoButton;
    if (isHeld && !m_picking)
        qApp->installEventFilter(this);
    m_picking = isHeld ? id : 0;
    tellPicked(id, !isHeld);
}

void Dialogs::tellPicked(NodeId id, bool isDone)
{
    const auto it = m_all.find(id);
    if (it != m_all.end() && it->second.dialog)
        m_host.say(id, isDone ? QStringLiteral("change") : QStringLiteral("input"),
                   chosenIn(*it->second.dialog, it->second.says.props), false);
}

void Dialogs::pointerIsUp()
{
    qApp->removeEventFilter(this);
    // The dialog gets this only after us, and can still choose something else then.
    const NodeId id = std::exchange(m_picking, 0);
    if (id)
        QMetaObject::invokeMethod(this, [this, id] { tellPicked(id, true); }, Qt::QueuedConnection);
}
