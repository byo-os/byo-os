#pragma once

#include <QString>

/// Have widgets and, where Qt can, title bars be dark or light like everything else.
void setDark(bool isDark);

/// What people have chosen in the desktop, also while `setDark` has asked for something else
struct Surroundings {
    bool isDark = false;
    /// Such as `#3daee9`
    QString accent;

    bool operator==(const Surroundings &other) const { return isDark == other.isDark && accent == other.accent; }
};

/// What it is now. After `setDark`, it stays as it was if the app is something else than the desktop.
Surroundings surroundings();
