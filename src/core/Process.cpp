#include "Process.hpp"

#include <windows.h>
#include <winternl.h>
#include <tlhelp32.h>
#include <psapi.h>
#include <aclapi.h>
#include <sddl.h>

#include <chrono>
#include <format>
#include <thread>

#include "Log.hpp"
#include "Strings.hpp"

namespace velyx {
namespace {

constexpr const char* kLog = "Process";

struct HandleGuard {
    HANDLE handle = nullptr;
    explicit HandleGuard(HANDLE h) : handle(h) {}
    ~HandleGuard() { if (handle && handle != INVALID_HANDLE_VALUE) CloseHandle(handle); }
    HandleGuard(const HandleGuard&) = delete;
    HandleGuard& operator=(const HandleGuard&) = delete;
    [[nodiscard]] bool valid() const { return handle && handle != INVALID_HANDLE_VALUE; }
};

// Wine leaves the snapshot name empty for a process the GDK loader started, which
// is how Minecraft comes up on that stack. The process's own PEB still carries the
// image path, so read it from there when the snapshot has nothing to offer.
std::filesystem::path imagePathFromPeb(uint32_t pid) {
    using NtQueryInformationProcessFn =
        NTSTATUS(WINAPI*)(HANDLE, PROCESSINFOCLASS, PVOID, ULONG, PULONG);

    static const auto query = reinterpret_cast<NtQueryInformationProcessFn>(
        reinterpret_cast<void*>(
            GetProcAddress(GetModuleHandleW(L"ntdll.dll"), "NtQueryInformationProcess")));
    if (!query) return {};

    const HandleGuard process(
        OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, FALSE, pid));
    if (!process.valid()) return {};

    PROCESS_BASIC_INFORMATION basic{};
    ULONG written = 0;
    if (query(process.handle, ProcessBasicInformation, &basic, sizeof(basic), &written)) {
        return {};
    }

    PEB peb{};
    RTL_USER_PROCESS_PARAMETERS parameters{};
    if (!ReadProcessMemory(process.handle, basic.PebBaseAddress, &peb, sizeof(peb), nullptr) ||
        !ReadProcessMemory(process.handle, peb.ProcessParameters, &parameters,
                           sizeof(parameters), nullptr)) {
        return {};
    }

    std::wstring image(parameters.ImagePathName.Length / sizeof(wchar_t), L'\0');
    if (image.empty() ||
        !ReadProcessMemory(process.handle, parameters.ImagePathName.Buffer, image.data(),
                           image.size() * sizeof(wchar_t), nullptr)) {
        return {};
    }

    return std::filesystem::path(image);
}

}

std::vector<ProcessInfo> Process::enumerate() {
    std::vector<ProcessInfo> processes;

    const HandleGuard snapshot(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0));
    if (!snapshot.valid()) return processes;

    PROCESSENTRY32W entry{};
    entry.dwSize = sizeof(entry);

    if (!Process32FirstW(snapshot.handle, &entry)) return processes;

    do {
        ProcessInfo info;
        info.pid = entry.th32ProcessID;
        info.name = strings::toUtf8(entry.szExeFile);

        if (info.name.empty()) {
            info.executable = imagePathFromPeb(info.pid);
            info.name = info.executable.filename().string();
        }

        processes.push_back(std::move(info));
    } while (Process32NextW(snapshot.handle, &entry));

    return processes;
}

std::vector<ProcessInfo> Process::findByName(std::string_view executableName) {
    std::vector<ProcessInfo> matches;

    for (auto& process : enumerate()) {
        if (strings::toLower(process.name) == strings::toLower(executableName)) {
            matches.push_back(std::move(process));
        }
    }

    return matches;
}

bool Process::isRunning(uint32_t pid) {
    const HandleGuard handle(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid));
    if (!handle.valid()) return false;

    DWORD exitCode = 0;
    return GetExitCodeProcess(handle.handle, &exitCode) && exitCode == STILL_ACTIVE;
}

