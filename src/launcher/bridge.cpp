// The Rust launcher only uses the native client included in this build.
#include <windows.h>
#include <shobjidl.h>
#include <algorithm>
#include <string>
#include "core/Process.hpp"

using namespace velyx;

extern "C" HRESULT velyx_activate(const wchar_t* id) noexcept {
    const HRESULT init = CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);
    if (FAILED(init) && init != RPC_E_CHANGED_MODE) return init;
    IApplicationActivationManager* manager = nullptr;
    HRESULT result = CoCreateInstance(CLSID_ApplicationActivationManager, nullptr,
        CLSCTX_LOCAL_SERVER, IID_PPV_ARGS(&manager));
    if (SUCCEEDED(result)) {
        CoAllowSetForegroundWindow(manager, nullptr);
        DWORD starter = 0;
        result = manager->ActivateApplication(id, nullptr, AO_NONE, &starter);
        manager->Release();
    }
    if (SUCCEEDED(init)) CoUninitialize();
    return result;
}

extern "C" bool velyx_grant(const wchar_t* dir) noexcept try {
    return Process::grantAppContainerAccess(dir);
} catch (...) { return false; }

extern "C" bool velyx_client(unsigned pid, const wchar_t* bin, char* error, size_t size) noexcept try {
    std::string reason;
    if (Process::injectLibrary(pid, std::filesystem::path(bin) / "Velyx.dll", &reason)) return true;
    if (size) {
        const auto n = reason.copy(error, size - 1);
        error[n] = 0;
    }
    return false;
} catch (...) { return false; }
