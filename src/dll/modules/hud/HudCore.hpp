#pragma once

#include <cstdint>

// ABI of src/client-core/src/hud.rs. The adapter owns zero-initialized storage.
namespace velyx::hud {
struct Frames {
    float samples[1024];
    uint32_t cursor, count;
    float average, low, tenth, worst;
    int freezes;
    float since, p95;
};
struct Stability { int percent, spikes; };
struct Session {
    int64_t joinedMs;
    double blocks;
    float x, z;
    int kills, deaths;
    uint32_t tracking, joined;
};
struct Stopwatch {
    int64_t accumulated, started;
    uint32_t running;
};
struct Text { char bytes[32]; };

static_assert(sizeof(Frames) == 4132 && sizeof(Session) == 40 && sizeof(Stopwatch) == 24);
}

extern "C" {
void velyx_hud_frame(velyx::hud::Frames* state, float delta);
velyx::hud::Stability velyx_hud_stability(const velyx::hud::Frames* state, int fps);
void velyx_hud_join(velyx::hud::Session* state, int64_t now);
void velyx_hud_step(velyx::hud::Session* state, bool valid, float x, float z);
int64_t velyx_hud_seconds(int64_t start, int64_t now);
int64_t velyx_hud_leave(velyx::hud::Session* state, int64_t now);
void velyx_hud_timer_key(velyx::hud::Stopwatch* state, int64_t now, bool reset);
velyx::hud::Text velyx_hud_timer(const velyx::hud::Stopwatch* state, int64_t now, bool precise);
velyx::hud::Text velyx_hud_duration(int64_t seconds);
velyx::hud::Text velyx_hud_clock(uint16_t h, uint16_t m, uint16_t s, bool twelveHour, bool seconds);
velyx::hud::Text velyx_hud_date(uint16_t d, uint16_t m, uint16_t y);
velyx::hud::Text velyx_hud_memory(uint64_t bytes, bool gib);
velyx::hud::Text velyx_hud_speed(float speed, int decimals, bool kmh, bool ticks);
velyx::hud::Text velyx_hud_chunk(float x, float z);
uint8_t velyx_hud_verdict(bool connected, float ping, float loss, int stalls, float jitter);
}
