#include "Services.hpp"

#include <windows.h>

#include <chrono>

#include "core/Log.hpp"
#include "core/Paths.hpp"
#include "dll/feature/Playtime.hpp"
#include "dll/sdk/Game.hpp"

namespace velyx {
namespace {

constexpr const char* kLog = "Services";
long long nowMs() {
    using namespace std::chrono;
    return duration_cast<milliseconds>(steady_clock::now().time_since_epoch()).count();
}

}

ClickTracker& ClickTracker::get() {
    static ClickTracker instance;
    return instance;
}

void ClickTracker::bind() {
    events().on<KeyEvent>(this, &ClickTracker::onKey, EventPriority::Last);
    events().on<FrameEvent>(this, &ClickTracker::onFrame, EventPriority::First);
}

void ClickTracker::onKey(KeyEvent& event) {
    if (!event.down || event.repeat) return;

    if (event.key == VK_LBUTTON || event.key == VK_RBUTTON) {
        feature::velyx_click_record(event.key == VK_RBUTTON, nowMs());
    }
}

void ClickTracker::onFrame(FrameEvent&) {
    summary_ = feature::velyx_click_snapshot(nowMs(), false);
}

void ClickTracker::reset() {
    summary_ = feature::velyx_click_snapshot(nowMs(), true);
}

FrameStats& FrameStats::get() {
    static FrameStats instance;
    return instance;
}

void FrameStats::bind() {
    events().on<FrameEvent>(this, &FrameStats::onFrame, EventPriority::First);
}

void FrameStats::onFrame(FrameEvent& event) {
    velyx_hud_frame(&frames_, event.deltaSeconds);
}

void FrameStats::reset() { frames_ = {}; }

SessionStats& SessionStats::get() {
    static SessionStats instance;
    return instance;
}

void SessionStats::bind() {
    startedAtMs_ = nowMs();
    lastInputMs_ = startedAtMs_;

    events().on<FrameEvent>(this, &SessionStats::onFrame, EventPriority::Last);
    events().on<KeyEvent>(this, &SessionStats::onKey, EventPriority::Last);
    events().on<MouseEvent>(this, &SessionStats::onMouse, EventPriority::Last);
    events().on<WorldJoinEvent>(this, &SessionStats::onJoin);
    events().on<WorldLeaveEvent>(this, &SessionStats::onLeave);
    events().on<DeathEvent>(this, &SessionStats::onDeath);
}

long long SessionStats::secondsPlayed() const { return velyx_hud_seconds(startedAtMs_, nowMs()); }

long long SessionStats::idleSeconds() const { return velyx_hud_seconds(lastInputMs_.load(), nowMs()); }

long long SessionStats::secondsIdle() const { return idleSeconds(); }

void SessionStats::onFrame(FrameEvent& event) {
    const auto& player = sdk::game().player();
    velyx_hud_step(&session_, player.valid, player.position.x, player.position.z);
}

void SessionStats::onKey(KeyEvent& event) {
    if (event.down) lastInputMs_ = nowMs();
}

void SessionStats::onMouse(MouseEvent& event) {
    if (event.action != MouseAction::Move) lastInputMs_ = nowMs();
}

void SessionStats::onJoin(WorldJoinEvent& event) {
    velyx_hud_join(&session_, nowMs());
    server_ = event.serverAddress.empty() ? event.worldName : event.serverAddress;
}

void SessionStats::onLeave(WorldLeaveEvent& event) { flush(); }

void SessionStats::onDeath(DeathEvent& event) { addDeath(); }

void SessionStats::flush() {
    const auto match = session_;
    const long long durationSeconds = velyx_hud_leave(&session_, nowMs());
    if (durationSeconds == 0) return;

    const auto server = Privacy::get().maskAddress(server_);
    feature::Entry row{0, durationSeconds, server.c_str(), "", match.kills, match.deaths,
                       static_cast<float>(match.blocks), FrameStats::get().average(),
                       FrameStats::get().onePercentLow()};
    const auto path = strings::toUtf8((Paths::stats() / "matches.json").native());
    if (feature::velyx_journal_append(path.c_str(), false, &row)) {
        ++feature::matchRevision;
    } else {
        Log::warn(kLog, "Cannot update matches.json. Check the original file.");
    }
}

Privacy& Privacy::get() {
    static Privacy instance;
    return instance;
}

std::string Privacy::maskAddress(const std::string& address) const {
    return hideServerAddress && !address.empty()
        ? feature::take(feature::velyx_mask(address.c_str(), false)) : address;
}

std::string Privacy::maskName(const std::string& name) const {
    return hidePlayerName && !name.empty()
        ? feature::take(feature::velyx_mask(name.c_str(), true)) : name;
}

void bindServices() {
    ClickTracker::get().bind();
    FrameStats::get().bind();
    SessionStats::get().bind();

    Log::debug(kLog, "services bound");
}

}
