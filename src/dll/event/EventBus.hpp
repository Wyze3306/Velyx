#pragma once

#include <algorithm>
#include <atomic>
#include <cstddef>
#include <cstdint>
#include <functional>
#include <mutex>
#include <type_traits>
#include <utility>
#include <vector>

namespace velyx {

struct Event {
    virtual ~Event() = default;
};

struct Cancellable : Event {
    bool cancelled = false;

    void cancel() { cancelled = true; }
    [[nodiscard]] bool isCancelled() const { return cancelled; }
};

enum class EventPriority : uint8_t {
    First = 0,
    High = 1,
    Normal = 2,
    Low = 3,
    Last = 4,
};

class EventBus {
public:
    using Handle = uint64_t;

    static EventBus& get() {
        static EventBus instance;
        return instance;
    }

    template <typename E>
    Handle on(std::function<void(E&)> handler, EventPriority priority = EventPriority::Normal,
              const void* owner = nullptr) {
        static_assert(std::is_base_of_v<Event, E>, "events must derive from velyx::Event");

        Entry entry;
        entry.priority = priority;
        entry.owner = owner;
        entry.invoke = [handler = std::move(handler)](Event& event) {
            handler(static_cast<E&>(event));
        };

        const auto type = slot<std::remove_cv_t<E>>();

        const std::lock_guard lock(mutex_);
        entry.id = ++nextHandle_;
        if (emitting_ > 0) {
            pendingAdds_.push_back({type, std::move(entry)});
        } else {
            insert(type, std::move(entry));
        }

        return nextHandle_;
    }

    template <typename E, typename T>
    Handle on(T* instance, void (T::*method)(E&),
              EventPriority priority = EventPriority::Normal) {
        return on<E>([instance, method](E& event) { (instance->*method)(event); }, priority,
                     instance);
    }

    template <typename E>
    void emit(E& event) {
        static_assert(std::is_base_of_v<Event, E>, "events must derive from velyx::Event");

        const auto type = slot<std::remove_cv_t<E>>();

        std::vector<Entry>* entries = nullptr;
        {
            const std::lock_guard lock(mutex_);
            if (type >= listeners_.size() || listeners_[type].empty()) return;
            entries = &listeners_[type];
            ++emitting_;
        }

        // Handlers run without the lock: a module may call back into the bus, and
        // holding it across game code invites deadlock.
        // Unwind the counter even when a listener throws. Otherwise all
        // subsequent enables and disables remain queued indefinitely.
        struct Dispatch {
            EventBus& bus;
            ~Dispatch() {
                const std::lock_guard lock(bus.mutex_);
                if (--bus.emitting_ == 0 &&
                    (bus.pendingClear_ || !bus.pendingAdds_.empty() ||
                     !bus.pendingRemovals_.empty() || !bus.pendingOwnerRemovals_.empty())) {
                    bus.flushPending();
                }
            }
        } dispatch{*this};
        for (const auto& entry : *entries) {
            if constexpr (std::is_base_of_v<Cancellable, E>) {

                if (event.cancelled && entry.priority != EventPriority::Last) continue;
            }
            entry.invoke(event);
        }
    }

    void off(Handle handle) {
        const std::lock_guard lock(mutex_);
        if (emitting_ > 0) {
            std::erase_if(pendingAdds_, [handle](const auto& e) { return e.second.id == handle; });
            pendingRemovals_.push_back(handle);
            return;
        }
        removeHandle(handle);
    }

    void offOwner(const void* owner) {
        const std::lock_guard lock(mutex_);
        if (emitting_ > 0) {
            std::erase_if(pendingAdds_, [owner](const auto& e) { return e.second.owner == owner; });
            pendingOwnerRemovals_.push_back(owner);
            return;
        }
        removeOwner(owner);
    }

    void clear() {
        const std::lock_guard lock(mutex_);
        if (emitting_ > 0) pendingClear_ = true;
        else listeners_.clear();
        pendingAdds_.clear();
        pendingRemovals_.clear();
        pendingOwnerRemovals_.clear();
    }

    [[nodiscard]] size_t listenerCount() const {
        const std::lock_guard lock(mutex_);
        size_t total = 0;
        for (const auto& entries : listeners_) total += entries.size();
        return total;
    }

private:
    struct Entry {
        Handle id = 0;
        EventPriority priority = EventPriority::Normal;
        const void* owner = nullptr;
        std::function<void(Event&)> invoke;
    };

    // Resolve each event type once across all bus instances. Each bus keeps
    // its own lists, so dispatch only does an indexed read under the lock.
    inline static std::atomic<std::size_t> nextSlot_{0};

    template <typename E>
    static std::size_t slot() {
        static const auto index = nextSlot_.fetch_add(1, std::memory_order_relaxed);
        return index;
    }

    void insert(std::size_t type, Entry entry) {
        // Registration is deferred while any handler runs. Resizing here
        // therefore cannot invalidate the list borrowed by emit().
        if (type >= listeners_.size()) listeners_.resize(type + 1);
        auto& entries = listeners_[type];
        const auto position = std::ranges::upper_bound(
            entries, entry.priority, {}, [](const Entry& e) { return e.priority; });
        entries.insert(position, std::move(entry));
    }

    void removeHandle(Handle handle) {
        for (auto& entries : listeners_) {
            std::erase_if(entries, [handle](const Entry& e) { return e.id == handle; });
        }
    }

    void removeOwner(const void* owner) {
        for (auto& entries : listeners_) {
            std::erase_if(entries, [owner](const Entry& e) { return e.owner == owner; });
        }
    }

    void flushPending() {
        if (pendingClear_) listeners_.clear();
        pendingClear_ = false;

        for (const Handle handle : pendingRemovals_) removeHandle(handle);
        pendingRemovals_.clear();

        for (const void* owner : pendingOwnerRemovals_) removeOwner(owner);
        pendingOwnerRemovals_.clear();

        // A profile may disable and re-enable the same module during one
        // event. Removals apply only to listeners that predated them.
        for (auto& [type, entry] : pendingAdds_) insert(type, std::move(entry));
        pendingAdds_.clear();
    }

    bool pendingClear_ = false;
    mutable std::recursive_mutex mutex_;
    std::vector<std::vector<Entry>> listeners_;

    int emitting_ = 0;
    std::vector<std::pair<std::size_t, Entry>> pendingAdds_;
    std::vector<Handle> pendingRemovals_;
    std::vector<const void*> pendingOwnerRemovals_;

    Handle nextHandle_ = 0;
};

inline EventBus& events() { return EventBus::get(); }

}
