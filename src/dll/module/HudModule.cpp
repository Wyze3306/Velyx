#include "HudModule.hpp"
#include "SettingsCore.hpp"

#include <array>

#include "dll/Velyx.hpp"
#include "dll/feature/CrashReporter.hpp"
#include "dll/ui/Theme.hpp"

namespace velyx {
namespace {

constexpr std::array<const char*, 9> kAnchorLabels{
    "Top left", "Top centre", "Top right",
    "Middle left", "Centre", "Middle right",
    "Bottom left", "Bottom centre", "Bottom right",
};

}

const char* anchorLabel(HudAnchor anchor) {
    const auto index = static_cast<size_t>(anchor);
    return index < kAnchorLabels.size() ? kAnchorLabels[index] : kAnchorLabels[0];
}

HudAnchor anchorFromLabel(std::string_view label) {
    for (size_t i = 0; i < kAnchorLabels.size(); ++i) {
        if (label == kAnchorLabels[i]) return static_cast<HudAnchor>(i);
    }
    return HudAnchor::TopLeft;
}

HudModule::HudModule(std::string id, std::string name, std::string description,
                     Vec2 defaultPosition, HudAnchor defaultAnchor)
    : Module(std::move(id), std::move(name), ModuleCategory::Hud, std::move(description)) {
    addLayoutSettings(defaultPosition, defaultAnchor);
    on(&HudModule::onRender);
}

void HudModule::addLayoutSettings(Vec2 defaultPosition, HudAnchor defaultAnchor) {
    settings.header("Position");
    settings.position("position", "Position", defaultPosition,
                      "Movable straight from the HUD editor.");

    std::vector<std::string> anchors(kAnchorLabels.begin(), kAnchorLabels.end());
    settings.dropdown("anchor", "Anchor", anchorLabel(defaultAnchor), std::move(anchors),
                      "The screen corner the element stays anchored to.");

    settings.slider("scale", "Scale", 1.f, 0.4f, 3.f, "", "x");
    settings.slider("rotation", "Rotation", 0.f, -180.f, 180.f, "", "°").advanced = true;
    settings.slider("opacity", "Opacity", 1.f, 0.f, 1.f);

    settings.header("Appearance");
    settings.toggle("background", "Background", true);
    settings.color("backgroundColor", "Background colour", Color::rgb8(11, 31, 23, 160));
    settings.slider("radius", "Corner radius", 8.f, 0.f, 24.f, "", "px");
    settings.slider("padding", "Padding", 6.f, 0.f, 24.f, "", "px");
    settings.toggle("border", "Border", false);
    settings.color("borderColor", "Border colour", palette::kMint.withAlpha(0.6f));
    settings.toggle("shadow", "Drop shadow", true);

    settings.header("Text");
    settings.toggle("useThemeColor", "Use the theme's colour", true);
    settings.color("textColor", "Text colour", palette::kSnow);
    settings.slider("fontSize", "Text size", 15.f, 8.f, 40.f, "", "px");
    settings.text("fontFamily", "Font", "",
                  "Empty uses the theme's font. Otherwise the exact name of an installed one.")
        .advanced = true;
    settings.toggle("textShadow", "Text shadow", false);

    settings.header("Grouping");
    settings.text("group", "Group", "",
                  "Elements in the same group move together in the editor.");
    settings.toggle("hideInScreenshots", "Hide in capture mode", false);

    if (Setting* backgroundColor = settings.find("backgroundColor")) {
        backgroundColor->visibleWhen = [this] { return settings.value<bool>("background", true); };
    }
    if (Setting* radius = settings.find("radius")) {
        radius->visibleWhen = [this] { return settings.value<bool>("background", true); };
    }
    if (Setting* borderColor = settings.find("borderColor")) {
        borderColor->visibleWhen = [this] { return settings.value<bool>("border", false); };
    }
    if (Setting* textColor = settings.find("textColor")) {
        textColor->visibleWhen = [this] { return !settings.value<bool>("useThemeColor", true); };
    }
}

Vec2 HudModule::normalisedPosition() const {
    return settings.value<Vec2>("position", {0.02f, 0.02f});
}

HudAnchor HudModule::anchor() const {
    return anchorFromLabel(settings.get<std::string>("anchor"));
}

float HudModule::scale() const { return settings.value<float>("scale", 1.f); }
float HudModule::rotation() const { return settings.value<float>("rotation", 0.f); }
float HudModule::elementOpacity() const { return settings.value<float>("opacity", 1.f); }
float HudModule::padding() const { return settings.value<float>("padding", 6.f) * scale(); }
std::string HudModule::group() const { return settings.value<std::string>("group", ""); }

bool HudModule::hiddenInScreenshots() const {
    return settings.value<bool>("hideInScreenshots", false);
}

Color HudModule::textColor() const {
    if (settings.value<bool>("useThemeColor", true)) return theme().text;
    return settings.value<Color>("textColor", palette::kSnow);
}

FontSpec HudModule::fontFor(float sizeMultiplier, FontWeight weight) const {
    const auto& active = theme();

    FontSpec spec;
    const std::string family = settings.value<std::string>("fontFamily", "");
    spec.family = family.empty() ? active.fontFamily : family;
    spec.size = settings.value<float>("fontSize", 15.f) * sizeMultiplier * scale() *
                active.fontScale;
    spec.weight = weight;
    spec.letterSpacing = active.letterSpacing;
    spec.align = TextAlign::Left;
    spec.valign = TextVAlign::Top;
    return spec;
}

Rect HudModule::computeBounds(Vec2 size, Vec2 screenSize) const {
    const auto at = rules::velyx_hud_corner(rules::point(normalisedPosition()),
        rules::point(size), rules::point(screenSize), static_cast<int>(anchor()));
    return Rect::fromSize(at.x, at.y, size.x, size.y);
}

void HudModule::moveTo(Vec2 screenPosition, Vec2 screenSize) {
    const auto size = lastBounds_.size();
    const auto placed = rules::velyx_hud_place(rules::point(screenPosition), rules::point(size),
        rules::point(screenSize), static_cast<int>(anchor()));
    if (placed.anchor < 0) return;
    settings.set("position", rules::fromPoint(placed.position));
    // A drag may end before the next render. Re-anchoring then uses the new bounds.
    lastBounds_ = Rect::fromSize(placed.corner.x, placed.corner.y, size.x, size.y);
}

void HudModule::reanchorToNearestEdge(Vec2 screenSize) {
    const auto size = lastBounds_.size();
    const auto placed = rules::velyx_hud_place(rules::point(lastBounds_.topLeft()),
        rules::point(size), rules::point(screenSize), -1);
    if (placed.anchor < 0) return;
    settings.set("anchor", std::string(anchorLabel(static_cast<HudAnchor>(placed.anchor))));
    settings.set("position", rules::fromPoint(placed.position));
    lastBounds_ = Rect::fromSize(placed.corner.x, placed.corner.y, size.x, size.y);
}

void HudModule::onRender(RenderEvent& event) {
    Renderer& renderer = *event.renderer;
    const auto& active = theme();

    const crash::Breadcrumb breadcrumb(id().c_str());

    const bool shouldShow =
        relevantNow() && !(Velyx::get().screenshotMode() && hiddenInScreenshots());

    fade_.speed = active.motion(14.f);
    fade_.to(shouldShow ? 1.f : 0.f);
    fade_.update(event.deltaSeconds);

    if (fade_.value <= 0.005f) return;

    const Vec2 content = contentSize(renderer);
    if (content.x <= 0.f || content.y <= 0.f) return;

    const float pad = padding();
    const Vec2 total{content.x + pad * 2.f, content.y + pad * 2.f};

    lastBounds_ = computeBounds(total, event.screenSize);

    const float angle = rotation();
    const bool rotated = std::abs(angle) > 0.01f;
    if (rotated) renderer.pushRotation(angle, lastBounds_.center());

    renderer.pushOpacity(elementOpacity() * fade_.value);

    const float radius = settings.value<float>("radius", 8.f);

    if (settings.value<bool>("shadow", true) && active.shadows) {
        renderer.dropShadow(lastBounds_, active.shadowColor, radius, active.shadowSpread * 0.4f,
                            {0.f, 2.f});
    }

    if (settings.value<bool>("background", true)) {
        renderer.fillRounded(lastBounds_, settings.value<Color>("backgroundColor",
                                                               Color::rgb8(11, 31, 23, 160)),
                             radius);
    }

    if (settings.value<bool>("border", false)) {
        renderer.strokeRounded(lastBounds_,
                               settings.value<Color>("borderColor", active.accent), radius,
                               active.borderWidth);
    }

    const Rect content_rect = lastBounds_.inflated(-pad);
    renderer.pushClip(lastBounds_);
    drawContent(renderer, content_rect);
    renderer.popClip();

    renderer.popOpacity();
    if (rotated) renderer.popTransform();
}

}
