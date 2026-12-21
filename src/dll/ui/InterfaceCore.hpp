#pragma once

#include <cstddef>
#include <cstdint>
#include <type_traits>
#include "core/Math.hpp"

// Snapshot ABI for src/client-core/src/interface.rs. All buffers belong to the
// caller. No module objects, graphics resources or event subscriptions cross it.
namespace velyx::interface_core {

enum class Page : uint32_t { Modules, Themes, Profiles, Keybinds, Diagnostics, History, Captures };
enum class Filter : uint32_t { All, Favourites, Movement, Hud, Render, Utility, Misc, Scripts,
                               Client, Combat };
enum class Action : uint32_t { Search, Page, Filter, SetMode, Details, Back, Advanced };

struct Navigation {
    Page page = Page::Modules;
    Filter filter = Filter::All;
    bool details = false, advanced = false, focusSearch = false;
};
static_assert(sizeof(Navigation) == 12);

struct Entry {
    const char* name;
    uint32_t category, essential, enabled, favourite;
};

// The banner is empty when the window is too small for it.
struct Layout {
    Rect window, sidebar, header, banner, content;
};

struct Grid {
    float width, height, pitchX, pitchY, content;
    uint32_t columns;
};

struct Range {
    uint32_t start, end;
};

struct Scroll {
    float offset, target, thumb, height;
};

struct Notice {
    Rect card;
    float slide, opacity, remaining, next;
};

struct Movement {
    Rect item, group;
    Vec2 desired, screen;
    float grid;
    uint32_t snapEdges;
};

struct Edit {
    size_t length;
    uint32_t surrogate;
    uint32_t changed, blur;
};

static_assert(std::is_standard_layout_v<Vec2> && sizeof(Vec2) == 8);
static_assert(std::is_standard_layout_v<Rect> && sizeof(Rect) == 16);
static_assert(sizeof(Entry) == 24 && sizeof(Layout) == 80 && sizeof(Grid) == 24);
static_assert(sizeof(Scroll) == 16 && sizeof(Notice) == 32);
static_assert(sizeof(Movement) == 56 && sizeof(Edit) == 24);

extern "C" bool velyx_navigate(Navigation*, Action, uint32_t value, bool simple);
extern "C" size_t velyx_visible_modules(const Entry*, size_t, uint32_t, bool, uint32_t*);
extern "C" void velyx_menu_layout(float width, float height, float rise, Layout*);
extern "C" void velyx_menu_grid(float width, float fontScale, bool simple, uint32_t count, Grid*);
extern "C" void velyx_grid_range(const Grid*, float offset, float height, uint32_t count, Range*);
extern "C" void velyx_scroll_step(Scroll*, float wheel, float content, float view, float dt, float speed);
extern "C" float velyx_slider_value(float x, float width, float min, float max, float step);
extern "C" bool velyx_notice_step(Notice*, const Vec2*, float offset, float age, float lifetime,
                                  float dt, float speed, uint32_t curve, float scale, bool body,
                                  bool right, bool bottom);
extern "C" void velyx_hud_move(const Movement*, const Rect*, size_t, Vec2*);
extern "C" uint32_t velyx_hud_guides(const Rect*, const Rect*, Rect*);
extern "C" void velyx_hud_toolbar(const Rect* ring, const Vec2* screen, float width, Rect*);
extern "C" void velyx_ui_edit(Edit*, char* text, size_t capacity, const uint32_t* input, size_t count);
} // namespace velyx::interface_core
