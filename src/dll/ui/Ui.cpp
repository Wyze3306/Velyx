#include "Ui.hpp"

#include <windows.h>

#include <algorithm>

#include "core/Lang.hpp"
#include "core/Strings.hpp"
#include "dll/hook/hooks/WindowHook.hpp"
#include "dll/ui/AnimationCore.hpp"
#include "dll/ui/Theme.hpp"

namespace velyx {
namespace {

constexpr float kRowLabelSize = 14.f;
constexpr float kRowDescriptionSize = 12.f;

FontSpec makeFont(float size, FontWeight weight, TextAlign align, TextVAlign valign) {
    const auto& active = theme();

    FontSpec spec;
    spec.family = active.fontFamily;
    spec.size = size * active.fontScale;
    spec.weight = weight;
    spec.letterSpacing = active.letterSpacing;
    spec.align = align;
    spec.valign = valign;
    return spec;
}

// "8 px" and "1,25x" rather than "8.00px" and "1.25x": as many decimals as the range
// deserves, none that say nothing, and the separator the language uses.
std::string sliderValue(float value, float minimum, float maximum, float step,
                        std::string_view unit) {
    // A share of one reads better as a percentage.
    if (unit.empty() && minimum >= 0.f && maximum == 1.f && step < 1.f) {
        return std::to_string(std::lround(value * 100.f)) + (lang::code() == "fr" ? " %" : "%");
    }
    const float range = maximum - minimum;
    const int decimals = step >= 1.f || range >= 50.f ? 0 : range >= 10.f ? 1 : 2;
    std::string text = strings::formatFloat(value, decimals);
    if (text.find('.') != std::string::npos) {
        while (text.back() == '0') text.pop_back();
        if (text.back() == '.') text.pop_back();
    }
    if (text == "-0") text = "0";
    if (lang::code() == "fr") std::ranges::replace(text, '.', ',');
    const bool word = !unit.empty() && unit != "x" && std::isalpha(static_cast<unsigned char>(unit.front()));
    if (word) text += ' ';
    return text.append(unit);
}

}

UiId::UiId(std::string_view name, int index) {
    value = strings::hash32(name) ^ (static_cast<uint32_t>(index) * 2654435761u);
    if (value == 0) value = 1;
}

Ui& Ui::get() {
    static Ui instance;
    return instance;
}

void Ui::beginOverlayFrame() { drainInput(); }

void Ui::endOverlayFrame() {
    clicked_ = false;
    released_ = false;
    wheel_ = 0.f;
    mouseDelta_ = {};
    pendingChars_.clear();
    pendingKeys_.clear();

    // Its field scrolled away, its page closed, or Escape was pressed.
    if (closePopup_.exchange(false) || (popup_.id && !popup_.seen)) popup_ = {};
    popup_.seen = popup_.drawn = false;
    popupOpen_ = static_cast<bool>(popup_.id);

    if (!mouseDown_) active_ = UiId{};
}

void Ui::beginFrame(Renderer& renderer, float deltaSeconds) {
    renderer_ = &renderer;
    delta_ = deltaSeconds;
    hot_ = UiId{};
}

void Ui::endFrame() {
    drawPopup();
    renderer_ = nullptr;
}

// The window procedure runs on the game's message thread while the widgets are
// walked from the render thread inside Present, so input is queued here and
// applied at the top of a frame instead. That keeps the per-frame state owned by
// one thread, and it is also what makes a click reliable: applied at the frame
// boundary, it stays true for the whole frame that tests it, where a click landing
// mid-frame used to be wiped by endFrame() before any widget saw it.
void Ui::feedMouse(const MouseEvent& event) {
    const std::lock_guard<std::mutex> guard(inputMutex_);
    // Coalesce consecutive moves, keeping clicks and wheel events in order.
    if (!queuedMouse_.empty() && event.action == MouseAction::Move &&
        queuedMouse_.back().action == MouseAction::Move) {
        queuedMouse_.back() = event;
    } else if (queuedMouse_.size() < kMaxQueuedInput) {
        queuedMouse_.push_back(event);
    } else if (event.action == MouseAction::Release && event.button == MouseButton::Left) {
        queuedMouse_.back() = event;
    }
}

void Ui::feedKey(const KeyEvent& event) {
    if (!event.down) return;
    const std::lock_guard<std::mutex> guard(inputMutex_);
    if (queuedKeys_.size() < kMaxQueuedInput) queuedKeys_.push_back(event.key);
    if ((event.key == VK_BACK || event.key == VK_RETURN || event.key == VK_ESCAPE) &&
        queuedChars_.size() < kMaxQueuedInput) {
        queuedChars_.push_back(static_cast<uint32_t>(event.key));
    }
}

void Ui::feedChar(const CharEvent& event) {
    if (event.codepoint < 32 || event.codepoint == 127) return;
    const std::lock_guard<std::mutex> guard(inputMutex_);
    if (queuedChars_.size() < kMaxQueuedInput) queuedChars_.push_back(event.codepoint);
}

void Ui::drainInput() {
    // Swap retained buffers so mouse motion and typing do not allocate a
    // fresh queue every frame.
    mouseBuffer_.clear();
    pendingKeys_.clear();
    pendingChars_.clear();
    {
        const std::lock_guard<std::mutex> guard(inputMutex_);
        mouseBuffer_.swap(queuedMouse_);
        pendingKeys_.swap(queuedKeys_);
        pendingChars_.swap(queuedChars_);
    }

    for (const MouseEvent& event : mouseBuffer_) {
        if (event.action != MouseAction::Wheel) {
            mouseDelta_ += event.position - mouse_;
            mouse_ = event.position;
        }
        switch (event.action) {
            case MouseAction::Move:
                break;
            case MouseAction::Press:
                if (event.button == MouseButton::Left) {
                    mouseDown_ = true;
                    clicked_ = true;
                }
                break;
            case MouseAction::Release:
                if (event.button == MouseButton::Left) {
                    mouseDown_ = false;
                    released_ = true;
                }
                break;
            case MouseAction::Wheel:
                wheel_ += event.wheelDelta;
                break;
        }
    }
}

void Ui::pushModal(const Rect& rect) { modalStack_.push_back(rect); }
void Ui::popModal() {
    if (!modalStack_.empty()) modalStack_.pop_back();
}

bool Ui::interactable(const Rect& rect) const {
    if (!inPopup_ && popup_.id && popup_.area.contains(mouse_)) return false;
    if (modalStack_.empty()) return true;

    return modalStack_.back().contains(mouse_) && rect.intersects(modalStack_.back());
}

bool Ui::hoverAndClick(const UiId& id, const Rect& rect, bool enabled) {
    if (!enabled) return false;

    const bool inside = rect.contains(mouse_) && interactable(rect);
    if (inside) hot_ = id;

    if (inside && clicked_) {
        active_ = id;
        focused_ = UiId{};
        focusedText_ = false;
        return true;
    }
    return false;
}

float Ui::animate(const UiId& id, bool active, float speed) {
    float& value = animations_[id.value];
    value = animation::velyx_ui_step(value, active ? 1.f : 0.f, delta_, speed, theme().animationSpeed);
    return value;
}

void Ui::panel(const Rect& rect, float radius, bool blur) {
    const auto& active = theme();
    const float r = radius < 0.f ? active.panelRadius : radius;

    if (active.shadows) {
        renderer_->dropShadow(rect, active.shadowColor, r, active.shadowSpread, {0.f, 6.f});
    }
    if (blur && active.blur) {
        renderer_->blurBehind(rect, active.blurSigma, r);
    }

    renderer_->fillRounded(rect, active.background.withAlpha(active.panelOpacity), r);
    renderer_->strokeRounded(rect, active.border, r, active.borderWidth);
}

void Ui::card(const Rect& rect, float hover) {
    const auto& active = theme();
    renderer_->fillRounded(rect, lerp(active.surface, active.surfaceHover, hover), active.cardRadius());
    renderer_->strokeRounded(rect, lerp(active.border, active.liveAccent(), hover * 0.55f),
                             active.cardRadius(), active.borderWidth);
}

void Ui::paragraph(std::string_view value, const Rect& bounds, const Color& color, float size,
                   FontWeight weight) {
    FontSpec spec = makeFont(size, weight, TextAlign::Left, TextVAlign::Top);
    spec.wrap = true;
    // Whole lines only: a third one cut in half reads as a mistake.
    const float line = spec.size * 1.28f;
    const float lines = std::max(1.f, std::floor(bounds.height() / line + 0.05f));
    const Rect box{bounds.left, bounds.top, bounds.right, bounds.top + lines * line + 1.f};
    renderer_->pushClip(box);
    renderer_->text(tr(value), box, color, spec);
    renderer_->popClip();
}

void Ui::text(std::string_view value, const Rect& bounds, const Color& color, float size,
              FontWeight weight, TextAlign align) {
    renderer_->text(tr(value), bounds, color, makeFont(size, weight, align, TextVAlign::Middle));
}

void Ui::sectionHeader(std::string_view label, const Rect& bounds) {
    const auto& active = theme();

    renderer_->text(tr(label), bounds, active.text,
                    makeFont(15.f, FontWeight::SemiBold, TextAlign::Left, TextVAlign::Middle));
}

bool Ui::button(const UiId& id, const Rect& rect, std::string_view label, bool primary,
                bool enabled) {
    const auto& active = theme();
    const bool pressed = hoverAndClick(id, rect, enabled);
    const float hover = animate(id, hovered(id) && enabled);

    Color background;
    Color foreground;

    if (primary) {
        background = hover > 0.5f ? active.liveAccent().lighten(0.06f) : active.liveAccent();
        foreground = background.readableForeground();
    } else {
        background = lerp(active.isLight() ? active.background : active.border, active.selection(),
                          hover);
        foreground = active.text;
    }

    if (!enabled) {
        background = background.fade(0.4f);
        foreground = foreground.fade(0.45f);
    }

    renderer_->fillRounded(rect, background, active.radius);
    if (!primary) {
        renderer_->strokeRounded(rect, lerp(active.border, active.liveAccent(), hover)
                                           .fade(enabled ? 1.f : 0.45f),
                                 active.radius, active.borderWidth);
    }

    renderer_->text(tr(label), rect, foreground,
                    makeFont(13.f, FontWeight::SemiBold, TextAlign::Center, TextVAlign::Middle));

    return pressed;
}

bool Ui::iconButton(const UiId& id, const Rect& rect, Icon icon, const Color& tint, float scale) {
    const auto& active = theme();
    const bool pressed = hoverAndClick(id, rect, true);
    const float hover = animate(id, hovered(id));

    if (hover > 0.01f) {
        renderer_->fillRounded(rect, active.selection().fade(hover), active.radius * 0.9f);
    }
    drawIcon(*renderer_, icon, rect.center(), lerp(tint, active.liveAccent(), hover), scale);
    return pressed;
}

bool Ui::navRow(const UiId& id, const Rect& rect, Icon icon, std::string_view label,
                bool selected) {
    const auto& active = theme();
    const bool pressed = hoverAndClick(id, rect);
    const float hover = animate(id, hovered(id));
    const float on = animate(UiId("nav_on", static_cast<int>(id.value)), selected, 20.f);

    if (hover > 0.01f || on > 0.01f) {
        renderer_->fillRounded(rect, lerp(active.border.fade(hover * 0.8f), active.selection(), on),
                               active.radius * 0.9f);
    }
    const Color color = lerp(active.text, active.liveAccent(), on);
    drawIcon(*renderer_, icon, {rect.left + 23.f, rect.center().y}, color);
    renderer_->text(tr(label), Rect{rect.left + 44.f, rect.top, rect.right - 6.f, rect.bottom},
                    color, makeFont(14.f, FontWeight::Medium, TextAlign::Left, TextVAlign::Middle));
    return pressed;
}

// Two strokes rather than a glyph. The bundled families have no ✕ between them, and
// what a missing glyph falls back to belongs to the machine the client is running on —
// on one without that fallback the button came out blank, which is no way to offer the
// way back to the game.
bool Ui::closeButton(const UiId& id, const Rect& rect) {
    const auto& active = theme();
    const bool pressed = hoverAndClick(id, rect, true);
    const float hover = animate(id, hovered(id));

    if (hover > 0.01f) {
        renderer_->fillRounded(rect, active.danger.fade(hover * 0.85f), active.radius * 0.75f);
    }

    const Color color = lerp(active.textMuted, active.text, hover);
    const Vec2 centre = rect.center();
    const float arm = std::min(6.f, std::min(rect.width(), rect.height()) * 0.25f);

    renderer_->line({centre.x - arm, centre.y - arm}, {centre.x + arm, centre.y + arm}, color,
                    1.8f);
    renderer_->line({centre.x - arm, centre.y + arm}, {centre.x + arm, centre.y - arm}, color,
                    1.8f);

    return pressed;
}

bool Ui::toggle(const UiId& id, const Rect& rect, bool& value) {
    const auto& active = theme();

    const Rect track{rect.right - kSwitchWidth, rect.center().y - kSwitchHeight * 0.5f, rect.right,
                     rect.center().y + kSwitchHeight * 0.5f};

    const bool pressed = hoverAndClick(id, rect);
    if (pressed) value = !value;

    const float on = animate(UiId("toggle_state", static_cast<int>(id.value)), value, 18.f);
    const float hover = animate(id, hovered(id));

    const Color trackColor = lerp(active.textMuted, active.liveAccent(), on);
    renderer_->fillRounded(track, trackColor, track.height() * 0.5f);
    if (hover > 0.01f) {
        renderer_->strokeRounded(track.inflated(2.f), active.liveAccent().fade(hover),
                                 track.height() * 0.5f + 2.f, 1.f);
    }

    const float knobRadius = track.height() * 0.5f - 3.f;
    const float knobX = lerp(track.left + knobRadius + 3.f, track.right - knobRadius - 3.f, on);

    renderer_->fillCircle({knobX, track.center().y}, knobRadius,
                          lerp(active.surface, active.onAccent(), on));

    return pressed;
}

void Ui::rowLabel(const Rect& rect, std::string_view label, std::string_view description) {
    const auto& active = theme();
    const float height = rect.height();
    const bool alone = description.empty();
    renderer_->text(tr(label),
                    Rect{rect.left, rect.top + (alone ? 0.f : 6.f), rect.right,
                         alone ? rect.bottom : rect.top + height * 0.55f},
                    active.text,
                    makeFont(kRowLabelSize, FontWeight::Medium, TextAlign::Left, TextVAlign::Middle));
    if (alone) return;
    renderer_->text(tr(description),
                    Rect{rect.left, rect.top + height * 0.5f, rect.right, rect.bottom - 5.f},
                    active.textMuted,
                    makeFont(kRowDescriptionSize, FontWeight::Regular, TextAlign::Left,
                             TextVAlign::Middle));
}

float Ui::textWidth(std::string_view text, float size, FontWeight weight) const {
    return std::ceil(renderer_->measure(tr(text), makeFont(size, weight, TextAlign::Left,
                                                           TextVAlign::Middle)).x);
}

float Ui::buttonWidth(std::string_view label) const {
    return std::max(110.f, textWidth(label, 13.f, FontWeight::SemiBold) + 28.f);
}

bool Ui::toggleRow(const UiId& id, const Rect& rect, std::string_view label,
                   std::string_view description, bool& value) {
    const auto& active = theme();
    const float hover = animate(UiId("row", static_cast<int>(id.value)), hovered(id));

    if (hover > 0.01f) {
        renderer_->fillRounded(rect, active.surfaceHover.fade(0.5f * hover), active.radius);
    }

    const float inset = active.spacing * 1.25f;
    rowLabel(Rect{rect.left + inset, rect.top, rect.right - kSwitchWidth - inset * 2.f, rect.bottom},
             label, description);

    return toggle(id, Rect{rect.left, rect.top, rect.right - inset, rect.bottom}, value);
}

bool Ui::slider(const UiId& id, const Rect& rect, float& value, float minimum, float maximum,
                std::string_view suffix, float step) {
    const auto& active = theme();

    const float trackHeight = 4.f;
    const Rect track{rect.left, rect.center().y - trackHeight * 0.5f, rect.right,
                     rect.center().y + trackHeight * 0.5f};

    const Rect grabArea = rect.inflated(4.f);
    hoverAndClick(id, grabArea);

    bool changed = false;
    if (active_ == id && mouseDown_) {
        const float next = interface_core::velyx_slider_value(
            mouse_.x - track.left, track.width(), minimum, maximum, step);
        if (next != value) {
            value = next;
            changed = true;
        }
    }

    const float t = maximum > minimum ? clamp((value - minimum) / (maximum - minimum), 0.f, 1.f)
                                      : 0.f;
    const float hover = animate(id, hovered(id) || active_ == id);

    renderer_->fillRounded(track, active.border, trackHeight * 0.5f);

    const Rect filled{track.left, track.top, lerp(track.left, track.right, t), track.bottom};
    if (filled.width() > 0.5f) {
        renderer_->fillGradient(filled, active.liveAccentDeep(), active.liveAccent(), 0.f,
                                trackHeight * 0.5f);
    }

    const Vec2 knob{filled.right, track.center().y};
    renderer_->fillCircle(knob, 8.f + hover, active.liveAccent());
    renderer_->fillCircle(knob, 5.5f + hover, active.surface);

    if (!suffix.empty()) {
        renderer_->text(sliderValue(value, minimum, maximum, step, suffix),
                        Rect{rect.left, rect.top - 18.f, rect.right, rect.top},
                        active.textMuted.fade(0.6f + hover * 0.4f),
                        makeFont(11.f, FontWeight::Medium, TextAlign::Right, TextVAlign::Middle));
    }

    return changed;
}

bool Ui::sliderRow(const UiId& id, const Rect& rect, std::string_view label,
                   std::string_view description, float& value, float minimum, float maximum,
                   std::string_view suffix, float step) {
    const auto& active = theme();
    const float inset = active.spacing * 1.25f;

    const Rect labelRect{rect.left + inset, rect.top, rect.right - inset,
                         rect.top + rect.height() * 0.45f};
    renderer_->text(tr(label), labelRect, active.text,
                    makeFont(kRowLabelSize, FontWeight::Medium, TextAlign::Left, TextVAlign::Middle));

    if (!description.empty()) {
        const float width = renderer_->measure(tr(label), makeFont(kRowLabelSize, FontWeight::Medium,
                                                                   TextAlign::Left, TextVAlign::Middle)).x;
        renderer_->text(tr(description), Rect{labelRect.left + width + 10.f, labelRect.top,
                                              labelRect.right - 76.f, labelRect.bottom},
                        active.textMuted, makeFont(kRowDescriptionSize, FontWeight::Regular,
                                                   TextAlign::Left, TextVAlign::Middle));
    }

    renderer_->text(sliderValue(value, minimum, maximum, step, suffix), labelRect,
                    active.liveAccent(),
                    makeFont(kRowLabelSize, FontWeight::SemiBold, TextAlign::Right,
                             TextVAlign::Middle));

    const Rect trackRect{rect.left + inset, rect.top + rect.height() * 0.5f, rect.right - inset,
                         rect.bottom - 6.f};
    return slider(id, trackRect, value, minimum, maximum, {}, step);
}

bool Ui::dropdown(const UiId& id, const Rect& rect, std::string& value,
                  const std::vector<std::string>& options, bool translate) {
    const auto label = [&](const std::string& option) {
        return translate ? tr(option) : std::string_view(option);
    };
    const auto& active = theme();
    if (hoverAndClick(id, rect)) {
        if (popup_.id == id) popup_ = {};
        else openPopup(id, false);
    }
    const bool open = popup_.id == id;

    const float hover = animate(id, hovered(id) || open);
    renderer_->fillRounded(rect, lerp(active.surface, active.surfaceHover, hover), active.radius);
    renderer_->strokeRounded(rect, open ? active.liveAccent() : active.border.fade(0.6f),
                             active.radius, active.borderWidth);

    const float inset = active.spacing;
    renderer_->text(label(value), Rect{rect.left + inset, rect.top, rect.right - 24.f, rect.bottom},
                    active.text, makeFont(13.f, FontWeight::Medium, TextAlign::Left,
                                          TextVAlign::Middle));

    const Vec2 centre{rect.right - 14.f, rect.center().y};
    const float rotation = animate(UiId("chev", static_cast<int>(id.value)), open) * 180.f;
    renderer_->pushRotation(rotation, centre);
    drawIcon(*renderer_, Icon::Chevron, centre, active.textMuted);
    renderer_->popTransform();

    if (popup_.id != id) return false;
    popup_.seen = true;
    popup_.anchor = rect;
    popup_.options = options;
    popup_.translate = translate;
    popup_.selected = -1;
    if (popup_.chosen >= 0) {
        const int choice = popup_.chosen;
        popup_ = {};
        if (choice >= static_cast<int>(options.size())) return false;
        const auto& next = options[static_cast<size_t>(choice)];
        if (next == value) return false;
        value = next;
        return true;
    }
    for (size_t i = 0; i < options.size(); ++i) {
        if (options[i] == value) popup_.selected = static_cast<int>(i);
    }
    return false;
}

void Ui::openPopup(const UiId& id, bool picker) {
    popup_ = {};
    popup_.id = id;
    popup_.picker = picker;
}

void Ui::drawPopup() {
    if (!popup_.id || !popup_.seen || popup_.drawn || popup_.chosen >= 0) return;
    popup_.drawn = true;

    const auto& active = theme();
    constexpr float kItem = 30.f;
    const float content = static_cast<float>(popup_.options.size()) * kItem;
    const float height = popup_.picker ? 200.f : std::min(content, kItem * 8.f) + 8.f;
    const Rect& from = popup_.anchor;
    // Above the field when there is no room below it.
    const bool below = from.bottom + 4.f + height <= renderer_->screenSize().y - 6.f;
    const float top = below ? from.bottom + 4.f : std::max(6.f, from.top - 4.f - height);
    const Rect area{from.left, top, from.right, top + height};
    popup_.area = area;

    inPopup_ = true;
    panel(area, active.radius, false);
    renderer_->fillRounded(area.inflated(-1.f), active.background.withAlpha(1.f), active.radius);

    if (popup_.picker) {
        colorPicker(UiId("picker", static_cast<int>(popup_.id.value)), area.inflated(-12.f),
                    popup_.color);
    } else {
        const Rect view = area.inflated(-4.f);
        pushModal(view);
        float y = view.top + beginScroll(UiId("popup_list", static_cast<int>(popup_.id.value)),
                                         view, content);
        for (size_t i = 0; i < popup_.options.size(); ++i, y += kItem) {
            const Rect item{view.left, y, view.right, y + kItem - 2.f};
            if (!item.intersects(view)) continue;
            const UiId itemId("popup_item",
                              static_cast<int>(popup_.id.value) + static_cast<int>(i) * 7);
            const bool selected = static_cast<int>(i) == popup_.selected;
            if (hoverAndClick(itemId, item)) {
                popup_.chosen = static_cast<int>(i);
            }
            const float hover = animate(itemId, hovered(itemId));
            if (hover > 0.01f || selected) {
                renderer_->fillRounded(item, selected ? active.selection()
                                                      : active.border.fade(hover),
                                       active.radius * 0.8f);
            }
            const auto& option = popup_.options[i];
            renderer_->text(popup_.translate ? tr(option) : std::string_view(option),
                            Rect{item.left + 10.f, item.top, item.right - 8.f, item.bottom},
                            selected ? active.liveAccent() : active.text,
                            makeFont(13.f, selected ? FontWeight::SemiBold : FontWeight::Medium,
                                     TextAlign::Left, TextVAlign::Middle));
        }
        endScroll();
        popModal();
    }
    inPopup_ = false;

    if (clicked_ && !area.contains(mouse_) && !from.contains(mouse_)) popup_ = {};
}

void Ui::focusText(const UiId& id) {
    if (focused_ != id) surrogate_ = 0;
    focused_ = id;
    focusedText_ = static_cast<bool>(id);
}

bool Ui::textField(const UiId& id, const Rect& rect, std::string& value,
                   std::string_view placeholder, size_t maxLength) {
    const auto& active = theme();
    const bool inside = rect.contains(mouse_) && interactable(rect);
    if (inside) hot_ = id;
    if (clicked_) {
        if (inside) {
            focusText(id);
        } else if (focused_ == id) {
            focused_ = UiId{};
            focusedText_ = false;
        }
    }

    bool changed = false;
    if (focused_ == id && !pendingChars_.empty()) {
        interface_core::Edit edit{value.size(), surrogate_, 0u, 0u};
        const auto capacity = std::max(value.size(), std::min(maxLength,
            value.size() + pendingChars_.size() * 4));
        value.resize(capacity);
        interface_core::velyx_ui_edit(&edit, value.data(), value.size(), pendingChars_.data(),
                                      pendingChars_.size());
        value.resize(edit.length);
        surrogate_ = edit.surrogate;
        changed = edit.changed != 0;
        pendingChars_.clear();
        if (edit.blur) {
            focused_ = UiId{};
            focusedText_ = false;
        }
    }

    const bool focused = focused_ == id;
    const float glow = animate(id, focused || hovered(id));
    renderer_->fillRounded(rect, active.surface, active.radius);
    renderer_->strokeRounded(rect, focused ? active.liveAccent() : active.border.fade(0.5f + glow * 0.4f),
                             active.radius, active.borderWidth + (focused ? 0.5f : 0.f));

    const Rect inner{rect.left + active.spacing, rect.top, rect.right - active.spacing, rect.bottom};
    const bool showPlaceholder = value.empty() && !placeholder.empty();

    renderer_->text(showPlaceholder ? tr(placeholder) : std::string_view(value), inner,
                    showPlaceholder ? active.textMuted.fade(0.7f) : active.text,
                    makeFont(13.f, FontWeight::Regular, TextAlign::Left, TextVAlign::Middle));

    if (focused) {

        const auto ms = GetTickCount64() % 1000;
        if (ms < 550) {
            const float width =
                renderer_->measure(value, makeFont(13.f, FontWeight::Regular, TextAlign::Left,
                                                   TextVAlign::Middle)).x;
            const float x = std::min(inner.left + width + 1.f, inner.right - 2.f);
            renderer_->line({x, rect.top + 6.f}, {x, rect.bottom - 6.f}, active.liveAccent(), 1.5f);
        }
    }

    return changed;
}

bool Ui::colorPicker(const UiId& id, const Rect& rect, Color& value, bool withAlpha) {
    const auto& active = theme();

    float hue, saturation, brightness;
    value.toHsv(hue, saturation, brightness);

    auto& storedHue = pickerHue_[id.value];
    if (saturation > 0.01f) storedHue = hue;
    hue = storedHue;

    bool changed = false;

    const float trackHeight = 14.f;
    const float gap = 8.f;
    const float squareSize = rect.height() - (withAlpha ? (trackHeight + gap) * 2.f
                                                        : trackHeight + gap);

    const Rect square{rect.left, rect.top, rect.left + squareSize, rect.top + squareSize};

    renderer_->fillRect(square, Color::fromHsv(hue, 1.f, 1.f));
    renderer_->fillGradient(square, Color{1.f, 1.f, 1.f, 1.f}, Color{1.f, 1.f, 1.f, 0.f}, 0.f);
    renderer_->fillGradient(square, Color{0.f, 0.f, 0.f, 0.f}, Color{0.f, 0.f, 0.f, 1.f}, 90.f);
    renderer_->strokeRect(square, active.border, 1.f);

    const UiId squareId("sv", static_cast<int>(id.value));
    hoverAndClick(squareId, square);
    if (active_ == squareId && mouseDown_) {
        saturation = clamp((mouse_.x - square.left) / square.width(), 0.f, 1.f);
        brightness = 1.f - clamp((mouse_.y - square.top) / square.height(), 0.f, 1.f);
        value = Color::fromHsv(hue, saturation, brightness, value.a);
        changed = true;
    }

    const Vec2 marker{square.left + saturation * square.width(),
                      square.top + (1.f - brightness) * square.height()};
    renderer_->strokeCircle(marker, 5.f, Color{1.f, 1.f, 1.f, 0.9f}, 2.f);
    renderer_->strokeCircle(marker, 6.5f, Color{0.f, 0.f, 0.f, 0.35f}, 1.f);

    const Rect hueTrack{rect.left, square.bottom + gap, rect.right, square.bottom + gap + trackHeight};

    constexpr int kHueSteps = 24;
    for (int i = 0; i < kHueSteps; ++i) {
        const float t0 = static_cast<float>(i) / kHueSteps;
        const float t1 = static_cast<float>(i + 1) / kHueSteps;
        const Rect band{lerp(hueTrack.left, hueTrack.right, t0), hueTrack.top,
                        lerp(hueTrack.left, hueTrack.right, t1) + 1.f, hueTrack.bottom};
        renderer_->fillGradient(band, Color::fromHsv(t0 * 360.f, 1.f, 1.f),
                                Color::fromHsv(t1 * 360.f, 1.f, 1.f), 0.f);
    }
    renderer_->strokeRounded(hueTrack, active.border, trackHeight * 0.5f, 1.f);

    const UiId hueId("hue", static_cast<int>(id.value));
    hoverAndClick(hueId, hueTrack);
    if (active_ == hueId && mouseDown_) {
        storedHue = clamp((mouse_.x - hueTrack.left) / hueTrack.width(), 0.f, 1.f) * 360.f;
        value = Color::fromHsv(storedHue, std::max(saturation, 0.01f), std::max(brightness, 0.01f),
                               value.a);
        changed = true;
    }

    const float hueX = hueTrack.left + (hue / 360.f) * hueTrack.width();
    renderer_->fillCircle({hueX, hueTrack.center().y}, trackHeight * 0.5f,
                          Color::fromHsv(hue, 1.f, 1.f));
    renderer_->strokeCircle({hueX, hueTrack.center().y}, trackHeight * 0.5f,
                            Color{1.f, 1.f, 1.f, 0.9f}, 2.f);

    if (withAlpha) {
        const Rect alphaTrack{rect.left, hueTrack.bottom + gap, rect.right,
                              hueTrack.bottom + gap + trackHeight};

        const int columns = static_cast<int>(alphaTrack.width() / 7.f);
        for (int i = 0; i < columns; ++i) {
            const Rect cell{alphaTrack.left + static_cast<float>(i) * 7.f, alphaTrack.top,
                            alphaTrack.left + static_cast<float>(i + 1) * 7.f, alphaTrack.bottom};
            renderer_->fillRect(cell, i % 2 == 0 ? Color::rgb8(90, 100, 95)
                                                 : Color::rgb8(60, 70, 65));
        }
        renderer_->fillGradient(alphaTrack, value.withAlpha(0.f), value.withAlpha(1.f), 0.f,
                                trackHeight * 0.5f);
        renderer_->strokeRounded(alphaTrack, active.border, trackHeight * 0.5f, 1.f);

        const UiId alphaId("alpha", static_cast<int>(id.value));
        hoverAndClick(alphaId, alphaTrack);
        if (active_ == alphaId && mouseDown_) {
            value.a = clamp((mouse_.x - alphaTrack.left) / alphaTrack.width(), 0.f, 1.f);
            changed = true;
        }

        const float alphaX = alphaTrack.left + value.a * alphaTrack.width();
        renderer_->fillCircle({alphaX, alphaTrack.center().y}, trackHeight * 0.5f, value);
        renderer_->strokeCircle({alphaX, alphaTrack.center().y}, trackHeight * 0.5f,
                                Color{1.f, 1.f, 1.f, 0.9f}, 2.f);
    }

    return changed;
}

bool Ui::colorRow(const UiId& id, const Rect& rect, std::string_view label,
                  std::string_view description, Color& value) {
    const auto& active = theme();
    const float inset = active.spacing * 1.25f;
    const bool open = popup_.id == id;

    const float hover = animate(UiId("crow", static_cast<int>(id.value)), hovered(id));
    if (hover > 0.01f) {
        renderer_->fillRounded(rect, active.surfaceHover.fade(0.5f * hover), active.radius);
    }

    rowLabel(Rect{rect.left + inset, rect.top, rect.right - inset - 58.f, rect.bottom}, label,
             description);

    const Rect swatch{rect.right - inset - 46.f, rect.center().y - 11.f, rect.right - inset,
                      rect.center().y + 11.f};

    renderer_->fillRounded(swatch, value, active.radius * 0.7f);
    renderer_->strokeRounded(swatch, open ? active.liveAccent() : active.border,
                             active.radius * 0.7f, active.borderWidth);

    if (hoverAndClick(id, rect)) {
        if (open) {
            popup_ = {};
        } else {
            openPopup(id, true);
            popup_.color = value;
        }
    }

    if (popup_.id != id) return false;
    popup_.seen = true;
    const float width = std::min(rect.width() - inset * 2.f, 320.f);
    popup_.anchor = Rect{rect.right - inset - width, rect.top, rect.right - inset, rect.bottom};
    if (popup_.color == value) return false;
    value = popup_.color;
    return true;
}

bool Ui::keybindField(const UiId& id, const Rect& rect, Keybind& value) {
    const auto& active = theme();
    const bool capturing = capturingKeybind_ == id;

    if (hoverAndClick(id, rect)) {
        capturingKeybind_ = capturing ? UiId{} : id;
        return false;
    }

    bool changed = false;

    if (capturing) {
        for (const int key : pendingKeys_) {
            if (key == VK_ESCAPE) {
                value = Keybind{0, false, false, false, value.mode};
            } else if (key == VK_CONTROL || key == VK_SHIFT || key == VK_MENU) {
                continue;
            } else {
                value.key = key;
                value.ctrl = WindowHook::isModifierDown(VK_CONTROL);
                value.shift = WindowHook::isModifierDown(VK_SHIFT);
                value.alt = WindowHook::isModifierDown(VK_MENU);
            }
            capturingKeybind_ = UiId{};
            changed = true;
            break;
        }
    }

    const float glow = animate(id, capturing || hovered(id));
    renderer_->fillRounded(rect, active.surface, active.radius);
    renderer_->strokeRounded(rect, capturing ? active.liveAccent() : active.border.fade(0.5f + glow * 0.4f),
                             active.radius, active.borderWidth);

    renderer_->text(capturing ? tr("Press a key…") : std::string_view(describeKeybind(value)), rect,
                    capturing ? active.liveAccent() : active.text,
                    makeFont(12.5f, FontWeight::Medium, TextAlign::Center, TextVAlign::Middle));

    return changed;
}

int Ui::segmented(const UiId& id, const Rect& rect, const std::vector<std::string>& options,
                  int selected) {
    if (options.empty()) return selected;

    const auto& active = theme();
    renderer_->fillRounded(rect, active.isLight() ? active.background : active.border, active.radius);

    const float itemWidth = rect.width() / static_cast<float>(options.size());
    int result = selected;

    float& indicator = animations_[UiId("seg_indicator", static_cast<int>(id.value)).value];
    indicator = animation::velyx_ui_step(indicator, static_cast<float>(selected), delta_, 18.f,
                                         active.animationSpeed);

    const Rect pill{rect.left + indicator * itemWidth + 3.f, rect.top + 3.f,
                    rect.left + (indicator + 1.f) * itemWidth - 3.f, rect.bottom - 3.f};
    renderer_->fillRounded(pill, active.selection(), active.radius * 0.8f);

    for (size_t i = 0; i < options.size(); ++i) {
        const Rect item{rect.left + static_cast<float>(i) * itemWidth, rect.top,
                        rect.left + static_cast<float>(i + 1) * itemWidth, rect.bottom};

        const UiId itemId("seg", static_cast<int>(id.value) + static_cast<int>(i) * 31);
        if (hoverAndClick(itemId, item)) result = static_cast<int>(i);

        const bool isSelected = static_cast<int>(i) == selected;
        renderer_->text(tr(options[i]), item,
                        isSelected ? active.liveAccent() : active.textMuted,
                        makeFont(12.5f, isSelected ? FontWeight::SemiBold : FontWeight::Medium,
                                 TextAlign::Center, TextVAlign::Middle));
    }

    return result;
}

bool Ui::chip(const UiId& id, const Rect& rect, std::string_view label, bool selected) {
    const auto& active = theme();
    const bool pressed = hoverAndClick(id, rect);
    const float hover = animate(id, hovered(id));
    const float on = animate(UiId("chip_on", static_cast<int>(id.value)), selected, 20.f);

    const float radius = active.radius * 0.9f;

    if (on > 0.01f) {
        renderer_->fillRounded(rect, active.selection().fade(on), radius);
    } else if (hover > 0.01f) {
        renderer_->fillRounded(rect, active.border.fade(hover), radius);
    }

    const Color idle = lerp(active.textMuted, active.text, hover);
    renderer_->text(tr(label), rect, lerp(idle, active.liveAccent(), on),
                    makeFont(13.f, selected ? FontWeight::SemiBold : FontWeight::Medium,
                             TextAlign::Center, TextVAlign::Middle));

    return pressed;
}

bool Ui::resetButton(const UiId& id, const Rect& rect, bool visible) {
    const auto& active = theme();
    const float show = animate(UiId("reset_show", static_cast<int>(id.value)), visible, 18.f);
    if (show <= 0.01f) return false;

    const bool pressed = hoverAndClick(id, rect, visible);
    const float hover = animate(id, hovered(id));

    const Vec2 centre = rect.center();
    const Color colour = lerp(active.textDim, active.text, hover).fade(show);

    renderer_->arc(centre, 5.5f, 1.4f, 40.f, 285.f, colour);
    renderer_->fillPolygon({{centre.x + 4.f, centre.y - 7.5f},
                            {centre.x + 8.f, centre.y - 3.5f},
                            {centre.x + 2.5f, centre.y - 3.f}},
                           colour);

    return pressed;
}

float Ui::beginScroll(const UiId& id, const Rect& rect, float contentHeight) {
    ScrollState& state = scrolls_[id.value];
    state.view = rect;
    const bool consume = wheel_ != 0.f && rect.contains(mouse_) && interactable(rect);
    interface_core::velyx_scroll_step(&state.motion, consume ? wheel_ : 0.f,
                                      contentHeight, rect.height(), delta_, theme().animationSpeed);
    if (consume) wheel_ = 0.f;

    renderer_->pushClip(rect);
    scrollStack_.push_back(id);

    return -state.motion.offset;
}

void Ui::endScroll() {
    if (scrollStack_.empty()) return;

    const UiId id = scrollStack_.back();
    scrollStack_.pop_back();
    renderer_->popClip();

    const ScrollState& state = scrolls_[id.value];
    if (state.motion.height <= 0.f) return;
    const auto& active = theme();
    const float x = state.view.right - 5.f;
    const float top = state.view.top + state.motion.thumb;
    const Rect bar{x - 2.f, top, x + 2.f, top + state.motion.height};
    renderer_->fillRounded(bar, active.textMuted.fade(0.35f), 2.f);
}

}
