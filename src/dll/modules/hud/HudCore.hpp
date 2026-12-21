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
struct Pad { float x, y; };

// Time since the last break, in monotonic milliseconds: habits.rs.
struct Rest {
    int64_t last, played, snoozed, shown;
    uint32_t visible, running;
};
struct RestRules { int64_t interval, pause, snooze, show; };
struct RestView {
    int64_t played, remaining;
    bool visible, fired;
};

static_assert(sizeof(Frames) == 4132 && sizeof(Session) == 40 && sizeof(Stopwatch) == 24);
static_assert(sizeof(Rest) == 40 && sizeof(RestRules) == 32 && sizeof(RestView) == 24);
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
velyx::hud::Text velyx_hud_block(float x, float y, float z);
velyx::hud::Text velyx_hud_chunk_at(float x, float z);
// South, west, north, east from zero; anything else is not a direction.
uint8_t velyx_hud_facing(float yaw);
void velyx_hud_pad(velyx::hud::Pad* pad, float yaw, float pitch, float delta, float gain);
velyx::hud::RestView velyx_rest_step(velyx::hud::Rest* rest, int64_t now, int64_t idle, bool busy,
                                     velyx::hud::RestRules rules);
void velyx_rest_snooze(velyx::hud::Rest* rest, velyx::hud::RestRules rules);
// The new count, or -1 when the file cannot be read or written.
int64_t velyx_tally(const char* path, const char* name, int32_t change, bool reset);
uint8_t velyx_hud_verdict(bool connected, float ping, float loss, int stalls, float jitter);
}
