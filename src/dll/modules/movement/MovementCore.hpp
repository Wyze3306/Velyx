#pragma once

#include <cstdint>

// Plain values shared with client-core/src/movement.rs. The ABI carries no
// pointers to the game, its input buffers or any per-instance state.
namespace velyx::movement {
struct Turn { float yaw, pitch; };
struct ZoomFrame { float progress, scale; };
struct SprintFov { float factor, start, target, ticks; std::uint32_t running; };
struct SprintSettings { float boost, speed, threshold; std::uint32_t javaTiming; };
struct Motion { Turn remaining; float seconds; };
struct CameraFrame { Motion motion; Turn delta; };
struct Snap { Motion motion; float reverse; };
struct Keys { std::uint16_t first, second; };
static_assert(sizeof(Keys) == 4);
static_assert(sizeof(Turn) == 8 && sizeof(ZoomFrame) == 8);
static_assert(sizeof(SprintFov) == 20 && sizeof(SprintSettings) == 16);
static_assert(sizeof(Motion) == 12 && sizeof(CameraFrame) == 20 && sizeof(Snap) == 16);

extern "C" {
Turn velyx_sensitivity(Turn input, float horizontal, float vertical);
Turn velyx_smooth_turn(Turn previous, Turn input, float retention);
ZoomFrame velyx_zoom_frame(float progress, bool active, float dt, float smoothing, float amount);
float velyx_custom_fov(float fov, float target, bool absolute);
SprintFov velyx_sprint_fov(SprintFov state, SprintSettings settings, float dt,
                           bool valid, bool sprinting, float speed);
CameraFrame velyx_freelook(Motion motion, Turn input, float yawLimit);
CameraFrame velyx_camera_step(Motion motion, float dt);
Snap velyx_snap_press(Snap state, float angle, float duration, float calibration, bool reset);
std::uint16_t velyx_held_key(int key, bool focused, bool inMenu, bool pause, bool always,
                             bool sneak, bool valid);
Keys velyx_opposing_keys(int key, bool horizontal, bool vertical);
}
}
