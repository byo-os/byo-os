#include "cursor.h"

#include <QHash>

QCursor cursorOf(const QString &name)
{
    static const QHash<QString, Qt::CursorShape> all{
        {QStringLiteral("none"), Qt::BlankCursor},
        {QStringLiteral("help"), Qt::WhatsThisCursor},
        {QStringLiteral("pointer"), Qt::PointingHandCursor},
        {QStringLiteral("progress"), Qt::BusyCursor},
        {QStringLiteral("wait"), Qt::WaitCursor},
        {QStringLiteral("cell"), Qt::CrossCursor},
        {QStringLiteral("crosshair"), Qt::CrossCursor},
        {QStringLiteral("text"), Qt::IBeamCursor},
        {QStringLiteral("vertical-text"), Qt::IBeamCursor},
        {QStringLiteral("alias"), Qt::DragLinkCursor},
        {QStringLiteral("copy"), Qt::DragCopyCursor},
        {QStringLiteral("move"), Qt::SizeAllCursor},
        {QStringLiteral("all-scroll"), Qt::SizeAllCursor},
        {QStringLiteral("no-drop"), Qt::ForbiddenCursor},
        {QStringLiteral("not-allowed"), Qt::ForbiddenCursor},
        {QStringLiteral("grab"), Qt::OpenHandCursor},
        {QStringLiteral("grabbing"), Qt::ClosedHandCursor},
        {QStringLiteral("e-resize"), Qt::SizeHorCursor},
        {QStringLiteral("w-resize"), Qt::SizeHorCursor},
        {QStringLiteral("ew-resize"), Qt::SizeHorCursor},
        {QStringLiteral("n-resize"), Qt::SizeVerCursor},
        {QStringLiteral("s-resize"), Qt::SizeVerCursor},
        {QStringLiteral("ns-resize"), Qt::SizeVerCursor},
        {QStringLiteral("ne-resize"), Qt::SizeBDiagCursor},
        {QStringLiteral("sw-resize"), Qt::SizeBDiagCursor},
        {QStringLiteral("nesw-resize"), Qt::SizeBDiagCursor},
        {QStringLiteral("nw-resize"), Qt::SizeFDiagCursor},
        {QStringLiteral("se-resize"), Qt::SizeFDiagCursor},
        {QStringLiteral("nwse-resize"), Qt::SizeFDiagCursor},
        {QStringLiteral("col-resize"), Qt::SplitHCursor},
        {QStringLiteral("row-resize"), Qt::SplitVCursor},
    };
    return all.value(name, Qt::ArrowCursor);
}
