#include "ClickGui.hpp"

#include <windows.h>

#include <algorithm>
#include <array>
#include <filesystem>
#include <format>
#include <span>

#include <velyx/Version.hpp>

#include "core/Lang.hpp"
#include "core/Strings.hpp"
#include "dll/Velyx.hpp"
#include "dll/config/ClientConfig.hpp"
#include "dll/config/ProfileManager.hpp"
#include "dll/hook/hooks/WindowHook.hpp"
#include "dll/module/ModuleManager.hpp"
#include "dll/ui/Theme.hpp"
#include "dll/ui/Ui.hpp"

namespace velyx {
namespace {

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
    Icon icon;
    bool simple;
    const char* hint;
};

// The HUD editor is a screen of its own, listed here because that is where people
// look for it.
constexpr int kHudEditorRow = -1;
constexpr PageItem kPages[] = {
    {"Modules", 0, Icon::Modules, true, ""},
    {"HUD editor", kHudEditorRow, Icon::Hud, true, ""},
    {"Themes", 1, Icon::Theme, true, "The look of the menu, shared by all your profiles."},
    {"Profiles", 2, Icon::Profile, false, "One set of modules for each way you play."},
    {"Screenshots", 6, Icon::Camera, false, "Filed by server and by date."},
    {"History", 5, Icon::History, false, "Your playtime and your matches, kept on this computer."},
    {"Keybinds", 3, Icon::Keyboard, false, "Every keybind in the client, in one place."},
    {"Diagnostics", 4, Icon::Diagnostics, true, "What works on your version of the game."},
};

// ModuleCategory order is shared with the Rust filter table.
static_assert(static_cast<int>(ModuleCategory::Movement) == 0 &&
              static_cast<int>(ModuleCategory::Combat) == 1 &&
              static_cast<int>(ModuleCategory::Hud) == 2 &&
              static_cast<int>(ModuleCategory::Render) == 3 &&
              static_cast<int>(ModuleCategory::Utility) == 4 &&
              static_cast<int>(ModuleCategory::Misc) == 5 &&
              static_cast<int>(ModuleCategory::Client) == 6 &&
              static_cast<int>(ModuleCategory::Script) == 7);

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

    ui().focusText({});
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
        if (!ui().dismissPopup()) modules().requestEnabled(this, false);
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

    const auto& all = modules().all();
    const bool simple = config().simpleMode;
    bool dirty = !lastQuery_.empty() || simple != lastSimple_ || nav_.filter != lastFilter_;
    if (catalog_.size() != all.size()) {
        // Registered modules own immutable names. Do this work once, then
        // only check the flags that affect ordering on the current tab.
        catalog_.clear();
        catalog_.reserve(all.size());
        for (const auto& module : all) {
            const auto* quick = essentialFor(*module);
            const auto rank = quick ? static_cast<uint32_t>(quick - kEssentials + 1) : 0u;
            catalog_.push_back({module->name().c_str(), static_cast<uint32_t>(module->category()),
                                rank, 0u, 0u});
        }
        indices_.resize(all.size());
        dirty = true;
    }
    if (nav_.filter == Filter::Favourites || (!simple && nav_.filter == Filter::All)) {
        for (size_t i = 0; i < all.size(); ++i) {
            auto& row = catalog_[i];
            const uint32_t enabled = all[i]->enabled();
            const uint32_t favourite = all[i]->favourite();
            if (row.enabled != enabled || row.favourite != favourite) dirty = true;
            row.enabled = enabled;
            row.favourite = favourite;
        }
    }
    if (!dirty) return visible_;
    lastSimple_ = simple;
    lastFilter_ = nav_.filter;
    lastQuery_.clear();
    const auto count = interface_core::velyx_visible_modules(
        catalog_.data(), catalog_.size(), static_cast<uint32_t>(nav_.filter), simple, indices_.data());
    visible_.clear();
    for (size_t i = 0; i < count; ++i) visible_.push_back(all[indices_[i]].get());
    return visible_;
}

