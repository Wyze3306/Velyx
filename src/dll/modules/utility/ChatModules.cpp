#include "UtilityModules.hpp"
#include "ChatCore.hpp"

#include <windows.h>
#include <shellapi.h>

#include <array>
#include <atomic>
#include <filesystem>
#include <memory>
#include <mutex>
#include <string>
#include <utility>
#include <vector>

#include "core/Paths.hpp"
#include "core/Strings.hpp"
#include "dll/feature/FeatureCore.hpp"
#include "dll/feature/Services.hpp"
#include "dll/hook/hooks/GameHooks.hpp"
#include "dll/memory/Signatures.hpp"
#include "dll/module/ModuleManager.hpp"
#include "dll/modules/Phrase.hpp"
#include "dll/modules/Sound.hpp"
#include "dll/sdk/Game.hpp"
#include "dll/ui/Notifications.hpp"

namespace velyx {
namespace {

// The same two roads as ChatHook::install.
bool chatReadable() {
    if (sig::address(hooks::kAddMessage) != 0) {
        return sig::offset(hooks::kMessageAuthor) >= 0 && sig::offset(hooks::kMessageText) >= 0;
    }
    return sig::address(hooks::kDisplayChatMessage) != 0;
}

// Somebody said your name. The line is looked at on the game's thread, where it can
// still be coloured; the sound and the message wait for the next frame.
class ChatMentions final : public Module {
public:
    ChatMentions()
        : Module("chat_mentions", "Chat mentions", ModuleCategory::Utility,
                 "Highlights the lines that say your name, and tells you about them.") {
        markWaitingUnless("the chat hook", chatReadable);

        settings.header("What to look for");
        settings.toggle("ownName", "My name", true,
                        "Your own messages never count, as long as your name is known.");
        settings.text("name", "Your name", "",
                      "Empty uses the game's. Several names are separated by commas.");
        settings.text("words", "Other words", "", "Comma separated.");
        settings.toggle("announcements", "Also in server announcements", false,
                        "Lines nobody signed: joins, deaths, broadcasts.");

        settings.header("In the chat");
        settings.toggle("highlight", "Colour the words", true,
                        "On a version of the game that lets a line be rewritten.");
        settings.dropdown("highlightColor", "Colour", "Yellow",
                          {"Yellow", "Gold", "Green", "Aqua", "Pink", "Red"});

        settings.header("Alert");
        settings.toggle("notify", "Send a notification", true);
        settings.toggle("sound", "Play a sound", true);
        settings.dropdown("tone", "Sound", "Chime", sound::toneNames());
        settings.slider("volume", "Volume", 0.5f, 0.05f, 1.f);
        settings.slider("cooldown", "Cooldown", 3.f, 0.f, 60.f,
                        "Every line is coloured, but only one alert is sent in this time.", " s");

        settings.find("highlightColor")->visibleWhen = [this] {
            return settings.value<bool>("highlight", true);
        };
        for (const char* id : {"tone", "volume"}) {
            settings.find(id)->visibleWhen = [this] { return settings.value<bool>("sound", true); };
        }

        on(&ChatMentions::onChat);
        on(&ChatMentions::onFrame);
        addKeywords({"chat", "mention", "ping", "name", "highlight", "alert"});
    }

    void onEnable() override {
        sinceAlert_ = 1000.f;
        refresh();
    }
    void onDisable() override {
        const std::lock_guard lock(mutex_);
        found_.clear();
    }

private:
    struct Filter {
        std::string own;
        std::string words;
        bool announcements = false;
        char colour = 0;
    };
    struct Found { std::string speaker, body; };

    // The settings belong to the frame and the chat arrives on another thread, which
    // therefore reads a copy.
    void refresh() {
        Filter next;
        next.own = settings.value<std::string>("name", "");
        if (strings::trim(next.own).empty()) next.own = sdk::game().player().name;
        next.words = settings.value<std::string>("words", "");
        if (settings.value<bool>("ownName", true)) next.words += "," + next.own;
        next.announcements = settings.value<bool>("announcements", false);
        if (settings.value<bool>("highlight", true)) next.colour = colour();

        const std::lock_guard lock(mutex_);
        filter_ = std::move(next);
    }

    [[nodiscard]] char colour() const {
        static constexpr std::array<std::pair<const char*, char>, 6> kCodes{{
            {"Yellow", 'e'}, {"Gold", '6'}, {"Green", 'a'}, {"Aqua", 'b'}, {"Pink", 'd'},
            {"Red", 'c'},
        }};
        const auto wanted = settings.value<std::string>("highlightColor", "Yellow");
        for (const auto& [name, code] : kCodes) {
            if (wanted == name) return code;
        }
        return 'e';
    }

    void onChat(ChatReceiveEvent& event) {
        Filter filter;
        {
            const std::lock_guard lock(mutex_);
            filter = filter_;
        }
        chat::Mention mention{};
        if (!chat::velyx_chat_mention(event.sender.c_str(), event.message.c_str(),
                                      filter.own.c_str(), filter.words.c_str(),
                                      filter.announcements, filter.colour, &mention)) {
            return;
        }
        std::string line = feature::take(mention.line);
        Found found{feature::take(mention.speaker), feature::take(mention.body)};
        if (filter.colour != 0) event.message = std::move(line);

        const std::lock_guard lock(mutex_);
        if (found_.size() < 8) found_.push_back(std::move(found));
    }

