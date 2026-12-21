# One small window that puts Velyx.dll into a running game. It shares the launcher's
# native side and its look, and carries no copy of the DLL.
add_custom_target(VelyxInjector ALL
    COMMAND ${VELYX_CARGO_ENV}
        "VELYX_BRIDGE=$<TARGET_FILE:velyx_bridge>"
        "VELYX_CORE=$<TARGET_FILE:velyx_core>"
        "VELYX_ICON=$<TARGET_OBJECTS:velyx_launcher_icon>"
        "${CARGO}" build ${VELYX_CARGO_ARGS} -p velyx-injector
    COMMAND "${CMAKE_COMMAND}" -E copy_if_different
        "${VELYX_RUST_OUT}/velyx-injector.exe" "$<TARGET_FILE_DIR:Velyx>/Velyx-Injector.exe"
    DEPENDS velyx_bridge velyx_launcher_icon
    WORKING_DIRECTORY "${CMAKE_SOURCE_DIR}"
    VERBATIM)
