#include "ModuleManager.hpp"

#include <algorithm>
#include <atomic>

#include "core/Lang.hpp"
#include "core/Log.hpp"
#include "dll/config/ClientConfig.hpp"
#include "dll/hook/hooks/UserInputHook.hpp"
#include "dll/hook/hooks/WindowHook.hpp"
#include "dll/sdk/Game.hpp"

namespace velyx {
namespace {

constexpr const char* kLog = "Modules";

std::atomic<bool> g_chatOpen{false};

rules::Stroke strokeFor(const KeyEvent& event) {
    rules::Stroke stroke{event.key, event.ctrl, event.shift, event.alt, event.down, event.repeat, false};
    if (!event.down || WindowHook::captureInput()) return stroke;

    // Prefer a known screen. Otherwise track chat through its configured
    // shortcut and the slash character observed by the message adapter.
    const auto& game = sdk::game();
    stroke.typing = game.screenKnown()
        ? game.chatOnScreen()
        : rules::velyx_chat_state(g_chatOpen.load(std::memory_order_relaxed),
                                  rules::binding(config().gameChatKey), stroke);
    g_chatOpen.store(stroke.typing, std::memory_order_relaxed);
    return stroke;
}

bool inScope(const Module& module, ModuleManager::Interfaces which) {
    return rules::velyx_module_scope(module.isInterfaceModule(), static_cast<int>(which));
}

}

ModuleManager& ModuleManager::get() {
    static ModuleManager instance;
    return instance;
}

void ModuleManager::initialize() {
    if (initialised_) return;
    initialised_ = true;

    registerBuiltInModules(*this);

    for (const auto& module : modules_) module->onRegistered();

    int hudCount = 0;
    for (const auto& module : modules_) {
        if (dynamic_cast<HudModule*>(module.get())) ++hudCount;
    }

    // Nothing dispatched keybinds before this: handleKey() existed but was never
    // reached, so no module could be toggled from the keyboard. Low priority keeps
    // the open interface first — it cancels the keys it consumes.
    events().on<KeyEvent>([this](KeyEvent& event) { handleKey(event); }, EventPriority::Low,
                          this);

    // The other way into the chat, and the one a keyboard layout cannot spoil: whatever
    // key carries it, a typed slash opens the game's command line.
    events().on<CharEvent>(
        [](CharEvent& event) {
            if (event.codepoint == '/' && !WindowHook::captureInput()) {
                g_chatOpen.store(true, std::memory_order_relaxed);
            }
        },
        EventPriority::Low, this);

    Log::info(kLog, "registered {} modules ({} HUD elements)", modules_.size(), hudCount);
}

void ModuleManager::shutdown() {
    disableAll(Interfaces::Include);
    events().offOwner(this);
    shortcuts_.clear();
    g_chatOpen.store(false, std::memory_order_relaxed);
    {
        const std::lock_guard<std::mutex> guard(pendingMutex_);
        pendingToggles_.clear();
        pendingReleases_.clear();
    }
    modules_.clear();
    initialised_ = false;
}

Module* ModuleManager::find(std::string_view id) const {
    const auto it = std::ranges::find_if(modules_, [&](const std::unique_ptr<Module>& module) {
        return module->id() == id;
    });
    return it == modules_.end() ? nullptr : it->get();
}

std::vector<Module*> ModuleManager::byCategory(ModuleCategory category) const {
    std::vector<Module*> result;
    for (const auto& module : modules_) {
        if (module->category() == category) result.push_back(module.get());
    }

    std::ranges::sort(result, [](const Module* a, const Module* b) { return a->name() < b->name(); });
    return result;
}

std::vector<Module*> ModuleManager::favourites() const {
    std::vector<Module*> result;
    for (const auto& module : modules_) {
        if (module->favourite()) result.push_back(module.get());
    }
    return result;
}

std::vector<HudModule*> ModuleManager::huds() const {
    std::vector<HudModule*> result;
    for (const auto& module : modules_) {
        if (auto* hud = dynamic_cast<HudModule*>(module.get())) result.push_back(hud);
    }
    return result;
}

std::vector<Module*> ModuleManager::enabled() const {
    std::vector<Module*> result;
    for (const auto& module : modules_) {
        if (module->enabled()) result.push_back(module.get());
    }
    return result;
}

std::vector<ModuleManager::SearchHit> ModuleManager::search(std::string_view query,
                                                            size_t limit) const {
    std::vector<SearchHit> hits;
    if (query.empty() || !limit) return hits;
    const auto needle = rules::label(query);
    const auto score = [needle](std::string_view text, int weight = 0) {
        return rules::velyx_match_score(needle, rules::label(text), weight);
    };
    const auto bilingual = [&](std::string_view text, int weight = 0) {
        const auto translated = tr(text);
        const int base = score(text, weight);
        return translated == text ? base : std::max(base, score(translated, weight));
    };

    for (const auto& module : modules_) {
        int best = std::max(bilingual(module->name(), 40), bilingual(module->description(), -10));
        for (const auto& keyword : module->keywords()) best = std::max(best, score(keyword, 15));
        if (best >= 0) hits.push_back(SearchHit{module.get(), nullptr, best});

        for (const Setting& setting : module->settings.list()) {
            if (!setting.hasValue() || setting.label.empty()) continue;
            int rank = bilingual(setting.label);
            for (const auto& keyword : setting.keywords) rank = std::max(rank, score(keyword));
            if (rank >= 0) hits.push_back(SearchHit{module.get(), &setting, rank});
        }
    }

    const auto count = std::min(hits.size(), limit);
    std::ranges::partial_sort(hits, hits.begin() + static_cast<std::ptrdiff_t>(count),
        [](const SearchHit& a, const SearchHit& b) {
            if (a.score != b.score) return a.score > b.score;
            if (a.module != b.module) return a.module->name() < b.module->name();
            if (!a.setting || !b.setting) return b.setting && !a.setting;
            return a.setting->id < b.setting->id;
        });
    hits.resize(count);
    return hits;
}

bool ModuleManager::anyInterfaceOpen() const {
    return std::ranges::any_of(modules_, [](const std::unique_ptr<Module>& module) {
        return module->isInterfaceModule() && module->enabled();
    });
}

void ModuleManager::handleKey(KeyEvent& event) {
    using rules::Command;
    const auto stroke = strokeFor(event);
    bool consumed = false;

    if (event.down && !event.repeat) {
        for (const auto& shortcut : shortcuts_) {
            if (shortcut.bind->key != event.key ||
                rules::velyx_key_command(rules::binding(*shortcut.bind), stroke, true) != Command::Once)
                continue;
            shortcut.action();
            consumed = true;
        }
    }

    for (const auto& module : modules_) {
        const auto& bind = module->keybind();
        if (bind.key != event.key || !rules::velyx_allow_module(safeMode(), module->essential()))
            continue;
        const auto command = rules::velyx_key_command(rules::binding(bind), stroke, false);
        if (command == Command::Pass) continue;
        consumed = true;
        if (command == Command::Consume) continue;

        // A hold's new press and cancellation of an intermediate Wine auto-
        // repeat release must be observed atomically by the rendering thread.
        const std::lock_guard<std::mutex> guard(pendingMutex_);
        if (command == Command::Enable || command == Command::Disable) {
            std::erase_if(pendingReleases_, [&](const auto& release) {
                return release.first == module.get();
            });
        }
        if (command == Command::Disable) pendingReleases_.emplace_back(module.get(), event.key);
        else pendingToggles_.emplace_back(module.get(), command);
    }
    if (consumed) event.cancel();
}

void ModuleManager::addShortcut(const Keybind* bind, std::function<void()> action) {
    if (!bind || !action) return;
    shortcuts_.push_back(Shortcut{bind, std::move(action)});
}

void ModuleManager::requestEnabled(Module* module, bool enabled) {
    if (!module) return;
    const std::lock_guard<std::mutex> guard(pendingMutex_);
    pendingToggles_.emplace_back(module, enabled ? rules::Command::Enable : rules::Command::Disable);
}

void ModuleManager::applyPendingToggles() {
    std::vector<Pending> pending;
    std::vector<std::pair<Module*, int>> releases;
    {
        const std::lock_guard<std::mutex> guard(pendingMutex_);
        pending.swap(pendingToggles_);
        releases.swap(pendingReleases_);
    }

    // A double tap between two frames toggles twice. The message thread
    // never reads a stale enabled flag and cannot drop the second tap.
    for (const auto& [module, command] : pending) {
        module->setEnabled(rules::velyx_toggle_target(command, module->enabled()));
        if (command == rules::Command::Once) module->setEnabled(false);
    }

    // A release the system still calls a press was the key repeating, not the player
    // letting go; the real release comes as a key-up of its own.
    for (const auto& [module, key] : releases) {
        if ((UserInputHook::realAsyncKeyState(key) & 0x8000) != 0) {
            const std::lock_guard<std::mutex> guard(pendingMutex_);
            pendingReleases_.emplace_back(module, key);
            continue;
        }
        module->setEnabled(false);
    }
    if (WindowHook::captureInput() || GetForegroundWindow() != WindowHook::window()) {
        for (const auto& module : modules_) {
            if (!module->isInterfaceModule() && module->keybind().mode == Keybind::Mode::Hold)
                module->setEnabled(false, false);
        }
    }
}

void ModuleManager::setSafeMode(bool safeMode) {
    safeMode_ = safeMode;
    if (!safeMode_) return;

    int disabled = 0;
    for (const auto& module : modules_) {
        if (module->essential() || !module->enabled()) continue;
        module->setEnabled(false, false);
        ++disabled;
    }

    Log::warn(kLog, "safe mode: disabled {} module(s)", disabled);
}

void ModuleManager::disableAll(Interfaces interfaces) {
    for (const auto& module : modules_) {
        if (!module->enabled()) continue;
        if (!inScope(*module, interfaces)) continue;

        module->setEnabled(false, false);
    }
}

nlohmann::json ModuleManager::save(Interfaces which) const {
    nlohmann::json json = nlohmann::json::object();
    for (const auto& module : modules_) {
        if (!inScope(*module, which)) continue;
        json[module->id()] = module->save();
    }
    return json;
}

void ModuleManager::load(const nlohmann::json& json, Interfaces which) {
    if (!json.is_object()) return;

    for (const auto& module : modules_) {
        if (!inScope(*module, which)) continue;

        const auto it = json.find(module->id());
        if (it == json.end() || !it->is_object()) continue;

        if (safeMode_ && !module->essential()) {

            nlohmann::json filtered = *it;
            filtered.erase("enabled");
            module->load(filtered);
            continue;
        }

        module->load(*it);
    }
}

}
