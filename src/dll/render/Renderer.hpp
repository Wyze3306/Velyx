#pragma once

#include <d2d1_1.h>
#include <d2d1effects.h>
#include <wincodec.h>

#include <cstdint>
#include <filesystem>
#include <string>
#include <array>
#include <vector>

#include "core/Color.hpp"
#include "core/Math.hpp"
#include "dll/render/ComPtr.hpp"
#include "dll/render/Font.hpp"
#include "GraphicsCore.hpp"

namespace velyx {

class Renderer {
public:
    Renderer() = default;

    bool begin(ID2D1DeviceContext* context, Vec2 screenSize, float deltaSeconds);
    void end();

    [[nodiscard]] ID2D1DeviceContext* context() const { return context_; }
    [[nodiscard]] Vec2 screenSize() const { return screenSize_; }
    [[nodiscard]] float delta() const { return delta_; }
    [[nodiscard]] bool drawing() const { return context_ != nullptr; }

    void pushClip(const Rect& rect);
    void pushClipRounded(const Rect& rect, float radius);
    void popClip();

    void pushRotation(float degrees, Vec2 pivot);
    void pushScale(Vec2 scale, Vec2 pivot);
    void pushTransform(const D2D1_MATRIX_3X2_F& matrix);
    void popTransform();

    void pushOpacity(float opacity);
    void popOpacity();
    [[nodiscard]] float opacity() const { return opacityStack_.empty() ? 1.f : opacityStack_.back(); }

    void fillRect(const Rect& rect, const Color& color);
    void strokeRect(const Rect& rect, const Color& color, float thickness = 1.f);
    void fillRounded(const Rect& rect, const Color& color, float radius);
    void strokeRounded(const Rect& rect, const Color& color, float radius, float thickness = 1.f);

    void fillRoundedCorners(const Rect& rect, const Color& color, float topLeft, float topRight,
                            float bottomRight, float bottomLeft);

    void fillGradient(const Rect& rect, const Color& from, const Color& to, float angleDegrees,
                      float radius = 0.f);

    void fillCircle(Vec2 center, float radius, const Color& color);
    void strokeCircle(Vec2 center, float radius, const Color& color, float thickness = 1.f);

    void arc(Vec2 center, float radius, float thickness, float startDegrees, float sweepDegrees,
             const Color& color);

    void line(Vec2 from, Vec2 to, const Color& color, float thickness = 1.f);
    void polyline(const std::vector<Vec2>& points, const Color& color, float thickness = 1.f,
                  bool closed = false);
    void fillPolygon(const std::vector<Vec2>& points, const Color& color);

    void dropShadow(const Rect& rect, const Color& color, float radius, float spread,
                    Vec2 offset = {0.f, 2.f});

    void text(std::string_view value, const Rect& bounds, const Color& color, const FontSpec& spec);

    void textShadowed(std::string_view value, const Rect& bounds, const Color& color,
                      const FontSpec& spec, Vec2 offset = {1.f, 1.f});

    void formattedText(std::string_view value, const Rect& bounds, const Color& baseColor,
                       const FontSpec& spec, bool shadow = true);

    Vec2 measure(std::string_view value, const FontSpec& spec, float maxWidth = 1e6f);

    ID2D1Bitmap1* image(const std::filesystem::path& path);
    void drawImage(ID2D1Bitmap1* bitmap, const Rect& destination, float alpha = 1.f);
    void drawImageRounded(ID2D1Bitmap1* bitmap, const Rect& destination, float radius,
                          float alpha = 1.f);

    // The logo in one colour, as the launcher draws it. False without its file.
    bool drawLogo(const std::filesystem::path& path, const Rect& destination, const Color& color);

    // The pixel-art landscape the launcher shows on its home page.
    void menuScene(const Rect& rect, bool dark, float radius);

    void blurBehind(const Rect& rect, float sigma, float radius = 0.f);

    // The optional 17³ RGBA8 table is borrowed for this call. Increment
    // revision whenever its contents, including baked intensity, change.
    void colorMatrix(const Rect& rect, const float matrix[20],
                     const std::uint8_t* lut = nullptr, std::uint64_t revision = 0);

    void setEffectsEnabled(bool blur, bool shadows) {
        blurEnabled_ = blur;
        shadowsEnabled_ = shadows;
    }

    // Whether the device can run a D2D effect at all. Latched off the first time one
    // fails to be created, and cleared again when the device is rebuilt. Grading the
    // whole frame — fullbright, the screen filters — is gated on this and not on the
    // preference above: those are the picture, not decoration, and a theme that turns
    // the blur off is not asking for them to stop.
    [[nodiscard]] bool effectsSupported() const { return effectsSupported_; }

    void onDeviceLost();

    struct FrameStats {
        int drawCalls = 0;
        int textDraws = 0;
        int blurs = 0;
    };
    [[nodiscard]] const FrameStats& stats() const { return stats_; }

private:
    ID2D1SolidColorBrush* solid(const Color& color);
    ID2D1LinearGradientBrush* gradient(const Color& from, const Color& to);
    [[nodiscard]] Color applyOpacity(const Color& color) const;
    void ensureWic();
    ID2D1StrokeStyle* roundStyle(ID2D1Factory* factory);
    void drawLayout(IDWriteTextLayout* layout, Vec2 origin, const Color& color);

    ID2D1DeviceContext* context_ = nullptr;
    ID2D1DeviceContext* resourceContext_ = nullptr; // non-owning identity between frames
    Vec2 screenSize_;
    float delta_ = 0.f;

    ComPtr<ID2D1StrokeStyle> roundStyle_;
    ComPtr<ID2D1SolidColorBrush> solidBrush_;
    Color solidColor_;
    ComPtr<ID2D1LinearGradientBrush> gradientBrush_;
    Color gradientFrom_;
    Color gradientTo_;

    ComPtr<IWICImagingFactory> wic_;
    static constexpr size_t kMaxPreviews = 48;
    gfx::Cache previewKeys_{gfx::velyx_render_cache_new(kMaxPreviews), gfx::velyx_render_cache_drop};
    std::array<ComPtr<ID2D1Bitmap1>, kMaxPreviews> images_;

    std::array<ComPtr<ID2D1Bitmap1>, 2> scenes_;

    static constexpr UINT kLogoSide = 96;
    std::vector<std::uint8_t> logoShape_;
    ComPtr<ID2D1Bitmap1> logo_;
    std::uint32_t logoColor_ = 0;
    bool logoMissing_ = false;

    ComPtr<ID2D1Effect> blurEffect_;
    ComPtr<ID2D1Effect> cropEffect_;
    ComPtr<ID2D1Effect> matrixEffect_;
    std::array<float, 20> lastMatrix_{};
    ComPtr<ID2D1Effect> lookupEffect_;
    std::uint64_t lookupRevision_ = 0;
    bool lookupUnavailable_ = false;
    ComPtr<ID2D1Bitmap1> blurSnapshot_;
    D2D1_SIZE_U blurSnapshotSize_{};
    D2D1_PIXEL_FORMAT snapshotFormat_{};
    D2D1_POINT_2F effectOrigin_{};
    D2D1_RECT_F effectSource_{};

    bool snapshot(const Rect& rect);
    bool prepareLookup(const std::uint8_t* lut, std::uint64_t revision);

    int clipDepth_ = 0;
    std::vector<D2D1_MATRIX_3X2_F> transformStack_;
    std::vector<float> opacityStack_;
    std::vector<bool> clipIsLayer_;

    bool blurEnabled_ = true;
    bool shadowsEnabled_ = true;
    bool effectsSupported_ = true;
    FrameStats stats_;
};

}
