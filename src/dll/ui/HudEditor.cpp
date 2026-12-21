#include "HudEditor.hpp"

#include <windows.h>

#include <algorithm>
#include <cmath>
#include <format>

#include "core/Lang.hpp"
#include "dll/Velyx.hpp"
#include "dll/config/ClientConfig.hpp"
#include "dll/config/ProfileManager.hpp"
#include "dll/hook/hooks/WindowHook.hpp"
#include "dll/module/ModuleManager.hpp"
#include "dll/ui/AnimationCore.hpp"
#include "dll/ui/InterfaceCore.hpp"
#include "dll/ui/ClickGui.hpp"
#include "dll/ui/Icons.hpp"
#include "dll/ui/Theme.hpp"
#include "dll/ui/Ui.hpp"

namespace velyx {

HudEditor::HudEditor()
    : Module("hud_editor", "HUD editor", ModuleCategory::Client,
             "Free placement, grid, alignment and groups.") {
    markInterfaceModule();

    keybind() = config().hudEditorKey;

    settings.header("Grid");
    settings.toggle("showGrid", "Show the grid", true);
    settings.intSlider("gridSize", "Grid step", 8, 2, 64, "", " px");
    settings.toggle("snapToGrid", "Snap to the grid", true);
    settings.toggle("snapToEdges", "Snap to other elements", true);

    settings.header("Placement help");
    settings.toggle("showBounds", "Outline the elements", true);
    settings.toggle("showNames", "Show names", true);
    settings.toggle("dimGame", "Dim the game", true);

    on(&HudEditor::onRender);
    on(&HudEditor::onMouse, EventPriority::First);
    on(&HudEditor::onKey, EventPriority::First);

    addKeywords({"hud", "editor", "placement", "grid", "layout"});
}

void HudEditor::onEnable() {
    WindowHook::setCaptureInput(true);
    fade_ = 0.f;
}

void HudEditor::onDisable() {
    if (!modules().anyInterfaceOpen()) WindowHook::setCaptureInput(false);
    release(Velyx::get().screenSize());
    {
        const std::lock_guard<std::mutex> guard(inputMutex_);
        queued_.clear();
    }
    profiles().saveCurrent();
    ProfileManager::saveInterfaceState();
}

void HudEditor::onMouse(MouseEvent& event) {
    ui().feedMouse(event);
    if (event.button == MouseButton::Left &&
        (event.action == MouseAction::Press || event.action == MouseAction::Release)) {
        const std::lock_guard<std::mutex> guard(inputMutex_);
        if (queued_.size() < kMaxQueuedInput) {
            queued_.push_back({event.action == MouseAction::Press ? Input::Action::Press
                                                                 : Input::Action::Release,
                               event.position});
        } else if (event.action == MouseAction::Release) {
            queued_.back() = {Input::Action::Release, event.position};
        }
    }
    event.cancel();
}

void HudEditor::onKey(KeyEvent& event) {
    if (event.key == keybind().key) return;
    if (event.down && event.key == VK_ESCAPE) {
        modules().requestEnabled(this, false);
    } else if (event.down && event.key >= VK_LEFT && event.key <= VK_DOWN) {
        const Vec2 axis{event.key == VK_LEFT ? -1.f : (event.key == VK_RIGHT ? 1.f : 0.f),
                        event.key == VK_UP ? -1.f : (event.key == VK_DOWN ? 1.f : 0.f)};
        const std::lock_guard<std::mutex> guard(inputMutex_);
        if (queued_.size() < kMaxQueuedInput) {
            queued_.push_back({Input::Action::Nudge, axis, event.shift});
        }
    } else {
        ui().feedKey(event);
    }
    event.cancel();
}

void HudEditor::processInput(Vec2 screen) {
    pending_.clear();
    {
        const std::lock_guard<std::mutex> guard(inputMutex_);
        pending_.swap(queued_);
    }
    for (const Input& input : pending_) {
        if (input.action == Input::Action::Press) {
            for (auto it = huds_.rbegin(); it != huds_.rend(); ++it) {
                HudModule* element = *it;
                if (!element->enabled() || !element->bounds().contains(input.point)) continue;
                selected_ = element;
                if (!locked_.contains(element->id())) {
                    dragged_ = element;
                    dragOffset_ = input.point - element->bounds().topLeft();
                }
                break;
            }
        } else if (input.action == Input::Action::Release && dragged_) {
            move(*dragged_, input.point - dragOffset_, screen, false);
            release(screen);
        } else if (input.action == Input::Action::Nudge) {
            HudModule* target = dragged_ ? dragged_ : (hovered_ ? hovered_ : selected_);
            if (!target || !target->enabled() || locked_.contains(target->id())) continue;
            const float step = input.shift ? static_cast<float>(settings.value<int>("gridSize", 8))
                                           : 1.f;
            const Vec2 delta = input.point * step;
            move(*target, target->bounds().topLeft() + delta, screen, true);
            for (auto* member : group_) member->reanchorToNearestEdge(screen);
        }
    }
}

void HudEditor::release(Vec2 screen) {
    if (!dragged_) return;
    for (auto* member : group_) member->reanchorToNearestEdge(screen);
    dragged_ = nullptr;
    group_.clear();
}

void HudEditor::move(HudModule& target, Vec2 desired, Vec2 screen, bool nudge) {
    group_.clear();
    others_.clear();
    const Rect bounds = target.bounds();
    if (!target.enabled() || bounds.width() <= 0.f || locked_.contains(target.id())) return;
    const bool edges = !nudge && settings.value<bool>("snapToEdges", true);
    const float grid = !nudge && settings.value<bool>("snapToGrid", true)
                           ? static_cast<float>(settings.value<int>("gridSize", 8)) : 0.f;
    const std::string group = target.group();
    Rect area = bounds;
    for (auto* item : huds_) {
        if (!item->enabled()) continue;
        const Rect rect = item->bounds();
        if (item == &target || (!group.empty() && item->group() == group &&
                                !locked_.contains(item->id()))) {
            group_.push_back(item);
            area.left = std::min(area.left, rect.left);
            area.top = std::min(area.top, rect.top);
            area.right = std::max(area.right, rect.right);
            area.bottom = std::max(area.bottom, rect.bottom);
        } else if (edges && rect.width() > 0.f && rect.height() > 0.f) {
            others_.push_back(rect);
        }
    }
    if (desired == bounds.topLeft()) return;
    Vec2 delta;
    const interface_core::Movement movement{bounds, area, desired, screen, grid, edges ? 1u : 0u};
    interface_core::velyx_hud_move(&movement, others_.data(), others_.size(), &delta);
    if (delta == Vec2{}) return;
    for (auto* item : group_) item->moveTo(item->bounds().topLeft() + delta, screen);
}

void HudEditor::drawGrid(Renderer& renderer, Vec2 screenSize) {
    if (!settings.value<bool>("showGrid", true)) return;

    const auto& active = theme();
    const float step = static_cast<float>(settings.value<int>("gridSize", 8));
    if (step < 2.f) return;

    const Color fine = active.border.fade(0.18f);
    const Color coarse = active.border.fade(0.4f);

    int index = 0;
    for (float x = 0.f; x < screenSize.x; x += step, ++index) {
        renderer.line({x, 0.f}, {x, screenSize.y}, index % 8 == 0 ? coarse : fine, 1.f);
    }

    index = 0;
    for (float y = 0.f; y < screenSize.y; y += step, ++index) {
        renderer.line({0.f, y}, {screenSize.x, y}, index % 8 == 0 ? coarse : fine, 1.f);
    }

    renderer.line({screenSize.x * 0.5f, 0.f}, {screenSize.x * 0.5f, screenSize.y},
                  active.liveAccent().fade(0.25f), 1.f);
    renderer.line({0.f, screenSize.y * 0.5f}, {screenSize.x, screenSize.y * 0.5f},
                  active.liveAccent().fade(0.25f), 1.f);
}

void HudEditor::drawGuides(Renderer& renderer, const Rect& moving, const std::vector<Rect>& others) {
    const Color guide = theme().liveAccent().fade(0.7f);
    Rect lines[2];
    for (const Rect& other : others) {
        const auto count = interface_core::velyx_hud_guides(&moving, &other, lines);
        for (uint32_t i = 0; i < count; ++i) {
            renderer.line(lines[i].topLeft(), {lines[i].right, lines[i].bottom}, guide, 1.f);
        }
    }
}

void HudEditor::drawSelection(Renderer& renderer, HudModule& element) {
    Ui& gui = ui();
    const auto& active = theme();

    const Rect bounds = element.bounds();
    if (bounds.width() <= 0.f) return;

    const Rect ring = bounds.inflated(3.f);
    renderer.strokeRounded(ring, active.liveAccent(), active.radius + 3.f, 1.5f);

    for (const Vec2 corner : {ring.topLeft(), Vec2{ring.right, ring.top},
                              Vec2{ring.left, ring.bottom}, Vec2{ring.right, ring.bottom}}) {
        const Rect handle = Rect::fromSize(corner.x - 4.f, corner.y - 4.f, 8.f, 8.f);
        renderer.fillRounded(handle, active.backgroundDeep, 2.f);
        renderer.strokeRounded(handle, active.liveAccent(), 2.f, 1.5f);
    }

    FontSpec label;
    label.family = active.fontFamily;
    label.size = 11.5f * active.fontScale;
    label.weight = FontWeight::Medium;
    label.valign = TextVAlign::Middle;

    std::string name;
    if (settings.value<bool>("showNames", true)) {
        name = tr(element.name());
        if (const auto group = element.group(); !group.empty()) name += "  ·  " + group;
    }
    const auto screen = Velyx::get().screenSize();
    const float maxText = std::max(0.f, screen.x - 148.f);
    const float nameWidth = name.empty() ? 0.f : std::min(renderer.measure(name, label).x, maxText);
    Rect bar;
    interface_core::velyx_hud_toolbar(&ring, &screen, 136.f + nameWidth, &bar);

    renderer.dropShadow(bar, active.shadowColor, active.radius + 2.f, 10.f, {0.f, 4.f});
    renderer.fillRounded(bar, active.background.withAlpha(0.97f), active.radius + 2.f);
    renderer.strokeRounded(bar, active.border, active.radius + 2.f, active.borderWidth);

    for (int i = 0; i < 3; ++i) {
        for (int j = 0; j < 2; ++j) {
            renderer.fillCircle({bar.left + 11.f + static_cast<float>(j) * 5.f,
                                 bar.center().y - 4.f + static_cast<float>(i) * 4.f},
                                1.1f, active.textDim);
        }
    }

    if (!name.empty()) {
        renderer.text(name, Rect{bar.left + 30.f, bar.top, bar.left + 34.f + nameWidth, bar.bottom},
                      active.text, label);
    }

    float x = bar.left + 30.f + nameWidth + 8.f;
    renderer.line({x, bar.top + 9.f}, {x, bar.bottom - 9.f}, active.border, 1.f);
    x += 4.f;

    const bool locked = locked_.count(element.id()) > 0;

    if (gui.iconButton(UiId("hud_gear"), Rect{x, bar.top + 4.f, x + 28.f, bar.bottom - 4.f}, Icon::Sliders,
                       active.textMuted, 0.8f)) {
        if (auto* menu = dynamic_cast<ClickGui*>(modules().find("clickgui"))) {
            menu->openSettings(element);
            menu->setEnabled(true);
        }
        setEnabled(false);
        return;
    }
    x += 28.f;

    if (gui.iconButton(UiId("hud_lock"), Rect{x, bar.top + 4.f, x + 28.f, bar.bottom - 4.f},
                       locked ? Icon::Lock : Icon::Unlock,
                       locked ? active.liveAccent() : active.textMuted, 0.8f)) {
        if (locked) {
            locked_.erase(element.id());
        } else {
            locked_.insert(element.id());
        }
    }
    x += 28.f;

    if (gui.closeButton(UiId("hud_close"), Rect{x, bar.top + 4.f, x + 28.f, bar.bottom - 4.f})) {
        element.setEnabled(false);
        selected_ = nullptr;
        dragged_ = nullptr;
    }
}

void HudEditor::drawBottomBar(Renderer& renderer, Vec2 screenSize) {
    Ui& gui = ui();
    const auto& active = theme();

    const float width = 560.f;
    const Rect bar{screenSize.x * 0.5f - width * 0.5f, screenSize.y - 72.f,
                   screenSize.x * 0.5f + width * 0.5f, screenSize.y - 26.f};

    gui.panel(bar, active.panelRadius, true);

    gui.text("HUD editor", Rect{bar.left + 18.f, bar.top, bar.left + 130.f, bar.bottom},
             active.text, 12.5f, FontWeight::SemiBold);

    renderer.line({bar.left + 140.f, bar.top + 12.f}, {bar.left + 140.f, bar.bottom - 12.f},
                  active.border, 1.f);

    bool showGrid = settings.value<bool>("showGrid", true);
    if (gui.chip(UiId("editor_grid"),
                 Rect{bar.left + 152.f, bar.center().y - 15.f, bar.left + 224.f,
                      bar.center().y + 15.f},
                 "Grid", showGrid)) {
        settings.set("showGrid", SettingValue{!showGrid});
    }

    bool snapGrid = settings.value<bool>("snapToGrid", true);
    if (gui.chip(UiId("editor_snap"),
                 Rect{bar.left + 230.f, bar.center().y - 15.f, bar.left + 300.f,
                      bar.center().y + 15.f},
                 "Snap", snapGrid)) {
        settings.set("snapToGrid", SettingValue{!snapGrid});
    }

    const int size = settings.value<int>("gridSize", 8);
    const Rect stepper{bar.left + 310.f, bar.center().y - 15.f, bar.left + 412.f,
                       bar.center().y + 15.f};
    renderer.fillRounded(stepper, active.surface, active.radius);
    renderer.strokeRounded(stepper, active.border, active.radius, active.borderWidth);

    if (gui.iconButton(UiId("grid_down"),
                       Rect{stepper.left + 3.f, stepper.top + 3.f, stepper.left + 27.f,
                            stepper.bottom - 3.f},
                       Icon::Minus, active.textMuted, 0.8f)) {
        settings.set("gridSize", SettingValue{std::max(2, size / 2)});
    }

    gui.text(std::format("{} px", size),
             Rect{stepper.left + 27.f, stepper.top, stepper.right - 27.f, stepper.bottom},
             active.text, 11.5f, FontWeight::Medium, TextAlign::Center);

    if (gui.iconButton(UiId("grid_up"),
                       Rect{stepper.right - 27.f, stepper.top + 3.f, stepper.right - 3.f,
                            stepper.bottom - 3.f},
                       Icon::Plus, active.textMuted, 0.8f)) {
        settings.set("gridSize", SettingValue{std::min(64, size * 2)});
    }

    if (gui.button(UiId("editor_done"),
                   Rect{bar.right - 108.f, bar.center().y - 15.f, bar.right - 16.f,
                        bar.center().y + 15.f},
                   "Done", true)) {
        setEnabled(false);
    }

    // On its own plate: the game behind it can be any colour.
    constexpr std::string_view kHint = "Drag to move · Shift + arrows to nudge · Esc to leave";
    const float reach = gui.textWidth(kHint, 12.f, FontWeight::Medium) * 0.5f + 18.f;
    const Rect hint{bar.center().x - reach, bar.top - 38.f, bar.center().x + reach, bar.top - 10.f};
    renderer.fillRounded(hint, active.background.withAlpha(0.9f), hint.height() * 0.5f);
    gui.text(kHint, hint, active.textMuted, 12.f,
             FontWeight::Medium, TextAlign::Center);
}

void HudEditor::onRender(RenderTopEvent& event) {
    if (Velyx::get().hideClientUi()) return;
    if (registrySize_ != modules().all().size()) {
        registrySize_ = modules().all().size();
        huds_ = modules().huds();
        group_.reserve(huds_.size());
        others_.reserve(huds_.size());
    }
    processInput(event.screenSize);

    Renderer& renderer = *event.renderer;
    const auto& active = theme();

    fade_ = animation::velyx_ui_step(fade_, 1.f, event.deltaSeconds, 14.f, active.animationSpeed);

    Ui& gui = ui();
    gui.beginFrame(renderer, event.deltaSeconds);

    renderer.pushOpacity(fade_);

    if (settings.value<bool>("dimGame", true)) {
        // Dark in both modes: a pale veil would hide the elements being placed.
        const Color veil = active.isLight() ? palette::kMidnight : active.backgroundDeep;
        renderer.fillRect(Rect::fromSize(0.f, 0.f, event.screenSize.x, event.screenSize.y),
                          veil.withAlpha(0.35f));
    }

    drawGrid(renderer, event.screenSize);

    if (selected_ && !selected_->enabled()) selected_ = nullptr;
    hovered_ = nullptr;
    for (auto* element : huds_) {
        if (!element->enabled()) continue;
        if (!selected_) selected_ = element;
        if (element->bounds().contains(gui.mouse())) hovered_ = element;
    }
    if (dragged_ && gui.mouseDown()) {
        move(*dragged_, gui.mouse() - dragOffset_, event.screenSize, false);
        if (!others_.empty()) drawGuides(renderer, dragged_->bounds(), others_);
    }

    if (settings.value<bool>("showBounds", true)) {
        for (HudModule* element : huds_) {
            if (!element->enabled() || element == selected_) continue;

            const Rect bounds = element->bounds();
            if (bounds.width() <= 0.f) continue;

            const bool isHovered = element == hovered_;
            renderer.strokeRounded(bounds.inflated(3.f),
                                   isHovered ? active.accentGlow.fade(0.55f)
                                             : active.border.fade(0.45f),
                                   active.radius + 3.f, 1.f);
        }
    }

    if (selected_ && selected_->enabled()) drawSelection(renderer, *selected_);

    drawBottomBar(renderer, event.screenSize);

    renderer.popOpacity();
    gui.endFrame();
}

}
