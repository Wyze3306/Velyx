#pragma once

#include <cstdint>

#include "dll/modules/hud/HudCore.hpp"

// Layout of client-core/src/feedback.rs. The adapter owns zero-initialized
// values. All strings use the same fixed-size buffer as the other HUDs.
namespace velyx::feedback {
struct Alert { float phase, level; uint32_t warned; };
struct AlertSettings {
    float threshold, fraction, pulseHz, intensity;
    uint32_t fractional, scale;
};
struct AlertFrame { float alpha; uint32_t warningHp; };
struct Hits { float age; uint32_t count, kill; };
struct Marker { float alpha, size, inner; };
struct Distances {
    double average;
    uint64_t count;
    float last, best, age;
};
struct Combo { float age; uint32_t count, best; };
struct ComboRules { float window, gap; uint32_t singleTarget; };
static_assert(sizeof(Alert) == 12 && sizeof(AlertSettings) == 24 && sizeof(AlertFrame) == 8);
static_assert(sizeof(Hits) == 12 && sizeof(Marker) == 12 && sizeof(Distances) == 32);
static_assert(sizeof(Combo) == 12 && sizeof(ComboRules) == 12);

extern "C" {
float velyx_feedback_age(float age, float dt);
AlertFrame velyx_health_alert(Alert* alert, AlertSettings options, float hp, float maxHp,
                              float dt, bool valid, bool motion);
void velyx_marker_hit(Hits* hits, bool kill, float window);
void velyx_marker_tick(Hits* hits, float dt);
Marker velyx_marker_frame(const Hits* hits, float duration, float radius, bool expand, bool motion);
hud::Text velyx_marker_combo(uint32_t count);
// False when the hit came too soon after the previous one to have hurt anybody.
bool velyx_combo_hit(Combo* combo, bool otherTarget, ComboRules rules);
void velyx_combo_tick(Combo* combo, float dt, ComboRules rules);
float velyx_health_trail(float previous, float fraction, float dt, float speed, bool motion);
hud::Text velyx_health_label(float hp, float maxHp);
void velyx_distance_sample(Distances* stats, float distance);
bool velyx_distance_visible(const Distances* stats, float hold);
hud::Text velyx_distance_label(double distance, bool precise);
}
}