void ClickGui::navigate(Action action, uint32_t value) {
    if (interface_core::velyx_navigate(&nav_, action, value, config().simpleMode)) search_.clear();
    ui().focusText({});
}

void ClickGui::openSettings(Module& module) {
    selected_ = &module;
    navigate(Action::Details);
}

void ClickGui::setSimpleMode(bool simple) {
    if (simple == config().simpleMode) return;
    config().simpleMode = simple;
    config().save();
    navigate(Action::SetMode);
}

void ClickGui::onRender(RenderTopEvent& event) {
    if (Velyx::get().hideClientUi()) return;
    Renderer& renderer = *event.renderer;
    const auto& active = theme();

    if (searchRequested_.exchange(false, std::memory_order_acq_rel)) {
        navigate(Action::Search);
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
        // A pale veil would hide the game rather than dim it.
        const Color veil = active.isLight() ? Color::rgb8(29, 24, 58) : active.backgroundDeep;
        renderer.fillRect(Rect::fromSize(0.f, 0.f, event.screenSize.x, event.screenSize.y),
                          veil.withAlpha(amount));
    }

    interface_core::Layout layout{};
    interface_core::velyx_menu_layout(event.screenSize.x, event.screenSize.y, open_.rise, &layout);
    window_ = layout.window;

    if (open_.scale != 1.f) renderer.pushScale({open_.scale, open_.scale}, window_.center());
    renderer.pushOpacity(appear);

    if (settings.value<bool>("blurBackground", true) && active.blur) {
        renderer.blurBehind(window_, active.blurSigma * 1.6f, active.panelRadius);
    }
    gui.panel(window_, active.panelRadius, false);

    drawSidebar(layout.sidebar);
    const bool banner = nav_.page == Page::Modules && !nav_.details &&
                        layout.banner.height() > 0.f;
    drawHeader(layout.header, banner ? layout.banner : Rect{});
    Rect content = layout.content;
    if (banner) content.top = layout.banner.bottom + 6.f;

    switch (nav_.page) {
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
            if (nav_.details && selected_) {
                drawSettings(content);
            } else {
                const float gridTop = drawCategoryBar(content);
                drawModuleGrid(Rect{content.left, gridTop, content.right, content.bottom});
            }
            break;
    }

    renderer.popOpacity();
    if (open_.scale != 1.f) renderer.popTransform();

    gui.endFrame();
}

