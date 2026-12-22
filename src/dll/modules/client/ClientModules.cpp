#include "ClientModules.hpp"

#include <windows.h>

#include <algorithm>
#include <array>
#include <atomic>
#include <cmath>
#include <cstring>
#include <filesystem>
#include <format>
#include <memory>

#include "core/Lang.hpp"
#include "core/Strings.hpp"
#include "dll/Velyx.hpp"
#include "dll/config/ClientConfig.hpp"
#include "dll/feature/Clips.hpp"
#include "dll/feature/Playtime.hpp"
#include "dll/feature/Presence.hpp"
#include "dll/feature/Screenshot.hpp"
#include "dll/feature/Services.hpp"
#include "dll/hook/hooks/WindowHook.hpp"
#include "dll/module/ModuleManager.hpp"
#include "dll/modules/utility/UtilityCore.hpp"
#include "dll/modules/hud/TextHud.hpp"
#include "dll/sdk/Camera.hpp"
#include "dll/sdk/Entities.hpp"
#include "dll/sdk/Game.hpp"
#include "dll/sdk/Signals.hpp"
#include "dll/ui/Notifications.hpp"
#include "dll/ui/Theme.hpp"

enum class ChatAction : unsigned char { Show, MaskAddress, Hide };
extern "C" ChatAction velyx_filter_chat(const char* text, size_t length, const char* words,
                                       size_t size, bool addresses);
extern "C" std::uint8_t velyx_shader_load(const char*, size_t, float*, std::uint8_t*);

// Matches client-core/src/modules.rs, which owns every change to it.
struct Performance {
    float waited;
    std::uint32_t drops;
    bool engaged;
};
static_assert(sizeof(Performance) == 12);
extern "C" bool velyx_performance_step(Performance*, bool always, float fps, int cap, float dt,
                                       int start, int stop);

namespace velyx {
namespace {

void applyPrivacy() {
    const auto* mode = modules().find("privacy_mode");
    const auto* stream = modules().find("streamer_mode");
    const bool live = stream && stream->enabled();
    const bool all = live && stream->settings.value<bool>("hideEverything", true);
    const auto hide = [=](const char* key) {
        return all || (mode && mode->enabled() && mode->settings.value<bool>(key));
    };
    auto& p = Privacy::get();
    p.hideServerAddress = hide("hideServer");
    p.hidePlayerName = hide("hideName");
    p.hideCoordinates = hide("hideCoordinates");
    p.hideChat = live && stream->settings.value<bool>("filterChat", true);
    p.quietNotifications = live && stream->settings.value<bool>("quietNotifications", true);
}

class PrivacyMode final : public Module {
public:
    PrivacyMode()
        : Module("privacy_mode", "Privacy mode", ModuleCategory::Utility,
                 "Hides what identifies you on screen.") {
        settings.toggle("hideServer", "Hide the server address", true);
        settings.toggle("hideName", "Hide the username", true);
        settings.toggle("hideCoordinates", "Hide the coordinates", false);

        for (const char* id : {"hideServer", "hideName", "hideCoordinates"}) {
            settings.find(id)->onChange = applyPrivacy;
        }

        addKeywords({"privacy", "hide", "anonymous"});
    }

    void onEnable() override { applyPrivacy(); }
    void onDisable() override { applyPrivacy(); }
};

class StreamerMode final : public Module {
public:
    StreamerMode()
        : Module("streamer_mode", "Streamer mode", ModuleCategory::Utility,
                 "Hides everything personal and filters the chat during a stream.") {
        settings.toggle("hideEverything", "Hide server, username and coordinates", true);
        settings.toggle("filterChat", "Filter the chat", true);
        settings.toggle("censorInvites", "Censor addresses and invites", true);
        settings.toggle("quietNotifications", "Quiet notifications", true);
        settings.text("extraWords", "Words to censor", "", "Comma separated.");
        for (const char* id : {"hideEverything", "filterChat", "quietNotifications"})
            settings.find(id)->onChange = applyPrivacy;

        on(&StreamerMode::onChat, EventPriority::High);
        addKeywords({"stream", "streamer", "live", "twitch", "obs"});
    }

