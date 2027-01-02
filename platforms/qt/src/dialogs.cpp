#include "dialogs.h"

#include "host.h"
#include "window.h"

#include <QApplication>
#include <QCheckBox>
#include <QDialogButtonBox>
#include <QDir>
#include <QFileDialog>
#include <QFileInfo>
#include <QGridLayout>
#include <QIcon>
#include <QKeyEvent>
#include <QLabel>
#include <QLineEdit>
#include <QMessageBox>
#include <QPushButton>
#include <QStyle>

#include <algorithm>
#include <type_traits>
#include <utility>

namespace {

/// A question with a field, which a `QMessageBox` has no place for. Everything else is where it would be there.
struct FieldBox : QDialog {
    FieldBox(QWidget *in, QCheckBox *check)
        : QDialog(in)
    {
        auto *grid = new QGridLayout(this);
        grid->setColumnStretch(1, 1);
        // It gets as large as what is in it, also if that changes.
        grid->setSizeConstraint(QLayout::SetFixedSize);
        grid->addWidget(icon, 0, 0, 4, 1, Qt::AlignTop);
        int row = 0;
        for (QLabel *label : {title, text}) {
            label->setTextFormat(Qt::PlainText);
            label->setWordWrap(true);
            grid->addWidget(label, row++, 1);
        }
        field->setMinimumWidth(40 * fontMetrics().averageCharWidth());
        grid->addWidget(field, row++, 1);
        if (check)
            grid->addWidget(check, row, 1);
        grid->addWidget(buttons, 4, 0, 1, 2);
        field->setFocus();
    }

    // The layout gives all of them to the dialog.
    QLabel *const icon = new QLabel;
    QLabel *const title = new QLabel;
    QLabel *const text = new QLabel;
    QLineEdit *const field = new QLineEdit;
    QDialogButtonBox *const buttons = new QDialogButtonBox;
};

/// One of the kinds of files to choose from
struct Filter {
    QString name;
    QStringList patterns;

