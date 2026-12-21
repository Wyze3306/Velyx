#include "HudModules.hpp"

#include <windows.h>
#include <psapi.h>

#include <algorithm>
#include <array>
#include <atomic>
#include <charconv>
#include <chrono>
#include <cmath>
#include <cstdint>
#include <format>
#include <string>
#include <vector>

#include <velyx/Version.hpp>

#include "HudCore.hpp"
#include "core/Lang.hpp"
#include "core/Paths.hpp"
#include "core/Strings.hpp"
#include "dll/Velyx.hpp"
#include "dll/feature/NetworkMonitor.hpp"
#include "dll/feature/Playtime.hpp"
#include "dll/feature/Services.hpp"
#include "dll/hook/hooks/WindowHook.hpp"
#include "dll/memory/Signatures.hpp"
#include "dll/module/ModuleManager.hpp"
#include "dll/modules/Phrase.hpp"
#include "dll/modules/Sound.hpp"
#include "dll/sdk/Entities.hpp"
#include "dll/sdk/Game.hpp"
#include "dll/sdk/Signals.hpp"
#include "dll/ui/Notifications.hpp"
#include "dll/ui/Theme.hpp"

namespace velyx {
namespace {

long long nowMs() {
    using namespace std::chrono;
    return duration_cast<milliseconds>(steady_clock::now().time_since_epoch()).count();
}

bool matches(const Keybind& bind, const KeyEvent& event) {
    return bind.bound() && event.key == bind.key && event.ctrl == bind.ctrl &&
           event.shift == bind.shift && event.alt == bind.alt;
}

// A pack may find the player and still not know where it keeps one of these. The value
// is then a zero that means nothing.
bool positionKnown() {
    return sdk::game().player().valid && sig::offset("Actor::position") >= 0;
}
bool rotationKnown() {
    return sdk::game().player().valid && sig::offset("Actor::rotation") >= 0;
}

// A kill is one of the player's hits, on an entity whose health is then seen to run out.
bool killsKnown() {
    return sdk::game().player().valid && sdk::Signals::attackReady() &&
           sdk::Signals::hurtReady() && sdk::Entities::packSeesActors();
}

// Everything worth knowing in one block, the way Java's F3 screen does it. A line whose
// figure cannot be had is left out: a zero in its place would be taken for an answer.
class DebugOverlay final : public HudModule {
public:
    DebugOverlay()
        : HudModule("debug_overlay", "Debug overlay",
                    "FPS, position, chunk, facing, session and memory in one block. F3 by default.",
                    {0.01f, 0.2f}, HudAnchor::TopLeft) {
        keybind() = Keybind{VK_F3, false, false, false, Keybind::Mode::Toggle};
        if (Setting* size = settings.find("fontSize")) size->value = size->fallback = 13.f;

        settings.header("Lines shown");
        for (const auto& line : kLines) settings.toggle(line.id, line.label, true, line.note);

        settings.header("Display");
        settings.intSlider("decimals", "Decimals", 3, 0, 3);
        settings.toggle("labelAccent", "Labels in the accent colour", true);
        settings.toggle("monospace", "Fixed-width digits", true,
                        "The columns stay still while the numbers move.");

        addKeywords({"debug", "f3", "java", "coordinates", "chunk", "fps", "overlay"});
    }

    void onEnable() override { sinceSample_ = 1.f; }

    Vec2 contentSize(Renderer& renderer) override {
        sample(renderer.delta());
        collect();
        if (rows_.empty()) return {};

        const FontSpec font = rowFont();
        labelWidth_ = 0.f;
        float value = 0.f;
        float title = 0.f;
        for (const Row& row : rows_) {
            const float width = renderer.measure(row.value, font).x;
            if (row.label.empty()) {
                title = std::max(title, width);
                continue;
            }
            labelWidth_ = std::max(labelWidth_, renderer.measure(row.label, labelFont()).x);
            value = std::max(value, width);
        }
        labelWidth_ = std::ceil(labelWidth_ + font.size * 0.9f);
        lineHeight_ = std::ceil(font.size * 1.4f);

        // In steps, or the block would breathe with every digit gained and lost.
        const float step = font.size * 2.f;
        const float width = std::ceil(std::max(title, labelWidth_ + value) / step) * step;
        return {width, lineHeight_ * static_cast<float>(rows_.size())};
    }

