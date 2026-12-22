#include "PerformanceModules.hpp"
#include "FramePacing.hpp"

#include <windows.h>

#include <dxgi1_4.h>

#include <format>
#include <string>
#include <utility>
#include <vector>

#include "core/Log.hpp"
#include "core/Strings.hpp"
#include "dll/Velyx.hpp"
#include "dll/feature/Services.hpp"
#include "dll/hook/hooks/SwapChainHook.hpp"
#include "dll/hook/hooks/WindowHook.hpp"
#include "dll/module/ModuleManager.hpp"
#include "dll/modules/hud/TextHud.hpp"
#include "dll/render/ComPtr.hpp"
#include "dll/render/GraphicsContext.hpp"
#include "dll/sdk/Game.hpp"
#include "dll/ui/Notifications.hpp"
#include "dll/ui/Theme.hpp"

namespace velyx {
namespace {

long long ticks() {
    LARGE_INTEGER counter{};
    QueryPerformanceCounter(&counter);
    return counter.QuadPart;
}

long long tickRate() {
    static const long long rate = [] {
        LARGE_INTEGER frequency{};
        QueryPerformanceFrequency(&frequency);
        return frequency.QuadPart > 0 ? frequency.QuadPart : 1;
    }();
    return rate;
}

// The display driver keeps a scheduler of its own, and gdi32 is where a client
// reaches it. Nothing in the SDK headers declares these two, and inside an
// AppContainer an export that is not there has to be a quiet no-op rather than a DLL
// that will not load — so both are resolved by hand, once, on first use.
enum : int {
    kGpuPriorityNormal = 2,
    kGpuPriorityHigh = 4,
};

bool readGpuPriority(int* current) {
    using Fn = LONG(WINAPI*)(HANDLE, int*);
    static const Fn read = reinterpret_cast<Fn>(reinterpret_cast<void*>(GetProcAddress(
        GetModuleHandleW(L"gdi32.dll"), "D3DKMTGetProcessSchedulingPriorityClass")));
    return read != nullptr && read(GetCurrentProcess(), current) == 0;
}

bool writeGpuPriority(int value) {
    using Fn = LONG(WINAPI*)(HANDLE, int);
    static const Fn write = reinterpret_cast<Fn>(reinterpret_cast<void*>(GetProcAddress(
        GetModuleHandleW(L"gdi32.dll"), "D3DKMTSetProcessSchedulingPriorityClass")));
    return write != nullptr && write(GetCurrentProcess(), value) == 0;
}

// avrt.dll is loaded rather than linked for the same reason: a machine or a container
// without it should cost the setting, not the client.
HMODULE multimediaScheduler() {
    static const HMODULE library = LoadLibraryW(L"avrt.dll");
    return library;
}

HANDLE joinGamesProfile() {
    using Fn = HANDLE(WINAPI*)(LPCWSTR, LPDWORD);
    const HMODULE library = multimediaScheduler();
    if (library == nullptr) return nullptr;

    static const Fn join = reinterpret_cast<Fn>(
        reinterpret_cast<void*>(GetProcAddress(library, "AvSetMmThreadCharacteristicsW")));
    if (join == nullptr) return nullptr;

    DWORD index = 0;
    HANDLE handle = join(L"Games", &index);
    return handle == INVALID_HANDLE_VALUE ? nullptr : handle;
}

void leaveGamesProfile(HANDLE handle) {
    using Fn = BOOL(WINAPI*)(HANDLE);
    const HMODULE library = multimediaScheduler();
    if (handle == nullptr || library == nullptr) return;

    static const Fn leave = reinterpret_cast<Fn>(
        reinterpret_cast<void*>(GetProcAddress(library, "AvRevertMmThreadCharacteristics")));
    if (leave != nullptr) leave(handle);
}

// A cap the game never had, paced against the clock rather than against the frame
// before it, so a single slow frame does not drag every frame after it late.
//
// Two caps matter more than the headline one: what the game costs while you are
// reading something else, and what it costs sitting on a pause screen. Both are
// minutes at a time, at a hundred and something frames a second, for nothing.
class FrameLimiter final : public Module {
public:
    FrameLimiter()
        : Module("frame_limiter", "Frame limiter", ModuleCategory::Utility,
                 "Caps the framerate, with its own cap for a window you are not looking at.") {
        mutablePermissions().system = true;

        settings.header("In game");
        settings.intSlider("limit", "Cap", 120, 20, 500, "", " FPS");
        settings.toggle("matchDisplay", "Match the display instead", false,
                        "Uses the refresh rate Windows reports.");

        settings.header("Elsewhere");
        settings.toggle("capUnfocused", "Cap when the window is not in front", true);
        settings.intSlider("unfocusedLimit", "Then cap at", 20, 1, 144, "", " FPS");
        settings.toggle("capInMenus", "Cap on a menu screen", false);
        settings.intSlider("menuLimit", "Then cap at", 60, 10, 240, "", " FPS");

        settings.header("Pacing");
        settings.toggle("precise", "Tight pacing", true,
                        "Spins the last fraction of a millisecond. Steadier, slightly warmer.");
        settings.toggle("showTarget", "Say what it is capping to", false);

        settings.find("limit")->visibleWhen = [this] {
            return !settings.value<bool>("matchDisplay", false);
        };
        settings.find("unfocusedLimit")->visibleWhen = [this] {
            return settings.value<bool>("capUnfocused", true);
        };
        settings.find("menuLimit")->visibleWhen = [this] {
            return settings.value<bool>("capInMenus", false);
        };

        // Read settings on edits, not on every frame or focus recheck.
        for (const char* id : {"limit", "matchDisplay", "capUnfocused", "unfocusedLimit",
                               "capInMenus", "menuLimit", "precise"}) {
            settings.find(id)->onChange = [this] { reload(); };
        }

        // The wait happens before the overlay is drawn, and on the frame event rather
        // than on the render one: what gets presented is then drawn after the wait
        // instead of before it, and the cap survives a frame the overlay sat out.
        // This is also the single pacing pass for battery-only profiles.
        always(&FrameLimiter::onFrame, EventPriority::Last);
        on(&FrameLimiter::onRender, EventPriority::Last);
        addKeywords({"fps", "limit", "cap", "framerate", "battery", "performance"});
    }

