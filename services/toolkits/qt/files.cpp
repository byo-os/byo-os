#include "files.h"

#include "shell.h"

#include <QDBusArgument>
#include <QDBusConnection>
#include <QDBusConnectionInterface>
#include <QDBusMessage>
#include <QDBusMetaType>
#include <QDBusObjectPath>
#include <QDBusReply>
#include <QFile>

// As the portal has them: patterns are 0, and MIME types 1.
struct Rule {
    uint kind = 0;
    QString text;
};
struct Filter {
    QString name;
    QList<Rule> rules;
};
Q_DECLARE_METATYPE(Rule)
Q_DECLARE_METATYPE(QList<Rule>)
Q_DECLARE_METATYPE(Filter)
Q_DECLARE_METATYPE(QList<Filter>)

QDBusArgument &operator<<(QDBusArgument &out, const Rule &rule)
{
    out.beginStructure();
    out << rule.kind << rule.text;
    out.endStructure();
    return out;
}
const QDBusArgument &operator>>(const QDBusArgument &in, Rule &rule)
{
    in.beginStructure();
    in >> rule.kind >> rule.text;
    in.endStructure();
    return in;
}
QDBusArgument &operator<<(QDBusArgument &out, const Filter &filter)
{
    out.beginStructure();
    out << filter.name << filter.rules;
    out.endStructure();
    return out;
}
const QDBusArgument &operator>>(const QDBusArgument &in, Filter &filter)
{
    in.beginStructure();
    in >> filter.name >> filter.rules;
    in.endStructure();
    return in;
}

static const QString SERVICE = QStringLiteral("org.freedesktop.portal.Desktop");
static const QString PATH = QStringLiteral("/org/freedesktop/portal/desktop");
static const QString REQUEST = QStringLiteral("org.freedesktop.portal.Request");

bool FileDialog::isThere()
{
    // Others than ours may look like nothing here, and Qt has its own.
    static const bool result = [] {
        auto *bus = QDBusConnection::sessionBus().interface();
        const auto ours = QStringLiteral("org.freedesktop.impl.portal.desktop.byo");
        return bus && bus->isServiceRegistered(ours);
    }();
    return result;
}

FileDialog::~FileDialog()
{
    hide();
}

void FileDialog::selectFile(const QUrl &file)
{
    m_selected = {file};
}

static QByteArray pathOf(const QUrl &url)
{
    // It ends with a zero.
    return QFile::encodeName(url.toLocalFile()) + '\0';
}