    void drawContent(Renderer& renderer, const Rect& content) override {
        const Color text = textColor();
        const Color label = settings.value<bool>("labelAccent", true) ? theme().liveAccent()
                                                                      : text.fade(0.65f);
        const bool shadow = settings.value<bool>("textShadow", false);
        const auto draw = [&](const std::string& what, const Rect& at, const Color& tint,
                              const FontSpec& font) {
            if (shadow) renderer.textShadowed(what, at, tint, font);
            else renderer.text(what, at, tint, font);
        };

        const FontSpec values = rowFont();
        const FontSpec labels = labelFont();
        float y = content.top;
        for (const Row& row : rows_) {
            const float bottom = y + lineHeight_;
            if (row.label.empty()) {
                draw(row.value, {content.left, y, content.right + 1.f, bottom}, text.fade(0.65f),
                     values);
            } else {
                draw(row.label, {content.left, y, content.left + labelWidth_, bottom}, label,
                     labels);
                draw(row.value, {content.left + labelWidth_, y, content.right + 1.f, bottom}, text,
                     values);
            }
            y = bottom;
        }
    }

private:
    struct Row { std::string label, value; };
    struct Line { const char* id; const char* label; const char* note; };
    static constexpr std::array kLines{
        Line{"showVersion", "Versions", ""},
        Line{"showFps", "FPS and 1% low", ""},
        Line{"showFrame", "Frame time", ""},
        Line{"showPosition", "Coordinates", ""},
        Line{"showBlock", "Block", ""},
        Line{"showChunk", "Chunk", "The chunk, then your place inside it."},
        Line{"showFacing", "Facing", "With the axis you are walking along."},
        Line{"showSpeed", "Speed", ""},
        Line{"showServer", "Server and ping", ""},
        Line{"showSession", "Session", ""},
        Line{"showMemory", "Memory", ""},
    };

    [[nodiscard]] FontSpec rowFont(FontWeight weight = FontWeight::Medium) const {
        FontSpec font = fontFor(1.f, weight);
        if (settings.value<bool>("monospace", true) &&
            settings.value<std::string>("fontFamily", "").empty()) {
            font.family = theme().monoFamily;
        }
        font.valign = TextVAlign::Middle;
        return font;
    }
    [[nodiscard]] FontSpec labelFont() const { return rowFont(FontWeight::Bold); }

    // Four readings a second: a figure that changes every frame cannot be read.
    void sample(float delta) {
        sinceSample_ += delta;
        if (sinceSample_ < 0.25f) return;
        sinceSample_ = 0.f;

        const FrameStats& frames = FrameStats::get();
        const float fps = Velyx::get().fps();
        const float low = frames.onePercentLow();
        fps_ = std::format("{:.0f}", fps);
        if (low > 0.f) fps_ += std::format("  (1% {:.0f})", low);

        frame_ = fps > 0.f ? std::format("{:.1f} ms", 1000.f / fps) : std::string{};
        const float slow = frames.metrics().p95;
        if (!frame_.empty() && slow > 0.f) frame_ += std::format("  (p95 {:.1f})", slow);

        PROCESS_MEMORY_COUNTERS memory{};
        memory_ = GetProcessMemoryInfo(GetCurrentProcess(), &memory, sizeof(memory))
                      ? velyx_hud_memory(memory.WorkingSetSize, false).bytes : std::string{};
    }

    void add(const char* setting, const char* label, std::string value) {
        if (value.empty() || !settings.value<bool>(setting, true)) return;
        rows_.push_back({std::string(tr(label)), std::move(value)});
    }

