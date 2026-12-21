# velyx-gdk.exe installs a Minecraft GDK package for the launcher: the Microsoft account
# sign-in, the Store licence and the decryption of the .msixvc. It is Go rather than C++
# because that code is LeviLauncher's (see NOTICE.md), and it runs as a program of its
# own that the launcher starts, so nothing of it is linked into Velyx.
find_program(VELYX_GO go REQUIRED)

file(GLOB_RECURSE VELYX_GDK_SOURCES CONFIGURE_DEPENDS "${CMAKE_CURRENT_SOURCE_DIR}/*.go")

# One fixed place whatever the generator, since the launcher embeds it from here.
set(VELYX_GDK_EXE "${CMAKE_BINARY_DIR}/bin/velyx-gdk.exe" CACHE INTERNAL "")

add_custom_command(OUTPUT "${VELYX_GDK_EXE}"
        COMMAND "${CMAKE_COMMAND}" -E env GOOS=windows GOARCH=amd64 CGO_ENABLED=0
                "${VELYX_GO}" build -trimpath -ldflags "-s -w" -o "${VELYX_GDK_EXE}" .
        WORKING_DIRECTORY "${CMAKE_CURRENT_SOURCE_DIR}"
        DEPENDS ${VELYX_GDK_SOURCES} "${CMAKE_CURRENT_SOURCE_DIR}/go.mod"
                "${CMAKE_CURRENT_SOURCE_DIR}/go.sum"
        COMMENT "Building velyx-gdk.exe"
        VERBATIM)

add_custom_target(velyx_gdk ALL DEPENDS "${VELYX_GDK_EXE}")
set_target_properties(velyx_gdk PROPERTIES FOLDER velyx)