    void onEnable() override { reload(); }

    void onDisable() override {
        hold(pacing::velyx_pace(&pacer_, nullptr, {}));
    }

private:
    void reload() {
        limits_.game = settings.value<int>("limit", 120);
        limits_.background = settings.value<bool>("capUnfocused", true)
                                 ? settings.value<int>("unfocusedLimit", 20) : 0;
        limits_.menu = settings.value<bool>("capInMenus", false)
                           ? settings.value<int>("menuLimit", 60) : 0;
        limits_.matchDisplay = settings.value<bool>("matchDisplay", false);
        limits_.precise = settings.value<bool>("precise", true);
    }

    void onFrame(FrameEvent& event) {
        auto limits = enabled() ? limits_ : pacing::Limits{};
        limits.battery = std::exchange(event.batteryFpsLimit, 0);
        if (!enabled() && limits.battery <= 0 && applied_ == 0) return;
        if (limits.menu && !sdk::game().inMenu()) limits.menu = 0;
        hold(pacing::velyx_pace(&pacer_, WindowHook::window(), limits));
    }

    void hold(int fps) {
        applied_ = fps;
        Velyx::get().setFrameCap(fps);
    }

    void onRender(RenderTopEvent& event) {
        if (!settings.value<bool>("showTarget", false)) return;

        const int target = applied_;
        if (target <= 0) return;

        const Theme& active = theme();
        FontSpec spec;
        spec.family = active.monoFamily;
        spec.size = 11.f * active.fontScale;
        spec.weight = FontWeight::Medium;
        spec.align = TextAlign::Right;

        event.renderer->textShadowed(
            std::format("cap {} FPS", target),
            Rect{event.screenSize.x - 220.f, 6.f, event.screenSize.x - 12.f, 24.f},
            active.textMuted, spec);
    }

