#pragma once

#include <initializer_list>
#include <string>
#include <string_view>

#include "core/Lang.hpp"

namespace velyx {

// A sentence with blanks, translated before they are filled in: another language may
// need its words in another order around the same values.
inline std::string phrase(std::string_view english,
                          std::initializer_list<std::string_view> values = {}) {
    std::string result{tr(english)};
    size_t from = 0;
    for (const std::string_view value : values) {
        const auto blank = result.find("{}", from);
        if (blank == std::string::npos) break;
        result.replace(blank, 2, value);
        from = blank + value.size();
    }
    return result;
}

}
