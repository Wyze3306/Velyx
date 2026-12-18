// GPU-independent smoke test of the actual Direct2D colour pass, no game required.
#include <cstdio>

#if __has_include(<d2d1_3.h>) && __has_include(<d2d1effects_2.h>)
#include <d2d1_3.h>
#include <d2d1effects_2.h>
#include <d3d11.h>
#include <array>
#include <cstdlib>

#include "dll/render/ColorMatrix.hpp"
#include "dll/render/Renderer.hpp"

using namespace velyx;

namespace {
struct Failure {
    HRESULT code;
    const char* operation;
};

void require(HRESULT hr, const char* operation) {
    if (FAILED(hr)) throw Failure{hr, operation};
}

using Table = std::array<BYTE, 17 * 17 * 17 * 4>;
using Pixel = std::array<int, 3>;
using Stripe = std::array<Pixel, 4>;

Table rotation(bool reverse) {
    Table lut{};
    for (size_t i = 0; i < lut.size() / 4; ++i) {
        const auto r = static_cast<BYTE>((i % 17) * 255 / 16);
        const auto g = static_cast<BYTE>((i / 17 % 17) * 255 / 16);
        const auto b = static_cast<BYTE>((i / 289) * 255 / 16);
        lut[i*4] = reverse ? b : g;
        lut[i*4+1] = reverse ? r : b;
        lut[i*4+2] = reverse ? g : r;
        lut[i*4+3] = 255;
    }
    return lut;
}

int test() {
    ComPtr<ID3D11Device> d3d;
    require(D3D11CreateDevice(nullptr, D3D_DRIVER_TYPE_WARP, nullptr, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                              nullptr, 0, D3D11_SDK_VERSION, d3d.put(), nullptr, nullptr), "WARP");
    ComPtr<IDXGIDevice> dxgi;
    require(d3d.as(dxgi), "DXGI");
    ComPtr<ID2D1Factory1> factory;
    require(D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, __uuidof(ID2D1Factory1), nullptr,
                              reinterpret_cast<void**>(factory.put())), "Direct2D factory");
    ComPtr<ID2D1Device> device;
    require(factory->CreateDevice(dxgi.get(), device.put()), "Direct2D device");
    ComPtr<ID2D1DeviceContext2> dc;
    ComPtr<ID2D1DeviceContext> context;
    require(device->CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE, context.put()), "context");
    require(context.as(dc), "Direct2D 1.3");

    // Probe the optional feature explicitly. The renderer deliberately falls
    // back to ordinary filters when a driver doesn't provide the LUT effect.
    const auto lut = rotation(false);
    constexpr UINT32 extents[]{17, 17, 17};
    constexpr UINT32 strides[]{68, 1156};
    ComPtr<ID2D1LookupTable3D> probe;
    require(dc->CreateLookupTable3D(D2D1_BUFFER_PRECISION_8BPC_UNORM, extents, lut.data(),
                                     static_cast<UINT32>(lut.size()), strides, probe.put()), "LUT");
    ComPtr<ID2D1Effect> effect;
    require(dc->CreateEffect(CLSID_D2D1LookupTable3D, effect.put()), "LUT effect");

    const auto format = D2D1::PixelFormat(DXGI_FORMAT_B8G8R8A8_UNORM, D2D1_ALPHA_MODE_PREMULTIPLIED);
    const auto surface = D2D1::BitmapProperties1(D2D1_BITMAP_OPTIONS_TARGET, format);
    const auto staging = D2D1::BitmapProperties1(
        D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW, format);
    ComPtr<ID2D1Bitmap1> target, readback;
    require(context->CreateBitmap({16, 4}, nullptr, 0, surface, target.put()), "surface");
    require(context->CreateBitmap({16, 4}, nullptr, 0, staging, readback.put()), "staging");

    Renderer renderer;
    const auto draw = [&](const BYTE* table, std::uint64_t revision,
                          const ColorMatrix& matrix, const Stripe& expected) {
        context->SetTarget(target.get());
        context->BeginDraw();
        if (!renderer.begin(context.get(), {16, 4}, 0.016f)) throw Failure{E_FAIL, "renderer begin"};
        renderer.fillRect({0, 0, 4, 4}, Color::rgb8(255, 0, 0));
        renderer.fillRect({4, 0, 8, 4}, Color::rgb8(0, 255, 0));
        renderer.fillRect({8, 0, 12, 4}, Color::rgb8(0, 0, 255));
        renderer.fillRect({12, 0, 16, 4}, Color::rgb8(53, 147, 213));
        renderer.colorMatrix({0, 0, 16, 4}, matrix.data(), table, revision);
        renderer.end();
        require(context->EndDraw(), "draw");
        context->SetTarget(nullptr);
        require(readback->CopyFromBitmap(nullptr, target.get(), nullptr), "readback");
        D2D1_MAPPED_RECT map{};
        require(readback->Map(D2D1_MAP_OPTIONS_READ, &map), "map");
        bool valid = true;
        for (size_t i = 0; i < expected.size(); ++i) {
            const BYTE* p = map.bits + 2 * map.pitch + (4 * i + 2) * 4;
            const Pixel rgb{p[2], p[1], p[0]};
            for (size_t j = 0; j < 3; ++j) {
                if (std::abs(rgb[j] - expected[i][j]) > 2) {
                    std::fprintf(stderr, "stripe %zu channel %zu got %d expected %d\n",
                                 i, j, rgb[j], expected[i][j]);
                    valid = false;
                }
            }
        }
        require(readback->Unmap(), "unmap");
        if (!valid) throw Failure{E_FAIL, "pixel check"};
    };

    constexpr Pixel red{255,0,0}, green{0,255,0}, blue{0,0,255}, dim{128,0,0};
    ColorMatrix halfRed = kIdentityMatrix;
    halfRed[0] = 0.5f;
    draw(lut.data(), 0, kIdentityMatrix, {blue, red, green, Pixel{147,213,53}});
    draw(lut.data(), 0, halfRed, {blue, dim, green, Pixel{74,213,53}}); // LUT must precede the matrix.
    draw(rotation(true).data(), 1, kIdentityMatrix, {green, blue, red, Pixel{213,53,147}});
    draw(nullptr, 0, halfRed, {dim, green, blue, Pixel{27,147,213}});
    renderer.onDeviceLost();
    draw(lut.data(), 1, kIdentityMatrix, {blue, red, green, Pixel{147,213,53}});
    std::puts("WARP LUT axes, composition, revision, disable and reset passed");
    return 0;
}
}

int main() {
    if (FAILED(CoInitializeEx(nullptr, COINIT_MULTITHREADED))) return 1;
    int result = 1;
    try {
        result = test();
    } catch (const Failure& error) {
        const auto hr = error.code;
        const bool skip = hr == E_NOTIMPL || hr == E_NOINTERFACE || hr == DXGI_ERROR_UNSUPPORTED ||
                          hr == D2DERR_EFFECT_IS_NOT_REGISTERED || hr == D2DERR_INSUFFICIENT_DEVICE_CAPABILITIES;
        std::printf("%s WARP %s (0x%08lX)\n", skip ? "SKIP" : "FAIL", error.operation,
                    static_cast<unsigned long>(hr));
        result = skip ? 0 : 1;
    }
    CoUninitialize();
    return result;
}
#else
int main() {
    std::puts("SKIP Direct2D LUT missing from build SDK");
    return 0;
}
#endif
