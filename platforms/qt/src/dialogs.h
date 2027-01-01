// The dialogs of the platform: questions, and those for choosing files, colors and fonts. See “Dialogs” in `platforms/WIDGETS.md`.
#pragma once

#include "scene.h"

#include <QObject>
#include <QPointer>

#include <map>

class Host;
class QCheckBox;
class QDialog;
class QLineEdit;
class QMessageBox;
class QPushButton;
class Window;

class Dialogs : public QObject {
    Q_OBJECT

public:
    explicit Dialogs(Host &host)
        : m_host(host)
    {
    }
    ~Dialogs() override;

    void apply(const std::vector<Dialog> &changed, const std::vector<NodeId> &gone);
    /// A window goes away, and so do those about it.
    void windowCloses(NodeId window);

protected:
    bool eventFilter(QObject *object, QEvent *event) override;

private:
    struct Shown {
        Dialog says;
        /// The window that it belongs to, or 0
        NodeId window = 0;
        QPointer<QDialog> dialog;
        /// Only some questions have these.
        QPointer<QLineEdit> field;
        QPointer<QCheckBox> check;
        /// In the order of `says.items`
        std::vector<QPointer<QPushButton>> buttons;
    };

    Window *windowFor(const Dialog &says) const;
    void set(const Dialog &says);
    void show(Shown &shown);
    void remove(NodeId id);

    void makeAlert(Shown &shown, QWidget *in);
    /// Show what it says now. `before` is what it has said until now.
    void fill(Shown &shown, const Props &before);
    /// The default button can need something in the field.
    void allow(const Shown &shown);
    /// Someone has chosen this button.
    void press(NodeId id, NodeId item);
    /// Someone has closed it in another way.
    void leave(NodeId id);

    void makeFiles(Shown &shown, QWidget *in);
    void chosen(NodeId id);
    void askReplace(NodeId id, const QString &path, const QString &filter);
    /// Show one for files again, as what was chosen isn't possible or wanted.
    void again(NodeId id, const QString &folder, const QString &name, const QString &filter);
    void select(NodeId id, const QStringList &paths, const QString &filter);

    // For colors and fonts, in `pickers.cpp`
    static bool isPicker(const Dialog &says);
    void makePicker(Shown &shown, QWidget *in);
    void fillPicker(Shown &shown, const Props &before);
    /// Someone has chosen something in one that stays open.
    void picks(NodeId id);
    void tellPicked(NodeId id, bool isDone);
    void pointerIsUp();

    Host &m_host;
    /// Those that nobody has answered yet
    std::map<NodeId, Shown> m_all;
    /// Where files were chosen the last time
    QString m_folder;
    /// The one in which someone still drags something, or 0. Until they are done, this listens to all events.
    NodeId m_picking = 0;
};