std::string Process::imageName(uint32_t pid) {
    const HandleGuard process(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid));
    if (process.valid()) {
        wchar_t path[MAX_PATH]{};
        DWORD size = MAX_PATH;
        if (QueryFullProcessImageNameW(process.handle, 0, path, &size)) {
            return std::filesystem::path(std::wstring(path, size)).filename().string();
        }
    }

    return imagePathFromPeb(pid).filename().string();
}

bool Process::terminate(uint32_t pid) {
    const HandleGuard handle(OpenProcess(PROCESS_TERMINATE, FALSE, pid));
    if (!handle.valid()) return false;
    return TerminateProcess(handle.handle, 0) != 0;
}

uintptr_t Process::moduleBase(uint32_t pid, std::string_view moduleName) {
    const HandleGuard snapshot(
        CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid));
    if (!snapshot.valid()) return 0;

    MODULEENTRY32W entry{};
    entry.dwSize = sizeof(entry);

    if (!Module32FirstW(snapshot.handle, &entry)) return 0;

    const std::string wanted = strings::toLower(moduleName);
    do {
        if (strings::toLower(strings::toUtf8(entry.szModule)) == wanted) {
            return reinterpret_cast<uintptr_t>(entry.modBaseAddr);
        }
    } while (Module32NextW(snapshot.handle, &entry));

    return 0;
}

bool Process::isModuleLoaded(uint32_t pid, std::string_view moduleName) {
    return moduleBase(pid, moduleName) != 0;
}

