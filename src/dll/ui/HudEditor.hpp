#pragma once

#include <mutex>
#include <string>
#include <unordered_set>
#include <vector>

#include "dll/module/HudModule.hpp"
#include "dll/module/Module.hpp"

namespace velyx {

class HudEditor final : public Module {
public:
    HudEditor();

    void onEnable() override;
    void onDisable() override;

private:
    void onRender(RenderTopEvent& event);
    void onMouse(MouseEvent& event);
    void onKey(KeyEvent& event);

    // What is being dragged is read by every frame, so picking it up and putting it
    // down both belong on the render thread. The message thread only queues.
    void processInput(Vec2 screen);

    void drawGrid(Renderer& renderer, Vec2 screenSize);
    void drawBottomBar(Renderer& renderer, Vec2 screenSize);
    void drawSelection(Renderer& renderer, HudModule& element);
    void drawGuides(Renderer& renderer, const Rect& moving, const std::vector<Rect>& others);

    void move(HudModule& target, Vec2 desired, Vec2 screen, bool nudge);
    void release(Vec2 screen);

    HudModule* selected_ = nullptr;
    HudModule* dragged_ = nullptr;
    HudModule* hovered_ = nullptr;
    Vec2 dragOffset_;
    std::vector<HudModule*> huds_, group_;
    std::vector<Rect> others_;
    size_t registrySize_ = 0;

    struct Input {
        enum class Action { Press, Release, Nudge } action;
        Vec2 point;
        bool shift = false;
    };
    std::mutex inputMutex_;
    std::vector<Input> queued_, pending_;

    std::unordered_set<std::string> locked_;
    float fade_ = 0.f;
};

}
