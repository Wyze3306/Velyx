#include "UtilityModules.hpp"
#include "UtilityCore.hpp"

#include <windows.h>

#include <algorithm>
#include <array>
#include <atomic>
#include <cmath>
#include <filesystem>
#include <format>
#include <string>

#include "core/Lang.hpp"
#include "core/Paths.hpp"
#include "dll/Velyx.hpp"
#include "dll/feature/Clipboard.hpp"
#include "dll/feature/Services.hpp"
#include "dll/memory/Signatures.hpp"
#include "dll/module/ModuleManager.hpp"
#include "dll/sdk/Camera.hpp"
#include "dll/sdk/Game.hpp"
#include "dll/sdk/Signals.hpp"
#include "dll/ui/Notifications.hpp"
#include "dll/ui/Theme.hpp"

namespace velyx {
namespace {

// Brightness the game never offered, done to the picture rather than to the game. No
// signature, no hook, no gamma register: the overlay already owns a colour matrix over
// the whole frame, and lifting the shadows through it is the same result by an honest
// route. It cannot see through a wall — it only stops the wall from being black.
class Fullbright final : public Module {
public:
    Fullbright()
        : Module("fullbright", "Fullbright", ModuleCategory::Render,
                 "Lifts the dark of a cave or a night without touching the game.") {
        settings.header("Brightness");
        settings.slider("lift", "Lift the shadows", 0.35f, 0.f, 0.8f);
        settings.slider("gain", "Overall brightness", 1.05f, 0.8f, 1.6f, "", "x");
        settings.slider("saturation", "Colour back", 1.12f, 0.6f, 1.8f,
                        "Lifting shadows washes colour out; this puts some back.", "x");

        settings.header("Where");
        settings.toggle("skipMenus", "Leave the client's own menus alone", true);
        settings.slider("fade", "Ease in over", 0.35f, 0.f, 2.f, "", " s");

        // Ahead of every HUD element: this brightens the game, not the client.
        on(&Fullbright::onRender, EventPriority::High);
        addKeywords({"fullbright", "brightness", "gamma", "night", "cave", "light"});
    }

    void onDisable() override { strength_ = 0.f; }

private:
    void onRender(ColourPassEvent& event) {
        const auto grade = utility::velyx_brightness(
            strength_, event.deltaSeconds, settings.value<float>("fade", 0.35f),
            settings.value<float>("lift", 0.35f), settings.value<float>("gain", 1.05f),
            settings.value<float>("saturation", 1.12f));
        strength_ = grade.strength;
        if (!grade.active || (event.guiOpen && settings.value<bool>("skipMenus", true))) return;
        event.append(grade.matrix);
    }

    float strength_ = 0.f;
};

// One file for every world, keyed by the server or the world it was dropped in, so a
// base marked on one server does not follow you onto another.
class WaypointStore {
public:
    static WaypointStore& get() {
        static WaypointStore instance;
        return instance;
    }

    // Sanitising a server address is cheap, and doing it on every frame that draws a
    // marker is still work for an answer that changes when you join somewhere.
    [[nodiscard]] const std::string& worldKey() {
        const sdk::WorldState& world = sdk::game().world();
        const std::string& source = !world.serverAddress.empty()
                                        ? world.serverAddress
                                        : (!world.worldName.empty() ? world.worldName : local());

        if (source != keySource_) {
            keySource_ = source;
            key_ = Paths::sanitize(source);
        }
        return key_;
    }

    size_t count() { return utility::velyx_waypoints_count(store_, worldKey().c_str()); }

    bool marker(size_t index, Vec3 eye, float range, utility::Marker& result) const {
        return utility::velyx_waypoints_get(store_, key_.c_str(), index, eye, range, &result);
    }

    int edit(utility::Edit action, Vec3 at = {}, const std::string& name = {},
             Color color = palette::kLavender) {
        const int result = utility::velyx_waypoints_edit(
            store_, worldKey().c_str(), action, at, name.c_str(), color.toHex(true).c_str());
        if (result < 0) Notifications::error("Waypoints", "Could not save markers.");
        return result;
    }

    bool death(Vec3 at, const std::string& name, Color color, int keep) {
        return utility::velyx_waypoints_death(store_, worldKey().c_str(), at, name.c_str(),
                                              color.toHex(true).c_str(),
                                              static_cast<std::uint32_t>(std::max(1, keep)));
    }

private:
    WaypointStore() {
        const auto path = (Paths::waypoints() / "waypoints.json").u8string();
        store_ = utility::velyx_waypoints_open(reinterpret_cast<const char*>(path.c_str()));
    }
    WaypointStore(const WaypointStore&) = delete;
    WaypointStore& operator=(const WaypointStore&) = delete;
    ~WaypointStore() { utility::velyx_waypoints_close(store_); }

