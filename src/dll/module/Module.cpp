#include "Module.hpp"
#include "SettingsCore.hpp"

#include "core/Log.hpp"
#include "dll/module/ModuleManager.hpp"
#include "dll/sdk/Entities.hpp"
#include "dll/sdk/Game.hpp"

namespace velyx {
namespace {
constexpr const char* kLog = "Module";
}

const char* categoryName(ModuleCategory category) {
    switch (category) {
        case ModuleCategory::Movement: return "movement";
        case ModuleCategory::Combat:   return "combat";
        case ModuleCategory::Hud:      return "hud";
        case ModuleCategory::Render:   return "render";
        case ModuleCategory::Utility:  return "utility";
        case ModuleCategory::Misc:     return "misc";
        case ModuleCategory::Client:   return "client";
        case ModuleCategory::Script:   return "script";
    }
    return "misc";
}

const char* categoryLabel(ModuleCategory category) {
    switch (category) {
        case ModuleCategory::Movement: return "Movement";
        case ModuleCategory::Combat:   return "Combat";
        case ModuleCategory::Hud:      return "HUD";
        case ModuleCategory::Render:   return "Render";
        case ModuleCategory::Utility:  return "Utility";
        case ModuleCategory::Misc:     return "Misc";
        case ModuleCategory::Client:   return "Client";
        case ModuleCategory::Script:   return "Scripts";
    }
    return "Misc";
}

std::vector<std::string> ModulePermissions::describe() const {
    std::vector<std::string> list;
    if (network) list.emplace_back("Network");
    if (files) list.emplace_back("Files");
    if (inputSynthesis) list.emplace_back("Synthetic input");
    if (memoryPatch) list.emplace_back("Game memory");
    if (clipboard) list.emplace_back("Clipboard");
    if (system) list.emplace_back("System");
    return list;
}

Module::Module(std::string id, std::string name, ModuleCategory category, std::string description)
    : id_(std::move(id)),
      name_(std::move(name)),
      description_(std::move(description)),
      category_(category) {}

Module::~Module() {
    events().offOwner(&subscriptions_);
    events().offOwner(this);
}

const char* Module::blockedBy() const {
    // Ask only for the capabilities the module uses. Static reasons avoid an
    // allocation in input handlers that only need the readiness flag.
    rules::Availability state{};
    state.safeMode = modules().safeMode();
    state.essential = essential_;
    if (rules::velyx_allow_module(state.safeMode, essential_)) {
        state.waiting = !waitingFor_.empty() && !(waitingReady_ && waitingReady_());
        state.needsGame = needsGame_;
        state.needsEntities = needsEntities_;
        if (needsGame_ && !state.waiting) {
            state.reachable = sdk::Game::reachable();
            state.active = state.reachable && sdk::game().available();
            state.player = state.active && sdk::Game::packSeesPlayer();
            state.actors = needsEntities_ && state.player && sdk::Entities::packSeesActors();
            state.entitiesActive = state.actors && sdk::entities().available();
        }
    }
    return rules::velyx_module_reason(state);
}

std::string Module::inertReason() const {
    const auto* reason = blockedBy();
    if (!reason) return {};
    if (std::string_view(reason) == "Waiting for ") return reason + waitingFor_;
    return reason;
}

void Module::addKeywords(std::vector<std::string> keywords) {
    keywords_.insert(keywords_.end(), std::make_move_iterator(keywords.begin()),
                     std::make_move_iterator(keywords.end()));
}

void Module::subscribe() {
    for (const auto& factory : subscriptions_) factory();
}

void Module::unsubscribe() { events().offOwner(this); }

void Module::setEnabled(bool enabled, bool byUser) {
    if (enabled_ == enabled ||
        (enabled && !rules::velyx_allow_module(modules().safeMode(), essential_))) return;
    enabled_ = enabled;

    if (enabled_) {
        subscribe();
        onEnable();
    } else {
        onDisable();
        unsubscribe();
    }

    ModuleToggleEvent event;
    event.module = this;
    event.enabled = enabled_;
    event.byUser = byUser;
    events().emit(event);

    Log::debug(kLog, "{} {}", name_, enabled_ ? "enabled" : "disabled");
}

nlohmann::json Module::save() const {
    nlohmann::json json;
    const int state = rules::velyx_profile_enabled(interfaceModule_, static_cast<int>(keybind_.mode), enabled_);
    if (state >= 0) json["enabled"] = state != 0;
    json["favourite"] = favourite_;
    json["keybind"] = toJson(SettingValue{keybind_});
    json["settings"] = settings.save();
    return json;
}

void Module::load(const nlohmann::json& json) {
    if (!json.is_object()) return;

    if (json.contains("favourite") && json["favourite"].is_boolean()) favourite_ = json["favourite"].get<bool>();

    if (json.contains("keybind")) {
        // std::get throws when the stored value is not the alternative asked for, and
        // a profile written by an older build is exactly that case.
        const SettingValue value = fromJson(json["keybind"], SettingValue{keybind_});
        if (const Keybind* bind = std::get_if<Keybind>(&value)) keybind_ = *bind;
    }

    if (json.contains("settings")) settings.load(json["settings"]);

    // A profile written by an older build still carries the interfaces' own state.
    // Applying it would close the menu the moment it is used to switch profile.
    if (const auto it = json.find("enabled"); it != json.end() && it->is_boolean()) {
        const int state = rules::velyx_profile_enabled(interfaceModule_, static_cast<int>(keybind_.mode),
                                                       it->get<bool>());
        if (state >= 0) setEnabled(state != 0, false);
    }
}

}