    void collect() {
        rows_.clear();
        if (settings.value<bool>("showVersion", true)) {
            std::string line = std::string("Velyx ") + version::kString;
            if (const std::string& game = Signatures::get().gameVersion();
                !game.empty() && game != "unknown") {
                line = "Minecraft " + game + " · " + line;
            }
            rows_.push_back({{}, std::move(line)});
        }
        add("showFps", "FPS", fps_);
        add("showFrame", "Frame", frame_);

        const sdk::PlayerState& player = sdk::game().player();
        const Vec3& at = player.position;
        const bool hidden = Privacy::get().hideCoordinates;
        if (positionKnown() && hidden) {
            add("showPosition", "XYZ", "•••");
        } else if (positionKnown()) {
            const int decimals = settings.value<int>("decimals", 3);
            add("showPosition", "XYZ",
                std::format("{:.{}f} / {:.{}f} / {:.{}f}", at.x, decimals, at.y, decimals, at.z,
                            decimals));
            add("showBlock", "Block", velyx_hud_block(at.x, at.y, at.z).bytes);
            add("showChunk", "Chunk", velyx_hud_chunk_at(at.x, at.z).bytes);
        }
        if (rotationKnown()) {
            static constexpr std::array kNames{"South", "West", "North", "East"};
            static constexpr std::array kAxes{"+Z", "-X", "-Z", "+X"};
            if (const size_t side = velyx_hud_facing(player.yaw); side < kNames.size()) {
                add("showFacing", "Facing",
                    std::format("{} ({})  {:.1f} / {:.1f}", tr(kNames[side]), kAxes[side],
                                wrapAngle(player.yaw), player.pitch));
            }
        }
        if (positionKnown()) {
            add("showSpeed", "Speed",
                velyx_hud_speed(sdk::game().horizontalSpeed(), 2, false, false).bytes);
        }

        add("showServer", "Server", server());
        add("showSession", "Session",
            velyx_hud_duration(SessionStats::get().secondsPlayed()).bytes);
        add("showMemory", "Memory", memory_);
    }

    [[nodiscard]] static std::string server() {
        const sdk::WorldState& world = sdk::game().world();
        if (!world.multiplayer || world.serverAddress.empty()) return {};
        std::string result = Privacy::get().maskAddress(world.serverAddress);
        float ping = world.ping;
        // Measured only where the Ping module already asks for it. This one sends nothing.
        if (ping < 0.f && NetworkMonitor::get().counting()) {
            const NetworkStats stats = NetworkMonitor::get().stats();
            if (stats.probeAnswered) ping = stats.ping;
        }
        if (ping >= 0.f) result += std::format("  {:.0f} ms", ping);
        return result;
    }

    std::vector<Row> rows_;
    std::string fps_, frame_, memory_;
    float sinceSample_ = 1.f;
    float labelWidth_ = 0.f;
    float lineHeight_ = 0.f;
};

// The hand, next to the keys: which way the mouse is going, how fast, and its buttons.
class MouseStrokes final : public HudModule {
public:
    MouseStrokes()
        : HudModule("mouse_strokes", "Mouse strokes",
                    "The movement of your mouse and its buttons, beside the keystrokes.",
                    {0.14f, 0.6f}, HudAnchor::MiddleLeft) {
        // It has an outline of its own, which a panel behind it would only hide.
        for (const char* id : {"background", "shadow"}) {
            Setting& panel = *settings.find(id);
            panel.value = panel.fallback = false;
        }

        settings.header("Layout");
        settings.slider("size", "Width", 74.f, 40.f, 160.f, "", "px");
        settings.slider("gap", "Spacing", 3.f, 0.f, 12.f, "", "px");
        settings.toggle("showWheel", "Wheel", true);
        settings.toggle("showCps", "CPS on the buttons", true);

        settings.header("Movement");
        settings.slider("sensitivity", "Sensitivity", 1.f, 0.2f, 5.f,
                        "How far the dot goes for the same movement of the hand. It moves once "
                        "the game reads its mouse, in a world.", "x");
        settings.toggle("showTrail", "Trail", true);

        settings.header("Colours");
        settings.color("idleColor", "Key released", Color::rgb8(11, 31, 23, 170));
        settings.color("pressedColor", "Key pressed", palette::kMint);
        settings.toggle("accentPressed", "Use the theme's accent", true);
        settings.find("pressedColor")->visibleWhen = [this] {
            return !settings.value<bool>("accentPressed", true);
        };

        // Before anything scales or smooths the turn: this shows the hand, not the camera.
        on(&MouseStrokes::onTurn, EventPriority::First);
        on(&MouseStrokes::onMouse, EventPriority::First);
        on(&MouseStrokes::onFrame);
        addKeywords({"mouse", "strokes", "keystrokes", "clicks", "aim", "movement"});
    }

