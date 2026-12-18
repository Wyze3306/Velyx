// Standalone registry check. Does not install hooks or start Minecraft.
#include <windows.h>
#include <fstream>
#include <iostream>
#include <set>
#include "core/Paths.hpp"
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
    const auto listeners = events().listenerCount();
    for (int i = 0; i < 3; ++i) {
        zoom->setEnabled(true);
        zoom->setEnabled(false);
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
    stream->setEnabled(false);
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
