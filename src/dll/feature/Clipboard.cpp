#include "Clipboard.hpp"
#include "FeatureCore.hpp"

namespace velyx::clipboard {

bool copy(std::string_view text) {
    return feature::velyx_clipboard_copy(text.data(), text.size());
}

std::string read() {
    return feature::take(feature::velyx_clipboard_read());
}

} // namespace velyx::clipboard
