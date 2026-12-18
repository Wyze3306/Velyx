#include "Playtime.hpp"
#include "FeatureCore.hpp"

#include <algorithm>
#include <array>

#include "core/Log.hpp"
#include "core/Paths.hpp"
#include "dll/event/Events.hpp"

namespace velyx {
namespace {
feature::Timer* timer() {
    static const std::unique_ptr<feature::Timer, decltype(&feature::velyx_play_close)> state(
        feature::velyx_play_open(strings::toUtf8((Paths::stats() / "playtime.json").native()).c_str()),
        feature::velyx_play_close);
    return state.get();
}

void checkSave(bool ok) {
    if (!ok) Log::warn("Playtime", "Unable to update playtime.json. Check the original file.");
}
}

Playtime& Playtime::get() {
    static Playtime instance;
    return instance;
}

void Playtime::load() { (void)timer(); }
void Playtime::save() const { checkSave(feature::velyx_play_save(timer(), 0)); }
void Playtime::add(long long seconds) { checkSave(feature::velyx_play_save(timer(), seconds)); }

void Playtime::bind() {
    events().on<FrameEvent>(this, &Playtime::onFrame, EventPriority::Last);
    events().on<GameClosingEvent>(this, &Playtime::onGameClosing, EventPriority::First);
}

void Playtime::onFrame(FrameEvent& event) {
    checkSave(feature::velyx_play_frame(timer(), event.deltaSeconds));
}

void Playtime::onGameClosing(GameClosingEvent&) { save(); }
long long Playtime::uncommitted() const { return feature::velyx_play_totals(timer()).uncommitted; }
long long Playtime::today() const { return feature::velyx_play_totals(timer()).today; }
long long Playtime::thisWeek() const { return feature::velyx_play_totals(timer()).week; }
long long Playtime::total() const { return feature::velyx_play_totals(timer()).total; }
long long Playtime::busiestDaySeconds() const { return feature::velyx_play_totals(timer()).peak; }

std::vector<PlaytimeDay> Playtime::lastDays(int count) const {
    const auto size = static_cast<size_t>(std::clamp(count, 0, 400));
    static thread_local std::array<feature::Day, 400> rows{};
    feature::velyx_play_days(timer(), rows.data(), size);
    std::vector<PlaytimeDay> days;
    days.reserve(size);
    for (size_t i = 0; i < size; ++i) days.push_back({rows[i].date, rows[i].seconds});
    return days;
}

std::vector<MatchRecord> Playtime::matches(size_t limit) {
    // The History page is rendered every frame. Re-read only after a recorded match.
    static thread_local uint64_t revision = 0;
    static thread_local std::vector<MatchRecord> cache;
    const auto current = feature::matchRevision.load();
    if (revision != current) {
        cache.clear();
        if (const auto journal = feature::journal(Paths::stats() / "matches.json", false)) {
            feature::Entry row{};
            while (feature::velyx_journal_entry(journal.get(), cache.size(), &row)) {
                cache.push_back({row.server, row.timestamp, row.seconds, row.kills,
                                 row.deaths, row.blocks, row.average, row.low});
            }
        }
        revision = current;
    }
    return {cache.begin(), cache.begin() + static_cast<ptrdiff_t>(std::min(limit, cache.size()))};
}
} // namespace velyx
