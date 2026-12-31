// A host for Linux with Qt: a compositor whose windows, widgets and pictures are those of Qt. See `README.md`.

#include "access.h"
#include "host.h"

#include <QApplication>
#include <QIcon>

#include <csignal>

int main(int argc, char **argv)
{
    // If the orchestrator ends first, the engine says so. This would end us before.
    std::signal(SIGPIPE, SIG_IGN);
    // Sizes such as 1.25 are used as they are, not as 1 or 2.
    QGuiApplication::setHighDpiScaleFactorRoundingPolicy(Qt::HighDpiScaleFactorRoundingPolicy::PassThrough);
    QApplication app(argc, argv);
    // Windows come and go with their objects.
    QApplication::setQuitOnLastWindowClosed(false);
    // Outside of KDE, not every theme has all icons.
    if (QIcon::fallbackThemeName().isEmpty())
        QIcon::setFallbackThemeName(QStringLiteral("breeze"));
    installAccess();
    Host host;
    if (!host.isValid())
        return 1;
    return QApplication::exec();
}
