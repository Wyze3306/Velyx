if (NOT VELYX_BUILD_DLL)
    message(FATAL_ERROR "The single-file launcher requires VELYX_BUILD_DLL=ON")
endif ()

add_library(velyx_bridge STATIC bridge.cpp)
target_link_libraries(velyx_bridge PRIVATE velyx_core velyx_flags)

set(VELYX_ICON_FILE "${CMAKE_SOURCE_DIR}/assets/velyx.ico")
configure_file("${CMAKE_SOURCE_DIR}/cmake/icon.rc.in"
        "${CMAKE_CURRENT_BINARY_DIR}/velyx_icon.rc" @ONLY)
add_library(velyx_launcher_icon OBJECT "${CMAKE_CURRENT_BINARY_DIR}/velyx_icon.rc")
set_source_files_properties("${CMAKE_CURRENT_BINARY_DIR}/velyx_icon.rc" PROPERTIES
        OBJECT_DEPENDS "${VELYX_ICON_FILE}")

# Cargo owns the final link and embeds the DLL made for this configuration, with the
# program that installs downloaded versions of the game.
add_custom_target(VelyxLauncher ALL
    COMMAND ${VELYX_CARGO_ENV}
        "VELYX_COMPAT=${VELYX_COMPAT_FILE}"
        "VELYX_BRIDGE=$<TARGET_FILE:velyx_bridge>"
        "VELYX_CORE=$<TARGET_FILE:velyx_core>"
        "VELYX_DLL=$<TARGET_FILE:Velyx>"
        "VELYX_GDK=${VELYX_GDK_EXE}"
        "VELYX_ICON=$<TARGET_OBJECTS:velyx_launcher_icon>"
        "${CARGO}" build ${VELYX_CARGO_ARGS} -p velyx-launcher
    COMMAND "${CMAKE_COMMAND}" -E copy_if_different
        "${VELYX_RUST_OUT}/velyx-launcher.exe" "$<TARGET_FILE_DIR:Velyx>/Velyx.exe"
    DEPENDS Velyx velyx_bridge velyx_gdk velyx_launcher_icon
    WORKING_DIRECTORY "${CMAKE_SOURCE_DIR}"
    VERBATIM)
