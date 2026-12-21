#pragma once

#include "core/Color.hpp"
#include "core/Math.hpp"

namespace velyx {

class Renderer;

enum class Icon {
    Modules, Hud, Theme, Profile, History, Camera, Keyboard, Diagnostics,
    Sliders, Star, StarFilled, Back, Search, Plus, Minus, Chevron,
    Lock, Unlock, Check, Cross, Alert, Info,
};

// Drawn in an 18 px box with the stroke of the launcher's icons. The bundled fonts
// have none of these, and a fallback glyph would depend on the player's machine.
void drawIcon(Renderer& renderer, Icon icon, Vec2 centre, const Color& color, float scale = 1.f);

}
