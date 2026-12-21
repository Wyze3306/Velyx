// A stand-in for the game: a real window, a real D3D11 swapchain and nothing else.
// The injector test starts it as Minecraft.Windows.exe, puts the client inside and
// checks that the overlay comes up on frames this process presents.
#include <windows.h>
#include <d3d11.h>

#include <cstdlib>
#include <cstring>
#include <string>
#include <vector>

namespace {

UINT width = 1280;
UINT height = 720;

LRESULT CALLBACK procedure(HWND window, UINT message, WPARAM wide, LPARAM lng) {
    if (message == WM_DESTROY) {
        PostQuitMessage(0);
        return 0;
    }
    return DefWindowProcW(window, message, wide, lng);
}

template <class T>
void drop(T*& pointer) {
    if (pointer) pointer->Release();
    pointer = nullptr;
}

// Stepped hills under a gradient sky, so blur, dimming and contrast have something
// to work on when a person looks at a capture of the overlay.
std::vector<UINT32> scene() {
    std::vector<UINT32> pixels(width * height);
    const auto mix = [](UINT32 a, UINT32 b, float t) {
        UINT32 out = 0xFF000000u;
        for (int shift = 0; shift < 24; shift += 8) {
            const float from = static_cast<float>((a >> shift) & 255);
            const float to = static_cast<float>((b >> shift) & 255);
            out |= static_cast<UINT32>(from + (to - from) * t) << shift;
        }
        return out;
    };
    for (UINT y = 0; y < height; ++y) {
        for (UINT x = 0; x < width; ++x) {
            UINT32 colour = mix(0xFF6FA8F0u, 0xFFCFE4FFu, static_cast<float>(y) / height);
            const UINT column = x / 40;
            const UINT hills = 420 - ((column * 37) % 5) * 28 + ((column / 3) % 4) * 24;
            const UINT near_ = 560 - ((column * 17) % 4) * 24;
            const UINT grain = ((x / 10) * 7 + (y / 10) * 13 + (x / 10) * (y / 10)) % 5;
            if (y > hills) colour = mix(0xFF6FA35Cu, 0xFF527F45u, grain / 5.f);
            if (y > near_) colour = mix(y < near_ + 20 ? 0xFF7DBB55u : 0xFF86603Fu, 0xFF4A3A28u, grain / 9.f);
            pixels[y * width + x] = colour;
        }
    }
    return pixels;
}

} // namespace

int main(int argc, char** argv) {
    // Leave on our own if the test driver dies: the first argument is in seconds. Two
    // more give another size, to look at the interface in a small window.
    const DWORD life = argc > 1 ? static_cast<DWORD>(std::atoi(argv[1])) * 1000 : 60000;
    if (argc > 3) {
        width = static_cast<UINT>(std::atoi(argv[2]));
        height = static_cast<UINT>(std::atoi(argv[3]));
    }
    const HINSTANCE self = GetModuleHandleW(nullptr);

    WNDCLASSW type{};
    type.lpfnWndProc = procedure;
    type.hInstance = self;
    type.hCursor = LoadCursorW(nullptr, reinterpret_cast<LPCWSTR>(IDC_ARROW));
    type.lpszClassName = L"Bedrock";
    if (!RegisterClassW(&type)) return 2;

    RECT area{0, 0, static_cast<LONG>(width), static_cast<LONG>(height)};
    AdjustWindowRect(&area, WS_OVERLAPPEDWINDOW, FALSE);
    const HWND window = CreateWindowW(L"Bedrock", L"Minecraft", WS_OVERLAPPEDWINDOW | WS_VISIBLE, 40,
                                      20, area.right - area.left, area.bottom - area.top, nullptr,
                                      nullptr, self, nullptr);
    if (!window) return 3;

    DXGI_SWAP_CHAIN_DESC desc{};
    desc.BufferCount = 2;
    desc.BufferDesc.Width = width;
    desc.BufferDesc.Height = height;
    desc.BufferDesc.Format = DXGI_FORMAT_B8G8R8A8_UNORM;
    desc.BufferUsage = DXGI_USAGE_RENDER_TARGET_OUTPUT;
    desc.OutputWindow = window;
    desc.SampleDesc.Count = 1;
    desc.Windowed = TRUE;
    desc.SwapEffect = DXGI_SWAP_EFFECT_DISCARD;

    ID3D11Device* device = nullptr;
    ID3D11DeviceContext* context = nullptr;
    IDXGISwapChain* chain = nullptr;
    HRESULT made = E_FAIL;
    for (const auto driver : {D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP}) {
        made = D3D11CreateDeviceAndSwapChain(nullptr, driver, nullptr, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                                             nullptr, 0, D3D11_SDK_VERSION, &desc, &chain, &device,
                                             nullptr, &context);
        if (SUCCEEDED(made)) break;
    }
    if (FAILED(made)) return 4;

    const auto pixels = scene();
    D3D11_TEXTURE2D_DESC picture{};
    picture.Width = width;
    picture.Height = height;
    picture.MipLevels = picture.ArraySize = 1;
    picture.Format = DXGI_FORMAT_B8G8R8A8_UNORM;
    picture.SampleDesc.Count = 1;
    picture.Usage = D3D11_USAGE_DEFAULT;
    picture.BindFlags = D3D11_BIND_SHADER_RESOURCE;
    const D3D11_SUBRESOURCE_DATA data{pixels.data(), width * 4, 0};
    ID3D11Texture2D* landscape = nullptr;
    if (FAILED(device->CreateTexture2D(&picture, &data, &landscape))) return 5;

    const ULONGLONG end = GetTickCount64() + life;
    MSG message{};
    while (message.message != WM_QUIT && GetTickCount64() < end) {
        if (PeekMessageW(&message, nullptr, 0, 0, PM_REMOVE)) {
            TranslateMessage(&message);
            DispatchMessageW(&message);
            continue;
        }
        ID3D11Texture2D* buffer = nullptr;
        if (SUCCEEDED(chain->GetBuffer(0, __uuidof(ID3D11Texture2D), reinterpret_cast<void**>(&buffer)))) {
            context->CopyResource(buffer, landscape);
            drop(buffer);
        }
        chain->Present(0, 0);
        Sleep(15);
    }

    drop(landscape);
    drop(chain);
    drop(context);
    drop(device);
    return 0;
}
