#include "Setting.hpp"
#include "SettingsCore.hpp"
#include <algorithm>
#include <array>
#include <limits>
#include <stdexcept>
#include <utility>

#include "core/Lang.hpp"
#include "core/Log.hpp"
#include "dll/hook/hooks/WindowHook.hpp"

namespace velyx {
namespace {
constexpr const char* kLog = "Settings";
}

// Only built-in IDs are indexed. Always verify the full string on a hit.
// Callers use a linear fallback if the table no longer has a free slot.
std::size_t Settings::slot(std::string_view id) const {
    auto pos = (id.size() * 19u + id.front() * 31u + id.back()) % slots_.size();
    while (const auto index = slots_[pos]) {
        if (settings_[index - 1].id == id) break;
        pos = (pos + 1) % slots_.size();
    }
    return pos;
}

Setting& Settings::add(Setting setting) {
    if (!setting.id.empty() && has(setting.id)) {
        throw std::runtime_error("duplicate setting id: " + setting.id);
    }
    const auto& added = settings_.emplace_back(std::move(setting));
    if (!added.id.empty() && settings_.size() < slots_.size())
        slots_[slot(added.id)] = static_cast<std::uint8_t>(settings_.size());
    return settings_.back();
}

Setting& Settings::toggle(std::string id, std::string label, bool value, std::string description) {
    Setting setting;
    setting.id = std::move(id);
    setting.label = std::move(label);
    setting.description = std::move(description);
    setting.type = SettingType::Toggle;
    setting.value = value;
    setting.fallback = value;
    return add(std::move(setting));
}

Setting& Settings::slider(std::string id, std::string label, float value, float min, float max,
                          std::string description, std::string unit) {
    Setting setting;
    setting.id = std::move(id);
    setting.label = std::move(label);
    setting.description = std::move(description);
    setting.type = SettingType::Slider;
    setting.value = value;
    setting.fallback = value;
    setting.min = min;
    setting.max = max;
    setting.unit = std::move(unit);
    return add(std::move(setting));
}

Setting& Settings::intSlider(std::string id, std::string label, int value, int min, int max,
                             std::string description, std::string unit) {
    Setting setting;
    setting.id = std::move(id);
    setting.label = std::move(label);
    setting.description = std::move(description);
    setting.type = SettingType::IntSlider;
    setting.value = value;
    setting.fallback = value;
    setting.min = static_cast<float>(min);
    setting.max = static_cast<float>(max);
    setting.step = 1.f;
    setting.unit = std::move(unit);
    return add(std::move(setting));
}

Setting& Settings::text(std::string id, std::string label, std::string value,
                        std::string description) {
    Setting setting;
    setting.id = std::move(id);
    setting.label = std::move(label);
    setting.description = std::move(description);
    setting.type = SettingType::Text;
    setting.value = value;
    setting.fallback = std::move(value);
    return add(std::move(setting));
}

Setting& Settings::dropdown(std::string id, std::string label, std::string value,
                            std::vector<std::string> options, std::string description) {
    Setting setting;
    setting.id = std::move(id);
    setting.label = std::move(label);
    setting.description = std::move(description);
    setting.type = SettingType::Dropdown;
    setting.value = value;
    setting.fallback = std::move(value);
    setting.options = std::move(options);
    return add(std::move(setting));
}

Setting& Settings::color(std::string id, std::string label, Color value, std::string description) {
    Setting setting;
    setting.id = std::move(id);
    setting.label = std::move(label);
    setting.description = std::move(description);
    setting.type = SettingType::Color;
    setting.value = value;
    setting.fallback = value;
    return add(std::move(setting));
}

Setting& Settings::keybind(std::string id, std::string label, Keybind value,
                           std::string description) {
    Setting setting;
    setting.id = std::move(id);
    setting.label = std::move(label);
    setting.description = std::move(description);
    setting.type = SettingType::Keybind;
    setting.value = value;
    setting.fallback = value;
    return add(std::move(setting));
}

Setting& Settings::position(std::string id, std::string label, Vec2 value,
                            std::string description) {
    Setting setting;
    setting.id = std::move(id);
    setting.label = std::move(label);
    setting.description = std::move(description);
    setting.type = SettingType::Position;
    setting.value = value;
    setting.fallback = value;
    return add(std::move(setting));
}

Setting& Settings::header(std::string label) {
    Setting setting;
    setting.label = std::move(label);
    setting.type = SettingType::Header;
    return add(std::move(setting));
}

Setting& Settings::button(std::string id, std::string label, std::function<void()> action,
                          std::string description) {
    Setting setting;
    setting.id = std::move(id);
    setting.label = std::move(label);
    setting.description = std::move(description);
    setting.type = SettingType::Button;
    setting.action = std::move(action);
    return add(std::move(setting));
}

Setting* Settings::find(std::string_view id) {
    return const_cast<Setting*>(std::as_const(*this).find(id));
}

const Setting* Settings::find(std::string_view id) const {
    if (!id.empty() && settings_.size() < slots_.size()) {
        const auto index = slots_[slot(id)];
        return index == 0 ? nullptr : &settings_[index - 1];
    }
    const auto it = std::ranges::find(settings_, id, &Setting::id);
    return it == settings_.end() ? nullptr : &*it;
}

namespace {
SettingValue bounded(const Setting& setting, const SettingValue& value) {
    switch (setting.type) {
        case SettingType::Slider:
            return static_cast<float>(rules::velyx_setting_number(
                std::get<float>(value), std::get<float>(setting.value), setting.min, setting.max, false));
        case SettingType::IntSlider:
            return static_cast<int>(rules::velyx_setting_number(
                std::get<int>(value), std::get<int>(setting.value), setting.min, setting.max, true));
        case SettingType::Dropdown:
            if (!setting.options.empty() &&
                std::ranges::find(setting.options, std::get<std::string>(value)) == setting.options.end())
                return setting.fallback;
            break;
        case SettingType::Position:
            return rules::fromPoint(rules::velyx_setting_position(
                rules::point(std::get<Vec2>(value)), rules::point(std::get<Vec2>(setting.value))));
        case SettingType::Keybind: {
            const auto& b = std::get<Keybind>(value);
            const auto out = rules::velyx_setting_bind(b.key, static_cast<int>(b.mode),
                b.ctrl, b.shift, b.alt, rules::binding(std::get<Keybind>(setting.value)));
            return Keybind{out.key, out.ctrl, out.shift, out.alt, static_cast<Keybind::Mode>(out.mode)};
        }
        default: break;
    }
    return value;
}
}

bool Settings::set(std::string_view id, const SettingValue& value) {
    Setting* setting = find(id);
    if (!setting) return false;

    if (setting->value.index() != value.index()) {
        Log::warn(kLog, "type mismatch writing '{}'", id);
        return false;
    }

    setting->value = bounded(*setting, value);
    if (setting->onChange) setting->onChange();
    return true;
}

void Settings::resetAll() {
    for (Setting& setting : settings_) {
        if (!setting.hasValue()) continue;
        setting.reset();
        if (setting.onChange) setting.onChange();
    }
}

nlohmann::json toJson(const SettingValue& value) {
    return std::visit(
        [](const auto& held) -> nlohmann::json {
            using T = std::decay_t<decltype(held)>;

            if constexpr (std::is_same_v<T, std::monostate>) {
                return nullptr;
            } else if constexpr (std::is_same_v<T, Color>) {
                return held.toHex(true);
            } else if constexpr (std::is_same_v<T, Keybind>) {
                nlohmann::json json;
                json["key"] = held.key;
                json["ctrl"] = held.ctrl;
                json["shift"] = held.shift;
                json["alt"] = held.alt;
                json["mode"] = static_cast<int>(held.mode);
                return json;
            } else if constexpr (std::is_same_v<T, Vec2>) {
                return nlohmann::json{{"x", held.x}, {"y", held.y}};
            } else {
                return held;
            }
        },
        value);
}

SettingValue fromJson(const nlohmann::json& json, const SettingValue& fallback) {
    try {
        return std::visit(
            [&](const auto& held) -> SettingValue {
                using T = std::decay_t<decltype(held)>;

                if constexpr (std::is_same_v<T, std::monostate>) {
                    return std::monostate{};
                } else if constexpr (std::is_same_v<T, Color>) {
                    if (!json.is_string()) return held;
                    const auto& text = json.get_ref<const std::string&>();
                    std::uint8_t channels[4]{};
                    if (!rules::velyx_setting_colour(rules::label(text), channels)) return held;
                    return Color::rgb8(channels[0], channels[1], channels[2], channels[3]);
                } else if constexpr (std::is_same_v<T, Keybind>) {
                    if (!json.is_object()) return held;
                    const auto out = rules::velyx_setting_bind(
                        json.value("key", static_cast<double>(held.key)),
                        json.value("mode", static_cast<double>(held.mode)),
                        json.value("ctrl", held.ctrl), json.value("shift", held.shift),
                        json.value("alt", held.alt), rules::binding(held));
                    return Keybind{out.key, out.ctrl, out.shift, out.alt,
                                   static_cast<Keybind::Mode>(out.mode)};
                } else if constexpr (std::is_same_v<T, Vec2>) {
                    if (!json.is_object()) return held;
                    return rules::fromPoint(rules::velyx_setting_position(
                        {json.value("x", held.x), json.value("y", held.y)}, rules::point(held)));
                } else if constexpr (std::is_same_v<T, bool>) {
                    return json.is_boolean() ? json.get<bool>() : held;
                } else if constexpr (std::is_arithmetic_v<T>) {
                    if (!json.is_number()) return held;
                    return static_cast<T>(rules::velyx_setting_number(
                        json.get<double>(), held, std::numeric_limits<T>::lowest(),
                        std::numeric_limits<T>::max(), std::is_integral_v<T>));
                } else {
                    return json.is_string() ? json.get<std::string>() : held;
                }
            },
            fallback);
    } catch (const nlohmann::json::exception&) {
        return fallback;
    }
}

nlohmann::json Settings::save() const {
    nlohmann::json json = nlohmann::json::object();

    for (const Setting& setting : settings_) {
        if (!setting.hasValue() || setting.id.empty()) continue;
        json[setting.id] = toJson(setting.value);
    }

    return json;
}

// HUD elements used to be green out of the box and every profile wrote that down.
// A colour nobody touched follows the current look instead.
static bool formerDefault(const Setting& setting, const nlohmann::json& saved) {
    if (setting.type != SettingType::Color || !saved.is_string()) return false;
    constexpr std::array<std::pair<std::string_view, std::string_view>, 4> kFormer{{
        {"backgroundColor", "#0B1F17A0"}, {"borderColor", "#3DDC8499"},
        {"idleColor", "#0B1F17AA"}, {"pressedColor", "#3DDC84FF"},
    }};
    const auto& value = saved.get_ref<const std::string&>();
    return std::ranges::any_of(kFormer, [&](const auto& entry) {
        return entry.first == setting.id && entry.second == value;
    });
}

void Settings::load(const nlohmann::json& json) {
    if (!json.is_object()) return;

    for (Setting& setting : settings_) {
        if (!setting.hasValue() || setting.id.empty()) continue;

        const auto it = json.find(setting.id);
        if (it == json.end()) continue;

        if (!formerDefault(setting, *it)) {
            setting.value = bounded(setting, fromJson(*it, setting.value));
        }
        if (setting.onChange) setting.onChange();
    }
}

std::string describeKeybind(const Keybind& bind) {
    if (!bind.bound()) return std::string(tr("Unbound"));

    std::string label;
    if (bind.ctrl) label += "Ctrl + ";
    if (bind.shift) label += "Shift + ";
    if (bind.alt) label += "Alt + ";
    label += tr(WindowHook::keyName(bind.key));

    return label;
}

}
