find_program(CARGO cargo REQUIRED)
if (MSVC)
    set(VELYX_TARGET x86_64-pc-windows-msvc)
    set(VELYX_RUST_FLAGS "-Ctarget-feature=+crt-static")
    set(VELYX_RUST_CORE velyx_client_core.lib)
else ()
    set(VELYX_TARGET x86_64-pc-windows-gnu)
    set(VELYX_RUST_FLAGS "")
    set(VELYX_RUST_CORE libvelyx_client_core.a)
endif ()
set(VELYX_CARGO_DIR "${CMAKE_SOURCE_DIR}/target" CACHE PATH "Cargo build cache")
set(VELYX_RUST_OUT "${VELYX_CARGO_DIR}/${VELYX_TARGET}/release")
set(VELYX_CARGO_ARGS --locked --target ${VELYX_TARGET} --target-dir "${VELYX_CARGO_DIR}" --release)
set(VELYX_CARGO_ENV "${CMAKE_COMMAND}" -E env "CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS=${VELYX_RUST_FLAGS}")
if (MINGW)
    list(APPEND VELYX_CARGO_ENV
        "CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=${CMAKE_C_COMPILER}"
        "CC_x86_64_pc_windows_gnu=${CMAKE_C_COMPILER}")
endif ()
if (VELYX_BUILD_DLL)
    add_custom_target(velyx_rust ALL
        COMMAND ${VELYX_CARGO_ENV} "${CARGO}" build ${VELYX_CARGO_ARGS} -p velyx-client-core
        WORKING_DIRECTORY "${CMAKE_SOURCE_DIR}"
        BYPRODUCTS "${VELYX_RUST_OUT}/${VELYX_RUST_CORE}"
        VERBATIM)
    add_library(velyx_client_core STATIC IMPORTED GLOBAL)
    set_target_properties(velyx_client_core PROPERTIES IMPORTED_LOCATION "${VELYX_RUST_OUT}/${VELYX_RUST_CORE}")
    add_dependencies(velyx_client_core velyx_rust)
    target_link_libraries(velyx_client_core INTERFACE
        kernel32 ntdll userenv ws2_32 dbghelp synchronization bcrypt advapi32)
endif ()
