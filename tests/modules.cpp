// Standalone registry check. Does not install hooks or start Minecraft.
#include <windows.h>
#include <fstream>
#include <iostream>
#include <set>
#include "core/Paths.hpp"
#include "dll/Velyx.hpp"
#include "dll/ui/Theme.hpp"
#include "dll/ui/ModuleVerification.hpp"
#include "dll/feature/NetworkMonitor.hpp"
#include "dll/config/ProfileManager.hpp"
#include "dll/feature/Services.hpp"
#include "dll/module/ModuleManager.hpp"
#include "dll/sdk/Actor.hpp"
#include "dll/ui/Notifications.hpp"

using namespace velyx;
namespace {
void require(bool ok, const char* message) {
    if (!ok) throw std::runtime_error(message);
}
// No hooks or game window. Run each module in isolation and never dispatch a
// frame or a key to a module that could synthesize input or post a message.
void checkEveryModule(ModuleManager& registry) {
    registry.disableAll(ModuleManager::Interfaces::Include);
    const auto listenerCount = events().listenerCount();
    std::size_t hudCount = 0;
    for (const auto& module : registry.all()) {
        const auto check = [&](bool ok, const char* reason) {
            if (!ok) throw std::runtime_error(module->id() + ": " + reason);
        };
        check(registry.find(module->id()) == module.get(), "registry lookup");
        const auto original = module->save();
        auto edited = original;
        edited["favourite"] = !module->favourite();
        edited["keybind"]["key"] = VK_F12;
        module->load(edited);
        check(module->save() == edited, "settings, favourite and binding round trip");
        module->load(original);
        check(module->save() == original, "restore after edit");
        if (auto* hud = dynamic_cast<HudModule*>(module.get())) {
            ++hudCount;
            hud->moveTo({-10.f, 900.f}, {800.f, 600.f});
            auto pos = hud->normalisedPosition();
            check(pos.x == 0.f && pos.y == 1.f, "HUD clamps to screen");
            hud->moveTo({200.f, 300.f}, {800.f, 600.f});
            hud->moveTo({0.f, 0.f}, {0.f, 0.f});
            pos = hud->normalisedPosition();
            check(pos.x == 0.25f && pos.y == 0.5f, "HUD move and resize");
            hud->load(original);
        }
        // Opt out of probes and scheduling changes before the first enable.
        const bool meter = module->id() == "ping" || module->id() == "server_monitor";
        if (meter) check(module->settings.set("measure", false), "disable network probes");
        if (module->id() == "process_tuner") {
            check(module->settings.set("priority", std::string("Leave alone")) &&
                  module->settings.set("affinity", std::string("Leave alone")) &&
                  module->settings.set("timerResolution", false), "disable process tuning");
        }
        int transitions = 0;
        const auto handle = events().on<ModuleToggleEvent>([&](ModuleToggleEvent& e) {
            if (e.module != module.get()) return;
            check(!e.byUser && e.enabled == module->enabled(), "wrong event state");
            ++transitions;
        });
        for (int pass = 0; pass < 2; ++pass) {
            module->setEnabled(true, false);
            const auto running = events().listenerCount();
            module->setEnabled(true, false);
            check(module->enabled() && events().listenerCount() == running, "duplicate enable");
            check(NetworkMonitor::get().counting() == meter, "network monitor lifetime");
            check(registry.anyInterfaceOpen() == module->isInterfaceModule(), "interface lifetime");
            const auto live = module->save();
            if (module->isInterfaceModule()) {
                check(!live.contains("enabled"), "open state leaked to profile");
            } else {
                check(live.at("enabled") == (module->keybind().mode == Keybind::Mode::Toggle),
                      "transient shortcut persisted");
            }
            module->setEnabled(false, false);
            module->setEnabled(false, false);
            check(!module->enabled() && !registry.anyInterfaceOpen(), "duplicate disable");
            check(!NetworkMonitor::get().counting(), "network counter leak");
            check(events().listenerCount() == listenerCount + 1, "listener leak");
        }
        events().off(handle);
        check(transitions == 4, "wrong transition count");
        module->load(original);
        check(module->save() == original, "persistent side effect");
    }
    registry.setSafeMode(true);
    for (const auto& module : registry.all()) {
        if (module->essential()) continue;
        module->setEnabled(true, false);
        if (module->enabled() || !module->inert()) {
            throw std::runtime_error(module->id() + ": safe mode");
        }
    }
    registry.setSafeMode(false);
    require(hudCount == registry.huds().size(), "incomplete HUD coverage");
    std::cout << registry.all().size() << " module lifecycles, " << hudCount << " HUD layouts\n";
}

void checkColourPass(ModuleManager& registry) {
    auto* filters = registry.find("screen_filters");
    auto* bright = registry.find("fullbright");
    const auto before = filters->save();
    const auto initial = bright->save();
    const auto config = nlohmann::json{
        {"name", "Blue"}, {"intensity", 50},
        {"matrix", {1,0,0,0, 0,1,0,0, 0,0,0.5,0, 0,0,0,1, 0,0,0,0}}
    };
    filters->settings.set("javaShader", config.dump());
    filters->setEnabled(true);
    ColourPassEvent effect;
    events().emit(effect);
    require(effect.matrix[10] == 0.75f && effect.matrix[15] == 1.f, "Java pass intensity");
    ColourPassEvent menu;
    menu.guiOpen = true;
    events().emit(menu);
    require(menu.matrix == kIdentityMatrix, "menu should be unfiltered");
    bright->settings.set("fade", 0.f);
    bright->setEnabled(true);
    ColourPassEvent combined;
    combined.deltaSeconds = 1.f;
    events().emit(combined);
    require(combined.matrix[16] > 0.f && combined.matrix[10] < combined.matrix[5], "effects must compose");
    bright->setEnabled(false);
    auto table = config;
    table["matrix"] = kIdentityMatrix;
    table["passes"] = 2;
    std::string hex;
    for (int i = 0; i < 17*17*17; ++i) hex += "ff0080";
    table["lut"] = hex;
    filters->settings.set("javaShader", table.dump());
    ColourPassEvent cube;
    events().emit(cube);
    require(cube.lut && cube.revision && cube.matrix == kIdentityMatrix, "missing colour cube");
    require(cube.lut[0] == 128 && cube.lut[1] == 0 && cube.lut[2] == 64 && cube.lut[3] == 255,
            "wrong RGB order or cube intensity");
    ColourPassEvent cached;
    events().emit(cached);
    require(cached.lut == cube.lut && cached.revision == cube.revision, "cube rebuilt mid-profile");
    filters->settings.set("contrast", 1.5f);
    ColourPassEvent contrast;
    events().emit(contrast);
    require(contrast.matrix[0] == 1.5f && contrast.matrix[16] == -0.25f &&
            contrast.revision == cube.revision, "contrast edit did not reuse the cube");
    filters->settings.load(nlohmann::json{{"contrast", 1.f}, {"saturation", 0.f}});
    ColourPassEvent grey;
    events().emit(grey);
    require(grey.matrix[0] == grey.matrix[1] && grey.matrix[1] > 0.f &&
            grey.revision == cube.revision, "profile changes did not refresh the colour matrix");
    filters->settings.set("saturation", 1.f);
    table["intensity"] = 100;
    filters->settings.set("javaShader", table.dump());
    ColourPassEvent changed;
    events().emit(changed);
    require(changed.lut && changed.lut[0] == 255 && changed.revision != cube.revision &&
            changed.matrix == kIdentityMatrix,
            "cached intensity leaked");
    filters->settings.set("javaShader", std::string("malformed"));
    ColourPassEvent broken;
    events().emit(broken);
    require(!broken.lut && broken.matrix == kIdentityMatrix, "invalid shader retained");
    filters->settings.set("nightShift", 0.6f);
    ColourPassEvent warm;
    events().emit(warm);
    require(warm.matrix[10] < 1.f, "night filter edit did not reach renderer");
    filters->settings.resetAll();
    ColourPassEvent clean;
    events().emit(clean);
    require(clean.matrix == kIdentityMatrix && !clean.lut, "reset retained cached grade");
    filters->setEnabled(false);
    filters->load(before);
    bright->load(initial);
}

void checkVerification(ModuleManager& registry) {
    ModuleVerification checklist;
    const auto& fps = *registry.find("fps");
    const auto& clock = *registry.find("clock");
    const auto& blocked = *registry.find("auto_perspective");
    const auto before = registry.save(ModuleManager::Interfaces::Include);
    require(!checklist.record(blocked, "passed"), "unavailable module passed");
    require(checklist.record(fps, "passed") && checklist.record(clock, "failed"), "mark tests");
    require(checklist.save("test-1.0"), "report write");
    const auto readReport = [&] {
        std::ifstream in(checklist.path("test-1.0"), std::ios::binary);
        return nlohmann::json::parse(in);
    };
    const auto report = readReport();
    require(report.at("gameVersion") == "test-1.0" &&
            report.at("clientVersion") == version::kFull, "wrong report version");
    require(report.at("modules").size() == registry.all().size(), "report missing modules");
    require(report.at("summary").at("passed") == 1 && report.at("summary").at("failed") == 1,
            "report counted untested modules");
    for (const auto& module : registry.all()) {
        const auto& row = report.at("modules").at(module->id());
        require(row.at("reason") == module->inertReason(), "missing availability reason");
        require((row.at("status") == "blocked") == module->inert(), "blocked status");
        require(row.at("step") != "Test in a private world.", "no specific verification step");
    }
    require(checklist.record(clock, "pending") && checklist.save("test-1.0"), "report correction");
    require(readReport().at("summary").at("failed") == 0, "stale failure");
    require(checklist.path("test-1.0") != checklist.path("test-2.0"), "report collision");
    require(registry.save(ModuleManager::Interfaces::Include) == before,
            "verification modified a module");
    std::cout << "Checked local report for " << registry.all().size() << " modules\n";
}

void checkCameraEvents(ModuleManager& registry) {
    registry.disableAll(ModuleManager::Interfaces::Include);
    auto* fov = registry.find("fov_changer");
    fov->settings.set("overrideAll", true);
    fov->settings.set("fov", 95.f);
    fov->setEnabled(true);
    FovEvent field;
    events().emit(field);
    require(field.fov == 95.f, "custom FOV");
    fov->setEnabled(false);
    auto* sensitivity = registry.find("sens_multiplier");
    sensitivity->settings.set("separateAxes", true);
    sensitivity->settings.set("horizontal", 2.f);
    sensitivity->settings.set("vertical", 0.5f);
    sensitivity->setEnabled(true);
    TurnDeltaEvent turn;
    turn.yaw = 4.f;
    turn.pitch = -6.f;
    events().emit(turn);
    require(turn.yaw == 8.f && turn.pitch == -3.f, "separate sensitivity");
    sensitivity->setEnabled(false);
    events().emit(turn);
    require(turn.yaw == 8.f && turn.pitch == -3.f, "sensitivity after disable");
    auto* benchmark = registry.find("benchmark");
    benchmark->settings.set("duration", 5);
    benchmark->settings.set("applySuggestion", false);
    benchmark->setEnabled(true);
    FrameEvent frame;
    frame.deltaSeconds = 1.f;
    for (int i = 0; i < 4; ++i) events().emit(frame);
    require(benchmark->enabled(), "benchmark stopped early");
    events().emit(frame);
    require(!benchmark->enabled(), "benchmark did not complete");
}

std::string readText(const std::filesystem::path& file) {
    std::ifstream in(file, std::ios::binary);
    return {std::istreambuf_iterator<char>(in), {}};
}

void passTime(float seconds) {
    FrameEvent frame;
    frame.deltaSeconds = seconds;
    events().emit(frame);
}

void checkCombo(ModuleManager& registry) {
    auto* module = registry.find("combo_counter");
    const auto* hud = dynamic_cast<HudModule*>(module);
    require(hud && module->inert(), "combo without an attack hook");
    module->setEnabled(true);
    Actor first, second;
    first.address = 1;
    second.address = 2;
    const auto hit = [](Actor& target, float damage = 0.f, bool mine = true) {
        ActorHurtEvent event;
        event.actor = &target;
        event.damage = damage;
        event.byPlayer = mine;
        events().emit(event);
        passTime(0.5f);
    };
    hit(first);
    hit(first, 4.f, false);
    hit(first, 4.f);
    require(!hud->relevantNow(), "combo counted damage twice or somebody else's hit");
    hit(first);
    require(hud->relevantNow(), "combo of two");
    hit(second);
    require(!hud->relevantNow(), "combo survived a change of target");
    hit(second);
    HurtEvent hurt;
    events().emit(hurt);
    require(!hud->relevantNow(), "combo survived a hit taken");
    hit(second);
    hit(second);
    passTime(3.f);
    require(!hud->relevantNow(), "combo did not expire");
    module->setEnabled(false);
}

void checkChat(ModuleManager& registry) {
    const auto* centre = registry.get<Notifications>();
    auto* mentions = registry.find("chat_mentions");
    auto* log = registry.find("chat_log");
    require(mentions->inert() && log->inert(), "chat modules without a chat hook");
    const auto say = [](std::string sender, std::string message) {
        ChatReceiveEvent event;
        event.sender = std::move(sender);
        event.message = std::move(message);
        events().emit(event);
        return event.message;
    };

    mentions->settings.set("name", std::string("Zoé"));
    mentions->settings.set("words", std::string("diamond"));
    mentions->settings.set("sound", false);
    mentions->setEnabled(true);
    log->setEnabled(true);
    const auto before = centre->history().size();
    require(say("Ana", "§ahi zoé!") == "§ahi §ezoé§r§a!", "name not highlighted");
    require(say("Ana", "zoés") == "zoés" && say("Zoé", "a diamond") == "a diamond",
            "partial word or own message highlighted");
    require(say("Ana", "a diamond").find("§e") != std::string::npos, "custom word");
    passTime(0.1f);
    require(centre->history().size() == before + 1, "one alert per frame");
    require(centre->history().back().title.find("Ana") != std::string::npos &&
            centre->history().back().body == "a diamond", "alert content");
    say("Ana", "zoé?");
    passTime(0.1f);
    require(centre->history().size() == before + 1, "alert cooldown");
    mentions->settings.set("highlight", false);
    passTime(5.f);
    require(say("Ana", "zoé") == "zoé", "highlight setting");

    auto* stream = registry.find("streamer_mode");
    stream->settings.set("extraWords", std::string("secret"));
    say("Bob", "/login hunter2");
    passTime(0.1f);
    stream->setEnabled(true);
    say("Ana", "zoé, a secret");
    passTime(0.1f);
    say("Ana", "zoé, private");
    passTime(5.f);
    require(centre->history().back().body.empty(), "chat shown on a stream");
    stream->setEnabled(false);
    passTime(0.1f);
    say("Ana", "§lbye");
    log->setEnabled(false);
    mentions->setEnabled(false);

    std::string text;
    size_t files = 0;
    for (const auto& entry : std::filesystem::directory_iterator(Paths::root() / "chat")) {
        text += readText(entry.path());
        ++files;
    }
    // Two only when the test runs across midnight.
    require(files == 1 || files == 2, "one chat file a day");
    require(text.find("] Ana: hi zoé!\n") != std::string::npos &&
            text.find("] Ana: bye\n") != std::string::npos, "chat log content");
    for (const char* hidden : {"§", "hunter2", "secret", "private"}) {
        require(text.find(hidden) == std::string::npos, "private line in the chat log");
    }
}

void checkDeathWaypoint(ModuleManager& registry) {
    auto* module = registry.find("death_waypoint");
    require(module->inert(), "death waypoint without a player");
    module->settings.set("keep", 2);
    module->setEnabled(true);
    const auto* centre = registry.get<Notifications>();
    const auto before = centre->history().size();
    DeathEvent death;
    events().emit(death);
    require(centre->history().size() == before, "death at an unknown place");
    for (int i = 1; i <= 3; ++i) {
        death.position = {i * 100.f + 0.9f, 64.f, -0.5f};
        events().emit(death);
    }
    require(centre->history().back().body.starts_with("300 64 -1"), "death coordinates");
    const auto file = Paths::waypoints() / "waypoints.json";
    const auto count = [&] {
        const std::string text = readText(file);
        size_t found = 0;
        for (size_t at = 0; (at = text.find("\"death\"", at)) != std::string::npos; ++at) ++found;
        return found;
    };
    require(count() == 2, "deaths kept");
    module->settings.find("forget")->action();
    require(count() == 0, "deaths forgotten");
    module->setEnabled(false);
}

void checkGoalAndBreak(ModuleManager& registry) {
    auto* goal = registry.find("goal");
    goal->settings.set("title", std::string("Wins"));
    goal->settings.set("target", std::string("2"));
    goal->setEnabled(true);
    passTime(0.1f);
    const auto* centre = registry.get<Notifications>();
    const auto before = centre->history().size();
    const auto press = [](int key) {
        KeyEvent event;
        event.key = key;
        event.down = true;
        events().emit(event);
        passTime(0.1f);
        return event.isCancelled();
    };
    press(VK_ADD);
    require(centre->history().size() == before, "goal announced early");
    press(VK_ADD);
    require(centre->history().size() == before + 1 && centre->history().back().body == "Wins",
            "goal reached");
    press(VK_ADD);
    press(VK_SUBTRACT);
    require(centre->history().size() == before + 1, "goal announced twice");
    const auto saved = nlohmann::json::parse(readText(Paths::stats() / "goals.json"));
    require(saved.at("Wins") == 2, "goal count saved");
    goal->settings.find("reset")->action();
    passTime(0.1f);
    require(nlohmann::json::parse(readText(Paths::stats() / "goals.json")).at("Wins") == 0,
            "goal reset");
    goal->setEnabled(false);

    auto* rest = registry.find("break_reminder");
    rest->setEnabled(true);
    passTime(0.1f);
    require(!dynamic_cast<HudModule*>(rest)->relevantNow() && !press(VK_F9),
            "break reminder took a key while hidden");
    rest->setEnabled(false);

    auto* editor = registry.find("hud_editor");
    editor->setEnabled(true, false);
    for (const char* id : {"combo_counter", "break_reminder"}) {
        require(dynamic_cast<HudModule*>(registry.find(id))->relevantNow(), "no sample to place");
    }
    editor->setEnabled(false, false);
}

}

