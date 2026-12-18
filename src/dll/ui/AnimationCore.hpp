#pragma once

#include <cstdint>

// Plain, caller-owned data matching src/client-core/src/animation.rs. The Rust
// functions never hold pointers across calls or allocate native graphics objects.
namespace velyx::animation {

struct MenuPose {
    float progress, opacity, scale, rise;
};

struct Bar {
    float left, top, right, bottom;
};

struct CrosshairInput {
    std::uint32_t style;
    float scale, length, gap, thickness, dotSize;
    float movement, spread, delta, motion;
    float clickAge, attackDuration, swing;
    float hitAge, hitDuration;
};

struct CrosshairFrame {
    Bar bars[8];
    std::uint32_t count;
    float ring, dot, thickness, width, height, spread, flash;
    Bar track;
    float fill;
};

static_assert(sizeof(MenuPose) == 16);
static_assert(sizeof(CrosshairInput) == 60);
static_assert(sizeof(CrosshairFrame) == 180);

extern "C" float velyx_ui_step(float current, float target, float delta, float rate, float speed);
extern "C" void velyx_menu_step(MenuPose* pose, float delta, float speed, std::uint32_t curve,
                                bool java);
extern "C" void velyx_crosshair(const CrosshairInput* input, CrosshairFrame* frame);

} // namespace velyx::animation
