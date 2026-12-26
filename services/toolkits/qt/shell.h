#pragma once

#include <QString>

class QWindow;

// What byo-wayland has to know about windows and older versions of Qt don't say.
namespace Shell {

/// The parent of a dialog waits for it. Qt says it itself since 6.8, and on X11.
void setModal(QWindow *window);

/// A name for a window that others can make dialogs with, as the portals want it. It is empty if
/// there is none.
QString nameFor(QWindow *window);

}
