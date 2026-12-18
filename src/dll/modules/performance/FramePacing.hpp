#pragma once

#include <algorithm>

namespace velyx::pacing {

// A zero limit means the corresponding module isn't requesting a cap.
constexpr int combinedLimit(int window, int battery) {
    if (window <= 0) return std::max(0, battery);
    return battery > 0 ? std::min(window, battery) : window;
}

// All times are in performance counter ticks. On a focus or target change,
// present immediately and start a fresh interval. Keep small scheduling errors
// on the same timeline, but never try to catch up a whole missed interval.
class Schedule {
public:
    [[nodiscard]] bool begin(long long now, long long rate, int fps, bool focused) {
        if (fps <= 0) {
            *this = {};
            return false;
        }
        period_ = std::max(1LL, rate / fps);
        if (fps != fps_ || focused != focused_ || now - deadline_ >= period_) {
            fps_ = fps;
            focused_ = focused;
            deadline_ = now + period_;
            return false;
        }
        return true;
    }

    [[nodiscard]] long long remaining(long long now) const { return deadline_ - now; }

    void advance(long long now) {
        deadline_ += period_;
        if (deadline_ <= now) deadline_ = now + period_;
    }

private:
    long long deadline_ = 0;
    long long period_ = 0;
    int fps_ = 0;
    bool focused_ = false;
};

// Called only for a positive remainder. Zero permits a short spin. Bound both
// the busy part of foreground pacing and the wait before re-checking focus.
constexpr unsigned sleepMilliseconds(long long remaining, long long rate, bool precise) {
    if (precise && remaining <= rate / 4000) return 0;
    return static_cast<unsigned>(std::clamp(remaining * 1000 / rate, 1LL, 32LL));
}

} // namespace velyx::pacing