    void onEnable() override {
        yaw_.store(0);
        pitch_.store(0);
        wheel_.store(0);
        pad_ = {};
        trail_.fill({});
        wheelGlow_ = 0.f;
    }

    Vec2 contentSize(Renderer&) override {
        const float width = settings.value<float>("size", 74.f) * scale();
        return {width, std::ceil(width * 1.42f)};
    }

    void drawContent(Renderer& renderer, const Rect& content) override {
        const float gap = settings.value<float>("gap", 3.f) * scale();
        const float split = content.top + content.height() * 0.4f;
        const float middle = content.left + content.width() * 0.5f;

        const Rect left{content.left, content.top, middle - gap * 0.5f, split - gap * 0.5f};
        const Rect right{middle + gap * 0.5f, content.top, content.right, split - gap * 0.5f};
        const Rect body{content.left, split + gap * 0.5f, content.right, content.bottom};

        const bool cps = settings.value<bool>("showCps", true);
        button(renderer, content, left, VK_LBUTTON, 0,
               cps ? std::to_string(ClickTracker::get().left()) : std::string{});
        button(renderer, content, right, VK_RBUTTON, 1,
               cps ? std::to_string(ClickTracker::get().right()) : std::string{});
        if (settings.value<bool>("showWheel", true)) {
            drawWheel(renderer, middle, content.top, split);
        }

        part(renderer, content, body, idle());
        drawMotion(renderer, body);
    }

private:
    static constexpr size_t kTrail = 14;

    // A piece of the outline: the whole shape, seen through the piece.
    static void part(Renderer& renderer, const Rect& shape, const Rect& piece,
                     const Color& color) {
        renderer.pushClip(piece);
        renderer.fillRounded(shape, color, shape.width() * 0.42f);
        renderer.popClip();
    }

    [[nodiscard]] Color idle() const {
        return settings.value<Color>("idleColor", Color::rgb8(11, 31, 23, 170));
    }
    [[nodiscard]] Color pressed() const {
        return settings.value<bool>("accentPressed", true)
                   ? theme().liveAccent() : settings.value<Color>("pressedColor", palette::kMint);
    }

    // On the thread that carries the mouse. Thousandths of a degree, so that adding is
    // one atomic operation.
    void onTurn(TurnDeltaEvent& event) {
        if (!std::isfinite(event.yaw) || !std::isfinite(event.pitch)) return;
        yaw_.fetch_add(std::llround(event.yaw * 1000.f), std::memory_order_relaxed);
        pitch_.fetch_add(std::llround(event.pitch * 1000.f), std::memory_order_relaxed);
    }

    void onMouse(MouseEvent& event) {
        const bool middle = event.action == MouseAction::Press &&
                            event.button == MouseButton::Middle;
        if (event.action == MouseAction::Wheel || middle) wheel_.store(1);
    }

    void onFrame(FrameEvent& event) {
        const float yaw = static_cast<float>(yaw_.exchange(0)) / 1000.f;
        const float pitch = static_cast<float>(pitch_.exchange(0)) / 1000.f;
        velyx_hud_pad(&pad_, yaw, pitch, event.deltaSeconds,
                      settings.value<float>("sensitivity", 1.f));

        if (wheel_.exchange(0)) wheelGlow_ = 1.f;
        wheelGlow_ = approach(wheelGlow_, 0.f, event.deltaSeconds, 7.f);

        // Sampled on time rather than on frames, so the trail is as long at any rate.
        sinceTrail_ += event.deltaSeconds;
        if (sinceTrail_ < 0.012f) return;
        sinceTrail_ = 0.f;
        std::shift_right(trail_.begin(), trail_.end(), 1);
        trail_[0] = {pad_.x, pad_.y};
    }

    void button(Renderer& renderer, const Rect& shape, const Rect& at, int key, size_t index,
                const std::string& label) {
        Animated& glow = buttons_[index];
        glow.speed = theme().motion(20.f);
        glow.to(WindowHook::isKeyDown(key) ? 1.f : 0.f);
        glow.update(renderer.delta());

        part(renderer, shape, at, lerp(idle(), pressed(), glow.value));
        if (label.empty()) return;
        FontSpec font = fontFor(1.f, FontWeight::SemiBold);
        font.size = at.height() * 0.36f;
        font.align = TextAlign::Center;
        font.valign = TextVAlign::Middle;
        // Away from the wheel, which sits on the line between the two buttons.
        const float shift = settings.value<bool>("showWheel", true) ? at.width() * 0.08f : 0.f;
        renderer.text(label, at.translated({index == 0 ? -shift : shift, at.height() * 0.06f}),
                      lerp(textColor(), pressed().readableForeground(), glow.value), font);
    }

