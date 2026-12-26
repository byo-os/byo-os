#pragma once

#include <QEventLoop>
#include <QUrl>
#include <QVariantMap>
#include <qpa/qplatformdialoghelper.h>

/// File dialogs like everywhere else, which the portal has.
class FileDialog : public QPlatformFileDialogHelper {
    Q_OBJECT

public:
    static bool isThere();

    ~FileDialog() override;
    void exec() override;
    bool show(Qt::WindowFlags flags, Qt::WindowModality modality, QWindow *parent) override;
    void hide() override;
    bool defaultNameFilterDisables() const override { return false; }
    void setDirectory(const QUrl &directory) override { m_directory = directory; }
    QUrl directory() const override { return m_directory; }
    void selectFile(const QUrl &file) override;
    QList<QUrl> selectedFiles() const override { return m_selected; }
    void setFilter() override {}
    void selectNameFilter(const QString &filter) override { m_filter = filter; }
    QString selectedNameFilter() const override { return m_filter; }

private Q_SLOTS:
    void answered(uint response, const QVariantMap &results);

private:
    void forget();

    QUrl m_directory;
    QList<QUrl> m_selected;
    QString m_filter;
    // The request that is waiting for an answer
    QString m_request;
    QEventLoop m_loop;
};
