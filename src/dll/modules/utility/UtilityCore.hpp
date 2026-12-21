#pragma once

#include <cstddef>
#include <cstdint>

#include "core/Math.hpp"

namespace velyx::utility {

struct Waypoints;
enum class Edit : std::uint8_t { Add, Remove, Clear, ForgetDeaths };

struct Marker {
    Vec3 position;
    std::uint8_t color[4];
    int distance;
    int height;
    const char* name;
    size_t len;
};

struct XY { float x, y; };

struct Grade {
    float matrix[20];
    float strength;
    bool active;
};

struct Capture {
    std::uint8_t remaining;
    bool hideHud;
    bool hideUi;
    bool ready;
};

struct Benchmark;
struct Reading {
    float progress;
    int remaining;
    int average;
    int low;
    int tier;
};

extern "C" {
Waypoints* velyx_waypoints_open(const char* path);
void velyx_waypoints_close(Waypoints*);
size_t velyx_waypoints_count(const Waypoints*, const char* world);
int velyx_waypoints_edit(Waypoints*, const char* world, Edit, Vec3 point, const char* name,
                         const char* color);
bool velyx_waypoints_death(Waypoints*, const char* world, Vec3 point, const char* name,
                           const char* color, std::uint32_t keep);
// Marker::name borrows from the store until the next edit.
bool velyx_waypoints_get(const Waypoints*, const char* world, size_t index, Vec3 eye,
                         float range, Marker* out);
XY velyx_marker_edge(XY screen, float inset, XY direction);
size_t velyx_coordinates(Vec3 point, const char* style, int decimals, int dimension,
                         const char* name, char* out, size_t capacity);
Grade velyx_screen_grade(float night, float saturation, float contrast, const char* kind);
Grade velyx_brightness(float current, float delta, float fade, float lift, float gain, float sat);
float velyx_tint_fade(float life, float delta, float duration);
float velyx_damage_strength(float intensity, float damage, bool scaled);
Capture velyx_capture_step(std::uint8_t remaining, bool requested, bool hideHud, bool hideUi);
Benchmark* velyx_benchmark_start();
Reading velyx_benchmark_sample(Benchmark*, float delta, int duration);
void velyx_benchmark_free(Benchmark*);
}

} // namespace velyx::utility