    void drawWheel(Renderer& renderer, float middle, float top, float split) const {
        const float height = (split - top) * 0.5f;
        const float half = std::max(2.f, height * 0.17f);
        const float y = top + (split - top) * 0.22f;
        const Rect notch{middle - half, y, middle + half, y + height};
        renderer.fillRounded(notch.inflated(std::max(1.f, half * 0.45f)), idle().withAlpha(1.f),
                             half * 1.5f);
        renderer.fillRounded(notch, lerp(textColor().fade(0.45f), pressed(), wheelGlow_), half);
    }

    void drawMotion(Renderer& renderer, const Rect& body) const {
        const float reach = std::min(body.width(), body.height()) * 0.5f - 5.f * scale();
        const Vec2 centre = body.center();
        const float dot = std::max(2.f, reach * 0.17f);
        const float travel = reach - dot;
        const auto place = [&](Vec2 p) { return centre + p * travel; };

        renderer.strokeCircle(centre, reach, textColor().fade(0.16f), 1.f);
        renderer.fillCircle(centre, std::max(1.f, scale()), textColor().fade(0.3f));

        const Color colour = pressed();
        if (settings.value<bool>("showTrail", true)) {
            for (size_t i = kTrail - 1; i > 0; --i) {
                const Vec2 from = place(trail_[i]);
                const Vec2 to = place(i == 1 ? Vec2{pad_.x, pad_.y} : trail_[i - 1]);
                if (from.distanceTo(to) < 0.2f) continue;
                const float age = static_cast<float>(i) / static_cast<float>(kTrail);
                renderer.line(from, to, colour.fade((1.f - age) * 0.6f), dot * (1.6f - age));
            }
        }
        renderer.fillCircle(place({pad_.x, pad_.y}), dot, colour);
    }

    std::atomic<std::int64_t> yaw_{0};
    std::atomic<std::int64_t> pitch_{0};
    std::atomic<int> wheel_{0};

    hud::Pad pad_{};
    std::array<Vec2, kTrail> trail_{};
    std::array<Animated, 2> buttons_{};
    float sinceTrail_ = 0.f;
    float wheelGlow_ = 0.f;
};

// A number to reach, and how close it is. The first source is the player's own count,
// because what a goal is made of is rarely something the game would say.
class GoalHud final : public HudModule {
public:
    GoalHud()
        : HudModule("goal", "Goal", "A target you set yourself, with a bar that fills up.",
                    {0.99f, 0.55f}, HudAnchor::MiddleRight) {
        mutablePermissions().files = true;

        settings.header("Goal");
        settings.text("title", "Name", "Goal", "Each name keeps its own count.");
        settings.dropdown("source", "Counts", kMine, {kMine, kMinutes, kBlocks, kKills},
                          "Blocks and kills start over with every world, and need a version of "
                          "the game where they can be read.");
        settings.text("target", "Number to reach", "10", "A whole number, up to a million.");

        settings.header("My own count");
        settings.keybind("addKey", "One more",
                         Keybind{VK_ADD, false, false, false, Keybind::Mode::Once});
        settings.keybind("removeKey", "One less",
                         Keybind{VK_SUBTRACT, false, false, false, Keybind::Mode::Once});
        settings.button("reset", "Start over", [this] { reset_ = true; },
                        "Puts your own count back to zero.");
        for (const char* id : {"addKey", "removeKey", "reset"}) {
            settings.find(id)->visibleWhen = [this] { return mine(); };
        }

        settings.header("When it is reached");
        settings.toggle("notify", "Send a notification", true);
        settings.toggle("sound", "Play a sound", false);

        on(&GoalHud::onKey);
        on(&GoalHud::onFrame);
        addKeywords({"goal", "target", "counter", "wins", "progress", "objective"});
    }

    void onEnable() override {
        pending_.store(0);
        loaded_.clear();
        previous_ = -1;
    }

