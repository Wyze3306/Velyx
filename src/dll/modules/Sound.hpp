#pragma once

#include <cstdint>
#include <string>
#include <string_view>
#include <vector>

namespace velyx::sound {

// The short sounds the client makes itself. They are computed (client-core/src/sound.rs)
// and played by Windows, so they never touch the game's own audio.
enum class Tone : std::uint8_t { Soft, Click, Pop, Chime };

[[nodiscard]] std::vector<std::string> toneNames();
[[nodiscard]] Tone toneFromName(std::string_view name);

// Returns at once, from any thread. A sound asked for while another one plays follows
// it, and only the latest of those is kept.
void play(Tone tone, float volume);

}
