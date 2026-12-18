#include "MovementModules.hpp"
#include "MovementCore.hpp"

#include <windows.h>

#include <atomic>
#include <mutex>

#include "dll/hook/Turn.hpp"
#include "dll/hook/hooks/WindowHook.hpp"
#include "dll/hook/hooks/FovHook.hpp"
#include "dll/hook/hooks/PerspectiveHook.hpp"
#include "dll/module/ModuleManager.hpp"
#include "dll/sdk/Game.hpp"

namespace velyx {
namespace {

using namespace movement;

bool mouseHookReady() { return turn::carried(); }

bool inputFocused() {
    const auto window = WindowHook::window();
    return window && GetForegroundWindow() == window && !WindowHook::captureInput() &&
           !sdk::game().chatOnScreen() && !modules().safeMode();
}

void applyTurn(TurnDeltaEvent& event, Turn value) {
    event.yaw = value.yaw;
    event.pitch = value.pitch;
}

class Zoom final : public Module {
public:
    Zoom()
        : Module("zoom", "Zoom", ModuleCategory::Movement,
                 "Narrows the field of view while the key is held.") {
        markWaitingUnless("the FOV hook", FovHook::live);
        settings.slider("amount", "Zoom factor", 3.f, 1.2f, 12.f, "", "x");
        settings.slider("smoothing", "Smoothness", 14.f, 1.f, 40.f,
                        "Lower is a slower transition.");
        settings.toggle("reduceSensitivity", "Reduce sensitivity", true,
                        "Keeps on-screen movement the same whatever the zoom.");
        settings.toggle("cinematic", "Cinematic zoom", false,
                        "Adds inertia to the camera while zoomed.");

        keybind() = Keybind{'C', false, false, false, Keybind::Mode::Hold};

        // The FOV and sensitivity continue to ease out after the key is up.
        always(&Zoom::onFrame);
        always(&Zoom::onFov);
        always(&Zoom::onTurn);
        addKeywords({"zoom", "fov", "magnify"});
    }

    void onEnable() override { reset_ = true; }

private:
    // The FOV and input callbacks run off the frame thread. Publish the
    // visual scale once per frame, even while easing out after key release.
    void onFrame(FrameEvent& event) {
        const bool active = enabled();
        if (!active && progress_ == 0.f) return;
        const auto frame = velyx_zoom_frame(progress_, active, event.deltaSeconds,
            settings.value<float>("smoothing", 14.f), settings.value<float>("amount", 3.f));
        progress_ = frame.progress;
        scale_ = frame.scale;
        cinematic_ = settings.value<bool>("cinematic", false);
        // Do not slow down the mouse on builds without a working FOV path.
        turnScale_ = FovHook::live() && settings.value<bool>("reduceSensitivity", true)
                         ? frame.scale : 1.f;
    }

    void onFov(FovEvent& event) { event.fov *= scale_.load(); }

    void onTurn(TurnDeltaEvent& event) {
        const float scale = turnScale_.load();
        if (scale == 1.f) return;
        auto delta = velyx_sensitivity({event.yaw, event.pitch}, scale, scale);
        if (cinematic_) {
            if (reset_.exchange(false)) smooth_ = {};
            smooth_ = velyx_smooth_turn(smooth_, delta, 0.65f);
            delta = smooth_;
        }
        applyTurn(event, delta);
    }