// The title of the page, or the landscape of the launcher's home page above the
// module list, with the profile and the way out always in the same corner.
void ClickGui::drawHeader(const Rect& rect, const Rect& banner) {
    Ui& gui = ui();
    Renderer& renderer = gui.renderer();
    const auto& active = theme();
    const bool scenic = banner.height() > 0.f;
    const float middle = rect.top + (scenic ? 46.f : rect.height() * 0.5f);

    const Rect close{rect.right - 64.f, middle - 17.f, rect.right - 30.f, middle + 17.f};
    const bool choosable = rect.width() > 430.f * active.fontScale;
    const Rect profile{close.left - (scenic ? 146.f : 178.f), middle - 17.f, close.left - 10.f, middle + 17.f};

    if (scenic) {
        renderer.menuScene(banner, !active.isLight(), active.panelRadius);
        const Rect text{banner.left + 26.f, banner.top, profile.left - 20.f, banner.bottom};
        gui.text("Minecraft Bedrock", Rect{text.left, text.top + 14.f, text.right, text.top + 34.f},
                 active.liveAccent(), 13.5f);
        gui.text("Make the game yours",
                 Rect{text.left - 1.f, text.top + 34.f, text.right, text.top + 70.f}, active.text,
                 27.f);
        drawStatusLine(Rect{text.left, text.top + 74.f, text.right, text.top + 94.f}, active.text);
        renderer.fillRounded(close, active.surface.withAlpha(0.92f), active.radius);
    } else {
        const float right = (choosable ? profile.left : close.left) - 14.f;
        Rect text{rect.left + 22.f, rect.top, right, rect.bottom};
        const auto item = std::ranges::find(kPages, static_cast<int>(nav_.page), &PageItem::page);
        const bool details = nav_.page == Page::Modules && nav_.details && selected_;
        if (details) {
            const Rect back{text.left - 4.f, middle - 16.f, text.left + 28.f, middle + 16.f};
            if (gui.iconButton(UiId("settings_back"), back, Icon::Back, active.text)) {
                navigate(Action::Back);
            }
            text.left += 38.f;
        }
        const std::string_view title = details ? std::string_view(selected_->name()) : item->label;
        const std::string_view hint = details ? moduleHint(*selected_) : item->hint;
        const bool twoLines = rect.height() >= 60.f && (!hint.empty() || nav_.page == Page::Modules);
        gui.text(title, twoLines ? Rect{text.left, middle - 21.f, text.right, middle + 5.f} : text,
                 active.text, 21.f);
        if (const Rect line{text.left, middle + 5.f, text.right, middle + 24.f}; twoLines) {
            if (hint.empty()) drawStatusLine(line, active.textMuted);
            else gui.text(hint, line, active.textMuted, 12.5f, FontWeight::Medium);
        }
    }

    if (choosable) {
        std::string chosen = profiles().current().name;
        if (gui.dropdown(UiId("profile_pick"), profile, chosen, profiles().names(), false) &&
            profiles().switchTo(chosen)) {
            config().activeProfile = chosen;
            config().save();
        }
    }

    // The way back to the game for anyone who would rather not remember which key it
    // was bound to.
    if (gui.closeButton(UiId("close"), close)) setEnabled(false);
}

void ClickGui::drawStatusLine(const Rect& rect, const Color& color) {
    if (modules().safeMode()) {
        ui().text("Safe mode, after the client crashed twice", rect, theme().warning, 13.f);
        return;
    }
    const auto count = std::ranges::count_if(modules().all(), [](const auto& module) {
        return module->enabled() && !module->isInterfaceModule();
    });
    std::string line = std::format("{} {}", count, tr(count == 1 ? "active module" : "active modules"));
    if (keybind().bound()) {
        line += std::format("   ·   {} {}", describeKeybind(keybind()), tr("closes this menu"));
    }
    ui().text(line, rect, color, 13.f);
}

