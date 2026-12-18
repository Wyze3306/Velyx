#include "Screenshot.hpp"
#include "FeatureCore.hpp"
#include "Services.hpp"

#include <windows.h>
#include <shellapi.h>
#include <wincodec.h>

#include <algorithm>
#include <json/json.hpp>
#include <chrono>
#include <vector>

#include "core/Log.hpp"
#include "core/Paths.hpp"
#include "core/Strings.hpp"
#include "dll/render/ComPtr.hpp"
#include "dll/render/GraphicsContext.hpp"

namespace velyx::screenshot {
namespace {

constexpr const char* kLog = "Screenshot";
std::atomic_uint64_t revision{};

std::tm localNow() {
    const auto now = std::chrono::system_clock::now();
    const auto time = std::chrono::system_clock::to_time_t(now);

    std::tm tm{};
    localtime_s(&tm, &time);
    return tm;
}

Result fail(std::string message) {
    Log::error(kLog, "{}", message);
    return Result{false, {}, std::move(message)};
}

} // namespace

std::filesystem::path suggestedPath(std::string_view server) {
    const std::tm tm = localNow();

    char day[16]{};
    std::snprintf(day, sizeof(day), "%04d-%02d-%02d", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday);

    char name[48]{};
    std::snprintf(name, sizeof(name), "velyx-%02d%02d%02d.png", tm.tm_hour, tm.tm_min, tm.tm_sec);

    const std::string folder = server.empty() ? "Solo" : Paths::sanitize(server);
    const auto directory = Paths::screenshots() / strings::toUtf16(folder) / day;
    std::error_code ec;
    for (unsigned index = 1; std::filesystem::exists(directory / name, ec) && !ec; ++index) {
        std::snprintf(name, sizeof(name), "velyx-%02d%02d%02d-%u.png",
                      tm.tm_hour, tm.tm_min, tm.tm_sec, index);
    }
    return directory / name;
}

Result capture(const std::filesystem::path& destination) {
    GraphicsContext& graphics = GraphicsContext::get();

    ID2D1DeviceContext* context = graphics.d2d();
    if (!context || !graphics.ready()) return fail("the renderer is not ready");

    const auto width = static_cast<UINT32>(graphics.size().x);
    const auto height = static_cast<UINT32>(graphics.size().y);
    if (width == 0 || height == 0) return fail("invalid screen size");

    const D2D1_BITMAP_PROPERTIES1 properties = D2D1::BitmapProperties1(
        D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
        D2D1::PixelFormat(DXGI_FORMAT_B8G8R8A8_UNORM, D2D1_ALPHA_MODE_PREMULTIPLIED));

    ComPtr<ID2D1Bitmap1> staging;
    if (FAILED(context->CreateBitmap(D2D1::SizeU(width, height), nullptr, 0, properties,
                                     staging.put()))) {
        return fail("the capture buffer could not be allocated");
    }

    const D2D1_POINT_2U origin{0, 0};
    const D2D1_RECT_U source{0, 0, width, height};
    if (FAILED(staging->CopyFromRenderTarget(&origin, context, &source))) {
        return fail("the back buffer could not be copied");
    }

    D2D1_MAPPED_RECT mapped{};
    if (FAILED(staging->Map(D2D1_MAP_OPTIONS_READ, &mapped))) {
        return fail("the buffer could not be read");
    }

    std::vector<uint8_t> pixels(static_cast<size_t>(width) * height * 4);
    const bool copied = feature::velyx_capture_bgra(
        mapped.bits, mapped.pitch, pixels.data(), width, height);
    staging->Unmap();
    if (!copied) return fail("invalid capture stride");

    std::error_code ec;
    std::filesystem::create_directories(destination.parent_path(), ec);

    ComPtr<IWICImagingFactory> wic;
    if (FAILED(CoCreateInstance(CLSID_WICImagingFactory, nullptr, CLSCTX_INPROC_SERVER,
                                __uuidof(IWICImagingFactory),
                                reinterpret_cast<void**>(wic.put())))) {
        return fail("WIC unavailable");
    }

    ComPtr<IWICStream> stream;
    if (FAILED(wic->CreateStream(stream.put())) ||
        FAILED(stream->InitializeFromFilename(destination.wstring().c_str(), GENERIC_WRITE))) {
        return fail("could not write to " + strings::toUtf8(destination.native()));
    }

    ComPtr<IWICBitmapEncoder> encoder;
    if (FAILED(wic->CreateEncoder(GUID_ContainerFormatPng, nullptr, encoder.put())) ||
        FAILED(encoder->Initialize(stream.get(), WICBitmapEncoderNoCache))) {
        return fail("PNG encoder unavailable");
    }

    ComPtr<IWICBitmapFrameEncode> frame;
    ComPtr<IPropertyBag2> options;
    if (FAILED(encoder->CreateNewFrame(frame.put(), options.put())) ||
        FAILED(frame->Initialize(options.get()))) {
        return fail("the image could not be initialised");
    }

    WICPixelFormatGUID format = GUID_WICPixelFormat32bppBGRA;
    if (FAILED(frame->SetSize(width, height)) || FAILED(frame->SetPixelFormat(&format))) {
        return fail("output format refused");
    }

    if (FAILED(frame->WritePixels(height, width * 4, static_cast<UINT>(pixels.size()),
                                  pixels.data())) ||
        FAILED(frame->Commit()) || FAILED(encoder->Commit())) {
        return fail("PNG encoding interrupted");
    }

    ++revision;
    Log::info(kLog, "screenshot saved");
    return Result{true, destination, {}};
}

std::vector<Entry> gallery(size_t limit) {
    // A cached page avoids walking the whole capture tree on every render.
    static thread_local std::vector<Entry> cache;
    static thread_local size_t cachedLimit = 0;
    static thread_local uint64_t cachedRevision = 0;
    static thread_local std::chrono::steady_clock::time_point expiry;
    const auto now = std::chrono::steady_clock::now();
    const auto current = revision.load();
    if (now >= expiry || limit != cachedLimit || current != cachedRevision) {
        cache.clear();
        const auto path = strings::toUtf8(Paths::screenshots().native());
        const auto list = feature::take(feature::velyx_gallery(path.c_str(), limit));
        for (const auto& row : nlohmann::json::parse(list)) {
            cache.push_back({strings::toUtf16(row.value("path", "")),
                             row.value("server", ""), row.value("day", ""),
                             row.value("size", 0LL), row.value("modified", 0LL)});
        }
        cachedLimit = limit;
        cachedRevision = current;
        expiry = now + std::chrono::seconds(2);
    }
    auto entries = cache;
    const auto& privacy = Privacy::get();
    if (privacy.hideServerAddress) {
        for (auto& shot : entries) shot.server = privacy.maskAddress(shot.server);
    }
    return entries;
}

bool revealInExplorer(const std::filesystem::path& path) {
    const std::wstring argument = L"/select,\"" + path.wstring() + L"\"";
    return reinterpret_cast<INT_PTR>(ShellExecuteW(nullptr, L"open", L"explorer.exe",
                                                   argument.c_str(), nullptr, SW_SHOWNORMAL)) > 32;
}

} // namespace velyx::screenshot
