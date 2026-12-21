#include "Sound.hpp"

#include <windows.h>
#include <mmsystem.h>

#include <algorithm>
#include <array>
#include <atomic>
#include <cmath>

#include "core/Log.hpp"
#include "dll/Velyx.hpp"

extern "C" size_t velyx_sound_wave(std::uint8_t tone, float volume, std::uint8_t* out,
                                   size_t capacity);

namespace velyx::sound {
namespace {

constexpr std::array<const char*, 4> kNames{"Soft", "Click", "Pop", "Chime"};

// The tone above, the volume in thousandths below. Never zero while one is wanted.
std::atomic<std::uint32_t> g_wanted{0};
std::atomic<bool> g_playing{false};

void playNow(std::uint32_t wanted) {
    const auto tone = static_cast<std::uint8_t>(wanted >> 16);
    const float volume = static_cast<float>(wanted & 0xffff) / 1000.f;

    std::vector<std::uint8_t> file(velyx_sound_wave(tone, volume, nullptr, 0));
    if (file.empty() || velyx_sound_wave(tone, volume, file.data(), file.size()) == 0) return;

    // Synchronous, because Windows reads the samples from this buffer as it plays them.
    if (PlaySoundA(reinterpret_cast<const char*>(file.data()), nullptr,
                   SND_MEMORY | SND_SYNC | SND_NODEFAULT)) {
        return;
    }
    static std::atomic<bool> said{false};
    if (!said.exchange(true)) Log::warn("Sound", "Windows did not play the sound");
}

void CALLBACK work(PTP_CALLBACK_INSTANCE, void*) {
    do {
        while (const std::uint32_t wanted = g_wanted.exchange(0)) {
            try {
                playNow(wanted);
            } catch (...) {
                // Out of memory for a click: silence, and nothing worse.
            }
        }
        g_playing.store(false);
        // One may have been asked for between the last look and the line above.
    } while (g_wanted.load() != 0 && !g_playing.exchange(true));
}

}

std::vector<std::string> toneNames() { return {kNames.begin(), kNames.end()}; }

Tone toneFromName(std::string_view name) {
    const auto found = std::ranges::find(kNames, name);
    return found == kNames.end() ? Tone::Soft : static_cast<Tone>(found - kNames.begin());
}

void play(Tone tone, float volume) {
    const auto level = static_cast<std::uint32_t>(
        std::lround(std::clamp(std::isfinite(volume) ? volume : 0.f, 0.f, 1.f) * 1000.f));
    if (level == 0) return;

    g_wanted.store(static_cast<std::uint32_t>(tone) << 16 | level);
    if (g_playing.exchange(true)) return;

    // The library reference keeps the client from being unloaded under a sound that is
    // still playing when it is ejected.
    TP_CALLBACK_ENVIRON environment;
    InitializeThreadpoolEnvironment(&environment);
    SetThreadpoolCallbackRunsLong(&environment);
    if (HMODULE self = Velyx::get().moduleHandle()) {
        SetThreadpoolCallbackLibrary(&environment, self);
    }
    if (!TrySubmitThreadpoolCallback(work, nullptr, &environment)) g_playing.store(false);
    DestroyThreadpoolEnvironment(&environment);
}

}