    float progress_ = 0.f;
    std::atomic<float> scale_{1.f}, turnScale_{1.f};
    std::atomic_bool cinematic_{false}, reset_{true};
    Turn smooth_{};
};

class FovChanger final : public Module {
public:
    FovChanger()
        : Module("fov_changer", "Custom FOV", ModuleCategory::Movement,
                 "Allows a field of view past the game's own limits.") {
        markWaitingUnless("the FOV hook", FovHook::live);
        settings.slider("fov", "Field of view", 90.f, 30.f, 150.f, "", "°");
        settings.toggle("overrideAll", "Ignore the game's own effects", false,
                        "Also cancels the swings from sprinting and potions.");

        on(&FovChanger::onFov, EventPriority::High);
        addKeywords({"fov", "field of view"});
    }

private:
    void onFov(FovEvent& event) {
        const float target = settings.value<float>("fov", 90.f);
        event.fov = velyx_custom_fov(event.fov, target, settings.value<bool>("overrideAll", false));
    }
};

class JavaDynamicFov final : public Module {
public:
    JavaDynamicFov()
        : Module("java_dynamic_fov", "Dynamic FOV (Java)", ModuleCategory::Movement,
                 "Widens the field of view while sprinting, like Java Edition. Sprinting "
                 "is judged from your speed.") {
        markWaitingUnless("the FOV hook", FovHook::live);
        markNeedsGame();
        settings.slider("sprintBoost", "Sprint effect", 1.15f, 1.f, 1.5f, "", "x");
        settings.slider("speed", "Transition speed", 8.f, 1.f, 30.f);
        settings.toggle("javaTiming", "Java sprint timing", true,
                        "At speed 8 the view moves halfway to its target every 50 ms.");
        settings.slider("sprintThreshold", "Sprint threshold", 5.f, 4.f, 8.f,
                        "Movement speed used when the sprint state is unknown.", " b/s").advanced = true;

        on(&JavaDynamicFov::onFrame);
        on(&JavaDynamicFov::onFov, EventPriority::Low);
        addKeywords({"fov", "sprint", "java", "dynamic"});
    }

    void onEnable() override { state_ = {}; factor_ = 1.f; }

private:
    void onFrame(FrameEvent& event) {
        const auto& player = sdk::game().player();
        const SprintSettings options{
            settings.value<float>("sprintBoost", 1.15f),
            settings.value<float>("speed", 8.f),
            settings.value<float>("sprintThreshold", 5.f),
            settings.value<bool>("javaTiming", true) ? 1u : 0u
        };
        state_ = velyx_sprint_fov(state_, options, event.deltaSeconds,
            player.valid && !player.sneaking && !sdk::game().inMenu(),
            player.sprinting, sdk::game().horizontalSpeed());
        factor_ = state_.factor;
    }

    void onFov(FovEvent& event) { event.fov *= factor_.load(); }

    SprintFov state_{};
    std::atomic<float> factor_{1.f};
};

class SensMultiplier final : public Module {
public:
    SensMultiplier()
        : Module("sens_multiplier", "Sensitivity multiplier", ModuleCategory::Movement,
                 "Tunes sensitivity beyond the game's own slider.") {
        markWaitingUnless("the mouse hook", mouseHookReady);
        settings.slider("multiplier", "Multiplier", 1.f, 0.05f, 5.f, "", "x");
        settings.toggle("separateAxes", "Separate axes", false);
        settings.slider("horizontal", "Horizontal", 1.f, 0.05f, 5.f, "", "x");
        settings.slider("vertical", "Vertical", 1.f, 0.05f, 5.f, "", "x");

        const auto separate = [this] { return settings.value<bool>("separateAxes", false); };
        settings.find("horizontal")->visibleWhen = separate;
        settings.find("vertical")->visibleWhen = separate;
        settings.find("multiplier")->visibleWhen = [separate] { return !separate(); };

        on(&SensMultiplier::onTurn, EventPriority::High);
        addKeywords({"sensitivity", "dpi", "mouse"});
    }

private:
    void onTurn(TurnDeltaEvent& event) {
        const bool separate = settings.value<bool>("separateAxes", false);
        const float x = settings.value<float>(separate ? "horizontal" : "multiplier", 1.f);
        const float y = separate ? settings.value<float>("vertical", 1.f) : x;
        applyTurn(event, velyx_sensitivity({event.yaw, event.pitch}, x, y));
    }
};

class HeldKeyToggle : public Module {
public:
    HeldKeyToggle(std::string id, std::string name, std::string description, int defaultKey)
        : Module(std::move(id), std::move(name), ModuleCategory::Movement, std::move(description)) {
        settings.dropdown("mode", "Mode", "Toggle", {"Toggle", "Always on"});
        settings.toggle("cancelOnGui", "Pause in menus", true);
        settings.intSlider("key", "Game key", defaultKey, 1, 255,
                           "The key the game actually uses for this action.")
            .advanced = true;

        mutablePermissions().inputSynthesis = true;

        always(&HeldKeyToggle::onFrame);
    }