    Vec2 contentSize(Renderer& renderer) override {
        title_ = settings.value<std::string>("title", "Goal");
        if (title_ == "Goal") title_ = tr("Goal");
        value_ = std::format("{} / {}", count_ < 0 ? "--" : strings::formatThousands(count_),
                             strings::formatThousands(target()));

        const FontSpec title = fontFor(1.f, FontWeight::SemiBold);
        const float text = renderer.measure(title_, title).x +
                           renderer.measure(value_, fontFor(1.f, FontWeight::Medium)).x;
        lineHeight_ = std::ceil(title.size * 1.3f);
        return {std::max(std::ceil(text) + 18.f * scale(), 130.f * scale()),
                lineHeight_ + 10.f * scale()};
    }

    void drawContent(Renderer& renderer, const Rect& content) override {
        const Theme& active = theme();
        const bool done = count_ >= target();
        const Color colour = done ? active.success : active.liveAccent();

        FontSpec title = fontFor(1.f, FontWeight::SemiBold);
        FontSpec value = fontFor(1.f, FontWeight::Medium);
        title.valign = value.valign = TextVAlign::Middle;
        value.align = TextAlign::Right;
        const Rect line{content.left, content.top, content.right, content.top + lineHeight_};
        renderer.text(title_, line, textColor(), title);
        renderer.text(value_, line, done ? colour : textColor().fade(0.8f), value);

        const float height = 5.f * scale();
        const Rect track{content.left, content.bottom - height, content.right, content.bottom};
        renderer.fillRounded(track, textColor().fade(0.14f), height * 0.5f);

        fill_.speed = active.motion(8.f);
        fill_.to(clamp(static_cast<float>(std::max(count_, 0LL)) / static_cast<float>(target()),
                       0.f, 1.f));
        fill_.update(renderer.delta());
        if (fill_.value > 0.004f) {
            renderer.fillRounded({track.left, track.top,
                                  track.left + std::max(height, track.width() * fill_.value),
                                  track.bottom}, colour, height * 0.5f);
        }
    }

private:
    static constexpr const char* kMine = "My own count";
    static constexpr const char* kMinutes = "Minutes played today";
    static constexpr const char* kBlocks = "Blocks travelled";
    static constexpr const char* kKills = "Kills";

    [[nodiscard]] std::string source() const {
        return settings.value<std::string>("source", kMine);
    }
    [[nodiscard]] bool mine() const { return source() == kMine; }
    [[nodiscard]] long long target() const {
        const std::string text = settings.value<std::string>("target", "10");
        long long number = 0;
        std::from_chars(text.data(), text.data() + text.size(), number);
        return std::clamp(number, 1LL, 1'000'000LL);
    }

    void onKey(KeyEvent& event) {
        if (!event.down || event.repeat || !mine()) return;
        // A "+" typed in the chat or in the menu is a character, not a point.
        if (sdk::game().chatOnScreen() || WindowHook::captureInput()) return;
        if (matches(settings.value<Keybind>("addKey", Keybind{}), event)) {
            pending_.fetch_add(1);
        } else if (matches(settings.value<Keybind>("removeKey", Keybind{}), event)) {
            pending_.fetch_sub(1);
        }
    }

    void onFrame(FrameEvent&) {
        const int change = pending_.exchange(0);
        const std::string from = source();
        if (from == kMine) {
            const std::string name = settings.value<std::string>("title", "Goal");
            if (change != 0 || reset_ || loaded_ != name) tally(name, change);
        } else {
            loaded_.clear();
            if (from == kMinutes) {
                count_ = Playtime::get().today() / 60;
            } else if (from == kBlocks) {
                count_ = positionKnown()
                             ? static_cast<long long>(SessionStats::get().blocksTravelled()) : -1;
            } else {
                count_ = killsKnown() ? SessionStats::get().kills() : -1;
            }
        }
        reset_ = false;
        celebrate(from);
    }

    void tally(const std::string& name, int change) {
        static const std::string file = strings::toUtf8((Paths::stats() / "goals.json").native());
        const long long count = velyx_tally(file.c_str(), name.c_str(), change, reset_);
        if (loaded_ != name) previous_ = -1;
        loaded_ = name;
        if (count < 0 && !failed_) Notifications::error("Goal", "Could not save the count.");
        failed_ = count < 0;
        count_ = count;
    }