    pacing::Pacer pacer_{};
    pacing::Limits limits_{};
    int applied_ = 0;
};

// Windows schedules the game like any other window: normal priority, any core, and
// on a hybrid chip that includes the small ones. None of that is wrong; it is just
// not what you want while the thing in front of you is a fight.
class ProcessTuner final : public Module {
public:
    ProcessTuner()
        : Module("process_tuner", "Process tuning", ModuleCategory::Utility,
                 "Priority, core choice and timer resolution for the game's own process.") {
        mutablePermissions().system = true;

        settings.header("Scheduling");
        settings.dropdown("priority", "Priority", "Above normal",
                          {"Leave alone", "Above normal", "High"},
                          "High is for a machine doing nothing else.");
        settings.dropdown("affinity", "Cores", "Leave alone",
                          {"Leave alone", "Performance cores", "All but the first"},
                          "Performance cores needs a chip that has two kinds.");
        settings.toggle("timerResolution", "One millisecond timer", true,
                        "Sharpens every wait in the process, the game's own included.");

        settings.header("Memory");
        settings.toggle("trimOnWorldChange", "Release idle memory when a world closes", true);
        settings.button("trimNow", "Release idle memory now", [] { trim(); },
                        "Hands back what the process is holding but not using.");

        settings.header("Reporting");
        settings.toggle("notify", "Say what was applied", true);

        for (const char* id : {"priority", "affinity", "timerResolution"}) {
            settings.find(id)->onChange = [this] { apply(); };
        }

        on(&ProcessTuner::onFrame, EventPriority::Low);
        on(&ProcessTuner::onWorldLeave);
        addKeywords({"priority", "affinity", "cores", "scheduler", "performance", "cpu"});
    }

    void onEnable() override { apply(); }

    void onDisable() override {
        wantsTimer_ = false;
        pacing::velyx_tune_process(&tuner_, 0, 0, false, nullptr);
    }

private:
    static void trim() { pacing::velyx_trim_idle_memory(); }

    void onFrame(FrameEvent& event) {
        if (wantsTimer_) {
            pacing::velyx_tune_timer(&tuner_, WindowHook::window(), event.batteryFpsLimit > 0);
        }
    }

    void onWorldLeave(WorldLeaveEvent&) {
        if (settings.value<bool>("trimOnWorldChange", true)) trim();
    }

    void apply() {
        if (!enabled()) return;
        const auto priority = settings.value<std::string>("priority", "Above normal");
        const auto affinity = settings.value<std::string>("affinity", "Leave alone");
        wantsTimer_ = settings.value<bool>("timerResolution", true);
        const auto changes = pacing::velyx_tune_process(
            &tuner_, priority == "High" ? 2 : priority == "Above normal" ? 1 : 0,
            affinity == "All but the first" ? 2 : affinity == "Performance cores" ? 1 : 0,
            wantsTimer_, WindowHook::window());

        if (!settings.value<bool>("notify", true)) return;
        std::vector<std::string> applied;
        if (changes.priority) {
            applied.emplace_back(priority == "High" ? "high priority" : "raised priority");
        }
        if (changes.affinity) {
            applied.emplace_back(affinity == "Performance cores" ? "performance cores" :
                                                                       "core 0 left free");
        } else if (affinity != "Leave alone") {
            Notifications::info("Process tuning", "The requested CPU selection was unavailable.");
        }
        if (changes.timer) applied.emplace_back("1 ms timer");
        if (!applied.empty()) Notifications::success("Process tuning", strings::join(applied, ", "));
    }

    pacing::Tuner tuner_{};
    bool wantsTimer_ = false;
};

// Between a click and the pixel that answers it, the display is the longest stretch,
// and the least of it is the game's doing: DXGI queues frames ahead of the one on
// screen, Windows schedules the drawing thread like any other, and the sync interval
// is whatever the graphics menu last said. All three belong to the swapchain rather
// than to the game, so none of this needs a signature or a byte of the game's memory.
class Presentation final : public Module {
public:
    Presentation()
        : Module("presentation", "Presentation", ModuleCategory::Utility,
                 "Vertical sync, how many frames wait their turn, and how Windows schedules "
                 "the thread that draws them.") {
        mutablePermissions().system = true;

        settings.header("Vertical sync");
        settings.toggle("bypass", "Present without waiting", false,
                        "Ignores the sync interval the game asked for, so the framerate stops "
                        "being the refresh rate. Pair it with the frame limiter.");
        settings.toggle("tearing", "Allow tearing", true,
                        "Only where the swapchain was built to take it. Velyx asks rather than "
                        "assumes, and says what the answer was.");

        settings.header("Frame queue");
        settings.intSlider("queue", "Frames in flight", 1, 1, 3,
                           "Fewer frames waiting is less delay between the click and the "
                           "screen. Not every swapchain lets this be set.");

        settings.header("Scheduling");
        settings.toggle("mmcss", "Multimedia scheduling", true,
                        "Puts the drawing thread on the profile Windows keeps for games, where "
                        "it stops queueing behind everything else on the machine.");
        settings.toggle("gpuPriority", "Raise the graphics priority", true,
                        "Asks the display driver to schedule this process ahead of the rest.");

        settings.header("Reporting");
        settings.toggle("notify", "Say what was applied", true);

        settings.find("tearing")->visibleWhen = [this] {
            return settings.value<bool>("bypass", false);
        };

        for (const char* id : {"bypass", "tearing", "queue", "mmcss", "gpuPriority"}) {
            settings.find(id)->onChange = [this] { dirty_ = true; };
        }

        // Everything here happens on the thread that presents, and what the multimedia
        // scheduler hands out has to be given back on the thread that took it. So the
        // frame is watched whether the module is on or off: the frame applies, and the
        // frame undoes.
        always(&Presentation::onFrame, EventPriority::First);
        addKeywords({"vsync", "tearing", "latency", "input", "delay", "present", "queue",
                     "mmcss", "gpu", "fps"});
    }

