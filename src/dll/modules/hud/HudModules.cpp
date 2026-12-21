#include "HudModules.hpp"

#include <windows.h>
#include <psapi.h>

#include <algorithm>
#include <chrono>
#include <cmath>
#include <format>
#include <mutex>

#include "HudCore.hpp"

#include "core/Strings.hpp"
#include "dll/Velyx.hpp"
#include "dll/feature/NetworkMonitor.hpp"
#include "dll/feature/Services.hpp"
#include "dll/hook/hooks/WindowHook.hpp"
#include "dll/module/ModuleManager.hpp"
#include "dll/modules/Phrase.hpp"
#include "dll/modules/hud/TextHud.hpp"
#include "dll/sdk/Game.hpp"
#include "dll/ui/Theme.hpp"

namespace velyx {
namespace {

constexpr const char* kUnknown = "--";

std::string formatCoordinate(float value, int decimals) {
    return strings::formatFloat(static_cast<double>(value), decimals);
}

class FpsHud final : public TextHud {
public:
    FpsHud()
        : TextHud("fps", "FPS", "Frames per second, with colour thresholds.",
                  {0.01f, 0.02f}, HudAnchor::TopLeft) {
        addTextSettings(true);

        settings.header("Thresholds");
        settings.toggle("colorThresholds", "Colour by performance", true);
        settings.intSlider("warnBelow", "Amber threshold", 60, 10, 240, "", " FPS");
        settings.intSlider("badBelow", "Red threshold", 30, 5, 120, "", " FPS");
        settings.toggle("showLows", "Show 1% lows", false);

        addKeywords({"fps", "frames", "performance", "framerate"});
    }

    std::vector<Row> rows() override {
        const auto& active = theme();
        const float fps = Velyx::get().fps();

        Color color = textColor();
        if (settings.value<bool>("colorThresholds", true)) {
            const int warn = settings.value<int>("warnBelow", 60);
            const int bad = settings.value<int>("badBelow", 30);
            if (fps < static_cast<float>(bad)) {
                color = active.danger;
            } else if (fps < static_cast<float>(warn)) {
                color = active.warning;
            }
        }

        std::vector<Row> result;
        result.push_back(Row{"FPS", std::to_string(static_cast<int>(std::round(fps))), color});

        if (settings.value<bool>("showLows", false)) {
            const float low = FrameStats::get().onePercentLow();
            result.push_back(Row{"1%", low > 0.f ? std::to_string(static_cast<int>(low)) : kUnknown,
                                 {}});
        }

        return result;
    }
};

class CpsHud final : public TextHud {
public:
    CpsHud()
        : TextHud("cps", "CPS", "Clicks per second, left and right.",
                  {0.01f, 0.08f}, HudAnchor::TopLeft) {
        addTextSettings(true);

        settings.header("Buttons");
        settings.toggle("showLeft", "Left click", true);
        settings.toggle("showRight", "Right click", false);
        settings.toggle("combined", "Merge onto one line", false);
        settings.toggle("showPeak", "Show the session best", false);

        addKeywords({"cps", "clicks", "mouse"});
    }

    std::vector<Row> rows() override {
        const ClickTracker& tracker = ClickTracker::get();
        const bool left = settings.value<bool>("showLeft", true);
        const bool right = settings.value<bool>("showRight", false);
        const bool peak = settings.value<bool>("showPeak", false);

        std::vector<Row> result;

        if (settings.value<bool>("combined", false) && left && right) {
            result.push_back(Row{"CPS", std::format("{} | {}", tracker.left(), tracker.right()), {}});
        } else {
            if (left) {
                result.push_back(Row{"CPS", std::to_string(tracker.left()), {}});
            }
            if (right) {
                result.push_back(Row{"CPS R", std::to_string(tracker.right()), {}});
            }
        }

        if (peak) {
            result.push_back(Row{"Max", std::to_string(std::max(tracker.leftPeak(),
                                                                tracker.rightPeak())), {}});
        }

        return result;
    }
};

class ClockHud final : public TextHud {
public:
    ClockHud()
        : TextHud("clock", "Clock", "System time, in the format you choose.",
                  {0.99f, 0.02f}, HudAnchor::TopRight) {
        addTextSettings(false);

        settings.header("Format");
        settings.dropdown("format", "Display", "24 h", {"24 h", "12 h", "With seconds"});
        settings.toggle("showDate", "Show the date", false);

        addKeywords({"time", "clock"});
    }

