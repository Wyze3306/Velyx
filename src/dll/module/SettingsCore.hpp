#pragma once

#include <cstddef>
#include <cstdint>
#include "dll/module/Setting.hpp"

// Flat borrowed arguments for src/client-core/src/settings.rs. The native side
// owns the strings, callbacks, event subscriptions and typed UI controls.
namespace velyx::rules {
struct Label { const char* data; std::size_t len; };
struct Point { float x, y; };
struct Placement { Point position, corner; int anchor; };
struct Binding { int key; bool ctrl, shift, alt; int mode; };
struct Stroke { int key; bool ctrl, shift, alt, down, repeat, typing; };
struct Availability {
    bool safeMode, essential, waiting, needsGame, reachable, active, player;
    bool needsEntities, actors, entitiesActive;
};
enum class Command : std::uint8_t { Pass, Consume, Toggle, Once, Enable, Disable };
static_assert(sizeof(Label) == 16 && sizeof(Point) == 8 && sizeof(Placement) == 20);
static_assert(sizeof(Binding) == 12 && offsetof(Binding, mode) == 8);
static_assert(sizeof(Stroke) == 12 && sizeof(Availability) == 10);

inline Label label(std::string_view text) { return {text.data(), text.size()}; }
inline Point point(Vec2 p) { return {p.x, p.y}; }
inline Vec2 fromPoint(Point p) { return {p.x, p.y}; }
inline Binding binding(const Keybind& b) {
    return {b.key, b.ctrl, b.shift, b.alt, static_cast<int>(b.mode)};
}

extern "C" {
Binding velyx_setting_bind(double key, double mode, bool ctrl, bool shift, bool alt, Binding fallback);
double velyx_setting_number(double value, double fallback, double min, double max, bool integral);
bool velyx_setting_colour(Label label, std::uint8_t* out);
Point velyx_setting_position(Point value, Point fallback);
bool velyx_chat_state(bool open, Binding chat, Stroke event);
Command velyx_key_command(Binding bind, Stroke event, bool shortcut);
bool velyx_toggle_target(Command command, bool current);
int velyx_profile_enabled(bool interfaceModule, int mode, bool enabled);
bool velyx_module_scope(bool interfaceModule, int scope);
bool velyx_allow_module(bool safeMode, bool essential);
const char* velyx_module_reason(Availability state);
int velyx_match_score(Label query, Label target, int weight);
Point velyx_hud_corner(Point position, Point size, Point screen, int anchor);
Placement velyx_hud_place(Point corner, Point size, Point screen, int anchor);
}
}
