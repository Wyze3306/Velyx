#pragma once

#include <chrono>
#include <filesystem>
#include <format>
#include <map>
#include <memory>
#include <string>
#include <string_view>

#include <velyx/Version.hpp>
#include "core/Lang.hpp"
#include "core/Paths.hpp"
#include "dll/config/JsonFile.hpp"
#include "dll/module/ModuleManager.hpp"
#include "dll/ui/Theme.hpp"
#include "dll/ui/Ui.hpp"

extern "C" const char* velyx_test_step(const char* id);
extern "C" char* velyx_module_report(const char* input);
extern "C" void velyx_free_profile(char* data);

namespace velyx {

// Render-thread only. Observations belong to one run of one instance. Never
// replay a verdict from another installation or toggle a module on the player.
class ModuleVerification {
public:
    bool open = false;

    bool record(const Module& module, std::string_view result) {
        if (result == "pending") {
            observations_.erase(module.id());
        } else {
            if (module.inert() || (result != "passed" && result != "failed")) return false;
            observations_[module.id()] = result;
        }
        return true;
    }

    bool save(std::string_view gameVersion) const try {
        nlohmann::json rows = nlohmann::json::array();
        for (const auto& module : modules().all()) {
            rows.push_back({{"id", module->id()}, {"enabled", module->enabled()},
                            {"reason", module->inertReason()}, {"observation", resultOf(*module)}});
        }
        const nlohmann::json request{{"rows", std::move(rows)}, {"clientVersion", version::kFull},
                                     {"gameVersion", gameVersion}, {"capturedAtMs", nowMs()}};
        std::unique_ptr<char, decltype(&velyx_free_profile)> encoded(
            velyx_module_report(request.dump().c_str()), velyx_free_profile);
        if (!encoded) return false;
        return saveJson(path(gameVersion), nlohmann::json::parse(encoded.get()));
    } catch (const std::exception&) {
        return false;
    }

    std::filesystem::path path(std::string_view gameVersion) const {
        return Paths::logs() / std::format("modules-{}-{}-{}.json", Paths::sanitize(gameVersion),
                                           Paths::sanitize(version::kFull), start_);
    }

    void draw(const Rect& rect, std::string_view gameVersion) {
        Ui& gui = ui();
        const auto& active = theme();
        const float left = rect.left + 18.f;
        const float right = rect.right - 18.f;
        const float top = rect.top + 12.f;
        if (gui.button(UiId("tests_back"), {left, top, left + 106.f, top + 32.f}, "Diagnostics")) {
            open = false;
            return;
        }
        gui.text("Module tests", {left + 120.f, top, right - 132.f, top + 32.f},
                 active.text, 16.f, FontWeight::Bold);
        if (gui.button(UiId("tests_export"), {right - 126.f, top, right, top + 32.f},
                       "Export JSON", true)) {
            persist(gameVersion);
        }

        gui.text("Try each module in a private world. Mark what you observed.",
                 {left, top + 36.f, right, top + 60.f}, active.textMuted, 12.f);
        const auto& list = modules().all();
        gui.text(std::format("{} / {}   ·   Minecraft {}", observations_.size(), list.size(),
                             gameVersion),
                 {left, top + 60.f, right - 180.f, top + 82.f}, active.liveAccent(), 12.f);
        if (saved_ != SaveState::None) {
            const bool ok = saved_ == SaveState::Saved;
            gui.text(ok ? "Saved locally in logs" : "Could not save report",
                     {right - 180.f, top + 60.f, right, top + 82.f},
                     ok ? active.success : active.danger, 12.f, FontWeight::Medium, TextAlign::Right);
        }

        // Only query availability for visible rows. A complete snapshot is
        // evaluated once on an explicit result change or export.
        const Rect view{left, top + 88.f, right, rect.bottom - 12.f};
        if (view.height() <= 0.f) return;
        constexpr float height = 80.f;
        gui.pushModal(view);
        float y = view.top + gui.beginScroll(UiId("tests_list"), view,
                                             static_cast<float>(list.size()) * height);
        for (size_t i = 0; i < list.size(); ++i, y += height) {
            if (y + height < view.top || y > view.bottom) continue;
            const auto& module = *list[i];
            const std::string reason = module.inertReason();
            const std::string mark{resultOf(module)};
            const bool pending = mark == "pending";
            const bool blocked = !reason.empty();
            const float edge = right - 10.f;
            const Rect card{left, y, edge, y + height - 6.f};
            gui.renderer().fillRounded(card, active.surface, active.radius);
            gui.text(module.name(), {left + 12.f, y + 3.f, edge - 228.f, y + 27.f},
                     active.text, 13.f, FontWeight::SemiBold);
            gui.text(blocked ? "Blocked" : module.enabled() ? "On now" : "Off now",
                     {left + 12.f, y + 23.f, edge - 228.f, y + 43.f},
                     blocked ? active.warning : active.textMuted, 11.f);
            gui.text(blocked ? reason.c_str() : velyx_test_step(module.id().c_str()),
                     {left + 12.f, y + 42.f, edge - 8.f, y + 70.f},
                     blocked ? active.warning : active.textMuted, 12.f);

            const int index = static_cast<int>(i);
            const auto choose = [&](const char* key, const char* label, std::string_view target,
                                    float x, bool allowed) {
                if (gui.button(UiId(key, index), {x, y + 8.f, x + 68.f, y + 38.f}, label,
                               mark == target, allowed) && record(module, target)) {
                    persist(gameVersion);
                }
            };
            choose("test_pending", "Unchecked", "pending", edge - 226.f, !pending);
            choose("test_pass", "Passed", "passed", edge - 154.f, !blocked);
            choose("test_fail", "Failed", "failed", edge - 82.f, !blocked);
        }
        gui.endScroll();
        gui.popModal();
    }

private:
    static long long nowMs() {
        using namespace std::chrono;
        return duration_cast<milliseconds>(system_clock::now().time_since_epoch()).count();
    }

    std::string_view resultOf(const Module& module) const {
        const auto it = observations_.find(module.id());
        if (it == observations_.end()) return "pending";
        return it->second;
    }

    void persist(std::string_view gameVersion) {
        saved_ = save(gameVersion) ? SaveState::Saved : SaveState::Error;
    }

    enum class SaveState { None, Saved, Error };
    SaveState saved_ = SaveState::None;
    const long long start_ = nowMs();
    std::map<std::string, std::string> observations_;
};

}