    std::vector<Row> rows() override {
        SYSTEMTIME now{};
        GetLocalTime(&now);
        const auto mode = settings.value<std::string>("format", "24 h");
        const auto clock = velyx_hud_clock(now.wHour, now.wMinute, now.wSecond,
                                           mode == "12 h", mode == "With seconds");
        std::vector<Row> result{Row{"", clock.bytes, {}}};
        if (settings.value<bool>("showDate", false)) {
            const auto date = velyx_hud_date(now.wDay, now.wMonth, now.wYear);
            result.push_back(Row{"", date.bytes, {}});
        }
        return result;
    }
};

class CoordinatesHud final : public TextHud {
public:
    CoordinatesHud()
        : TextHud("coordinates", "Coordinates", "Position, dimension and facing.",
                  {0.01f, 0.97f}, HudAnchor::BottomLeft) {
        markNeedsGame();
        addTextSettings(true);

        settings.header("Display");
        settings.intSlider("decimals", "Decimals", 0, 0, 3);
        settings.toggle("singleLine", "On a single line", true);
        settings.toggle("showNether", "Nether coordinates", false,
                        "Shows the value divided by 8.");
        settings.toggle("showDirection", "Direction", true);
        settings.toggle("showChunk", "Position in the chunk", false);

        addKeywords({"coords", "coordinates", "position", "xyz"});
    }

    bool relevantNow() const override { return sdk::game().player().valid; }

    std::vector<Row> rows() override {
        const auto& player = sdk::game().player();
        const int decimals = settings.value<int>("decimals", 0);

        if (!player.valid) return {Row{"XYZ", kUnknown, {}}};

        if (Privacy::get().hideCoordinates) return {Row{"XYZ", "•••", {}}};

        std::vector<Row> result;

        const std::string x = formatCoordinate(player.position.x, decimals);
        const std::string y = formatCoordinate(player.position.y, decimals);
        const std::string z = formatCoordinate(player.position.z, decimals);

        if (settings.value<bool>("singleLine", true)) {
            result.push_back(Row{"XYZ", std::format("{} {} {}", x, y, z), {}});
        } else {
            result.push_back(Row{"X", x, {}});
            result.push_back(Row{"Y", y, {}});
            result.push_back(Row{"Z", z, {}});
        }

        if (settings.value<bool>("showNether", false)) {
            result.push_back(Row{"Nether",
                                 std::format("{} {}", formatCoordinate(player.position.x / 8.f, 0),
                                             formatCoordinate(player.position.z / 8.f, 0)),
                                 {}});
        }

        if (settings.value<bool>("showChunk", false)) {
            const auto chunk = velyx_hud_chunk(player.position.x, player.position.z);
            result.push_back(Row{"Chunk", chunk.bytes, {}});
        }

        if (settings.value<bool>("showDirection", true)) {
            result.push_back(Row{"Facing", sdk::Game::compass(player.yaw), {}});
        }

        return result;
    }
};

class DirectionHud final : public TextHud {
public:
    DirectionHud()
        : TextHud("direction", "Direction", "A compass, in text.",
                  {0.5f, 0.03f}, HudAnchor::TopCenter) {
        markNeedsGame();
        addTextSettings(false);

        settings.header("Display");
        settings.toggle("longNames", "Full names", false);
        settings.toggle("showDegrees", "Show degrees", false);

        addKeywords({"compass", "direction", "north"});
    }

    bool relevantNow() const override { return sdk::game().player().valid; }

    std::vector<Row> rows() override {
        const auto& player = sdk::game().player();
        if (!player.valid) return {Row{"", kUnknown, {}}};

        const char* name = settings.value<bool>("longNames", false)
                               ? sdk::Game::compassLong(player.yaw)
                               : sdk::Game::compass(player.yaw);

        if (settings.value<bool>("showDegrees", false)) {
            return {Row{"", std::format("{} ({}°)", name,
                                        static_cast<int>(std::round(wrapAngle(player.yaw)))), {}}};
        }
        return {Row{"", name, {}}};
    }
};

class SpeedHud final : public TextHud {
public:
    SpeedHud()
        : TextHud("speed", "Speed", "Horizontal speed in blocks per second.",
                  {0.01f, 0.14f}, HudAnchor::TopLeft) {
        markNeedsGame();
        addTextSettings(true);

        settings.header("Unit");
        settings.dropdown("unit", "Unit", "b/s", {"b/s", "km/h", "b/tick"});
        settings.intSlider("decimals", "Decimals", 2, 0, 3);

        addKeywords({"speed", "bps"});
    }

    bool relevantNow() const override { return sdk::game().player().valid; }

