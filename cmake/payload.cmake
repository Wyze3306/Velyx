# The compatibility data pinned from an earlier release. Resolved once, for the DLL
# and for the launcher that ships it.
option(VELYX_PACK_126 "Bundle the pinned compatibility data from v0.0.1" OFF)
set(VELYX_COMPAT_FILE "")
if (VELYX_PACK_126)
    set(VELYX_COMPAT_FILE "${CMAKE_BINARY_DIR}/compat/1.26.json")
    file(DOWNLOAD
        "https://github.com/Wyze3306/Velyx/releases/download/v0.0.1/1.26.json"
        "${VELYX_COMPAT_FILE}"
        EXPECTED_HASH SHA256=0bbf37ce1167564bbeab1f54b03f9eacd247b7ab9c6c435fc61975bb3925bbbd
        TLS_VERIFY ON TIMEOUT 30)
endif ()

# Writes the resource script that puts assets/ inside a binary, with the manifest
# src/core/Resources.cpp reads to unpack it. Sets <out> to the script.
function(velyx_payload out)
    file(GLOB files CONFIGURE_DEPENDS RELATIVE "${CMAKE_SOURCE_DIR}/assets"
            "${CMAKE_SOURCE_DIR}/assets/icon.png"
            "${CMAKE_SOURCE_DIR}/assets/fonts/*"
            "${CMAKE_SOURCE_DIR}/assets/lang/*"
            "${CMAKE_SOURCE_DIR}/assets/signatures/*")
    set(script "")
    set(manifest "")
    set(inputs "")
    set(index 0)
    macro(velyx_payload_entry source name)
        string(APPEND script "FILE_${index} VELYXFILE \"${source}\"\n")
        string(APPEND manifest "FILE_${index}=${name}\n")
        list(APPEND inputs "${source}")
        math(EXPR index "${index} + 1")
    endmacro()
    foreach (file IN LISTS files)
        velyx_payload_entry("${CMAKE_SOURCE_DIR}/assets/${file}" "${file}")
    endforeach ()
    if (VELYX_COMPAT_FILE)
        velyx_payload_entry("${VELYX_COMPAT_FILE}" "compat/1.26.json")
    endif ()

    set(map "${CMAKE_CURRENT_BINARY_DIR}/payload.map")
    set(rc "${CMAKE_CURRENT_BINARY_DIR}/payload.rc")
    file(CONFIGURE OUTPUT "${map}" CONTENT "${manifest}" @ONLY NEWLINE_STYLE UNIX)
    file(CONFIGURE OUTPUT "${rc}" CONTENT "${script}VELYX_MANIFEST VELYXMAP \"${map}\"\n" @ONLY)
    set_source_files_properties("${rc}" PROPERTIES OBJECT_DEPENDS "${inputs};${map}")
    set(${out} "${rc}" PARENT_SCOPE)
endfunction()
