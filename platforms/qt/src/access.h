// What screen readers get to know: widgets, with what one can do with them, and texts
#pragma once

#include "scene.h"

#include <vector>

class Host;

/// Say once what our windows are.
void installAccess();
/// Say what is new after the tree has changed.
void tellAccess(Host &host, const std::vector<NodeId> &widgets, const std::vector<NodeId> &removed);
void forgetAccess();