    std::vector<Row> rows() override {
        if (!sdk::game().player().valid) return {Row{"Speed", kUnknown, {}}};

        const float blocksPerSecond = sdk::game().horizontalSpeed();
        const std::string unit = settings.value<std::string>("unit", "b/s");
        const int decimals = settings.value<int>("decimals", 2);

        const auto value = velyx_hud_speed(blocksPerSecond, decimals, unit == "km/h", unit == "b/tick");
        return {Row{"Speed", value.bytes, {}}};
    }
};

// The probe both readouts below lean on is held rather than switched: each of them
// asks for it while it is on screen and lets go when it is not, so two of them on at
// once means one probe, and the last one off is the one that stops it.
class ProbeHolder {
public:
    void want(bool probing) {
        if (probing == holding_) return;
        holding_ = probing;

        if (probing) {
            NetworkMonitor::get().acquireProbe();
        } else {
            NetworkMonitor::get().releaseProbe();
        }
    }

private:
    bool holding_ = false;
};

class PingHud final : public TextHud {
public:
    PingHud()
        : TextHud("ping", "Ping", "Latency to the server, measured here when the game will not say.",
                  {0.99f, 0.08f}, HudAnchor::TopRight) {
        markNeedsGame();
        mutablePermissions().network = true;
        addTextSettings(true);

        settings.header("Thresholds");
        settings.toggle("colorThresholds", "Colour by latency", true);
        settings.intSlider("warnAbove", "Amber threshold", 100, 20, 500, "", " ms");
        settings.intSlider("badAbove", "Red threshold", 200, 50, 1000, "", " ms");

        settings.header("Measuring");
        settings.toggle("measure", "Measure it here", true,
                        "Sends the server the same unconnected ping the server list sends, once "
                        "a second, and times the answer. Needs no signature pack, and is what "
                        "stands in when the game has no figure to give.");

        settings.find("measure")->onChange = [this] { applyProbe(); };

        addKeywords({"ping", "latency", "ms", "network", "rtt"});
    }

    void onEnable() override {
        NetworkMonitor::get().acquire();
        applyProbe();
    }

    void onDisable() override {
        probe_.want(false);
        NetworkMonitor::get().release();
    }

    bool relevantNow() const override {
        return sdk::game().world().multiplayer || NetworkMonitor::get().connected();
    }

    std::vector<Row> rows() override {
        // The game's own figure comes first where a signature pack provides one: that
        // is the session's view of the round trip, and the probe is only standing in
        // for it, never correcting it.
        float ping = sdk::game().world().ping;
        if (ping < 0.f) {
            const NetworkStats measured = NetworkMonitor::get().stats();
            if (measured.probeAnswered) ping = measured.ping;
        }

        if (ping < 0.f) return {Row{"Ping", kUnknown, {}}};

        Color color = textColor();
        if (settings.value<bool>("colorThresholds", true)) {
            const auto& active = theme();
            if (ping > static_cast<float>(settings.value<int>("badAbove", 200))) {
                color = active.danger;
            } else if (ping > static_cast<float>(settings.value<int>("warnAbove", 100))) {
                color = active.warning;
            } else {
                color = active.success;
            }
        }

        return {Row{"Ping", std::format("{} ms", static_cast<int>(ping)), color}};
    }

private:
    void applyProbe() { probe_.want(enabled() && settings.value<bool>("measure", true)); }

    ProbeHolder probe_;
};

class MemoryHud final : public TextHud {
public:
    MemoryHud()
        : TextHud("memory", "Memory", "Memory the game is using.",
                  {0.99f, 0.14f}, HudAnchor::TopRight) {
        addTextSettings(true);

        settings.header("Display");
        settings.dropdown("unit", "Unit", "MiB", {"MiB", "GiB"});

        addKeywords({"ram", "memory"});
    }

    std::vector<Row> rows() override {
        PROCESS_MEMORY_COUNTERS_EX counters{};
        if (!GetProcessMemoryInfo(GetCurrentProcess(),
                                  reinterpret_cast<PROCESS_MEMORY_COUNTERS*>(&counters),
                                  sizeof(counters))) {
            return {Row{"RAM", kUnknown, {}}};
        }

        const bool gib = settings.value<std::string>("unit", "MiB") == "GiB";
        return {Row{"RAM", velyx_hud_memory(counters.WorkingSetSize, gib).bytes, {}}};
    }
};

class IpDisplayHud final : public TextHud {
public:
    IpDisplayHud()
        : TextHud("ip_display", "Server address", "The server you are on, hideable for a stream.",
                  {0.5f, 0.97f}, HudAnchor::BottomCenter) {
        markNeedsGame();
        addTextSettings(false);
        addKeywords({"ip", "server", "address"});
    }

    bool relevantNow() const override { return sdk::game().world().multiplayer; }

    std::vector<Row> rows() override {
        const auto& world = sdk::game().world();
        if (world.serverAddress.empty()) return {Row{"", kUnknown, {}}};

        return {Row{"", Privacy::get().maskAddress(world.serverAddress), {}}};
    }
};

class AfkTimerHud final : public TextHud {
public:
    AfkTimerHud()
        : TextHud("afk_timer", "AFK timer", "Time since the last action.",
                  {0.5f, 0.1f}, HudAnchor::TopCenter) {
        addTextSettings(true);

        settings.header("Trigger");
        settings.intSlider("showAfter", "Show after", 30, 5, 600, "", " s");

        addKeywords({"afk", "idle"});
    }

