#include "CombatModules.hpp"
#include "FeedbackCore.hpp"

#include <algorithm>
#include <cmath>
#include <string>

#include "core/Lang.hpp"
#include "dll/module/HudModule.hpp"
#include "dll/module/ModuleManager.hpp"
#include "dll/modules/Phrase.hpp"
#include "dll/modules/Sound.hpp"
#include "dll/modules/hud/HudModules.hpp"
#include "dll/sdk/Signals.hpp"
#include "dll/ui/Theme.hpp"

namespace velyx {

using namespace feedback;

namespace {

constexpr const char* kGapText =
    "A target cannot be hurt again right away. Clicks closer together than this are ignored.";

// Every attack is announced with no damage, the moment it registers. The same event
// comes back with the drop in health when that attack turns out to have been the last.
bool isAttack(const ActorHurtEvent& event) { return event.byPlayer && event.damage <= 0.f; }
bool isKill(const ActorHurtEvent& event) {
    return event.byPlayer && event.damage > 0.f && event.actor && event.actor->health <= 0.f;
}

// Hits landed without taking one. What it counts is what the game registered, which is
// the honest limit of it: a server may still refuse a hit, and does not say so.
class ComboCounter final : public HudModule {
public:
    ComboCounter()
        : HudModule("combo_counter", "Combo counter",
                    "Hits landed in a row without taking one, and the best of the session.",
                    {0.5f, 0.64f}, HudAnchor::Center) {
        markWaitingUnless("the attack hook", sdk::Signals::attackReady);

        settings.header("Counting");
        settings.slider("window", "Ends after", 3.f, 0.5f, 10.f, "Without landing a hit.", " s");
        settings.toggle("resetOnHurt", "Ends when you are hit", true,
                        "Only on a version of the game where your health can be read.");
        settings.toggle("sameTarget", "Starts over on another target", true);
        settings.slider("gap", "Shortest time between two hits", 0.45f, 0.f, 1.f, kGapText, " s");

        settings.header("Display");
        settings.intSlider("showFrom", "Show from this many hits", 2, 1, 10);
        settings.toggle("showBest", "Best of the session", true);
        settings.toggle("showTimer", "Time left", true);
        settings.intSlider("highlightFrom", "Highlight from this many hits", 5, 2, 30);
        settings.color("highlightColor", "Highlight colour", palette::kHoney);
        settings.button("resetBest", "Forget", [this] { combo_.best = 0; },
                        "The best combo of the session.");

        on(&ComboCounter::onFrame, EventPriority::First);
        on(&ComboCounter::onActorHurt);
        on(&ComboCounter::onHurt);
        on(&ComboCounter::onLeave);
        addKeywords({"combo", "streak", "hits", "pvp", "combat"});
    }

    void onEnable() override { combo_.count = 0; }

    [[nodiscard]] bool relevantNow() const override {
        return placingHud() || worthShowing();
    }

    Vec2 contentSize(Renderer& renderer) override {
        // The last count stays while the element fades, rather than a zero.
        if (worthShowing()) {
            shown_ = combo_;
        } else if (placingHud()) {
            shown_ = {0.6f, 7, std::max(combo_.best, 12u)};
        }
        if (shown_.count == 0) return {};

        number_ = std::to_string(shown_.count);
        caption_ = tr(shown_.count == 1 ? "HIT" : "HITS");
        best_ = settings.value<bool>("showBest", true)
                    ? phrase("Best {}", {std::to_string(shown_.best)}) : std::string{};

        const Vec2 number = renderer.measure(number_, numberFont());
        // Two digits wide from the start, so that the tenth hit does not move the rest.
        numberWidth_ = std::ceil(std::max(number.x, renderer.measure("00", numberFont()).x));
        lineHeight_ = std::ceil(captionFont().size * 1.35f);
        const float side = std::max(renderer.measure(caption_, captionFont()).x,
                                    best_.empty() ? 0.f : renderer.measure(best_, bestFont()).x);
        const float timer = settings.value<bool>("showTimer", true) ? kTimerHeight * scale() : 0.f;
        return {numberWidth_ + kGap * scale() + std::ceil(side),
                std::max(std::ceil(numberFont().size * 1.12f), lineHeight_ * 2.f) + timer};
    }

