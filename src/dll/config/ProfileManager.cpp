#include "ProfileManager.hpp"
#include "JsonFile.hpp"

#include <algorithm>
#include <chrono>
#include <format>
#include <fstream>
#include <memory>

#include "core/Log.hpp"
#include "core/Paths.hpp"
#include "core/Strings.hpp"
#include "dll/config/ClientConfig.hpp"
#include "dll/module/ModuleManager.hpp"

extern "C" const char* velyx_starters();
extern "C" char* velyx_resolve_profile(const char*, const char*);
extern "C" void velyx_free_profile(char*);

namespace velyx {
namespace {

constexpr const char* kLog = "Profiles";
constexpr const char* kProfileFile = "profile.json";
constexpr int kFormatVersion = 1;
constexpr size_t kMaxVersions = 20;

long long nowMs() {
    using namespace std::chrono;
    return duration_cast<milliseconds>(system_clock::now().time_since_epoch()).count();
}

std::string timestampId() {
    const auto now = std::chrono::system_clock::now();
    const auto time = std::chrono::system_clock::to_time_t(now);

    std::tm tm{};
    localtime_s(&tm, &time);

    char buffer[32]{};
    std::snprintf(buffer, sizeof(buffer), "%04d%02d%02d-%02d%02d%02d", tm.tm_year + 1900,
                  tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_sec);
    return buffer;
}

nlohmann::json readJson(const std::filesystem::path& path) {
    std::ifstream stream(path);
    if (!stream) return {};

    try {
        nlohmann::json json;
        stream >> json;
        return json;
    } catch (const std::exception& e) {
        Log::warn(kLog, "{} unreadable: {}", path.filename().string(), e.what());
        return {};
    }
}

bool writeJson(const std::filesystem::path& path, const nlohmann::json& json) {
    if (saveJson(path, json)) return true;
    Log::error(kLog, "could not write {}", path.string());
    return false;
}

Profile profileFromJson(const nlohmann::json& json, const std::string& fallbackName) {
    Profile profile;
    try {
        profile.name = json.value("name", fallbackName);
        profile.description = json.value("description", std::string{});
        profile.autoSwitch = json.value("autoSwitch", true);
        profile.isDefault = json.value("isDefault", false);
        profile.modifiedAt = json.value("modifiedAt", 0LL);

        if (json.contains("serverMatches") && json["serverMatches"].is_array()) {
            for (const auto& entry : json["serverMatches"]) {
                if (entry.is_string()) profile.serverMatches.push_back(entry.get<std::string>());
            }
        }
    } catch (const nlohmann::json::exception&) {
        profile = {};
    }
    if (profile.name.empty()) profile.name = fallbackName;
    return profile;
}

nlohmann::json profileToJson(const Profile& profile) {
    nlohmann::json json;
    json["name"] = profile.name;
    json["description"] = profile.description;
    json["autoSwitch"] = profile.autoSwitch;
    json["isDefault"] = profile.isDefault;
    json["modifiedAt"] = profile.modifiedAt;
    json["serverMatches"] = profile.serverMatches;
    return json;
}


}

ProfileManager& ProfileManager::get() {
    static ProfileManager instance;
    return instance;
}

std::filesystem::path ProfileManager::fileFor(const std::string& name) const {
    return Paths::profile(name) / kProfileFile;
}

Profile* ProfileManager::findMutable(const std::string& name) {
    const auto it = std::ranges::find_if(profiles_, [&](const Profile& p) { return p.name == name; });
    return it == profiles_.end() ? nullptr : &*it;
}

bool ProfileManager::exists(const std::string& name) const {
    return std::ranges::any_of(profiles_, [&](const Profile& p) { return p.name == name; });
}

std::string ProfileManager::uniqueName(const std::string& wanted) const {
    const auto available = [&](const std::string& name) {
        return !exists(name) && !std::filesystem::exists(Paths::profile(name));
    };
    if (available(wanted)) return wanted;

    for (int suffix = 2; suffix < 1000; ++suffix) {
        std::string candidate = std::format("{} ({})", wanted, suffix);
        if (available(candidate)) return candidate;
    }
    return wanted + " " + strings::hashId(wanted).substr(0, 4);
}

void ProfileManager::createStarterProfiles() {
    auto starters = nlohmann::json::parse(velyx_starters());
    for (auto& [name, document] : starters.items()) {
        // An explicitly empty profile is a valid user preference.
        if (exists(name) || std::filesystem::exists(fileFor(name))) continue;
        document["profile"]["modifiedAt"] = nowMs();
        if (writeJson(fileFor(name), document)) {
            profiles_.push_back(profileFromJson(document["profile"], name));
        }
    }
}

void ProfileManager::load() {
    if (loaded_) return;
    loaded_ = true;

    profiles_.clear();

    std::error_code ec;
    std::filesystem::create_directories(Paths::profiles(), ec);

    for (const auto& entry : std::filesystem::directory_iterator(Paths::profiles(), ec)) {
        if (!entry.is_directory(ec)) continue;

        const auto file = entry.path() / kProfileFile;
        if (!std::filesystem::exists(file, ec)) continue;

        const nlohmann::json document = readJson(file);
        if (document.is_null()) continue;

        const nlohmann::json& node = document.contains("profile") ? document["profile"] : document;
        // A copied profile must only be able to write to its own directory.
        const auto directory = strings::toUtf8(entry.path().filename().native());
        Profile profile = profileFromJson(node, directory);
        if (profile.name != directory) profile.name = directory;
        profiles_.push_back(std::move(profile));
    }

    defaults_ = modules().save().dump();
    createStarterProfiles();
    if (profiles_.empty()) return;

    if (!std::ranges::any_of(profiles_, [](const Profile& p) { return p.isDefault; })) {
        profiles_.front().isDefault = true;
    }

    events().on<WorldJoinEvent>(this, &ProfileManager::onWorldJoin, EventPriority::High);

    Log::info(kLog, "{} profile(s) available", profiles_.size());
}

nlohmann::json ProfileManager::serializeCurrent() const {
    nlohmann::json document;
    document["formatVersion"] = kFormatVersion;
    document["profile"] = profileToJson(current_);
    document["modules"] = modules().save();
    return document;
}

// The interfaces travel with the client, not with the profile. They are written here
// because this is what every path that saves state already calls.
void ProfileManager::saveInterfaceState() {
    config().interfaceState = modules().save(ModuleManager::Interfaces::Only);
    config().save();
}

void ProfileManager::saveCurrent() {
    if (current_.name.empty()) return;

    // A switch disables every module before loading the new set, and each toggle runs
    // onDisable — where the interface saves the current profile. current_ is already
    // the profile being switched to by then, so that save wrote the half-applied
    // state over it and emptied it. Nothing is persisted mid-switch.
    if (switching_ || modules().safeMode()) return;

    current_.modifiedAt = nowMs();

    if (Profile* stored = findMutable(current_.name)) *stored = current_;

    if (writeJson(fileFor(current_.name), serializeCurrent())) {
        Log::debug(kLog, "saved profile '{}'", current_.name);
    }
}

bool ProfileManager::applyDocument(const nlohmann::json& document) {
    if (!document.is_object() || !document.contains("modules")) return false;
    const auto saved = document["modules"].dump();
    std::unique_ptr<char, decltype(&velyx_free_profile)> merged(
        velyx_resolve_profile(defaults_.c_str(), saved.c_str()), velyx_free_profile);
    if (!merged) return false;
    const auto resolved = nlohmann::json::parse(merged.get());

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
    const Profile* found = nullptr;
    for (const Profile& profile : profiles_) {
        if (profile.name == name) found = &profile;
    }

    // The name saved in the configuration outlives the profile it names: it survives a
    // folder deleted by hand and the server profiles earlier builds shipped. Landing on
    // the default one beats starting with no profile at all.
    if (!found) {
        Log::warn(kLog, "unknown profile '{}', falling back to the default one", name);

        for (const Profile& profile : profiles_) {
            if (profile.isDefault) found = &profile;
        }
        if (!found && !profiles_.empty()) found = &profiles_.front();
        if (!found) return false;
    }

    // Taken by value: everything below reaches back into this manager through
    // onDisable and onEnable, and anything that touches profiles_ there would leave
    // a pointer into it dangling.
    const Profile target = *found;
    if (current_.name == target.name) return true;

    if (!current_.name.empty()) saveCurrent();

    const std::string previous = current_.name;

    if (!applyDocument(readJson(fileFor(target.name)))) {
        Log::error(kLog, "could not load profile '{}'", target.name);
        return false;
    }
    current_ = target;
    if (!automatic) config().activeProfile = target.name;

    ProfileChangeEvent event;
    event.previous = previous;
    event.current = target.name;
    event.automatic = automatic;
    events().emit(event);

    Log::info(kLog, "profile -> {}{}", target.name, automatic ? " (automatique)" : "");
    return true;
}

bool ProfileManager::create(const std::string& name, const std::string& copyFrom) {
    const std::string finalName = uniqueName(name.empty() ? "New profile" : Paths::sanitize(name));

    Profile profile;
    profile.name = finalName;
    profile.modifiedAt = nowMs();

    nlohmann::json document;
    document["formatVersion"] = kFormatVersion;
    document["profile"] = profileToJson(profile);

    if (!copyFrom.empty() && exists(copyFrom)) {
        const nlohmann::json source = readJson(fileFor(copyFrom));
        if (!source.is_object() || !source.contains("modules") || !source["modules"].is_object())
            return false;
        document["modules"] = source["modules"];
    } else {
        document["modules"] = nlohmann::json::object();
    }

    if (!writeJson(fileFor(finalName), document)) return false;

    profiles_.push_back(profile);
    Log::info(kLog, "created profile '{}'", finalName);
    return true;
}

bool ProfileManager::duplicate(const std::string& name, const std::string& newName) {
    return create(newName.empty() ? name + " (copy)" : newName, name);
}

bool ProfileManager::remove(const std::string& name) {
    Profile* profile = findMutable(name);
    if (!profile) return false;

    if (profile->isDefault) {
        Log::warn(kLog, "the default profile cannot be deleted");
        return false;
    }

    std::error_code ec;
    std::filesystem::remove_all(Paths::profile(name), ec);
    if (ec) return false;
    std::erase_if(profiles_, [&](const Profile& p) { return p.name == name; });

    if (current_.name == name) {
        const auto it = std::ranges::find_if(profiles_,
                                             [](const Profile& p) { return p.isDefault; });
        if (it != profiles_.end()) {
            current_.name.clear();
            switchTo(it->name);
        }
    }

    return true;
}

bool ProfileManager::rename(const std::string& from, const std::string& to) {
    Profile* profile = findMutable(from);
    if (!profile || exists(to) || to != Paths::sanitize(to)) return false;

    std::error_code ec;
    std::filesystem::rename(Paths::profile(from), Paths::profile(to), ec);
    if (ec) {
        Log::error(kLog, "rename failed: {}", ec.message());
        return false;
    }

    profile->name = to;
    if (current_.name == from) current_.name = to;

    writeJson(fileFor(to), [&] {
        nlohmann::json document = readJson(fileFor(to));
        document["profile"] = profileToJson(*profile);
        return document;
    }());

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
    const std::string haystack = strings::toLower(std::string(address) + " " + std::string(name));

    const Profile* best = nullptr;
    size_t bestLength = 0;

    for (const Profile& profile : profiles_) {
        if (!profile.autoSwitch) continue;

        for (const std::string& match : profile.serverMatches) {
            if (match.empty()) continue;
            if (haystack.find(strings::toLower(match)) == std::string::npos) continue;

            if (match.size() > bestLength) {
                best = &profile;
                bestLength = match.size();
            }
        }
    }

    if (best) return best->name;

    // No rule matched. Falling back to the default profile here would undo the one the
    // player picked by hand every time they joined a world.
    return std::nullopt;
}

void ProfileManager::onWorldJoin(WorldJoinEvent& event) {
    if (!autoSwitchEnabled_) return;

    const auto target = profileForServer(event.serverAddress, event.worldName);
    if (!target || *target == current_.name) return;

    switchTo(*target, true);
}

bool ProfileManager::snapshot(const std::string& label) {
    if (current_.name.empty() || switching_ || modules().safeMode()) return false;

    nlohmann::json document = serializeCurrent();
    document["versionLabel"] = label;
    document["createdAt"] = nowMs();

    const auto directory = Paths::profileVersions(current_.name);
    // Two manual snapshots or a restore can happen within one second.
    const std::string stamp = timestampId();
    auto path = directory / (stamp + ".json");
    for (unsigned n = 1; std::filesystem::exists(path); ++n) {
        path = directory / std::format("{}_{:04}.json", stamp, n);
    }
    if (!writeJson(path, document)) return false;

    std::vector<std::filesystem::path> existing;
    std::error_code ec;
    for (const auto& entry : std::filesystem::directory_iterator(directory, ec)) {
        if (entry.path().extension() == ".json") existing.push_back(entry.path());
    }

    if (existing.size() > kMaxVersions) {
        std::ranges::sort(existing);
        for (size_t i = 0; i + kMaxVersions < existing.size(); ++i) {
            std::filesystem::remove(existing[i], ec);
        }
    }

    Log::debug(kLog, "created restore point '{}'", label);
    return true;
}

std::vector<ProfileVersion> ProfileManager::versions(const std::string& profile) const {
    std::vector<ProfileVersion> result;

    std::error_code ec;
    const auto directory = Paths::profileVersions(profile);
    if (!std::filesystem::exists(directory, ec)) return result;

    for (const auto& entry : std::filesystem::directory_iterator(directory, ec)) {
        if (entry.path().extension() != ".json") continue;

        const nlohmann::json document = readJson(entry.path());

        if (!document.is_object() || !document.contains("modules") ||
            !document["modules"].is_object() || !document.contains("createdAt") ||
            !document["createdAt"].is_number_integer() ||
            (document.contains("versionLabel") && !document["versionLabel"].is_string())) continue;
        ProfileVersion version;
        version.id = strings::toUtf8(entry.path().stem().native());
        version.label = document.value("versionLabel", std::string("auto"));
        version.createdAt = document.value("createdAt", 0LL);
        result.push_back(std::move(version));
    }

    std::ranges::sort(result, [](const ProfileVersion& a, const ProfileVersion& b) {
        return a.createdAt > b.createdAt;
    });
    return result;
}

bool ProfileManager::restore(const std::string& profile, const std::string& versionId) {
    if (profile != current_.name || versionId.empty() || versionId != Paths::sanitize(versionId))
        return false;
    const auto path = Paths::profileVersions(profile) / strings::toUtf16(versionId + ".json");

    std::error_code ec;
    if (!std::filesystem::exists(path, ec)) return false;

    const nlohmann::json document = readJson(path);
    if (!document.is_object() || !document.contains("modules") || !document["modules"].is_object() ||
        !snapshot("before restore")) return false;
    if (!applyDocument(document)) return false;
    saveCurrent();

    Log::info(kLog, "restored profile '{}' from {}", profile, versionId);
    return true;
}

std::string ProfileManager::exportCode() const {
    const std::string payload = serializeCurrent().dump();
    return "VELYX1:" + strings::base64Encode(payload);
}

bool ProfileManager::importCode(std::string_view code, std::string* importedName) {
    constexpr std::string_view kPrefix = "VELYX1:";

    std::string_view body = strings::trim(code);
    if (!strings::startsWith(body, kPrefix)) {
        Log::warn(kLog, "unrecognised share code");
        return false;
    }
    body.remove_prefix(kPrefix.size());

    const auto decoded = strings::base64Decode(body);
    if (!decoded) {
        Log::warn(kLog, "share code is corrupt");
        return false;
    }

    nlohmann::json document;
    try {
        document = nlohmann::json::parse(*decoded);
    } catch (const std::exception& e) {
        Log::warn(kLog, "share code could not be parsed: {}", e.what());
        return false;
    }

    if (!document.is_object() || !document.contains("modules") || !document["modules"].is_object()) return false;
    Profile profile = profileFromJson(document.contains("profile") ? document["profile"]
                                                                    : nlohmann::json::object(),
                                      "Imported profile");
    profile.name = uniqueName(Paths::sanitize(profile.name));
    profile.isDefault = false;
    profile.modifiedAt = nowMs();

    document["profile"] = profileToJson(profile);
    if (!writeJson(fileFor(profile.name), document)) return false;

    profiles_.push_back(profile);
    if (importedName) *importedName = profile.name;

    Log::info(kLog, "imported profile '{}'", profile.name);
    return true;
}

bool ProfileManager::exportFile(const std::string& name,
                                const std::filesystem::path& destination) const {
    const nlohmann::json document = readJson(fileFor(name));
    if (document.is_null()) return false;
    return writeJson(destination, document);
}

bool ProfileManager::importFile(const std::filesystem::path& source, std::string* importedName) {
    const nlohmann::json document = readJson(source);
    if (document.is_null()) return false;

    return importCode("VELYX1:" + strings::base64Encode(document.dump()), importedName);
}

}
