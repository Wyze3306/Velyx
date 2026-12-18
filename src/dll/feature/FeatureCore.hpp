#pragma once

#include <atomic>
#include <cstddef>
#include <cstdint>
#include <filesystem>
#include <memory>
#include <string>

#include "core/Strings.hpp"

// Rust-owned storage in features.rs. Journal strings are borrowed until close.
namespace velyx::feature {
struct Timer;
struct Journal;

struct Totals {
    int64_t today, week, total, peak, uncommitted;
};
struct Day {
    int64_t seconds;
    char date[11];
};
struct Entry {
    int64_t timestamp, seconds;
    const char* server;
    const char* note;
    int32_t kills, deaths;
    float blocks, average, low;
};
struct ClickSummary {
    int64_t total;
    int32_t count[2], peak[2];
};
static_assert(sizeof(Totals) == 40 && sizeof(Day) == 24);
static_assert(sizeof(Entry) == 56 && sizeof(ClickSummary) == 24);

extern "C" {
void velyx_feature_free(char*);
Timer* velyx_play_open(const char* path);
void velyx_play_close(Timer*);
bool velyx_play_frame(const Timer*, float delta);
bool velyx_play_save(const Timer*, int64_t add);
Totals velyx_play_totals(const Timer*);
void velyx_play_days(const Timer*, Day*, size_t count);
Journal* velyx_journal_open(const char* path, bool clips);
void velyx_journal_close(Journal*);
bool velyx_journal_entry(const Journal*, size_t index, Entry* out);
bool velyx_journal_append(const char* path, bool clips, Entry*);
bool velyx_clips_clear(const char* path);
void velyx_click_record(bool right, int64_t time);
ClickSummary velyx_click_snapshot(int64_t now, bool reset);
char* velyx_mask(const char* input, bool name);
int velyx_compare_versions(const char*, const char*);
char* velyx_select_release(const char* data, size_t length, const char* channel, const char* installed);
char* velyx_gallery(const char* path, size_t limit);
bool velyx_capture_bgra(const uint8_t* source, size_t pitch, uint8_t* dst, size_t width, size_t height);
bool velyx_clipboard_copy(const char* input, size_t size);
char* velyx_clipboard_read();
}

inline std::string take(char* data) {
    std::unique_ptr<char, decltype(&velyx_feature_free)> owner(data, velyx_feature_free);
    return data ? data : "";
}

inline auto journal(const std::filesystem::path& file, bool clips) {
    return std::unique_ptr<Journal, decltype(&velyx_journal_close)>(
        velyx_journal_open(strings::toUtf8(file.native()).c_str(), clips), velyx_journal_close);
}

inline std::atomic_uint64_t matchRevision{1};
} // namespace velyx::feature
