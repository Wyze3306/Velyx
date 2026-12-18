#pragma once

#include <filesystem>
#include <memory>
#include <json/json.hpp>

#include "core/Strings.hpp"

extern "C" char* velyx_profile_store(const char* root, const char* request);
extern "C" void velyx_free_profile(char* data);

namespace velyx {

// Rust owns the documents and the temporary files. The C++ layer only keeps
// the live client state and translates between it and the store's messages.
inline nlohmann::json storeRequest(const std::filesystem::path& path,
                                   const nlohmann::json& request) {
    std::unique_ptr<char, decltype(&velyx_free_profile)> result(
        velyx_profile_store(strings::toUtf8(path.native()).c_str(), request.dump().c_str()),
        velyx_free_profile);
    return result ? nlohmann::json::parse(result.get()) : nlohmann::json(nullptr);
}

inline bool saveJson(const std::filesystem::path& path, const nlohmann::json& json) {
    return storeRequest(path, {{"op","writeJson"}, {"document",json}}) == true;
}

}