    /// How Qt wants it
    QString line() const
    {
        return name + QLatin1String(" (") + (patterns.isEmpty() ? QStringLiteral("*") : patterns.join(QLatin1Char(' ')))
            + QLatin1Char(')');
    }
};

/// The same as in `services/files/src/dialog.rs`: `Notes:*.md *.txt;All files:*`
std::vector<Filter> filtersOf(const Props &props)
{
    std::vector<Filter> all;
    const QStringList each = props.value(QStringLiteral("filters")).split(QLatin1Char(';'));
    for (const QString &one : each) {
        const qsizetype at = one.indexOf(QLatin1Char(':'));
        if (at < 0)
            continue;
        QString patterns = one.mid(at + 1);
        patterns.replace(QLatin1Char(','), QLatin1Char(' '));
        all.push_back({one.left(at).trimmed(), patterns.split(QLatin1Char(' '), Qt::SkipEmptyParts)});
    }
    return all;
}

/// The one with this name or line, or else the first one, or null if there are none
const Filter *filterOf(const std::vector<Filter> &all, const QString &name)
{
    const auto it = std::find_if(all.begin(), all.end(), [&](const Filter &f) { return f.name == name || f.line() == name; });
    if (it != all.end())
        return &*it;
    return all.empty() ? nullptr : &all.front();
}

/// With an ending of the filter, if it has none of them
QString withEnding(const QString &path, const Filter *filter)
{
    if (!filter || filter->patterns.isEmpty() || QDir::match(filter->patterns, QFileInfo(path).fileName()))
        return path;
    for (const QString &pattern : filter->patterns) {
        const QString ending = pattern.mid(1);
        const auto isWild = [](QChar c) { return QStringLiteral("*?[").contains(c); };
        if (pattern.startsWith(QLatin1String("*.")) && std::none_of(ending.begin(), ending.end(), isWild))
            return path + ending;
    }
    return path;
}

/// Where the style of the platform has it
int roleOf(const MenuItem &item, bool isAlone)
{
    if (is(item.props, "danger"))
        return QDialogButtonBox::DestructiveRole;
    if (is(item.props, "cancel") && !isAlone)
        return QDialogButtonBox::RejectRole;
    return is(item.props, "default") || isAlone ? QDialogButtonBox::AcceptRole : QDialogButtonBox::ActionRole;
}

/// What can't be changed later is the same in both.
bool hasSameParts(const Dialog &a, const Dialog &b)
{
    const auto isSame = [&](const MenuItem &x, const MenuItem &y) {
        return x.id == y.id && roleOf(x, a.items.size() == 1) == roleOf(y, b.items.size() == 1)
            && is(x.props, "default") == is(y.props, "default");
    };
    const auto check = [](const Dialog &d) { return d.props.value(QStringLiteral("check")).isEmpty(); };
    const auto hasSame = [&](const char *flag) { return is(a.props, flag) == is(b.props, flag); };
    return a.kind == b.kind && check(a) == check(b) && hasSame("modeless") && hasSame("alpha") && hasSame("only-monospaced")
        && a.props.contains(QStringLiteral("field")) == b.props.contains(QStringLiteral("field"))
        && std::equal(a.items.begin(), a.items.end(), b.items.begin(), b.items.end(), isSame);
}

/// What the app wants if the theme has it, or else what the platform has for such a question
QIcon pictureOf(const Dialog &says, const QStyle &style)
{
    if (const QIcon icon = iconOf(says.props.value(QStringLiteral("icon"))); !icon.isNull())
        return icon;
    const auto isDanger = [](const MenuItem &item) { return is(item.props, "danger"); };
    if (std::any_of(says.items.begin(), says.items.end(), isDanger))
        return style.standardIcon(QStyle::SP_MessageBoxWarning);
    return style.standardIcon(says.items.size() > 1 ? QStyle::SP_MessageBoxQuestion : QStyle::SP_MessageBoxInformation);
}

void open(QDialog &dialog, Window *window, bool isModal)
{
    if (!window || !isModal) {
        dialog.show();
        return;
    }
    // If a button is down, the window doesn't hear that it is up.
    window->losesInput();
    // This doesn't wait for an answer, unlike `exec`.
    dialog.open();
}

void dispose(QDialog *dialog, QObject *listener)
{
    if (!dialog)
        return;
    QObject::disconnect(dialog, nullptr, listener, nullptr);
    dialog->removeEventFilter(listener);
    dialog->hide();
    // It can be in the middle of something, and its window can be gone before that ends.
    dialog->setParent(nullptr);
    // The one for files of Qt itself shows errors in a loop of its own, and still needs to be there after that.
    const QList<QMessageBox *> inner = dialog->findChildren<QMessageBox *>();
    for (QMessageBox *each : inner) {
        if (each->isVisible()) {
            QObject::connect(each, &QObject::destroyed, dialog, &QObject::deleteLater);
            each->reject();
            return;
        }
    }
    dialog->deleteLater();
}

} // namespace

Dialogs::~Dialogs()
{
    for (const auto &[id, shown] : m_all)
        delete shown.dialog.data();
}

void Dialogs::apply(const std::vector<Dialog> &changed, const std::vector<NodeId> &gone)
{
    for (const NodeId id : gone)
        remove(id);
    for (const Dialog &says : changed)
        set(says);
}

void Dialogs::windowCloses(NodeId window)
{
    for (auto it = m_all.begin(); it != m_all.end();) {
        const auto next = std::next(it);
        if (it->second.window == window)
            remove(it->first);
        it = next;
    }
}

Window *Dialogs::windowFor(const Dialog &says) const
{
    if (says.window)
        return m_host.window(*says.window);
    if (!says.props.contains(QStringLiteral("parent")))
        return nullptr;
    // Another dialog can be the active one.
    for (QWidget *each = QApplication::activeWindow(); each; each = each->parentWidget())
        if (auto *window = qobject_cast<Window *>(each))
            return window;
    return nullptr;
}

void Dialogs::set(const Dialog &says)
{
    const Window *window = windowFor(says);
    if (const auto it = m_all.find(says.id); it != m_all.end()) {
        Shown &shown = it->second;
        const bool isSamePlace = !window || window->id() == shown.window;
        if (shown.dialog && isSamePlace && says.kind != QLatin1String("files") && hasSameParts(shown.says, says)) {
            const Props before = std::exchange(shown.says, says).props;
            if (isPicker(says))
                fillPicker(shown, before);
            else
                fill(shown, before);
            return;
        }
        remove(says.id);
    }
    Shown &shown = m_all[says.id];
    shown.says = says;
    shown.window = window ? window->id() : 0;
    show(shown);
}

