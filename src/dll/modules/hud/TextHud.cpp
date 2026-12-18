#include "TextHud.hpp"

#include <algorithm>

#include "dll/ui/Theme.hpp"

namespace velyx {

TextHud::TextHud(std::string id, std::string name, std::string description, Vec2 defaultPosition,
                 HudAnchor defaultAnchor)
    : HudModule(std::move(id), std::move(name), std::move(description), defaultPosition,
                defaultAnchor) {}

void TextHud::addTextSettings(bool defaultShowLabel) {
    settings.header("Content");
    settings.toggle("showLabel", "Show labels", defaultShowLabel);
    settings.toggle("labelAccent", "Labels in the accent colour", true);
    settings.dropdown("textAlign", "Alignment", "Left", {"Left", "Centre", "Right"});
    settings.slider("lineSpacing", "Line spacing", 1.15f, 0.8f, 2.f, "", "x");

    if (Setting* accent = settings.find("labelAccent")) {
        accent->visibleWhen = [this] { return settings.value<bool>("showLabel", true); };
    }
}

float TextHud::lineSpacing() const { return settings.value<float>("lineSpacing", 1.15f); }

Vec2 TextHud::contentSize(Renderer& renderer) {
    cached_ = rows();
    if (cached_.empty()) return {};

    const FontSpec labelSpec = fontFor(1.f, FontWeight::SemiBold);
    const FontSpec valueSpec = fontFor(1.f, FontWeight::Medium);
    const bool showLabel = settings.value<bool>("showLabel", true);

    float width = 0.f;
    float height = 0.f;
    const float lineHeight = valueSpec.size * lineSpacing();

    // Both passes run on the same frame. Keep the measured widths so drawing
    // needs no additional layout lookups, even for centered or right-aligned rows.
    for (Row& row : cached_) {
        if (showLabel && !row.label.empty()) {
            row.label += ' ';
            row.labelWidth = renderer.measure(row.label, labelSpec).x;
        }
        row.width = row.labelWidth + renderer.measure(row.value, valueSpec).x;
        width = std::max(width, row.width);
        height += lineHeight;
    }
    return {std::ceil(width), std::ceil(height)};
}

void TextHud::drawContent(Renderer& renderer, const Rect& content) {
    if (cached_.empty()) return;

    const auto& active = theme();
    const FontSpec labelSpec = fontFor(1.f, FontWeight::SemiBold);
    const FontSpec valueSpec = fontFor(1.f, FontWeight::Medium);

    const bool showLabel = settings.value<bool>("showLabel", true);
    const bool labelAccent = settings.value<bool>("labelAccent", true);
    const bool shadow = settings.value<bool>("textShadow", false);
    const std::string align = settings.value<std::string>("textAlign", "Left");

    const Color baseText = textColor();
    const Color labelColor = labelAccent ? active.liveAccent() : baseText.fade(0.7f);

    const float lineHeight = valueSpec.size * lineSpacing();
    float y = content.top;

    for (const Row& row : cached_) {
        const bool hasLabel = showLabel && !row.label.empty();
        const float labelWidth = row.labelWidth;
        const float rowWidth = row.width;
        float x = content.left;
        if (align == "Centre") {
            x = content.left + (content.width() - rowWidth) * 0.5f;
        } else if (align == "Right") {
            x = content.right - rowWidth;
        }

        const Rect line{x, y, content.right, y + lineHeight};

        if (hasLabel) {
            const Rect labelRect{x, y, x + labelWidth + 1.f, line.bottom};
            if (shadow) {
                renderer.textShadowed(row.label, labelRect, labelColor, labelSpec);
            } else {
                renderer.text(row.label, labelRect, labelColor, labelSpec);
            }
        }

        const Color valueColor = row.valueColor.value_or(baseText);
        const Rect valueRect{x + labelWidth, y, content.right, line.bottom};

        if (shadow) {
            renderer.textShadowed(row.value, valueRect, valueColor, valueSpec);
        } else {
            renderer.text(row.value, valueRect, valueColor, valueSpec);
        }

        y += lineHeight;
    }
}

}