    bool relevantNow() const override {
        return SessionStats::get().idleSeconds() >=
               static_cast<long long>(settings.value<int>("showAfter", 30));
    }

    std::vector<Row> rows() override {
        const long long idle = SessionStats::get().idleSeconds();
        return {Row{"AFK", velyx_hud_duration(idle).bytes, theme().warning}};
    }
};

class SessionStatsHud final : public TextHud {
public:
    SessionStatsHud()
        : TextHud("session_stats", "Session stats",
                  "Duration, distance travelled, kills and average FPS.",
                  {0.99f, 0.4f}, HudAnchor::MiddleRight) {
        markNeedsGame();
        addTextSettings(true);

        settings.header("Lines shown");
        settings.toggle("showTime", "Playtime", true);
        settings.toggle("showBlocks", "Blocks travelled", true);
        settings.toggle("showCombat", "Kills / deaths", true);
        settings.toggle("showFps", "Average FPS", true);
        settings.toggle("showClicks", "Total clicks", false);

        addKeywords({"stats", "session"});
    }

    std::vector<Row> rows() override {
        const SessionStats& stats = SessionStats::get();
        std::vector<Row> result;

        if (settings.value<bool>("showTime", true)) {
            result.push_back(Row{"Duration", velyx_hud_duration(stats.secondsPlayed()).bytes, {}});
        }
        if (settings.value<bool>("showBlocks", true)) {
            result.push_back(Row{"Blocks",
                                 strings::formatThousands(
                                     static_cast<long long>(stats.blocksTravelled())), {}});
        }
        if (settings.value<bool>("showCombat", true)) {
            result.push_back(Row{"K/D", std::format("{} / {}", stats.kills(), stats.deaths()), {}});
        }
        if (settings.value<bool>("showFps", true)) {
            const float average = FrameStats::get().average();
            result.push_back(Row{"Avg FPS",
                                 average > 0.f ? std::to_string(static_cast<int>(average))
                                               : kUnknown, {}});
        }
        if (settings.value<bool>("showClicks", false)) {
            result.push_back(Row{"Clicks",
                                 strings::formatThousands(ClickTracker::get().totalClicks()), {}});
        }

        return result;
    }
};

class StopwatchHud final : public TextHud {
public:
    StopwatchHud()
        : TextHud("stopwatch", "Stopwatch", "A manual stopwatch for practice.",
                  {0.5f, 0.15f}, HudAnchor::TopCenter) {
        addTextSettings(false);

        settings.header("Controls");
        settings.keybind("toggleKey", "Start / stop", Keybind{VK_F7});
        settings.keybind("resetKey", "Reset", Keybind{VK_F7, false, true});
        settings.toggle("showMilliseconds", "Milliseconds", true);

        always(&StopwatchHud::onKey);
        addKeywords({"stopwatch", "timer", "practice"});
    }

    std::vector<Row> rows() override {
        const bool precise = settings.value<bool>("showMilliseconds", true);
        hud::Stopwatch snapshot{};
        {
            std::scoped_lock lock(mutex_);
            snapshot = state_;
        }
        const auto text = velyx_hud_timer(&snapshot, nowMs(), precise);
        return {Row{"", text.bytes, snapshot.running ? theme().liveAccent() : textColor()}};
    }

private:
    static long long nowMs() {
        using namespace std::chrono;
        return duration_cast<milliseconds>(steady_clock::now().time_since_epoch()).count();
    }

    void onKey(KeyEvent& event) {
        if (!enabled() || !event.down || event.repeat) return;

        const Keybind toggleKey = settings.value<Keybind>("toggleKey", Keybind{});
        const Keybind resetKey = settings.value<Keybind>("resetKey", Keybind{});

        const auto matches = [&event](const Keybind& bind) {
            return bind.bound() && event.key == bind.key && event.shift == bind.shift &&
                   event.ctrl == bind.ctrl && event.alt == bind.alt;
        };
        const bool reset = matches(resetKey);
        if (!reset && !matches(toggleKey)) return;
        std::scoped_lock lock(mutex_);
        velyx_hud_timer_key(&state_, nowMs(), reset);
    }

