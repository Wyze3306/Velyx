file(GLOB_RECURSE VELYX_DLL_SOURCES CONFIGURE_DEPENDS
        "${CMAKE_CURRENT_SOURCE_DIR}/*.cpp")
file(GLOB_RECURSE VELYX_DLL_HEADERS CONFIGURE_DEPENDS
        "${CMAKE_CURRENT_SOURCE_DIR}/*.hpp")

set(VELYX_ICON_FILE "${CMAKE_SOURCE_DIR}/assets/velyx.ico")
configure_file("${CMAKE_SOURCE_DIR}/cmake/icon.rc.in"
        "${CMAKE_CURRENT_BINARY_DIR}/velyx_icon.rc" @ONLY)

# Fonts, translations and compatibility data travel inside the DLL: whatever injects
# it, one file is enough.
velyx_payload(VELYX_PAYLOAD_RC)
add_library(Velyx SHARED ${VELYX_DLL_SOURCES} ${VELYX_DLL_HEADERS}
        "${CMAKE_CURRENT_BINARY_DIR}/velyx_icon.rc" "${VELYX_PAYLOAD_RC}")

set_source_files_properties("${CMAKE_CURRENT_BINARY_DIR}/velyx_icon.rc" PROPERTIES
        OBJECT_DEPENDS "${VELYX_ICON_FILE}")

set_target_properties(Velyx PROPERTIES
        OUTPUT_NAME "Velyx"
        PREFIX ""
        FOLDER velyx)

target_link_libraries(Velyx PRIVATE
        velyx_flags
        velyx_core
        minhook
        nlohmann_json
        d3d11
        d3d12
        dxgi
        dxguid
        d2d1
        dwrite
        windowscodecs
        version
        winhttp
        winmm
        ws2_32
        shlwapi
        ole32
        oleaut32
        uuid)

# Chargee dans un processus AppContainer : rien ne doit etre resolu depuis le dossier du jeu.
if (NOT MSVC)
    target_link_options(Velyx PRIVATE -static -static-libgcc -static-libstdc++
            -Wl,--exclude-all-symbols)
endif ()

target_link_libraries(Velyx PRIVATE velyx_client_core)

option(VELYX_TESTS "Build standalone module tests without starting Minecraft" OFF)
if (VELYX_TESTS)
    foreach (test IN ITEMS modules lut_warp)
        add_executable(velyx_${test}_test
            "${CMAKE_SOURCE_DIR}/tests/${test}.cpp" $<TARGET_OBJECTS:Velyx>)
        target_link_libraries(velyx_${test}_test PRIVATE $<TARGET_PROPERTY:Velyx,LINK_LIBRARIES>)
        if (NOT MSVC)
            target_link_options(velyx_${test}_test PRIVATE -static)
        endif ()
    endforeach ()

    # A window that draws like the game, for the injector to work on.
    add_executable(velyx_injection_target WIN32 "${CMAKE_SOURCE_DIR}/tests/injection_target.cpp")
    target_link_libraries(velyx_injection_target PRIVATE d3d11 dxgi)
    if (NOT MSVC)
        target_link_options(velyx_injection_target PRIVATE -static)
    endif ()
endif ()