void ClickGui::drawSidebar(const Rect& rect) {
    Ui& gui = ui();
    Renderer& renderer = gui.renderer();
    const auto& active = theme();
    const bool simple = config().simpleMode;
    const bool narrow = rect.width() < 200.f;
    const bool tall = rect.height() >= 540.f;

    renderer.fillRoundedCorners(rect, active.surface, active.panelRadius, 0.f, 0.f,
                                active.panelRadius);
    renderer.line({rect.right, rect.top + 1.f}, {rect.right, rect.bottom - 1.f}, active.border, 1.f);

    const float edge = narrow ? 10.f : 16.f;
    const float logo = narrow ? 28.f : 36.f;
    const Rect mark{rect.left + edge + 2.f, rect.top + (tall ? 20.f : 12.f),
                    rect.left + edge + 2.f + logo, rect.top + (tall ? 20.f : 12.f) + logo};
    // Resolved once: the path never changes, and this runs every frame.
    static const std::filesystem::path markFile = Velyx::get().asset("icon.png");
    if (!renderer.drawLogo(markFile, mark, active.liveAccent())) {
        renderer.polyline({{mark.center().x - 8.f, mark.center().y - 8.f},
                           {mark.center().x, mark.center().y + 8.f},
                           {mark.center().x + 8.f, mark.center().y - 8.f}},
                          active.liveAccent(), 2.4f);
    }
    gui.text("Velyx", Rect{mark.right + 11.f, mark.top, rect.right - 6.f, mark.bottom}, active.text,
             narrow ? 19.f : 24.f);

    // From the bottom up: the mode, then what fits above it.
    static const std::vector<std::string> modes{"Simple", "Advanced"};
    const Rect selector{rect.left + edge, rect.bottom - 52.f, rect.right - edge, rect.bottom - 16.f};
    const int mode = gui.segmented(UiId("menu_mode"), selector, modes, simple ? 0 : 1);
    float floor = selector.top - 12.f;
    if (tall) {
        gui.text("Interface mode", Rect{selector.left, selector.top - 24.f, selector.right,
                                        selector.top - 5.f},
                 active.textMuted, 12.f);
        const float rule = selector.top - 33.f;
        renderer.line({selector.left, rule}, {selector.right, rule}, active.border, 1.f);

        bool dark = !active.isLight();
        const Rect row{selector.left, rule - 38.f, selector.right, rule - 8.f};
        gui.text("Dark mode", Rect{row.left + Ui::kSwitchWidth + 10.f, row.top, row.right, row.bottom},
                 active.text, 14.f);
        if (gui.toggle(UiId("dark_mode"),
                       Rect{row.left, row.top, row.left + Ui::kSwitchWidth, row.bottom}, dark)) {
            const char* name = dark ? "Velyx" : "Velyx Light";
            ThemeManager::get().apply(name);
            config().chooseTheme(name);
        }

        const bool safe = modules().safeMode();
        const float y = row.top - 18.f;
        renderer.fillCircle({row.left + 5.f, y}, 4.f, safe ? active.warning : active.liveAccent());
        gui.text(safe ? std::string(tr("Safe mode"))
                      : std::format("{} FPS", static_cast<int>(Velyx::get().fps())),
                 Rect{row.left + 20.f, y - 12.f, row.right, y + 12.f},
                 safe ? active.warning : active.text, 14.f);
        floor = y - 22.f;
    }

    const float rowHeight = tall ? 41.f : 34.f;
    const float pitch = rowHeight + (tall ? 5.f : 2.f);
    const auto shown = std::ranges::count_if(kPages, [&](const PageItem& page) {
        return !simple || page.simple;
    });
    const Rect nav{rect.left, mark.bottom + (tall ? 22.f : 10.f), rect.right, floor};
    if (nav.height() > 0.f) {
        float y = nav.top + gui.beginScroll(UiId("sidebar", simple), nav,
                                            static_cast<float>(shown) * pitch);
        gui.pushModal(nav);
        for (const PageItem& item : kPages) {
            if (simple && !item.simple) continue;
            const Rect row{rect.left + edge, y, rect.right - edge, y + rowHeight};
            y += pitch;
            if (!row.intersects(nav)) continue;
            const bool current = static_cast<int>(nav_.page) == item.page;
            if (!gui.navRow(UiId("page_row", item.page), row, item.icon, item.label, current)) continue;
            if (item.page != kHudEditorRow) {
                navigate(Action::Page, static_cast<uint32_t>(item.page));
            } else {
                openHudEditor();
            }
        }
        gui.popModal();
        gui.endScroll();
    }

    setSimpleMode(mode == 0);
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
    const float top = rect.top + 6.f;
    const Rect search{std::max(left, right - 250.f), top, right, top + 34.f};
    const UiId searchId("search");
    if (nav_.focusSearch) {
        nav_.focusSearch = false;
        gui.focusText(searchId);
    }
    gui.textField(searchId, search, search_,
                  simple ? "Search all modules" : "Search a module or a setting", 48);
    if (search_.empty()) {
        drawIcon(gui.renderer(), Icon::Search, {search.right - 18.f, search.center().y},
                 active.textMuted, 0.85f);
    }

    FontSpec spec;
    spec.family = active.fontFamily;
    spec.size = 13.f * active.fontScale;
    spec.weight = FontWeight::SemiBold;
    spec.letterSpacing = active.letterSpacing;
    float x = left;
    float y = top + 1.f;
    float end = search.left - 10.f;
    for (const FilterItem& item : filters) {
        const float label = gui.renderer().measure(tr(item.label), spec).x;
        const float width = std::min(right - left, label + (simple ? 28.f : 17.f));
        if (x + width > end) {
            x = left;
            y += 36.f;
            end = right;
        }
        const Rect chip{x, y, x + width, y + 32.f};
        x += width + 2.f;
        if (gui.chip(UiId("filter", item.filter), chip, item.label,
                     search_.empty() && static_cast<int>(nav_.filter) == item.filter)) {
            navigate(Action::Filter, static_cast<uint32_t>(item.filter));
        }
    }
    return y + 44.f;
}