    void onEnable() override { dirty_ = true; }
    void onDisable() override { dirty_ = true; }

private:
    void onFrame(FrameEvent&) {
        if (!dirty_) return;
        dirty_ = false;

        if (enabled()) {
            apply();
        } else {
            restore();
        }
    }

    void apply() {
        std::vector<std::string> applied;
        std::vector<std::string> refused;

        applyVsync(applied, refused);
        applyQueue(applied, refused);
        applyScheduling(applied, refused);

        if (!settings.value<bool>("notify", true)) return;

        if (!refused.empty()) {
            Notifications::warning("Presentation",
                                   "This machine would not take " + strings::join(refused, ", "));
        }
        if (!applied.empty()) Notifications::success("Presentation", strings::join(applied, ", "));
    }

    void applyVsync(std::vector<std::string>& applied, std::vector<std::string>& refused) {
        const bool bypass = settings.value<bool>("bypass", false);
        const bool tearing = settings.value<bool>("tearing", true);

        SwapChainHook::setPresentation({bypass, tearing});
        if (!bypass) return;

        applied.emplace_back("vsync bypassed");

        SwapChainHook::probeTearing();
        if (tearing && !SwapChainHook::tearingAvailable()) refused.emplace_back("tearing");
    }

    // Two objects can own the queue depth and neither is guaranteed: a swapchain only
    // answers if it was created waitable, and a D3D12 device has no IDXGIDevice behind
    // it to fall back on. Both are asked, in that order, and what the old depth was is
    // kept from whichever answered so that disabling puts it back rather than guessing
    // at a default.
    void applyQueue(std::vector<std::string>& applied, std::vector<std::string>& refused) {
        IDXGISwapChain* swapChain = SwapChainHook::lastPresented();
        if (swapChain == nullptr) return;

        const auto depth = static_cast<UINT>(settings.value<int>("queue", 1));

        ComPtr<IDXGISwapChain2> waitable;
        if (SUCCEEDED(swapChain->QueryInterface(__uuidof(IDXGISwapChain2),
                                                reinterpret_cast<void**>(waitable.put())))) {
            if (savedQueue_ == 0) waitable->GetMaximumFrameLatency(&savedQueue_);
            if (SUCCEEDED(waitable->SetMaximumFrameLatency(depth))) {
                queueHeldBySwapChain_ = true;
                applied.push_back(std::format("{} frame{} in flight", depth,
                                              depth == 1 ? "" : "s"));
                return;
            }
        }

        ComPtr<IDXGIDevice1> device;
        if (SUCCEEDED(swapChain->GetDevice(__uuidof(IDXGIDevice1),
                                           reinterpret_cast<void**>(device.put())))) {
            if (savedQueue_ == 0) device->GetMaximumFrameLatency(&savedQueue_);
            if (SUCCEEDED(device->SetMaximumFrameLatency(depth))) {
                queueHeldBySwapChain_ = false;
                applied.push_back(std::format("{} frame{} in flight", depth,
                                              depth == 1 ? "" : "s"));
                return;
            }
        }

        refused.emplace_back("a shorter frame queue");
    }

    void applyScheduling(std::vector<std::string>& applied, std::vector<std::string>& refused) {
        const bool wantsProfile = settings.value<bool>("mmcss", true);
        if (wantsProfile && profile_ == nullptr) {
            profile_ = joinGamesProfile();
            if (profile_ != nullptr) {
                applied.emplace_back("multimedia scheduling");
            } else {
                refused.emplace_back("multimedia scheduling");
            }
        } else if (!wantsProfile && profile_ != nullptr) {
            leaveGamesProfile(profile_);
            profile_ = nullptr;
        }

        const bool wantsPriority = settings.value<bool>("gpuPriority", true);
        if (wantsPriority && !raisedGpu_) {
            if (savedGpu_ < 0 && !readGpuPriority(&savedGpu_)) savedGpu_ = kGpuPriorityNormal;

            if (writeGpuPriority(kGpuPriorityHigh)) {
                raisedGpu_ = true;
                applied.emplace_back("graphics priority");
            } else {
                refused.emplace_back("a raised graphics priority");
            }
        } else if (!wantsPriority && raisedGpu_) {
            writeGpuPriority(savedGpu_);
            raisedGpu_ = false;
        }
    }