    // Only when it is crossed here and now: a goal that was already met when the client
    // started, or when its target was lowered, has nothing to announce.
    void celebrate(const std::string& from) {
        const std::string subject = from + '\n' + std::to_string(target());
        if (subject != subject_) {
            subject_ = subject;
            previous_ = -1;
        }
        const bool crossed = previous_ >= 0 && previous_ < target() && count_ >= target();
        previous_ = count_;
        if (!crossed) return;
        if (settings.value<bool>("notify", true)) {
            Notifications::success("Goal reached", settings.value<std::string>("title", "Goal"));
        }
        if (settings.value<bool>("sound", false)) sound::play(sound::Tone::Chime, 0.5f);
    }

    std::atomic<int> pending_{0};
    // Set by the menu, which runs on the frame like everything that reads it.
    bool reset_ = false;
    bool failed_ = false;

    long long count_ = -1;
    long long previous_ = -1;
    std::string loaded_, subject_;
    std::string title_, value_;
    Animated fill_{0.f, 8.f};
    float lineHeight_ = 0.f;
};

// Says it once, kindly, and goes away. It counts the time since the last real pause
// rather than the time since the game was started.
class BreakReminder final : public HudModule {
public:
    BreakReminder()
        : HudModule("break_reminder", "Break reminder",
                    "Suggests a pause after a while of playing without one.",
                    {0.5f, 0.16f}, HudAnchor::TopCenter) {
        settings.header("Reminder");
        settings.intSlider("interval", "Play for", 60, 10, 240, "", " min");
        settings.intSlider("pause", "A break lasts at least", 5, 1, 30,
                           "Away from the keyboard and the mouse for this long, and the count "
                           "starts over.", " min");
        settings.intSlider("snooze", "Remind me again after", 10, 5, 60, "", " min");
        settings.keybind("snoozeKey", "Later",
                         Keybind{VK_F9, false, false, false, Keybind::Mode::Once},
                         "Only while a reminder is on screen.");
        settings.intSlider("show", "Stays for", 20, 5, 120, "", " s");

        settings.header("Display");
        settings.toggle("showTimer", "Show the time left before the next one", false);
        settings.toggle("sound", "Play a sound", false);

        on(&BreakReminder::onKey, EventPriority::High);
        on(&BreakReminder::onTurn, EventPriority::First);
        on(&BreakReminder::onActorHurt);
        on(&BreakReminder::onHurt);
        on(&BreakReminder::onFrame);
        addKeywords({"break", "pause", "rest", "reminder", "health", "timer"});
    }

    void onEnable() override {
        rest_ = {};
        view_ = {};
        snooze_.store(false);
        turned_.store(0);
        fightAt_ = moveAt_ = -kFightMs;
    }
    void onDisable() override { visible_.store(false); }

    [[nodiscard]] bool relevantNow() const override {
        return view_.visible || placingHud() || settings.value<bool>("showTimer", false);
    }