void Dialogs::show(Shown &shown)
{
    Window *window = m_host.window(shown.window);
    const bool isFiles = shown.says.kind == QLatin1String("files");
    if (isFiles)
        makeFiles(shown, window);
    else if (isPicker(shown.says))
        makePicker(shown, window);
    else
        makeAlert(shown, window);
    QDialog *dialog = shown.dialog;
    open(*dialog, window, !is(shown.says.props, "modeless"));
    // Qt itself would ask in a loop of its own whether to replace a file, and not for the name with its ending. Those of the
    // platform ask themselves, and are only known to be used once they are open.
    if (isFiles && !dialog->testAttribute(Qt::WA_DontShowOnScreen))
        static_cast<QFileDialog *>(dialog)->setOption(QFileDialog::DontConfirmOverwrite);
}

void Dialogs::remove(NodeId id)
{
    const auto it = m_all.find(id);
    if (it == m_all.end())
        return;
    const QPointer<QDialog> dialog = it->second.dialog;
    m_all.erase(it);
    dispose(dialog, this);
}

void Dialogs::makeAlert(Shown &shown, QWidget *in)
{
    const NodeId id = shown.says.id;
    const std::vector<MenuItem> &items = shown.says.items;
    shown.check = shown.says.props.value(QStringLiteral("check")).isEmpty() ? nullptr : new QCheckBox;
    shown.buttons.clear();
    QPushButton *main = nullptr;
    const auto addButtons = [&](auto &to) {
        using Role = typename std::remove_reference_t<decltype(to)>::ButtonRole;
        for (const MenuItem &item : items) {
            auto *button = new QPushButton;
            // The box closes when it hears that, so this has to be first.
            connect(button, &QPushButton::clicked, this, [this, id, item = item.id] { press(id, item); });
            to.addButton(button, static_cast<Role>(roleOf(item, items.size() == 1)));
            shown.buttons.push_back(button);
            if (is(item.props, "default"))
                main = button;
        }
    };
    if (shown.says.props.contains(QStringLiteral("field"))) {
        auto *box = new FieldBox(in, shown.check);
        addButtons(*box->buttons);
        if (main)
            main->setDefault(true);
        shown.field = box->field;
        connect(box->field, &QLineEdit::textChanged, this, [this, id] {
            if (const auto it = m_all.find(id); it != m_all.end())
                allow(it->second);
        });
        shown.dialog = box;
    } else {
        auto *box = new QMessageBox(in);
        box->setTextFormat(Qt::PlainText);
        if (shown.check)
            box->setCheckBox(shown.check);
        addButtons(*box);
        if (main)
            box->setDefaultButton(main);
        shown.dialog = box;
    }
    // A `QMessageBox` can't be closed without a button for that.
    shown.dialog->installEventFilter(this);
    fill(shown, {});
}

void Dialogs::fill(Shown &shown, const Props &before)
{
    const Props &props = shown.says.props;
    const auto now = [&](const char *name) { return props.value(QLatin1String(name)); };
    QDialog *dialog = shown.dialog;
    // Its text says what it is about, so its title only has to say where it is from.
    dialog->setWindowTitle(dialog->parentWidget() ? dialog->parentWidget()->windowTitle() : now("title"));
    for (size_t i = 0; i < shown.buttons.size(); ++i)
        if (QPushButton *button = shown.buttons[i])
            button->setText(plain(shown.says.items[i].props.value(QStringLiteral("label"))));
    if (shown.check) {
        shown.check->setText(plain(now("check")));
        // What someone has done stays, unless the app says something else.
        if (is(props, "checked") != is(before, "checked"))
            shown.check->setChecked(is(props, "checked"));
    }

    const int size = dialog->style()->pixelMetric(QStyle::PM_MessageBoxIconSize, nullptr, dialog);
    const QPixmap picture = pictureOf(shown.says, *dialog->style()).pixmap(QSize(size, size), dialog->devicePixelRatioF());
    if (auto *box = qobject_cast<QMessageBox *>(dialog)) {
        box->setIconPixmap(picture);
        box->setText(now("title"));
        box->setInformativeText(now("text"));
        // The format of the box isn't for the smaller text, which would show HTML.
        const QList<QLabel *> labels = box->findChildren<QLabel *>();
        for (QLabel *label : labels)
            label->setTextFormat(Qt::PlainText);
        return;
    }
    auto *box = static_cast<FieldBox *>(dialog);
    box->icon->setPixmap(picture);
    box->title->setText(now("title"));
    box->text->setText(now("text"));
    box->text->setHidden(now("text").isEmpty());
    const bool isPassword = now("purpose") == QLatin1String("password");
    box->field->setEchoMode(isPassword ? QLineEdit::Password : QLineEdit::Normal);
    box->field->setPlaceholderText(now("placeholder"));
    box->field->setAccessibleName(now("title"));
    if (now("field") != before.value(QStringLiteral("field"))) {
        box->field->setText(now("field"));
        box->field->selectAll();
    }
    allow(shown);
}