void ClickGui::drawModuleGrid(const Rect& rect) {
    Ui& gui = ui();
    const auto& active = theme();

    const auto& list = visibleModules();
    const bool simple = config().simpleMode;

    if (list.empty()) {
        const char* message = nav_.filter == Filter::Favourites
                                 ? "Open a module and select the star to add it here."
                                 : "Nothing in this category.";
        gui.text(search_.empty() ? message : "No results.", rect, active.textDim, 13.f,
                 FontWeight::Regular, TextAlign::Center);
        return;
    }

    const Rect view{rect.left + 20.f, rect.top, rect.right - 12.f, rect.bottom - 8.f};
    if (view.height() <= 0.f) return;
    interface_core::Grid cells{};
    const auto count = static_cast<uint32_t>(list.size());
    interface_core::velyx_menu_grid(view.width(), active.fontScale, simple, count, &cells);
    const UiId grid(simple ? "simple_grid" : "module_grid",
                    search_.empty() ? static_cast<int>(nav_.filter) : -1);
    const float offset = gui.beginScroll(grid, view, cells.content);
    gui.pushModal(view);

    interface_core::Range range{};
    interface_core::velyx_grid_range(&cells, offset, view.height(), count, &range);
    for (uint32_t i = range.start; i < range.end; ++i) {
        Module* module = list[i];
        const float x = view.left + static_cast<float>(i % cells.columns) * cells.pitchX;
        const float y = view.top + offset + static_cast<float>(i / cells.columns) * cells.pitchY;
        const Rect card = Rect::fromSize(x, y, cells.width, cells.height);
        if (!card.intersects(view)) continue;

        const int index = static_cast<int>(strings::hash32(module->id()));
        const UiId id("card", index);
        const Rect label{card.left, card.top, card.right - 92.f, card.bottom};
        const bool pressed = gui.hoverAndClick(id, label);
        const bool inside = view.contains(gui.mouse()) && card.contains(gui.mouse());
        gui.card(card, gui.animate(id, inside));

        const float scale = std::max(1.f, active.fontScale);
        const Rect text{card.left + 16.f, card.top + 11.f * scale, card.right - 98.f, card.bottom - 6.f};
        gui.text(module->name(), Rect{text.left, text.top, text.right, text.top + 20.f * scale},
                 active.text, 14.5f, FontWeight::SemiBold);

        // A module that cannot act says so where it is switched on, rather than
        // letting the switch look like it did something.
        const std::string blocked = module->inertReason();
        const auto* quick = simple ? essentialFor(*module) : nullptr;
        const Rect line{text.left, text.top + 22.f * scale, text.right, text.bottom};
        if (!blocked.empty()) {
            gui.paragraph(blocked, line, active.warning, 12.f, FontWeight::Medium);
        } else {
            gui.paragraph(quick ? quick->hint : std::string_view(module->description()), line,
                          active.textMuted, 12.f, FontWeight::Medium);
        }

        const Rect options{card.right - 92.f, card.center().y - 16.f, card.right - 62.f,
                           card.center().y + 16.f};
        if (gui.iconButton(UiId("gear", index), options, Icon::Sliders, active.textMuted, 0.85f) ||
            pressed) {
            openSettings(*module);
        }

        bool enabled = module->enabled();
        if (gui.toggle(UiId("card_toggle", index),
                       Rect{card.right - 14.f - Ui::kSwitchWidth, card.center().y - 16.f,
                            card.right - 14.f, card.center().y + 16.f}, enabled)) {
            module->setEnabled(enabled);
        }
    }
    gui.popModal();
    gui.endScroll();
}