    void onEnable() override { applyPrivacy(); }
    void onDisable() override { applyPrivacy(); }

private:
    void onChat(ChatReceiveEvent& event) {
        if (!settings.value<bool>("filterChat", true)) return;

        const auto words = settings.value<std::string>("extraWords", "");
        const auto action = velyx_filter_chat(event.message.data(), event.message.size(),
                                              words.data(), words.size(),
                                              settings.value<bool>("censorInvites", true));
        if (action == ChatAction::Hide) event.cancel();
        if (action == ChatAction::MaskAddress) event.message = "[address hidden]";
    }
};

class PerformanceMode final : public Module {
public:
    PerformanceMode()
        : Module("performance_mode", "Performance mode", ModuleCategory::Utility,
                 "Cuts the expensive effects on its own when the framerate drops.") {
        settings.dropdown("trigger", "Trigger", "Automatic",
                          {"Automatic", "Always on"});
        settings.intSlider("dropBelow", "Enable below", 55, 20, 240, "", " FPS");
        settings.intSlider("restoreAbove", "Restore above", 75, 25, 300, "", " FPS");
        settings.toggle("disableBlur", "Disable blur", true);
        settings.toggle("disableShadows", "Disable shadows", true);
        settings.toggle("reduceAnimations", "Reduce animation", false);
        // Profiles saved "notify" as on when that was the default, so it has a new name.
        settings.toggle("announce", "Warn when it switches", false);

        const auto automatic = [this] {
            return settings.value<std::string>("trigger", "Automatic") == "Automatic";
        };
        settings.find("dropBelow")->visibleWhen = automatic;
        settings.find("restoreAbove")->visibleWhen = automatic;

        on(&PerformanceMode::onFrame);
        addKeywords({"performance", "fps", "optimisation", "effects"});
    }

    void onDisable() override {
        state_ = {};
        ThemeManager::get().setLimits(ThemeLayer::Performance, {});
    }

private:
    void onFrame(FrameEvent& event) {
        const bool always = settings.value<std::string>("trigger", "Automatic") == "Always on";
        // Behind another window the game slows down on purpose, which says nothing
        // about how well it runs.
        const bool front = GetForegroundWindow() == WindowHook::window();
        const bool before = state_.engaged;
        const bool wanted = velyx_performance_step(
            &state_, always, front ? Velyx::get().fps() : 0.f, Velyx::get().frameCap(),
            event.deltaSeconds, settings.value<int>("dropBelow", 55),
            settings.value<int>("restoreAbove", 75));

        ThemeLimits limits;
        if (wanted) {
            limits.noBlur = settings.value<bool>("disableBlur", true);
            limits.noShadows = settings.value<bool>("disableShadows", true);
            limits.noMotion = settings.value<bool>("reduceAnimations", false);
        }
        ThemeManager::get().setLimits(ThemeLayer::Performance, limits);
        if (before == wanted || !settings.value<bool>("announce", false)) return;
        if (wanted) {
            Notifications::warning("Performance mode", "Effects cut back to win framerate.");
        } else {
            Notifications::success("Performance mode", "Effects restored.");
        }
    }

    Performance state_{};
};

class BatteryMode final : public Module {
public:
    BatteryMode()
        : Module("battery_mode", "Battery mode", ModuleCategory::Utility,
                 "Caps the framerate and the effects when the laptop is unplugged.") {
        settings.toggle("autoDetect", "Detect mains power automatically", true);
        settings.intSlider("limit", "Framerate cap", 60, 20, 144, "", " FPS");
        settings.toggle("cutEffects", "Cut blur and shadows", true);
        settings.toggle("notify", "Warn when the power source changes", true);

        on(&BatteryMode::onFrame);
        addKeywords({"battery", "laptop", "saving", "battery life"});
    }

    void onDisable() override {
        throttling_ = false;
        nextPowerCheck_ = 0;
        ThemeManager::get().setLimits(ThemeLayer::Battery, {});
    }

private:
    void onFrame(FrameEvent& event) {
        const bool onBattery = !settings.value<bool>("autoDetect", true) || runningOnBattery();
        const bool cut = onBattery && settings.value<bool>("cutEffects", true);
        ThemeManager::get().setLimits(ThemeLayer::Battery, {.noBlur = cut, .noShadows = cut});
        if (onBattery != throttling_) {
            throttling_ = onBattery;
            if (settings.value<bool>("notify", true)) {
                Notifications::info(onBattery ? "On battery" : "On mains",
                                    onBattery ? "Framerate capped to save battery."
                                              : "Cap lifted.");
            }
        }

        // A second wait based on the previous frame alternated slow and fast
        // frames. Let the same deadline handle the battery and window caps.
        if (throttling_) event.batteryFpsLimit = settings.value<int>("limit", 60);
    }

    bool runningOnBattery() {
        const auto now = GetTickCount64();
        if (now >= nextPowerCheck_) {
            SYSTEM_POWER_STATUS status{};
            onBattery_ = GetSystemPowerStatus(&status) && status.ACLineStatus == 0;
            nextPowerCheck_ = now + 1000;
        }
        return onBattery_;
    }

