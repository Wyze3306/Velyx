#include "Clips.hpp"
#include "FeatureCore.hpp"

#include <algorithm>
#include <mutex>

#include "core/Log.hpp"
#include "core/Paths.hpp"
#include "dll/feature/Services.hpp"
#include "dll/sdk/Game.hpp"

namespace velyx {
namespace {
std::filesystem::path clipsFile() { return Paths::stats() / "clips.json"; }
}

Clips& Clips::get() {
    static Clips instance;
    return instance;
}

Clips::Clips() { load(); }

void Clips::load() {
    const std::lock_guard lock(mutex_);
    const auto journal = feature::journal(clipsFile(), true);
    if (!journal) {
        Log::warn("Clips", "Cannot read clips.json");
        return;
    }
    markers_.clear();
    feature::Entry row{};
    while (feature::velyx_journal_entry(journal.get(), markers_.size(), &row)) {
        markers_.push_back({row.timestamp, row.seconds, row.server, row.note});
    }
}

ClipMarker Clips::mark(std::string note) {
    const auto& world = sdk::game().world();
    const auto server = Privacy::get().maskAddress(
        world.serverAddress.empty() ? world.worldName : world.serverAddress);
    feature::Entry row{0, SessionStats::get().secondsPlayed(), server.c_str(), note.c_str()};
    const std::lock_guard lock(mutex_);
    const bool saved = feature::velyx_journal_append(
        strings::toUtf8(clipsFile().native()).c_str(), true, &row);
    ClipMarker marker{row.timestamp, row.seconds, server, std::move(note)};
    if (!saved) Log::warn("Clips", "Cannot update clips.json. Marker kept for this session.");
    if (markers_.size() == 500) markers_.erase(markers_.begin());
    markers_.push_back(marker);
    return marker;
}

std::vector<ClipMarker> Clips::all() const {
    const std::lock_guard lock(mutex_);
    return markers_;
}

std::vector<ClipMarker> Clips::recent(size_t limit) const {
    const std::lock_guard lock(mutex_);
    const auto count = static_cast<ptrdiff_t>(std::min(limit, markers_.size()));
    return {markers_.rbegin(), markers_.rbegin() + count};
}

void Clips::clear() {
    const std::lock_guard lock(mutex_);
    if (feature::velyx_clips_clear(strings::toUtf8(clipsFile().native()).c_str())) {
        markers_.clear();
    } else {
        Log::warn("Clips", "Cannot clear clips.json");
    }
}
} // namespace velyx