void Dialogs::allow(const Shown &shown)
{
    const bool isMissing = is(shown.says.props, "required") && shown.field && shown.field->text().trimmed().isEmpty();
    for (size_t i = 0; i < shown.buttons.size(); ++i)
        if (shown.buttons[i] && is(shown.says.items[i].props, "default"))
            shown.buttons[i]->setEnabled(!isMissing);
}

void Dialogs::press(NodeId id, NodeId item)
{
    const auto it = m_all.find(id);
    if (it == m_all.end())
        return;
    Props props;
    if (const Shown &shown = it->second; shown.field)
        props.insert(QStringLiteral("text"), shown.field->text());
    if (const Shown &shown = it->second; shown.check && shown.check->isChecked())
        props.insert(QStringLiteral("checked"), QStringLiteral("true"));
    remove(id);
    m_host.say(item, QStringLiteral("press"), props, false);
}

void Dialogs::leave(NodeId id)
{
    const auto it = m_all.find(id);
    if (it == m_all.end())
        return;
    for (const MenuItem &item : it->second.says.items)
        if (is(item.props, "cancel"))
            return press(id, item.id);
    remove(id);
    m_host.say(id, QStringLiteral("close"), {}, false);
}

bool Dialogs::eventFilter(QObject *object, QEvent *event)
{
    if (m_picking) {
        if (event->type() == QEvent::MouseButtonRelease)
            pointerIsUp();
        return QObject::eventFilter(object, event);
    }
    const bool isEscape = event->type() == QEvent::KeyPress && static_cast<QKeyEvent *>(event)->matches(QKeySequence::Cancel);
    if (!isEscape && event->type() != QEvent::Close)
        return QObject::eventFilter(object, event);
    const auto it = std::find_if(m_all.begin(), m_all.end(), [&](const auto &each) { return each.second.dialog.data() == object; });
    if (it == m_all.end())
        return QObject::eventFilter(object, event);
    event->accept();
    leave(it->first);
    return true;
}

void Dialogs::makeFiles(Shown &shown, QWidget *in)
{
    const Props &props = shown.says.props;
    const auto said = [&](const char *name) { return props.value(QLatin1String(name)); };
    const QString mode = said("mode");
    const bool isSave = mode == QLatin1String("save");
    // Without a folder, Qt would begin in the one that this program was started in.
    QString folder = said("folder");
    if (folder.isEmpty())
        folder = QDir(m_folder).exists() && !m_folder.isEmpty() ? m_folder : QDir::homePath();

    auto *dialog = new QFileDialog(in, said("title"), folder);
    shown.dialog = dialog;
    // Apps get paths, so files that are only at an address are no use.
    dialog->setSupportedSchemes({QStringLiteral("file")});
    if (isSave) {
        dialog->setAcceptMode(QFileDialog::AcceptSave);
        dialog->setFileMode(QFileDialog::AnyFile);
    } else if (mode == QLatin1String("folder")) {
        dialog->setFileMode(QFileDialog::Directory);
        dialog->setOption(QFileDialog::ShowDirsOnly);
    } else {
        dialog->setFileMode(is(props, "multiple") ? QFileDialog::ExistingFiles : QFileDialog::ExistingFile);
    }
    if (const QString accept = said("accept"); !accept.isEmpty())
        dialog->setLabelText(QFileDialog::Accept, plain(accept));
    const std::vector<Filter> filters = filtersOf(props);
    if (const Filter *first = filterOf(filters, said("filter"))) {
        QStringList lines;
        for (const Filter &each : filters)
            lines.append(each.line());
        dialog->setNameFilters(lines);
        dialog->selectNameFilter(first->line());
    }
    if (const QString name = said("name"); isSave && !name.isEmpty())
        dialog->selectFile(QDir(folder).filePath(name));
    connect(dialog, &QDialog::finished, this, [this, id = shown.says.id](int result) {
        if (result == QDialog::Accepted)
            chosen(id);
        else
            leave(id);
    });
}

