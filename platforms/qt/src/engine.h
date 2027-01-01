// The engine of the compositor, from `platforms/engine-c`. Nothing else here knows its header.
#pragma once

#include "scene.h"

#include <QMarginsF>

#include <functional>

struct ByoEngine;

/// How large a widget wants to be, in logical pixels
struct Measured {
    QSizeF size;
    /// It can be narrower, but not less than this.
    std::optional<double> minWidth;
    /// What is around those that are in it
    QMarginsF insets = {};
};

class Engine {
public:
    struct Callbacks {
        /// `update` has to be called soon. This comes from other threads.
        std::function<void()> wake;
        std::function<Measured(const WidgetLook &widget)> measure;
    };

    Engine(Callbacks callbacks, const QByteArray &types);
    ~Engine();
    Engine(const Engine &) = delete;
    Engine &operator=(const Engine &) = delete;

    bool isValid() const { return m_engine; }
    /// See `Input` in `system/compositor/src/engine/input.rs`.
    void input(const QJsonObject &input);
    Frame update();
    /// After how many milliseconds an update is needed even if nothing happens
    std::optional<int> next() const;
    bool isOver() const;

    static QJsonValue number(NodeId id) { return static_cast<qint64>(id); }

private:
    Callbacks m_callbacks;
    ByoEngine *m_engine = nullptr;
};
