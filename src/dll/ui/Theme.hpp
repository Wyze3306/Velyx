#pragma once

#include <array>
#include <filesystem>
#include <string>
#include <vector>

#include "core/Color.hpp"
#include "core/Math.hpp"

namespace velyx {

struct Theme {
    std::string name = "Velyx";
    std::string author = "Velyx";
    std::string description;

    Color background = palette::kSlate;
    Color backgroundDeep = palette::kInk;
    Color surface = palette::kGraphite;
    Color surfaceHover = palette::kSteel;
    Color border = palette::kLine;
    Color accent = palette::kMint;
    Color accentDeep = palette::kJade;
    Color accentGlow = palette::kGlow;
    Color text = palette::kSnow;
    Color textMuted = palette::kAsh;
    Color textDim = palette::kDim;
    Color danger = palette::kEmber;
    Color warning = palette::kHoney;
    Color success = palette::kMint;

    // Behind a selected row. Themes saved before it existed leave it transparent,
    // which derives it from the accent.
    Color selected = Color{0.f, 0.f, 0.f, 0.f};

    bool rgbAccent = false;
    float rgbSpeed = 1.f;

    float radius = 9.f;
    float panelRadius = 14.f;
    float borderWidth = 1.f;
    float spacing = 8.f;

    std::string fontFamily = "Space Grotesk";
    std::string monoFamily = "JetBrains Mono";
    float fontScale = 1.f;
    float letterSpacing = 0.f;

    bool blur = true;
    float blurSigma = 9.f;
    bool shadows = true;
    float shadowSpread = 14.f;
    Color shadowColor = Color::rgb8(0, 0, 0, 150);
    float panelOpacity = 0.96f;

    float animationSpeed = 1.f;
    Easing easing = Easing::OutCubic;

    [[nodiscard]] Color liveAccent() const;
    [[nodiscard]] Color liveAccentDeep() const;

    [[nodiscard]] Color onAccent() const { return liveAccent().readableForeground(); }
    [[nodiscard]] Color selection() const;
    [[nodiscard]] bool isLight() const { return background.light(); }

    // Cards sit inside the panel, so their corners are a little tighter.
    [[nodiscard]] float cardRadius() const { return panelRadius * 0.83f; }

    [[nodiscard]] float motion(float base = 12.f) const;

    [[nodiscard]] float scaled(float size) const { return size * fontScale; }
};

// Temporary effects are independent of the saved theme and each other.
enum class ThemeLayer { Performance, Battery, Accessibility };
struct ThemeLimits {
    bool noBlur = false;
    bool noShadows = false;
    bool noMotion = false;
    bool contrast = false;
    bool thickBorders = false;
    float textScale = 0.f;
    bool operator==(const ThemeLimits&) const = default;
};

class ThemeManager {
public:
    static ThemeManager& get();

    void load();

    [[nodiscard]] const Theme& current() const { return current_; }
    [[nodiscard]] Theme& mutableCurrent() {
        dirty_ = true;
        return current_;
    }
    void setLimits(ThemeLayer layer, ThemeLimits limits);

    bool apply(const std::string& name);

    bool save(const Theme& theme);

    bool remove(const std::string& name);

    bool exportTo(const std::string& name, const std::filesystem::path& destination) const;
    bool importFrom(const std::filesystem::path& source, std::string* importedName = nullptr);

    // The same one-line format profiles use, for the look of the interface: it is not
    // tied to a profile, so it is shared on its own.
    [[nodiscard]] std::string exportCode() const;
    bool importCode(std::string_view code, std::string* importedName = nullptr);

    [[nodiscard]] std::vector<std::string> names() const;
    [[nodiscard]] const std::vector<Theme>& all() const { return themes_; }
    [[nodiscard]] static bool isBuiltIn(const std::string& name);

    [[nodiscard]] static const Theme& active();

    // HUD elements draw on their own dark cards, straight over the game. While one of
    // these is alive a light theme lends them its accent and keeps the text readable.
    // Render thread only.
    class HudScope {
    public:
        HudScope() { hud_ = true; }
        ~HudScope() { hud_ = false; }
        HudScope(const HudScope&) = delete;
        HudScope& operator=(const HudScope&) = delete;
    };

private:
    ThemeManager() = default;

    [[nodiscard]] const Theme* find(const std::string& name) const;

    std::vector<Theme> themes_;
    Theme current_;
    Theme effective_;
    Theme overlay_;
    inline static bool hud_ = false;
    std::array<ThemeLimits, 3> limits_{};
    bool dirty_ = true;
};

inline const Theme& theme() { return ThemeManager::active(); }

}