bool FileDialog::show(Qt::WindowFlags, Qt::WindowModality modality, QWindow *parent)
{
    qDBusRegisterMetaType<Rule>();
    qDBusRegisterMetaType<QList<Rule>>();
    qDBusRegisterMetaType<Filter>();
    qDBusRegisterMetaType<QList<Filter>>();
    hide();

    const auto &wanted = options();
    const bool isSaving = wanted->acceptMode() == QFileDialogOptions::AcceptSave;
    static int count = 0;
    const QString token = QStringLiteral("byo%1").arg(++count);
    QVariantMap props{{QStringLiteral("handle_token"), token},
                      {QStringLiteral("modal"), modality != Qt::NonModal}};
    if (wanted->isLabelExplicitlySet(QFileDialogOptions::Accept)) {
        QString label = wanted->labelText(QFileDialogOptions::Accept);
        // A key is marked with another character there.
        props[QStringLiteral("accept_label")] = label.replace(QLatin1Char('&'), QLatin1Char('_'));
    }
    const auto mode = wanted->fileMode();
    if (mode == QFileDialogOptions::ExistingFiles)
        props[QStringLiteral("multiple")] = true;
    if (mode == QFileDialogOptions::Directory || mode == QFileDialogOptions::DirectoryOnly)
        props[QStringLiteral("directory")] = true;

    QUrl folder = m_directory.isEmpty() ? wanted->initialDirectory() : m_directory;
    const auto files = m_selected.isEmpty() ? wanted->initiallySelectedFiles() : m_selected;
    if (isSaving && !files.isEmpty() && !files.first().fileName().isEmpty())
        props[QStringLiteral("current_name")] = files.first().fileName();
    if (folder.isEmpty() && !files.isEmpty())
        folder = files.first().adjusted(QUrl::RemoveFilename);
    if (folder.isLocalFile())
        props[QStringLiteral("current_folder")] = pathOf(folder);

    QList<Filter> filters;
    const QString first = m_filter.isEmpty() ? wanted->initiallySelectedNameFilter() : m_filter;
    const auto add = [&](const QString &name, uint kind, const QStringList &texts) {
        Filter filter{name, {}};
        for (const QString &text : texts)
            filter.rules.append(Rule{kind, text});
        filters.append(filter);
        if (name == first)
            props[QStringLiteral("current_filter")] = QVariant::fromValue(filter);
    };
    const auto types = wanted->mimeTypeFilters();
    const auto names = wanted->nameFilters();
    if (!names.isEmpty()) {
        for (const QString &name : names)
            add(name, 0, cleanFilterList(name));
    } else {
        for (const QString &type : types)
            add(type, 1, {type});
    }
    if (!filters.isEmpty())
        props[QStringLiteral("filters")] = QVariant::fromValue(filters);

    auto bus = QDBusConnection::sessionBus();
    // It could be answered before we know that it was asked, so its name is known before.
    QString sender = bus.baseService().mid(1);
    sender.replace(QLatin1Char('.'), QLatin1Char('_'));
    m_request = PATH + QStringLiteral("/request/") + sender + QLatin1Char('/') + token;
    bus.connect(SERVICE, m_request, REQUEST, QStringLiteral("Response"), this,
                SLOT(answered(uint, QVariantMap)));
    auto call = QDBusMessage::createMethodCall(
        SERVICE, PATH, QStringLiteral("org.freedesktop.portal.FileChooser"),
        isSaving ? QStringLiteral("SaveFile") : QStringLiteral("OpenFile"));
    const QString title = wanted->windowTitle();
    call << Shell::nameFor(parent) << title << props;
    const QDBusReply<QDBusObjectPath> reply = bus.call(call);
    if (!reply.isValid()) {
        // Then Qt shows its own.
        qWarning("There is no file dialog: %s", qPrintable(reply.error().message()));
        forget();
        return false;
    }
    m_selected.clear();
    return true;
}

void FileDialog::exec()
{
    if (!m_request.isEmpty())
        m_loop.exec(QEventLoop::DialogExec);
}

void FileDialog::hide()
{
    if (m_request.isEmpty())
        return;
    const auto close =
        QDBusMessage::createMethodCall(SERVICE, m_request, REQUEST, QStringLiteral("Close"));
    QDBusConnection::sessionBus().call(close, QDBus::NoBlock);
    forget();
    m_loop.quit();
}

void FileDialog::forget()
{
    QDBusConnection::sessionBus().disconnect(SERVICE, m_request, REQUEST,
                                             QStringLiteral("Response"), this,
                                             SLOT(answered(uint, QVariantMap)));
    m_request.clear();
}

void FileDialog::answered(uint response, const QVariantMap &results)
{
    forget();
    if (response == 0) {
        const auto uris = results.value(QStringLiteral("uris")).toStringList();
        for (const QString &uri : uris)
            m_selected.append(QUrl(uri));
        const QVariant filter = results.value(QStringLiteral("current_filter"));
        if (filter.isValid())
            m_filter = qdbus_cast<Filter>(filter).name;
        if (!m_selected.isEmpty())
            m_directory = m_selected.first().adjusted(QUrl::RemoveFilename);
        Q_EMIT accept();
    } else {
        Q_EMIT reject();
    }
    m_loop.quit();
}