    void restore() {
        SwapChainHook::setPresentation({});

        if (savedQueue_ != 0) {
            IDXGISwapChain* swapChain = SwapChainHook::lastPresented();
            if (swapChain != nullptr && queueHeldBySwapChain_) {
                ComPtr<IDXGISwapChain2> waitable;
                if (SUCCEEDED(swapChain->QueryInterface(__uuidof(IDXGISwapChain2),
                                                        reinterpret_cast<void**>(waitable.put())))) {
                    waitable->SetMaximumFrameLatency(savedQueue_);
                }
            } else if (swapChain != nullptr) {
                ComPtr<IDXGIDevice1> device;
                if (SUCCEEDED(swapChain->GetDevice(__uuidof(IDXGIDevice1),
                                                   reinterpret_cast<void**>(device.put())))) {
                    device->SetMaximumFrameLatency(savedQueue_);
                }
            }
            savedQueue_ = 0;
        }

        if (profile_ != nullptr) {
            leaveGamesProfile(profile_);
            profile_ = nullptr;
        }

        if (raisedGpu_) {
            writeGpuPriority(savedGpu_ < 0 ? kGpuPriorityNormal : savedGpu_);
            raisedGpu_ = false;
        }
    }

    bool dirty_ = false;

    UINT savedQueue_ = 0;
    bool queueHeldBySwapChain_ = false;

    HANDLE profile_ = nullptr;

    int savedGpu_ = -1;
    bool raisedGpu_ = false;
};

// What the process actually costs, from the two places that know: Windows for the
// processor and the memory, the display driver for the video memory. None of it comes
// from the game, so it reads the same in reduced mode as it does with a full pack.
class SystemMonitorHud final : public TextHud {
public:
    SystemMonitorHud()
        : TextHud("system_monitor", "System monitor",
                  "Processor, memory and video memory, as this process uses them.",
                  {0.99f, 0.3f}, HudAnchor::TopRight) {
        addTextSettings(true);

        settings.header("Lines shown");
        settings.toggle("showCpu", "Processor", true);
        settings.toggle("showRam", "Memory", true);
        settings.toggle("showVram", "Video memory", true);
        settings.toggle("showThreads", "Threads", false);
        settings.toggle("showGpu", "Graphics card", false);

        settings.header("Thresholds");
        settings.toggle("colorThresholds", "Colour when it gets tight", true);
        settings.intSlider("vramWarn", "Video memory warning", 85, 50, 100, "", " %");
        settings.slider("interval", "Refresh every", 0.5f, 0.1f, 5.f, "", " s");

        addKeywords({"cpu", "ram", "vram", "memory", "system", "monitor", "performance"});
    }

    std::vector<Row> rows() override {
        const bool cpu = settings.value<bool>("showCpu", true);
        const bool ram = settings.value<bool>("showRam", true);
        const bool vram = settings.value<bool>("showVram", true);
        const bool threads = settings.value<bool>("showThreads", false);
        const bool gpu = settings.value<bool>("showGpu", false);
        if (pacing::velyx_sample_process(&monitor_, settings.value<float>("interval", 0.5f),
                                          cpu, ram, threads) && (vram || gpu)) {
            refreshAdapter(vram, gpu);
        }

        const Theme& active = theme();
        const bool colour = settings.value<bool>("colorThresholds", true);
        std::vector<Row> result;
        if (cpu) {
            Color tint{};
            if (colour && monitor_.cpu > 85.f) tint = active.warning;
            result.push_back(Row{"CPU", std::format("{:.0f} %", monitor_.cpu), tint});
        }
        if (ram) result.push_back(Row{"RAM", std::format("{:.1f} GB", monitor_.ram), {}});
        if (vram && budget_ > 0) {
            Color tint{};
            if (colour) {
                const auto level = pacing::velyx_video_memory_warning(
                    used_, budget_, settings.value<int>("vramWarn", 85));
                if (level == 2) tint = active.danger;
                else if (level == 1) tint = active.warning;
            }
            constexpr auto mb = 1024ull * 1024ull;
            result.push_back(Row{"VRAM", std::format("{} / {} MB", used_ / mb, budget_ / mb), tint});
        }
        if (threads) result.push_back(Row{"Threads", std::to_string(monitor_.threads), {}});
        if (gpu && !gpu_.empty()) result.push_back(Row{"GPU", gpu_, {}});
        return result;
    }

private:
    void refreshAdapter(bool vram, bool gpu) {
        budget_ = 0;
        if (IDXGIAdapter3* adapter = GraphicsContext::get().adapter()) {
            DXGI_QUERY_VIDEO_MEMORY_INFO memory{};
            if (vram && SUCCEEDED(adapter->QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL,
                                                                &memory))) {
                used_ = memory.CurrentUsage;
                budget_ = memory.Budget;
            }
            if (gpu && gpu_.empty()) {
                DXGI_ADAPTER_DESC description{};
                if (SUCCEEDED(adapter->GetDesc(&description))) {
                    gpu_ = strings::toUtf8(description.Description);
                }
            }
        }
    }