    static const std::string& local() {
        static const std::string name = "local";
        return name;
    }

    utility::Waypoints* store_ = nullptr;
    std::string keySource_;
    std::string key_ = "local";
};

// A marker in the world, drawn where it is and pinned to the edge when it is behind
// you. It needs nothing the coordinates readout does not already read, which is why it
// works on a pack that knows almost nothing.
class Waypoints final : public Module {
public:
    Waypoints()
        : Module("waypoints", "Waypoints", ModuleCategory::Render,
                 "Marks a place and keeps pointing at it, on screen or off it.") {
        markNeedsGame();
        mutablePermissions().files = true;

        settings.header("Dropping one");
        settings.text("nextName", "Name for the next one", "",
                      "Empty numbers them.");
        settings.keybind("dropKey", "Drop here",
                         Keybind{VK_F7, false, false, false, Keybind::Mode::Once});
        settings.keybind("removeKey", "Remove the nearest",
                         Keybind{VK_F7, false, true, false, Keybind::Mode::Once});
        settings.color("color", "Colour", palette::kLavender);
        settings.button("clear", "Remove them all", [] {
            if (WaypointStore::get().edit(utility::Edit::Clear) < 0) return;
            Notifications::info("Waypoints", "All of this world's markers are gone.");
        });

        settings.header("On screen");
        settings.slider("maxDistance", "Show up to", 512.f, 16.f, 4096.f, "", " m");
        settings.toggle("showDistance", "Distance", true);
        settings.toggle("showHeight", "How far above or below", true);
        settings.toggle("edgeMarkers", "Pin to the edge when off screen", true);
        settings.slider("size", "Text size", 13.f, 8.f, 26.f, "", "px");
        settings.slider("edgeInset", "Edge margin", 40.f, 10.f, 200.f, "", "px");
        settings.toggle("hideInMenus", "Hide in menus", true);

        on(&Waypoints::onKey);
        on(&Waypoints::onRender);

        addKeywords({"waypoint", "marker", "navigation", "base", "coordinates"});
    }

    void onDisable() override {
        pendingDrop_.store(false);
        pendingRemove_.store(false);
    }

private:
    static bool matches(const Keybind& bind, const KeyEvent& event) {
        if (!bind.bound() || event.key != bind.key) return false;
        return bind.ctrl == event.ctrl && bind.shift == event.shift && bind.alt == event.alt;
    }

    // Keybinds arrive on the message thread; the file is written on the render one.
    void onKey(KeyEvent& event) {
        if (!event.down || event.repeat) return;

        if (matches(settings.value<Keybind>("dropKey", Keybind{}), event)) {
            pendingDrop_.store(true, std::memory_order_release);
        } else if (matches(settings.value<Keybind>("removeKey", Keybind{}), event)) {
            pendingRemove_.store(true, std::memory_order_release);
        }
    }

    void applyPending() {
        const bool drop = pendingDrop_.exchange(false, std::memory_order_acq_rel);
        const bool remove = pendingRemove_.exchange(false, std::memory_order_acq_rel);
        if (!drop && !remove) return;

        const sdk::PlayerState& player = sdk::game().player();
        if (!player.valid) return;

        if (drop) {
            auto& store = WaypointStore::get();
            std::string name = settings.value<std::string>("nextName", "");
            if (name.empty()) name = std::format("Point {}", store.count() + 1);
            if (store.edit(utility::Edit::Add, player.position, name,
                           settings.value<Color>("color", palette::kLavender)) > 0) {
                settings.set("nextName", SettingValue{std::string{}});
                Notifications::success("Waypoint dropped", name);
            }
        }

        if (remove) {
            const int result = WaypointStore::get().edit(utility::Edit::Remove, player.position);
            if (result > 0) Notifications::info("Waypoint removed");
            if (result == 0) Notifications::warning("Waypoints", "Nothing within twenty-four blocks.");
        }
    }

