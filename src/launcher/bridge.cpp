// What the Rust launcher and injector need from the native side.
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

// Returns an InjectResult. `detail` receives the technical reason of a failure.
extern "C" int velyx_inject(unsigned pid, const wchar_t* dll, char* detail, size_t size) noexcept try {
    std::string reason;
    const auto result = Process::injectLibrary(pid, std::filesystem::path(dll), &reason);
    if (size) {
        const auto n = reason.copy(detail, size - 1);
        detail[n] = 0;
    }
    return static_cast<int>(result);
} catch (...) { return static_cast<int>(InjectResult::Failed); }

extern "C" bool velyx_loaded(unsigned pid, const wchar_t* dll) noexcept try {
    return Process::isModuleLoaded(pid, std::filesystem::path(dll).filename().string());
} catch (...) { return false; }

// Fills `pids` with the running processes of that name, and returns how many there are.
extern "C" size_t velyx_find(const char* executable, unsigned* pids, size_t capacity) noexcept try {
    size_t count = 0;
    for (const auto& process : Process::findByName(executable)) {
        if (count < capacity) pids[count] = process.pid;
        ++count;
    }
    return count;
} catch (...) { return 0; }
