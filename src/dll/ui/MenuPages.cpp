// The pages of the menu other than the module list. Every one of them is made of the
// same cards on the same margins, under a title drawn by ClickGui::drawHeader.
#include "ClickGui.hpp"

#include <algorithm>
#include <array>
#include <format>

#include <velyx/Version.hpp>

#include "core/Lang.hpp"
#include "core/Paths.hpp"
#include "core/Strings.hpp"
#include "dll/config/ClientConfig.hpp"
#include "dll/config/ProfileManager.hpp"
#include "dll/feature/Clipboard.hpp"
#include "dll/feature/Clips.hpp"
#include "dll/feature/CrashReporter.hpp"
#include "dll/feature/Playtime.hpp"
#include "dll/feature/Screenshot.hpp"
#include "dll/feature/Services.hpp"
#include "dll/feature/Updates.hpp"
#include "dll/hook/HookManager.hpp"
#include "dll/memory/Signatures.hpp"
#include "dll/module/ModuleManager.hpp"
#include "dll/ui/ModuleVerification.hpp"
#include "dll/ui/Notifications.hpp"
#include "dll/ui/Theme.hpp"
#include "dll/ui/Ui.hpp"

namespace velyx {
namespace {

constexpr float kGap = 12.f;

// The scroll bar has its own lane, so cards keep the same right edge on every page.
Rect pageArea(const Rect& rect) {
    return {rect.left + 20.f, rect.top + 2.f, rect.right - 12.f, rect.bottom - 8.f};
}

void themePreview(const Rect& card, const Theme& entry, bool current, float hover) {
    Ui& gui = ui();
    Renderer& renderer = gui.renderer();
    const auto& active = theme();
    const float radius = active.cardRadius();
    renderer.fillRounded(card, entry.background, radius);

    // A menu in miniature: its sidebar, two rows and a switch.
    const Rect side{card.left, card.top, card.left + 34.f, card.bottom - 34.f};
    renderer.fillRoundedCorners(side, entry.surface, radius, 0.f, 0.f, 0.f);
    renderer.fillCircle({side.left + 12.f, side.top + 12.f}, 3.5f, entry.accent);
    renderer.fillRounded(Rect{side.left + 6.f, side.top + 22.f, side.right - 6.f, side.top + 29.f},
                         entry.selection(), 3.f);
    renderer.fillRounded(Rect{side.left + 6.f, side.top + 34.f, side.right - 6.f, side.top + 38.f},
                         entry.border, 2.f);
    for (int i = 0; i < 2; ++i) {
        const float y = card.top + 10.f + static_cast<float>(i) * 27.f;
        const Rect row{side.right + 8.f, y, card.right - 10.f, y + 21.f};
        renderer.fillRounded(row, entry.surface, 6.f);
        renderer.fillRounded(Rect{row.left + 7.f, y + 8.f, row.left + 7.f + row.width() * 0.4f, y + 13.f},
                             entry.textMuted.fade(0.7f), 2.5f);
        const Rect pill{row.right - 23.f, y + 6.f, row.right - 7.f, y + 15.f};
        renderer.fillRounded(pill, i == 0 ? entry.accent : entry.textMuted, 4.5f);
        renderer.fillCircle({i == 0 ? pill.right - 4.5f : pill.left + 4.5f, pill.center().y}, 3.f,
                            i == 0 ? entry.accent.readableForeground() : entry.surface);
    }
    gui.text(entry.name, Rect{card.left + 14.f, card.bottom - 32.f, card.right - 12.f, card.bottom - 4.f},
             entry.text, 13.5f, FontWeight::SemiBold);
    renderer.strokeRounded(card, current ? active.liveAccent()
                                         : lerp(entry.border, active.liveAccent(), hover * 0.6f),
                           radius, current ? 2.f : 1.f);
}

}

void ClickGui::drawThemesPage(const Rect& rect) {
    Ui& gui = ui();
    ThemeManager& manager = ThemeManager::get();
    const bool simple = config().simpleMode;
    const auto& all = manager.all();

    const bool actionsShown = !simple;
    const Rect view{rect.left + 20.f, rect.top + 2.f, rect.right - 12.f,
                    rect.bottom - (actionsShown ? 58.f : 8.f)};
    if (view.height() <= 0.f) return;

    const float width = view.width() - 8.f;
    const auto columns = static_cast<size_t>(std::max(1.f, (width + kGap) / 206.f));
    const float cell = (width + kGap) / static_cast<float>(columns);
    constexpr float kCard = 106.f;
    const auto rows = static_cast<float>((all.size() + columns - 1) / columns);
    constexpr float kFollow = 58.f;
    constexpr float kColours = 5.f * 40.f + 38.f + 12.f;
    constexpr float kShape = 3.f * 54.f + 2.f * 52.f + 38.f + 12.f;
    const float content = kFollow + kGap + rows * (kCard + kGap) +
                          (simple ? 0.f : kColours + kShape + kGap * 2.f);

    float y = view.top + gui.beginScroll(UiId("themes", simple), view, content);
    gui.pushModal(view);
    const float right = view.left + width;

    bool follow = config().followLauncher && config().theme == "Velyx";
    const Rect match{view.left, y, right, y + kFollow};
    gui.card(match);
    if (gui.toggleRow(UiId("t_follow"), match.inflated(-4.f), "Match the launcher",
                      "Light or dark, as chosen in the Velyx window.", follow)) {
        if (follow) {
            config().matchLauncher();
            manager.apply(config().wantedTheme());
        } else {
            config().chooseTheme(manager.current().name);
        }
    }
    y = match.bottom + kGap;

    std::string choice;
    for (size_t i = 0; i < all.size(); ++i) {
        const Rect card = Rect::fromSize(view.left + static_cast<float>(i % columns) * cell,
                                         y + static_cast<float>(i / columns) * (kCard + kGap),
                                         cell - kGap, kCard);
        if (!view.intersects(card)) continue;
        const UiId id("theme_card", static_cast<int>(i));
        if (gui.hoverAndClick(id, card)) choice = all[i].name;
        themePreview(card, all[i], all[i].name == manager.current().name,
                     gui.animate(id, gui.hovered(id)));
    }
    y += rows * (kCard + kGap);

    Theme draft = manager.current();
    bool changed = false;
    if (!simple) {
        const auto section = [&](std::string_view title, float height) {
            const Rect card{view.left, y, right, y + height};
            gui.card(card);
            gui.sectionHeader(title, Rect{card.left + 16.f, card.top + 6.f, card.right, card.top + 38.f});
            y = card.top + 38.f;
            return card;
        };
        const auto row = [&](float height) {
            const Rect result{view.left + 6.f, y, right - 6.f, y + height};
            y += height;
            return result;
        };

        const Rect colours = section("Colours", kColours);
        changed |= gui.colorRow(UiId("t_accent"), row(40.f), "Primary accent", {}, draft.accent);
        changed |= gui.colorRow(UiId("t_accent2"), row(40.f), "Secondary accent", {}, draft.accentDeep);
        changed |= gui.colorRow(UiId("t_bg"), row(40.f), "Background", {}, draft.background);
        changed |= gui.colorRow(UiId("t_surface"), row(40.f), "Surface", {}, draft.surface);
        changed |= gui.colorRow(UiId("t_text"), row(40.f), "Text", {}, draft.text);
        // The colour behind a selection belongs to the accent it was drawn for.
        if (!(draft.accent == manager.current().accent)) draft.selected = {0.f, 0.f, 0.f, 0.f};
        y = colours.bottom + kGap;

        section("Shape and motion", kShape);
        changed |= gui.sliderRow(UiId("t_radius"), row(54.f), "Panel corner radius", "",
                                 draft.panelRadius, 0.f, 32.f, " px");
        changed |= gui.sliderRow(UiId("t_scale"), row(54.f), "Text scale", "", draft.fontScale,
                                 0.7f, 1.6f, "x");
        changed |= gui.sliderRow(UiId("t_motion"), row(54.f), "Animation speed",
                                 "0 turns animation off entirely.", draft.animationSpeed, 0.f,
                                 2.f, "x");
        changed |= gui.toggleRow(UiId("t_blur"), row(52.f), "Background blur", "", draft.blur);
        changed |= gui.toggleRow(UiId("t_rgb"), row(52.f), "RGB accent",
                                 "Cycles the accent hue.", draft.rgbAccent);
    }
    gui.popModal();
    gui.endScroll();

    if (changed) manager.mutableCurrent() = draft;
    if (!choice.empty()) {
        manager.apply(choice);
        config().chooseTheme(choice);
    }
    if (!actionsShown) return;

    // The look of the interface travels on its own, without a profile: it is the same
    // whichever one is active.
    const float unit = (width - kGap * 3.f) / 4.f;
    const auto action = [&](int index) {
        const float x = view.left + static_cast<float>(index) * (unit + kGap);
        return Rect{x, view.bottom + 12.f, x + unit, view.bottom + 46.f};
    };
    if (gui.button(UiId("theme_save"), action(0), "Save as a new theme", true)) {
        Theme copy = manager.current();
        copy.name += " custom";
        if (manager.save(copy)) {
            config().chooseTheme(manager.current().name);
            Notifications::success("Theme saved", manager.current().name);
        }
    }
    if (gui.button(UiId("theme_copy"), action(1), "Copy the theme")) {
        if (clipboard::copy(manager.exportCode())) {
            Notifications::success("Theme copied",
                                   "Paste the code to share how the interface looks.");
        } else {
            Notifications::warning("Clipboard unavailable");
        }
    }
    if (gui.button(UiId("theme_paste"), action(2), "Paste a theme")) {
        std::string imported;
        if (manager.importCode(clipboard::read(), &imported)) {
            config().chooseTheme(imported);
            Notifications::success("Theme imported", imported);
        } else {
            Notifications::warning("No valid theme code on the clipboard");
        }
    }
    if (gui.button(UiId("theme_reload"), action(3), "Reload")) {
        manager.load();
        manager.apply(config().wantedTheme());
    }
}

void ClickGui::drawProfilesPage(const Rect& rect) {
    Ui& gui = ui();
    ProfileManager& manager = profiles();
    const auto& active = theme();
    const Rect area = pageArea(rect);
    if (area.height() <= 0.f) return;

    // Two columns when there is room, one above the other when there is not.
    const bool wide = area.width() >= 620.f;
    const float right = area.right - 8.f;
    const float listRight = wide ? area.left + (right - area.left) * 0.44f : right;
    const auto& all = manager.all();
    constexpr float kRow = 62.f;
    const float listHeight = static_cast<float>(all.size()) * (kRow + 8.f);
    const auto versions = manager.versions(manager.current().name);
    const size_t restorable = std::min<size_t>(versions.size(), 5);
    constexpr float kCreate = 94.f;
    constexpr float kShare = 136.f;
    const float kept = 100.f + static_cast<float>(restorable) * 36.f;
    const float sideHeight = kCreate + kShare + kept + kGap * 2.f;

    const float top = area.top + gui.beginScroll(
        UiId("profiles_page"), area, wide ? std::max(listHeight, sideHeight) : listHeight + sideHeight);
    gui.pushModal(area);

    std::string choice;
    for (size_t i = 0; i < all.size(); ++i) {
        const Profile& profile = all[i];
        const float y = top + static_cast<float>(i) * (kRow + 8.f);
        const Rect row{area.left, y, listRight, y + kRow};
        const UiId id("profile_card", static_cast<int>(i));
        const bool current = profile.name == manager.current().name;
        if (gui.hoverAndClick(id, row) && !current) choice = profile.name;
        gui.card(row, gui.animate(id, gui.hovered(id)));
        if (current) {
            gui.renderer().fillRounded(row, active.selection(), active.cardRadius());
            gui.renderer().strokeRounded(row, active.liveAccent(), active.cardRadius(), 1.5f);
        }
        gui.text(profile.name, Rect{row.left + 16.f, row.top + 9.f, row.right - 16.f, row.top + 31.f},
                 current ? active.liveAccent() : active.text, 14.5f, FontWeight::SemiBold);
        const std::string_view subtitle = !profile.description.empty() ? std::string_view(profile.description)
                                          : profile.isDefault ? "Default profile"
                                                              : "Manual profile";
        gui.text(subtitle, Rect{row.left + 16.f, row.top + 30.f, row.right - 16.f, row.bottom - 8.f},
                 active.textMuted, 12.f, FontWeight::Medium);
    }

    float y = wide ? top : top + listHeight;
    const auto section = [&](std::string_view title, float height) {
        const Rect card{wide ? listRight + kGap : area.left, y, right, y + height};
        y = card.bottom + kGap;
        gui.card(card);
        gui.sectionHeader(title, Rect{card.left + 16.f, card.top + 8.f, card.right - 16.f, card.top + 36.f});
        return Rect{card.left + 16.f, card.top + 44.f, card.right - 16.f, card.bottom - 14.f};
    };

    const Rect create = section("New profile", kCreate);
    gui.textField(UiId("new_profile_name"),
                  Rect{create.left, create.top, create.right - 108.f, create.top + 34.f},
                  newProfileName_, "Profile name", 32);
    if (gui.button(UiId("create_profile"),
                   Rect{create.right - 98.f, create.top, create.right, create.top + 34.f}, "Create",
                   true, !newProfileName_.empty())) {
        if (manager.create(newProfileName_)) newProfileName_.clear();
        else Notifications::warning("This name is already taken", newProfileName_);
    }

    const Rect share = section("Sharing", kShare);
    gui.textField(UiId("share_code"), Rect{share.left, share.top, share.right, share.top + 34.f},
                  profileCode_, "Paste a VELYX1:… code, or export the current profile", 4096);
    const float half = (share.width() - 10.f) * 0.5f;
    if (gui.button(UiId("copy_code"),
                   Rect{share.left, share.top + 44.f, share.left + half, share.top + 78.f},
                   "Copy my profile")) {
        profileCode_ = manager.exportCode();
        if (clipboard::copy(profileCode_)) {
            Notifications::success("Code copied", "Paste it to share your set-up.");
        } else {
            Notifications::warning("Clipboard unavailable", "The code stays in the field.");
        }
    }
    if (gui.button(UiId("import_code"),
                   Rect{share.right - half, share.top + 44.f, share.right, share.top + 78.f},
                   "Import the code", false, !profileCode_.empty())) {
        std::string imported;
        if (manager.importCode(profileCode_, &imported)) {
            profileCode_.clear();
            Notifications::success("Profile imported", imported);
        } else {
            Notifications::warning("This code is not a Velyx profile");
        }
    }

    const Rect history = section("Restore points", kept);
    float line = history.top;
    for (size_t i = 0; i < restorable; ++i) {
        const Rect row{history.left, line, history.right, line + 30.f};
        line += 36.f;
        gui.text(versions[i].id + "  ·  " + versions[i].label,
                 Rect{row.left, row.top, row.right - 110.f, row.bottom}, active.textMuted, 12.f,
                 FontWeight::Medium);
        if (gui.button(UiId("restore", static_cast<int>(i)),
                       Rect{row.right - 100.f, row.top, row.right, row.bottom}, "Restore")) {
            manager.restore(manager.current().name, versions[i].id);
        }
    }
    if (gui.button(UiId("snapshot"), Rect{history.left, line, history.left + half, line + 34.f},
                   "Create a restore point")) {
        manager.snapshot("manual");
        Notifications::success("Restore point created", manager.current().name);
    }
    if (gui.button(UiId("save_profile"), Rect{history.right - half, line, history.right, line + 34.f},
                   "Save the profile", true)) {
        manager.saveCurrent();
        Notifications::success("Profile saved", manager.current().name);
    }

    gui.popModal();
    gui.endScroll();

    if (!choice.empty() && manager.switchTo(choice)) {
        config().activeProfile = choice;
        config().save();
    }
}

void ClickGui::drawKeybindsPage(const Rect& rect) {
    Ui& gui = ui();
    const auto& active = theme();
    const Rect view = pageArea(rect);
    if (view.height() <= 0.f) return;

    std::vector<Module*> bindable;
    for (const auto& module : modules().all()) bindable.push_back(module.get());
    std::ranges::sort(bindable, [](const Module* a, const Module* b) {
        if (a->keybind().bound() != b->keybind().bound()) return a->keybind().bound();
        return a->name() < b->name();
    });

    constexpr float kRow = 42.f;
    const float height = static_cast<float>(bindable.size()) * kRow + 14.f;
    const Rect card = [&] {
        const float top = view.top + gui.beginScroll(UiId("keybinds"), view, height);
        return Rect{view.left, top, view.right - 8.f, top + height};
    }();
    gui.pushModal(view);
    gui.card(card);

    const bool wide = card.width() > 560.f;
    float y = card.top + 7.f;
    for (size_t i = 0; i < bindable.size(); ++i) {
        Module* module = bindable[i];
        const Rect row{card.left + 16.f, y, card.right - 12.f, y + kRow};
        y += kRow;
        if (!row.intersects(view)) continue;
        // Named after the module, so the field keeps its identity when a new key
        // moves the module up the list.
        const int index = static_cast<int>(strings::hash32(module->id()));

        Keybind bind = module->keybind();
        const Rect mode{row.right - 118.f, row.top + 5.f, row.right, row.bottom - 5.f};
        const Rect key{mode.left - 158.f, mode.top, mode.left - 8.f, mode.bottom};
        gui.text(module->name(), Rect{row.left, row.top, key.left - (wide ? 130.f : 10.f), row.bottom},
                 bind.bound() ? active.text : active.textMuted, 14.f);
        if (wide) {
            gui.text(categoryLabel(module->category()),
                     Rect{key.left - 120.f, row.top, key.left - 10.f, row.bottom}, active.textMuted,
                     12.f, FontWeight::Medium);
        }
        if (gui.keybindField(UiId("kb", index), key, bind)) module->keybind() = bind;

        std::string chosen = bind.mode == Keybind::Mode::Hold   ? "Hold"
                             : bind.mode == Keybind::Mode::Once ? "Press"
                                                                : "Toggle";
        if (gui.dropdown(UiId("kbmode", index), mode, chosen, {"Toggle", "Hold", "Press"})) {
            module->keybind().mode = chosen == "Hold"    ? Keybind::Mode::Hold
                                     : chosen == "Press" ? Keybind::Mode::Once
                                                         : Keybind::Mode::Toggle;
        }
    }
    gui.popModal();
    gui.endScroll();
}

void ClickGui::drawDiagnosticsPage(const Rect& rect) {
    Ui& gui = ui();
    Renderer& renderer = gui.renderer();
    const auto& active = theme();
    const Signatures& signatures = Signatures::get();

    static ModuleVerification tests;
    if (tests.open) {
        tests.draw(rect, signatures.gameVersion());
        return;
    }

    const Rect view = pageArea(rect);
    if (view.height() <= 0.f) return;
    const auto missing = signatures.missing();
    const auto signs = signatures.all();
    const auto crashed = crash::lastReport();
    const auto& update = updates::status();
    constexpr float kState = 72.f;
    constexpr float kUpdate = 78.f;
    constexpr float kCrash = 92.f;
    constexpr float kSign = 27.f;
    const float details = static_cast<float>(signs.size()) * kSign + 58.f;
    const float content = kState + kUpdate + details + kGap * 2.f + (crashed ? kCrash + kGap : 0.f);

    float y = view.top + gui.beginScroll(UiId("diagnostics"), view, content);
    gui.pushModal(view);
    const auto card = [&](float height) {
        const Rect result{view.left, y, view.right - 8.f, y + height};
        y = result.bottom + kGap;
        gui.card(result);
        return result;
    };

    // What a player wants to know: how much of the client works here. Waiting for a
    // world to load is not a fault, so it does not count as one.
    size_t total = 0, blocked = 0;
    for (const auto& module : modules().all()) {
        if (module->isInterfaceModule()) continue;
        ++total;
        const std::string reason = module->inertReason();
        blocked += !reason.empty() && reason != "Waiting for the game";
    }
    const size_t working = total - blocked;
    const Color state = missing.empty() && blocked == 0 ? active.success : active.warning;
    const Rect health = card(kState);
    renderer.fillCircle({health.left + 24.f, health.top + 26.f}, 5.f, state);
    gui.text(blocked == 0 ? std::string(tr("Every module works on this version of the game"))
                          : std::vformat(tr("{} modules out of {} work on this version of the game"),
                                         std::make_format_args(working, total)),
             Rect{health.left + 42.f, health.top + 12.f, health.right - 180.f, health.top + 40.f},
             active.text, 14.5f, FontWeight::SemiBold);
    gui.text(std::format("Minecraft {}  ·  Velyx {}  ·  {} hooks", signatures.gameVersion(),
                         version::kFull, HookManager::get().count()),
             Rect{health.left + 42.f, health.top + 38.f, health.right - 180.f, health.bottom - 10.f},
             active.textMuted, 12.5f, FontWeight::Medium);
    if (gui.button(UiId("tests_open"), {health.right - 166.f, health.center().y - 18.f,
                                        health.right - 16.f, health.center().y + 18.f},
                   "Test modules")) {
        tests.open = true;
    }

    const Rect news = card(kUpdate);
    const std::string headline =
        update.checking         ? std::string(tr("Checking for updates…"))
        : !update.checked       ? std::string(tr("Updates not checked"))
        : !update.error.empty() ? std::string(tr("Check failed"))
        : update.updateAvailable
            ? std::format("{} {}", tr("New version available:"), update.latest.tag)
            : std::string(tr("Velyx is up to date"));
    const float textRight = news.right - 260.f;
    gui.text(headline, Rect{news.left + 16.f, news.top + 14.f, textRight, news.top + 40.f},
             update.updateAvailable ? active.liveAccent() : active.text, 14.5f, FontWeight::SemiBold);
    gui.text(!update.error.empty()
                 ? update.error
                 : std::format("{} {}  ·  {} {}", tr("Installed version"), version::kFull,
                               tr("channel"), config().updateChannel),
             Rect{news.left + 16.f, news.top + 40.f, textRight, news.top + 62.f}, active.textMuted,
             12.5f, FontWeight::Medium);
    const float buttons = news.center().y;
    std::string channel = config().updateChannel;
    if (gui.dropdown(UiId("update_channel"),
                     Rect{news.right - 246.f, buttons - 17.f, news.right - 146.f, buttons + 17.f},
                     channel, {"stable", "beta", "nightly"})) {
        config().updateChannel = channel;
        config().save();
        updates::check(channel);
    }
    const Rect check{news.right - 136.f, buttons - 17.f, news.right - 16.f, buttons + 17.f};
    if (update.updateAvailable) {
        if (gui.button(UiId("update_open"), check, "What's new", true)) updates::openReleasePage();
    } else if (gui.button(UiId("update_check"), check, "Check", false, !update.checking)) {
        updates::check(config().updateChannel);
    }

    if (crashed) {
        const Rect fault = card(kCrash);
        gui.text(std::format("{} {} ({})", tr("Last crash:"), crashed->exception, crashed->when),
                 Rect{fault.left + 16.f, fault.top + 12.f, fault.right - 130.f, fault.top + 36.f},
                 active.danger, 14.f, FontWeight::SemiBold);
        const std::string origin =
            crashed->insideVelyx
                ? std::format("{} {}. {}", tr("Likely origin: the module"), crashed->suspect,
                              tr("Safe mode will switch it off after the next crash."))
                : std::string(tr("Origin outside Velyx: the game, the graphics driver or other injected software."));
        gui.paragraph(origin, Rect{fault.left + 16.f, fault.top + 38.f, fault.right - 130.f,
                                   fault.bottom - 8.f},
                      active.textMuted, 12.5f, FontWeight::Medium);
        if (gui.button(UiId("crash_open"), Rect{fault.right - 118.f, fault.top + 12.f,
                                                fault.right - 16.f, fault.top + 43.f}, "Open")) {
            screenshot::revealInExplorer(crashed->file);
        }
        if (gui.button(UiId("crash_clear"), Rect{fault.right - 118.f, fault.top + 49.f,
                                                 fault.right - 16.f, fault.top + 80.f}, "Clear")) {
            crash::clearReports();
        }
    }

    const Rect list = card(details);
    gui.sectionHeader("Signatures", Rect{list.left + 16.f, list.top + 8.f, list.right, list.top + 38.f});
    float row = list.top + 44.f;
    for (const SignatureResult& result : signs) {
        const Rect line{list.left + 16.f, row, list.right - 16.f, row + kSign};
        row += kSign;
        if (!line.intersects(view)) continue;
        const Color colour = result.resolved        ? active.success
                             : result.spec.required ? active.danger
                                                    : active.textMuted;
        renderer.fillCircle({line.left + 5.f, line.center().y}, 3.f, colour);
        gui.text(result.spec.name, Rect{line.left + 20.f, line.top, line.right - 220.f, line.bottom},
                 active.text, 12.5f, FontWeight::Medium);
        gui.text(result.spec.owner.empty() ? "—" : result.spec.owner,
                 Rect{line.right - 210.f, line.top, line.right - 100.f, line.bottom}, active.textMuted,
                 12.f, FontWeight::Medium);
        gui.text(result.resolved ? std::format("{:#x}", result.address) : std::string(tr("unresolved")),
                 Rect{line.right - 96.f, line.top, line.right, line.bottom}, colour, 11.5f,
                 FontWeight::Medium, TextAlign::Right);
    }

    gui.popModal();
    gui.endScroll();
}

void ClickGui::drawHistoryPage(const Rect& rect) {
    Ui& gui = ui();
    Renderer& renderer = gui.renderer();
    const auto& active = theme();
    const Playtime& tracker = Playtime::get();
    const Rect view = pageArea(rect);
    if (view.height() <= 0.f) return;

    const auto matches = Playtime::matches(120);
    constexpr float kTotal = 74.f;
    constexpr float kChart = 132.f;
    constexpr float kRow = 42.f;
    const float list = 58.f + (matches.empty() ? 60.f : static_cast<float>(matches.size()) * kRow);
    const float top = view.top + gui.beginScroll(UiId("history"), view,
                                                 kTotal + kChart + list + kGap * 2.f);
    gui.pushModal(view);
    const float right = view.right - 8.f;

    const std::array<std::pair<const char*, long long>, 3> totals{{
        {"Today", tracker.today()},
        {"Last 7 days", tracker.thisWeek()},
        {"Total", tracker.total()},
    }};
    const float cell = (right - view.left + kGap) / static_cast<float>(totals.size());
    for (size_t i = 0; i < totals.size(); ++i) {
        const Rect card = Rect::fromSize(view.left + static_cast<float>(i) * cell, top, cell - kGap, kTotal);
        gui.card(card);
        gui.text(totals[i].first, Rect{card.left + 16.f, card.top + 11.f, card.right - 12.f, card.top + 31.f},
                 active.textMuted, 12.5f);
        gui.text(strings::formatDuration(totals[i].second, false),
                 Rect{card.left + 16.f, card.top + 32.f, card.right - 12.f, card.bottom - 10.f},
                 active.text, 21.f);
    }

    const Rect chart{view.left, top + kTotal + kGap, right, top + kTotal + kGap + kChart};
    gui.card(chart);
    const auto days = tracker.lastDays(14);
    const auto peak = static_cast<float>(std::max<long long>(1, tracker.busiestDaySeconds()));
    const float slot = (chart.width() - 28.f) / static_cast<float>(std::max<size_t>(1, days.size()));
    for (size_t i = 0; i < days.size(); ++i) {
        const float x = chart.left + 14.f + static_cast<float>(i) * slot;
        const float height = (chart.height() - 46.f) * static_cast<float>(days[i].seconds) / peak;
        const Rect lane{x + 4.f, chart.top + 16.f, x + slot - 4.f, chart.bottom - 30.f};
        renderer.fillRounded(lane, active.border.fade(0.45f), 5.f);
        if (days[i].seconds > 0) {
            renderer.fillRounded(Rect{lane.left, lane.bottom - std::max(6.f, height), lane.right, lane.bottom},
                                 active.liveAccent(), 5.f);
        }
        gui.text(days[i].date.substr(8), Rect{x, chart.bottom - 27.f, x + slot, chart.bottom - 8.f},
                 active.textMuted, 11.f, FontWeight::Medium, TextAlign::Center);
    }

    const Rect board{view.left, chart.bottom + kGap, right, chart.bottom + kGap + list};
    gui.card(board);
    gui.sectionHeader("Matches", Rect{board.left + 16.f, board.top + 8.f, board.right, board.top + 40.f});
    if (matches.empty()) {
        gui.text("No matches recorded yet.", Rect{board.left, board.top + 40.f, board.right, board.bottom - 14.f},
                 active.textMuted, 13.5f, FontWeight::Medium, TextAlign::Center);
    }
    float y = board.top + 46.f;
    for (const MatchRecord& match : matches) {
        const Rect row{board.left + 16.f, y, board.right - 16.f, y + kRow};
        y += kRow;
        if (!row.intersects(view)) continue;
        renderer.line({row.left, row.top}, {row.right, row.top}, active.border, 1.f);

        const std::string server = match.server.empty() ? std::string(tr("Solo"))
                                                        : Privacy::get().maskAddress(match.server);
        const std::array<std::pair<std::string, float>, 4> cells{{
            {strings::formatDuration(match.seconds), 0.46f},
            {std::format("{} / {}", match.kills, match.deaths), 0.62f},
            {std::format("{} FPS", static_cast<int>(match.averageFps)), 0.76f},
            {std::format("{} {}", strings::formatThousands(static_cast<long long>(match.blocks)),
                         tr("blocks")), 0.88f},
        }};
        gui.text(server, Rect{row.left, row.top, row.left + row.width() * 0.44f, row.bottom}, active.text, 14.f);
        for (size_t i = 0; i < cells.size(); ++i) {
            const float left = row.left + row.width() * cells[i].second;
            const float end = i + 1 < cells.size() ? row.left + row.width() * cells[i + 1].second : row.right;
            gui.text(cells[i].first, Rect{left, row.top, end - 6.f, row.bottom}, active.textMuted, 12.5f,
                     FontWeight::Medium);
        }
    }
    gui.popModal();
    gui.endScroll();
}

void ClickGui::drawCapturesPage(const Rect& rect) {
    Ui& gui = ui();
    Renderer& renderer = gui.renderer();
    const auto& active = theme();
    const Rect area = pageArea(rect);
    const float right = area.right - 8.f;

    const auto shots = screenshot::gallery(60);
    const auto markers = Clips::get().recent(12);
    gui.text(std::format("{} {}  ·  {} {}", shots.size(), tr("screenshot(s)"), markers.size(), tr("marker(s)")),
             Rect{area.left + 2.f, area.top, right - 180.f, area.top + 34.f}, active.textMuted, 13.f);
    if (gui.button(UiId("open_shots_folder"),
                   Rect{right - 168.f, area.top, right, area.top + 34.f}, "Open the folder")) {
        screenshot::revealInExplorer(Paths::screenshots());
    }

    const bool aside = area.width() > 620.f;
    const Rect gallery{area.left, area.top + 46.f, aside ? right - 232.f : area.right, area.bottom};
    if (gallery.height() <= 0.f) return;

    if (shots.empty()) {
        const Rect card{gallery.left, gallery.top, aside ? gallery.right : right, gallery.bottom};
        gui.card(card);
        const Vec2 centre = card.center();
        drawIcon(renderer, Icon::Camera, {centre.x, centre.y - 34.f}, active.textMuted, 1.7f);
        gui.text("No screenshots yet", Rect{card.left, centre.y - 8.f, card.right, centre.y + 16.f},
                 active.text, 15.f, FontWeight::SemiBold, TextAlign::Center);
        gui.text(std::format("{} {}", describeKeybind(config().screenshotKey),
                             tr("takes one with Capture mode on.")),
                 Rect{card.left + 12.f, centre.y + 16.f, card.right - 12.f, centre.y + 38.f},
                 active.textMuted, 13.f, FontWeight::Medium, TextAlign::Center);
    } else {
        const int columns = gallery.width() > 560.f ? 3 : 2;
        const float cellWidth = (gallery.width() - 8.f + kGap) / static_cast<float>(columns) - kGap;
        const float cellHeight = cellWidth * 0.6f;
        const float pitch = cellHeight + 34.f;
        const int rows = (static_cast<int>(shots.size()) + columns - 1) / columns;
        const float offset = gui.beginScroll(UiId("shot_grid"), gallery, static_cast<float>(rows) * pitch);
        gui.pushModal(gallery);
        for (size_t i = 0; i < shots.size(); ++i) {
            const float x = gallery.left + static_cast<float>(static_cast<int>(i) % columns) * (cellWidth + kGap);
            const float y = gallery.top + offset + static_cast<float>(static_cast<int>(i) / columns) * pitch;
            const Rect cell{x, y, x + cellWidth, y + cellHeight};
            if (cell.bottom < gallery.top - 40.f || cell.top > gallery.bottom + 40.f) continue;

            const UiId id("shot", static_cast<int>(i));
            const bool pressed = gui.hoverAndClick(id, cell);
            const float hover = gui.animate(id, gui.hovered(id));
            gui.card(cell, hover);
            if (ID2D1Bitmap1* bitmap = renderer.image(shots[i].path)) {
                renderer.drawImageRounded(bitmap, cell.inflated(-1.f), active.cardRadius(),
                                          0.9f + hover * 0.1f);
            } else {
                gui.text("no preview", cell, active.textMuted, 12.f, FontWeight::Medium, TextAlign::Center);
            }
            gui.text(shots[i].server + "  ·  " + shots[i].day,
                     Rect{cell.left + 4.f, cell.bottom + 4.f, cell.right, cell.bottom + 24.f},
                     active.textMuted, 12.f, FontWeight::Medium);
            if (pressed) screenshot::revealInExplorer(shots[i].path);
        }
        gui.popModal();
        gui.endScroll();
    }
    if (!aside) return;

    const Rect side{right - 220.f, gallery.top, right, gallery.bottom};
    gui.card(side);
    const Rect inner{side.left + 16.f, side.top + 8.f, side.right - 16.f, side.bottom - 14.f};
    gui.sectionHeader("Markers", Rect{inner.left, inner.top, inner.right, inner.top + 30.f});
    if (markers.empty()) {
        gui.paragraph("Drop a marker in game to find a moment in a recording.",
                      Rect{inner.left, inner.top + 36.f, inner.right, inner.top + 110.f}, active.textMuted,
                      12.5f, FontWeight::Medium);
        return;
    }
    float y = inner.top + 36.f;
    for (const auto& marker : markers) {
        const Rect row{inner.left, y, inner.right, y + 30.f};
        y += 32.f;
        if (row.bottom > inner.bottom - 44.f) break;
        gui.text(strings::formatDuration(marker.sessionSeconds),
                 Rect{row.left, row.top, row.left + 74.f, row.bottom}, active.liveAccent(), 12.5f,
                 FontWeight::SemiBold);
        gui.text(marker.server.empty() ? std::string(tr("Solo")) : Privacy::get().maskAddress(marker.server),
                 Rect{row.left + 78.f, row.top, row.right, row.bottom}, active.textMuted, 12.f,
                 FontWeight::Medium);
    }
    if (gui.button(UiId("clear_markers"), Rect{inner.left, inner.bottom - 34.f, inner.right, inner.bottom},
                   "Clear the markers")) {
        Clips::get().clear();
    }
}

}
