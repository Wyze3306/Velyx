#pragma once

#include <atomic>
#include <mutex>
#include <string>
#include <unordered_map>
#include <vector>

#include "core/Color.hpp"
#include "core/Math.hpp"
#include "dll/event/Events.hpp"
#include "dll/module/Setting.hpp"
#include "dll/render/Renderer.hpp"
#include "dll/ui/Icons.hpp"
#include "dll/ui/InterfaceCore.hpp"

namespace velyx {

// A render thread that stalls (minimised window, device lost) must not let the
// message thread queue input without end. Shared by every queue that input
// crosses on its way from the window procedure to a frame.
inline constexpr size_t kMaxQueuedInput = 256;

struct UiId {
    uint32_t value = 0;

    UiId() = default;
    UiId(std::string_view name, int index = 0);

    bool operator==(const UiId& other) const { return value == other.value; }
    explicit operator bool() const { return value != 0; }
};

class Ui {
public:
    static Ui& get();

    // Once per overlay frame, around every interface that draws in it. Input used to
    // be drained and cleared by beginFrame/endFrame, so when two interfaces drew in
    // the same frame the first one swallowed the click and the second saw nothing.
    void beginOverlayFrame();
    void endOverlayFrame();

    void beginFrame(Renderer& renderer, float deltaSeconds);
    void endFrame();

    [[nodiscard]] Renderer& renderer() const { return *renderer_; }
    [[nodiscard]] float delta() const { return delta_; }

    void feedMouse(const MouseEvent& event);
    void feedKey(const KeyEvent& event);
    void feedChar(const CharEvent& event);

    [[nodiscard]] bool capturingText() const { return focusedText_; }

    // Closes the open list or colour picker, if any. Safe from the message thread.
    bool dismissPopup() {
        if (!popupOpen_) return false;
        closePopup_ = true;
        return true;
    }

    [[nodiscard]] Vec2 mouse() const { return mouse_; }
    [[nodiscard]] bool mouseDown() const { return mouseDown_; }
    [[nodiscard]] bool clicked() const { return clicked_; }

    void pushModal(const Rect& rect);
    void popModal();

    void panel(const Rect& rect, float radius = -1.f, bool blur = true);

    // What the launcher groups things in: a flat surface with a hairline border.
    void card(const Rect& rect, float hover = 0.f);

    // Two or more lines, starting at the top of the bounds.
    void paragraph(std::string_view value, const Rect& bounds, const Color& color, float size,
                   FontWeight weight = FontWeight::Regular);

    void text(std::string_view value, const Rect& bounds, const Color& color, float size,
              FontWeight weight = FontWeight::Medium, TextAlign align = TextAlign::Left);

    void sectionHeader(std::string_view label, const Rect& bounds);

    bool button(const UiId& id, const Rect& rect, std::string_view label, bool primary = false,
                bool enabled = true);

    bool iconButton(const UiId& id, const Rect& rect, Icon icon, const Color& tint = Color{},
                    float scale = 1.f);

    bool navRow(const UiId& id, const Rect& rect, Icon icon, std::string_view label, bool selected);

    // The way out of an interface, drawn rather than written: see the note by the
    // implementation.
    bool closeButton(const UiId& id, const Rect& rect);

    static constexpr float kSwitchWidth = 42.f;
    static constexpr float kSwitchHeight = 24.f;
    bool toggle(const UiId& id, const Rect& rect, bool& value);

    bool chip(const UiId& id, const Rect& rect, std::string_view label, bool selected);

    bool resetButton(const UiId& id, const Rect& rect, bool visible);

    /// A label with its explanation underneath, for the left of a settings row.
    void rowLabel(const Rect& rect, std::string_view label, std::string_view description);
    /// Width of the translated text.
    [[nodiscard]] float textWidth(std::string_view text, float size, FontWeight weight) const;
    /// Wide enough for the translated label.
    [[nodiscard]] float buttonWidth(std::string_view label) const;