    pacing::Monitor monitor_{};
    uint64_t used_ = 0;
    uint64_t budget_ = 0;
    std::string gpu_;
};

// What Velyx itself costs, in microseconds, measured between the first thing it draws
// and the last. It exists so that "the client is what dropped my framerate" is a
// question with an answer rather than a suspicion.
class OverlayCost final : public TextHud {
public:
    OverlayCost()
        : TextHud("overlay_cost", "Overlay cost",
                  "How long the client's own drawing takes, and what it draws.",
                  {0.99f, 0.42f}, HudAnchor::TopRight) {
        addTextSettings(true);

        settings.header("Lines shown");
        settings.toggle("showTime", "Time per frame", true);
        settings.toggle("showShare", "Share of the frame", true);
        settings.toggle("showCalls", "Draw calls", true);
        settings.toggle("showText", "Text draws", false);
        settings.toggle("showBlurs", "Blurs", false);
        settings.slider("smoothing", "Smoothing", 6.f, 1.f, 30.f,
                        "Lower is steadier and slower to react.");

        // The two ends of the whole overlay pass: ahead of everything drawn on the
        // frame, and behind the last thing drawn on top of it.
        on(&OverlayCost::onPassStart, EventPriority::First);
        on(&OverlayCost::onPassEnd, EventPriority::Last);

        addKeywords({"overlay", "cost", "profiler", "client", "performance", "draw calls"});
    }

    std::vector<Row> rows() override {
        const Theme& active = theme();
        std::vector<Row> result;

        if (settings.value<bool>("showTime", true)) {
            Color tint{};
            if (cost_.severity == 1) tint = active.warning;
            if (cost_.severity == 2) tint = active.danger;
            result.push_back(Row{"Overlay", std::format("{:.0f} µs", cost_.micros), tint});
        }

        if (settings.value<bool>("showShare", true)) {
            result.push_back(Row{"Share", std::format("{:.1f} %", cost_.share), {}});
        }

        const Renderer::FrameStats& stats = lastStats_;

        if (settings.value<bool>("showCalls", true)) {
            result.push_back(Row{"Draws", std::to_string(stats.drawCalls), {}});
        }
        if (settings.value<bool>("showText", false)) {
            result.push_back(Row{"Text", std::to_string(stats.textDraws), {}});
        }
        if (settings.value<bool>("showBlurs", false)) {
            result.push_back(Row{"Blurs", std::to_string(stats.blurs), {}});
        }

        return result;
    }

private:
    void onPassStart(RenderEvent&) { started_ = ticks(); }

    void onPassEnd(RenderTopEvent& event) {
        if (started_ == 0) return;

        cost_ = pacing::velyx_overlay_cost(cost_.micros, ticks() - started_, tickRate(),
                                          event.deltaSeconds, settings.value<float>("smoothing", 6.f));

        // Read here rather than in rows(): by the time the element is asked what to
        // print, the frame it is describing is the one still being drawn.
        lastStats_ = event.renderer->stats();
        started_ = 0;
    }

    long long started_ = 0;
    pacing::Overlay cost_{};
    Renderer::FrameStats lastStats_;
};

} // namespace

void registerPerformanceModules(ModuleManager& manager) {
    manager.add<FrameLimiter>();
    manager.add<Presentation>();
    manager.add<ProcessTuner>();
    manager.add<SystemMonitorHud>();
    manager.add<OverlayCost>();
}

} // namespace velyx