    void onDisable() override { release(); }

private:
    void release() {
        if (!heldKey_) return;
        INPUT input{};
        input.type = INPUT_KEYBOARD;
        input.ki.wVk = heldKey_;
        input.ki.dwFlags = KEYEVENTF_KEYUP;
        if (SendInput(1, &input, sizeof(input)) == 1) heldKey_ = 0;
    }

    void onFrame(FrameEvent&) {
        if (!enabled()) {
            release();  // Retry if Windows rejected the key-up during disable.
            return;
        }
        const WORD key = velyx_held_key(settings.value<int>("key", 0), inputFocused(),
            sdk::game().inMenu(), settings.value<bool>("cancelOnGui", true),
            settings.value<std::string>("mode", "Toggle") == "Always on",
            id() == "toggle_sneak", sdk::game().player().valid);
        if (heldKey_ != key) release();
        if (heldKey_ || !key) return;
        INPUT input{};
        input.type = INPUT_KEYBOARD;
        input.ki.wVk = key;
        if (SendInput(1, &input, sizeof(input)) == 1) heldKey_ = key;
    }

    WORD heldKey_ = 0;
};

class ToggleSprint final : public HeldKeyToggle {
public:
    ToggleSprint()
        : HeldKeyToggle("toggle_sprint", "Auto sprint",
                        "Keeps sprinting without holding the key.", VK_CONTROL) {
        markWaitingUnless("the player or Always on mode", [this] {
            return settings.value<std::string>("mode", "Toggle") == "Always on" ||
                   sdk::game().player().valid;
        });
        addKeywords({"sprint", "running", "autosprint"});
    }
};

class ToggleSneak final : public HeldKeyToggle {
public:
    ToggleSneak()
        : HeldKeyToggle("toggle_sneak", "Toggle sneak",
                        "Stays sneaking without holding the key.", VK_SHIFT) {
        addKeywords({"sneak", "crouch", "shift"});
    }
};

class FreeLook final : public Module {
public:
    FreeLook()
        : Module("free_look", "FreeLook", ModuleCategory::Movement,
                 "Look around while the key is held; the view comes back to where it was "
                 "the moment you let go.") {
        // The way back is a turn of the exact opposite size. Through the game's own
        // door that is degrees; through an input door it is counts, which land just as
        // exactly because they go out and come back through the same constant.
        markWaitingUnless("the mouse hook", mouseHookReady);
        settings.toggle("thirdPerson", "Switch to third person", true,
                        "Needs the perspective hook; without it the view stays as it is.");
        settings.slider("maxYaw", "Horizontal amount", 180.f, 45.f, 180.f, "", "°");
        settings.toggle("returnSmoothly", "Ease back", true);
        settings.slider("returnDuration", "Return over", 0.15f, 0.02f, 0.6f, "", " s");

        settings.find("returnDuration")->visibleWhen = [this] {
            return settings.value<bool>("returnSmoothly", true);
        };

        keybind() = Keybind{VK_MENU, false, false, false, Keybind::Mode::Hold};

        // Last in line, so what is recorded is what the game is about to apply, after
        // every other module has had its say.
        on(&FreeLook::onTurn, EventPriority::Last);
        on(&FreeLook::onPerspective);

        // The way back runs after the key is up, which is after the module is off.
        always(&FreeLook::onFrame);
        addKeywords({"freelook", "perspective", "camera"});
    }

    void onEnable() override {
        const std::lock_guard lock(mutex_);
        held_ = true;
        returning_ = false;
    }

