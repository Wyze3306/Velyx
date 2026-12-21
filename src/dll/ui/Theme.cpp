#include "Theme.hpp"

#include <algorithm>
#include <chrono>
#include <cstddef>
#include <cstdint>
#include <fstream>
#include <iterator>
#include <memory>
#include <optional>

#include <json/json.hpp>

#include "core/Log.hpp"
#include "core/Paths.hpp"
#include "core/Strings.hpp"
#include "dll/config/JsonFile.hpp"
#include "dll/event/Events.hpp"

namespace velyx {
namespace {

constexpr const char* kLog = "Theme";
constexpr const char* kExtension = ".velyxtheme";

static_assert(sizeof(ThemeLimits) == 12 && offsetof(ThemeLimits, textScale) == 8);
static_assert(sizeof(Color) == 4 * sizeof(float));
extern "C" const char* velyx_builtin_themes();
extern "C" char* velyx_resolve_theme(const char* schema, const char* data, size_t size);
extern "C" void velyx_free_theme(char*);
extern "C" void velyx_theme_limits(const ThemeLimits* layers, ThemeLimits* result);
extern "C" void velyx_theme_accent(Color* rgba, std::uint64_t millis, float speed, bool deep);

nlohmann::json colorToJson(const Color& color) { return color.toHex(true); }

Color colorFromJson(const nlohmann::json& node, const Color& fallback) {
    if (node.is_string()) return Color::fromHex(node.get<std::string>(), fallback);
    return fallback;
}

constexpr std::array<std::string_view, 9> kEasingNames{
    "linear", "outQuad", "outCubic", "outQuart", "outExpo", "inOutQuad", "inOutCubic",
    "outBack", "outElastic"
};

std::string_view easingName(Easing easing) {
    const auto index = static_cast<size_t>(easing);
    return index < kEasingNames.size() ? kEasingNames[index] : "outCubic";
}

Easing easingFromName(std::string_view name) {
    const auto it = std::ranges::find(kEasingNames, name);
    return it == kEasingNames.end() ? Easing::OutCubic : static_cast<Easing>(it - kEasingNames.begin());
}

nlohmann::json serialize(const Theme& theme) {
    nlohmann::json json;

    json["name"] = theme.name;
    json["author"] = theme.author;
    json["description"] = theme.description;
    json["formatVersion"] = 1;

    auto& colors = json["colors"];
    colors["background"] = colorToJson(theme.background);
    colors["backgroundDeep"] = colorToJson(theme.backgroundDeep);
    colors["surface"] = colorToJson(theme.surface);
    colors["surfaceHover"] = colorToJson(theme.surfaceHover);
    colors["border"] = colorToJson(theme.border);
    colors["accent"] = colorToJson(theme.accent);
    colors["accentDeep"] = colorToJson(theme.accentDeep);
    colors["accentGlow"] = colorToJson(theme.accentGlow);
    colors["text"] = colorToJson(theme.text);
    colors["textMuted"] = colorToJson(theme.textMuted);
    colors["textDim"] = colorToJson(theme.textDim);
    colors["danger"] = colorToJson(theme.danger);
    colors["warning"] = colorToJson(theme.warning);
    colors["success"] = colorToJson(theme.success);
    colors["selected"] = colorToJson(theme.selected);
    colors["shadow"] = colorToJson(theme.shadowColor);
    colors["rgbAccent"] = theme.rgbAccent;
    colors["rgbSpeed"] = theme.rgbSpeed;

    auto& shape = json["shape"];
    shape["radius"] = theme.radius;
    shape["panelRadius"] = theme.panelRadius;
    shape["borderWidth"] = theme.borderWidth;
    shape["spacing"] = theme.spacing;

    auto& type = json["typography"];
    type["family"] = theme.fontFamily;
    type["mono"] = theme.monoFamily;
    type["scale"] = theme.fontScale;
    type["letterSpacing"] = theme.letterSpacing;

    auto& effects = json["effects"];
    effects["blur"] = theme.blur;
    effects["blurSigma"] = theme.blurSigma;
    effects["shadows"] = theme.shadows;
    effects["shadowSpread"] = theme.shadowSpread;
    effects["panelOpacity"] = theme.panelOpacity;

    auto& motion = json["motion"];
    motion["speed"] = theme.animationSpeed;
    motion["easing"] = easingName(theme.easing);

    return json;
}

Theme deserialize(const nlohmann::json& json) {
    Theme theme;

    theme.name = json.value("name", theme.name);
    theme.author = json.value("author", theme.author);
    theme.description = json.value("description", std::string{});

    if (json.contains("colors")) {
        const auto& c = json["colors"];
        theme.background = colorFromJson(c.value("background", nlohmann::json{}), theme.background);
        theme.backgroundDeep = colorFromJson(c.value("backgroundDeep", nlohmann::json{}), theme.backgroundDeep);
        theme.surface = colorFromJson(c.value("surface", nlohmann::json{}), theme.surface);
        theme.surfaceHover = colorFromJson(c.value("surfaceHover", nlohmann::json{}), theme.surfaceHover);
        theme.border = colorFromJson(c.value("border", nlohmann::json{}), theme.border);
        theme.accent = colorFromJson(c.value("accent", nlohmann::json{}), theme.accent);
        theme.accentDeep = colorFromJson(c.value("accentDeep", nlohmann::json{}), theme.accentDeep);
        theme.accentGlow = colorFromJson(c.value("accentGlow", nlohmann::json{}), theme.accentGlow);
        theme.text = colorFromJson(c.value("text", nlohmann::json{}), theme.text);
        theme.textMuted = colorFromJson(c.value("textMuted", nlohmann::json{}), theme.textMuted);
        theme.textDim = colorFromJson(c.value("textDim", nlohmann::json{}), theme.textDim);
        theme.danger = colorFromJson(c.value("danger", nlohmann::json{}), theme.danger);
        theme.warning = colorFromJson(c.value("warning", nlohmann::json{}), theme.warning);
        theme.success = colorFromJson(c.value("success", nlohmann::json{}), theme.success);
        theme.selected = colorFromJson(c.value("selected", nlohmann::json{}), theme.selected);
        theme.shadowColor = colorFromJson(c.value("shadow", nlohmann::json{}), theme.shadowColor);
        theme.rgbAccent = c.value("rgbAccent", theme.rgbAccent);
        theme.rgbSpeed = c.value("rgbSpeed", theme.rgbSpeed);
    }

    if (json.contains("shape")) {
        const auto& s = json["shape"];
        theme.radius = s.value("radius", theme.radius);
        theme.panelRadius = s.value("panelRadius", theme.panelRadius);
        theme.borderWidth = s.value("borderWidth", theme.borderWidth);
        theme.spacing = s.value("spacing", theme.spacing);
    }

    if (json.contains("typography")) {
        const auto& t = json["typography"];
        theme.fontFamily = t.value("family", theme.fontFamily);
        theme.monoFamily = t.value("mono", theme.monoFamily);
        theme.fontScale = t.value("scale", theme.fontScale);
        theme.letterSpacing = t.value("letterSpacing", theme.letterSpacing);
    }

    if (json.contains("effects")) {
        const auto& e = json["effects"];
        theme.blur = e.value("blur", theme.blur);
        theme.blurSigma = e.value("blurSigma", theme.blurSigma);
        theme.shadows = e.value("shadows", theme.shadows);
        theme.shadowSpread = e.value("shadowSpread", theme.shadowSpread);
        theme.panelOpacity = e.value("panelOpacity", theme.panelOpacity);
    }

    if (json.contains("motion")) {
        const auto& m = json["motion"];
        theme.animationSpeed = m.value("speed", theme.animationSpeed);
        theme.easing = easingFromName(m.value("easing", std::string("outCubic")));
    }

    return theme;
}

const std::vector<Theme>& builtIns() {
    static const std::vector<Theme> themes = [] {
        std::vector<Theme> result;
        for (const auto& doc : nlohmann::json::parse(velyx_builtin_themes())) {
            result.push_back(deserialize(doc));
        }
        return result;
    }();
    return themes;
}

std::optional<Theme> readTheme(std::string_view bytes) {
    static const std::string schema = serialize(Theme{}).dump();
    const std::unique_ptr<char, decltype(&velyx_free_theme)> resolved(
        velyx_resolve_theme(schema.c_str(), bytes.data(), bytes.size()), &velyx_free_theme);
    if (!resolved) return std::nullopt;
    try {
        return deserialize(nlohmann::json::parse(resolved.get()));
    } catch (const nlohmann::json::exception& e) {
        Log::warn(kLog, "invalid theme: {}", e.what());
        return std::nullopt;
    }
}

std::optional<Theme> readThemeFile(const std::filesystem::path& path) {
    std::ifstream stream(path, std::ios::binary);
    if (!stream) return std::nullopt;
    const std::string bytes(std::istreambuf_iterator<char>{stream}, {});
    return readTheme(bytes);
}

Color animatedAccent(Color color, float speed, bool deep) {
    using namespace std::chrono;
    const auto now = duration_cast<milliseconds>(steady_clock::now().time_since_epoch()).count();
    velyx_theme_accent(&color, static_cast<std::uint64_t>(now), speed, deep);
    return color;
}

}

Color Theme::liveAccent() const {
    return rgbAccent ? animatedAccent(accent, rgbSpeed, false) : accent;
}

Color Theme::liveAccentDeep() const {
    return rgbAccent ? animatedAccent(accent, rgbSpeed, true) : accentDeep;
}

Color Theme::selection() const {
    return selected.a > 0.f && !rgbAccent ? selected : lerp(surface, liveAccent(), 0.2f);
}

float Theme::motion(float base) const {
    if (animationSpeed <= 0.001f) return 1e6f;
    return base * animationSpeed;
}

ThemeManager& ThemeManager::get() {
    static ThemeManager instance;
    return instance;
}

void ThemeManager::setLimits(ThemeLayer layer, ThemeLimits limits) {
    auto& previous = limits_[static_cast<size_t>(layer)];
    if (previous == limits) return;
    previous = limits;
    dirty_ = true;
}

const Theme& ThemeManager::active() {
    auto& manager = get();
    if (!manager.dirty_) return hud_ ? manager.overlay_ : manager.effective_;

    ThemeLimits limits;
    velyx_theme_limits(manager.limits_.data(), &limits);
    const auto* contrast = limits.contrast ? manager.find("Contrast") : nullptr;
    auto& effective = manager.effective_;
    effective = contrast ? *contrast : manager.current_;
    if (limits.noBlur) effective.blur = false;
    if (limits.noShadows) effective.shadows = false;
    if (limits.noMotion) effective.animationSpeed = 0.f;
    if (limits.thickBorders) effective.borderWidth = std::max(2.f, effective.borderWidth);
    if (limits.textScale > 0.f) effective.fontScale = limits.textScale;

    auto& overlay = manager.overlay_;
    overlay = effective;
    if (effective.isLight()) {
        const Theme& dark = builtIns().front();
        overlay.background = dark.background;
        overlay.backgroundDeep = dark.backgroundDeep;
        overlay.surface = dark.surface;
        overlay.surfaceHover = dark.surfaceHover;
        overlay.border = dark.border;
        overlay.text = dark.text;
        overlay.textMuted = dark.textMuted;
        overlay.textDim = dark.textDim;
        overlay.selected = dark.selected;
        overlay.danger = dark.danger;
        overlay.warning = dark.warning;
        overlay.success = dark.success;
        overlay.shadowColor = dark.shadowColor;
        float h, s, v;
        effective.accent.toHsv(h, s, v);
        overlay.accent = Color::fromHsv(h, s * 0.52f, 1.f);
        overlay.accentDeep = effective.accent;
        overlay.accentGlow = overlay.accent.lighten(0.1f);
    }
    manager.dirty_ = false;
    return hud_ ? overlay : effective;
}

bool ThemeManager::isBuiltIn(const std::string& name) {
    return std::ranges::any_of(builtIns(), [&](const Theme& entry) { return entry.name == name; });
}

void ThemeManager::load() {
    themes_ = builtIns();

    std::error_code ec;
    std::filesystem::create_directories(Paths::themes(), ec);

    int loaded = 0;
    for (const auto& entry : std::filesystem::directory_iterator(Paths::themes(), ec)) {
        if (!entry.is_regular_file(ec)) continue;
        if (entry.path().extension() != kExtension) continue;

        auto entryTheme = readThemeFile(entry.path());
        if (!entryTheme) {
            Log::warn(kLog, "invalid theme file: {}", strings::toUtf8(entry.path().filename().native()));
            continue;
        }
        if (entryTheme->name.empty()) entryTheme->name = strings::toUtf8(entry.path().stem().native());
        if (isBuiltIn(entryTheme->name)) entryTheme->name += " (copy)";
        themes_.push_back(std::move(*entryTheme));
        ++loaded;
    }

    mutableCurrent() = themes_.front();
    Log::info(kLog, "{} built-in + {} user theme(s)", builtIns().size(), loaded);
}

const Theme* ThemeManager::find(const std::string& name) const {
    const auto it = std::ranges::find_if(themes_, [&](const Theme& t) { return t.name == name; });
    return it == themes_.end() ? nullptr : &*it;
}

bool ThemeManager::apply(const std::string& name) {
    const Theme* found = find(name);
    if (!found) {
        Log::warn(kLog, "no theme named '{}'", name);
        return false;
    }

    mutableCurrent() = *found;

    ThemeChangeEvent event;
    event.name = name;
    events().emit(event);

    Log::info(kLog, "theme -> {}", name);
    return true;
}

bool ThemeManager::save(const Theme& theme) {
    Theme copy = theme;
    if (isBuiltIn(copy.name)) copy.name += " (copy)";

    const auto path = Paths::themes() / (Paths::sanitize(copy.name) + kExtension);
    if (!saveJson(path, serialize(copy))) {
        Log::error(kLog, "could not write {}", path.string());
        return false;
    }

    if (auto* existing = const_cast<Theme*>(find(copy.name))) {
        *existing = copy;
    } else {
        themes_.push_back(copy);
    }

    mutableCurrent() = copy;

    ThemeChangeEvent event;
    event.name = copy.name;
    events().emit(event);

    Log::info(kLog, "saved theme '{}'", copy.name);
    return true;
}

bool ThemeManager::remove(const std::string& name) {
    if (isBuiltIn(name)) return false;

    std::error_code ec;
    std::filesystem::remove(Paths::themes() / (Paths::sanitize(name) + kExtension), ec);

    std::erase_if(themes_, [&](const Theme& t) { return t.name == name; });

    if (current_.name == name) apply(builtIns().front().name);
    return true;
}

bool ThemeManager::exportTo(const std::string& name, const std::filesystem::path& destination) const {
    const Theme* found = find(name);
    if (!found) return false;

    std::ofstream stream(destination);
    if (!stream) return false;

    stream << serialize(*found).dump(2);
    return true;
}

bool ThemeManager::importFrom(const std::filesystem::path& source, std::string* importedName) {
    auto imported = readThemeFile(source);
    if (!imported) return false;
    if (imported->name.empty()) imported->name = strings::toUtf8(source.stem().native());
    if (!save(*imported)) return false;
    if (importedName) *importedName = current_.name;
    return true;
}

std::string ThemeManager::exportCode() const {
    return "VELYXTHEME1:" + strings::base64Encode(serialize(current_).dump());
}

bool ThemeManager::importCode(std::string_view code, std::string* importedName) {
    constexpr std::string_view kPrefix = "VELYXTHEME1:";

    std::string_view body = strings::trim(code);
    if (!strings::startsWith(body, kPrefix)) {
        Log::warn(kLog, "unrecognised theme code");
        return false;
    }
    body.remove_prefix(kPrefix.size());

    const auto decoded = strings::base64Decode(body);
    if (!decoded) {
        Log::warn(kLog, "theme code is corrupt");
        return false;
    }

    auto imported = readTheme(*decoded);
    if (!imported) return false;
    if (imported->name.empty()) imported->name = "Theme imported";
    if (!save(*imported)) return false;
    if (importedName) *importedName = current_.name;
    return true;
}

std::vector<std::string> ThemeManager::names() const {
    std::vector<std::string> result;
    result.reserve(themes_.size());
    for (const Theme& t : themes_) result.push_back(t.name);
    return result;
}

}
