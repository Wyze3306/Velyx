#include "Icons.hpp"

#include <array>
#include <cmath>
#include <vector>

#include "dll/render/Renderer.hpp"

namespace velyx {

void drawIcon(Renderer& renderer, Icon icon, Vec2 centre, const Color& color, float scale) {
    const float stroke = 1.65f * scale;
    const auto at = [&](float x, float y) {
        return Vec2{centre.x + x * scale, centre.y + y * scale};
    };
    const auto box = [&](float x0, float y0, float x1, float y1) {
        const Vec2 a = at(x0, y0);
        const Vec2 b = at(x1, y1);
        return Rect{a.x, a.y, b.x, b.y};
    };
    const auto line = [&](std::vector<Vec2> points, bool closed = false) {
        renderer.polyline(points, color, stroke, closed);
    };

    switch (icon) {
        case Icon::Modules:
            for (const float x : {-5.f, 5.f}) {
                for (const float y : {-5.f, 5.f}) {
                    renderer.strokeRounded(box(x - 3.3f, y - 3.3f, x + 3.3f, y + 3.3f), color,
                                           2.f * scale, stroke);
                }
            }
            break;

        case Icon::Hud:
            renderer.strokeRounded(box(-9.f, -7.f, 9.f, 7.f), color, 2.5f * scale, stroke);
            renderer.line(at(-5.5f, -3.2f), at(-1.f, -3.2f), color, stroke);
            renderer.line(at(-5.5f, 0.2f), at(-3.f, 0.2f), color, stroke);
            renderer.strokeRounded(box(2.f, 0.f, 5.8f, 3.8f), color, 1.f * scale, stroke);
            break;

        case Icon::Theme:
            line({at(0.f, -9.f), at(4.6f, -3.2f), at(6.4f, 1.4f), at(5.f, 6.f), at(0.f, 8.4f),
                  at(-5.f, 6.f), at(-6.4f, 1.4f), at(-4.6f, -3.2f)}, true);
            renderer.arc(at(0.f, 1.8f), 3.2f * scale, stroke, 30.f, 80.f, color);
            break;

        case Icon::Profile:
            renderer.strokeCircle(at(0.f, -5.f), 3.8f * scale, color, stroke);
            line({at(-8.f, 8.f), at(-7.f, 4.f), at(-4.f, 2.f), at(4.f, 2.f), at(7.f, 4.f),
                  at(8.f, 8.f)});
            break;

        case Icon::History:
            renderer.strokeCircle(centre, 8.2f * scale, color, stroke);
            line({at(0.f, -4.6f), at(0.f, 0.4f), at(3.4f, 2.6f)});
            break;

        case Icon::Camera:
            line({at(-9.f, -4.f), at(-4.6f, -4.f), at(-2.8f, -7.f), at(2.8f, -7.f), at(4.6f, -4.f),
                  at(9.f, -4.f), at(9.f, 7.f), at(-9.f, 7.f)}, true);
            renderer.strokeCircle(at(0.f, 1.2f), 3.2f * scale, color, stroke);
            break;

        case Icon::Keyboard:
            renderer.strokeRounded(box(-9.f, -6.f, 9.f, 6.f), color, 2.5f * scale, stroke);
            for (const float x : {-5.f, -1.7f, 1.7f, 5.f}) {
                renderer.fillCircle(at(x, -2.2f), 1.05f * scale, color);
            }
            renderer.line(at(-4.f, 2.4f), at(4.f, 2.4f), color, stroke);
            break;

        case Icon::Diagnostics:
            line({at(-9.f, 0.f), at(-4.6f, 0.f), at(-2.f, -6.4f), at(2.f, 6.4f), at(4.6f, 0.f),
                  at(9.f, 0.f)});
            break;

        case Icon::Sliders: {
            constexpr std::array<Vec2, 3> knobs{{{-3.f, -6.f}, {4.f, 0.f}, {-3.f, 6.f}}};
            for (const Vec2 knob : knobs) {
                renderer.line(at(-9.f, knob.y), at(9.f, knob.y), color, stroke);
                renderer.fillCircle(at(knob.x, knob.y), 2.6f * scale, color);
            }
            break;
        }

        case Icon::Star:
        case Icon::StarFilled: {
            std::vector<Vec2> points;
            points.reserve(10);
            for (int i = 0; i < 10; ++i) {
                const float angle = toRadians(static_cast<float>(i) * 36.f - 90.f);
                const float reach = i % 2 == 0 ? 8.6f : 3.9f;
                points.push_back(at(std::cos(angle) * reach, std::sin(angle) * reach + 0.6f));
            }
            if (icon == Icon::StarFilled) renderer.fillPolygon(points, color);
            line(std::move(points), true);
            break;
        }

        case Icon::Back:
            line({at(3.f, -6.f), at(-3.f, 0.f), at(3.f, 6.f)});
            break;

        case Icon::Search:
            renderer.strokeCircle(at(-1.4f, -1.4f), 5.4f * scale, color, stroke);
            renderer.line(at(2.6f, 2.6f), at(7.f, 7.f), color, stroke);
            break;

        case Icon::Plus:
            renderer.line(at(-5.f, 0.f), at(5.f, 0.f), color, stroke);
            renderer.line(at(0.f, -5.f), at(0.f, 5.f), color, stroke);
            break;

        case Icon::Minus:
            renderer.line(at(-5.f, 0.f), at(5.f, 0.f), color, stroke);
            break;

        case Icon::Lock:
        case Icon::Unlock: {
            const float open = icon == Icon::Unlock ? 3.4f : 0.f;
            renderer.strokeRounded(box(-6.2f, -0.6f, 6.2f, 7.6f), color, 2.f * scale, stroke);
            line({at(-3.6f, -0.8f), at(-3.6f, -4.6f), at(-2.f, -7.2f), at(2.f, -7.2f),
                  at(3.6f, -4.6f), at(3.6f, open > 0.f ? -3.8f : -0.8f)});
            renderer.fillCircle(at(0.f, 3.4f), 1.3f * scale, color);
            break;
        }

        case Icon::Check:
            line({at(-5.4f, 0.4f), at(-1.6f, 4.2f), at(5.6f, -4.2f)});
            break;

        case Icon::Cross:
            renderer.line(at(-4.4f, -4.4f), at(4.4f, 4.4f), color, stroke);
            renderer.line(at(-4.4f, 4.4f), at(4.4f, -4.4f), color, stroke);
            break;

        case Icon::Alert:
        case Icon::Info: {
            const float side = icon == Icon::Info ? -1.f : 1.f;
            renderer.line(at(0.f, -5.4f * side), at(0.f, 1.4f * side), color, stroke * 1.15f);
            renderer.fillCircle(at(0.f, 5.2f * side), 1.35f * scale, color);
            break;
        }

        case Icon::Chevron:
            line({at(-4.f, -2.f), at(0.f, 2.5f), at(4.f, -2.f)});
            break;
    }
}

}