    void onRender(RenderEvent& event) {
        applyPending();

        if (event.guiOpen) return;
        if (settings.value<bool>("hideInMenus", true) && sdk::game().inMenu()) return;
        if (!sdk::camera().valid()) return;

        auto& store = WaypointStore::get();
        const size_t count = store.count();
        if (count == 0) return;

        Renderer& renderer = *event.renderer;
        const Theme& active = theme();
        const sdk::Camera& view = sdk::camera();
        const Vec3 eye = sdk::game().player().position;

        const float range = settings.value<float>("maxDistance", 512.f);
        const float inset = settings.value<float>("edgeInset", 40.f);
        const bool edges = settings.value<bool>("edgeMarkers", true);

        FontSpec spec;
        spec.family = active.fontFamily;
        spec.size = settings.value<float>("size", 13.f) * active.fontScale;
        spec.weight = FontWeight::SemiBold;
        spec.align = TextAlign::Center;
        spec.valign = TextVAlign::Middle;

        const Rect screen = Rect::fromSize(0.f, 0.f, event.screenSize.x, event.screenSize.y);
        const Rect safe = screen.inflated(-inset);

        const bool showDistance = settings.value<bool>("showDistance", true);
        const bool showHeight = settings.value<bool>("showHeight", true);
        for (size_t i = 0; i < count; ++i) {
            utility::Marker point{};
            if (!store.marker(i, eye, range, point)) continue;
            const auto& c = point.color;
            const auto color = Color::rgb8(c[0], c[1], c[2], c[3]);
            Vec2 anchor;
            const bool inFront = view.project({point.position.x, point.position.y + 1.f,
                                               point.position.z}, anchor);
            const bool onEdge = !inFront || !safe.contains(anchor);
            if (onEdge) {
                if (!edges) continue;
                const Vec3 delta = point.position - eye;
                const Vec2 direction = inFront ? anchor - screen.center()
                    : Vec2{delta.dot(view.right()), -delta.dot(view.forward())};
                const auto edge = utility::velyx_marker_edge(
                    {event.screenSize.x, event.screenSize.y}, inset, {direction.x, direction.y});
                anchor = {edge.x, edge.y};
            }

            std::string label(point.name, point.len);
            if (showDistance) label += std::format("  {} m", point.distance);
            if (showHeight && std::abs(point.height) >= 2) {
                label += std::format("  {}{}", point.height > 0 ? "↑" : "↓", std::abs(point.height));
            }
            drawMarker(renderer, anchor, label, onEdge ? color.fade(0.8f) : color, spec, onEdge);
        }
    }

    static void drawMarker(Renderer& renderer, Vec2 at, const std::string& label,
                           const Color& colour, const FontSpec& spec, bool onEdge) {
        const Theme& active = theme();

        const float radius = onEdge ? 5.f : 4.f;
        renderer.fillCircle(at, radius + 1.5f, Color{0.f, 0.f, 0.f, colour.a * 0.6f});
        renderer.fillCircle(at, radius, colour);

        if (onEdge) renderer.strokeCircle(at, radius + 4.f, colour.fade(0.5f), 1.4f);

        const Vec2 size = renderer.measure(label, spec);
        const Rect text = Rect::fromSize(at.x - size.x * 0.5f, at.y - size.y - radius - 6.f,
                                         size.x, size.y);

        renderer.fillRounded(text.inflated(4.f), active.backgroundDeep.withAlpha(0.6f * colour.a),
                             4.f);
        renderer.textShadowed(label, text, active.text.fade(colour.a), spec);
    }

