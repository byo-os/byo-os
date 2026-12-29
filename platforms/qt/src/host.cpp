#include <QGuiApplication>
#include <QQmlApplicationEngine>
#include <QQmlContext>
#include "../../native/byo.h"

class Host final : public QObject {
    Q_OBJECT
    ByoApp *context;
public:
    explicit Host(ByoApp *context) : context(context) {}
    Q_INVOKABLE uint backDrag(double width, double dx, double dy) const {
        return byo_native_drag(width, dx, dy);
    }
    Q_INVOKABLE QString control(uint handle, uint action, const QString &value) {
        const auto bytes = value.toUtf8();
        const auto json = byo_native_control(context, handle, action, bytes.constData(), bytes.size());
        if (!json) {
            QCoreApplication::exit(1);
            return {};
        }
        return QString::fromUtf8(json);
    }
};

extern "C" int byo_qt_run(ByoApp *context, const char *source, bool fullscreen) {
    const auto first = byo_native_batch(context);
    if (!first) return 1;
    int argc = 1;
    char program[] = "byo";
    char *argv[] = {program, nullptr};
    QGuiApplication app(argc, argv);
    Host host(context);
    QQmlApplicationEngine engine;
    auto *root = engine.rootContext();
    root->setContextProperty("byoHost", &host);
    root->setContextProperty("initialBatch", QString::fromUtf8(first));
    root->setContextProperty("fullscreenMode", fullscreen);
    root->setContextProperty("reducedMotion", qEnvironmentVariableIntValue("BYO_REDUCED_MOTION") != 0);
    engine.loadData(QByteArray(source), QUrl("qrc:/ByoHost.qml"));
    if (engine.rootObjects().isEmpty()) return 1;
    return app.exec();
}

#include "host.moc"
