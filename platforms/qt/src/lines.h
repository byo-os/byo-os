// Borders, outlines and rings around boxes
#pragma once

#include "scene.h"

#include <QPainter>

/// How round the inner edge of a border is
Corners innerCorners(const Corners &outer, const std::array<double, 4> &border);
void drawBorder(QPainter &painter, const QRectF &box, const Corners &corners, const BoxLook &look);
void drawOutline(QPainter &painter, const QRectF &box, const std::array<double, 4> &radii, const Outline &line);
void drawRings(QPainter &painter, const QRectF &box, const std::array<double, 4> &radii, const BoxLook &look);