void Dialogs::chosen(NodeId id)
{
    const auto it = m_all.find(id);
    const auto *dialog = it == m_all.end() ? nullptr : qobject_cast<QFileDialog *>(it->second.dialog.data());
    if (!dialog)
        return;
    const Props &props = it->second.says.props;
    const std::vector<Filter> filters = filtersOf(props);
    // Some platforms don't say which one it is.
    const QString line = dialog->selectedNameFilter();
    const bool isKnown = std::any_of(filters.begin(), filters.end(),
                                     [&](const Filter &f) { return f.name == line || f.line() == line; });
    const Filter *filter = filterOf(filters, isKnown ? line : props.value(QStringLiteral("filter")));
    const QString name = filter ? filter->name : QString();

    QStringList paths;
    const QStringList all = dialog->selectedFiles();
    for (const QString &path : all)
        // They are sent as lines, so such a name would be two others.
        if (QDir::isAbsolutePath(path) && !path.contains(QLatin1Char('\n')))
            paths.append(QDir::cleanPath(path));
    if (paths.isEmpty())
        return leave(id);
    if (props.value(QStringLiteral("mode")) == QLatin1String("save")) {
        const QString path = withEnding(paths.first(), filter);
        const QFileInfo there(path);
        const bool wasAsked = !dialog->testOption(QFileDialog::DontConfirmOverwrite) && path == paths.first();
        if (there.isDir())
            return again(id, path, props.value(QStringLiteral("name")), name);
        if ((there.exists() || there.isSymLink()) && !wasAsked)
            return askReplace(id, path, name);
        paths = {path};
    }
    select(id, paths, name);
}

void Dialogs::askReplace(NodeId id, const QString &path, const QString &filter)
{
    Shown &shown = m_all[id];
    dispose(shown.dialog, this);
    Window *window = m_host.window(shown.window);
    const QFileInfo file(path);
    auto *box = new QMessageBox(window);
    shown.dialog = box;
    box->setWindowTitle(window ? window->windowTitle() : shown.says.props.value(QStringLiteral("title")));
    box->setIcon(QMessageBox::Warning);
    box->setTextFormat(Qt::PlainText);
    const Props &says = shown.says.props;
    box->setText(says.value(QStringLiteral("replace-text")).replace(QLatin1String("{name}"), file.fileName()));
    const QPushButton *replace = box->addButton(says.value(QStringLiteral("replace")), QMessageBox::DestructiveRole);
    QPushButton *cancel = box->addButton(says.value(QStringLiteral("cancel")), QMessageBox::RejectRole);
    box->setDefaultButton(cancel);
    box->setEscapeButton(cancel);
    connect(box, &QDialog::finished, this, [this, id, box, replace, path, filter] {
        const QFileInfo file(path);
        if (box->clickedButton() == replace)
            select(id, {path}, filter);
        else
            again(id, file.absolutePath(), file.fileName(), filter);
    });
    open(*box, window, !is(shown.says.props, "modeless"));
}

void Dialogs::again(NodeId id, const QString &folder, const QString &name, const QString &filter)
{
    Shown &shown = m_all[id];
    dispose(shown.dialog, this);
    shown.says.props.insert(QStringLiteral("folder"), folder);
    shown.says.props.insert(QStringLiteral("name"), name);
    shown.says.props.insert(QStringLiteral("filter"), filter);
    show(shown);
}

void Dialogs::select(NodeId id, const QStringList &paths, const QString &filter)
{
    m_folder = QFileInfo(paths.first()).absolutePath();
    Props props{{QStringLiteral("paths"), paths.join(QLatin1Char('\n'))}};
    if (!filter.isEmpty())
        props.insert(QStringLiteral("filter"), filter);
    remove(id);
    m_host.say(id, QStringLiteral("select"), props, false);
}
