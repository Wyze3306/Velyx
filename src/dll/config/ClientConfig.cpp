#include "ClientConfig.hpp"
#include "JsonFile.hpp"

#include "core/Log.hpp"
#include "core/Paths.hpp"

extern "C" int velyx_crash_count(int previous, bool faulted);
extern "C" bool velyx_safe_mode(int streak);

namespace velyx {
namespace {

using Json = nlohmann::json;

std::filesystem::path clientFile() { return Paths::config() / "client.json"; }

struct Binding {
    const char* id;
    Keybind ClientConfig::*member;
};

constexpr Binding bindings[]{
    {"gui", &ClientConfig::guiKey},
    {"search", &ClientConfig::searchKey},
    {"hudEditor", &ClientConfig::hudEditorKey},
    {"instantReplay", &ClientConfig::instantReplayKey},
    {"screenshot", &ClientConfig::screenshotKey},
    {"clipMarker", &ClientConfig::clipMarkerKey},
    {"gameChat", &ClientConfig::gameChatKey},
};

}

void to_json(nlohmann::json& json, const ClientConfig& c) {
    json = {{"activeProfile", c.activeProfile}, {"language", c.language},
            {"updateChannel", c.updateChannel}, {"theme", c.theme},
            {"followLauncher", c.followLauncher}, {"launcherDark", c.launcherDark},
            {"simpleMode", c.simpleMode}, {"interface", c.interfaceState},
            {"onboardingCompleted", c.onboardingCompleted}, {"telemetry", c.telemetry},
            {"cleanShutdown", c.cleanShutdown}, {"faulted", c.faulted},
            {"crashStreak", c.crashStreak}, {"lastCrashModule", c.lastCrashModule},
            {"lastCrashReason", c.lastCrashReason}};
    for (const auto& [id, member] : bindings) {
        json["keys"][id] = toJson(SettingValue{c.*member});
    }
}

ClientConfig& ClientConfig::get() {
    static ClientConfig instance;
    return instance;
}

void ClientConfig::load() {
    const Json json = storeRequest(clientFile(), {{"op","loadConfig"}, {"defaults", *this}});
    if (!json.is_object()) {
        Log::warn("Config", "client.json unreadable, keeping the current configuration");
        return;
    }
    json.at("activeProfile").get_to(activeProfile);
    json.at("language").get_to(language);
    json.at("updateChannel").get_to(updateChannel);
    json.at("theme").get_to(theme);
    json.at("followLauncher").get_to(followLauncher);
    json.at("launcherDark").get_to(launcherDark);
    json.at("simpleMode").get_to(simpleMode);
    interfaceState = json.at("interface");
    json.at("onboardingCompleted").get_to(onboardingCompleted);
    json.at("telemetry").get_to(telemetry);
    json.at("cleanShutdown").get_to(cleanShutdown);
    json.at("faulted").get_to(faulted);
    json.at("crashStreak").get_to(crashStreak);
    json.at("lastCrashModule").get_to(lastCrashModule);
    json.at("lastCrashReason").get_to(lastCrashReason);
    for (const auto& [id, member] : bindings) {
        auto& current = this->*member;
        current = std::get<Keybind>(fromJson(json.at("keys").at(id), SettingValue{current}));
    }
}

void ClientConfig::save() const {
    if (storeRequest(clientFile(), {{"op","saveConfig"}, {"values", *this}}) != true) {
        Log::error("Config", "could not write client.json");
    }
}

std::string ClientConfig::wantedTheme() const {
    if (!followLauncher || (theme != "Velyx" && theme != "Velyx Light")) return theme;
    return launcherDark ? "Velyx" : "Velyx Light";
}

void ClientConfig::chooseTheme(std::string name) {
    theme = std::move(name);
    followLauncher = false;
    save();
}

void ClientConfig::matchLauncher() {
    theme = "Velyx";
    followLauncher = true;
    save();
}

void ClientConfig::markSessionStarted() {
    crashStreak = velyx_crash_count(crashStreak, faulted);
    if (faulted) Log::warn("Config", "previous session recorded a fault (streak: {})", crashStreak);
    faulted = false;
    cleanShutdown = false;
    save();
}

void ClientConfig::markSessionEnded() {
    cleanShutdown = true;
    save();
}

bool ClientConfig::shouldStartInSafeMode() const {
    return velyx_safe_mode(crashStreak);
}

}