    ULONGLONG nextPowerCheck_ = 0;
    bool onBattery_ = false;
    bool throttling_ = false;
};

class AccessibilityMode final : public Module {
public:
    AccessibilityMode()
        : Module("accessibility", "Accessibility mode", ModuleCategory::Utility,
                 "Larger text, stronger outlines, less animation.") {
        settings.toggle("applyTheme", "Switch to the Contrast theme", true);
        settings.slider("textScale", "Text scale", 1.2f, 1.f, 2.f, "", "x");
        settings.toggle("stopAnimations", "Remove the animation", true);
        settings.toggle("thickBorders", "Thick borders", true);
        settings.toggle("noBlur", "Remove the blur", true);

        for (const char* id : {"applyTheme", "textScale", "stopAnimations", "thickBorders", "noBlur"}) {
            settings.find(id)->onChange = [this] { apply(); };
        }

        addKeywords({"accessibility", "readable", "contrast", "colour blind"});
    }

    void onEnable() override {
        apply();
        Notifications::info("Accessibility mode on");
    }

    void onDisable() override { ThemeManager::get().setLimits(ThemeLayer::Accessibility, {}); }

private:
    void apply() {
        if (!enabled()) return;
        ThemeLimits limits;
        limits.noBlur = settings.value<bool>("noBlur", true);
        limits.noMotion = settings.value<bool>("stopAnimations", true);
        limits.contrast = settings.value<bool>("applyTheme", true);
        limits.thickBorders = settings.value<bool>("thickBorders", true);
        limits.textScale = settings.value<float>("textScale", 1.2f);
        ThemeManager::get().setLimits(ThemeLayer::Accessibility, limits);
    }
};

class ScreenFilters final : public Module {
public:
    ScreenFilters()
        : Module("screen_filters", "Screen filters", ModuleCategory::Render,
                 "Night filter, contrast, saturation and colour blindness aids.") {
        settings.slider("nightShift", "Night filter", 0.f, 0.f, 1.f);
        settings.slider("saturation", "Saturation", 1.f, 0.f, 2.f, "", "x");
        settings.slider("contrast", "Contrast", 1.f, 0.5f, 1.8f, "", "x");
        settings.dropdown("colourBlind", "Colour blindness aid", "None",
                          {"None", "Protanopia", "Deuteranopia", "Tritanopia"});
        settings.toggle("skipMenus", "Leave the client's own menus unfiltered", true);

        auto& shader = settings.text("javaShader", "Java shader", "");
        // The launcher provides a file picker instead of exposing encoded colour data.
        shader.visibleWhen = [] { return false; };
        shader.onChange = [this] {
            const auto& encoded = settings.get<std::string>("javaShader");
            shaderMode_ = velyx_shader_load(encoded.data(), encoded.size(), shader_.data(),
                                            cube_.data());
            ++revision_;
            dirty_ = true;
        };
        for (const char* id : {"nightShift", "saturation", "contrast", "colourBlind"}) {
            settings.find(id)->onChange = [this] { dirty_ = true; };
        }

        on(&ScreenFilters::onRender, EventPriority::First);
        addKeywords({"filter", "night", "saturation", "contrast", "colour blind", "gamma"});
    }

private:
    ColorMatrix shader_ = kIdentityMatrix;
    std::array<std::uint8_t, 17 * 17 * 17 * 4> cube_{};
    std::uint64_t revision_ = 0;
    std::uint8_t shaderMode_ = 0;

    ColorMatrix combined_ = kIdentityMatrix;
    bool dirty_ = true;
    bool applyMatrix_ = false;

    // Several settings can change together when switching profiles. Compose
    // them lazily on the next visible frame and keep the result until edited.
    void updateMatrix() {
        const auto grade = utility::velyx_screen_grade(
            settings.value<float>("nightShift", 0.f), settings.value<float>("saturation", 1.f),
            settings.value<float>("contrast", 1.f),
            settings.value<std::string>("colourBlind", "None").c_str());
        ColourPassEvent pass;
        if (shaderMode_ == 1) pass.append(shader_.data());
        if (grade.active) pass.append(grade.matrix);
        combined_ = pass.matrix;
        applyMatrix_ = combined_ != kIdentityMatrix;
        dirty_ = false;
    }

