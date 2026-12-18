// g++ -O3 -std=c++23 -pthread -Isrc tests/event_bench.cpp -o event_bench
// Measures only dispatch overhead. No game, frame rendering or device input.
#include <algorithm>
#include <array>
#include <cstdint>
#include <ctime>
#include <iostream>
#include <latch>
#include <stdexcept>
#include <thread>
#include "dll/event/Events.hpp"

using namespace velyx;

namespace {
void require(bool valid) {
    if (!valid) throw std::runtime_error("event delivery changed");
}

void checkDispatch() {
    EventBus first, second;
    int a = 0, b = 0;
    std::latch entered(1), resume(1);
    first.on<KeyEvent>([&](KeyEvent& key) {
        key.cancel();
        entered.count_down();
        resume.wait();
    }, EventPriority::First);
    first.on<KeyEvent>([](KeyEvent&) { require(false); });
    first.on<KeyEvent>([&](KeyEvent&) { ++a; }, EventPriority::Last);
    second.on<FrameEvent>([&](FrameEvent&) { ++b; });

    KeyEvent key;
    std::thread input([&] { first.emit(key); });
    entered.wait();
    // A brand-new event type must not invalidate listeners in flight.
    first.on<FrameEvent>([&](FrameEvent&) { ++a; });
    FrameEvent frame;
    first.emit(frame);
    second.emit(frame);
    resume.count_down();
    input.join();
    require(key.cancelled && a == 1 && b == 1);
    first.emit(frame);
    require(a == 2 && b == 1);
    first.clear();
    second.emit(frame);
    require(a == 2 && b == 2 && first.listenerCount() == 0);
}

template <class E>
void subscribe(EventBus& bus, int count, std::uint64_t& calls) {
    for (int i = 0; i < count; ++i) {
        bus.on<E>([&calls](E&) { ++calls; });
    }
}

template <class Work>
void bench(const char* label, std::uint64_t& calls, int expected, Work work) {
    constexpr int rounds = 300'000;
    std::array<double, 7> samples{};
    work(); // Warm the listener lists before timing.
    for (double& ns : samples) {
        calls = 0;
        const auto start = std::clock();
        for (int i = 0; i < rounds; ++i) work();
        ns = (std::clock() - start) * 1e9 / CLOCKS_PER_SEC / rounds;
        require(calls == static_cast<std::uint64_t>(expected) * rounds);
    }
    std::ranges::sort(samples);
    std::cout << label << "  " << samples[samples.size() / 2]
              << " ns per iteration, " << calls << " handler calls per sample\n";
}
}

int main() {
    checkDispatch();
    EventBus bus;
    std::uint64_t calls = 0;
    subscribe<FrameEvent>(bus, 12, calls);
    subscribe<ColourPassEvent>(bus, 2, calls);
    subscribe<RenderEvent>(bus, 16, calls);
    subscribe<RenderTopEvent>(bus, 3, calls);
    subscribe<KeyEvent>(bus, 4, calls);
    subscribe<MouseEvent>(bus, 2, calls);
    subscribe<FovEvent>(bus, 2, calls);

    FrameEvent frame;
    ColourPassEvent colour;
    RenderEvent render;
    RenderTopEvent top;
    bench("four render passes", calls, 33, [&] {
        bus.emit(frame);
        bus.emit(colour);
        bus.emit(render);
        bus.emit(top);
    });
    MouseEvent mouse;
    bench("mouse", calls, 2, [&] { bus.emit(mouse); });
    TurnDeltaEvent idle;
    bench("unsubscribed", calls, 0, [&] { bus.emit(idle); });
}