    void onFrame(FrameEvent& event) {
        sinceRefresh_ += event.deltaSeconds;
        if (sinceRefresh_ >= 0.25f) {
            sinceRefresh_ = 0.f;
            refresh();
        }

        sinceAlert_ += event.deltaSeconds;
        std::vector<Found> found;
        {
            const std::lock_guard lock(mutex_);
            found.swap(found_);
        }
        if (found.empty() || sinceAlert_ < settings.value<float>("cooldown", 3.f)) return;
        sinceAlert_ = 0.f;

        if (settings.value<bool>("sound", true)) {
            sound::play(sound::toneFromName(settings.value<std::string>("tone", "Chime")),
                        settings.value<float>("volume", 0.5f));
        }
        if (!settings.value<bool>("notify", true)) return;

        // On a stream, that somebody spoke is news; who and what is not for the screen.
        const Found& last = found.back();
        const bool hidden = Privacy::get().anythingHidden();
        Notifications::info(hidden || last.speaker.empty()
                                ? phrase("You were mentioned in the chat")
                                : phrase("{} mentioned you", {last.speaker}),
                            hidden ? std::string{} : last.body);
    }

    std::mutex mutex_;
    Filter filter_;
    std::vector<Found> found_;

    float sinceAlert_ = 1000.f;
    float sinceRefresh_ = 0.f;
};

// The conversation, in a file one can search later. Off until asked for, it stays on
// this computer, and only holds what the chat showed: what is typed is never read.
class ChatLog final : public Module {
public:
    ChatLog()
        : Module("chat_log", "Chat log", ModuleCategory::Utility,
                 "Saves the chat you receive to a text file, one a day, on this computer.") {
        markWaitingUnless("the chat hook", chatReadable);
        mutablePermissions().files = true;

        settings.header("File");
        settings.intSlider("keepDays", "Days to keep, zero for all", 30, 0, 365,
                           "Older files are deleted.");
        settings.button("open", "Open the folder", [this] { openFolder(); },
                        "Private messages you receive are part of the chat, and of the file. "
                        "Commands you type are not.");

        settings.header("Privacy");
        settings.toggle("pauseWhenPrivate", "Pause in privacy and streamer mode", true,
                        "Nothing is written while either of them hides something.");

        // Last, to write a line the way the filters left it, or not at all.
        on(&ChatLog::onChat, EventPriority::Last);
        on(&ChatLog::onFrame);
        on(&ChatLog::onClosing);
        addKeywords({"chat", "log", "history", "save", "file"});
    }

    void onEnable() override {
        sinceWrite_ = 0.f;
        failed_ = false;
        updatePause();
    }
    void onDisable() override { write(); }

private:
    struct Line {
        chat::Stamp at{};
        std::string sender, message;
    };
    static constexpr size_t kMaxQueued = 500;

    static std::filesystem::path folder() { return Paths::root() / "chat"; }

    void updatePause() {
        paused_.store(settings.value<bool>("pauseWhenPrivate", true) &&
                      Privacy::get().anythingHidden());
    }

    void onChat(ChatReceiveEvent& event) {
        if (event.isCancelled() || paused_.load()) return;
        SYSTEMTIME now{};
        GetLocalTime(&now);
        Line line{{now.wYear, now.wMonth, now.wDay, now.wHour, now.wMinute, now.wSecond},
                  event.sender, event.message};
        const std::lock_guard lock(queueMutex_);
        if (queue_.size() < kMaxQueued) queue_.push_back(std::move(line));
    }

    void onFrame(FrameEvent& event) {
        updatePause();
        sinceWrite_ += event.deltaSeconds;
        if (sinceWrite_ < 2.f) return;
        sinceWrite_ = 0.f;
        if (write()) {
            failed_ = false;
        } else if (!failed_) {
            failed_ = true;
            Notifications::error("Chat log", "Could not write the file. Check the free space.");
        }
    }

    // On the window's thread, which is why writing takes a lock of its own.
    void onClosing(GameClosingEvent&) { write(); }

    bool write() {
        const std::lock_guard file(fileMutex_);
        std::vector<Line> lines;
        {
            const std::lock_guard lock(queueMutex_);
            lines.swap(queue_);
        }
        if (!log_) {
            if (lines.empty()) return true;
            log_.reset(chat::velyx_chat_log_open(strings::toUtf8(folder().native()).c_str()));
        }
        for (const Line& line : lines) {
            chat::velyx_chat_log_line(log_.get(), line.at, line.sender.c_str(),
                                      line.message.c_str());
        }
        return chat::velyx_chat_log_flush(
            log_.get(), static_cast<std::uint32_t>(settings.value<int>("keepDays", 30)));
    }

    void openFolder() {
        write();
        std::error_code error;
        std::filesystem::create_directories(folder(), error);
        const auto result = reinterpret_cast<INT_PTR>(ShellExecuteW(
            nullptr, L"open", folder().c_str(), nullptr, nullptr, SW_SHOWNORMAL));
        if (error || result <= 32) {
            Notifications::warning("Chat log", "Windows did not open the folder.");
        }
    }

    std::mutex queueMutex_;
    std::vector<Line> queue_;
    std::atomic<bool> paused_{false};

    std::mutex fileMutex_;
    std::unique_ptr<chat::Log, decltype(&chat::velyx_chat_log_close)> log_{
        nullptr, chat::velyx_chat_log_close};

    float sinceWrite_ = 0.f;
    bool failed_ = false;
};

} // namespace

void registerChatModules(ModuleManager& manager) {
    manager.add<ChatMentions>();
    manager.add<ChatLog>();
}

} // namespace velyx
