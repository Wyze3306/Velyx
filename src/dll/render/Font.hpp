#pragma once

#include <dwrite_3.h>

#include <filesystem>
#include <array>
#include <memory>
#include <string_view>
#include <optional>
#include <string>
#include <unordered_map>
#include <vector>

#include "core/Math.hpp"
#include "dll/render/ComPtr.hpp"
#include "GraphicsCore.hpp"

namespace velyx {

enum class FontWeight {
    Thin = 100,
    ExtraLight = 200,
    Light = 300,
    Regular = 400,
    Medium = 500,
    SemiBold = 600,
    Bold = 700,
    ExtraBold = 800,
    Black = 900,
};

enum class TextAlign { Left, Center, Right };
enum class TextVAlign { Top, Middle, Bottom };

struct FontSpec {
    std::string family = "Space Grotesk";
    float size = 16.f;
    FontWeight weight = FontWeight::Regular;
    bool italic = false;
    float letterSpacing = 0.f;
    TextAlign align = TextAlign::Left;
    TextVAlign valign = TextVAlign::Middle;
    bool wrap = false;

    bool operator==(const FontSpec& o) const {
        return family == o.family && size == o.size && weight == o.weight &&
               italic == o.italic && letterSpacing == o.letterSpacing && align == o.align &&
               valign == o.valign && wrap == o.wrap;
    }
};

class FontManager {
public:
    static FontManager& get();

    bool initialize(IDWriteFactory5* factory);
    void shutdown();

    int loadDirectory(const std::filesystem::path& directory);
    bool loadFile(const std::filesystem::path& file);

    [[nodiscard]] std::vector<std::string> availableFamilies() const;

    IDWriteTextFormat* format(const FontSpec& spec);

    IDWriteTextLayout* layout(std::string_view text, const FontSpec& spec, Vec2 maxSize);

    Vec2 measure(std::string_view text, const FontSpec& spec, float maxWidth = 1e6f);

    void invalidate();

    [[nodiscard]] size_t layoutCacheSize() const { return gfx::velyx_render_cache_size(layoutKeys_.get()); }

private:
    FontManager() = default;

    void rebuildCollection();

    // A family name paired with the collection it was actually found in: the bundled
    // one, or the system's when `collection` is null.
    struct ResolvedFamily {
        std::wstring name;
        IDWriteFontCollection* collection = nullptr;
    };

    const ResolvedFamily& resolve(const std::string& family);
    IDWriteFontCollection* systemCollection();

    struct Layout {
        ComPtr<IDWriteTextLayout> object;
        std::optional<Vec2> metrics;
    };

    Layout* cachedLayout(std::string_view text, const FontSpec& spec, Vec2 maxSize);
    void clearFormats();

    static constexpr size_t kMaxFormats = 128;
    static constexpr size_t kMaxLayouts = 512;

    ComPtr<IDWriteFactory5> factory_;
    ComPtr<IDWriteFontSetBuilder1> setBuilder_;
    ComPtr<IDWriteFontCollection1> collection_;
    ComPtr<IDWriteFontCollection> systemCollection_;
    std::vector<std::string> bundledFamilies_;
    std::unordered_map<std::string, ResolvedFamily> resolved_;

    gfx::Cache formatKeys_{gfx::velyx_render_cache_new(kMaxFormats), gfx::velyx_render_cache_drop};
    gfx::Cache layoutKeys_{gfx::velyx_render_cache_new(kMaxLayouts), gfx::velyx_render_cache_drop};
    std::array<ComPtr<IDWriteTextFormat>, kMaxFormats> formats_;
    std::array<Layout, kMaxLayouts> layouts_;
};

}