    // Keyboard and presentation callbacks may run on different threads.
    std::mutex mutex_;
    hud::Stopwatch state_{};
};

class KeystrokesHud final : public HudModule {
public:
    KeystrokesHud()
        : HudModule("keystrokes", "Keystrokes", "Shows the movement keys and the clicks.",
                    {0.03f, 0.6f}, HudAnchor::MiddleLeft) {
        settings.header("Layout");
        settings.slider("keySize", "Key size", 30.f, 16.f, 60.f, "", "px");
        settings.slider("gap", "Spacing", 3.f, 0.f, 12.f, "", "px");
        settings.toggle("showMouse", "Mouse buttons", true);
        settings.toggle("showSpace", "Space bar", true);
        settings.toggle("showCps", "CPS on the buttons", true);

        settings.header("Colours");
        settings.color("idleColor", "Key released", palette::kPlate);
        settings.color("pressedColor", "Key pressed", palette::kLavender);
        settings.toggle("accentPressed", "Use the theme's accent", true);

        if (Setting* pressed = settings.find("pressedColor")) {
            pressed->visibleWhen = [this] { return !settings.value<bool>("accentPressed", true); };
        }
        if (Setting* cps = settings.find("showCps")) {
            cps->visibleWhen = [this] { return settings.value<bool>("showMouse", true); };
        }

        addKeywords({"keys", "keystrokes", "wasd", "clavier"});
    }

    Vec2 contentSize(Renderer& renderer) override {
        const float size = keySize();
        const float gap = settings.value<float>("gap", 3.f) * scale();

        float height = size * 2.f + gap;
        if (settings.value<bool>("showSpace", true)) height += size * 0.6f + gap;
        if (settings.value<bool>("showMouse", true)) height += size + gap;

        return {size * 3.f + gap * 2.f, height};
    }

    void drawContent(Renderer& renderer, const Rect& content) override {
        const float size = keySize();
        const float gap = settings.value<float>("gap", 3.f) * scale();
        const float radius = settings.value<float>("radius", 8.f) * 0.6f;

        const float left = content.left;
        float y = content.top;

        drawKey(renderer, Rect::fromSize(left + size + gap, y, size, size), "W", 'Z', radius);
        y += size + gap;

        drawKey(renderer, Rect::fromSize(left, y, size, size), "A", 'Q', radius);
        drawKey(renderer, Rect::fromSize(left + size + gap, y, size, size), "S", 'S', radius);
        drawKey(renderer, Rect::fromSize(left + (size + gap) * 2.f, y, size, size), "D", 'D',
                radius);
        y += size + gap;

        const float fullWidth = size * 3.f + gap * 2.f;

        if (settings.value<bool>("showSpace", true)) {
            const float height = size * 0.6f;
            drawKey(renderer, Rect::fromSize(left, y, fullWidth, height), "___", VK_SPACE, radius);
            y += height + gap;
        }

        if (settings.value<bool>("showMouse", true)) {
            const float half = (fullWidth - gap) * 0.5f;
            const bool showCps = settings.value<bool>("showCps", true);

            const std::string leftLabel =
                showCps ? std::to_string(ClickTracker::get().left()) : std::string(tr("LMB"));
            const std::string rightLabel =
                showCps ? std::to_string(ClickTracker::get().right()) : std::string(tr("RMB"));

            drawKey(renderer, Rect::fromSize(left, y, half, size), leftLabel, VK_LBUTTON, radius);
            drawKey(renderer, Rect::fromSize(left + half + gap, y, half, size), rightLabel,
                    VK_RBUTTON, radius);
        }
    }

private:
    [[nodiscard]] float keySize() const {
        return settings.value<float>("keySize", 30.f) * scale();
    }

    void drawKey(Renderer& renderer, const Rect& rect, const std::string& label, int virtualKey,
                 float radius) {
        const auto& active = theme();
        const bool down = WindowHook::isKeyDown(virtualKey);

        Animated& animation = animations_[virtualKey];
        animation.speed = active.motion(20.f);
        animation.to(down ? 1.f : 0.f);
        animation.update(renderer.delta());

        const Color idle = settings.value<Color>("idleColor", palette::kPlate);
        const Color pressed = settings.value<bool>("accentPressed", true)
                                  ? active.liveAccent()
                                  : settings.value<Color>("pressedColor", palette::kLavender);

        const Color background = lerp(idle, pressed, animation.value);
        renderer.fillRounded(rect, background, radius);

        FontSpec spec = fontFor(1.f, FontWeight::SemiBold);
        spec.size = rect.height() * 0.42f;
        spec.align = TextAlign::Center;
        spec.valign = TextVAlign::Middle;

        const Color foreground = lerp(textColor(), pressed.readableForeground(), animation.value);
        renderer.text(label, rect, foreground, spec);
    }

    std::unordered_map<int, Animated> animations_;
};

class FrameStabilityHud final : public TextHud {
public:
    FrameStabilityHud()
        : TextHud("frame_stability", "Frame stability",
                  "Frames within 5% of the target time, over the last 512 frames.",
                  {0.01f, 0.21f}, HudAnchor::TopLeft) {
        addTextSettings(true);
        settings.header("Display");
        settings.intSlider("target", "Target FPS", 60, 10, 500, "", " FPS");
        settings.toggle("showP95", "95th percentile frame time", true);
        settings.toggle("showSpikes", "Frames over twice the target time", false);
        addKeywords({"stability", "smoothness", "fps", "frametime", "stabilité", "fluidité"});
    }