    void onRender(ColourPassEvent& event) {
        if (event.guiOpen && settings.value<bool>("skipMenus", true)) return;
        if (dirty_) updateMatrix();
        if (applyMatrix_) event.append(combined_.data());
        if (shaderMode_ == 2) {
            event.lut = cube_.data();
            event.revision = revision_;
        }
    }
};

class ScreenshotMode final : public Module {
public:
    ScreenshotMode()
        : Module("screenshot_mode", "Capture mode", ModuleCategory::Utility,
                 "Hides the marked HUD, captures the screen and files the image by server and date.") {
        markEssential();
        mutablePermissions().files = true;

        settings.keybind("captureKey", "Capture key", Keybind{VK_F2, false, false, false,
                                                                    Keybind::Mode::Once});
        settings.toggle("hideHud", "Hide the marked elements", true);
        settings.toggle("hideClientUi", "Hide the menu and the notifications", true);
        settings.toggle("notify", "Confirm with a notification", true);
        settings.toggle("openFolder", "Open the folder after a capture", false);

        on(&ScreenshotMode::onKey);
        always(&ScreenshotMode::onCapture, EventPriority::Last);

        addKeywords({"capture", "screenshot", "photo", "f2"});
    }

    void onDisable() override {
        requested_.store(false);
        pending_ = 0;
        Velyx::get().setScreenshotMode(false);
    }

private:
    void onKey(KeyEvent& event) {
        if (!event.down || event.repeat) return;

        const Keybind bind = settings.value<Keybind>("captureKey", Keybind{});
        if (!bind.bound() || event.key != bind.key) return;
        if (bind.ctrl != event.ctrl || bind.shift != event.shift || bind.alt != event.alt) return;

        requested_.store(true, std::memory_order_release);
    }

    void onCapture(RenderTopEvent&) {
        // Only the render thread starts hiding UI and advances the countdown.
        const bool start = requested_.exchange(false, std::memory_order_acq_rel);
        if (!start && !pending_) return;
        const auto step = utility::velyx_capture_step(
            pending_, start, start && settings.value<bool>("hideHud", true),
            start && settings.value<bool>("hideClientUi", true));
        pending_ = step.remaining;
        if (step.hideHud || step.hideUi) Velyx::get().setScreenshotMode(step.hideHud, step.hideUi);
        if (!step.ready) return;

        const auto& world = sdk::game().world();
        const auto& privacy = Privacy::get();
        const std::string server = privacy.hideServerAddress ? ""
            : (world.serverAddress.empty() ? world.worldName : world.serverAddress);

        // The current overlay has already been drawn. Release both flags
        // before any filesystem or capture operation can fail.
        Velyx::get().setScreenshotMode(false);
        const auto result = screenshot::capture(screenshot::suggestedPath(server));

        if (result.ok && settings.value<bool>("openFolder", false)) {
            screenshot::revealInExplorer(result.path);
        }
        if (!settings.value<bool>("notify", true)) return;
        if (result.ok) {
            Notifications::success("Screenshot saved",
                                   strings::toUtf8(result.path.filename().native()));
        } else {
            Notifications::error("Capture failed", result.error);
        }
    }

    std::atomic<bool> requested_{false};
    std::uint8_t pending_ = 0;
};

class Benchmark final : public Module {
public:
    Benchmark()
        : Module("benchmark", "Benchmark", ModuleCategory::Utility,
                 "Measures performance for a few seconds and suggests settings to match.") {
        settings.intSlider("duration", "Measurement length", 20, 5, 120, "", " s");
        settings.toggle("applySuggestion", "Apply the suggestion automatically", false);

        on(&Benchmark::onFrame);
        on(&Benchmark::onRender);

        addKeywords({"benchmark", "test", "measure", "performance"});
    }

    void onEnable() override {
        run_.reset(utility::velyx_benchmark_start());
        reading_ = utility::velyx_benchmark_sample(run_.get(), 0.f, settings.value<int>("duration", 20));
    }

    void onDisable() override { run_.reset(); }

private:
    void onFrame(FrameEvent& event) {
        if (!run_) return;
        reading_ = utility::velyx_benchmark_sample(
            run_.get(), event.deltaSeconds, settings.value<int>("duration", 20));
        if (reading_.remaining > 0) return;

        if (reading_.tier < 2 && settings.value<bool>("applySuggestion", false)) {
            Theme& active = ThemeManager::get().mutableCurrent();
            active.blur = false;
            active.shadows = false;
            Velyx::get().renderer().setEffectsEnabled(theme().blur, theme().shadows);
        }
        static constexpr const char* verdicts[] = {
            "Tight: performance mode is worth leaving on.",
            "Tight: cut the blur and the shadows with performance mode.",
            "A good balance: keep the blur, watch how many HUD elements you run.",
            "A comfortable machine: every effect can stay on.",
        };
        Notifications::push(NotificationKind::Info,
                            std::format("Benchmark: {} FPS on average, {} at 1%",
                                        reading_.average, reading_.low),
                            verdicts[reading_.tier], 12.f);
        setEnabled(false);
    }