bool Process::grantAppContainerAccess(const std::filesystem::path& target) {

    PSID sid = nullptr;
    if (!ConvertStringSidToSidW(L"S-1-15-2-1", &sid)) {
        Log::warn(kLog, "could not build the AppContainer SID: {}",
                  strings::systemError(GetLastError()));
        return false;
    }

    PACL existing = nullptr;
    PSECURITY_DESCRIPTOR descriptor = nullptr;
    auto path = target.wstring();

    DWORD status = GetNamedSecurityInfoW(path.c_str(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION,
                                         nullptr, nullptr, &existing, nullptr, &descriptor);
    if (status != ERROR_SUCCESS) {
        LocalFree(sid);
        Log::warn(kLog, "GetNamedSecurityInfo failed for {}: {}",
                  target.string(), strings::systemError(status));
        return false;
    }

    EXPLICIT_ACCESSW access{};
    access.grfAccessPermissions = GENERIC_READ | GENERIC_EXECUTE;
    access.grfAccessMode = GRANT_ACCESS;
    access.grfInheritance = SUB_CONTAINERS_AND_OBJECTS_INHERIT;
    access.Trustee.TrusteeForm = TRUSTEE_IS_SID;
    access.Trustee.TrusteeType = TRUSTEE_IS_WELL_KNOWN_GROUP;
    access.Trustee.ptstrName = static_cast<LPWSTR>(sid);

    PACL updated = nullptr;
    status = SetEntriesInAclW(1, &access, existing, &updated);
    if (status == ERROR_SUCCESS) {
        status = SetNamedSecurityInfoW(path.data(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION,
                                       nullptr, nullptr, updated, nullptr);
    }

    if (updated) LocalFree(updated);
    if (descriptor) LocalFree(descriptor);
    LocalFree(sid);

    if (status != ERROR_SUCCESS) {
        Log::warn(kLog, "could not grant AppContainer access to {}: {}",
                  target.string(), strings::systemError(status));
        return false;
    }

    return true;
}

InjectResult Process::injectLibrary(uint32_t pid, const std::filesystem::path& dll,
                                    std::string* detail) {
    const auto stop = [&](InjectResult result, std::string message) {
        Log::error(kLog, "injection into {}: {}", pid, message);
        if (detail) *detail = std::move(message);
        return result;
    };
    const auto lastError = [](const char* call) {
        return std::format("{}: {}", call, strings::systemError(GetLastError()));
    };

    std::error_code ec;
    if (!std::filesystem::is_regular_file(dll, ec)) {
        return stop(InjectResult::MissingLibrary, std::format("{} does not exist", dll.string()));
    }

    // Loading it again would only raise its reference count and report a success that
    // changed nothing.
    const std::string name = dll.filename().string();
    if (isModuleLoaded(pid, name)) {
        return stop(InjectResult::AlreadyLoaded, std::format("{} is already loaded", name));
    }

    // Bedrock runs in an AppContainer: without this ACE, LoadLibraryW returns 0.
    grantAppContainerAccess(dll);

    const HandleGuard process(OpenProcess(
        PROCESS_CREATE_THREAD | PROCESS_QUERY_INFORMATION | PROCESS_VM_OPERATION |
            PROCESS_VM_WRITE | PROCESS_VM_READ,
        FALSE, pid));
    if (!process.valid()) {
        // Windows calls a process id nobody holds any more an invalid parameter.
        const DWORD code = GetLastError();
        const auto message = lastError("OpenProcess");
        return stop(code == ERROR_INVALID_PARAMETER ? InjectResult::ProcessGone
                    : code == ERROR_ACCESS_DENIED   ? InjectResult::AccessDenied
                                                    : InjectResult::Failed,
                    message);
    }

    const std::wstring wide = std::filesystem::absolute(dll, ec).wstring();
    const SIZE_T bytes = (wide.size() + 1) * sizeof(wchar_t);

    void* remote = VirtualAllocEx(process.handle, nullptr, bytes, MEM_COMMIT | MEM_RESERVE,
                                  PAGE_READWRITE);
    if (!remote) return stop(InjectResult::Failed, lastError("VirtualAllocEx"));

    if (!WriteProcessMemory(process.handle, remote, wide.c_str(), bytes, nullptr)) {
        const auto message = lastError("WriteProcessMemory");
        VirtualFreeEx(process.handle, remote, 0, MEM_RELEASE);
        return stop(InjectResult::Failed, message);
    }

    const HMODULE kernel32 = GetModuleHandleW(L"kernel32.dll");
    const auto loadLibrary = reinterpret_cast<LPTHREAD_START_ROUTINE>(
        reinterpret_cast<void*>(GetProcAddress(kernel32, "LoadLibraryW")));

    const HandleGuard thread(
        CreateRemoteThread(process.handle, nullptr, 0, loadLibrary, remote, 0, nullptr));
    if (!thread.valid()) {
        const auto message = lastError("CreateRemoteThread");
        VirtualFreeEx(process.handle, remote, 0, MEM_RELEASE);
        return stop(InjectResult::Failed, message);
    }

    if (WaitForSingleObject(thread.handle, 15000) != WAIT_OBJECT_0) {
        // The game may still be reading the path. Leaving those few bytes to it is
        // cheaper than pulling them from under LoadLibraryW.
        return stop(InjectResult::StillLoading, "LoadLibraryW has not returned after 15 s");
    }

    DWORD remoteModule = 0;
    GetExitCodeThread(thread.handle, &remoteModule);
    VirtualFreeEx(process.handle, remote, 0, MEM_RELEASE);

    // A thread's exit code only holds the low half of the module's address, which can
    // be zero for a module that did load.
    if (remoteModule == 0 && !isModuleLoaded(pid, name)) {
        return stop(isRunning(pid) ? InjectResult::Refused : InjectResult::ProcessGone,
                    "LoadLibraryW returned NULL inside the game process");
    }

    Log::info(kLog, "injected {} into pid {}", name, pid);
    return InjectResult::Done;
}

uint32_t Process::waitForProcess(std::string_view executableName, int timeoutMs, uint32_t ignorePid) {
    const auto deadline = std::chrono::steady_clock::now() + std::chrono::milliseconds(timeoutMs);

    while (std::chrono::steady_clock::now() < deadline) {
        for (const auto& process : findByName(executableName)) {
            if (process.pid != ignorePid) return process.pid;
        }
        std::this_thread::sleep_for(std::chrono::milliseconds(150));
    }

    return 0;
}

}
