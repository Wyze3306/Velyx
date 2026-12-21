#pragma once

#include <atomic>
#include <string>

#include "dll/module/Module.hpp"
#include "dll/ui/AnimationCore.hpp"
#include "dll/ui/InterfaceCore.hpp"

namespace velyx {

class ModuleManager;

class ClickGui final : public Module {
public:
    ClickGui();

    void onEnable() override;
    void onDisable() override;

    // Opens the menu on the module list with the caret already in the search field,
    // which is what the search key does from anywhere in the game.
    void openOnSearch();

private:
    friend class HudEditor;
    using Page = interface_core::Page;
    using Filter = interface_core::Filter;
    using Action = interface_core::Action;
    void navigate(Action action, uint32_t value = 0);
    void openSettings(Module& module);

    void onRender(RenderTopEvent& event);
    void onMouse(MouseEvent& event);
    void onKey(KeyEvent& event);
    void onChar(CharEvent& event);

    void drawHeader(const Rect& rect, const Rect& banner);
    void drawStatusLine(const Rect& rect, const Color& color);
    void drawSidebar(const Rect& rect);
    float drawCategoryBar(const Rect& rect);
    void setSimpleMode(bool simple);
    void drawModuleGrid(const Rect& rect);
    void drawSettings(const Rect& rect);
    void openHudEditor();
    [[nodiscard]] std::string_view moduleHint(const Module& module) const;

    // MenuPages.cpp
    void drawThemesPage(const Rect& rect);
    void drawProfilesPage(const Rect& rect);
    void drawKeybindsPage(const Rect& rect);
    void drawDiagnosticsPage(const Rect& rect);
    void drawHistoryPage(const Rect& rect);
    void drawCapturesPage(const Rect& rect);

    float drawSetting(const Rect& rect, Module& owner, Setting& setting, int index);
    [[nodiscard]] static float settingHeight(const Setting& setting);

    [[nodiscard]] const std::vector<Module*>& visibleModules();

    Rect window_;
    interface_core::Navigation nav_;
    Module* selected_ = nullptr;

    std::string search_;
    std::string lastQuery_;
    std::string lastLanguage_;
    std::vector<Module*> visible_;
    std::vector<interface_core::Entry> catalog_;
    std::vector<uint32_t> indices_;
    Filter lastFilter_ = Filter::All;
    bool lastSimple_ = false;

    // Set from the message thread by the search key, read and cleared by the frame:
    // nav_ and the rest of the interface state belong to the render thread.
    std::atomic<bool> searchRequested_{false};
    std::string profileCode_;
    std::string newProfileName_;

    animation::MenuPose open_{};
};

}
