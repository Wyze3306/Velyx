#pragma once

#include <cstdint>

// Layout of client-core/src/chat.rs. Strings going in are borrowed for the call.
namespace velyx::chat {

// Each string is released with feature::take. The line carries the highlight.
struct Mention {
    char* line;
    char* speaker;
    char* body;
};

struct Stamp { std::uint16_t year, month, day, hour, minute, second; };
static_assert(sizeof(Mention) == 24 && sizeof(Stamp) == 12);

struct Log;

extern "C" {
// Own names and words are separated by commas. Lines said under one of the own names
// never match. A zero colour asks for no highlight.
bool velyx_chat_mention(const char* sender, const char* message, const char* own,
                        const char* words, bool announcements, char colour, Mention* out);

Log* velyx_chat_log_open(const char* folder);
void velyx_chat_log_close(Log*);
void velyx_chat_log_line(Log*, Stamp at, const char* sender, const char* message);
// False when the lines could not be written: they stay in memory for the next time.
bool velyx_chat_log_flush(Log*, std::uint32_t keepDays);
}

}