    std::atomic<bool> pendingDrop_{false};
    std::atomic<bool> pendingRemove_{false};
};

// The walk back to a dropped inventory, without having to remember where it was. It
// marks the player's own position at that moment, which Coordinates shows all along.
class DeathWaypoint final : public Module {
public:
    DeathWaypoint()
        : Module("death_waypoint", "Death waypoint", ModuleCategory::Utility,
                 "Remembers where you died and drops a waypoint there.") {
        markNeedsGame();
        markWaitingUnless("your health and position", [] {
            return sdk::Signals::hurtReady() && sig::offset("Actor::position") >= 0;
        });
        mutablePermissions().files = true;
        mutablePermissions().clipboard = true;

        settings.header("Marker");
        settings.toggle("marker", "Drop a waypoint", true,
                        "Drawn by the Waypoints module, which has to be on.");
        settings.intSlider("keep", "Deaths to keep", 3, 1, 10,
                           "Older ones in the same world go away. Your own waypoints never do.");
        settings.color("color", "Colour", palette::kEmber);
        settings.button("forget", "Forget", [] {
            if (WaypointStore::get().edit(utility::Edit::ForgetDeaths) < 0) return;
            Notifications::info("Death waypoint", "The deaths of this world are forgotten.");
        }, "The deaths marked in this world.");

        settings.header("Message");
        settings.toggle("notify", "Send a notification", true,
                        "With the coordinates, unless they are hidden for a stream.");
        settings.toggle("copy", "Copy the coordinates", false);

        for (const char* id : {"keep", "color"}) {
            settings.find(id)->visibleWhen = [this] {
                return settings.value<bool>("marker", true);
            };
        }

        on(&DeathWaypoint::onDeath);
        addKeywords({"death", "waypoint", "corpse", "inventory", "respawn", "coordinates"});
    }

private:
    void onDeath(DeathEvent& event) {
        const Vec3 at = event.position;
        // What a position that could not be read looks like.
        if (at == Vec3{}) return;

        bool marked = false;
        if (settings.value<bool>("marker", true)) {
            SYSTEMTIME now{};
            GetLocalTime(&now);
            marked = WaypointStore::get().death(
                at, std::format("{} {:02}:{:02}", tr("Death"), now.wHour, now.wMinute),
                settings.value<Color>("color", palette::kEmber), settings.value<int>("keep", 3));
            if (!marked) Notifications::error("Waypoints", "Could not save markers.");
        }

        const std::string where = std::format("{:.0f} {:.0f} {:.0f}", std::floor(at.x),
                                              std::floor(at.y), std::floor(at.z));
        if (settings.value<bool>("copy", false)) clipboard::copy(where);
        if (!settings.value<bool>("notify", true)) return;

        std::string body = Privacy::get().hideCoordinates ? std::string{} : where;
        const Module* waypoints = modules().find("waypoints");
        if (marked && waypoints && !waypoints->enabled()) {
            if (!body.empty()) body += "  ·  ";
            body += tr("Turn Waypoints on to see the marker.");
        }
        Notifications::info("You died here", std::move(body));
    }
};

// Four keys, four messages. On a server whose whole loop is a queue command and a
// "gg", typing them is the part of the evening you do not remember fondly.
class ChatMacros final : public Module {
public:
    static constexpr int kSlots = 4;

    ChatMacros()
        : Module("chat_macros", "Chat macros", ModuleCategory::Utility,
                 "A key sends a message, so a queue command is one press.") {
        markNeedsGame();
        for (int slot = 0; slot < kSlots; ++slot) {
            settings.header(std::format("Macro {}", slot + 1));
            settings.text(messageId(slot), "Message", slot == 0 ? "gg" : "");
            settings.keybind(keyId(slot), "Key", Keybind{});
        }

        settings.header("Rules");
        settings.toggle("onlyInGame", "Only while in a world", true);
        settings.toggle("skipInMenus", "Not while a screen is open", true);
        settings.slider("cooldown", "Cooldown", 1.f, 0.1f, 10.f,
                        "The same macro will not fire again before this.", " s");
        settings.toggle("notify", "Confirm what was sent", false);

        on(&ChatMacros::onKey);
        on(&ChatMacros::onFrame);

        addKeywords({"macro", "chat", "message", "bind", "queue", "gg"});
    }

    void onDisable() override { pending_.store(-1); }

private:
    [[nodiscard]] static std::string messageId(int slot) {
        return std::format("message{}", slot + 1);
    }
    [[nodiscard]] static std::string keyId(int slot) { return std::format("key{}", slot + 1); }

    void onKey(KeyEvent& event) {
        if (!event.down || event.repeat) return;

        for (int slot = 0; slot < kSlots; ++slot) {
            const Keybind bind = settings.value<Keybind>(keyId(slot), Keybind{});
            if (!bind.bound() || event.key != bind.key) continue;
            if (bind.ctrl != event.ctrl || bind.shift != event.shift || bind.alt != event.alt) {
                continue;
            }

            // Queued, never sent here: this is the game's message thread, and the chat
            // call goes through the game's own code on the render one.
            pending_.store(slot, std::memory_order_release);
            return;
        }
    }

    void onFrame(FrameEvent& event) {
        for (float& elapsed : sinceSent_) elapsed += event.deltaSeconds;

        const int slot = pending_.exchange(-1, std::memory_order_acq_rel);
        if (slot < 0 || slot >= kSlots) return;

        if (sinceSent_[static_cast<size_t>(slot)] < settings.value<float>("cooldown", 1.f)) return;

        if (settings.value<bool>("onlyInGame", true) && !sdk::game().world().inGame) return;
        if (settings.value<bool>("skipInMenus", true) && sdk::game().inMenu()) return;

        const std::string message = settings.value<std::string>(messageId(slot), "");
        if (message.empty()) return;

        if (!sdk::game().sendChat(message)) {
            Notifications::warning("Chat macros",
                                   "The chat is not reachable on this build of the game.");
            sinceSent_[static_cast<size_t>(slot)] = 0.f;
            return;
        }

        sinceSent_[static_cast<size_t>(slot)] = 0.f;

        if (settings.value<bool>("notify", false)) Notifications::info("Sent", message);
    }