    void onDisable() override {
        const std::lock_guard lock(mutex_);
        held_ = false;
        motion_.seconds = settings.value<bool>("returnSmoothly", true)
                              ? settings.value<float>("returnDuration", 0.15f) : 0.f;
        returning_ = true;
        if (motion_.seconds == 0.f) advance(0.f);
    }

private:
    void onTurn(TurnDeltaEvent& event) {
        if (event.cancelled || inert()) return;
        const std::lock_guard lock(mutex_);
        if (!held_) return;
        const auto frame = velyx_freelook(motion_, {event.yaw, event.pitch},
                                          settings.value<float>("maxYaw", 180.f));
        motion_ = frame.motion;
        applyTurn(event, frame.delta);
    }

    void onPerspective(PerspectiveEvent& event) {
        if (settings.value<bool>("thirdPerson", true) && !inert()) {
            event.perspective = Perspective::ThirdPersonBack;
        }
    }

    void onFrame(FrameEvent& event) {
        if (!returning_) return;
        const std::lock_guard lock(mutex_);
        if (returning_) advance(event.deltaSeconds);
    }

    void advance(float dt) {
        if (!inputFocused()) {
            motion_ = {};
            returning_ = false;
            return;
        }
        const auto frame = velyx_camera_step(motion_, dt);
        motion_ = frame.motion;
        returning_ = motion_.seconds > 0.f;
        turn::inject(frame.delta.yaw, frame.delta.pitch);
    }

    // Only this module shares mutable turn data between the render thread
    // and the input callback. The inactive frame path takes no lock.
    std::mutex mutex_;
    Motion motion_{};
    bool held_ = false;
    std::atomic_bool returning_{false};
};

class SnapLook final : public Module {
public:
    SnapLook()
        : Module("snap_look", "SnapLook", ModuleCategory::Movement,
                 "Turns the camera by a fixed angle in one press.") {
        markWaitingUnless("the mouse hook", mouseHookReady);
        mutablePermissions().inputSynthesis = true;

        settings.slider("angle", "Angle", 180.f, 45.f, 180.f, "", "°");
        settings.slider("duration", "Duration", 0.12f, 0.f, 0.6f,
                        "0 = instant.", " s");
        settings.toggle("resetOnSecondPress", "Return on the second press", true);
        settings.slider("calibration", "Calibration", 1.f, 0.1f, 5.f,
                        "The turn is asked for in mouse movement, and how far that goes "
                        "depends on the game's own sensitivity. Raise it if the turn "
                        "falls short, lower it if it overshoots.",
                        "x");

        // Through the game's own door a degree asked for is a degree turned, and there
        // is nothing to calibrate.
        settings.find("calibration")->visibleWhen = [] { return !turn::exact(); };

        keybind() = Keybind{'V', false, false, false, Keybind::Mode::Once};

        // Once bindings disable immediately after onEnable. The scheduled
        // animation still needs its frames after that pulse.
        always(&SnapLook::onFrame);
        addKeywords({"snap", "180", "about-face"});
    }

    void onEnable() override {
        state_ = velyx_snap_press(state_, settings.value<float>("angle", 180.f),
            settings.value<float>("duration", 0.12f),
            turn::exact() ? 1.f : settings.value<float>("calibration", 1.f),
            settings.value<bool>("resetOnSecondPress", true));
    }

private:
    void onFrame(FrameEvent& event) {
        if (state_.motion.remaining.yaw == 0.f) return;
        if (!inputFocused() || sdk::game().inMenu()) {
            state_ = {};
            return;
        }
        const auto frame = velyx_camera_step(state_.motion, event.deltaSeconds);
        state_.motion = frame.motion;
        turn::inject(frame.delta.yaw, frame.delta.pitch);
    }

    Snap state_{};
};

class CinematicCamera final : public Module {
public:
    CinematicCamera()
        : Module("cinematic_camera", "Cinematic camera", ModuleCategory::Movement,
                 "Smooths camera movement for recording.") {
        markWaitingUnless("the mouse hook", mouseHookReady);
        settings.slider("smoothing", "Smoothing", 0.75f, 0.05f, 0.98f);
        settings.toggle("rollOnStrafe", "Tilt while strafing", false);
        settings.slider("rollAmount", "Tilt amount", 4.f, 0.5f, 15.f, "", "°");

        settings.find("rollAmount")->visibleWhen = [this] {
            return settings.value<bool>("rollOnStrafe", false);
        };

        on(&CinematicCamera::onTurn, EventPriority::Low);
        addKeywords({"cinematic", "smoothing", "camera"});
    }