float ClickGui::settingHeight(const Setting& setting) {
    switch (setting.type) {
        case SettingType::Header:   return 36.f;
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
    const UiId id("setting", static_cast<int>(static_cast<uint32_t>(index) * 977u + strings::hash32(setting.id)));

    switch (setting.type) {
        case SettingType::Header:
            gui.sectionHeader(setting.label, Rect{row.left + 10.f, row.top + 2.f, row.right, row.bottom});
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
            if (gui.dropdown(id, Rect{std::max(row.left + 160.f, row.right - 270.f), row.center().y - 15.f, row.right - 10.f,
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
            if (gui.button(id, Rect{row.right - 190.f, row.center().y - 16.f, row.right - 10.f,
                                    row.center().y + 16.f}, "Open the HUD editor")) {
                openHudEditor();
            }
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

void ClickGui::openHudEditor() {
    Module* editor = modules().find("hud_editor");
    if (!editor) return;
    modules().requestEnabled(editor, true);
    modules().requestEnabled(this, false);
}

std::string_view ClickGui::moduleHint(const Module& module) const {
    const auto* quick = config().simpleMode ? essentialFor(module) : nullptr;
    return quick ? quick->hint : std::string_view(module.description());
}

// One card per section, as on the launcher's settings page.
void ClickGui::drawSettings(const Rect& rect) {
    Ui& gui = ui();
    const auto& active = theme();
    Module& module = *selected_;
    const bool simple = config().simpleMode;
    const Essential* quick = simple ? essentialFor(module) : nullptr;

    const Rect bar{rect.left + 20.f, rect.top + 2.f, rect.right - 20.f, rect.top + 54.f};
    gui.card(bar);
    bool enabled = module.enabled();
    if (gui.toggle(UiId("selected_toggle"),
                   Rect{bar.left + 16.f, bar.top + 8.f, bar.left + 16.f + Ui::kSwitchWidth,
                        bar.bottom - 8.f},
                   enabled)) {
        module.setEnabled(enabled);
    }

    const Rect star{bar.right - 46.f, bar.center().y - 17.f, bar.right - 12.f, bar.center().y + 17.f};
    if (gui.iconButton(UiId("settings_fav"), star,
                       module.favourite() ? Icon::StarFilled : Icon::Star,
                       module.favourite() ? active.liveAccent() : active.textMuted)) {
        module.setFavourite(!module.favourite());
    }

    float right = star.left - 10.f;
    if (!simple && bar.width() > 420.f) {
        const Rect keys{right - 140.f, bar.center().y - 16.f, right, bar.center().y + 16.f};
        Keybind bind = module.keybind();
        if (gui.keybindField(UiId("module_keybind"), keys, bind)) module.keybind() = bind;
        right = keys.left - 14.f;
    }

    // Why it cannot act yet comes first, then what it is allowed to read.
    std::string state = module.inertReason();
    Color colour = active.warning;
    if (state.empty() && module.permissions().any()) {
        auto labels = module.permissions().describe();
        for (auto& label : labels) label = tr(label);
        state = std::string(tr("Access: ")) + strings::join(labels, " · ");
        colour = active.textMuted;
    }
    const Rect label{bar.left + 28.f + Ui::kSwitchWidth, bar.top, right, bar.bottom};
    if (state.empty()) {
        gui.text(enabled ? "On" : "Off", label, active.text, 14.f);
    } else {
        gui.text(state, label, colour, 12.5f);
    }

    const Rect view{rect.left + 20.f, bar.bottom + 12.f, rect.right - 12.f, rect.bottom - 8.f};
    if (view.height() <= 0.f) return;

    struct Row {
        Setting* setting;
        int index;
    };
    std::vector<Row> rows;
    if (simple && quick) {
        for (const auto id : quick->controls) {
            if (id.empty()) continue;
            if (auto* setting = module.settings.find(id); setting && setting->visible()) {
                rows.push_back({setting, static_cast<int>(rows.size())});
            }
        }
    } else {
        int index = -1;
        for (Setting& setting : module.settings.list()) {
            ++index;
            if (!setting.visible()) continue;
            if (simple) {
                // Favourites and global search can also reach the rest of the catalogue.
                if (setting.type != SettingType::Toggle && setting.type != SettingType::Slider &&
                    setting.type != SettingType::IntSlider) continue;
                if (setting.advanced || rows.size() == 4) continue;
            } else if (setting.advanced && !nav_.advanced) {
                continue;
            }
            rows.push_back({&setting, index});
        }
        // A heading whose settings are all hidden has nothing to introduce.
        for (size_t i = rows.size(); i-- > 0;) {
            if (rows[i].setting->type == SettingType::Header &&
                (i + 1 == rows.size() || rows[i + 1].setting->type == SettingType::Header)) {
                rows.erase(rows.begin() + static_cast<std::ptrdiff_t>(i));
            }
        }
    }

    constexpr float kGap = 12.f;
    constexpr float kInset = 7.f;
    float content = 44.f;
    for (size_t i = 0; i < rows.size(); ++i) {
        const bool opens = i == 0 || rows[i].setting->type == SettingType::Header;
        content += settingHeight(*rows[i].setting) + (opens ? kGap + kInset * 2.f : 0.f);
    }

    const UiId scroll(simple ? "quick_settings" : "settings_scroll",
                      static_cast<int>(strings::hash32(module.id())));
    float y = view.top + gui.beginScroll(scroll, view, content);
    gui.pushModal(view);

    for (size_t i = 0; i < rows.size();) {
        size_t end = i + 1;
        float height = settingHeight(*rows[i].setting);
        while (end < rows.size() && rows[end].setting->type != SettingType::Header) {
            height += settingHeight(*rows[end++].setting);
        }
        const Rect section{view.left, y, view.right - 8.f, y + height + kInset * 2.f};
        if (section.intersects(view)) gui.card(section);
        float rowTop = section.top + kInset;
        for (; i < end; ++i) {
            Setting& setting = *rows[i].setting;
            const float size = settingHeight(setting);
            // Keep focused editors and floating controls responsive outside the viewport.
            if ((rowTop < view.bottom && rowTop + size > view.top) ||
                setting.type == SettingType::Text || setting.type == SettingType::Keybind) {
                drawSetting({section.left + 6.f, rowTop, section.right - 6.f, rowTop + size}, module,
                            setting, rows[i].index);
            }
            rowTop += size;
        }
        y = section.bottom + kGap;
    }

    if (simple) {
        if (gui.button(UiId("full_settings"), {view.left, y, view.left + 200.f, y + 34.f},
                       "All settings")) {
            setSimpleMode(false);
            navigate(Action::Advanced, 1);
        }
    } else {
        const bool hasAdvanced = std::ranges::any_of(module.settings.list(), &Setting::advanced);
        if (hasAdvanced &&
            gui.button(UiId("advanced"), {view.left, y, view.left + 230.f, y + 34.f},
                       nav_.advanced ? "Hide the advanced options" : "Advanced options")) {
            navigate(Action::Advanced, !nav_.advanced);
        }
        if (gui.button(UiId("reset"), {view.right - 158.f, y, view.right - 8.f, y + 34.f}, "Reset")) {
            module.settings.resetAll();
        }
    }
    gui.popModal();
    gui.endScroll();
}

}