    void onRender(RenderTopEvent& event) {
        if (!run_) return;
        const auto& active = theme();
        Renderer& renderer = *event.renderer;

        const Rect card = Rect::fromSize(event.screenSize.x * 0.5f - 150.f, 24.f, 300.f, 62.f);

        renderer.fillRounded(card, active.background.withAlpha(0.95f), active.panelRadius);
        renderer.strokeRounded(card, active.border, active.panelRadius, active.borderWidth);

        FontSpec spec;
        spec.family = active.fontFamily;
        spec.size = 13.f;
        spec.weight = FontWeight::SemiBold;
        spec.valign = TextVAlign::Middle;

        renderer.text(std::format("Benchmark  {} s", reading_.remaining),
                      Rect{card.left + 16.f, card.top + 6.f, card.right - 16.f, card.top + 30.f},
                      active.text, spec);

        const Rect track{card.left + 16.f, card.bottom - 22.f, card.right - 16.f, card.bottom - 16.f};
        renderer.fillRounded(track, active.surface, 3.f);
        renderer.fillGradient(Rect{track.left, track.top,
                                   lerp(track.left, track.right, reading_.progress), track.bottom},
                              active.liveAccentDeep(), active.liveAccent(), 0.f, 3.f);
    }

    std::unique_ptr<utility::Benchmark, decltype(&utility::velyx_benchmark_free)>
        run_{nullptr, &utility::velyx_benchmark_free};
    utility::Reading reading_{};
};

class PlaytimeHud final : public TextHud {
public:
    PlaytimeHud()
        : TextHud("playtime", "Playtime", "Today, this week and all time.",
                  {0.99f, 0.6f}, HudAnchor::MiddleRight) {
        addTextSettings(true);

        settings.header("Lines shown");
        settings.toggle("showToday", "Today", true);
        settings.toggle("showWeek", "This week", true);
        settings.toggle("showTotal", "Total", false);

        addKeywords({"time", "playtime", "hours", "stats"});
    }

    // The session is already inside every total: Playtime counts the frame it is on,
    // so adding it again here is what used to be called including it.
    std::vector<Row> rows() override {
        const Playtime& tracker = Playtime::get();
        std::vector<Row> result;

        if (settings.value<bool>("showToday", true)) {
            result.push_back(Row{"Today", strings::formatDuration(tracker.today()), {}});
        }
        if (settings.value<bool>("showWeek", true)) {
            result.push_back(Row{"7 days", strings::formatDuration(tracker.thisWeek()), {}});
        }
        if (settings.value<bool>("showTotal", false)) {
            result.push_back(Row{"Total", strings::formatDuration(tracker.total()), {}});
        }

        return result;
    }
};

// A tint over the entity you hit, drawn by Velyx over the game's own frame: the box
// the entity stands in, projected, filled, and fading for a moment.
class CustomHitColor final : public Module {
public:
    CustomHitColor()
        : Module("custom_hit_color", "Hit colour", ModuleCategory::Render,
                 "Tints an entity you hit, for a moment. Purely visual, client side.") {
        markWaitingUnless("the damage hook", sdk::Signals::actorHurtReady);
        markNeedsGame();
        settings.color("color", "Colour", palette::kLavender.withAlpha(0.5f));
        settings.toggle("useThemeAccent", "Use the theme's accent", false);
        settings.slider("intensity", "Strength", 0.6f, 0.f, 1.f);
        settings.slider("duration", "Fades over", 0.3f, 0.08f, 1.f, "", " s");
        settings.toggle("selfOnly", "Only on your own hits", true);

        settings.find("color")->visibleWhen = [this] {
            return !settings.value<bool>("useThemeAccent", false);
        };

        on(&CustomHitColor::onActorHurt);
        on(&CustomHitColor::onRender, EventPriority::High);
        addKeywords({"colour", "hit", "hurt"});
    }

    void onEnable() override { hits_.clear(); }

private:
    struct Hit {
        Actor actor;
        float life = 1.f;
    };

    void onActorHurt(ActorHurtEvent& event) {
        if (!event.actor || event.actor->address == 0) return;
        if (settings.value<bool>("selfOnly", true) && !event.byPlayer) return;

        const Color base = settings.value<bool>("useThemeAccent", false)
                               ? theme().liveAccent()
                               : settings.value<Color>("color", palette::kLavender);
        event.tint = base.withAlpha(base.a * settings.value<float>("intensity", 0.6f));

        // One entry per entity: a second hit on the same one restarts the fade.
        for (Hit& hit : hits_) {
            if (hit.actor.address != event.actor->address) continue;
            hit.actor = *event.actor;
            hit.life = 1.f;
            return;
        }
        if (hits_.size() < 16) hits_.push_back(Hit{*event.actor, 1.f});
    }

