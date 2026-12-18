// Standalone registry check. Does not install hooks or start Minecraft.
#include <windows.h>
#include <fstream>
#include <iostream>
#include <set>
#include "core/Paths.hpp"
#include "dll/Velyx.hpp"
#include "dll/ui/Theme.hpp"
#include "dll/config/ProfileManager.hpp"
#include "dll/feature/Services.hpp"
#include "dll/module/ModuleManager.hpp"

using namespace velyx;
namespace {
void require(bool ok, const char* message) {
    if (!ok) throw std::runtime_error(message);
}
}

int main(int argc, char** argv) try {
    const auto root = std::filesystem::temp_directory_path() /
        ("velyx-test-" + std::to_string(GetCurrentProcessId()));
    require(std::filesystem::create_directory(root), "test directory in use");
    Paths::setRoot(root);
    Paths::ensureLayout();
    auto& themes = ThemeManager::get();
    themes.load();
    auto& registry = modules();
    registry.initialize();

    nlohmann::json catalog = nlohmann::json::array();
    std::set<std::string> ids;
    for (const auto& module : registry.all()) {
        require(ids.insert(module->id()).second, "duplicate module");
        if (module->isInterfaceModule()) continue;
        nlohmann::json settings = nlohmann::json::array();
        for (const auto& s : module->settings.list()) {
            if (!s.hasValue()) continue;
            const auto value = toJson(s.value);
            if (toJson(fromJson(value, s.fallback)) != value)
                throw std::runtime_error(module->id() + "." + s.id + " failed to roundtrip");
            nlohmann::json entry = {{"id", s.id}, {"label", s.label}, {"value", value}};
            if (s.type == SettingType::Slider || s.type == SettingType::IntSlider) {
                entry["min"] = s.min;
                entry["max"] = s.max;
            }
            if (!s.options.empty()) entry["options"] = s.options;
            if (s.type == SettingType::Color) entry["color"] = true;
            if (!s.unit.empty()) entry["unit"] = s.unit;
            settings.push_back(entry);
        }
        catalog.push_back({{"id",module->id()}, {"name",module->name()},
            {"category",categoryLabel(module->category())},{"description",module->description()},
            {"permissions",module->permissions().describe()}, {"keybind",toJson(module->keybind())},
            {"needsGame", module->needsGame()}, {"needsEntities", module->needsEntities()},
            {"dependency", module->dependency()}, {"unavailable", module->unavailable()},
            {"settings",settings}});
    }
    std::cout << ids.size() << " registered modules, " << catalog.size() << " per profile\n";
    if (argc == 2) {
        std::ofstream out(argv[1], std::ios::binary);
        out << catalog.dump() << '\n';
        require(out.good(), "could not export settings");
    }

    auto& pm = profiles();
    pm.load();
    require(pm.switchTo("Global"), "Global profile");
    auto* fps = registry.find("fps");
    require(fps && fps->enabled(), "default FPS HUD");
    fps->settings.set("scale", 2.f);
    require(pm.create("Empty") && pm.switchTo("Empty"), "empty profile");
    require(!fps->enabled() && fps->settings.value<float>("scale") == 1.f, "profile leaks");
    require(pm.switchTo("Global") && fps->settings.value<float>("scale") == 2.f, "roundtrip");

    require(pm.snapshot("first"), "snapshot");
    fps->settings.set("scale", 1.5f);
    require(pm.snapshot("second"), "second snapshot");
    std::ofstream(Paths::profileVersions("Global") / "broken.json") << "{";
    auto versions = pm.versions("Global");
    require(versions.size() == 2, "lost snapshot or accepted broken JSON");
    const auto& first = versions.front().label == "first" ? versions.front() : versions.back();
    require(pm.restore("Global", first.id) && fps->settings.value<float>("scale") == 2.f,
            "restore earlier snapshot");
    require(pm.versions("Global").size() == 3, "missing pre-restore snapshot");
    require(!pm.restore("Global", "../profile"), "invalid snapshot ID");

    require(pm.create("Créatif") && pm.switchTo("Créatif"), "UTF-8 profile");
    require(std::filesystem::exists(Paths::profiles() / L"Créatif" / "profile.json"), "UTF-8 folder");
    require(pm.switchTo("Global"), "return to Global");
    require(registry.find("auto_perspective")->unavailable(), "missing player data");
    auto* zoom = registry.find("zoom");
    FrameEvent frame;
    frame.deltaSeconds = 0.1f;
    const auto listeners = events().listenerCount();
    for (int i = 0; i < 3; ++i) {
        zoom->setEnabled(true);
        events().emit(frame);
        FovEvent pressed;
        events().emit(pressed);
        require(pressed.fov < 60.f, "zoom on press");
        zoom->setEnabled(false);
        for (int n = 0; n < 8; ++n) events().emit(frame);
        FovEvent released;
        events().emit(released);
        require(released.fov == 70.f, "zoom did not release");
        require(events().listenerCount() == listeners, "lost permanent listener");
    }
    auto* privacy = registry.find("privacy_mode");
    auto* stream = registry.find("streamer_mode");
    privacy->setEnabled(true);
    stream->setEnabled(true);
    privacy->setEnabled(false);
    require(Privacy::get().hidePlayerName && Privacy::get().hideCoordinates, "privacy conflict");
    stream->settings.set("hideEverything", false);
    require(!Privacy::get().hidePlayerName, "live setting");
    stream->settings.set("extraWords", std::string("private, été"));
    ChatReceiveEvent secret;
    secret.message = "§aÉ§bté";
    events().emit(secret);
    require(secret.cancelled, "formatted chat filter");
    ChatReceiveEvent invite;
    invite.message = "join [2001:db8::1]:19132";
    events().emit(invite);
    require(invite.message == "[address hidden]", "stream address filter");
    stream->setEnabled(false);

    auto* battery = registry.find("battery_mode");
    auto* performance = registry.find("performance_mode");
    auto* access = registry.find("accessibility");
    auto& base = themes.mutableCurrent();
    base.blur = true;
    base.shadows = true;
    base.animationSpeed = 1.f;
    battery->settings.set("autoDetect", false);
    battery->setEnabled(true);
    events().emit(frame);
    require(!theme().blur && !theme().shadows && base.blur, "temporary battery limits");
    performance->settings.set("trigger", std::string("Always on"));
    performance->settings.set("disableShadows", false);
    performance->setEnabled(true);
    events().emit(frame);
    battery->setEnabled(false);
    require(!theme().blur && theme().shadows, "performance and battery conflict");
    access->settings.set("applyTheme", false);
    access->setEnabled(true);
    performance->setEnabled(false);
    require(!theme().blur && theme().animationSpeed == 0.f, "accessibility conflict");
    access->settings.set("noBlur", false);
    require(theme().blur, "live blur setting");
    themes.mutableCurrent().animationSpeed = 1.5f;
    access->setEnabled(false);
    require(theme().animationSpeed == 1.5f && theme().shadows, "lost theme edit");

    auto* capture = registry.find("screenshot_mode");
    KeyEvent f2;
    f2.down = true;
    f2.key = VK_F2;
    events().emit(f2);
    require(!Velyx::get().screenshotMode(), "disabled capture key");
    capture->settings.set("hideHud", false);
    capture->setEnabled(true);
    events().emit(f2);
    require(!Velyx::get().screenshotMode() && Velyx::get().hideClientUi(), "independent capture flags");
    capture->setEnabled(false);
    require(!Velyx::get().hideClientUi(), "cancelled capture left the menu hidden");

    pm.saveCurrent();
    registry.setSafeMode(true);
    fps->setEnabled(true);
    require(!fps->enabled(), "safe mode");
    pm.saveCurrent();
    require(pm.switchTo("Empty"), "safe switch");
    registry.setSafeMode(false);
    require(pm.switchTo("Global") && fps->enabled() && fps->settings.value<float>("scale") == 2.f,
            "safe mode overwrote the profile");
    registry.shutdown();
    events().clear();
    std::filesystem::remove_all(root);
    return 0;
} catch (const std::exception& e) {
    std::cerr << e.what() << '\n';
    return 1;
}
