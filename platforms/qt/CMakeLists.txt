cmake_minimum_required(VERSION 3.21)
project(byo-qt LANGUAGES C CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)
set(CMAKE_AUTOMOC ON)
if(NOT CMAKE_BUILD_TYPE AND NOT CMAKE_CONFIGURATION_TYPES)
    set(CMAKE_BUILD_TYPE Release)
endif()

get_filename_component(BYO_ROOT "${CMAKE_CURRENT_SOURCE_DIR}/../.." ABSOLUTE)
set(BYO_ENGINE_LIBRARY "${BYO_ROOT}/target/release/libbyo_engine.a" CACHE FILEPATH
    "What `cargo build --release -p byo-engine` has made")

find_package(Qt6 6.4 REQUIRED COMPONENTS Widgets)
find_package(Freetype REQUIRED)
find_package(Threads REQUIRED)
find_package(PkgConfig REQUIRED)

add_executable(byo-qt
    src/access.cpp
    src/appearance.cpp
    src/cursor.cpp
    src/dialogs.cpp
    src/pickers.cpp
    src/drawing.cpp
    src/engine.cpp
    src/glyphs.cpp
    src/host.cpp
    src/keys.cpp
    src/lines.cpp
    src/main.cpp
    src/menus.cpp
    src/pictures.cpp
    src/scene.cpp
    src/shadows.cpp
    src/tree.cpp
    src/window.cpp
    src/widgets/button.cpp
    src/widgets/checkbox.cpp
    src/widgets/dial.cpp
    src/widgets/frame.cpp
    src/widgets/options.cpp
    src/widgets/progress.cpp
    src/widgets/scrollbar.cpp
    src/widgets/select.cpp
    src/widgets/slider.cpp
    src/widgets/source.cpp
    src/widgets/stepper.cpp
    src/widgets/toolbar.cpp
    src/widgets/widget.cpp
)
target_compile_options(byo-qt PRIVATE -Wall -Wextra)
target_include_directories(byo-qt PRIVATE src "${BYO_ROOT}/platforms/engine-c")

# Linked again if the library has changed
set_target_properties(byo-qt PROPERTIES LINK_DEPENDS "${BYO_ENGINE_LIBRARY}")
target_link_libraries(byo-qt PRIVATE "${BYO_ENGINE_LIBRARY}" Qt6::Widgets Freetype::Freetype Threads::Threads
    ${CMAKE_DL_LIBS} m)

pkg_check_modules(XKBCOMMON REQUIRED IMPORTED_TARGET xkbcommon)
target_link_libraries(byo-qt PRIVATE PkgConfig::XKBCOMMON)
# A static library doesn't say what it needs itself. Those that it doesn't use are left out.
target_link_options(byo-qt PRIVATE -Wl,--as-needed)
foreach(library alsa libudev fontconfig wayland-client)
    string(MAKE_C_IDENTIFIER "BYO_${library}" name)
    pkg_check_modules(${name} IMPORTED_TARGET ${library})
    if(${name}_FOUND)
        target_link_libraries(byo-qt PRIVATE PkgConfig::${name})
    endif()
endforeach()

install(TARGETS byo-qt RUNTIME DESTINATION bin)
