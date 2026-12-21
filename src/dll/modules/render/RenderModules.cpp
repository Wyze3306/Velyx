#include "RenderModules.hpp"

#include <algorithm>
#include <array>
#include <atomic>
#include <chrono>
#include <string_view>
#include <vector>

#include "dll/ui/AnimationCore.hpp"
#include "dll/module/HudModule.hpp"
#include "dll/module/ModuleManager.hpp"
#include "dll/sdk/Game.hpp"
#include "dll/ui/Theme.hpp"

namespace velyx {
namespace {

constexpr std::array<std::string_view, 6> kStyles{
    "Cross", "Cross + dot", "Dot", "Circle", "Inverted T", "Brackets"
};

class Crosshair final : public HudModule {
public:
    Crosshair()
        : HudModule("crosshair", "Crosshair", "A crosshair of your own: shape, colour and gap.",
                    {0.5f, 0.5f}, HudAnchor::Center) {
        settings.set("background", SettingValue{false});
        settings.set("shadow", SettingValue{false});
        settings.set("padding", SettingValue{0.f});

        settings.header("Shape");
        settings.dropdown("style", "Style", "Cross",
                          std::vector<std::string>(kStyles.begin(), kStyles.end()));
        settings.slider("length", "Arm length", 7.f, 1.f, 30.f, "", "px");
        settings.slider("gap", "Centre gap", 4.f, 0.f, 24.f, "", "px");
        settings.slider("thickness", "Thickness", 2.f, 1.f, 8.f, "", "px");
        settings.slider("dotSize", "Dot size", 2.f, 0.5f, 10.f, "", "px");

        settings.header("Colours");
        settings.toggle("useThemeAccent", "Theme colour", false);
        settings.color("color", "Colour", Color::rgb8(255, 255, 255, 230));
        settings.toggle("outline", "Outline", true);
        settings.color("outlineColor", "Outline colour", Color::rgb8(0, 0, 0, 160));
        settings.toggle("hitFlash", "Flash on hit", true);
        settings.color("hitColor", "Hit colour", palette::kLavender);
        settings.slider("hitDuration", "Flash duration", 0.25f, 0.05f, 1.f, "", " s");

        settings.header("Dynamic");
        settings.toggle("dynamic", "Dynamic gap", false,
                        "The crosshair opens as you move and closes when you stop.");
        settings.slider("spread", "Amount", 6.f, 1.f, 24.f, "", "px");
        settings.toggle("hideInMenus", "Hide in menus", true);

        settings.find("color")->visibleWhen = [this] {
            return !settings.value<bool>("useThemeAccent", false);
        };
        settings.find("outlineColor")->visibleWhen = [this] {
            return settings.value<bool>("outline", true);
        };
        settings.find("hitColor")->visibleWhen = [this] {
            return settings.value<bool>("hitFlash", true);
        };
        settings.find("hitDuration")->visibleWhen = [this] {
            return settings.value<bool>("hitFlash", true);
        };
        settings.find("spread")->visibleWhen = [this] {
            return settings.value<bool>("dynamic", false);
        };
        settings.find("dotSize")->visibleWhen = [this] {
            const std::string style = settings.value<std::string>("style", "Cross");
            return style == "Dot" || style == "Cross + dot";
        };

        settings.header("Java");
        settings.toggle("javaAttackIndicator", "Java attack indicator", false,
                        "A visual timer after each left click. It does not measure game cooldowns.");
        settings.slider("attackDuration", "Time between clicks", 0.625f, 0.1f, 2.f, "", " s");
        settings.toggle("attackSwing", "Swing on click", true);
        for (const char* id : {"attackDuration", "attackSwing"}) {
            settings.find(id)->visibleWhen = [this] {
                return settings.value<bool>("javaAttackIndicator", false);
            };
        }
        on(&Crosshair::onActorHurt);
        on(&Crosshair::onMouse, EventPriority::Low);
        addKeywords({"crosshair", "reticle", "java", "cooldown"});
    }

    bool relevantNow() const override {
        if (settings.value<bool>("hideInMenus", true) && sdk::game().inMenu()) return false;
        return true;
    }

    void onEnable() override {
        frame_ = {};
        click_.store(0, std::memory_order_relaxed);
        hit_ = 0;
    }

