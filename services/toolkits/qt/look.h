// What byo-toolkits has written down: colors by the names that everything in BYO/OS uses.
#pragma once

#include <QColor>
#include <QFileSystemWatcher>
#include <QFont>
#include <QHash>
#include <QIcon>
#include <QObject>
#include <QPalette>

class Look : public QObject {
    Q_OBJECT

public:
    explicit Look(QObject *parent = nullptr);

    QColor color(const char *name) const;
    QString text(const char *name, const QString &otherwise = {}) const;
    void read();
    // Sizes in pixels, such as "control-radius"
    int size(const char *name) const;
    bool isDark() const { return text("color-scheme") != QLatin1String("light"); }
    QPalette palette() const;

Q_SIGNALS:
    void changed();

private:
    void watch();

    QString m_path;
    QHash<QString, QString> m_values;
    QFileSystemWatcher *m_watcher = nullptr;
};