    void drawContent(Renderer& renderer, const Rect& content) override {
        const Theme& active = theme();
        const bool hot = shown_.count >=
                         static_cast<uint32_t>(settings.value<int>("highlightFrom", 5));
        const Color colour = hot ? settings.value<Color>("highlightColor", palette::kHoney)
                                 : active.liveAccent();
        const bool shadow = settings.value<bool>("textShadow", false);
        const auto draw = [&](const std::string& text, const Rect& at, const Color& tint,
                              const FontSpec& font) {
            if (shadow) renderer.textShadowed(text, at, tint, font);
            else renderer.text(text, at, tint, font);
        };

        const bool timer = settings.value<bool>("showTimer", true);
        const float bottom = content.bottom - (timer ? kTimerHeight * scale() : 0.f);

        FontSpec number = numberFont();
        number.align = TextAlign::Center;
        number.valign = TextVAlign::Middle;
        // A hit that lands is felt: the number swells and settles.
        const float swell = active.animationSpeed <= 0.001f || shown_.age >= kPulse
                                ? 0.f : 1.f - shown_.age / kPulse;
        const Rect left{content.left, content.top, content.left + numberWidth_, bottom};
        const float grow = 1.f + 0.12f * swell * swell;
        renderer.pushScale({grow, grow}, left.center());
        draw(number_, left, colour, number);
        renderer.popTransform();

        const float x = left.right + kGap * scale();
        const float rows = lineHeight_ * (best_.empty() ? 1.f : 2.f);
        const float top = content.top + (bottom - content.top - rows) * 0.5f;
        draw(caption_, {x, top, content.right + 1.f, top + lineHeight_}, textColor(),
             captionFont());
        if (!best_.empty()) {
            draw(best_, {x, top + lineHeight_, content.right + 1.f, top + rows},
                 textColor().fade(0.65f), bestFont());
        }

        if (timer) {
            const float height = 3.f * scale();
            const Rect track{content.left, content.bottom - height, content.right, content.bottom};
            const float window = settings.value<float>("window", 3.f);
            const float remaining = worthShowing() || placingHud()
                                        ? clamp(1.f - shown_.age / window, 0.f, 1.f) : 0.f;
            renderer.fillRounded(track, textColor().fade(0.14f), height * 0.5f);
            if (remaining > 0.01f) {
                renderer.fillRounded({track.left, track.top,
                                      track.left + std::max(height, track.width() * remaining),
                                      track.bottom}, colour, height * 0.5f);
            }
        }
    }

private:
    static constexpr float kGap = 8.f;
    static constexpr float kTimerHeight = 7.f;
    static constexpr float kPulse = 0.18f;

    [[nodiscard]] bool worthShowing() const {
        return combo_.count >= static_cast<uint32_t>(settings.value<int>("showFrom", 2));
    }

    [[nodiscard]] FontSpec numberFont() const { return fontFor(2.1f, FontWeight::Bold); }
    [[nodiscard]] FontSpec captionFont() const {
        FontSpec font = fontFor(0.8f, FontWeight::Bold);
        font.valign = TextVAlign::Middle;
        return font;
    }
    [[nodiscard]] FontSpec bestFont() const {
        FontSpec font = fontFor(0.8f, FontWeight::Medium);
        font.valign = TextVAlign::Middle;
        return font;
    }

    [[nodiscard]] ComboRules rules() const {
        return {settings.value<float>("window", 3.f), settings.value<float>("gap", 0.45f),
                settings.value<bool>("sameTarget", true) ? 1u : 0u};
    }

    void onFrame(FrameEvent& event) {
        if (combo_.count) velyx_combo_tick(&combo_, event.deltaSeconds, rules());
    }

    void onActorHurt(ActorHurtEvent& event) {
        if (!isAttack(event)) return;
        const uintptr_t target = event.actor ? event.actor->address : 0;
        if (velyx_combo_hit(&combo_, target != target_, rules())) target_ = target;
    }

    void onHurt(HurtEvent&) {
        if (settings.value<bool>("resetOnHurt", true)) combo_.count = 0;
    }

    void onLeave(WorldLeaveEvent&) { combo_.count = 0; }

    Combo combo_{};
    Combo shown_{};
    // Compared, never read through.
    uintptr_t target_ = 0;

    std::string number_, caption_, best_;
    float numberWidth_ = 0.f;
    float lineHeight_ = 0.f;
};

class HitSound final : public Module {
public:
    HitSound()
        : Module("hit_sound", "Hit sound", ModuleCategory::Combat,
                 "A short sound the moment one of your hits registers.") {
        markWaitingUnless("the attack hook", sdk::Signals::attackReady);

        settings.header("Hit");
        settings.dropdown("tone", "Sound", "Click", sound::toneNames());
        settings.slider("volume", "Volume", 0.5f, 0.05f, 1.f);
        settings.button("preview", "Play it", [this] { play("tone", "Click"); });
        settings.slider("gap", "Shortest time between two sounds", 0.45f, 0.f, 1.f, kGapText,
                        " s");

        settings.header("Kill");
        settings.toggle("markKills", "A different sound on a kill", true,
                        "Only on a version of the game where the health of others can be read.");
        settings.dropdown("killTone", "Kill sound", "Chime", sound::toneNames());
        settings.button("previewKill", "Play it", [this] { play("killTone", "Chime"); });
        for (const char* id : {"killTone", "previewKill"}) {
            settings.find(id)->visibleWhen = [this] {
                return settings.value<bool>("markKills", true);
            };
        }

        on(&HitSound::onFrame, EventPriority::First);
        on(&HitSound::onActorHurt);
        addKeywords({"hit", "sound", "audio", "ding", "pvp", "combat"});
    }

    void onEnable() override { since_ = 1.f; }

private:
    void play(const char* setting, const char* fallback) const {
        sound::play(sound::toneFromName(settings.value<std::string>(setting, fallback)),
                    settings.value<float>("volume", 0.5f));
    }

    void onFrame(FrameEvent& event) {
        since_ = velyx_feedback_age(since_, event.deltaSeconds);
    }

    void onActorHurt(ActorHurtEvent& event) {
        if (isKill(event)) {
            if (settings.value<bool>("markKills", true)) play("killTone", "Chime");
        } else if (isAttack(event) && since_ >= settings.value<float>("gap", 0.45f)) {
            since_ = 0.f;
            play("tone", "Click");
        }
    }

    float since_ = 1.f;
};

} // namespace

void registerHitFeedback(ModuleManager& manager) {
    manager.add<ComboCounter>();
    manager.add<HitSound>();
}

} // namespace velyx
