#include "Font.hpp"

#include <algorithm>
#include <optional>

#include "core/Log.hpp"
#include "core/Strings.hpp"

namespace velyx {
namespace {

constexpr const char* kLog = "Font";

const char* kFallbackFamilies[] = {"Space Grotesk", "Segoe UI Variable Text", "Segoe UI", "Arial"};

DWRITE_FONT_WEIGHT toDWrite(FontWeight weight) {
    return static_cast<DWRITE_FONT_WEIGHT>(static_cast<int>(weight));
}

DWRITE_TEXT_ALIGNMENT toDWrite(TextAlign align) {
    switch (align) {
        case TextAlign::Center: return DWRITE_TEXT_ALIGNMENT_CENTER;
        case TextAlign::Right:  return DWRITE_TEXT_ALIGNMENT_TRAILING;
        case TextAlign::Left:   break;
    }
    return DWRITE_TEXT_ALIGNMENT_LEADING;
}

DWRITE_PARAGRAPH_ALIGNMENT toDWrite(TextVAlign align) {
    switch (align) {
        case TextVAlign::Middle: return DWRITE_PARAGRAPH_ALIGNMENT_CENTER;
        case TextVAlign::Bottom: return DWRITE_PARAGRAPH_ALIGNMENT_FAR;
        case TextVAlign::Top:    break;
    }
    return DWRITE_PARAGRAPH_ALIGNMENT_NEAR;
}

gfx::FontRequest request(const FontSpec& spec, std::string_view text = {}, Vec2 size = {}) {
    const auto flags = (static_cast<std::uint32_t>(spec.align) << 4)
                     | (static_cast<std::uint32_t>(spec.valign) << 2)
                     | (spec.italic ? 2u : 0u) | (spec.wrap ? 1u : 0u);
    return {text.data(), text.size(), spec.family.data(), spec.family.size(),
            spec.size, size.x, size.y, spec.letterSpacing,
            static_cast<std::uint32_t>(spec.weight), flags};
}

}

FontManager& FontManager::get() {
    static FontManager instance;
    return instance;
}

bool FontManager::initialize(IDWriteFactory5* factory) {
    if (!factory) return false;

    // Keep an incoming reference even when reinitializing the current factory.
    ComPtr<IDWriteFactory5> next(factory);
    shutdown();
    factory_ = std::move(next);

    if (FAILED(factory_->CreateFontSetBuilder(setBuilder_.put()))) {
        Log::warn(kLog, "bundled fonts unavailable");
        setBuilder_.reset();
    }

    return true;
}

void FontManager::shutdown() {
    invalidate();
    clearFormats();
    resolved_.clear();
    systemCollection_.reset();
    collection_.reset();
    setBuilder_.reset();
    factory_.reset();
    bundledFamilies_.clear();
}

void FontManager::invalidate() {
    for (auto& entry : layouts_) entry = {};
    gfx::velyx_render_cache_clear(layoutKeys_.get());
}

void FontManager::clearFormats() {
    for (auto& format : formats_) format.reset();
    gfx::velyx_render_cache_clear(formatKeys_.get());
}

bool FontManager::loadFile(const std::filesystem::path& file) {
    if (!factory_ || !setBuilder_) return false;

    ComPtr<IDWriteFontFile> fontFile;
    if (FAILED(factory_->CreateFontFileReference(file.wstring().c_str(), nullptr,
                                                 fontFile.put()))) {
        Log::warn(kLog, "could not open font {}", file.filename().string());
        return false;
    }

    if (FAILED(setBuilder_->AddFontFile(fontFile.get()))) {
        Log::warn(kLog, "{} is not a usable font file", file.filename().string());
        return false;
    }

    return true;
}

int FontManager::loadDirectory(const std::filesystem::path& directory) {
    std::error_code ec;
    if (!std::filesystem::exists(directory, ec)) return 0;

    int loaded = 0;
    for (const auto& entry : std::filesystem::directory_iterator(directory, ec)) {
        if (!entry.is_regular_file(ec)) continue;

        const auto extension = strings::toLower(entry.path().extension().string());
        if (extension != ".ttf" && extension != ".otf" && extension != ".ttc") continue;

        if (loadFile(entry.path())) ++loaded;
    }

    if (loaded > 0) {
        rebuildCollection();
        Log::info(kLog, "loaded {} bundled font file(s) from {}", loaded,
                  directory.filename().string());
    }

    return loaded;
}

void FontManager::rebuildCollection() {
    if (!factory_ || !setBuilder_) return;

    ComPtr<IDWriteFontSet> fontSet;
    if (FAILED(setBuilder_->CreateFontSet(fontSet.put()))) return;

    ComPtr<IDWriteFontCollection1> replacement;
    if (FAILED(factory_->CreateFontCollectionFromFontSet(fontSet.get(), replacement.put()))) {
        Log::warn(kLog, "could not create the font collection");
        return;
    }

    collection_ = std::move(replacement);
    bundledFamilies_.clear();
    const UINT32 count = collection_->GetFontFamilyCount();
    for (UINT32 i = 0; i < count; ++i) {
        ComPtr<IDWriteFontFamily1> family;
        if (FAILED(collection_->GetFontFamily(i, family.put()))) continue;

        ComPtr<IDWriteLocalizedStrings> names;
        if (FAILED(family->GetFamilyNames(names.put()))) continue;

        UINT32 length = 0;
        if (FAILED(names->GetStringLength(0, &length))) continue;

        std::wstring name(length + 1, L'\0');
        if (FAILED(names->GetString(0, name.data(), length + 1))) continue;
        name.resize(length);

        bundledFamilies_.push_back(strings::toUtf8(name));
    }

    clearFormats();
    resolved_.clear();
    invalidate();

    Log::info(kLog, "bundled families: {}", strings::join(bundledFamilies_, ", "));
}

std::vector<std::string> FontManager::availableFamilies() const {
    std::vector<std::string> families = bundledFamilies_;

    if (factory_) {

        auto* base = static_cast<IDWriteFactory*>(factory_.get());

        ComPtr<IDWriteFontCollection> system;
        if (SUCCEEDED(base->GetSystemFontCollection(system.put(), FALSE))) {
            const UINT32 count = system->GetFontFamilyCount();
            for (UINT32 i = 0; i < count; ++i) {
                ComPtr<IDWriteFontFamily> family;
                if (FAILED(system->GetFontFamily(i, family.put()))) continue;

                ComPtr<IDWriteLocalizedStrings> names;
                if (FAILED(family->GetFamilyNames(names.put()))) continue;

                UINT32 length = 0;
                if (FAILED(names->GetStringLength(0, &length))) continue;

                std::wstring name(length + 1, L'\0');
                if (FAILED(names->GetString(0, name.data(), length + 1))) continue;
                name.resize(length);

                families.push_back(strings::toUtf8(name));
            }
        }
    }

    std::ranges::sort(families);
    families.erase(std::ranges::unique(families).begin(), families.end());
    return families;
}

IDWriteFontCollection* FontManager::systemCollection() {
    if (!systemCollection_ && factory_) {

        // IDWriteFactory3 hides the one-collection overload behind a wider one, so the
        // call is made through the base interface.
        auto* base = static_cast<IDWriteFactory*>(factory_.get());
        base->GetSystemFontCollection(systemCollection_.put(), FALSE);
    }
    return systemCollection_.get();
}

namespace {

bool collectionHas(IDWriteFontCollection* collection, const std::wstring& family) {
    if (!collection || family.empty()) return false;

    UINT32 index = 0;
    BOOL found = FALSE;
    return SUCCEEDED(collection->FindFamilyName(family.c_str(), &index, &found)) && found;
}

}

// CreateTextFormat accepts a family nothing can draw: it reports success and the text
// comes out in whatever DirectWrite falls back to, which is how a mistyped or missing
// family used to turn the whole interface into Tahoma without a word in the log. The
// family is therefore looked up before it is asked for.
const FontManager::ResolvedFamily& FontManager::resolve(const std::string& family) {
    if (const auto it = resolved_.find(family); it != resolved_.end()) return it->second;

    const auto lookup = [&](const std::string& candidate) -> std::optional<ResolvedFamily> {
        const std::wstring wide = strings::toUtf16(candidate);
        if (collectionHas(collection_.get(), wide)) return ResolvedFamily{wide, collection_.get()};
        if (collectionHas(systemCollection(), wide)) return ResolvedFamily{wide, nullptr};
        return std::nullopt;
    };

    const auto remember = [&](ResolvedFamily value) -> const ResolvedFamily& {
        return resolved_.emplace(family, std::move(value)).first->second;
    };

    if (const auto direct = lookup(family)) return remember(*direct);

    for (const char* candidate : kFallbackFamilies) {
        const auto fallback = lookup(candidate);
        if (!fallback) continue;

        Log::warn(kLog, "no font family '{}' anywhere, drawing in '{}' instead", family, candidate);
        return remember(*fallback);
    }

    Log::warn(kLog, "no font family '{}' and no fallback available; DirectWrite will choose",
              family);
    return remember(ResolvedFamily{strings::toUtf16(family), nullptr});
}

IDWriteTextFormat* FontManager::format(const FontSpec& spec) {
    if (!factory_) return nullptr;

    const auto key = request(spec);
    const auto slot = gfx::velyx_render_cache_slot(formatKeys_.get(), &key);
    auto& cached = formats_[slot.index];
    if (slot.hit && cached) return cached.get();
    cached.reset();

    const ResolvedFamily& resolved = resolve(spec.family);

    ComPtr<IDWriteTextFormat> format;
    const HRESULT hr = factory_->CreateTextFormat(
        resolved.name.c_str(), resolved.collection, toDWrite(spec.weight),
        spec.italic ? DWRITE_FONT_STYLE_ITALIC : DWRITE_FONT_STYLE_NORMAL,
        DWRITE_FONT_STRETCH_NORMAL, spec.size, L"", format.put());

    if (FAILED(hr) || !format) {
        Log::error(kLog, "no usable font for family '{}'", spec.family);
        return nullptr;
    }

    format->SetTextAlignment(toDWrite(spec.align));
    format->SetParagraphAlignment(toDWrite(spec.valign));
    format->SetWordWrapping(spec.wrap ? DWRITE_WORD_WRAPPING_WRAP : DWRITE_WORD_WRAPPING_NO_WRAP);

    // On wrapped text this ends the last line that fits.
    ComPtr<IDWriteInlineObject> ellipsis;
    if (SUCCEEDED(factory_->CreateEllipsisTrimmingSign(format.get(), ellipsis.put()))) {
        const DWRITE_TRIMMING trimming{spec.wrap ? DWRITE_TRIMMING_GRANULARITY_WORD
                                                 : DWRITE_TRIMMING_GRANULARITY_CHARACTER, 0, 0};
        format->SetTrimming(&trimming, ellipsis.get());
    }

    cached = std::move(format);
    return cached.get();
}

IDWriteTextLayout* FontManager::layout(std::string_view text, const FontSpec& spec, Vec2 maxSize) {
    auto* entry = cachedLayout(text, spec, maxSize);
    return entry ? entry->object.get() : nullptr;
}

FontManager::Layout* FontManager::cachedLayout(std::string_view text, const FontSpec& spec,
                                                Vec2 maxSize) {
    if (!factory_) return nullptr;

    const auto key = request(spec, text, maxSize);
    const auto slot = gfx::velyx_render_cache_slot(layoutKeys_.get(), &key);
    auto& cached = layouts_[slot.index];
    if (slot.hit && cached.object) return &cached;
    // A failed DirectWrite call must leave the new key empty for the next attempt.
    cached = {};

    IDWriteTextFormat* textFormat = format(spec);
    if (!textFormat) return nullptr;

    const std::wstring wide = strings::toUtf16(text);

    ComPtr<IDWriteTextLayout> created;
    if (FAILED(factory_->CreateTextLayout(wide.c_str(), static_cast<UINT32>(wide.size()),
                                          textFormat, maxSize.x, maxSize.y, created.put()))) {
        return nullptr;
    }

    if (spec.letterSpacing != 0.f) {
        ComPtr<IDWriteTextLayout1> layout1;
        if (SUCCEEDED(created->QueryInterface(__uuidof(IDWriteTextLayout1),
                                              reinterpret_cast<void**>(layout1.put())))) {
            const DWRITE_TEXT_RANGE range{0, static_cast<UINT32>(wide.size())};
            layout1->SetCharacterSpacing(spec.letterSpacing, spec.letterSpacing, 0.f, range);
        }
    }

    cached.object = std::move(created);
    return &cached;
}

Vec2 FontManager::measure(std::string_view text, const FontSpec& spec, float maxWidth) {
    auto* entry = cachedLayout(text, spec, {maxWidth, 4096.f});
    if (!entry) return {};
    if (!entry->metrics) {
        DWRITE_TEXT_METRICS metrics{};
        if (FAILED(entry->object->GetMetrics(&metrics))) return {};
        entry->metrics = Vec2{metrics.widthIncludingTrailingWhitespace, metrics.height};
    }
    return *entry->metrics;
}

}
