#pragma once

#include <cstddef>
#include <memory>
#include <cstdint>

namespace velyx::gfx {

struct Bounds { float left, top, right, bottom; };
struct Pixels { std::uint32_t left, top, right, bottom; };
struct Shadow { float grow, alpha; };
struct TextRun {
    std::size_t start, end;
    std::uint32_t color;
    bool bold, italic;
};

struct FontRequest {
    const char* text;
    std::size_t length;
    const char* family;
    std::size_t familyLength;
    float size, width, height, spacing;
    std::uint32_t weight, flags;
};

// Mirrors palette.rs, which the launcher draws its own banner from.
inline constexpr std::uint32_t kSceneWidth = 240, kSceneHeight = 44;

struct RenderCache;
using Cache = std::unique_ptr<RenderCache, void (*)(RenderCache*)>;
struct PreviewSize { std::uint32_t width, height; };
struct CacheSlot {
    std::size_t index;
    bool hit;
};

extern "C" {
void velyx_matrix_multiply(const float* a, const float* b, float* out);
void velyx_matrix(float scale, float offset, float saturation, float warmth,
                  std::uint32_t simulation, float* out);
bool velyx_snapshot_region(Bounds rect, float width, float height, Pixels* out);
void velyx_gradient_line(Bounds rect, float degrees, Bounds* out);
void velyx_arc_line(float x, float y, float radius, float start, float sweep, Bounds* out);
std::size_t velyx_shadow_layers(float spread, float alpha, Shadow* layers);
bool velyx_next_text_run(const char* data, std::size_t size, TextRun* run);

void velyx_menu_scene(bool dark, std::uint32_t* bgra);
bool velyx_logo_mask(const std::uint8_t* pixels, std::uint32_t width, std::uint32_t height,
                     std::uint32_t side, std::uint8_t* mask);

RenderCache* velyx_render_cache_new(std::size_t capacity);
void velyx_render_cache_drop(RenderCache* cache);
std::size_t velyx_render_cache_size(const RenderCache* cache);
void velyx_render_cache_clear(RenderCache* cache);
PreviewSize velyx_preview_size(std::uint32_t width, std::uint32_t height);
CacheSlot velyx_preview_slot(RenderCache* cache, const void* data, std::size_t len);
CacheSlot velyx_render_cache_slot(RenderCache* cache, const FontRequest* request);
}

}