    void onRender(RenderEvent& event) {
        if (hits_.empty()) return;

        const float duration = std::max(0.05f, settings.value<float>("duration", 0.3f));
        const Color base = settings.value<bool>("useThemeAccent", false)
                               ? theme().liveAccent()
                               : settings.value<Color>("color", palette::kLavender);
        const Color tint = base.withAlpha(base.a * settings.value<float>("intensity", 0.6f));

        const sdk::Camera& view = sdk::camera();
        Renderer& renderer = *event.renderer;

        for (Hit& hit : hits_) {
            hit.life = utility::velyx_tint_fade(hit.life, event.deltaSeconds, duration);
            if (hit.life <= 0.f) continue;

            // Where the entity is now, when the list still holds it; where it was hit
            // otherwise, which for a fade this short is the same place.
            if (const Actor* current = sdk::entities().find(hit.actor.address)) hit.actor = *current;

            if (event.guiOpen || !view.valid()) continue;

            Rect box;
            if (!view.projectBox(hit.actor.minimum(0.05f), hit.actor.maximum(0.05f), box)) continue;

            renderer.fillRounded(box, tint.fade(hit.life), 2.f);
        }

        std::erase_if(hits_, [](const Hit& hit) { return hit.life <= 0.f; });
    }

    std::vector<Hit> hits_;
};

// A tint of Velyx's own when the player takes damage, under the HUD and over the
// game. The game's own red flash stays: the function it was drawn through is no
// longer one the client can stand on, so this adds to it rather than replacing it.
class CustomDamageTint final : public Module {
public:
    CustomDamageTint()
        : Module("damage_tint", "Damage tint", ModuleCategory::Render,
                 "Adds a tint of your own when you take damage.") {
        markWaitingUnless("the damage hook", sdk::Signals::hurtReady);
        markNeedsGame();
        settings.color("color", "Colour", Color::rgb8(232, 96, 82, 90));
        settings.slider("intensity", "Strength", 0.5f, 0.f, 1.f);
        settings.toggle("scaleWithDamage", "Scale with damage", true);
        settings.slider("duration", "Fades over", 0.45f, 0.1f, 2.f, "", " s");
        settings.toggle("edgesOnly", "Edges only", false,
                        "A vignette rather than the whole screen.");

        on(&CustomDamageTint::onHurt);
        on(&CustomDamageTint::onRender, EventPriority::First);
        addKeywords({"damage", "red", "tint"});
    }

    void onEnable() override { life_ = 0.f; }

private:
    void onHurt(HurtEvent& event) {
        const Color base = settings.value<Color>("color", palette::kEmber);
        strength_ = utility::velyx_damage_strength(settings.value<float>("intensity", 0.5f),
                                                  event.damage,
                                                  settings.value<bool>("scaleWithDamage", true));
        life_ = 1.f;
        event.tint = base.withAlpha(clamp(base.a * strength_, 0.f, 1.f));
    }

    void onRender(RenderEvent& event) {
        if (life_ <= 0.f) return;

        const float duration = std::max(0.05f, settings.value<float>("duration", 0.45f));
        life_ = utility::velyx_tint_fade(life_, event.deltaSeconds, duration);
        if (life_ <= 0.f || event.guiOpen) return;

        const Color base = settings.value<Color>("color", palette::kEmber);
        const Color colour = base.fade(strength_ * life_);
        const Vec2 screen = event.screenSize;
        Renderer& renderer = *event.renderer;

        if (!settings.value<bool>("edgesOnly", false)) {
            renderer.fillRect(Rect{0.f, 0.f, screen.x, screen.y}, colour);
            return;
        }

        const Color clear = colour.withAlpha(0.f);
        const float width = std::min(screen.x, screen.y) * 0.22f;
        renderer.fillGradient(Rect{0.f, 0.f, width, screen.y}, colour, clear, 0.f);
        renderer.fillGradient(Rect{screen.x - width, 0.f, screen.x, screen.y}, clear, colour, 0.f);
        renderer.fillGradient(Rect{0.f, 0.f, screen.x, width}, colour, clear, 90.f);
        renderer.fillGradient(Rect{0.f, screen.y - width, screen.x, screen.y}, clear, colour, 90.f);
    }

    float life_ = 0.f;
    float strength_ = 0.f;
};


class ClipMarkers final : public Module {
public:
    ClipMarkers()
        : Module("clip_markers", "Markers", ModuleCategory::Utility,
                 "Drops a timestamped marker to find a moment in a recording.") {
        mutablePermissions().files = true;

        settings.keybind("markKey", "Drop a marker",
                         Keybind{VK_F8, false, false, false, Keybind::Mode::Once});
        settings.toggle("notify", "Confirm with a notification", true);
        settings.toggle("countInSession", "Show the session total", true);

        on(&ClipMarkers::onKey);
        addKeywords({"marker", "clip", "moment"});
    }


private:
    void onKey(KeyEvent& event) {
        if (!event.down || event.repeat) return;

        const Keybind bind = settings.value<Keybind>("markKey", Keybind{});
        if (!bind.bound() || event.key != bind.key) return;
        if (bind.ctrl != event.ctrl || bind.shift != event.shift || bind.alt != event.alt) return;

        mark();
    }