    Vec2 contentSize(Renderer& renderer) override {
        // HudModule calls this once, immediately before drawing. Calculate both
        // geometry and bounds here so the animated bars never lag their clip rect.
        const auto& style = settings.get<std::string>("style");
        const auto it = std::ranges::find(kStyles, style);
        const auto index = static_cast<std::uint32_t>(it - kStyles.begin());
        const bool dynamic = settings.value<bool>("dynamic", false);
        const bool showTimer = settings.value<bool>("javaAttackIndicator", false) &&
                               !sdk::game().inMenu();
        if (!showTimer) click_.store(0, std::memory_order_relaxed);
        const auto click = click_.load(std::memory_order_relaxed);
        const auto now = click || hit_ ? timestamp() : 0;
        const auto age = [now](std::int64_t start) {
            return start ? static_cast<float>(now - start) / 1'000'000.f : -1.f;
        };

        const animation::CrosshairInput input{
            index, scale(),
            settings.value<float>("length", 7.f),
            settings.value<float>("gap", 4.f),
            settings.value<float>("thickness", 2.f),
            settings.value<float>("dotSize", 2.f),
            dynamic ? sdk::game().horizontalSpeed() : 0.f,
            dynamic ? settings.value<float>("spread", 6.f) : 0.f,
            renderer.delta(), theme().animationSpeed,
            age(click), showTimer ? settings.value<float>("attackDuration", 0.625f) : 0.f,
            settings.value<bool>("attackSwing", true) ? 1.f : 0.f,
            age(hit_), settings.value<float>("hitDuration", 0.25f)
        };
        animation::velyx_crosshair(&input, &frame_);
        return {frame_.width, frame_.height};
    }

    void drawContent(Renderer& renderer, const Rect& content) override {
        const auto& f = frame_;
        const Vec2 centre = content.center();
        const auto rect = [centre](const animation::Bar& b) {
            return Rect{b.left, b.top, b.right, b.bottom}.translated(centre);
        };
        Color colour = settings.value<bool>("useThemeAccent", false)
                           ? theme().liveAccent()
                           : settings.value<Color>("color", Color::rgb8(255, 255, 255, 230));
        if (settings.value<bool>("hitFlash", true) && f.flash > 0.001f) {
            colour = lerp(colour, settings.value<Color>("hitColor", palette::kLavender), f.flash);
        }
        const bool outline = settings.value<bool>("outline", true);
        const Color edge = settings.value<Color>("outlineColor", Color::rgb8(0, 0, 0, 160));
        if (outline) {
            for (std::uint32_t i = 0; i < f.count; ++i) {
                renderer.fillRounded(rect(f.bars[i]).inflated(1.f), edge, 1.f);
            }
            if (f.ring > 0.f) renderer.strokeCircle(centre, f.ring, edge, f.thickness + 2.f);
            if (f.dot > 0.f) renderer.fillCircle(centre, f.dot + 1.f, edge);
        }
        for (std::uint32_t i = 0; i < f.count; ++i) {
            renderer.fillRounded(rect(f.bars[i]), colour, f.thickness * 0.35f);
        }
        if (f.ring > 0.f) renderer.strokeCircle(centre, f.ring, colour, f.thickness);
        if (f.dot > 0.f) renderer.fillCircle(centre, f.dot, colour);

        if (f.track.right > f.track.left) {
            auto bar = rect(f.track);
            renderer.fillRect(bar, Color::rgb8(12, 12, 24, 184));
            bar.right = bar.left + bar.width() * f.fill;
            if (f.fill > 0.f) renderer.fillRect(bar, colour);
        }
    }

private:
    static std::int64_t timestamp() {
        using namespace std::chrono;
        return duration_cast<microseconds>(steady_clock::now().time_since_epoch()).count();
    }

    void onMouse(MouseEvent& event) {
        // The window thread only publishes a time. Client UI clicks are
        // cancelled earlier in the event bus and never restart this timer.
        if (event.action == MouseAction::Press && event.button == MouseButton::Left) {
            click_.store(timestamp(), std::memory_order_relaxed);
        }
    }

    void onActorHurt(ActorHurtEvent& event) {
        if (event.byPlayer) hit_ = timestamp();
    }

    std::atomic<std::int64_t> click_{0};
    std::int64_t hit_ = 0;
    animation::CrosshairFrame frame_{};
};

} // namespace

void registerRenderModules(ModuleManager& manager) {
    manager.add<Crosshair>();
}

} // namespace velyx
