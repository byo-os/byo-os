#include "keys.h"

#include <QHash>
#include <QKeyEvent>

#ifdef Q_OS_LINUX
#include <xkbcommon/xkbcommon.h>
#endif

namespace {

QString named(int key)
{
    static const QHash<int, const char *> all{
        {Qt::Key_Escape, "Escape"}, {Qt::Key_Tab, "Tab"}, {Qt::Key_Backtab, "Tab"},
        {Qt::Key_Backspace, "Backspace"}, {Qt::Key_Return, "Enter"}, {Qt::Key_Enter, "Enter"},
        {Qt::Key_Insert, "Insert"}, {Qt::Key_Delete, "Delete"}, {Qt::Key_Pause, "Pause"},
        {Qt::Key_Print, "PrintScreen"}, {Qt::Key_Clear, "Clear"}, {Qt::Key_Home, "Home"},
        {Qt::Key_End, "End"}, {Qt::Key_Left, "ArrowLeft"}, {Qt::Key_Up, "ArrowUp"},
        {Qt::Key_Right, "ArrowRight"}, {Qt::Key_Down, "ArrowDown"}, {Qt::Key_PageUp, "PageUp"},
        {Qt::Key_PageDown, "PageDown"}, {Qt::Key_Shift, "Shift"}, {Qt::Key_Control, "Control"},
        {Qt::Key_Meta, "Meta"}, {Qt::Key_Super_L, "Meta"}, {Qt::Key_Super_R, "Meta"},
        {Qt::Key_Alt, "Alt"}, {Qt::Key_AltGr, "AltGraph"}, {Qt::Key_CapsLock, "CapsLock"},
        {Qt::Key_NumLock, "NumLock"}, {Qt::Key_ScrollLock, "ScrollLock"}, {Qt::Key_Menu, "ContextMenu"},
        {Qt::Key_Help, "Help"}, {Qt::Key_Multi_key, "Compose"}, {Qt::Key_Codeinput, "CodeInput"},
        {Qt::Key_Kanji, "KanjiMode"}, {Qt::Key_Muhenkan, "NonConvert"}, {Qt::Key_Henkan, "Convert"},
        {Qt::Key_Hangul, "HangulMode"}, {Qt::Key_Hangul_Hanja, "HanjaMode"},
        {Qt::Key_Zenkaku_Hankaku, "ZenkakuHankaku"}, {Qt::Key_Hiragana_Katakana, "HiraganaKatakana"},
        {Qt::Key_Eisu_toggle, "Alphanumeric"}, {Qt::Key_Back, "BrowserBack"},
        {Qt::Key_Forward, "BrowserForward"}, {Qt::Key_Refresh, "BrowserRefresh"},
        {Qt::Key_Stop, "BrowserStop"}, {Qt::Key_Search, "BrowserSearch"},
        {Qt::Key_Favorites, "BrowserFavorites"}, {Qt::Key_HomePage, "BrowserHome"},
        {Qt::Key_VolumeDown, "AudioVolumeDown"}, {Qt::Key_VolumeUp, "AudioVolumeUp"},
        {Qt::Key_VolumeMute, "AudioVolumeMute"}, {Qt::Key_MediaPlay, "MediaPlay"},
        {Qt::Key_MediaStop, "MediaStop"}, {Qt::Key_MediaPrevious, "MediaTrackPrevious"},
        {Qt::Key_MediaNext, "MediaTrackNext"}, {Qt::Key_MediaPause, "MediaPause"},
        {Qt::Key_MediaTogglePlayPause, "MediaPlayPause"}, {Qt::Key_MonBrightnessUp, "BrightnessUp"},
        {Qt::Key_MonBrightnessDown, "BrightnessDown"}, {Qt::Key_Copy, "Copy"}, {Qt::Key_Cut, "Cut"},
        {Qt::Key_Paste, "Paste"}, {Qt::Key_Undo, "Undo"}, {Qt::Key_Redo, "Redo"}, {Qt::Key_Find, "Find"},
        {Qt::Key_Open, "Open"},
    };
    if (key >= Qt::Key_F1 && key <= Qt::Key_F24)
        return QLatin1Char('F') + QString::number(key - Qt::Key_F1 + 1);
    // There are many, and none of them says more than that.
    if (key >= Qt::Key_Dead_Grave && key <= Qt::Key_Dead_Longsolidusoverlay)
        return QStringLiteral("Dead");
    return QString::fromLatin1(all.value(key));
}

/// The number of a key in Linux, whatever is written on it. X11 and Wayland add 8.
const char *codeOfLinux(quint32 code)
{
    static const QHash<quint32, const char *> all{
        {1, "Escape"}, {2, "Digit1"}, {3, "Digit2"}, {4, "Digit3"}, {5, "Digit4"}, {6, "Digit5"}, {7, "Digit6"},
        {8, "Digit7"}, {9, "Digit8"}, {10, "Digit9"}, {11, "Digit0"}, {12, "Minus"}, {13, "Equal"},
        {14, "Backspace"}, {15, "Tab"}, {16, "KeyQ"}, {17, "KeyW"}, {18, "KeyE"}, {19, "KeyR"}, {20, "KeyT"},
        {21, "KeyY"}, {22, "KeyU"}, {23, "KeyI"}, {24, "KeyO"}, {25, "KeyP"}, {26, "BracketLeft"},
        {27, "BracketRight"}, {28, "Enter"}, {29, "ControlLeft"}, {30, "KeyA"}, {31, "KeyS"}, {32, "KeyD"},
        {33, "KeyF"}, {34, "KeyG"}, {35, "KeyH"}, {36, "KeyJ"}, {37, "KeyK"}, {38, "KeyL"}, {39, "Semicolon"},
        {40, "Quote"}, {41, "Backquote"}, {42, "ShiftLeft"}, {43, "Backslash"}, {44, "KeyZ"}, {45, "KeyX"},
        {46, "KeyC"}, {47, "KeyV"}, {48, "KeyB"}, {49, "KeyN"}, {50, "KeyM"}, {51, "Comma"}, {52, "Period"},
        {53, "Slash"}, {54, "ShiftRight"}, {55, "NumpadMultiply"}, {56, "AltLeft"}, {57, "Space"},
        {58, "CapsLock"}, {59, "F1"}, {60, "F2"}, {61, "F3"}, {62, "F4"}, {63, "F5"}, {64, "F6"}, {65, "F7"},
        {66, "F8"}, {67, "F9"}, {68, "F10"}, {69, "NumLock"}, {70, "ScrollLock"}, {71, "Numpad7"}, {72, "Numpad8"},
        {73, "Numpad9"}, {74, "NumpadSubtract"}, {75, "Numpad4"}, {76, "Numpad5"}, {77, "Numpad6"},
        {78, "NumpadAdd"}, {79, "Numpad1"}, {80, "Numpad2"}, {81, "Numpad3"}, {82, "Numpad0"},
        {83, "NumpadDecimal"}, {85, "Lang5"}, {86, "IntlBackslash"}, {87, "F11"}, {88, "F12"}, {89, "IntlRo"},
        {90, "Lang3"}, {91, "Lang4"}, {92, "Convert"}, {93, "KanaMode"}, {94, "NonConvert"},
        {96, "NumpadEnter"}, {97, "ControlRight"}, {98, "NumpadDivide"}, {99, "PrintScreen"}, {100, "AltRight"},
        {102, "Home"}, {103, "ArrowUp"}, {104, "PageUp"}, {105, "ArrowLeft"}, {106, "ArrowRight"}, {107, "End"},
        {108, "ArrowDown"}, {109, "PageDown"}, {110, "Insert"}, {111, "Delete"}, {113, "AudioVolumeMute"},
        {114, "AudioVolumeDown"}, {115, "AudioVolumeUp"}, {116, "Power"}, {117, "NumpadEqual"}, {119, "Pause"},
        {121, "NumpadComma"}, {122, "Lang1"}, {123, "Lang2"}, {124, "IntlYen"}, {125, "MetaLeft"},
        {126, "MetaRight"}, {127, "ContextMenu"}, {128, "BrowserStop"}, {129, "Again"}, {130, "Props"},
        {131, "Undo"}, {132, "Select"}, {133, "Copy"}, {134, "Open"}, {135, "Paste"}, {136, "Find"}, {137, "Cut"},
        {138, "Help"}, {142, "Sleep"}, {143, "WakeUp"}, {155, "LaunchMail"}, {156, "BrowserFavorites"},
        {158, "BrowserBack"}, {159, "BrowserForward"}, {161, "Eject"}, {163, "MediaTrackNext"},
        {164, "MediaPlayPause"}, {165, "MediaTrackPrevious"}, {166, "MediaStop"}, {172, "BrowserHome"},
        {173, "BrowserRefresh"}, {179, "NumpadParenLeft"}, {180, "NumpadParenRight"}, {183, "F13"}, {184, "F14"},
        {185, "F15"}, {186, "F16"}, {187, "F17"}, {188, "F18"}, {189, "F19"}, {190, "F20"}, {191, "F21"},
        {192, "F22"}, {193, "F23"}, {194, "F24"}, {217, "BrowserSearch"},
    };
    return all.value(code);
}

/// Where a key is on a U.S. keyboard, for platforms that don't say which one it was
QString codeOfUsual(const QKeyEvent &event)
{
    const int key = event.key();
    const bool isNumpad = event.modifiers().testFlag(Qt::KeypadModifier);
    if (key >= Qt::Key_A && key <= Qt::Key_Z)
        return QStringLiteral("Key") + QChar(key);
    if (key >= Qt::Key_0 && key <= Qt::Key_9)
        return QString(isNumpad ? QStringLiteral("Numpad") : QStringLiteral("Digit")) + QChar(key);
    static const QHash<int, const char *> signs{
        {Qt::Key_Space, "Space"}, {Qt::Key_Minus, "Minus"}, {Qt::Key_Underscore, "Minus"}, {Qt::Key_Equal, "Equal"},
        {Qt::Key_Plus, "Equal"}, {Qt::Key_BracketLeft, "BracketLeft"}, {Qt::Key_BraceLeft, "BracketLeft"},
        {Qt::Key_BracketRight, "BracketRight"}, {Qt::Key_BraceRight, "BracketRight"},
        {Qt::Key_Backslash, "Backslash"}, {Qt::Key_Bar, "Backslash"}, {Qt::Key_Semicolon, "Semicolon"},
        {Qt::Key_Colon, "Semicolon"}, {Qt::Key_Apostrophe, "Quote"}, {Qt::Key_QuoteDbl, "Quote"},
        {Qt::Key_QuoteLeft, "Backquote"}, {Qt::Key_AsciiTilde, "Backquote"}, {Qt::Key_Comma, "Comma"},
        {Qt::Key_Less, "Comma"}, {Qt::Key_Period, "Period"}, {Qt::Key_Greater, "Period"}, {Qt::Key_Slash, "Slash"},
        {Qt::Key_Question, "Slash"}, {Qt::Key_Exclam, "Digit1"}, {Qt::Key_At, "Digit2"},
        {Qt::Key_NumberSign, "Digit3"}, {Qt::Key_Dollar, "Digit4"}, {Qt::Key_Percent, "Digit5"},
        {Qt::Key_AsciiCircum, "Digit6"}, {Qt::Key_Ampersand, "Digit7"}, {Qt::Key_Asterisk, "Digit8"},
        {Qt::Key_ParenLeft, "Digit9"}, {Qt::Key_ParenRight, "Digit0"}, {Qt::Key_Shift, "ShiftLeft"},
        {Qt::Key_Control, "ControlLeft"}, {Qt::Key_Alt, "AltLeft"}, {Qt::Key_AltGr, "AltRight"},
        {Qt::Key_Meta, "MetaLeft"}, {Qt::Key_Enter, "NumpadEnter"},
    };
    if (const char *sign = signs.value(key))
        return QString::fromLatin1(sign);
    // All others are called the same as what they mean.
    const QString name = named(key);
    return name.isEmpty() ? QStringLiteral("Unidentified") : name;
}

/// What a key writes at its level, also if Control is held, which makes it something else in `text`
QString letterOf(const QKeyEvent &event)
{
#ifdef Q_OS_LINUX
    if (const quint32 sign = event.nativeVirtualKey()) {
        const char32_t letter = xkb_keysym_to_utf32(sign);
        if (letter >= 0x20 && letter != 0x7f)
            return QString::fromUcs4(&letter, 1);
    }
#endif
    const int key = event.key();
    if (key < 0x20 || key >= Qt::Key_Escape)
        return {};
    const char32_t letter = key;
    const QString text = QString::fromUcs4(&letter, 1);
    return event.modifiers().testFlag(Qt::ShiftModifier) ? text : text.toLower();
}

} // namespace

QString textOf(const QKeyEvent &event)
{
    const QString text = event.text();
    for (const QChar c : text)
        if (c.category() == QChar::Other_Control)
            return {};
    return text;
}

QString keyOf(const QKeyEvent &event)
{
    const QString name = named(event.key());
    if (!name.isEmpty())
        return name;
    const QString text = textOf(event);
    if (!text.isEmpty())
        return text;
    const QString letter = letterOf(event);
    return letter.isEmpty() ? QStringLiteral("Unidentified") : letter;
}

QString codeOf(const QKeyEvent &event)
{
#ifdef Q_OS_LINUX
    if (event.nativeScanCode() > 8)
        if (const char *name = codeOfLinux(event.nativeScanCode() - 8))
            return QString::fromLatin1(name);
#endif
    return codeOfUsual(event);
}