    void mark() {
        const ClipMarker marker = Clips::get().mark();
        ++thisSession_;

        if (!settings.value<bool>("notify", true)) return;

        const std::string body =
            settings.value<bool>("countInSession", true)
                ? std::format("{} since the session started", thisSession_)
                : std::string{};

        Notifications::success(std::format("Marker at {}",
                                           strings::formatDuration(marker.sessionSeconds)),
                               body);
    }

    int thisSession_ = 0;
};

// The one thing a client cannot afford to leave unsaid: which key opens it. Drawn
// while nothing of Velyx is on screen, in the corner the game leaves empty, and it
// gets out of the way once the menu has been opened.
// Velyx has no directory of its users and no account to sign in to, so the only two
// ways it can know that the player over there is running it are that they said so,
// and that the launcher started them here. Both are in this module, both are the
// user's to switch on, and both feed the one registry the chat and the nametags read.
class VelyxUsers final : public Module {
public:
    VelyxUsers()
        : Module("velyx_users", "Velyx users", ModuleCategory::Utility,
                 "Marks the other people running Velyx, in the chat and on their nametag.") {
        settings.header("Finding them");
        settings.toggle("listen", "Listen for other clients", true,
                        "Reads the chat for the one line a Velyx client says when it arrives, "
                        "and swallows it so you never see it. Sends nothing.");
        settings.toggle("announce", "Say you are here", true,
                        "Sends that same line once, a few seconds after you join a server. It "
                        "is a normal chat message: the server sees it, and so does anyone "
                        "without Velyx.");
        settings.toggle("answer", "Answer someone who says it", true,
                        "…unless you have already said it here, so a server full of Velyx does "
                        "not turn into a server full of Velyx saying so.");
        settings.toggle("instances", "The other instances on this machine", true,
                        "The launcher's own copies find each other through a file, without the "
                        "game and without a word in the chat.");

        settings.header("The badge");
        settings.text("badge", "Badge", "V");
        settings.dropdown("badgeColor", "Colour", "Green",
                          {"Green", "Aqua", "Gold", "Pink", "Grey"});
        settings.toggle("inChat", "In front of their name in the chat", true);

        settings.header("When one turns up");
        settings.toggle("notify", "Notify me", true);
        settings.toggle("chatNotice", "Say so in the chat", false,
                        "A line only you can see.");

        settings.button("announceNow", "Say it now", [] { presence().announceIn(0.f); },
                        "Sends the line again, whether or not you have already.");

        for (const char* id : {"listen", "announce", "answer", "instances", "badge",
                               "badgeColor"}) {
            settings.find(id)->onChange = [this] { apply(); };
        }

        // The chat line goes out through the game's own chat: one message, on joining,
        // and only if you asked for it.
        mutablePermissions().network = true;
        mutablePermissions().files = true;

        on(&VelyxUsers::onChat);
        on(&VelyxUsers::onChatSend);
        on(&VelyxUsers::onFound);

        addKeywords({"velyx", "users", "friends", "client", "badge", "who", "players"});
    }

    void onEnable() override { apply(); }

    void onDisable() override {
        Presence& service = presence();
        service.listen = false;
        service.announce = false;
        service.answer = false;
        service.instances = false;
        service.clear();
    }

private:
    void apply() {
        Presence& service = presence();
        const bool live = enabled();

        service.listen = live && settings.value<bool>("listen", true);
        service.announce = live && settings.value<bool>("announce", true);
        service.answer = live && settings.value<bool>("answer", true);
        service.instances = live && settings.value<bool>("instances", true);

        service.setBadge(settings.value<std::string>("badge", "V"),
                         settings.value<std::string>("badgeColor", "Green"));
    }

    void onChat(ChatReceiveEvent& event) {
        if (event.isCancelled()) return;
        if (!settings.value<bool>("inChat", true)) return;

        const std::string tag = presence().chatTag();
        if (tag.empty()) return;

        const std::string sender = strings::stripFormatting(event.sender);
        if (!sender.empty()) {
            if (presence().knows(sender)) event.sender = tag + " " + event.sender;
            return;
        }

        // Most servers rewrite chat into one string and leave the sender empty. The
        // name is then wherever the server chose to put it, which in practice is the
        // front of the line — far enough in to clear a rank, not so far that someone
        // merely being mentioned gets the badge.
        std::string plain = strings::stripFormatting(event.message);
        plain.resize(std::min<size_t>(plain.size(), 48));

        for (const Peer& peer : presence().list()) {
            if (!strings::containsInsensitive(plain, peer.name)) continue;
            event.message = tag + " " + event.message;
            return;
        }
    }