    bool toggleRow(const UiId& id, const Rect& rect, std::string_view label,
                   std::string_view description, bool& value);

    bool slider(const UiId& id, const Rect& rect, float& value, float minimum, float maximum,
                std::string_view suffix = {}, float step = 0.f);

    bool sliderRow(const UiId& id, const Rect& rect, std::string_view label,
                   std::string_view description, float& value, float minimum, float maximum,
                   std::string_view suffix = {}, float step = 0.f);

    // Options are translated unless they are the player's own names.
    bool dropdown(const UiId& id, const Rect& rect, std::string& value,
                  const std::vector<std::string>& options, bool translate = true);

    bool textField(const UiId& id, const Rect& rect, std::string& value,
                   std::string_view placeholder = {}, size_t maxLength = 64);

    // Puts the caret in a text field nothing has been clicked in yet — what opening
    // the menu straight on its search field needs.
    void focusText(const UiId& id);

    bool colorPicker(const UiId& id, const Rect& rect, Color& value, bool withAlpha = true);

    bool colorRow(const UiId& id, const Rect& rect, std::string_view label,
                  std::string_view description, Color& value);

    bool keybindField(const UiId& id, const Rect& rect, Keybind& value);

    int segmented(const UiId& id, const Rect& rect, const std::vector<std::string>& options,
                  int selected);

    float beginScroll(const UiId& id, const Rect& rect, float contentHeight);
    void endScroll();

    float animate(const UiId& id, bool active, float speed = 16.f);

    [[nodiscard]] bool hovered(const UiId& id) const { return hot_ == id; }

    // A card drawn by hand needs the same hit test as the built-in widgets: it is
    // what makes an id hot, and both hovered() and the click read from that. Call
    // it before animate(), so the hover lands on the frame that sees it.
    bool hoverAndClick(const UiId& id, const Rect& rect, bool enabled = true);

private:
    Ui() = default;

    [[nodiscard]] bool interactable(const Rect& rect) const;

    void drainInput();

    Renderer* renderer_ = nullptr;
    float delta_ = 0.f;

    Vec2 mouse_;
    Vec2 mouseDelta_;
    bool mouseDown_ = false;
    bool clicked_ = false;
    bool released_ = false;
    float wheel_ = 0.f;

    UiId hot_;
    UiId active_;
    UiId focused_;
    UiId capturingKeybind_;

    // A list or a colour picker floats above whatever is laid out after its field. It
    // is drawn at the end of the frame, takes the mouse from what it covers, and
    // hands its choice to the field on the next frame.
    struct Popup {
        UiId id;
        Rect anchor;
        Rect area;
        std::vector<std::string> options;
        bool translate = true;
        bool picker = false;
        bool seen = false;
        bool drawn = false;
        int chosen = -1;
        int selected = -1;
        Color color;
    };
    Popup popup_;
    bool inPopup_ = false;
    void openPopup(const UiId& id, bool picker);
    void drawPopup();

    std::atomic<bool> focusedText_{false};
    std::atomic<bool> popupOpen_{false};
    std::atomic<bool> closePopup_{false};
    uint32_t surrogate_ = 0;
    std::vector<uint32_t> pendingChars_;
    std::vector<int> pendingKeys_;

    // Filled by the window procedure, applied by the render thread in drainInput().
    mutable std::mutex inputMutex_;
    std::vector<MouseEvent> queuedMouse_;
    std::vector<MouseEvent> mouseBuffer_;
    std::vector<int> queuedKeys_;
    std::vector<uint32_t> queuedChars_;

    std::vector<Rect> modalStack_;

    struct ScrollState {
        interface_core::Scroll motion{};
        Rect view;
    };
    std::unordered_map<uint32_t, ScrollState> scrolls_;
    std::vector<UiId> scrollStack_;

    std::unordered_map<uint32_t, float> animations_;
    std::unordered_map<uint32_t, float> pickerHue_;
};

inline Ui& ui() { return Ui::get(); }

}
