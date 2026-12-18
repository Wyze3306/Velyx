#pragma once

#include <filesystem>
#include <fstream>
#include <json/json.hpp>

namespace velyx {

// Replace only after the complete document has reached the temporary file.
inline bool saveJson(const std::filesystem::path& path, const nlohmann::json& json) {
    std::error_code ec;
    std::filesystem::create_directories(path.parent_path(), ec);
    if (ec) return false;
    auto staging = path;
    staging += ".new";
    std::ofstream out(staging, std::ios::binary | std::ios::trunc);
    if (!out) return false;
    out << json.dump(2);
    out.close();
    if (!out) return false;
    std::filesystem::rename(staging, path, ec);
    return !ec;
}

}