    Vec2 contentSize(Renderer& renderer) override {
        const FontSpec body = fontFor(0.86f, FontWeight::Medium);
        // Without the countdown the card is also what fades out.
        card_ = view_.visible || placingHud() || !settings.value<bool>("showTimer", false);
        if (!card_) {
            const std::string left = minutes((view_.remaining + 59'999) / 60'000);
            lines_ = {phrase("Break in {}", {left}), {}, {}};
            return {std::ceil(renderer.measure(lines_[0], body).x), std::ceil(body.size * 1.3f)};
        }
        const auto played = placingHud() && !view_.visible
                                ? settings.value<int>("interval", 60) * 60'000LL : view_.played;
        const auto key = settings.value<Keybind>("snoozeKey", Keybind{});
        lines_ = {std::string(tr("Time for a break")),
                  phrase("You have been playing for {}.", {minutes(played / 60'000)}),
                  key.bound() ? phrase("{} to be reminded later", {describeKeybind(key)})
                              : std::string{}};

        const FontSpec title = fontFor(1.15f, FontWeight::Bold);
        titleHeight_ = std::ceil(title.size * 1.4f);
        bodyHeight_ = std::ceil(body.size * 1.4f);
        float width = renderer.measure(lines_[0], title).x;
        for (size_t i = 1; i < lines_.size(); ++i) {
            if (!lines_[i].empty()) width = std::max(width, renderer.measure(lines_[i], body).x);
        }
        return {std::ceil(width) + kMargin * 2.f * scale(),
                titleHeight_ + bodyHeight_ * (lines_[2].empty() ? 1.f : 2.f) +
                    kMargin * scale()};
    }

    void drawContent(Renderer& renderer, const Rect& content) override {
        FontSpec body = fontFor(0.86f, FontWeight::Medium);
        body.align = TextAlign::Center;
        body.valign = TextVAlign::Middle;
        if (!card_) {
            renderer.text(lines_[0], content, textColor().fade(0.85f), body);
            return;
        }
        FontSpec title = fontFor(1.15f, FontWeight::Bold);
        title.align = TextAlign::Center;
        title.valign = TextVAlign::Middle;

        float y = content.top + kMargin * 0.5f * scale();
        renderer.text(lines_[0], {content.left, y, content.right, y + titleHeight_},
                      theme().liveAccent(), title);
        y += titleHeight_;
        renderer.text(lines_[1], {content.left, y, content.right, y + bodyHeight_}, textColor(),
                      body);
        y += bodyHeight_;
        if (!lines_[2].empty()) {
            renderer.text(lines_[2], {content.left, y, content.right, y + bodyHeight_},
                          textColor().fade(0.6f), body);
        }
    }

private:
    static constexpr float kMargin = 10.f;
    // A reminder in the middle of a fight is the one thing worse than none.
    static constexpr long long kFightMs = 10'000;

    [[nodiscard]] static std::string minutes(long long count) {
        if (count < 60) return std::format("{} min", count);
        if (count % 60 == 0) return std::format("{} h", count / 60);
        return std::format("{} h {:02} min", count / 60, count % 60);
    }

    [[nodiscard]] hud::RestRules rules() const {
        const auto ms = [this](const char* id, int fallback, int unit) {
            return std::int64_t{settings.value<int>(id, fallback)} * unit;
        };
        return {ms("interval", 60, 60'000), ms("pause", 5, 60'000), ms("snooze", 10, 60'000),
                ms("show", 20, 1000)};
    }

    void onKey(KeyEvent& event) {
        if (!event.down || !visible_.load() ||
            !matches(settings.value<Keybind>("snoozeKey", Keybind{}), event)) {
            return;
        }
        snooze_.store(true);
        event.cancel();
    }

    void onTurn(TurnDeltaEvent& event) {
        if (event.yaw != 0.f || event.pitch != 0.f) turned_.store(nowMs());
    }

    void onActorHurt(ActorHurtEvent& event) {
        if (event.byPlayer) fightAt_ = nowMs();
    }
    void onHurt(HurtEvent&) { fightAt_ = nowMs(); }

    void onFrame(FrameEvent&) {
        const long long now = nowMs();
        // The controller is not heard. A player who moves or looks around is playing,
        // whatever they hold.
        if (const Vec3& at = sdk::game().player().position; !(at == lastPosition_)) {
            lastPosition_ = at;
            moveAt_ = now;
        }
        const long long idle = std::min({SessionStats::get().idleSeconds() * 1000, now - moveAt_,
                                         now - turned_.load()});

        if (snooze_.exchange(false)) velyx_rest_snooze(&rest_, rules());
        view_ = velyx_rest_step(&rest_, now, idle, now - fightAt_ < kFightMs, rules());
        visible_.store(view_.visible);
        if (view_.fired && settings.value<bool>("sound", false)) {
            sound::play(sound::Tone::Soft, 0.6f);
        }
    }

    std::atomic<bool> visible_{false};
    std::atomic<bool> snooze_{false};
    std::atomic<long long> turned_{0};

    hud::Rest rest_{};
    hud::RestView view_{};
    long long fightAt_ = 0;
    long long moveAt_ = 0;
    Vec3 lastPosition_;

    std::array<std::string, 3> lines_;
    bool card_ = true;
    float titleHeight_ = 0.f;
    float bodyHeight_ = 0.f;
};

} // namespace

void registerOverlayModules(ModuleManager& manager) {
    manager.add<DebugOverlay>();
    manager.add<MouseStrokes>();
    manager.add<GoalHud>();
    manager.add<BreakReminder>();
}

} // namespace velyx
