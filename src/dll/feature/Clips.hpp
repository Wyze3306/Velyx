#pragma once

#include <mutex>
#include <string>
#include <vector>

namespace velyx {

struct ClipMarker {
    long long atMs = 0;
    long long sessionSeconds = 0;
    std::string server;
    std::string note;
};

class Clips {
public:
    static Clips& get();

    void load();

    ClipMarker mark(std::string note = {});

    [[nodiscard]] std::vector<ClipMarker> all() const;
    [[nodiscard]] std::vector<ClipMarker> recent(size_t limit = 50) const;

    void clear();

private:
    Clips();

    mutable std::mutex mutex_;
    std::vector<ClipMarker> markers_;
};

} // namespace velyx