    void onEnable() override { reset_ = true; }

private:
    void onTurn(TurnDeltaEvent& event) {
        if (reset_.exchange(false)) smooth_ = {};
        smooth_ = velyx_smooth_turn(smooth_, {event.yaw, event.pitch},
                                    settings.value<float>("smoothing", 0.75f));
        applyTurn(event, smooth_);
    }

    std::atomic_bool reset_{true};
    Turn smooth_{};
};

class AutoPerspective final : public Module {
public:
    AutoPerspective()
        : Module("auto_perspective", "Automatic perspective", ModuleCategory::Movement,
                 "Switches view on its own depending on what you are doing.") {
        // The perspective itself is answered for through the hook. What the player is
        // doing — swimming, gliding, riding — is a flag no pack carries an offset for
        // yet, and without it there is nothing to switch on.
        markWaitingUnless("the perspective hook", PerspectiveHook::live);
        markWaitingFor("the player's state flags");
        markNeedsGame();
        settings.dropdown("onSwim", "While swimming", "None",
                          {"None", "First person", "Third person", "Third person front"});
        settings.dropdown("onElytra", "On elytra", "Third person",
                          {"None", "First person", "Third person", "Third person front"});
        settings.dropdown("onRide", "While riding", "None",
                          {"None", "First person", "Third person", "Third person front"});
        settings.toggle("restore", "Restore the previous view", true);

        on(&AutoPerspective::onPerspective);
        addKeywords({"perspective", "view", "camera"});
    }

private:
    static Perspective parse(const std::string& value, Perspective fallback) {
        if (value == "First person") return Perspective::FirstPerson;
        if (value == "Third person") return Perspective::ThirdPersonBack;
        if (value == "Third person front") return Perspective::ThirdPersonFront;
        return fallback;
    }

    void onPerspective(PerspectiveEvent& event) {
        const auto& player = sdk::game().player();
        if (!player.valid) return;

        if (player.inWater) {
            event.perspective =
                parse(settings.value<std::string>("onSwim", "None"), event.perspective);
        } else if (player.flying) {
            event.perspective =
                parse(settings.value<std::string>("onElytra", "Third person"), event.perspective);
        }
    }
};

class NullMovement final : public Module {
public:
    NullMovement()
        : Module("null_movement", "Null Movement", ModuleCategory::Movement,
                 "Gives priority to the last direction key pressed.") {
        settings.toggle("horizontal", "Left/right axes", true);
        settings.toggle("vertical", "Forward/back axes", true);

        mutablePermissions().inputSynthesis = true;

        on(&NullMovement::onKey, EventPriority::High);
        addKeywords({"null movement", "movement", "priority", "keys"});
    }

private:
    void onKey(KeyEvent& event) {
        if (!event.down || event.repeat || !inputFocused()) return;
        const auto release = [](int key) {
            if (!key || !WindowHook::isKeyDown(key)) return;
            INPUT input{};
            input.type = INPUT_KEYBOARD;
            input.ki.wVk = static_cast<WORD>(key);
            input.ki.dwFlags = KEYEVENTF_KEYUP;
            SendInput(1, &input, sizeof(input));
        };

        const auto keys = velyx_opposing_keys(event.key, settings.value<bool>("horizontal", true),
                                              settings.value<bool>("vertical", true));
        release(keys.first);
        release(keys.second);
    }
};

}

void registerMovementModules(ModuleManager& manager) {
    manager.add<Zoom>();
    manager.add<FovChanger>();
    manager.add<JavaDynamicFov>();
    manager.add<SensMultiplier>();
    manager.add<ToggleSprint>();
    manager.add<ToggleSneak>();
    manager.add<FreeLook>();
    manager.add<SnapLook>();
    manager.add<CinematicCamera>();
    manager.add<AutoPerspective>();
    manager.add<NullMovement>();
}

}