    std::vector<Row> rows() override {
        const auto& frames = FrameStats::get().metrics();
        const int target = settings.value<int>("target", 60);
        const auto score = velyx_hud_stability(&frames, target);
        const auto label = std::format("{} FPS", target);
        if (score.percent < 0) return {Row{label, kUnknown, {}}};

        const auto& active = theme();
        const auto color = score.percent >= 95 ? active.success
                         : score.percent >= 80 ? active.warning : active.danger;
        std::vector<Row> result{Row{label, std::format("{} %", score.percent), color}};
        if (settings.value<bool>("showP95", true)) {
            result.push_back(Row{"P95", frames.p95 > 0.f ? std::format("{:.1f} ms", frames.p95)
                                                         : kUnknown, {}});
        }
        if (settings.value<bool>("showSpikes", false)) {
            result.push_back(Row{">2×", std::to_string(score.spikes), {}});
        }
        return result;
    }
};

class FpsGraphHud final : public HudModule {
public:
    FpsGraphHud()
        : HudModule("fps_graph", "FPS graph",
                    "Frame times, freezes and 1% lows over the last few seconds.",
                    {0.99f, 0.97f}, HudAnchor::BottomRight) {
        settings.header("Graph");
        settings.slider("width", "Width", 220.f, 80.f, 600.f, "", "px");
        settings.slider("height", "Height", 70.f, 30.f, 240.f, "", "px");
        settings.intSlider("samples", "Samples", 180, 30, 512);
        settings.toggle("fill", "Fill under the curve", true);
        settings.toggle("showTargetLine", "Reference line", true);
        settings.intSlider("target", "Target FPS", 60, 30, 360, "", " FPS");
        settings.toggle("showLegend", "Numbered legend", true);

        addKeywords({"graphique", "graph", "frametime", "lows", "performance"});
    }

    Vec2 contentSize(Renderer& renderer) override {
        const float legend = settings.value<bool>("showLegend", true)
                                 ? fontFor().size * 1.3f
                                 : 0.f;
        return {settings.value<float>("width", 220.f) * scale(),
                settings.value<float>("height", 70.f) * scale() + legend};
    }

