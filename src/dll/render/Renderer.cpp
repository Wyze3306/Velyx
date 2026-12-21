#include "Renderer.hpp"
#include "ColorMatrix.hpp"

// MinGW-w64 11 ships only Direct2D 1.1. The Windows 10 SDK and
// MinGW-w64 12+ also expose the optional LUT effect.
#if __has_include(<d2d1_3.h>) && __has_include(<d2d1effects_2.h>)
#include <d2d1_3.h>
#include <d2d1effects_2.h>
#define VELYX_HAS_D2D_LUT 1
#endif

#include <algorithm>
#include <array>
#include <cstring>

#include "core/Log.hpp"
#include "core/Strings.hpp"

namespace velyx {
namespace {

constexpr const char* kLog = "Renderer";

D2D1_COLOR_F toD2D(const Color& color) { return D2D1::ColorF(color.r, color.g, color.b, color.a); }

D2D1_RECT_F toD2D(const Rect& rect) {
    return D2D1::RectF(rect.left, rect.top, rect.right, rect.bottom);
}

D2D1_POINT_2F toD2D(const Vec2& point) { return D2D1::Point2F(point.x, point.y); }

float clampRadius(const Rect& rect, float radius) {
    return clamp(radius, 0.f, std::min(rect.width(), rect.height()) * 0.5f);
}

gfx::Bounds boundsOf(const Rect& rect) {
    return {rect.left, rect.top, rect.right, rect.bottom};
}

}

bool Renderer::begin(ID2D1DeviceContext* context, Vec2 screenSize, float deltaSeconds) {
    if (!context) return false;

    if (resourceContext_ && resourceContext_ != context) onDeviceLost();
    resourceContext_ = context;
    context_ = context;
    screenSize_ = screenSize;
    delta_ = deltaSeconds;
    stats_ = {};

    if (!solidBrush_) {
        solidColor_ = Color{};
        if (FAILED(context_->CreateSolidColorBrush(D2D1::ColorF(D2D1::ColorF::White),
                                                   solidBrush_.put()))) {
            Log::error(kLog, "CreateSolidColorBrush failed");
            context_ = nullptr;
            return false;
        }
    }

    transformStack_.clear();
    opacityStack_.clear();
    clipIsLayer_.clear();
    clipDepth_ = 0;

    return true;
}

void Renderer::end() {

    if (clipDepth_ != 0) {
        Log::warn(kLog, "unbalanced clip stack ({} left open)", clipDepth_);
        while (clipDepth_ > 0) popClip();
    }
    if (!transformStack_.empty()) {
        Log::warn(kLog, "unbalanced transform stack ({} left open)", transformStack_.size());
        while (!transformStack_.empty()) popTransform();
    }

    opacityStack_.clear();
    context_ = nullptr;
}

void Renderer::onDeviceLost() {
    // A device that could not make an effect is gone; the one replacing it gets asked
    // afresh rather than inheriting the verdict on its predecessor.
    effectsSupported_ = true;
    roundStyle_.reset();
    solidBrush_.reset();
    gradientBrush_.reset();
    blurEffect_.reset();
    cropEffect_.reset();
    matrixEffect_.reset();
    lookupEffect_.reset();
    lookupRevision_ = 0;
    lookupUnavailable_ = false;
    resourceContext_ = nullptr;
    blurSnapshot_.reset();
    for (auto& image : images_) image.reset();
    for (auto& scene : scenes_) scene.reset();
    logo_.reset();
    gfx::velyx_render_cache_clear(previewKeys_.get());
    context_ = nullptr;
}

Color Renderer::applyOpacity(const Color& color) const {
    const float factor = opacity();
    return factor >= 1.f ? color : color.fade(factor);
}

ID2D1SolidColorBrush* Renderer::solid(const Color& color) {
    if (!solidBrush_) return nullptr;
    const Color applied = applyOpacity(color);
    if (!(solidColor_ == applied)) {
        solidBrush_->SetColor(toD2D(applied));
        solidColor_ = applied;
    }
    ++stats_.drawCalls;
    return solidBrush_.get();
}

ID2D1LinearGradientBrush* Renderer::gradient(const Color& from, const Color& to) {
    if (!context_) return nullptr;

    if (gradientBrush_ && gradientFrom_ == from && gradientTo_ == to) return gradientBrush_.get();

    const D2D1_GRADIENT_STOP stops[2] = {
        {0.f, toD2D(from)},
        {1.f, toD2D(to)},
    };

    ComPtr<ID2D1GradientStopCollection> collection;
    if (FAILED(context_->CreateGradientStopCollection(stops, 2, collection.put()))) return nullptr;

    gradientBrush_.reset();
    if (FAILED(context_->CreateLinearGradientBrush(
            D2D1::LinearGradientBrushProperties(D2D1::Point2F(), D2D1::Point2F()),
            collection.get(), gradientBrush_.put()))) {
        return nullptr;
    }

    gradientFrom_ = from;
    gradientTo_ = to;
    return gradientBrush_.get();
}

void Renderer::pushClip(const Rect& rect) {
    if (!context_) return;
    context_->PushAxisAlignedClip(toD2D(rect), D2D1_ANTIALIAS_MODE_ALIASED);
    clipIsLayer_.push_back(false);
    ++clipDepth_;
}

void Renderer::pushClipRounded(const Rect& rect, float radius) {
    if (!context_) return;

    ComPtr<ID2D1Factory> factory;
    context_->GetFactory(factory.put());

    const float r = clampRadius(rect, radius);
    if (r <= 0.f) {
        pushClip(rect);
        return;
    }
    ComPtr<ID2D1RoundedRectangleGeometry> geometry;
    const D2D1_ROUNDED_RECT rounded{toD2D(rect), r, r};
    if (FAILED(factory->CreateRoundedRectangleGeometry(rounded, geometry.put()))) {
        pushClip(rect);
        return;
    }

    context_->PushLayer(D2D1::LayerParameters(toD2D(rect), geometry.get()), nullptr);
    clipIsLayer_.push_back(true);
    ++clipDepth_;
}

void Renderer::popClip() {
    if (!context_ || clipDepth_ == 0) return;

    const bool isLayer = clipIsLayer_.back();
    clipIsLayer_.pop_back();
    --clipDepth_;

    if (isLayer) {
        context_->PopLayer();
    } else {
        context_->PopAxisAlignedClip();
    }
}

void Renderer::pushTransform(const D2D1_MATRIX_3X2_F& matrix) {
    if (!context_) return;

    D2D1_MATRIX_3X2_F current{};
    context_->GetTransform(&current);
    transformStack_.push_back(current);

    context_->SetTransform(matrix * current);
}

void Renderer::pushRotation(float degrees, Vec2 pivot) {
    pushTransform(D2D1::Matrix3x2F::Rotation(degrees, toD2D(pivot)));
}

void Renderer::pushScale(Vec2 scale, Vec2 pivot) {
    pushTransform(D2D1::Matrix3x2F::Scale(scale.x, scale.y, toD2D(pivot)));
}

void Renderer::popTransform() {
    if (!context_ || transformStack_.empty()) return;
    context_->SetTransform(transformStack_.back());
    transformStack_.pop_back();
}

void Renderer::pushOpacity(float value) {
    opacityStack_.push_back(clamp(opacity() * value, 0.f, 1.f));
}

void Renderer::popOpacity() {
    if (!opacityStack_.empty()) opacityStack_.pop_back();
}

void Renderer::fillRect(const Rect& rect, const Color& color) {
    if (!context_ || color.a <= 0.f) return;
    context_->FillRectangle(toD2D(rect), solid(color));
}

void Renderer::strokeRect(const Rect& rect, const Color& color, float thickness) {
    if (!context_ || color.a <= 0.f) return;

    context_->DrawRectangle(toD2D(rect.inflated(-thickness * 0.5f)), solid(color), thickness);
}

void Renderer::fillRounded(const Rect& rect, const Color& color, float radius) {
    if (!context_ || color.a <= 0.f) return;

    if (radius <= 0.f) {
        fillRect(rect, color);
        return;
    }

    const float r = clampRadius(rect, radius);
    context_->FillRoundedRectangle(D2D1_ROUNDED_RECT{toD2D(rect), r, r}, solid(color));
}

void Renderer::strokeRounded(const Rect& rect, const Color& color, float radius, float thickness) {
    if (!context_ || color.a <= 0.f) return;

    const Rect inset = rect.inflated(-thickness * 0.5f);
    const float r = clampRadius(inset, radius);
    context_->DrawRoundedRectangle(D2D1_ROUNDED_RECT{toD2D(inset), r, r}, solid(color), thickness);
}

void Renderer::fillRoundedCorners(const Rect& rect, const Color& color, float topLeft,
                                  float topRight, float bottomRight, float bottomLeft) {
    if (!context_ || color.a <= 0.f) return;

    ComPtr<ID2D1Factory> factory;
    context_->GetFactory(factory.put());

    ComPtr<ID2D1PathGeometry> path;
    if (FAILED(factory->CreatePathGeometry(path.put()))) return;

    ComPtr<ID2D1GeometrySink> sink;
    if (FAILED(path->Open(sink.put()))) return;

    const float maxRadius = std::min(rect.width(), rect.height()) * 0.5f;
    const float tl = clamp(topLeft, 0.f, maxRadius);
    const float tr = clamp(topRight, 0.f, maxRadius);
    const float br = clamp(bottomRight, 0.f, maxRadius);
    const float bl = clamp(bottomLeft, 0.f, maxRadius);

    const auto arcTo = [&](float x, float y, float r) {
        sink->AddArc(D2D1::ArcSegment(D2D1::Point2F(x, y), D2D1::SizeF(r, r), 0.f,
                                      D2D1_SWEEP_DIRECTION_CLOCKWISE, D2D1_ARC_SIZE_SMALL));
    };

    sink->BeginFigure(D2D1::Point2F(rect.left + tl, rect.top), D2D1_FIGURE_BEGIN_FILLED);
    sink->AddLine(D2D1::Point2F(rect.right - tr, rect.top));
    if (tr > 0.f) arcTo(rect.right, rect.top + tr, tr);
    sink->AddLine(D2D1::Point2F(rect.right, rect.bottom - br));
    if (br > 0.f) arcTo(rect.right - br, rect.bottom, br);
    sink->AddLine(D2D1::Point2F(rect.left + bl, rect.bottom));
    if (bl > 0.f) arcTo(rect.left, rect.bottom - bl, bl);
    sink->AddLine(D2D1::Point2F(rect.left, rect.top + tl));
    if (tl > 0.f) arcTo(rect.left + tl, rect.top, tl);
    sink->EndFigure(D2D1_FIGURE_END_CLOSED);
    sink->Close();

    context_->FillGeometry(path.get(), solid(color));
}

void Renderer::fillGradient(const Rect& rect, const Color& from, const Color& to,
                            float angleDegrees, float radius) {
    if (!context_) return;

    ID2D1LinearGradientBrush* brush = gradient(applyOpacity(from), applyOpacity(to));
    if (!brush) {
        fillRounded(rect, from, radius);
        return;
    }

    gfx::Bounds line{};
    gfx::velyx_gradient_line(boundsOf(rect), angleDegrees, &line);
    brush->SetStartPoint({line.left, line.top});
    brush->SetEndPoint({line.right, line.bottom});

    ++stats_.drawCalls;

    if (radius > 0.f) {
        const float r = clampRadius(rect, radius);
        context_->FillRoundedRectangle(D2D1_ROUNDED_RECT{toD2D(rect), r, r}, brush);
    } else {
        context_->FillRectangle(toD2D(rect), brush);
    }
}

void Renderer::fillCircle(Vec2 center, float radius, const Color& color) {
    if (!context_ || color.a <= 0.f) return;
    context_->FillEllipse(D2D1::Ellipse(toD2D(center), radius, radius), solid(color));
}

void Renderer::strokeCircle(Vec2 center, float radius, const Color& color, float thickness) {
    if (!context_ || color.a <= 0.f) return;
    context_->DrawEllipse(D2D1::Ellipse(toD2D(center), radius, radius), solid(color), thickness);
}

ID2D1StrokeStyle* Renderer::roundStyle(ID2D1Factory* factory) {
    if (!roundStyle_) {
        factory->CreateStrokeStyle(
            D2D1::StrokeStyleProperties(D2D1_CAP_STYLE_ROUND, D2D1_CAP_STYLE_ROUND,
                                        D2D1_CAP_STYLE_ROUND, D2D1_LINE_JOIN_ROUND),
            nullptr, 0, roundStyle_.put());
    }
    return roundStyle_.get();
}

void Renderer::arc(Vec2 center, float radius, float thickness, float startDegrees,
                   float sweepDegrees, const Color& color) {
    if (!context_ || color.a <= 0.f || std::abs(sweepDegrees) < 0.01f) return;
    if (std::abs(sweepDegrees) >= 360.f) {
        strokeCircle(center, radius, color, thickness);
        return;
    }

    ComPtr<ID2D1Factory> factory;
    context_->GetFactory(factory.put());

    ComPtr<ID2D1PathGeometry> path;
    if (FAILED(factory->CreatePathGeometry(path.put()))) return;

    ComPtr<ID2D1GeometrySink> sink;
    if (FAILED(path->Open(sink.put()))) return;

    gfx::Bounds line{};
    gfx::velyx_arc_line(center.x, center.y, radius, startDegrees, sweepDegrees, &line);
    const Vec2 start{line.left, line.top};
    const Vec2 end{line.right, line.bottom};

    sink->BeginFigure(toD2D(start), D2D1_FIGURE_BEGIN_HOLLOW);
    sink->AddArc(D2D1::ArcSegment(
        toD2D(end), D2D1::SizeF(radius, radius), 0.f,
        sweepDegrees >= 0.f ? D2D1_SWEEP_DIRECTION_CLOCKWISE
                            : D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE,
        std::abs(sweepDegrees) > 180.f ? D2D1_ARC_SIZE_LARGE : D2D1_ARC_SIZE_SMALL));
    sink->EndFigure(D2D1_FIGURE_END_OPEN);
    sink->Close();

    context_->DrawGeometry(path.get(), solid(color), thickness, roundStyle(factory.get()));
}

void Renderer::line(Vec2 from, Vec2 to, const Color& color, float thickness) {
    if (!context_ || color.a <= 0.f) return;
    context_->DrawLine(toD2D(from), toD2D(to), solid(color), thickness);
}

void Renderer::polyline(const std::vector<Vec2>& points, const Color& color, float thickness,
                        bool closed) {
    if (!context_ || points.size() < 2 || color.a <= 0.f) return;

    ComPtr<ID2D1Factory> factory;
    context_->GetFactory(factory.put());

    ComPtr<ID2D1PathGeometry> path;
    if (FAILED(factory->CreatePathGeometry(path.put()))) return;

    ComPtr<ID2D1GeometrySink> sink;
    if (FAILED(path->Open(sink.put()))) return;

    sink->BeginFigure(toD2D(points.front()), D2D1_FIGURE_BEGIN_HOLLOW);
    for (size_t i = 1; i < points.size(); ++i) sink->AddLine(toD2D(points[i]));
    sink->EndFigure(closed ? D2D1_FIGURE_END_CLOSED : D2D1_FIGURE_END_OPEN);
    sink->Close();

    context_->DrawGeometry(path.get(), solid(color), thickness, roundStyle(factory.get()));
}

void Renderer::fillPolygon(const std::vector<Vec2>& points, const Color& color) {
    if (!context_ || points.size() < 3 || color.a <= 0.f) return;

    ComPtr<ID2D1Factory> factory;
    context_->GetFactory(factory.put());

    ComPtr<ID2D1PathGeometry> path;
    if (FAILED(factory->CreatePathGeometry(path.put()))) return;

    ComPtr<ID2D1GeometrySink> sink;
    if (FAILED(path->Open(sink.put()))) return;

    sink->BeginFigure(toD2D(points.front()), D2D1_FIGURE_BEGIN_FILLED);
    for (size_t i = 1; i < points.size(); ++i) sink->AddLine(toD2D(points[i]));
    sink->EndFigure(D2D1_FIGURE_END_CLOSED);
    sink->Close();

    context_->FillGeometry(path.get(), solid(color));
}

void Renderer::dropShadow(const Rect& rect, const Color& color, float radius, float spread,
                          Vec2 offset) {
    if (!context_ || !shadowsEnabled_ || color.a <= 0.f || spread <= 0.f) return;

    gfx::Shadow layers[24]{};
    const auto count = gfx::velyx_shadow_layers(spread, color.a, layers);
    const Rect base = rect.translated(offset);
    for (size_t i = 0; i < count; ++i) {
        const auto [grow, alpha] = layers[i];
        fillRounded(base.inflated(grow), color.withAlpha(alpha), radius + grow);
    }
}

void Renderer::drawLayout(IDWriteTextLayout* layout, Vec2 origin, const Color& color) {
    ++stats_.textDraws;
    context_->DrawTextLayout(toD2D(origin), layout, solid(color), D2D1_DRAW_TEXT_OPTIONS_CLIP);
}

void Renderer::text(std::string_view value, const Rect& bounds, const Color& color,
                    const FontSpec& spec) {
    if (!context_ || value.empty() || color.a <= 0.f) return;
    auto* layout = FontManager::get().layout(value, spec, bounds.size());
    if (layout) drawLayout(layout, bounds.topLeft(), color);
}

void Renderer::textShadowed(std::string_view value, const Rect& bounds, const Color& color,
                            const FontSpec& spec, Vec2 offset) {
    if (!context_ || value.empty() || color.a <= 0.f) return;
    auto* layout = FontManager::get().layout(value, spec, bounds.size());
    if (!layout) return;

    const Color shadow{color.r * 0.25f, color.g * 0.25f, color.b * 0.25f, color.a * 0.85f};
    drawLayout(layout, bounds.topLeft() + offset, shadow);
    drawLayout(layout, bounds.topLeft(), color);
}

void Renderer::formattedText(std::string_view value, const Rect& bounds, const Color& baseColor,
                             const FontSpec& spec, bool shadow) {
    if (!context_ || value.empty() || baseColor.a <= 0.f) return;

    FontSpec runSpec = spec;
    runSpec.align = TextAlign::Left;
    gfx::TextRun run{};
    float x = bounds.left;
    while (x <= bounds.right && gfx::velyx_next_text_run(value.data(), value.size(), &run)) {
        runSpec.weight = run.bold ? FontWeight::Bold : spec.weight;
        runSpec.italic = run.italic || spec.italic;
        const Color color = run.color == 0 ? baseColor : Color::rgb8(
            (run.color >> 16) & 255, (run.color >> 8) & 255, run.color & 255).withAlpha(baseColor.a);
        const auto part = value.substr(run.start, run.end - run.start);
        const float width = measure(part, runSpec).x;
        const Rect region{x, bounds.top, std::min(bounds.right, x + width + 1.f), bounds.bottom};
        if (shadow) textShadowed(part, region, color, runSpec);
        else text(part, region, color, runSpec);
        x += width;
    }
}

Vec2 Renderer::measure(std::string_view value, const FontSpec& spec, float maxWidth) {
    return FontManager::get().measure(value, spec, maxWidth);
}

void Renderer::ensureWic() {
    if (wic_) return;

    const HRESULT hr = CoCreateInstance(CLSID_WICImagingFactory, nullptr, CLSCTX_INPROC_SERVER,
                                        __uuidof(IWICImagingFactory),
                                        reinterpret_cast<void**>(wic_.put()));
    if (FAILED(hr)) Log::warn(kLog, "WIC unavailable (0x{:08X}), images disabled",
                              static_cast<unsigned>(hr));
}

ID2D1Bitmap1* Renderer::image(const std::filesystem::path& path) {
    if (!context_) return nullptr;

    const auto& key = path.native();
    if (key.empty()) return nullptr;
    const auto slot = gfx::velyx_preview_slot(previewKeys_.get(), key.data(), key.size() * sizeof(wchar_t));
    auto& cached = images_[slot.index];
    if (slot.hit) return cached.get();
    cached.reset();

    ensureWic();
    if (!wic_) return nullptr;

    ComPtr<IWICBitmapDecoder> decoder;
    if (FAILED(wic_->CreateDecoderFromFilename(path.c_str(), nullptr, GENERIC_READ,
                                               WICDecodeMetadataCacheOnDemand, decoder.put()))) {
        return nullptr;
    }

    ComPtr<IWICBitmapFrameDecode> frame;
    if (FAILED(decoder->GetFrame(0, frame.put()))) return nullptr;

    UINT width = 0, height = 0;
    if (FAILED(frame->GetSize(&width, &height)) || !width || !height) return nullptr;

    // Downscale screenshot previews before uploading them to the graphics device.
    IWICBitmapSource* source = frame.get();
    ComPtr<IWICBitmapScaler> scaler;
    const auto preview = gfx::velyx_preview_size(width, height);
    if (preview.width != width || preview.height != height) {
        if (FAILED(wic_->CreateBitmapScaler(scaler.put())) ||
            FAILED(scaler->Initialize(source, preview.width, preview.height,
                                      WICBitmapInterpolationModeLinear))) return nullptr;
        source = scaler.get();
    }

    ComPtr<IWICFormatConverter> converter;
    if (FAILED(wic_->CreateFormatConverter(converter.put()))) return nullptr;
    if (FAILED(converter->Initialize(source, GUID_WICPixelFormat32bppPBGRA,
                                     WICBitmapDitherTypeNone, nullptr, 0.f,
                                     WICBitmapPaletteTypeMedianCut))) return nullptr;

    if (FAILED(context_->CreateBitmapFromWicBitmap(converter.get(), nullptr, cached.put()))) {
        return nullptr;
    }
    return cached.get();
}

void Renderer::drawImage(ID2D1Bitmap1* bitmap, const Rect& destination, float alpha) {
    if (!context_ || !bitmap) return;

    ++stats_.drawCalls;
    context_->DrawBitmap(bitmap, toD2D(destination), alpha * opacity(),
                         D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, nullptr);
}

void Renderer::drawImageRounded(ID2D1Bitmap1* bitmap, const Rect& destination, float radius,
                                float alpha) {
    if (!context_ || !bitmap) return;

    pushClipRounded(destination, radius);
    drawImage(bitmap, destination, alpha);
    popClip();
}

bool Renderer::drawLogo(const std::filesystem::path& path, const Rect& destination,
                        const Color& color) {
    if (!context_ || logoMissing_) return false;

    if (logoShape_.empty()) {
        logoMissing_ = true;
        ensureWic();
        ComPtr<IWICBitmapDecoder> decoder;
        ComPtr<IWICBitmapFrameDecode> frame;
        ComPtr<IWICFormatConverter> converter;
        UINT width = 0, height = 0;
        if (!wic_ ||
            FAILED(wic_->CreateDecoderFromFilename(path.c_str(), nullptr, GENERIC_READ,
                                                   WICDecodeMetadataCacheOnDemand, decoder.put())) ||
            FAILED(decoder->GetFrame(0, frame.put())) ||
            FAILED(wic_->CreateFormatConverter(converter.put())) ||
            FAILED(converter->Initialize(frame.get(), GUID_WICPixelFormat32bppBGRA,
                                         WICBitmapDitherTypeNone, nullptr, 0.f,
                                         WICBitmapPaletteTypeMedianCut)) ||
            FAILED(converter->GetSize(&width, &height)) || !width || !height ||
            width > 4096 || height > 4096) {
            return false;
        }
        std::vector<std::uint8_t> pixels(static_cast<size_t>(width) * height * 4u);
        if (FAILED(converter->CopyPixels(nullptr, width * 4u, static_cast<UINT>(pixels.size()),
                                         pixels.data()))) {
            return false;
        }
        logoShape_.resize(kLogoSide * kLogoSide);
        if (!gfx::velyx_logo_mask(pixels.data(), width, height, kLogoSide, logoShape_.data())) {
            logoShape_.clear();
            return false;
        }
        logoMissing_ = false;
    }

    const std::uint32_t tint = color.withAlpha(1.f).toArgb();
    if (!logo_ || logoColor_ != tint) {
        std::vector<std::uint32_t> pixels(logoShape_.size());
        for (size_t i = 0; i < pixels.size(); ++i) {
            const std::uint32_t alpha = logoShape_[i];
            const auto channel = [&](int shift) { return ((tint >> shift & 255u) * alpha / 255u) << shift; };
            pixels[i] = alpha << 24 | channel(16) | channel(8) | channel(0);
        }
        const auto properties = D2D1::BitmapProperties1(
            D2D1_BITMAP_OPTIONS_NONE,
            D2D1::PixelFormat(DXGI_FORMAT_B8G8R8A8_UNORM, D2D1_ALPHA_MODE_PREMULTIPLIED));
        logo_.reset();
        if (FAILED(context_->CreateBitmap(D2D1::SizeU(kLogoSide, kLogoSide), pixels.data(),
                                          kLogoSide * 4u, properties, logo_.put()))) {
            return false;
        }
        logoColor_ = tint;
    }
    drawImage(logo_.get(), destination, color.a);
    return true;
}

void Renderer::menuScene(const Rect& rect, bool dark, float radius) {
    if (!context_ || rect.width() <= 0.f || rect.height() <= 0.f) return;
    auto& scene = scenes_[dark];
    if (!scene) {
        std::array<std::uint32_t, gfx::kSceneWidth * gfx::kSceneHeight> pixels{};
        gfx::velyx_menu_scene(dark, pixels.data());
        const auto properties = D2D1::BitmapProperties1(
            D2D1_BITMAP_OPTIONS_NONE,
            D2D1::PixelFormat(DXGI_FORMAT_B8G8R8A8_UNORM, D2D1_ALPHA_MODE_PREMULTIPLIED));
        if (FAILED(context_->CreateBitmap(D2D1::SizeU(gfx::kSceneWidth, gfx::kSceneHeight),
                                          pixels.data(), gfx::kSceneWidth * 4u, properties,
                                          scene.put()))) {
            return;
        }
    }
    // Square pixels whatever the banner's shape. The rows with the sun and the trees
    // are the ones kept when it is wide.
    const float width = static_cast<float>(gfx::kSceneWidth);
    const float height = std::min(static_cast<float>(gfx::kSceneHeight),
                                  width * rect.height() / rect.width());
    const float top = std::min(8.f, static_cast<float>(gfx::kSceneHeight) - height);
    const D2D1_RECT_F source{0.f, top, width, top + height};
    const D2D1_RECT_F target = toD2D(rect);
    ++stats_.drawCalls;
    pushClipRounded(rect, radius);
    context_->DrawBitmap(scene.get(), &target, opacity(),
                         D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, &source);
    popClip();
}

bool Renderer::snapshot(const Rect& rect) {
    if (!context_) return false;
    gfx::Pixels pixels{};
    if (!gfx::velyx_snapshot_region(boundsOf(rect), screenSize_.x, screenSize_.y, &pixels)) return false;
    const D2D1_SIZE_U size{pixels.right - pixels.left, pixels.bottom - pixels.top};

    // CopyFromRenderTarget requires a matching pixel format. Swap chains can
    // use either BGRA or RGBA. A fixed BGRA bitmap silently loses effects on RGBA.
    const auto format = context_->GetPixelFormat();
    const bool sameFormat = snapshotFormat_.format == format.format &&
                            snapshotFormat_.alphaMode == format.alphaMode;
    if (!blurSnapshot_ || !sameFormat || blurSnapshotSize_.width < size.width ||
        blurSnapshotSize_.height < size.height) {
        if (blurEffect_) blurEffect_->SetInput(0, nullptr);
        if (cropEffect_) cropEffect_->SetInput(0, nullptr);
        if (matrixEffect_) matrixEffect_->SetInput(0, nullptr);
        if (lookupEffect_) lookupEffect_->SetInput(0, nullptr);
        blurSnapshot_.reset();
        const auto properties = D2D1::BitmapProperties1(D2D1_BITMAP_OPTIONS_NONE, format);
        if (FAILED(context_->CreateBitmap(size, nullptr, 0, properties, blurSnapshot_.put()))) {
            effectsSupported_ = false;
            Log::warn(kLog, "effects disabled: snapshot bitmap allocation failed");
            return false;
        }
        blurSnapshotSize_ = size;
        snapshotFormat_ = format;
    }

    const D2D1_POINT_2U destination{0, 0};
    const D2D1_RECT_U source{pixels.left, pixels.top, pixels.right, pixels.bottom};
    effectOrigin_ = {static_cast<float>(pixels.left), static_cast<float>(pixels.top)};
    effectSource_ = {0, 0, static_cast<float>(size.width), static_cast<float>(size.height)};
    return SUCCEEDED(blurSnapshot_->CopyFromRenderTarget(&destination, context_, &source));
}

void Renderer::blurBehind(const Rect& rect, float sigma, float radius) {
    if (!context_ || !blurEnabled_ || !effectsSupported_ || sigma <= 0.f) return;
    if (!snapshot(rect)) return;

    if (!blurEffect_) {
        if (FAILED(context_->CreateEffect(CLSID_D2D1GaussianBlur, blurEffect_.put()))) {
            effectsSupported_ = false;
            Log::warn(kLog, "effects unavailable: CreateEffect failed");
            return;
        }
        blurEffect_->SetValue(D2D1_GAUSSIANBLUR_PROP_BORDER_MODE, D2D1_BORDER_MODE_HARD);
    }

    // When the previous capture was larger, hide its untouched pixels from
    // the blur kernel as well as cropping the output to the current panel.
    if (effectSource_.right < static_cast<float>(blurSnapshotSize_.width) ||
        effectSource_.bottom < static_cast<float>(blurSnapshotSize_.height)) {
        if (!cropEffect_ && FAILED(context_->CreateEffect(CLSID_D2D1Crop, cropEffect_.put()))) {
            return;
        }
        cropEffect_->SetInput(0, blurSnapshot_.get());
        const D2D1_VECTOR_4F region{0, 0, effectSource_.right, effectSource_.bottom};
        if (FAILED(cropEffect_->SetValue(D2D1_CROP_PROP_RECT, region))) return;
        blurEffect_->SetInputEffect(0, cropEffect_.get());
    } else {
        blurEffect_->SetInput(0, blurSnapshot_.get());
    }
    blurEffect_->SetValue(D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION, sigma);

    ++stats_.blurs;

    if (radius > 0.f) pushClipRounded(rect, radius);
    context_->DrawImage(blurEffect_.get(), effectOrigin_, effectSource_);
    if (radius > 0.f) popClip();
}

bool Renderer::prepareLookup(const std::uint8_t* lut, std::uint64_t revision) {
    if (!lut || lookupUnavailable_) return false;
    if (lookupEffect_ && lookupRevision_ == revision) return true;

    const auto unavailable = [this](HRESULT error) {
        if (matrixEffect_) matrixEffect_->SetInput(0, nullptr);
        lookupEffect_.reset();
        lookupUnavailable_ = true;
        Log::warn(kLog, "3D colour table unavailable on this device (0x{:08X}), using filters only",
                  static_cast<unsigned>(error));
        return false;
    };

#if defined(VELYX_HAS_D2D_LUT)
    ComPtr<ID2D1DeviceContext2> device;
    HRESULT hr = context_->QueryInterface(__uuidof(ID2D1DeviceContext2),
                                          reinterpret_cast<void**>(device.put()));
    if (FAILED(hr)) return unavailable(hr);

    // Profile and preview indices advance R first. Direct2D addresses B first
    // (R is the plane), while each texel still contains RGBA. Transpose only
    // at upload, once per revision or device recreation.
    constexpr UINT32 edge = 17;
    constexpr UINT32 extents[]{edge, edge, edge};
    constexpr UINT32 strides[]{4 * edge, 4 * edge * edge};
    std::array<BYTE, edge * edge * edge * 4> volume;
    for (UINT32 r = 0; r < edge; ++r) {
        for (UINT32 g = 0; g < edge; ++g) {
            for (UINT32 b = 0; b < edge; ++b) {
                const auto source = 4 * (r + edge * (g + edge * b));
                const auto destination = 4 * (b + edge * (g + edge * r));
                std::memcpy(volume.data() + destination, lut + source, 4);
            }
        }
    }
    ComPtr<ID2D1LookupTable3D> table;
    hr = device->CreateLookupTable3D(D2D1_BUFFER_PRECISION_8BPC_UNORM, extents, volume.data(),
                                     strides[1] * edge, strides, table.put());
    if (FAILED(hr)) return unavailable(hr);

    if (!lookupEffect_) {
        hr = context_->CreateEffect(CLSID_D2D1LookupTable3D, lookupEffect_.put());
        if (FAILED(hr)) return unavailable(hr);
        hr = lookupEffect_->SetValue(D2D1_LOOKUPTABLE3D_PROP_ALPHA_MODE,
                                      D2D1_ALPHA_MODE_PREMULTIPLIED);
        if (FAILED(hr)) return unavailable(hr);
    }

    // The effect's IUnknown property retains the table until replaced or released.
    IUnknown* property = table.get();
    hr = lookupEffect_->SetValue(D2D1_LOOKUPTABLE3D_PROP_LUT, D2D1_PROPERTY_TYPE_IUNKNOWN,
                                 reinterpret_cast<const BYTE*>(&property), sizeof(property));
    if (FAILED(hr)) return unavailable(hr);
    lookupRevision_ = revision;
    return true;
#else
    return unavailable(E_NOTIMPL);
#endif
}

void Renderer::colorMatrix(const Rect& rect, const float matrix[20],
                           const std::uint8_t* lut, std::uint64_t revision) {
    if (!context_ || !effectsSupported_) return;
    const bool useLookup = prepareLookup(lut, revision);
    const bool useMatrix = matrix && !std::equal(kIdentityMatrix.begin(), kIdentityMatrix.end(), matrix);
    if (!useLookup && !useMatrix) return;
    if (!snapshot(rect)) return;

    // Invalidate the input even when the bitmap object is reused. Its pixels
    // were just replaced. Direct2D evaluates the combined effect in one draw.
    if (useLookup) lookupEffect_->SetInput(0, blurSnapshot_.get());
    if (!useMatrix) {
        context_->DrawImage(lookupEffect_.get(), effectOrigin_, effectSource_);
        return;
    }

    if (!matrixEffect_) {
        if (FAILED(context_->CreateEffect(CLSID_D2D1ColorMatrix, matrixEffect_.put()))) {
            effectsSupported_ = false;
            Log::warn(kLog, "colour grading unavailable: CreateEffect failed");
            return;
        }
        matrixEffect_->SetValue(D2D1_COLORMATRIX_PROP_ALPHA_MODE,
                                D2D1_COLORMATRIX_ALPHA_MODE_PREMULTIPLIED);
        lastMatrix_ = kIdentityMatrix;
    }

    if (!std::equal(lastMatrix_.begin(), lastMatrix_.end(), matrix)) {
        D2D1_MATRIX_5X4_F value{};
        std::memcpy(&value, matrix, sizeof(value));
        if (FAILED(matrixEffect_->SetValue(D2D1_COLORMATRIX_PROP_COLOR_MATRIX, value))) return;
        std::copy_n(matrix, lastMatrix_.size(), lastMatrix_.begin());
    }
    if (useLookup) matrixEffect_->SetInputEffect(0, lookupEffect_.get());
    else matrixEffect_->SetInput(0, blurSnapshot_.get());
    context_->DrawImage(matrixEffect_.get(), effectOrigin_, effectSource_);
}

}
