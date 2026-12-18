#include "Updates.hpp"
#include "FeatureCore.hpp"

#include <windows.h>
#include <shellapi.h>
#include <winhttp.h>

#include <array>
#include <mutex>
#include <thread>


#include <json/json.hpp>
#include <velyx/Version.hpp>

#include "core/Log.hpp"
#include "core/Strings.hpp"

namespace velyx::updates {
namespace {

constexpr const char* kLog = "Updates";
constexpr const wchar_t* kHost = L"api.github.com";
constexpr const wchar_t* kPath = L"/repos/Wyze3306/Velyx/releases?per_page=20";
constexpr const char* kReleasesPage = "https://github.com/Wyze3306/Velyx/releases";

std::mutex g_mutex;
std::shared_ptr<const Status> g_status = std::make_shared<Status>();
std::mutex g_workerMutex;
std::jthread g_worker;

void setStatus(Status value) {
    const std::lock_guard lock(g_mutex);
    g_status = std::make_shared<const Status>(std::move(value));
}

std::string fetch(std::string* error) {
    HINTERNET session = WinHttpOpen(L"Velyx", WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                                    WINHTTP_NO_PROXY_NAME, WINHTTP_NO_PROXY_BYPASS, 0);
    if (!session) {
        if (error) *error = "WinHttpOpen failed";
        return {};
    }

    WinHttpSetTimeouts(session, 4000, 4000, 5000, 5000);
    HINTERNET connection = WinHttpConnect(session, kHost, INTERNET_DEFAULT_HTTPS_PORT, 0);
    if (!connection) {
        WinHttpCloseHandle(session);
        if (error) *error = "WinHttpConnect failed";
        return {};
    }

    HINTERNET request = WinHttpOpenRequest(connection, L"GET", kPath, nullptr,
                                           WINHTTP_NO_REFERER, WINHTTP_DEFAULT_ACCEPT_TYPES,
                                           WINHTTP_FLAG_SECURE);
    if (!request) {
        WinHttpCloseHandle(connection);
        WinHttpCloseHandle(session);
        if (error) *error = "WinHttpOpenRequest failed";
        return {};
    }

    const std::wstring headers = L"Accept: application/vnd.github+json\r\n"
                                 L"User-Agent: Velyx\r\n";

    std::string body;
    if (WinHttpSendRequest(request, headers.c_str(), static_cast<DWORD>(headers.size()),
                           WINHTTP_NO_REQUEST_DATA, 0, 0, 0) &&
        WinHttpReceiveResponse(request, nullptr)) {
        DWORD status = 0;
        DWORD size = sizeof(status);
        if (!WinHttpQueryHeaders(request, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                                 WINHTTP_HEADER_NAME_BY_INDEX, &status, &size,
                                 WINHTTP_NO_HEADER_INDEX) || status != 200) {
            if (error) *error = std::format("GitHub HTTP {}", status);
        } else {
            std::array<char, 16384> chunk;
            for (;;) {
                DWORD read = 0;
                if (!WinHttpReadData(request, chunk.data(), static_cast<DWORD>(chunk.size()), &read)
                    || body.size() + read > 4 * 1024 * 1024) {
                    if (error) *error = "incomplete or oversized response";
                    body.clear();
                    break;
                }
                if (!read) break;
                body.append(chunk.data(), read);
            }
        }
    } else if (error) {
        *error = std::format("request failed ({})", GetLastError());
    }

    WinHttpCloseHandle(request);
    WinHttpCloseHandle(connection);
    WinHttpCloseHandle(session);

    return body;
}

} // namespace

int compareVersions(const std::string& left, const std::string& right) {
    return feature::velyx_compare_versions(left.c_str(), right.c_str());
}

void check(const std::string& channel) {
    const std::lock_guard worker(g_workerMutex);
    {
        const std::lock_guard lock(g_mutex);
        if (g_status->checking) return;
        auto initial = std::make_shared<Status>();
        initial->checking = true;
        g_status = std::move(initial);
    }
    if (g_worker.joinable()) g_worker.join();
    g_worker = std::jthread([channel] {
        Status result;
        result.checked = true;
        const auto body = fetch(&result.error);
        if (result.error.empty()) {
            const auto response = feature::take(feature::velyx_select_release(
                body.data(), body.size(), channel.c_str(), version::kString));
            const auto selected = nlohmann::json::parse(response, nullptr, false);
            if (!selected.is_object()) {
                result.error = "No valid release found";
            } else {
                result.latest = {selected.value("tag", ""), selected.value("name", ""),
                    selected.value("notes", ""), selected.value("url", ""),
                    selected.value("publishedAt", ""), selected.value("prerelease", false)};
                result.updateAvailable = selected.value("available", false);
            }
        }
        if (!result.error.empty()) Log::warn(kLog, "update check failed: {}", result.error);
        setStatus(std::move(result));
    });
}

void shutdown() {
    const std::lock_guard worker(g_workerMutex);
    if (g_worker.joinable()) g_worker.join();
}

const Status& status() {
    // The renderer retains a stable immutable result if the worker completes
    // halfway through drawing the update banner.
    static thread_local std::shared_ptr<const Status> snapshot;
    const std::lock_guard lock(g_mutex);
    snapshot = g_status;
    return *snapshot;
}

bool openReleasePage() {
    std::string target;
    {
        const std::lock_guard lock(g_mutex);
        target = g_status->latest.url.empty() ? kReleasesPage : g_status->latest.url;
    }

    return reinterpret_cast<INT_PTR>(ShellExecuteW(nullptr, L"open",
                                                   strings::toUtf16(target).c_str(), nullptr,
                                                   nullptr, SW_SHOWNORMAL)) > 32;
}

} // namespace velyx::updates