    void drawContent(Renderer& renderer, const Rect& content) override {
        const auto& active = theme();
        const FrameStats& stats = FrameStats::get();
        const auto& history = stats.history();

        const bool showLegend = settings.value<bool>("showLegend", true);
        const float legendHeight = showLegend ? fontFor().size * 1.3f : 0.f;
        const Rect plot{content.left, content.top, content.right, content.bottom - legendHeight};

        if (history.size() < 2) {
            FontSpec spec = fontFor();
            spec.align = TextAlign::Center;
            spec.valign = TextVAlign::Middle;
            renderer.text("Measuring…", plot, textColor().fade(0.6f), spec);
            return;
        }

        const auto sampleCount =
            std::min<size_t>(history.size(),
                             static_cast<size_t>(settings.value<int>("samples", 180)));
        const size_t first = history.size() - sampleCount;

        float worst = 8.f;
        for (size_t i = first; i < history.size(); ++i) worst = std::max(worst, history[i]);
        worst *= 1.15f;

        auto& points = graph_;
        points.clear();
        points.reserve(sampleCount + 2);

        for (size_t i = first; i < history.size(); ++i) {
            const float t = static_cast<float>(i - first) / static_cast<float>(sampleCount - 1);
            const float x = plot.left + t * plot.width();
            const float y = plot.bottom - (history[i] / worst) * plot.height();
            points.push_back({x, clamp(y, plot.top, plot.bottom)});
        }

        if (settings.value<bool>("fill", true)) {
            points.push_back({plot.right, plot.bottom});
            points.push_back({plot.left, plot.bottom});
            renderer.fillPolygon(points, active.liveAccent().fade(0.18f));
            points.resize(sampleCount);
        }

        if (settings.value<bool>("showTargetLine", true)) {
            const float targetMs = 1000.f / static_cast<float>(settings.value<int>("target", 60));
            const float y = plot.bottom - (targetMs / worst) * plot.height();
            if (y > plot.top && y < plot.bottom) {
                renderer.line({plot.left, y}, {plot.right, y}, active.textMuted.fade(0.45f), 1.f);
            }
        }

        renderer.polyline(points, active.liveAccent(), 1.6f);

        if (showLegend) {
            FontSpec spec = fontFor(0.85f, FontWeight::Medium);
            const Rect legend{content.left, plot.bottom, content.right, content.bottom};

            const auto whole = [](float value) { return std::to_string(static_cast<int>(value)); };
            const std::string text = phrase(
                "avg {}  ·  1% {}  ·  0.1% {}  ·  freezes {}",
                {whole(stats.average()), whole(stats.onePercentLow()),
                 whole(stats.pointOnePercentLow()), std::to_string(stats.freezes())});

            renderer.text(text, legend, textColor().fade(0.75f), spec);
        }
    }

private:
    std::vector<Vec2> graph_;
};

// Everything a connection can be wrong in, told apart. A steady two hundred and a
// jumpy forty read the same on a ping readout and mean opposite things: one is
// distance, which nothing on this machine can shorten, and the other is a line that
// is dropping and stalling, which is worth doing something about. The stalls and the
// traffic are counted off the datagrams themselves and survive a server that ignores
// probes; the round trip and the loss come from the probe and say so when they cannot.
class ServerMonitorHud final : public TextHud {
public:
    ServerMonitorHud()
        : TextHud("server_monitor", "Server monitor",
                  "Round trip, jitter, loss, stalls and what the connection is carrying.",
                  {0.99f, 0.2f}, HudAnchor::TopRight) {
        markNeedsGame();
        mutablePermissions().network = true;
        addTextSettings(true);

        settings.header("Lines shown");
        settings.toggle("showPing", "Round trip", true);
        settings.toggle("showJitter", "Jitter", true);
        settings.toggle("showLoss", "Packet loss", true);
        settings.toggle("showStalls", "Stalls", true);
        settings.toggle("showTraffic", "Traffic", false);
        settings.toggle("showPlayers", "Players online", false);
        settings.toggle("showStability", "Verdict", true);

        settings.header("Measuring");
        settings.toggle("measure", "Probe the server", true,
                        "One unconnected ping a second, the same one the server list sends. "
                        "Without it only the stalls and the traffic can be measured.");
        settings.slider("interval", "Probe every", 1.f, 0.25f, 5.f, "", " s");
        settings.slider("stallAbove", "Count a silence over", 200.f, 50.f, 2000.f, "", " ms");

        settings.find("measure")->onChange = [this] { applyProbe(); };
        settings.find("interval")->onChange = [this] { applySettings(); };
        settings.find("stallAbove")->onChange = [this] { applySettings(); };

        settings.find("interval")->visibleWhen = [this] {
            return settings.value<bool>("measure", true);
        };

        addKeywords({"server", "network", "lag", "jitter", "loss", "stall", "packets", "ping"});
    }

    void onEnable() override {
        NetworkMonitor::get().acquire();
        applySettings();
        applyProbe();
    }

    void onDisable() override {
        probe_.want(false);
        NetworkMonitor::get().release();
    }

    bool relevantNow() const override {
        return sdk::game().world().multiplayer || NetworkMonitor::get().connected();
    }

    std::vector<Row> rows() override {
        const NetworkStats measured = NetworkMonitor::get().stats();
        const auto& active = theme();

        std::vector<Row> result;

        const float ping = pingOf(measured);

        if (settings.value<bool>("showPing", true)) {
            result.push_back(Row{"Ping",
                                 ping < 0.f ? kUnknown : std::format("{} ms", static_cast<int>(ping)),
                                 ping < 0.f            ? textColor()
                                 : ping > 200.f        ? active.warning
                                                       : active.success});
        }

        if (settings.value<bool>("showJitter", true)) {
            const Color color = measured.jitter < 0.f  ? textColor()
                                : measured.jitter > 30.f ? active.danger
                                : measured.jitter > 12.f ? active.warning
                                                         : active.success;
            result.push_back(Row{"Jitter",
                                 measured.jitter < 0.f
                                     ? kUnknown
                                     : std::format("{} ms", static_cast<int>(measured.jitter)),
                                 color});
        }

        if (settings.value<bool>("showLoss", true)) {
            // A server that has never answered a probe is not losing packets; it is a
            // server the probe cannot reach, which is a different thing and is said so.
            result.push_back(Row{"Loss",
                                 measured.loss < 0.f
                                     ? (measured.connected ? "no answer" : kUnknown)
                                     : std::format("{} %",
                                                   strings::formatFloat(measured.loss * 100.f, 1)),
                                 measured.loss > 0.02f ? active.danger : textColor()});
        }

        if (settings.value<bool>("showStalls", true)) {
            const Color color = measured.stalls >= 3   ? active.danger
                                : measured.stalls >= 1 ? active.warning
                                                       : textColor();
            result.push_back(Row{"Stalls",
                                 measured.worstGap < 0.f
                                     ? std::format("{}", measured.stalls)
                                     : std::format("{}  worst {} ms", measured.stalls,
                                                   static_cast<int>(measured.worstGap)),
                                 color});
        }

        if (settings.value<bool>("showTraffic", false)) {
            result.push_back(Row{"In", std::format("{}/s  {} KiB/s",
                                                   static_cast<int>(measured.inboundPerSecond),
                                                   strings::formatFloat(
                                                       measured.inboundKibPerSecond, 1)),
                                 {}});
            result.push_back(Row{"Out", std::format("{}/s  {} KiB/s",
                                                    static_cast<int>(measured.outboundPerSecond),
                                                    strings::formatFloat(
                                                        measured.outboundKibPerSecond, 1)),
                                 {}});
        }

        if (settings.value<bool>("showPlayers", false)) {
            result.push_back(Row{"Players",
                                 measured.playersOnline < 0
                                     ? kUnknown
                                     : std::format("{} / {}", measured.playersOnline,
                                                   measured.playerLimit),
                                 {}});
        }

        if (settings.value<bool>("showStability", true)) {
            const auto [label, color] = verdict(measured, ping, active);
            result.push_back(Row{"Connection", label, color});
        }

        return result;
    }

private:
    static float pingOf(const NetworkStats& measured) {
        const float reported = sdk::game().world().ping;
        if (reported >= 0.f) return reported;
        return measured.probeAnswered ? measured.ping : -1.f;
    }

