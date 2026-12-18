#pragma once

#include <windows.h>
#include <cstdint>

namespace velyx::pacing {

// Matches client-core/src/pacing.rs. State is local to each native module and
// zero-initialized. Only the Rust side advances clocks and owns timer requests.
struct Limits {
    int game, background, menu, battery;
    bool matchDisplay, precise;
};

struct Timer { bool wanted, raised; };
struct Schedule {
    long long deadline;
    int fps;
    bool focused;
};

struct Pacer {
    Schedule schedule;
    uint64_t nextCheck;
    int refresh;
    Timer timer;
};

struct Tuner {
    uintptr_t originalMask;
    uint32_t originalPriority;
    Timer timer;
    bool priorityChanged, maskChanged;
};

struct Changes { bool priority, affinity, timer; };

struct Monitor {
    long long lastSample;
    uint64_t lastBusy;
    float cpu, ram;
    uint32_t threads;
};

struct Overlay {
    float micros, share;
    uint8_t severity;
};

static_assert(sizeof(Pacer) == 32 && sizeof(Tuner) == 16 && sizeof(Monitor) == 32);
static_assert(sizeof(Limits) == 20 && sizeof(Overlay) == 12 && sizeof(Changes) == 3);

extern "C" {
int velyx_pace(Pacer*, HWND, Limits);
Changes velyx_tune_process(Tuner*, uint8_t priority, uint8_t affinity, bool timer, HWND);
void velyx_tune_timer(Tuner*, HWND, bool battery);
void velyx_trim_idle_memory();
bool velyx_sample_process(Monitor*, float interval, bool cpu, bool ram, bool threads);
uint8_t velyx_video_memory_warning(uint64_t used, uint64_t budget, int warning);
Overlay velyx_overlay_cost(float previous, long long elapsed, long long rate, float dt, float speed);
}

} // namespace velyx::pacing
