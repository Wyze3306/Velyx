#pragma once

#include <array>
#include <atomic>
#include <span>
#include "dll/modules/hud/HudCore.hpp"
#include "FeatureCore.hpp"
#include <string>
#include <vector>

#include "dll/event/Events.hpp"

namespace velyx {

class ClickTracker {
public:
    static ClickTracker& get();

    void bind();

    [[nodiscard]] int left() const { return summary_.count[0]; }
    [[nodiscard]] int right() const { return summary_.count[1]; }

    [[nodiscard]] int leftPeak() const { return summary_.peak[0]; }
    [[nodiscard]] int rightPeak() const { return summary_.peak[1]; }

    [[nodiscard]] long long totalClicks() const { return summary_.total; }

    void reset();

private:
    ClickTracker() = default;

    void onKey(KeyEvent& event);
    void onFrame(FrameEvent& event);

    feature::ClickSummary summary_{};
};

class FrameStats {
public:
    static FrameStats& get();

    void bind();

    [[nodiscard]] float average() const { return frames_.average; }
    [[nodiscard]] float onePercentLow() const { return frames_.low; }
    [[nodiscard]] float pointOnePercentLow() const { return frames_.tenth; }
    [[nodiscard]] float worstFrameMs() const { return frames_.worst; }
    [[nodiscard]] int freezes() const { return frames_.freezes; }

    [[nodiscard]] std::span<const float> history() const {
        return {frames_.samples + 512 + frames_.cursor - frames_.count, frames_.count};
    }
    [[nodiscard]] const hud::Frames& metrics() const { return frames_; }

    void reset();

private:
    FrameStats() = default;

    void onFrame(FrameEvent& event);
    hud::Frames frames_{};
};

class SessionStats {
public:
    static SessionStats& get();

    void bind();

    [[nodiscard]] long long secondsPlayed() const;
    [[nodiscard]] long long secondsIdle() const;
    [[nodiscard]] float blocksTravelled() const { return static_cast<float>(session_.blocks); }
    [[nodiscard]] int kills() const { return session_.kills; }
    [[nodiscard]] int deaths() const { return session_.deaths; }
    [[nodiscard]] const std::string& server() const { return server_; }

    [[nodiscard]] long long idleSeconds() const;

    void addKill() { ++session_.kills; }
    void addDeath() { ++session_.deaths; }

    void flush();

private:
    SessionStats() = default;

    void onFrame(FrameEvent& event);
    void onKey(KeyEvent& event);
    void onMouse(MouseEvent& event);
    void onJoin(WorldJoinEvent& event);
    void onLeave(WorldLeaveEvent& event);
    void onDeath(DeathEvent& event);

    long long startedAtMs_ = 0;
    std::atomic<long long> lastInputMs_{0};
    hud::Session session_{};
    std::string server_;
};

class Privacy {
public:
    static Privacy& get();

    bool hideServerAddress = false;
    bool hidePlayerName = false;
    bool hideCoordinates = false;
    bool hideChat = false;
    bool quietNotifications = false;

    [[nodiscard]] std::string maskAddress(const std::string& address) const;
    [[nodiscard]] std::string maskName(const std::string& name) const;

    [[nodiscard]] bool anythingHidden() const {
        return hideServerAddress || hidePlayerName || hideCoordinates || hideChat;
    }

private:
    Privacy() = default;
};

void bindServices();

}