    // The order matters more than the wording: what is worth naming is whichever fault
    // the player can act on, and distance is the only one on the list that they cannot.
    static std::pair<const char*, Color> verdict(const NetworkStats& measured, float ping,
                                                 const Theme& active) {
        switch (velyx_hud_verdict(measured.connected, ping, measured.loss,
                                  measured.stalls, measured.jitter)) {
            case 1: return {"Losing packets", active.danger};
            case 2: return {"Stuttering", active.danger};
            case 3: return {"Jumpy", active.warning};
            case 4: return {"Occasional stall", active.warning};
            case 5: return {"Far away", active.warning};
            case 6: return {"Good", active.success};
            default: return {kUnknown, Color{}};
        }
    }

    void applySettings() {
        NetworkMonitor& monitor = NetworkMonitor::get();
        monitor.setProbeInterval(settings.value<float>("interval", 1.f));
        monitor.setStallThreshold(settings.value<float>("stallAbove", 200.f));
    }

    void applyProbe() { probe_.want(enabled() && settings.value<bool>("measure", true)); }

    ProbeHolder probe_;
};

class ArmourHud final : public TextHud {
public:
    ArmourHud()
        : TextHud("armour", "Armour", "Armour points and health.",
                  {0.5f, 0.9f}, HudAnchor::BottomCenter) {
        markNeedsGame();
        addTextSettings(true);

        settings.header("Lines shown");
        settings.toggle("showHealth", "Health", true);
        settings.toggle("showArmour", "Armour points", true);
        settings.toggle("showHunger", "Food", false);

        addKeywords({"armour", "armor", "health"});
    }

    bool relevantNow() const override { return sdk::game().player().valid; }

    std::vector<Row> rows() override {
        const auto& player = sdk::game().player();
        const auto& active = theme();

        if (!player.valid) return {Row{"Health", kUnknown, {}}};

        std::vector<Row> result;

        if (settings.value<bool>("showHealth", true)) {
            const float ratio = player.maxHealth > 0.f ? player.health / player.maxHealth : 1.f;
            const Color color = ratio < 0.3f ? active.danger
                                : ratio < 0.6f ? active.warning
                                               : textColor();
            result.push_back(Row{"Health",
                                 std::format("{:.0f} / {:.0f}", player.health, player.maxHealth),
                                 color});
        }

        if (settings.value<bool>("showArmour", true)) {
            result.push_back(Row{"Armour", std::to_string(player.armourPoints), {}});
        }

        if (settings.value<bool>("showHunger", false)) {
            result.push_back(Row{"Hunger", std::format("{:.0f}", player.hunger), {}});
        }

        return result;
    }
};

}

bool placingHud() {
    const Module* editor = modules().find("hud_editor");
    return editor && editor->enabled();
}

void registerHudModules(ModuleManager& manager) {
    manager.add<FpsHud>();
    manager.add<CpsHud>();
    manager.add<ClockHud>();
    manager.add<CoordinatesHud>();
    manager.add<DirectionHud>();
    manager.add<SpeedHud>();
    manager.add<PingHud>();
    manager.add<MemoryHud>();
    manager.add<IpDisplayHud>();
    manager.add<AfkTimerHud>();
    manager.add<SessionStatsHud>();
    manager.add<StopwatchHud>();
    manager.add<KeystrokesHud>();
    manager.add<FpsGraphHud>();
    manager.add<FrameStabilityHud>();
    manager.add<ServerMonitorHud>();
    manager.add<ArmourHud>();
}

}
