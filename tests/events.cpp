#include <cassert>
#include <stdexcept>
#include "dll/event/EventBus.hpp"

using namespace velyx;
struct Frame : Event {};
struct Change : Event {};

int main() {
    EventBus bus;
    Frame frame;
    Change change;
    int a = 0, b = 0;
    bus.on<Frame>([&](Frame&) { ++a; }, EventPriority::Normal, &a);
    bus.on<Change>([&](Change&) {
        bus.offOwner(&a);
        bus.on<Frame>([&](Frame&) { ++b; }, EventPriority::Normal, &a);
        auto h = bus.on<Frame>([&](Frame&) { ++a; });
        bus.off(h);
    });
    bus.emit(change);
    bus.emit(frame);
    assert(a == 0 && b == 1);

    bus.on<Change>([&](Change&) {
        bus.clear();
        bus.on<Frame>([&](Frame&) { ++a; });
        throw std::runtime_error("test");
    });
    try { bus.emit(change); } catch (const std::runtime_error&) {}
    assert(bus.listenerCount() == 1);
    bus.emit(frame);
    assert(a == 1 && b == 1);
    bus.clear();
    assert(bus.listenerCount() == 0);
}