    std::atomic<int> pending_{-1};
    std::array<float, kSlots> sinceSent_{100.f, 100.f, 100.f, 100.f};
};

// Where you are, in a form someone else can use. Reading coordinates off a HUD into a
// chat box is the small daily friction this removes.
class CoordinateTools final : public Module {
public:
    CoordinateTools()
        : Module("coord_tools", "Coordinate tools", ModuleCategory::Utility,
                 "Copies or announces where you are, in one press.") {
        markNeedsGame();
        mutablePermissions().clipboard = true;

        settings.header("Keys");
        settings.keybind("copyKey", "Copy to the clipboard",
                         Keybind{'C', true, true, false, Keybind::Mode::Once});
        settings.keybind("sendKey", "Send to the chat", Keybind{});

        settings.header("Format");
        settings.dropdown("format", "Layout", "Plain",
                          {"Plain", "With the dimension", "Slash command", "Just the numbers"});
        settings.intSlider("decimals", "Decimals", 0, 0, 3);
        settings.toggle("includeName", "Prefix with your name", false);
        settings.toggle("notify", "Confirm with a notification", true);

        settings.find("includeName")->visibleWhen = [this] {
            return settings.value<std::string>("format", "Plain") != "Slash command";
        };

        on(&CoordinateTools::onKey);
        on(&CoordinateTools::onFrame);

        addKeywords({"coordinates", "copy", "clipboard", "share", "position"});
    }

    void onDisable() override {
        pendingCopy_.store(false);
        pendingSend_.store(false);
    }

private:
    [[nodiscard]] std::string format() const {
        const sdk::PlayerState& player = sdk::game().player();
        const auto style = settings.value<std::string>("format", "Plain");
        const bool prefix = settings.value<bool>("includeName", false);
        std::array<char, 1024> buffer{};
        const size_t len = utility::velyx_coordinates(
            player.position, style.c_str(), settings.value<int>("decimals", 0),
            sdk::game().world().dimension, prefix ? player.name.c_str() : "",
            buffer.data(), buffer.size());
        return std::string(buffer.data(), len);
    }

    static bool matches(const Keybind& bind, const KeyEvent& event) {
        if (!bind.bound() || event.key != bind.key) return false;
        return bind.ctrl == event.ctrl && bind.shift == event.shift && bind.alt == event.alt;
    }

    void onKey(KeyEvent& event) {
        if (!event.down || event.repeat) return;

        if (matches(settings.value<Keybind>("copyKey", Keybind{}), event)) {
            pendingCopy_.store(true, std::memory_order_release);
        } else if (matches(settings.value<Keybind>("sendKey", Keybind{}), event)) {
            pendingSend_.store(true, std::memory_order_release);
        }
    }

    void onFrame(FrameEvent&) {
        const bool copy = pendingCopy_.exchange(false, std::memory_order_acq_rel);
        const bool send = pendingSend_.exchange(false, std::memory_order_acq_rel);
        if (!copy && !send) return;

        if (!sdk::game().player().valid) {
            Notifications::warning("Coordinates", "Not in a world.");
            return;
        }

        const std::string text = format();
        const bool notify = settings.value<bool>("notify", true);

        if (text.empty()) {
            if (notify) Notifications::warning("Coordinates", "Invalid position or player name.");
            return;
        }

        if (copy) {
            if (clipboard::copy(text)) {
                const auto& privacy = Privacy::get();
                if (notify) Notifications::success("Copied", privacy.hideCoordinates ||
                                                   privacy.hidePlayerName ? "" : text);
            } else if (notify) {
                Notifications::error("Copy failed", "Windows refused the clipboard.");
            }
        }

        if (send && !sdk::game().sendChat(text) && notify) {
            Notifications::warning("Coordinates",
                                   "The chat is not reachable on this build of the game.");
        }
    }

    std::atomic<bool> pendingCopy_{false};
    std::atomic<bool> pendingSend_{false};
};

} // namespace

void registerUtilityModules(ModuleManager& manager) {
    manager.add<Fullbright>();
    manager.add<Waypoints>();
    manager.add<DeathWaypoint>();
    manager.add<ChatMacros>();
    manager.add<CoordinateTools>();
}

} // namespace velyx
