#include "look.h"

#include <QFile>
#include <QFileInfo>
#include <QStandardPaths>
#include <QTimer>

// If the file isn't there, which is the case outside of BYO/OS
static const char *const defaults[][2] = {
    {"surface", "#18181b"},      {"raised", "#27272a"},
    {"field", "#18181b"},        {"control", "#3f3f46"},
    {"control-hover", "#52525b"}, {"control-pressed", "#27272a"},
    {"hover", "#27272a"},        {"line", "#3f3f46"},
    {"line-faint", "#27272a"},   {"line-strong", "#71717a"},
    {"fg", "#f4f4f5"},           {"fg-muted", "#a1a1aa"},
    {"fg-faint", "#71717a"},     {"accent", "#3b82f6"},
    {"accent-hover", "#629bf8"}, {"accent-pressed", "#326fd1"},
    {"on-accent", "#ffffff"},    {"selected", "#3b82f680"},
    {"highlight", "#52525b99"},  {"on-field", "#f4f4f5"},
    {"tooltip", "#27272a"},      {"on-tooltip", "#f4f4f5"},
    {"selected-inactive", "#71717a4d"},
    {"control-line", "#4e4e54"},  {"control-hover-line", "#5f5f67"},
    {"accent-line", "#4a8bf6"},   {"accent-hover-line", "#6ea2f8"},
    {"control-radius", "6"},     {"check-radius", "4"},
    {"item-radius", "6"},        {"menu-radius", "12"},
    {"card-radius", "12"},       {"control-size", "24"},
    {"check-size", "16"},        {"item-size", "28"},
    {"track-size", "8"},         {"control-padding", "12"},
    {"field-padding", "8"},     {"item-padding", "8"},
    {"menu-padding", "4"},       {"group-padding", "8"},
};

Look::Look(QObject *parent) : QObject(parent)
{
    m_path = qEnvironmentVariable("BYO_LOOK");
    if (m_path.isEmpty()) {
        m_path = QStandardPaths::writableLocation(QStandardPaths::RuntimeLocation)
            + QLatin1String("/byo-os/look.conf");
    }
    read();
    // The platform theme is made before there are events, which watching files needs.
    QMetaObject::invokeMethod(this, &Look::watch, Qt::QueuedConnection);
}

void Look::watch()
{
    m_watcher = new QFileSystemWatcher(this);
    // The file is replaced whenever it changes, so watch where it is.
    const QString folder = QFileInfo(m_path).absolutePath();
    if (QFileInfo(folder).isDir())
        m_watcher->addPath(folder);
    connect(m_watcher, &QFileSystemWatcher::directoryChanged, this, [this] {
        const auto old = m_values;
        read();
        if (m_values != old)
            Q_EMIT changed();
    });
}

void Look::read()
{
    QFile file(m_path);
    if (!file.open(QIODevice::ReadOnly | QIODevice::Text))
        return;
    QHash<QString, QString> values;
    const QStringList lines = QString::fromUtf8(file.readAll()).split(QLatin1Char('\n'));
    for (const QString &line : lines) {
        const int at = line.indexOf(QLatin1Char('='));
        if (at > 0)
            values.insert(line.left(at), line.mid(at + 1));
    }
    if (!values.isEmpty())
        m_values = values;
}

QString Look::text(const char *name, const QString &otherwise) const
{
    return m_values.value(QLatin1String(name), otherwise);
}

static QString byDefault(const char *name)
{
    for (const auto &one : defaults) {
        if (qstrcmp(one[0], name) == 0)
            return QLatin1String(one[1]);
    }
    return {};
}

int Look::size(const char *name) const
{
    return qRound(text(name, byDefault(name)).toDouble());
}

QColor Look::color(const char *name) const
{
    QString value = text(name, byDefault(name));
    // Qt has the alpha in front.
    if (value.size() == 9)
        value = QLatin1Char('#') + value.mid(7) + value.mid(1, 6);
    return QColor(value);
}

QPalette Look::palette() const
{
    QPalette p(color("control"), color("surface"));
    const auto all = [&p](QPalette::ColorRole role, const QColor &color) {
        p.setColor(QPalette::All, role, color);
    };
    const QColor surface = color("surface"), fg = color("fg");
    all(QPalette::Window, surface);
    all(QPalette::WindowText, fg);
    all(QPalette::Base, color("field"));
    all(QPalette::Text, color("on-field"));
    all(QPalette::Button, color("control"));
    all(QPalette::ButtonText, fg);
    all(QPalette::BrightText, Qt::white);
    all(QPalette::ToolTipBase, color("tooltip"));
    all(QPalette::ToolTipText, color("on-tooltip"));
    all(QPalette::PlaceholderText, color("fg-faint"));
    all(QPalette::Link, color("accent"));
    all(QPalette::LinkVisited, color("accent"));
    all(QPalette::Light, color("control-hover"));
    all(QPalette::Midlight, color("control"));
    all(QPalette::Mid, color("line"));
    all(QPalette::Dark, color("line-strong"));
    all(QPalette::Shadow, QColor(0, 0, 0, 80));
    // Many apps draw it over what is there, without looking at how transparent it is.
    const QColor over = color("selected");
    const QColor field = color("field");
    const auto mix = [&](int a, int b) { return int(b + (a - b) * over.alphaF()); };
    const auto shade = [&](int a, int b) { return int(b + (a - b) * 0.035); };
    all(QPalette::AlternateBase,
        QColor(shade(fg.red(), field.red()), shade(fg.green(), field.green()),
               shade(fg.blue(), field.blue())));
    all(QPalette::Highlight, QColor(mix(over.red(), field.red()), mix(over.green(), field.green()),
                                    mix(over.blue(), field.blue())));
    all(QPalette::HighlightedText, color("on-field"));
    for (const auto role : {QPalette::WindowText, QPalette::Text, QPalette::ButtonText,
                            QPalette::HighlightedText})
        p.setColor(QPalette::Disabled, role, color("fg-faint"));
    return p;
}
