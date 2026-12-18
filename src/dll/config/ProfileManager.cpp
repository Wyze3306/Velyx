#include "ProfileManager.hpp"
#include "JsonFile.hpp"

#include <algorithm>
#include <memory>

#include "core/Log.hpp"
#include "core/Paths.hpp"
#include "dll/config/ClientConfig.hpp"
#include "dll/module/ModuleManager.hpp"

extern "C" char* velyx_resolve_profile(const char*, const char*);

namespace velyx {

NLOHMANN_DEFINE_TYPE_NON_INTRUSIVE(Profile, name, description, serverMatches, autoSwitch,
                                   isDefault, modifiedAt)
NLOHMANN_DEFINE_TYPE_NON_INTRUSIVE(ProfileVersion, id, label, createdAt)

namespace {
using Json = nlohmann::json;

Json store(const Json& request) {
    return storeRequest(Paths::profiles(), request);
}
}

ProfileManager& ProfileManager::get() {
    static ProfileManager instance;
    return instance;
}

Profile* ProfileManager::findMutable(const std::string& name) {
    const auto it = std::ranges::find(profiles_, name, &Profile::name);
    return it == profiles_.end() ? nullptr : &*it;
}

bool ProfileManager::exists(const std::string& name) const {
    return std::ranges::find(profiles_, name, &Profile::name) != profiles_.end();
}

void ProfileManager::load() {
    if (loaded_) return;
    const auto list = store({{"op","load"}});
    if (!list.is_array() || list.empty()) {
        Log::error("Profiles", "no readable profiles found");
        return;
    }
    profiles_ = list.get<std::vector<Profile>>();
    defaults_ = modules().save().dump();
    loaded_ = true;
    events().on<WorldJoinEvent>(this, &ProfileManager::onWorldJoin, EventPriority::High);
    Log::info("Profiles", "{} profile(s) available", profiles_.size());
}

void ProfileManager::saveInterfaceState() {
    config().interfaceState = modules().save(ModuleManager::Interfaces::Only);
    config().save();
}

void ProfileManager::saveCurrent() {
    // Deactivation callbacks can request a save in the middle of a switch.
    if (current_.name.empty() || switching_ || modules().safeMode()) return;
    const auto result = store({{"op","save"}, {"profile",current_}, {"modules",modules().save()}});
    if (!result.is_object()) {
        Log::error("Profiles", "could not save profile '{}'", current_.name);
        return;
    }
    result.at("modifiedAt").get_to(current_.modifiedAt);
    if (auto* stored = findMutable(current_.name)) *stored = current_;
}

bool ProfileManager::applyDocument(const Json& document) {
    if (!document.is_object()) return false;
    const auto saved = document.at("modules").dump();
    std::unique_ptr<char, decltype(&velyx_free_profile)> merged(
        velyx_resolve_profile(defaults_.c_str(), saved.c_str()), velyx_free_profile);
    if (!merged) return false;
    const auto resolved = Json::parse(merged.get());

    struct SwitchGuard {
        bool& active;
        ~SwitchGuard() { active = false; }
    } guard{switching_};
    switching_ = true;
    modules().disableAll();
    modules().load(resolved);
    return true;
}

bool ProfileManager::switchTo(const std::string& name, bool automatic) {
    if (switching_) return false;
    const auto selected = store({{"op","choose"}, {"profiles",profiles_}, {"name",name}});
    if (!selected.is_object()) return false;

    // Keep an owned copy across callbacks that may modify the profile list.
    const auto target = selected.get<Profile>();
    if (current_.name == target.name) {
        if (!automatic) config().activeProfile = target.name;
        return true;
    }
    saveCurrent();
    const auto previous = current_.name;
    if (!applyDocument(store({{"op","read"}, {"name",target.name}}))) {
        Log::error("Profiles", "could not load profile '{}'", target.name);
        return false;
    }
    current_ = target;
    if (!automatic) config().activeProfile = target.name;

    ProfileChangeEvent event;
    event.previous = previous;
    event.current = target.name;
    event.automatic = automatic;
    events().emit(event);
    return true;
}

bool ProfileManager::remember(const Json& profile, std::string* name) {
    if (!profile.is_object()) return false;
    profiles_.push_back(profile.get<Profile>());
    if (name) *name = profiles_.back().name;
    historyOwner_.clear();
    return true;
}

bool ProfileManager::create(const std::string& name, const std::string& copyFrom) {
    return remember(store({{"op","create"}, {"name",name}, {"source",copyFrom}}));
}

bool ProfileManager::duplicate(const std::string& name, const std::string& newName) {
    return create(newName.empty() ? name + " (copy)" : newName, name);
}

bool ProfileManager::remove(const std::string& name) {
    const auto* entry = findMutable(name);
    if (!entry || entry->isDefault) return false;
    const std::string removed = name;
    if (store({{"op","remove"}, {"name",removed}}) != true) return false;
    std::erase_if(profiles_, [&](const Profile& p) { return p.name == removed; });
    historyOwner_.clear();
    if (current_.name == removed) {
        current_ = {};
        return switchTo({});
    }
    if (config().activeProfile == removed) config().activeProfile = current_.name;
    return true;
}

bool ProfileManager::rename(const std::string& from, const std::string& to) {
    auto* entry = findMutable(from);
    if (!entry || exists(to)) return false;
    const auto result = store({{"op","rename"}, {"from",from}, {"to",to}});
    if (!result.is_object()) return false;
    if (current_.name == from) current_.name = to;
    if (config().activeProfile == from) config().activeProfile = to;
    *entry = result.get<Profile>();
    historyOwner_.clear();
    return true;
}

std::vector<std::string> ProfileManager::names() const {
    std::vector<std::string> result;
    result.reserve(profiles_.size());
    for (const Profile& profile : profiles_) result.push_back(profile.name);
    return result;
}

std::optional<std::string> ProfileManager::profileForServer(std::string_view address,
                                                            std::string_view name) const {
    const auto target = store({{"op","choose"}, {"profiles",profiles_}, {"address",address},
                               {"name",name}});
    if (!target.is_object()) return std::nullopt;
    return target.at("name").get<std::string>();
}

void ProfileManager::onWorldJoin(WorldJoinEvent& event) {
    if (!autoSwitchEnabled_) return;
    const auto target = profileForServer(event.serverAddress, event.worldName);
    if (target && *target != current_.name) switchTo(*target, true);
}

bool ProfileManager::snapshot(const std::string& label) {
    if (current_.name.empty() || switching_ || modules().safeMode()) return false;
    historyOwner_.clear();
    return store({{"op","snapshot"}, {"profile",current_}, {"modules",modules().save()},
                  {"label",label}}) == true;
}

std::vector<ProfileVersion> ProfileManager::versions(const std::string& profile) const {
    // The menu calls this every frame. Invalidate immediately on local changes
    // and pick up external edits no more than once a second.
    const auto now = std::chrono::steady_clock::now();
    if (profile != historyOwner_ || now >= nextHistoryCheck_) {
        const auto result = store({{"op","versions"}, {"name",profile}});
        history_ = result.is_array() ? result.get<std::vector<ProfileVersion>>()
                                    : std::vector<ProfileVersion>{};
        historyOwner_ = profile;
        nextHistoryCheck_ = now + std::chrono::seconds(1);
    }
    return history_;
}

bool ProfileManager::restore(const std::string& profile, const std::string& versionId) {
    if (profile != current_.name) return false;
    const auto document = store({{"op","readVersion"}, {"name",profile}, {"id",versionId}});
    if (!document.is_object() || !snapshot("before restore") || !applyDocument(document)) {
        return false;
    }
    saveCurrent();
    return true;
}

std::string ProfileManager::exportCode() const {
    const auto doc = store({{"op","document"}, {"profile",current_}, {"modules",modules().save()}});
    return doc.is_object() ? "VELYX1:" + strings::base64Encode(doc.dump()) : std::string{};
}

bool ProfileManager::importCode(std::string_view code, std::string* importedName) {
    constexpr std::string_view prefix = "VELYX1:";
    const auto body = strings::trim(code);
    if (!body.starts_with(prefix)) return false;
    const auto decoded = strings::base64Decode(body.substr(prefix.size()));
    if (!decoded) return false;
    const auto doc = Json::parse(*decoded, nullptr, false);
    return doc.is_object() && remember(store({{"op","import"}, {"document",doc}}), importedName);
}

bool ProfileManager::exportFile(const std::string& name,
                                const std::filesystem::path& destination) const {
    const auto doc = store({{"op","read"}, {"name",name}});
    return doc.is_object() && saveJson(destination, doc);
}

bool ProfileManager::importFile(const std::filesystem::path& source, std::string* importedName) {
    return remember(store({{"op","importFile"}, {"source",strings::toUtf8(source.native())}}),
                    importedName);
}

}
