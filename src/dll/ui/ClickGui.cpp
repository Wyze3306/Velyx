#include "ClickGui.hpp"

#include <windows.h>

#include <algorithm>
#include <array>
#include <cstring>
#include <filesystem>
#include <format>
#include <span>

#include <velyx/Version.hpp>

#include "core/Lang.hpp"
#include "core/Paths.hpp"
#include "core/Strings.hpp"
#include "dll/Velyx.hpp"
#include "dll/config/ClientConfig.hpp"
#include "dll/config/ProfileManager.hpp"
#include "dll/hook/HookManager.hpp"
#include "dll/hook/hooks/WindowHook.hpp"
#include "dll/feature/Clipboard.hpp"
#include "dll/feature/Clips.hpp"
#include "dll/feature/CrashReporter.hpp"
#include "dll/feature/Playtime.hpp"
#include "dll/feature/Screenshot.hpp"
#include "dll/feature/Updates.hpp"
#include "dll/feature/Services.hpp"
#include "dll/memory/Signatures.hpp"
#include "dll/module/ModuleManager.hpp"
#include "dll/ui/Notifications.hpp"
#include "dll/ui/ModuleVerification.hpp"
#include "dll/ui/Theme.hpp"
#include "dll/ui/Ui.hpp"

namespace velyx {
namespace {

constexpr float kWindowWidth = 1160.f;
constexpr float kWindowHeight = 680.f;
constexpr float kHeaderHeight = 52.f;
constexpr float kFooterHeight = 34.f;
constexpr float kSidebarWidth = 220.f;
constexpr float kCardHeight = 64.f;
constexpr float kCardGap = 12.f;

struct FilterItem {
    const char* label;
    int filter;
};

// Ordered for the eye, numbered for the enum: Combat was added after the others and
// keeps the last value so no saved filter changes meaning.
const FilterItem kFilters[] = {
    {"All", 0}, {"Favourites", 1}, {"Combat", 9}, {"Movement", 2}, {"HUD", 3},
    {"Render", 4}, {"Utility", 5}, {"Misc", 6}, {"Scripts", 7}, {"Client", 8},
};
constexpr FilterItem kSimpleFilters[] = {{"Essentials", 0}, {"Favourites", 1}};

// Keep the first view short and stable. The controls below still edit the very
// same settings as the full catalogue, including the user's existing values.
struct Essential {
    std::string_view id;
    std::string_view hint;
    std::array<std::string_view, 4> controls;
};
constexpr Essential kEssentials[] = {
    {"fps", "See your frame rate.", {"scale", "background", "showLows"}},
    {"crosshair", "Customise your crosshair.",
     {"scale", "thickness", "useThemeAccent", "javaAttackIndicator"}},
    {"keystrokes", "Show your movement keys and clicks.", {"keySize", "showMouse", "showSpace"}},
    {"fullbright", "Brighten dark places.", {"lift", "skipMenus", "fade"}},
    {"frame_limiter", "Save power in background windows.",
     {"limit", "matchDisplay", "capUnfocused", "unfocusedLimit"}},
    {"performance_mode", "Reduce effects when FPS drop.",
     {"disableBlur", "disableShadows", "reduceAnimations"}},
    {"streamer_mode", "Hide personal details on stream.",
     {"hideEverything", "filterChat", "quietNotifications"}},
    {"accessibility", "Make text larger and reduce motion.",
     {"applyTheme", "textScale", "stopAnimations"}},
};

const Essential* essentialFor(const Module& module) {
    const auto it = std::ranges::find(kEssentials, module.id(), &Essential::id);
    return it == std::end(kEssentials) ? nullptr : it;
}

struct PageItem {
    const char* label;
    int page;
};

const PageItem kPages[] = {
    {"Modules", 0}, {"Themes", 1}, {"Profiles", 2}, {"History", 5},
    {"Screenshots", 6}, {"Keybinds", 3}, {"Diagnostics", 4},
};
constexpr PageItem kSimplePages[] = {{"Modules", 0}, {"Themes", 1}, {"Diagnostics", 4}};

ModuleCategory categoryForFilter(int filter) {
    switch (filter) {
        case 2: return ModuleCategory::Movement;
        case 3: return ModuleCategory::Hud;
        case 4: return ModuleCategory::Render;
        case 5: return ModuleCategory::Utility;
        case 6: return ModuleCategory::Misc;
        case 7: return ModuleCategory::Script;
        case 8: return ModuleCategory::Client;
        case 9: return ModuleCategory::Combat;
        default: return ModuleCategory::Client;
    }
}

}

ClickGui::ClickGui()
    : Module("clickgui", "Velyx menu", ModuleCategory::Client,
             "The client's main menu.") {
    markInterfaceModule();

    keybind() = config().guiKey;

    settings.header("Interface");
    settings.dropdown("language", "Language", config().language,
                      lang::available(Velyx::get().asset("lang")));

    settings.header("The game's keyboard");
    settings.keybind("chatKey", "Its chat key", config().gameChatKey,
                     "Which key opens the game's own chat. While a message is being "
                     "written the client holds back its own binds that would type a "
                     "letter, so the letter reaches the sentence instead of the menu.");

    settings.header("Window");
    settings.toggle("javaMenuMotion", "Java menu animation", true,
                    "A brief upward slide when opening the menu.");
    settings.toggle("dimBackground", "Dim the game", true);
    settings.slider("dimAmount", "Strength", 0.45f, 0.f, 0.9f);
    settings.toggle("blurBackground", "Blur the background", true);

    settings.find("dimAmount")->visibleWhen = [this] {
        return settings.value<bool>("dimBackground", true);
    };

    on(&ClickGui::onRender);
    on(&ClickGui::onMouse, EventPriority::First);
    on(&ClickGui::onKey, EventPriority::First);
    on(&ClickGui::onChar, EventPriority::First);

    modules().addShortcut(&config().searchKey, [this] { openOnSearch(); });

    addKeywords({"menu", "gui", "clickgui", "interface", "search"});
}

void ClickGui::openOnSearch() {
    searchRequested_.store(true, std::memory_order_release);
    if (!enabled()) modules().requestEnabled(this, true);
}

void ClickGui::onEnable() {
    WindowHook::setCaptureInput(true);
    open_ = {};
}

void ClickGui::onDisable() {
    // The HUD editor opens from here and the menu closes behind it, so the cursor is
    // only given back once nothing is on screen any more.
    if (!modules().anyInterfaceOpen()) WindowHook::setCaptureInput(false);

    profiles().saveCurrent();
    ProfileManager::saveInterfaceState();
}

void ClickGui::onMouse(MouseEvent& event) {
    ui().feedMouse(event);
    event.cancel();
}

void ClickGui::onKey(KeyEvent& event) {

    if (event.key == keybind().key) return;

    const Keybind& search = config().searchKey;
    if (event.down && !event.repeat && search.bound() && event.key == search.key &&
        event.ctrl == search.ctrl && event.shift == search.shift && event.alt == search.alt) {
        openOnSearch();
        event.cancel();
        return;
    }

    if (event.down && event.key == VK_ESCAPE && !ui().capturingText()) {
        modules().requestEnabled(this, false);
        event.cancel();
        return;
    }

    ui().feedKey(event);
    event.cancel();
}

void ClickGui::onChar(CharEvent& event) {
    ui().feedChar(event);
    event.cancel();
}

const std::vector<Module*>& ClickGui::visibleModules() {
    if (!search_.empty()) {
        // Search checks the labels of hundreds of settings in both languages.
        // The labels and the registry stay fixed throughout a client session.
        if (lastQuery_ == search_ && lastLanguage_ == lang::code()) return visible_;
        lastQuery_ = search_;
        lastLanguage_ = lang::code();
        visible_.clear();
        for (const auto& hit : modules().search(search_, 60)) {
            if (std::ranges::find(visible_, hit.module) == visible_.end()) {
                visible_.push_back(hit.module);
            }
        }
        return visible_;
    }

    lastQuery_.clear();
    visible_.clear();
    if (filter_ == Filter::Favourites) {
        visible_ = modules().favourites();
    } else if (config().simpleMode) {
        for (const auto& item : kEssentials) {
            if (Module* module = modules().find(item.id)) visible_.push_back(module);
        }
    } else if (filter_ == Filter::All) {
        for (const auto& module : modules().all()) {
            if (module->category() == ModuleCategory::Client) continue;
            visible_.push_back(module.get());
        }
        std::ranges::sort(visible_, [](const Module* a, const Module* b) {
            if (a->enabled() != b->enabled()) return a->enabled();
            return a->name() < b->name();
        });
    } else {
        visible_ = modules().byCategory(categoryForFilter(static_cast<int>(filter_)));
    }
    return visible_;
}

void ClickGui::setSimpleMode(bool simple) {
    if (simple == config().simpleMode) return;
    config().simpleMode = simple;
    config().save();
    if (simple) {
        if (page_ != Page::Themes && page_ != Page::Diagnostics) page_ = Page::Modules;
        if (filter_ != Filter::Favourites) filter_ = Filter::All;
        showAdvanced_ = false;
    }
}

void ClickGui::onRender(RenderTopEvent& event) {
    if (Velyx::get().hideClientUi()) return;
    Renderer& renderer = *event.renderer;
    const auto& active = theme();

    if (searchRequested_.exchange(false, std::memory_order_acq_rel)) {
        page_ = Page::Modules;
        showSettings_ = false;
        focusSearch_ = true;
    }

    // The language is picked from this module's own settings. Swapping the table here
    // keeps it on the thread that reads every string it hands out.
    if (const std::string wanted = settings.value<std::string>("language", config().language);
        wanted != lang::code()) {
        lang::load(wanted, Velyx::get().asset("lang"));
        config().language = wanted;
        config().save();
    }

    // Same reasoning as the language above: read from this module's own settings, on
    // the thread that acts on them.
    if (const Keybind chat = settings.value<Keybind>("chatKey", config().gameChatKey);
        chat.key != config().gameChatKey.key) {
        config().gameChatKey = chat;
        config().save();
    }

    animation::velyx_menu_step(&open_, event.deltaSeconds, active.animationSpeed,
                               static_cast<std::uint32_t>(active.easing),
                               settings.value<bool>("javaMenuMotion", true));
    const float appear = open_.opacity;
    if (appear <= 0.001f) return;

    Ui& gui = ui();
    gui.beginFrame(renderer, event.deltaSeconds);

    if (settings.value<bool>("dimBackground", true)) {
        const float amount = settings.value<float>("dimAmount", 0.45f) * appear;
        renderer.fillRect(Rect::fromSize(0.f, 0.f, event.screenSize.x, event.screenSize.y),
                          active.backgroundDeep.withAlpha(amount));
    }

    // Pinned to the middle of the screen. It used to be draggable and remembered where
    // it had been left, which is one more thing to lose off the edge of a game that has
    // just been resized, and one more thing to get wrong in the dark.
    const Vec2 centre{event.screenSize.x * 0.5f, event.screenSize.y * 0.5f};

    const float width = std::min(kWindowWidth, event.screenSize.x - 40.f);
    const float height = std::min(kWindowHeight, event.screenSize.y - 40.f);

    window_ = Rect::fromSize(centre.x - width * 0.5f, centre.y - height * 0.5f + open_.rise,
                             width, height);

    if (open_.scale != 1.f) renderer.pushScale({open_.scale, open_.scale}, window_.center());
    renderer.pushOpacity(appear);

    if (settings.value<bool>("blurBackground", true) && active.blur) {
        renderer.blurBehind(window_, active.blurSigma * 1.6f, active.panelRadius);
    }
    gui.panel(window_, active.panelRadius, false);

    const Rect header{window_.left, window_.top, window_.right, window_.top + kHeaderHeight};
    const Rect footer{window_.left, window_.bottom - kFooterHeight, window_.right, window_.bottom};
    const Rect body{window_.left, header.bottom, window_.right, footer.top};

    drawHeader(header);

    const float sidebarWidth = body.width() < 840.f ? 166.f : kSidebarWidth;
    const Rect sidebar{body.left, body.top, body.left + sidebarWidth, body.bottom};
    drawSidebar(sidebar);

    const Rect content{sidebar.right, body.top, body.right, body.bottom};

    switch (page_) {
        case Page::Themes:
            drawThemesPage(content);
            break;
        case Page::Profiles:
            drawProfilesPage(content);
            break;
        case Page::Keybinds:
            drawKeybindsPage(content);
            break;
        case Page::Diagnostics:
            drawDiagnosticsPage(content);
            break;
        case Page::History:
            drawHistoryPage(content);
            break;
        case Page::Captures:
            drawCapturesPage(content);
            break;
        case Page::Modules:
            if (showSettings_ && selected_) {
                drawSettings(content);
            } else {
                const float gridTop = drawCategoryBar(content);
                drawModuleGrid(Rect{content.left, gridTop, content.right, content.bottom});
            }
            break;
    }

    drawFooter(footer);

    renderer.popOpacity();
    if (open_.scale != 1.f) renderer.popTransform();

    gui.endFrame();
}

void ClickGui::drawHeader(const Rect& rect) {
    Ui& gui = ui();
    Renderer& renderer = gui.renderer();
    const auto& active = theme();

    renderer.line({rect.left + 16.f, rect.bottom}, {rect.right - 16.f, rect.bottom},
                  active.border.fade(0.6f), 1.f);

    const Rect mark{rect.left + 18.f, rect.center().y - 13.f, rect.left + 44.f,
                    rect.center().y + 13.f};

    // Resolved once: the path never changes, and this runs every frame.
    static const std::filesystem::path markFile = Velyx::get().asset("icon.png");

    if (ID2D1Bitmap1* icon = renderer.image(markFile)) {
        renderer.drawImage(icon, mark);
    } else {
        renderer.polyline({{mark.center().x - 8.f, mark.center().y - 8.f},
                           {mark.center().x, mark.center().y + 8.f},
                           {mark.center().x + 8.f, mark.center().y - 8.f}},
                          active.liveAccent(), 2.4f);
    }

    gui.text("VELYX", Rect{rect.left + 52.f, rect.top, rect.left + 160.f, rect.bottom}, active.text,
             15.f, FontWeight::Bold);

    static const std::vector<std::string> modes{"Simple", "Advanced"};
    const float modeWidth = std::min(rect.width() - 172.f, 196.f * active.fontScale);
    const Rect selector{rect.right - modeWidth - 64.f, rect.center().y - 17.f,
                        rect.right - 64.f, rect.center().y + 17.f};
    const int mode = gui.segmented(UiId("menu_mode"), selector, modes, config().simpleMode ? 0 : 1);
    setSimpleMode(mode == 0);
    if (config().simpleMode && selector.left - rect.left > 570.f * active.fontScale) {
        gui.text("Switch to Advanced for all modules and settings.",
                 Rect{rect.left + 130.f, rect.top, selector.left - 18.f, rect.bottom},
                 active.textMuted, 12.f, FontWeight::Regular, TextAlign::Right);
    }

    // The way back to the game for anyone who would rather not remember which key it
    // was bound to.
    const Rect close{rect.right - 48.f, rect.center().y - 15.f, rect.right - 18.f,
                     rect.center().y + 15.f};
    if (gui.closeButton(UiId("close"), close)) setEnabled(false);
}

void ClickGui::drawSidebar(const Rect& rect) {
    Ui& gui = ui();
    Renderer& renderer = gui.renderer();
    const auto& active = theme();

    renderer.fillRect(rect, active.backgroundDeep.fade(0.5f));
    renderer.line({rect.right, rect.top}, {rect.right, rect.bottom}, active.border.fade(0.6f), 1.f);

    const bool simple = config().simpleMode;
    const std::span<const PageItem> pages = simple ? std::span<const PageItem>(kSimplePages)
                                                   : std::span<const PageItem>(kPages);
    const float actionsTop = rect.bottom - (simple ? 48.f : 88.f);
    const Rect nav{rect.left, rect.top, rect.right, actionsTop - 8.f};
    const float navHeight = static_cast<float>(pages.size()) * 30.f;
    const auto& all = profiles().all();
    const float profileHeight = simple ? 36.f : 46.f;
    const float contentHeight = 46.f + navHeight + static_cast<float>(all.size()) * profileHeight;
    const float top = rect.top + gui.beginScroll(UiId("sidebar", simple), nav, contentHeight);
    gui.pushModal(nav);
    gui.text("PROFILES", Rect{rect.left + 20.f, top + 10.f, rect.right, top + 28.f},
             active.textDim, 10.5f, FontWeight::Bold);

    float y = top + 32.f;
    std::string choice;

    for (size_t i = 0; i < all.size(); ++i) {
        const Profile& profile = all[i];
        const Rect row{rect.left + 10.f, y, rect.right - 10.f, y + profileHeight - 2.f};
        y += profileHeight;
        if (!row.intersects(nav)) continue;

        const bool current = profile.name == profiles().current().name;
        const UiId id("profile_row", static_cast<int>(i));
        const bool pressed = gui.hoverAndClick(id, row);
        const float hover = gui.animate(id, gui.hovered(id));
        const float on = gui.animate(UiId("profile_on", static_cast<int>(i)), current, 20.f);

        if (hover > 0.01f || on > 0.01f) {
            renderer.fillRounded(row, lerp(active.surfaceHover.fade(hover * 0.6f),
                                           active.surface, on),
                                 active.radius);
        }

        renderer.fillCircle({row.left + 14.f, row.center().y}, 3.f,
                            lerp(active.border, active.liveAccent(), on));

        gui.text(profile.name, Rect{row.left + 26.f, row.top + 6.f, row.right - 10.f,
                                    simple ? row.bottom - 6.f : row.top + 24.f},
                 lerp(active.textMuted, active.text, std::max(hover, on)), 13.5f,
                 current ? FontWeight::SemiBold : FontWeight::Medium);

        if (pressed && !current) choice = profile.name;
        if (simple) continue;
        const std::string hint = !profile.description.empty() ? profile.description
                                 : profile.isDefault          ? "Default profile"
                                                              : "Manual profile";
        gui.text(hint, Rect{row.left + 26.f, row.top + 22.f, row.right - 10.f, row.bottom - 4.f},
                 active.textMuted, 11.5f, FontWeight::Regular);
    }
    if (!choice.empty() && profiles().switchTo(choice)) config().save();

    float navY = y + 14.f;

    renderer.line({rect.left + 20.f, navY - 12.f}, {rect.right - 20.f, navY - 12.f},
                  active.border.fade(0.5f), 1.f);

    for (const PageItem& item : pages) {
        const Rect row{rect.left + 10.f, navY, rect.right - 10.f, navY + 28.f};
        navY += 30.f;

        const bool current = static_cast<int>(page_) == item.page;
        const UiId id("page_row", item.page);
        const bool pressed = gui.hoverAndClick(id, row);
        const float hover = gui.animate(id, gui.hovered(id));
        const float on = gui.animate(UiId("page_on", item.page), current, 20.f);

        if (hover > 0.01f || on > 0.01f) {
            renderer.fillRounded(row, lerp(active.surfaceHover.fade(hover * 0.6f),
                                           active.liveAccent().fade(0.12f), on),
                                 active.radius);
        }

        gui.text(item.label, Rect{row.left + 16.f, row.top, row.right - 10.f, row.bottom},
                 lerp(lerp(active.textMuted, active.text, hover), active.liveAccent(), on),
                 13.f, current ? FontWeight::SemiBold : FontWeight::Medium);

        if (pressed) {
            page_ = static_cast<Page>(item.page);
            showSettings_ = false;
            search_.clear();
        }
    }

    gui.popModal();
    gui.endScroll();

    // The HUD editor is a screen of its own rather than a page of this one, so it gets
    // a button here instead of a row in the list above.
    if (gui.button(UiId("open_hud_editor"),
                   Rect{rect.left + 12.f, actionsTop, rect.right - 12.f, actionsTop + 32.f},
                   "HUD editor", true)) {
        if (Module* editor = modules().find("hud_editor")) {
            modules().requestEnabled(editor, true);
            modules().requestEnabled(this, false);
        }
    }

    const Rect create{rect.left + 12.f, rect.bottom - 48.f, rect.right - 12.f, rect.bottom - 16.f};
    if (!simple && gui.button(UiId("new_profile"), create, "New profile")) {
        profiles().create("New profile");
    }
}

// Reserve space for search before laying out the filters. Narrow windows and
// large text can then wrap the chips without covering the search field.
float ClickGui::drawCategoryBar(const Rect& rect) {
    Ui& gui = ui();
    const auto& active = theme();
    const bool simple = config().simpleMode;
    const std::span<const FilterItem> filters = simple ? std::span<const FilterItem>(kSimpleFilters)
                                                      : std::span<const FilterItem>(kFilters);
    const float left = rect.left + 20.f;
    const float right = rect.right - 20.f;
    const float top = rect.top + 11.f;
    const Rect search{std::max(left, right - 248.f), top, right, top + 32.f};
    const UiId searchId("search");
    if (focusSearch_) {
        focusSearch_ = false;
        gui.focusText(searchId);
    }
    gui.textField(searchId, search, search_,
                  simple ? "Search all modules" : "Search a module or a setting", 48);

    FontSpec spec;
    spec.family = active.fontFamily;
    spec.size = 12.f * active.fontScale;
    spec.weight = FontWeight::SemiBold;
    spec.letterSpacing = active.letterSpacing;
    float x = left;
    float y = top + 1.f;
    float end = search.left - 10.f;
    for (const FilterItem& item : filters) {
        const float label = gui.renderer().measure(tr(item.label), spec).x;
        const float width = std::min(right - left, label + (simple ? 26.f : 14.f));
        if (x + width > end) {
            x = left;
            y += 38.f;
            end = right;
        }
        const Rect chip{x, y, x + width, y + 30.f};
        x += width + 4.f;
        if (gui.chip(UiId("filter", item.filter), chip, item.label,
                     search_.empty() && static_cast<int>(filter_) == item.filter)) {
            filter_ = static_cast<Filter>(item.filter);
            search_.clear();
        }
    }
    return y + 42.f;
}

void ClickGui::drawModuleGrid(const Rect& rect) {
    Ui& gui = ui();
    Renderer& renderer = gui.renderer();
    const auto& active = theme();

    const auto& list = visibleModules();
    const bool simple = config().simpleMode;

    if (list.empty()) {
        const char* message = filter_ == Filter::Favourites
                                 ? "Open a module and select the star to add it here."
                                 : "Nothing in this category.";
        gui.text(search_.empty() ? message : "No results.", rect, active.textDim, 13.f,
                 FontWeight::Regular, TextAlign::Center);
        return;
    }

    const Rect view{rect.left + 20.f, rect.top, rect.right - 12.f, rect.bottom - 8.f};
    if (view.height() <= 0.f) return;
    const float minimum = 260.f * std::max(0.7f, active.fontScale);
    const int columns = std::clamp(static_cast<int>(view.width() / minimum), 1, simple ? 2 : 3);
    const float count = static_cast<float>(columns);
    const float cardWidth = (view.width() - kCardGap * (count - 1.f) - 8.f) / count;
    const float cardHeight = simple ? 74.f : kCardHeight;
    const int rows = (static_cast<int>(list.size()) + columns - 1) / columns;
    const UiId grid(simple ? "simple_grid" : "module_grid",
                    search_.empty() ? static_cast<int>(filter_) : -1);
    const float offset = gui.beginScroll(grid, view,
                                         static_cast<float>(rows) * (cardHeight + kCardGap));
    gui.pushModal(view);

    for (size_t i = 0; i < list.size(); ++i) {
        Module* module = list[i];
        const int column = static_cast<int>(i) % columns;
        const int row = static_cast<int>(i) / columns;

        const float x = view.left + static_cast<float>(column) * (cardWidth + kCardGap);
        const float y = view.top + offset + static_cast<float>(row) * (cardHeight + kCardGap);

        const Rect card{x, y, x + cardWidth, y + cardHeight};
        if (!card.intersects(view)) continue;

        const int index = static_cast<int>(strings::hash32(module->id()));
        const UiId id("card", index);
        const Rect label{card.left, card.top, card.right - 74.f, card.bottom};
        const bool pressed = gui.hoverAndClick(id, label);
        const bool inside = view.contains(gui.mouse()) && card.contains(gui.mouse());
        const float hover = gui.animate(id, inside);
        const float on = gui.animate(UiId("card_on", index), module->enabled(), 18.f);

        renderer.fillRounded(card, lerp(active.surface, active.surfaceHover, hover),
                             active.radius + 3.f);
        renderer.strokeRounded(card, lerp(active.border.fade(0.8f), active.border, hover),
                               active.radius + 3.f, active.borderWidth);

        if (on > 0.01f) {
            renderer.fillRounded(Rect{card.left, card.top + 14.f, card.left + 2.f,
                                      card.bottom - 14.f},
                                 active.liveAccent().fade(on), 1.f);
        }

        gui.text(module->name(), Rect{card.left + 16.f, card.center().y - 22.f, card.right - 78.f,
                                      card.center().y - 2.f},
                 simple ? active.text : lerp(active.textMuted, active.text, on), 14.f,
                 FontWeight::SemiBold);

        // A module that cannot act says so where it is switched on, rather than
        // letting the switch look like it did something.
        const std::string blocked = module->inertReason();
        const Rect line{card.left + 16.f, card.center().y, card.right - 78.f, card.bottom - 8.f};

        if (blocked.empty()) {
            const auto* quick = simple ? essentialFor(*module) : nullptr;
            gui.text(quick ? quick->hint : std::string_view(module->description()), line,
                     active.textMuted, simple ? 12.5f : 11.5f, FontWeight::Regular);
        } else {
            gui.text(blocked, line, active.warning.fade(0.9f), 11.5f, FontWeight::Medium);
        }

        const Rect gear{card.right - 74.f, card.center().y - 14.f, card.right - 46.f,
                        card.center().y + 14.f};
        if (gui.iconButton(UiId("gear", index), gear, "⚙",
                           active.textDim.fade(0.7f + hover * 0.3f)) || pressed) {
            selected_ = module;
            showSettings_ = true;
        }

        bool enabled = module->enabled();
        if (gui.toggle(UiId("card_toggle", index),
                       Rect{card.right - 46.f, card.top, card.right - 12.f, card.bottom}, enabled)) {
            module->setEnabled(enabled);
        }
    }
    gui.popModal();
    gui.endScroll();
}

float ClickGui::settingHeight(const Setting& setting) {
    switch (setting.type) {
        case SettingType::Header:   return 34.f;
        case SettingType::Slider:
        case SettingType::IntSlider: return 54.f;
        case SettingType::Toggle:    return setting.description.empty() ? 40.f : 52.f;
        case SettingType::Position:  return 44.f;
        default:                     return 46.f;
    }
}

float ClickGui::drawSetting(const Rect& rect, Module& owner, Setting& setting, int index) {
    Ui& gui = ui();
    const auto& active = theme();

    const float height = settingHeight(setting);
    const Rect row{rect.left, rect.top, rect.right, rect.top + height};
    const UiId id("setting", index * 977 + static_cast<int>(strings::hash32(setting.id)));

    switch (setting.type) {
        case SettingType::Header:
            gui.sectionHeader(setting.label, Rect{row.left + 6.f, row.top + 12.f, row.right, row.bottom});
            break;

        case SettingType::Toggle: {
            bool value = std::get<bool>(setting.value);
            if (gui.toggleRow(id, row, setting.label, setting.description, value)) {
                owner.settings.set(setting.id, SettingValue{value});
                SettingChangeEvent change;
                change.module = &owner;
                change.setting = setting.id;
                events().emit(change);
            }
            break;
        }

        case SettingType::Slider: {
            float value = std::get<float>(setting.value);
            if (gui.sliderRow(id, row, setting.label, setting.description, value, setting.min,
                              setting.max, setting.unit, setting.step)) {
                owner.settings.set(setting.id, SettingValue{value});
            }
            break;
        }

        case SettingType::IntSlider: {
            float value = static_cast<float>(std::get<int>(setting.value));
            if (gui.sliderRow(id, row, setting.label, setting.description, value, setting.min,
                              setting.max, setting.unit, 1.f)) {
                owner.settings.set(setting.id, SettingValue{static_cast<int>(std::round(value))});
            }
            break;
        }

        case SettingType::Dropdown: {
            gui.text(setting.label, Rect{row.left + 10.f, row.top, row.left + 150.f, row.bottom},
                     active.text, 14.f);
            std::string value = std::get<std::string>(setting.value);
            if (gui.dropdown(id, Rect{row.left + 160.f, row.center().y - 15.f, row.right - 10.f,
                                      row.center().y + 15.f},
                             value, setting.options)) {
                owner.settings.set(setting.id, SettingValue{value});
            }
            break;
        }

        case SettingType::Text: {
            gui.text(setting.label, Rect{row.left + 10.f, row.top, row.left + 150.f, row.bottom},
                     active.text, 14.f);
            std::string value = std::get<std::string>(setting.value);
            if (gui.textField(id, Rect{row.left + 160.f, row.center().y - 15.f, row.right - 10.f,
                                       row.center().y + 15.f},
                              value, setting.description)) {
                owner.settings.set(setting.id, SettingValue{value});
            }
            break;
        }

        case SettingType::Color: {
            Color value = std::get<Color>(setting.value);
            if (gui.colorRow(id, row, setting.label, value)) {
                owner.settings.set(setting.id, SettingValue{value});
            }
            break;
        }

        case SettingType::Keybind: {
            gui.text(setting.label, Rect{row.left + 10.f, row.top, row.left + 150.f, row.bottom},
                     active.text, 14.f);
            Keybind value = std::get<Keybind>(setting.value);
            if (gui.keybindField(id, Rect{row.right - 190.f, row.center().y - 15.f, row.right - 10.f,
                                          row.center().y + 15.f},
                                 value)) {
                owner.settings.set(setting.id, SettingValue{value});
            }
            break;
        }

        case SettingType::Position: {
            gui.text(setting.label, Rect{row.left + 10.f, row.top, row.left + 200.f, row.bottom},
                     active.text, 14.f);
            gui.text("Move the element in the HUD editor",
                     Rect{row.left + 200.f, row.top, row.right - 10.f, row.bottom},
                     active.textMuted, 11.5f, FontWeight::Regular, TextAlign::Right);
            break;
        }

        case SettingType::Button: {
            gui.text(setting.description,
                     Rect{row.left + 10.f, row.top, row.right - 130.f, row.bottom},
                     active.textMuted, 12.f, FontWeight::Regular);
            if (gui.button(id, Rect{row.right - 120.f, row.center().y - 15.f, row.right - 10.f,
                                    row.center().y + 15.f},
                           setting.label) &&
                setting.action) {
                setting.action();
            }
            break;
        }
    }

    return height;
}

void ClickGui::drawSettings(const Rect& rect) {
    Ui& gui = ui();
    const auto& active = theme();

    if (!selected_) {
        showSettings_ = false;
        return;
    }

    Module& module = *selected_;
    Renderer& renderer = gui.renderer();
    const bool simple = config().simpleMode;
    const Essential* quick = simple ? essentialFor(module) : nullptr;

    const Rect header{rect.left + 20.f, rect.top + 14.f, rect.right - 20.f, rect.top + 76.f};

    const Rect back{header.left, header.top + 2.f, header.left + 30.f, header.top + 32.f};
    if (gui.iconButton(UiId("settings_back"), back, "‹", active.text)) {
        showSettings_ = false;
        return;
    }

    const float labelRight = header.right - (simple ? 98.f : 240.f);
    gui.text(module.name(), Rect{back.right + 12.f, header.top, labelRight,
                                 header.top + 26.f},
             active.text, 18.f, FontWeight::Bold);
    const std::string blocked = module.inertReason();
    const auto description = quick ? quick->hint : std::string_view(module.description());
    gui.text(blocked.empty() ? description : std::string_view(blocked),
             Rect{back.right + 12.f, header.top + 24.f, labelRight, header.top + 46.f},
             blocked.empty() ? active.textDim : active.warning, 12.f, FontWeight::Regular);

    if (module.permissions().any()) {
        auto labels = module.permissions().describe();
        for (auto& label : labels) label = tr(label);
        gui.text(std::string(tr("Access: ")) + strings::join(labels, " · "),
                 Rect{back.right + 12.f, header.top + 44.f, labelRight, header.bottom},
                 active.warning.fade(0.85f), 10.5f, FontWeight::Medium);
    }

    const float starLeft = header.right - (simple ? 78.f : 210.f);
    const Rect star{starLeft, header.top + 2.f, starLeft + 28.f, header.top + 30.f};
    if (gui.iconButton(UiId("settings_fav"), star, module.favourite() ? "★" : "☆",
                       module.favourite() ? active.liveAccent() : active.textDim)) {
        module.setFavourite(!module.favourite());
    }

    Keybind bind = module.keybind();
    const Rect keys{header.right - 176.f, header.top + 2.f, header.right - 48.f, header.top + 30.f};
    if (!simple && gui.keybindField(UiId("module_keybind"), keys, bind)) {
        module.keybind() = bind;
    }

    bool enabled = module.enabled();
    if (gui.toggle(UiId("selected_toggle"),
                   Rect{header.right - 34.f, header.top + 2.f, header.right, header.top + 30.f},
                   enabled)) {
        module.setEnabled(enabled);
    }

    renderer.line({rect.left + 20.f, header.bottom}, {rect.right - 20.f, header.bottom},
                  active.border.fade(0.6f), 1.f);

    const Rect view{rect.left + 12.f, header.bottom + 8.f, rect.right - 12.f, rect.bottom - 8.f};

    if (simple) {
        std::array<Setting*, 4> controls{};
        size_t count = 0;
        if (quick) {
            for (const auto id : quick->controls) {
                if (id.empty()) continue;
                if (auto* setting = module.settings.find(id); setting && setting->visible()) {
                    controls[count++] = setting;
                }
            }
        } else {
            // Favourites and global search can also reach the rest of the catalogue.
            for (Setting& setting : module.settings.list()) {
                if (setting.type != SettingType::Toggle && setting.type != SettingType::Slider &&
                    setting.type != SettingType::IntSlider) continue;
                if (setting.advanced || !setting.visible()) continue;
                controls[count++] = &setting;
                if (count == controls.size()) break;
            }
        }
        float height = 54.f;
        for (size_t i = 0; i < count; ++i) height += settingHeight(*controls[i]);
        const UiId id("quick_settings", static_cast<int>(strings::hash32(module.id())));
        float y = view.top + gui.beginScroll(id, view, height);
        gui.pushModal(view);
        for (size_t i = 0; i < count; ++i) {
            y += drawSetting({view.left, y, view.right - 8.f, view.bottom}, module,
                             *controls[i], static_cast<int>(i));
        }
        if (gui.button(UiId("full_settings"),
                       {view.left + 10.f, y + 8.f, view.left + 210.f, y + 40.f},
                       "All settings")) {
            setSimpleMode(false);
            showAdvanced_ = true;
        }
        gui.popModal();
        gui.endScroll();
        return;
    }

    float contentHeight = 8.f;
    for (const Setting& setting : module.settings.list()) {
        if (!setting.visible()) continue;
        if (setting.advanced && !showAdvanced_) continue;
        contentHeight += settingHeight(setting);
    }
    contentHeight += 46.f;

    const int moduleId = static_cast<int>(strings::hash32(module.id()));
    const float offset = gui.beginScroll(UiId("settings_scroll", moduleId), view, contentHeight);
    gui.pushModal(view);

    float y = view.top + offset;
    int index = 0;

    for (Setting& setting : module.settings.list()) {
        if (!setting.visible()) {
            ++index;
            continue;
        }
        if (setting.advanced && !showAdvanced_) {
            ++index;
            continue;
        }

        const Rect row{view.left, y, view.right - 8.f, view.bottom};
        y += drawSetting(row, module, setting, index++);
    }

    const Rect actions{view.left + 8.f, y + 8.f, view.right - 16.f, y + 38.f};

    const bool hasAdvanced = std::ranges::any_of(
        module.settings.list(), [](const Setting& setting) { return setting.advanced; });

    if (hasAdvanced) {
        if (gui.button(UiId("advanced"),
                       Rect{actions.left, actions.top, actions.left + 190.f, actions.bottom},
                       showAdvanced_ ? "Hide the advanced options"
                                     : "Advanced options")) {
            showAdvanced_ = !showAdvanced_;
        }
    }

    if (gui.button(UiId("reset"),
                   Rect{actions.right - 150.f, actions.top, actions.right, actions.bottom},
                   "Reset")) {
        module.settings.resetAll();
    }

    gui.popModal();
    gui.endScroll();
}

void ClickGui::drawThemesPage(const Rect& rect) {
    Ui& gui = ui();
    ThemeManager& manager = ThemeManager::get();
    const auto& active = theme();

    const Rect header{rect.left + 20.f, rect.top + 14.f, rect.right - 20.f, rect.top + 46.f};
    gui.text("Themes", header, active.text, 17.f, FontWeight::Bold);
    const bool simple = config().simpleMode;
    gui.text(simple ? "Choose a look for all your profiles."
                    : "Change the colours, the corners, the fonts and the animation.",
             Rect{header.left, header.bottom - 10.f, header.right, header.bottom + 8.f},
             active.textMuted, 12.f, FontWeight::Regular);

    const Rect gallery{rect.left + 20.f, rect.top + 66.f, rect.right - 12.f,
                       simple ? rect.bottom - 12.f : rect.top + 168.f};
    const auto& all = manager.all();

    const float minWidth = simple ? 202.f : 162.f;
    const auto columns = static_cast<size_t>(std::max(1.f, gallery.width() / minWidth));
    const float cardWidth = (gallery.width() + 4.f) / static_cast<float>(columns) - 12.f;
    const float rows = static_cast<float>((all.size() + columns - 1) / columns);
    const float scroll = gui.beginScroll(UiId("themes", simple), gallery, rows * 114.f - 12.f);
    gui.pushModal(gallery);

    for (size_t i = 0; i < all.size(); ++i) {
        const Theme& entry = all[i];
        const float x = gallery.left + static_cast<float>(i % columns) * (cardWidth + 12.f);
        const float y = gallery.top + scroll + static_cast<float>(i / columns) * 114.f;
        const Rect card{x, y, x + cardWidth, y + 102.f};
        if (!gallery.intersects(card)) continue;

        const UiId id("theme_card", static_cast<int>(i));
        const bool isCurrent = entry.name == manager.current().name;
        const bool pressed = gui.hoverAndClick(id, card);
        const float hover = gui.animate(id, gui.hovered(id));

        gui.renderer().fillRounded(card, entry.background, entry.panelRadius);
        gui.renderer().strokeRounded(card,
                                     isCurrent ? active.liveAccent()
                                               : entry.border.fade(0.6f + hover * 0.4f),
                                     entry.panelRadius, isCurrent ? 2.f : 1.f);

        gui.renderer().fillRounded(Rect{card.left + 12.f, card.top + 14.f, card.right - 12.f,
                                        card.top + 34.f},
                                   entry.surface, entry.radius);
        gui.renderer().fillRounded(Rect{card.left + 12.f, card.top + 42.f, card.left + 60.f,
                                        card.top + 58.f},
                                   entry.accent, entry.radius * 0.7f);
        gui.renderer().fillRounded(Rect{card.left + 66.f, card.top + 42.f, card.left + 100.f,
                                        card.top + 58.f},
                                   entry.accentDeep, entry.radius * 0.7f);

        gui.text(entry.name, Rect{card.left + 12.f, card.bottom - 34.f, card.right - 12.f,
                                  card.bottom - 12.f},
                 entry.text, 13.f, FontWeight::SemiBold);

        if (pressed) {
            manager.apply(entry.name);
            config().theme = entry.name;
            config().save();
        }
    }
    gui.popModal();
    gui.endScroll();
    if (simple) return;

    Theme draft = manager.current();
    const Rect editor{rect.left + 20.f, gallery.bottom + 18.f, rect.right - 20.f, rect.bottom - 60.f};

    const float contentHeight = 9.f * 44.f + 40.f;
    const float offset = gui.beginScroll(UiId("theme_editor"), editor, contentHeight);

    float y = editor.top + offset;
    const auto row = [&](float height) {
        const Rect result{editor.left, y, editor.right - 8.f, y + height};
        y += height;
        return result;
    };

    bool changed = false;
    changed |= gui.colorRow(UiId("t_accent"), row(40.f), "Primary accent", draft.accent);
    changed |= gui.colorRow(UiId("t_accent2"), row(40.f), "Secondary accent", draft.accentDeep);
    changed |= gui.colorRow(UiId("t_bg"), row(40.f), "Background", draft.background);
    changed |= gui.colorRow(UiId("t_surface"), row(40.f), "Surface", draft.surface);
    changed |= gui.colorRow(UiId("t_text"), row(40.f), "Text", draft.text);
    changed |= gui.sliderRow(UiId("t_radius"), row(52.f), "Panel corner radius", "", draft.panelRadius,
                             0.f, 32.f, " px");
    changed |= gui.sliderRow(UiId("t_scale"), row(52.f), "Text scale", "", draft.fontScale,
                             0.7f, 1.6f, "x");
    changed |= gui.sliderRow(UiId("t_motion"), row(52.f), "Animation speed",
                             "0 turns animation off entirely.", draft.animationSpeed, 0.f,
                             2.f, "x");
    changed |= gui.toggleRow(UiId("t_blur"), row(44.f), "Background blur", "", draft.blur);
    changed |= gui.toggleRow(UiId("t_rgb"), row(44.f), "RGB accent",
                             "Cycles the accent hue.", draft.rgbAccent);

    gui.endScroll();

    if (changed) manager.mutableCurrent() = draft;

    const Rect actions{rect.left + 20.f, rect.bottom - 48.f, rect.right - 20.f, rect.bottom - 14.f};

    if (gui.button(UiId("theme_save"),
                   Rect{actions.left, actions.top, actions.left + 190.f, actions.bottom},
                   "Save as a new theme", true)) {
        Theme copy = manager.current();
        copy.name += " custom";

        if (manager.save(copy)) {
            config().theme = copy.name;
            config().save();
            Notifications::success("Theme saved", copy.name);
        }
    }

    // The look of the interface travels on its own, without a profile: it is the same
    // whichever one is active.
    if (gui.button(UiId("theme_copy"),
                   Rect{actions.left + 200.f, actions.top, actions.left + 340.f, actions.bottom},
                   "Copy the theme")) {
        if (clipboard::copy(manager.exportCode())) {
            Notifications::success("Theme copied",
                                   "Paste the code to share how the interface looks.");
        } else {
            Notifications::warning("Clipboard unavailable");
        }
    }

    if (gui.button(UiId("theme_paste"),
                   Rect{actions.left + 350.f, actions.top, actions.left + 490.f, actions.bottom},
                   "Paste a theme")) {
        std::string imported;
        if (manager.importCode(clipboard::read(), &imported)) {
            config().theme = imported;
            config().save();
            Notifications::success("Theme imported", imported);
        } else {
            Notifications::warning("No valid theme code on the clipboard");
        }
    }

    if (gui.button(UiId("theme_reload"),
                   Rect{actions.right - 120.f, actions.top, actions.right, actions.bottom},
                   "Reload")) {
        manager.load();
        manager.apply(config().theme);
    }
}

void ClickGui::drawProfilesPage(const Rect& rect) {
    Ui& gui = ui();
    ProfileManager& manager = profiles();
    const auto& active = theme();

    gui.text("Profiles", Rect{rect.left + 20.f, rect.top + 14.f, rect.right - 20.f, rect.top + 42.f},
             active.text, 17.f, FontWeight::Bold);
    gui.text("A set of modules per context. The active profile follows what "
             "you change; save it to freeze it.",
             Rect{rect.left + 20.f, rect.top + 38.f, rect.right - 20.f, rect.top + 58.f},
             active.textMuted, 12.5f, FontWeight::Regular);

    const Rect list{rect.left + 20.f, rect.top + 70.f, rect.left + 380.f, rect.bottom - 120.f};
    const auto& all = manager.all();

    const float contentHeight = static_cast<float>(all.size()) * 58.f;
    const float offset = gui.beginScroll(UiId("profile_list"), list, contentHeight);

    float y = list.top + offset;
    for (size_t i = 0; i < all.size(); ++i) {
        const Profile& profile = all[i];
        const Rect row{list.left, y, list.right - 8.f, y + 52.f};
        y += 58.f;

        const UiId id("profile_row", static_cast<int>(i));
        const bool isCurrent = profile.name == manager.current().name;
        const bool pressed = gui.hoverAndClick(id, row);
        const float hover = gui.animate(id, gui.hovered(id));

        gui.renderer().fillRounded(row,
                                   isCurrent ? active.liveAccent().fade(0.14f)
                                             : active.surface.fade(0.5f + hover * 0.4f),
                                   active.radius);
        if (isCurrent) {
            gui.renderer().strokeRounded(row, active.liveAccent().fade(0.6f), active.radius, 1.f);
        }

        gui.text(profile.name, Rect{row.left + 14.f, row.top + 6.f, row.right - 20.f, row.top + 28.f},
                 active.text, 13.5f, FontWeight::SemiBold);

        const std::string subtitle = !profile.description.empty() ? profile.description
                                     : profile.isDefault ? "Default profile"
                                                         : "Manual profile";
        gui.text(subtitle, Rect{row.left + 14.f, row.top + 26.f, row.right - 20.f, row.bottom - 4.f},
                 active.textMuted, 11.5f, FontWeight::Regular);

        if (pressed && !isCurrent) {
            manager.switchTo(profile.name);
            config().activeProfile = profile.name;
            config().save();
        }
    }
    gui.endScroll();

    const Rect side{rect.left + 400.f, rect.top + 70.f, rect.right - 20.f, rect.bottom - 20.f};

    gui.sectionHeader("New profile", Rect{side.left, side.top, side.right, side.top + 20.f});
    gui.textField(UiId("new_profile"),
                  Rect{side.left, side.top + 28.f, side.right - 110.f, side.top + 58.f},
                  newProfileName_, "Profile name", 32);
    if (gui.button(UiId("create_profile"),
                   Rect{side.right - 100.f, side.top + 28.f, side.right, side.top + 58.f}, "Create",
                   true)) {
        if (!newProfileName_.empty()) {
            manager.create(newProfileName_);
            newProfileName_.clear();
        }
    }

    gui.sectionHeader("Sharing", Rect{side.left, side.top + 78.f, side.right, side.top + 98.f});
    gui.textField(UiId("share_code"),
                  Rect{side.left, side.top + 106.f, side.right, side.top + 136.f}, profileCode_,
                  "Paste a VELYX1:… code, or export the current profile", 4096);

    if (gui.button(UiId("export_code"),
                   Rect{side.left, side.top + 146.f, side.left + 150.f, side.top + 176.f},
                   "Export")) {
        profileCode_ = manager.exportCode();
    }
    if (gui.button(UiId("copy_code"),
                   Rect{side.left + 160.f, side.top + 146.f, side.left + 310.f, side.top + 176.f},
                   "Copy the code")) {
        const std::string code = manager.exportCode();
        profileCode_ = code;

        if (clipboard::copy(code)) {
            Notifications::success("Code copied", "Paste it to share your set-up.");
        } else {
            Notifications::warning("Clipboard unavailable", "The code stays in the field.");
        }
    }
    if (gui.button(UiId("import_code"),
                   Rect{side.left + 320.f, side.top + 146.f, side.left + 470.f, side.top + 176.f},
                   "Import")) {
        std::string imported;
        if (manager.importCode(profileCode_, &imported)) profileCode_ = "Imported: " + imported;
    }

    gui.sectionHeader("History", Rect{side.left, side.top + 196.f, side.right, side.top + 216.f});

    const auto versions = manager.versions(manager.current().name);
    float versionY = side.top + 224.f;

    for (size_t i = 0; i < versions.size() && i < 5; ++i) {
        const Rect row{side.left, versionY, side.right, versionY + 30.f};
        versionY += 34.f;

        gui.text(versions[i].id + "  ·  " + versions[i].label,
                 Rect{row.left, row.top, row.right - 110.f, row.bottom}, active.textMuted, 11.5f,
                 FontWeight::Regular);

        if (gui.button(UiId("restore", static_cast<int>(i)),
                       Rect{row.right - 100.f, row.top, row.right, row.bottom}, "Restore")) {
            manager.restore(manager.current().name, versions[i].id);
        }
    }

    if (gui.button(UiId("snapshot"),
                   Rect{side.left, versionY + 6.f, side.left + 190.f, versionY + 36.f},
                   "Create a restore point")) {
        manager.snapshot("manuel");
        Notifications::success("Restore point created", manager.current().name);
    }

    if (gui.button(UiId("save_profile"),
                   Rect{side.left + 200.f, versionY + 6.f, side.left + 350.f, versionY + 36.f},
                   "Save the profile", true)) {
        manager.saveCurrent();
        Notifications::success("Profile saved", manager.current().name);
    }
}

void ClickGui::drawKeybindsPage(const Rect& rect) {
    Ui& gui = ui();
    const auto& active = theme();

    gui.text("Keybinds", Rect{rect.left + 20.f, rect.top + 14.f, rect.right - 20.f, rect.top + 42.f},
             active.text, 17.f, FontWeight::Bold);
    gui.text("Every keybind in the client, in one place.",
             Rect{rect.left + 20.f, rect.top + 38.f, rect.right - 20.f, rect.top + 58.f},
             active.textMuted, 12.f, FontWeight::Regular);

    const Rect view{rect.left + 20.f, rect.top + 70.f, rect.right - 20.f, rect.bottom - 16.f};

    std::vector<Module*> bindable;
    for (const auto& module : modules().all()) bindable.push_back(module.get());
    std::ranges::sort(bindable, [](const Module* a, const Module* b) {

        if (a->keybind().bound() != b->keybind().bound()) return a->keybind().bound();
        return a->name() < b->name();
    });

    const float offset =
        gui.beginScroll(UiId("keybinds"), view, static_cast<float>(bindable.size()) * 40.f);

    float y = view.top + offset;
    for (size_t i = 0; i < bindable.size(); ++i) {
        Module* module = bindable[i];
        const Rect row{view.left, y, view.right - 8.f, y + 34.f};
        y += 40.f;

        if (row.bottom < view.top - 20.f || row.top > view.bottom + 20.f) continue;

        gui.text(module->name(), Rect{row.left + 6.f, row.top, row.left + 240.f, row.bottom},
                 module->keybind().bound() ? active.text : active.textMuted, 13.5f);
        gui.text(categoryLabel(module->category()),
                 Rect{row.left + 250.f, row.top, row.left + 380.f, row.bottom}, active.textMuted,
                 12.f, FontWeight::Regular);

        Keybind bind = module->keybind();
        if (gui.keybindField(UiId("kb", static_cast<int>(i)),
                             Rect{row.right - 320.f, row.top, row.right - 140.f, row.bottom},
                             bind)) {
            module->keybind() = bind;
        }

        std::string mode = bind.mode == Keybind::Mode::Hold     ? "Hold"
                           : bind.mode == Keybind::Mode::Once   ? "Press"
                                                                : "Toggle";
        if (gui.dropdown(UiId("kbmode", static_cast<int>(i)),
                         Rect{row.right - 130.f, row.top, row.right, row.bottom}, mode,
                         {"Toggle", "Hold", "Press"})) {
            module->keybind().mode = mode == "Hold"    ? Keybind::Mode::Hold
                                     : mode == "Press" ? Keybind::Mode::Once
                                                           : Keybind::Mode::Toggle;
        }
    }

    gui.endScroll();
}

void ClickGui::drawDiagnosticsPage(const Rect& rect) {
    Ui& gui = ui();
    const auto& active = theme();
    const Signatures& signatures = Signatures::get();

    static ModuleVerification tests;
    if (tests.open) {
        tests.draw(rect, signatures.gameVersion());
        return;
    }
    if (gui.button(UiId("tests_open"), {rect.right - 190.f, rect.top + 12.f,
                                        rect.right - 20.f, rect.top + 44.f},
                   "Test modules", true)) {
        tests.open = true;
        return;
    }

    gui.text("Diagnostics", Rect{rect.left + 20.f, rect.top + 14.f, rect.right - 20.f, rect.top + 42.f},
             active.text, 17.f, FontWeight::Bold);

    const auto missing = signatures.missing();
    const bool healthy = missing.empty();

    const Rect banner{rect.left + 20.f, rect.top + 54.f, rect.right - 20.f, rect.top + 100.f};
    gui.renderer().fillRounded(banner,
                               (healthy ? active.success : active.warning).fade(0.14f),
                               active.radius);
    gui.renderer().strokeRounded(banner, (healthy ? active.success : active.warning).fade(0.5f),
                                 active.radius, 1.f);

    gui.text(healthy ? "Every required signature resolved."
                     : std::format("{} required signature(s) missing for this build of the game.",
                                   missing.size()),
             Rect{banner.left + 14.f, banner.top, banner.right - 14.f, banner.center().y + 2.f},
             healthy ? active.success : active.warning, 13.f, FontWeight::SemiBold);

    gui.text(std::format("Minecraft {}  ·  Velyx {}  ·  {} hooks",
                         signatures.gameVersion(), version::kFull,
                         HookManager::get().count()),
             Rect{banner.left + 14.f, banner.center().y, banner.right - 14.f, banner.bottom - 6.f},
             active.textMuted, 11.5f, FontWeight::Regular);

    float top = rect.top + 112.f;

    const auto& update = updates::status();

    const Rect updateBanner{rect.left + 20.f, top, rect.right - 20.f, top + 74.f};
    top = updateBanner.bottom + 12.f;

    const Color updateColour = update.updateAvailable ? active.liveAccent() : active.textMuted;
    gui.renderer().fillRounded(updateBanner, active.surface.fade(0.45f), active.radius);
    gui.renderer().strokeRounded(updateBanner, updateColour.fade(0.5f), active.radius, 1.f);

    const std::string headline =
        update.checking      ? "Checking for updates…"
        : !update.checked    ? "Updates not checked"
        : !update.error.empty() ? "Check failed"
        : update.updateAvailable
            ? std::format("Version {} available", update.latest.tag)
            : "Velyx is up to date";

    gui.text(headline,
             Rect{updateBanner.left + 14.f, updateBanner.top + 8.f, updateBanner.right - 250.f,
                  updateBanner.top + 32.f},
             update.updateAvailable ? active.liveAccent() : active.text, 13.f,
             FontWeight::SemiBold);

    const std::string detail =
        !update.error.empty()
            ? update.error
            : std::format("Installed version {} · channel {}", version::kFull,
                          config().updateChannel);

    gui.text(detail,
             Rect{updateBanner.left + 14.f, updateBanner.top + 32.f, updateBanner.right - 250.f,
                  updateBanner.bottom - 8.f},
             active.textMuted, 11.5f, FontWeight::Regular);

    std::string channel = config().updateChannel;
    if (gui.dropdown(UiId("update_channel"),
                     Rect{updateBanner.right - 240.f, updateBanner.top + 10.f,
                          updateBanner.right - 130.f, updateBanner.top + 40.f},
                     channel, {"stable", "beta", "nightly"})) {
        config().updateChannel = channel;
        config().save();
        updates::check(channel);
    }

    if (gui.button(UiId("update_check"),
                   Rect{updateBanner.right - 120.f, updateBanner.top + 10.f,
                        updateBanner.right - 14.f, updateBanner.top + 40.f},
                   "Check", false, !update.checking)) {
        updates::check(config().updateChannel);
    }

    if (update.updateAvailable &&
        gui.button(UiId("update_open"),
                   Rect{updateBanner.right - 240.f, updateBanner.top + 44.f,
                        updateBanner.right - 14.f, updateBanner.bottom - 8.f},
                   "See what changed", true)) {
        updates::openReleasePage();
    }

    if (const auto report = crash::lastReport()) {
        const Rect crashBanner{rect.left + 20.f, top, rect.right - 20.f, top + 74.f};
        top = crashBanner.bottom + 12.f;

        gui.renderer().fillRounded(crashBanner, active.danger.fade(0.12f), active.radius);
        gui.renderer().strokeRounded(crashBanner, active.danger.fade(0.5f), active.radius, 1.f);

        gui.text(std::format("Last crash: {} ({})", report->exception, report->when),
                 Rect{crashBanner.left + 14.f, crashBanner.top + 8.f, crashBanner.right - 130.f,
                      crashBanner.top + 30.f},
                 active.danger, 13.f, FontWeight::SemiBold);

        gui.text(report->insideVelyx
                     ? std::format("Likely origin: the « {} » module. Safe mode will switch it "
                                   "will switch it off after the next crash.", report->suspect)
                     : "Origin outside Velyx: the game, the graphics driver or other injected software.",
                 Rect{crashBanner.left + 14.f, crashBanner.top + 30.f, crashBanner.right - 130.f,
                      crashBanner.bottom - 8.f},
                 active.textMuted, 11.5f, FontWeight::Regular);

        if (gui.button(UiId("crash_open"),
                       Rect{crashBanner.right - 118.f, crashBanner.top + 10.f,
                            crashBanner.right - 14.f, crashBanner.top + 40.f},
                       "Open")) {
            screenshot::revealInExplorer(report->file);
        }
        if (gui.button(UiId("crash_clear"),
                       Rect{crashBanner.right - 118.f, crashBanner.top + 44.f,
                            crashBanner.right - 14.f, crashBanner.bottom - 8.f},
                       "Clear")) {
            crash::clearReports();
        }
    }

    const Rect view{rect.left + 20.f, top, rect.right - 20.f, rect.bottom - 16.f};
    const auto all = signatures.all();

    const float offset =
        gui.beginScroll(UiId("sig_list"), view, static_cast<float>(all.size()) * 26.f);

    float y = view.top + offset;
    for (const SignatureResult& result : all) {
        const Rect row{view.left, y, view.right - 8.f, y + 22.f};
        y += 26.f;

        if (row.bottom < view.top - 20.f || row.top > view.bottom + 20.f) continue;

        const Color colour = result.resolved      ? active.success
                             : result.spec.required ? active.danger
                                                    : active.textMuted;

        gui.renderer().fillCircle({row.left + 6.f, row.center().y}, 3.f, colour);
        gui.text(result.spec.name, Rect{row.left + 18.f, row.top, row.right - 220.f, row.bottom},
                 active.text, 12.5f, FontWeight::Regular);
        gui.text(result.spec.owner.empty() ? "—" : result.spec.owner,
                 Rect{row.right - 210.f, row.top, row.right - 90.f, row.bottom}, active.textMuted,
                 11.5f, FontWeight::Regular);
        gui.text(result.resolved ? std::format("{:#x}", result.address) : "unresolved",
                 Rect{row.right - 80.f, row.top, row.right, row.bottom}, colour, 11.f,
                 FontWeight::Medium, TextAlign::Right);
    }

    gui.endScroll();
}

void ClickGui::drawHistoryPage(const Rect& rect) {
    Ui& gui = ui();
    Renderer& renderer = gui.renderer();
    const auto& active = theme();
    const Playtime& tracker = Playtime::get();

    gui.text("History", Rect{rect.left + 20.f, rect.top + 14.f, rect.right - 20.f, rect.top + 42.f},
             active.text, 17.f, FontWeight::Bold);

    const long long live = SessionStats::get().secondsPlayed();

    const std::array<std::pair<const char*, long long>, 3> totals{{
        {"Today", tracker.today() + live},
        {"Last 7 days", tracker.thisWeek() + live},
        {"Total", tracker.total() + live},
    }};

    float cardX = rect.left + 20.f;
    for (const auto& [label, seconds] : totals) {
        const Rect card{cardX, rect.top + 50.f, cardX + 168.f, rect.top + 112.f};
        cardX += 180.f;

        renderer.fillRounded(card, active.surface.fade(0.6f), active.radius);
        gui.text(label, Rect{card.left + 14.f, card.top + 8.f, card.right - 14.f, card.top + 28.f},
                 active.textMuted, 11.f, FontWeight::Medium);
        gui.text(strings::formatDuration(seconds, false),
                 Rect{card.left + 14.f, card.top + 26.f, card.right - 14.f, card.bottom - 8.f},
                 active.liveAccent(), 18.f, FontWeight::Bold);
    }

    const Rect chart{rect.left + 20.f, rect.top + 124.f, rect.right - 20.f, rect.top + 216.f};
    renderer.fillRounded(chart, active.surface.fade(0.35f), active.radius);

    const auto days = tracker.lastDays(14);
    const long long peak = std::max<long long>(1, tracker.busiestDaySeconds());

    const float barWidth = (chart.width() - 24.f) / static_cast<float>(days.size());
    for (size_t i = 0; i < days.size(); ++i) {
        const float ratio = static_cast<float>(days[i].seconds) / static_cast<float>(peak);
        const float height = std::max(2.f, (chart.height() - 30.f) * ratio);

        const Rect bar{chart.left + 12.f + static_cast<float>(i) * barWidth + 3.f,
                       chart.bottom - 20.f - height,
                       chart.left + 12.f + static_cast<float>(i + 1) * barWidth - 3.f,
                       chart.bottom - 20.f};

        renderer.fillGradient(bar, active.liveAccentDeep(), active.liveAccent(), 90.f, 3.f);

        if (i % 2 == 0) {
            gui.text(days[i].date.substr(8), Rect{bar.left - 6.f, chart.bottom - 20.f,
                                                  bar.right + 6.f, chart.bottom - 2.f},
                     active.textMuted, 10.f, FontWeight::Regular, TextAlign::Center);
        }
    }

    gui.sectionHeader("Matches", Rect{rect.left + 20.f, rect.top + 228.f, rect.right - 20.f,
                                      rect.top + 248.f});

    const auto matches = Playtime::matches(120);
    const Rect view{rect.left + 20.f, rect.top + 254.f, rect.right - 20.f, rect.bottom - 16.f};

    if (matches.empty()) {
        gui.text("No matches recorded yet.", view, active.textMuted, 12.5f,
                 FontWeight::Regular, TextAlign::Center);
        return;
    }

    const float offset =
        gui.beginScroll(UiId("match_list"), view, static_cast<float>(matches.size()) * 44.f);

    float y = view.top + offset;
    for (size_t i = 0; i < matches.size(); ++i) {
        const MatchRecord& match = matches[i];
        const Rect row{view.left, y, view.right - 8.f, y + 38.f};
        y += 44.f;

        if (row.bottom < view.top - 20.f || row.top > view.bottom + 20.f) continue;

        const UiId id("match", static_cast<int>(i));
        const float hover = gui.animate(id, row.contains(gui.mouse()));
        if (hover > 0.01f) {
            renderer.fillRounded(row, active.surfaceHover.fade(hover * 0.5f), active.radius);
        }

        const std::string server =
            match.server.empty() ? "Solo" : Privacy::get().maskAddress(match.server);

        gui.text(server, Rect{row.left + 12.f, row.top, row.left + 260.f, row.bottom}, active.text,
                 13.f, FontWeight::Medium);
        gui.text(strings::formatDuration(match.seconds),
                 Rect{row.left + 270.f, row.top, row.left + 360.f, row.bottom}, active.textMuted,
                 12.f, FontWeight::Regular);
        gui.text(std::format("{} / {}", match.kills, match.deaths),
                 Rect{row.left + 370.f, row.top, row.left + 440.f, row.bottom}, active.textMuted,
                 12.f, FontWeight::Regular);
        gui.text(std::format("{} FPS", static_cast<int>(match.averageFps)),
                 Rect{row.right - 160.f, row.top, row.right - 80.f, row.bottom},
                 active.liveAccent().fade(0.85f), 12.f, FontWeight::Medium, TextAlign::Right);
        gui.text(std::format("{} blocks", strings::formatThousands(
                                             static_cast<long long>(match.blocks))),
                 Rect{row.right - 70.f, row.top, row.right, row.bottom}, active.textMuted, 11.f,
                 FontWeight::Regular, TextAlign::Right);
    }

    gui.endScroll();
}


void ClickGui::drawCapturesPage(const Rect& rect) {
    Ui& gui = ui();
    Renderer& renderer = gui.renderer();
    const auto& active = theme();

    gui.text("Screenshots", Rect{rect.left + 20.f, rect.top + 14.f, rect.right - 20.f, rect.top + 42.f},
             active.text, 17.f, FontWeight::Bold);

    const auto shots = screenshot::gallery(60);
    const auto markers = Clips::get().recent(12);

    gui.text(std::format("{} screenshot(s) · {} marker(s)", shots.size(), markers.size()),
             Rect{rect.left + 20.f, rect.top + 38.f, rect.right - 20.f, rect.top + 58.f},
             active.textMuted, 12.f);

    if (gui.button(UiId("open_shots_folder"),
                   Rect{rect.right - 190.f, rect.top + 16.f, rect.right - 20.f, rect.top + 46.f},
                   "Open the folder")) {
        screenshot::revealInExplorer(Paths::screenshots());
    }

    const Rect gallery{rect.left + 20.f, rect.top + 70.f, rect.right - 250.f, rect.bottom - 16.f};

    if (shots.empty()) {
        gui.text("No screenshots yet. Capture mode files them by server "
                 "and by date.",
                 gallery, active.textMuted, 12.5f, FontWeight::Regular, TextAlign::Center);
    } else {
        constexpr int kGalleryColumns = 3;
        const float cellWidth = (gallery.width() - 12.f * (kGalleryColumns - 1)) / kGalleryColumns;
        const float cellHeight = cellWidth * 0.62f;
        const int rows = (static_cast<int>(shots.size()) + kGalleryColumns - 1) / kGalleryColumns;

        const float offset = gui.beginScroll(UiId("shot_grid"), gallery,
                                             static_cast<float>(rows) * (cellHeight + 34.f));

        for (size_t i = 0; i < shots.size(); ++i) {
            const int column = static_cast<int>(i) % kGalleryColumns;
            const int row = static_cast<int>(i) / kGalleryColumns;

            const float x = gallery.left + static_cast<float>(column) * (cellWidth + 12.f);
            const float y = gallery.top + offset + static_cast<float>(row) * (cellHeight + 34.f);

            const Rect cell{x, y, x + cellWidth, y + cellHeight};
            if (cell.bottom < gallery.top - 40.f || cell.top > gallery.bottom + 40.f) continue;

            const UiId id("shot", static_cast<int>(i));
            const float hover = gui.animate(id, cell.contains(gui.mouse()));

            renderer.fillRounded(cell, active.surface.fade(0.6f), active.radius);

            if (ID2D1Bitmap1* bitmap = renderer.image(shots[i].path)) {
                renderer.drawImageRounded(bitmap, cell.inflated(-2.f), active.radius,
                                          0.85f + hover * 0.15f);
            } else {
                gui.text("no preview", cell, active.textMuted, 11.f, FontWeight::Regular,
                         TextAlign::Center);
            }

            renderer.strokeRounded(cell, active.border.fade(0.4f + hover * 0.6f), active.radius,
                                   active.borderWidth);

            gui.text(shots[i].server + "  ·  " + shots[i].day,
                     Rect{cell.left + 2.f, cell.bottom + 4.f, cell.right, cell.bottom + 24.f},
                     active.textMuted, 11.f, FontWeight::Regular);

            if (cell.contains(gui.mouse()) && gui.clicked()) {
                screenshot::revealInExplorer(shots[i].path);
            }
        }

        gui.endScroll();
    }

    const Rect side{rect.right - 230.f, rect.top + 70.f, rect.right - 20.f, rect.bottom - 16.f};
    gui.sectionHeader("Markers", Rect{side.left, side.top, side.right, side.top + 20.f});

    if (markers.empty()) {
        gui.text("Drop a marker in game to find a moment in a recording.",
                 Rect{side.left, side.top + 28.f, side.right, side.top + 90.f}, active.textMuted,
                 11.5f, FontWeight::Regular);
        return;
    }

    float y = side.top + 28.f;
    for (size_t i = 0; i < markers.size(); ++i) {
        const Rect row{side.left, y, side.right, y + 34.f};
        y += 38.f;
        if (row.bottom > side.bottom - 44.f) break;

        renderer.fillRounded(row, active.surface.fade(0.45f), active.radius);
        gui.text(strings::formatDuration(markers[i].sessionSeconds),
                 Rect{row.left + 10.f, row.top, row.left + 90.f, row.bottom}, active.liveAccent(),
                 12.f, FontWeight::SemiBold);
        gui.text(markers[i].server.empty() ? "Solo"
                                           : Privacy::get().maskAddress(markers[i].server),
                 Rect{row.left + 92.f, row.top, row.right - 8.f, row.bottom}, active.textMuted,
                 11.f, FontWeight::Regular);
    }

    if (gui.button(UiId("clear_markers"),
                   Rect{side.left, side.bottom - 38.f, side.right, side.bottom - 8.f},
                   "Clear the markers")) {
        Clips::get().clear();
    }
}

void ClickGui::drawFooter(const Rect& rect) {
    Ui& gui = ui();
    Renderer& renderer = gui.renderer();
    const auto& active = theme();

    renderer.fillRoundedCorners(rect, active.backgroundDeep.fade(0.4f), 0.f, 0.f,
                                active.panelRadius, active.panelRadius);
    renderer.line({rect.left, rect.top}, {rect.right, rect.top}, active.border.fade(0.7f), 1.f);

    const Rect status{rect.left + 20.f, rect.top, rect.right - 112.f, rect.bottom};
    if (modules().safeMode()) {
        gui.text("Safe mode, after the client crashed twice", status, active.warning, 12.f);
    } else if (config().simpleMode) {
        gui.text(std::format("{}   ·   {}", tr("Profile"), profiles().current().name),
                 status, active.textMuted, 12.f);
    } else {
        const auto count = std::ranges::count_if(modules().all(), [](const auto& module) {
            return module->enabled() && !module->isInterfaceModule();
        });
        gui.text(std::format("Velyx {}   ·   {} {}   ·   {}", version::kString, count,
                             tr("active modules"), profiles().current().name),
                 status, active.textMuted, 12.f, FontWeight::Regular);
    }

    gui.text(std::format("{} FPS", static_cast<int>(Velyx::get().fps())),
             Rect{rect.right - 180.f, rect.top, rect.right - 20.f, rect.bottom},
             active.liveAccent(), 11.5f, FontWeight::SemiBold, TextAlign::Right);
}

}
