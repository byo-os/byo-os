#include <QGuiApplication>
#include <QQmlApplicationEngine>
#include <QQmlContext>
#include <cstdint>

// The returned JSON belongs to Rust until the next call. Copy it immediately.
using Dispatch = const char *(*)(void *, uint32_t, uint32_t, const char *, size_t);

using Drag = uint32_t (*)(double, double, double);

class Host final : public QObject {
    Q_OBJECT
    void *context;
    Dispatch dispatch;
    Drag drag;
public:
    Host(void *context, Dispatch dispatch, Drag drag)
        : context(context), dispatch(dispatch), drag(drag) {}
    Q_INVOKABLE uint backDrag(double width, double dx, double dy) const {
        return drag(width, dx, dy);
    }
    Q_INVOKABLE QString control(uint handle, uint action, const QString &value) {
        const auto bytes = value.toUtf8();
        const auto json = dispatch(context, handle, action, bytes.constData(), bytes.size());
        if (!json) {
            QCoreApplication::exit(1);
            return {};
        }
        return QString::fromUtf8(json);
    }
};

extern "C" int byo_qt_run(void *context, Dispatch dispatch, Drag drag, const char *source,
                          const char *first, bool fullscreen) {
    int argc = 1;
    char program[] = "byo";
    char *argv[] = {program, nullptr};
    QGuiApplication app(argc, argv);
    Host host(context, dispatch, drag);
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
