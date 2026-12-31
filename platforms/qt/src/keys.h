// What the W3C calls keys
#pragma once

#include <QString>

class QKeyEvent;

/// What it means, such as `a` or `Enter`
QString keyOf(const QKeyEvent &event);
/// Where it is on a keyboard, such as `KeyA`
QString codeOf(const QKeyEvent &event);
/// What it writes, or nothing
QString textOf(const QKeyEvent &event);