int main(int argc, char** argv) try {
    const auto root = std::filesystem::temp_directory_path() /
        ("velyx-test-" + std::to_string(GetCurrentProcessId()) + "-" + std::to_string(GetTickCount64()));
    require(std::filesystem::create_directory(root), "test directory in use");
    Paths::setRoot(root);
    Paths::ensureLayout();
    auto& themes = ThemeManager::get();
    themes.load();
    auto& registry = modules();
    registry.initialize();

    nlohmann::json catalog = nlohmann::json::array();
    std::set<std::string> ids;
    for (const auto& module : registry.all()) {
        require(ids.insert(module->id()).second, "duplicate module");
        if (module->isInterfaceModule()) continue;
        nlohmann::json settings = nlohmann::json::array();
        for (const auto& s : module->settings.list()) {
            if (!s.hasValue()) continue;
            const auto value = toJson(s.value);
            if (toJson(fromJson(value, s.fallback)) != value)
                throw std::runtime_error(module->id() + "." + s.id + " failed to roundtrip");
            nlohmann::json entry = {{"id", s.id}, {"label", s.label}, {"value", value}};
            if (s.type == SettingType::Slider || s.type == SettingType::IntSlider) {
                entry["min"] = s.min;
                entry["max"] = s.max;
            }
            if (!s.options.empty()) entry["options"] = s.options;
            if (s.type == SettingType::Color) entry["color"] = true;
            if (!s.unit.empty()) entry["unit"] = s.unit;
            settings.push_back(entry);
        }
        catalog.push_back({{"id",module->id()}, {"name",module->name()},
            {"category",categoryLabel(module->category())},{"description",module->description()},
            {"permissions",module->permissions().describe()}, {"keybind",toJson(module->keybind())},
            {"needsGame", module->needsGame()}, {"needsEntities", module->needsEntities()},
            {"dependency", module->dependency()}, {"unavailable", module->unavailable()},
            {"settings",settings}});
    }
    std::cout << ids.size() << " registered modules, " << catalog.size() << " per profile\n";
    if (argc == 2) {
        std::ofstream out(argv[1], std::ios::binary);
        out << catalog.dump() << '\n';
        require(out.good(), "could not export settings");
    }

    auto& pm = profiles();
    pm.load();
    require(pm.switchTo("Global"), "Global profile");
    auto* fps = registry.find("fps");
    require(fps && fps->enabled(), "default FPS HUD");
    fps->settings.set("scale", 2.f);
    require(pm.create("Empty") && pm.switchTo("Empty"), "empty profile");
    require(!fps->enabled() && fps->settings.value<float>("scale") == 1.f, "profile leaks");
    require(pm.switchTo("Global") && fps->settings.value<float>("scale") == 2.f, "roundtrip");

    require(pm.snapshot("first"), "snapshot");
    fps->settings.set("scale", 1.5f);
    require(pm.snapshot("second"), "second snapshot");
    std::ofstream(Paths::profileVersions("Global") / "broken.json") << "{";
    auto versions = pm.versions("Global");
    require(versions.size() == 2, "lost snapshot or accepted broken JSON");
    const auto& first = versions.front().label == "first" ? versions.front() : versions.back();
    require(pm.restore("Global", first.id) && fps->settings.value<float>("scale") == 2.f,
            "restore earlier snapshot");
    require(pm.versions("Global").size() == 3, "missing pre-restore snapshot");
    require(!pm.restore("Global", "../profile"), "invalid snapshot ID");

    require(pm.create("Créatif") && pm.switchTo("Créatif"), "UTF-8 profile");
    require(std::filesystem::exists(Paths::profiles() / L"Créatif" / "profile.json"), "UTF-8 folder");
    require(pm.switchTo("Global"), "return to Global");
    require(registry.find("auto_perspective")->unavailable(), "missing player data");
    auto* zoom = registry.find("zoom");
    FrameEvent frame;
    frame.deltaSeconds = 0.1f;
    const auto listeners = events().listenerCount();
    for (int i = 0; i < 3; ++i) {
        zoom->setEnabled(true);
        events().emit(frame);
        FovEvent pressed;
        events().emit(pressed);
        require(pressed.fov < 60.f, "zoom on press");
        zoom->setEnabled(false);
        for (int n = 0; n < 8; ++n) events().emit(frame);
        FovEvent released;
        events().emit(released);
        require(released.fov == 70.f, "zoom did not release");
        require(events().listenerCount() == listeners, "lost permanent listener");
    }
    auto* privacy = registry.find("privacy_mode");
    auto* stream = registry.find("streamer_mode");
    privacy->setEnabled(true);
    stream->setEnabled(true);
    privacy->setEnabled(false);
    require(Privacy::get().hidePlayerName && Privacy::get().hideCoordinates, "privacy conflict");
    stream->settings.set("hideEverything", false);
    require(!Privacy::get().hidePlayerName, "live setting");
    stream->settings.set("extraWords", std::string("private, été"));
    ChatReceiveEvent secret;
    secret.message = "§aÉ§bté";
    events().emit(secret);
    require(secret.cancelled, "formatted chat filter");
    ChatReceiveEvent invite;
    invite.message = "join [2001:db8::1]:19132";
    events().emit(invite);
    require(invite.message == "[address hidden]", "stream address filter");
    stream->setEnabled(false);

    auto* battery = registry.find("battery_mode");
    auto* performance = registry.find("performance_mode");
    auto* access = registry.find("accessibility");
    auto& base = themes.mutableCurrent();
    base.blur = true;
    base.shadows = true;
    base.animationSpeed = 1.f;
    battery->settings.set("autoDetect", false);
    battery->setEnabled(true);
    events().emit(frame);
    require(!theme().blur && !theme().shadows && base.blur, "temporary battery limits");
    require(!performance->settings.value<bool>("announce", true), "performance mode is not quiet");
    performance->settings.set("trigger", std::string("Always on"));
    performance->settings.set("disableShadows", false);
    performance->setEnabled(true);
    events().emit(frame);
    battery->setEnabled(false);
    require(!theme().blur && theme().shadows, "performance and battery conflict");
    access->settings.set("applyTheme", false);
    access->setEnabled(true);
    performance->setEnabled(false);
    require(!theme().blur && theme().animationSpeed == 0.f, "accessibility conflict");
    access->settings.set("noBlur", false);
    require(theme().blur, "live blur setting");
    themes.mutableCurrent().animationSpeed = 1.5f;
    access->setEnabled(false);
    require(theme().animationSpeed == 1.5f && theme().shadows, "lost theme edit");

    auto* capture = registry.find("screenshot_mode");
    KeyEvent f2;
    f2.down = true;
    f2.key = VK_F2;
    events().emit(f2);
    RenderTopEvent overlay;
    overlay.renderer = &Velyx::get().renderer();
    overlay.screenSize = {1280.f, 720.f};
    overlay.deltaSeconds = 1.f / 60.f;
    events().emit(overlay);
    require(!Velyx::get().screenshotMode() && !Velyx::get().hideClientUi(), "disabled capture key");
    capture->settings.set("hideHud", false);
    capture->setEnabled(true);
    events().emit(f2);
    require(!Velyx::get().hideClientUi(), "capture key changed state outside render thread");
    events().emit(overlay);
    require(!Velyx::get().screenshotMode() && Velyx::get().hideClientUi(), "independent capture flags");
    capture->setEnabled(false);
    require(!Velyx::get().hideClientUi(), "cancelled capture left the menu hidden");

    pm.saveCurrent();
    registry.setSafeMode(true);
    fps->setEnabled(true);
    require(!fps->enabled(), "safe mode");
    pm.saveCurrent();
    require(pm.switchTo("Empty"), "safe switch");
    registry.setSafeMode(false);
    require(pm.switchTo("Global") && fps->enabled() && fps->settings.value<float>("scale") == 2.f,
            "safe mode overwrote the profile");
    checkCameraEvents(registry);
    registry.find("notifications")->setEnabled(true);
    checkCombo(registry);
    checkChat(registry);
    checkDeathWaypoint(registry);
    checkGoalAndBreak(registry);
    checkEveryModule(registry);
    checkColourPass(registry);
    checkVerification(registry);
    registry.shutdown();
    events().clear();
    std::filesystem::remove_all(root);
    return 0;
} catch (const std::exception& e) {
    std::cerr << e.what() << '\n';
    return 1;
}