    // The handshake is swallowed by every client that can read it, this one included,
    // so without this nothing on screen would ever say that a line went out in your
    // name — which is the one thing about this module worth being told.
    void onChatSend(ChatSendEvent& event) {
        if (event.isCancelled()) return;
        if (!settings.value<bool>("notify", true)) return;
        if (!Presence::readHandshake(event.message, nullptr, nullptr)) return;

        Notifications::info("Velyx users", "Said in the chat that you are here.");
    }

    void onFound(PeerFoundEvent& event) {
        const std::string where = event.local ? "on this machine" : "here";

        if (settings.value<bool>("notify", true)) {
            Notifications::info("Velyx user",
                                std::format("{} is running Velyx, {}.", event.name, where));
        }

        if (settings.value<bool>("chatNotice", false)) {
            sdk::game().showClientMessage(
                std::format("{} {} is running Velyx.", presence().chatTag(), event.name));
        }
    }
};

class MenuHint final : public Module {
public:
    MenuHint()
        : Module("menu_hint", "Menu reminder", ModuleCategory::Client,
                 "A corner badge naming the key that opens the client.") {
        settings.toggle("hideAfterFirstOpen", "Hide once the menu has been opened", false);
        settings.slider("hintOpacity", "Opacity", 0.75f, 0.2f, 1.f);

        on(&MenuHint::onRender);
        addKeywords({"hint", "reminder", "key", "menu", "help"});
    }

private:
    void onRender(RenderEvent& event) {
        if (opened_ && settings.value<bool>("hideAfterFirstOpen", false)) return;
        if (const Module* menu = modules().find("clickgui"); menu && menu->enabled()) {
            opened_ = true;
            return;
        }
        if (modules().anyInterfaceOpen()) return;

        Renderer& renderer = *event.renderer;
        const auto& active = theme();
        const float alpha = settings.value<float>("hintOpacity", 0.75f);

        const std::string keys =
            std::string(tr("Open the menu")) + "  " + describeKeybind(config().guiKey) + "   ·   " +
            std::string(tr("Search")) + "  " + describeKeybind(config().searchKey);

        FontSpec spec;
        spec.family = active.fontFamily;
        spec.size = 12.f * active.fontScale;
        spec.weight = FontWeight::Medium;
        spec.valign = TextVAlign::Middle;

        FontSpec brand = spec;
        brand.size = 11.f * active.fontScale;
        brand.weight = FontWeight::Bold;
        const Vec2 size = renderer.measure(keys, spec);
        const float brandWidth = renderer.measure("VELYX", brand).x + 8.f;
        const float height = std::max(30.f, size.y + 10.f);
        const Rect badge = Rect::fromSize(14.f, 14.f, size.x + brandWidth + 42.f, height);

        renderer.fillRounded(badge, active.backgroundDeep.withAlpha(0.55f * alpha), 9.f);
        renderer.strokeRounded(badge, active.border.withAlpha(0.6f * alpha), 9.f, 1.f);

        const Rect mark{badge.left + 6.f, badge.center().y - 10.f, badge.left + 26.f,
                        badge.center().y + 10.f};

        static const std::filesystem::path markFile = Velyx::get().asset("icon.png");
        renderer.drawLogo(markFile, mark, active.liveAccent().fade(alpha));

        const float keysX = mark.right + 8.f + brandWidth;
        renderer.text("VELYX", Rect{mark.right + 8.f, badge.top, keysX, badge.bottom},
                      active.text.withAlpha(alpha), brand);
        renderer.text(keys, Rect{keysX, badge.top, badge.right - 8.f, badge.bottom},
                      active.textMuted.withAlpha(alpha), spec);
    }

    bool opened_ = false;
};

} // namespace

void registerClientModules(ModuleManager& manager) {
    manager.add<PrivacyMode>();
    manager.add<StreamerMode>();
    manager.add<PerformanceMode>();
    manager.add<BatteryMode>();
    manager.add<AccessibilityMode>();
    manager.add<ScreenFilters>();
    manager.add<ScreenshotMode>();
    manager.add<Benchmark>();
    manager.add<PlaytimeHud>();
    manager.add<CustomHitColor>();
    manager.add<CustomDamageTint>();
    manager.add<ClipMarkers>();
    manager.add<VelyxUsers>();
    manager.add<MenuHint>();
}

} // namespace velyx
