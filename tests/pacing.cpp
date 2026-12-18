// Deterministic timing checks with a synthetic microsecond clock.
#include <stdexcept>

#include "dll/modules/performance/FramePacing.hpp"

using namespace velyx::pacing;

static_assert(combinedLimit(0, 0) == 0);
static_assert(combinedLimit(0, 60) == 60);
static_assert(combinedLimit(120, 0) == 120);
static_assert(combinedLimit(120, 60) == 60);
static_assert(combinedLimit(15, 60) == 15);

constexpr long long rate = 1'000'000;
static_assert(sleepMilliseconds(rate, rate, false) == 32);
static_assert(sleepMilliseconds(1, rate, false) == 1);
static_assert(sleepMilliseconds(251, rate, true) == 1);
static_assert(sleepMilliseconds(250, rate, true) == 0);

int main() {
    const auto check = [](bool ok, const char* message) {
        if (!ok) throw std::runtime_error(message);
    };
    Schedule clock;
    check(!clock.begin(0, rate, 1, false), "first frame should not wait");
    check(clock.begin(100, rate, 1, false), "missing background deadline");
    check(clock.remaining(100) == rate - 100, "wrong background deadline");

    // Refocus partway through the 1 FPS wait. The old deadline must not
    // hold the foreground frame or produce a run of catch-up frames.
    check(!clock.begin(32'100, rate, 100, true), "stale background deadline");
    check(clock.remaining(32'100) == 10'000, "wrong focus deadline");
    check(clock.begin(35'100, rate, 100, true), "missed foreground target");
    clock.advance(42'800);
    check(clock.remaining(42'800) == 9'300, "small oversleep accumulated");

    check(!clock.begin(43'000, rate, 50, true), "menu cap ignored");
    check(clock.remaining(43'000) == 20'000, "wrong menu deadline");
    check(!clock.begin(44'000, rate, 50, false), "same-FPS focus change ignored");
    check(!clock.begin(101'000, rate, 50, false), "catch-up after long stall");
    check(clock.remaining(101'000) == 20'000, "did not rebase after stall");

    check(clock.begin(110'000, rate, 50, false), "missed next frame");
    clock.advance(200'000);
    check(clock.remaining(200'000) == 20'000, "catch-up after long sleep");
    check(!clock.begin(201'000, rate, 0, false), "waited with no cap");
    check(!clock.begin(202'000, rate, 50, false), "old cap survived disable");
}
