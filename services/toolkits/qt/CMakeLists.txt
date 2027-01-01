# The style and the platform theme for Qt 5 and 6. See ../TOOLKITS.md.
#
#   cmake -B build -DQT=6 && cmake --build build && cmake --install build
cmake_minimum_required(VERSION 3.16)
project(byo-qt C CXX)

set(QT 6 CACHE STRING "Which Qt: 5 or 6")
set(CMAKE_AUTOMOC ON)
set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
if(NOT CMAKE_BUILD_TYPE)
  set(CMAKE_BUILD_TYPE Release)
endif()

find_package(Qt${QT} REQUIRED COMPONENTS Core Gui Widgets DBus)
find_package(Qt${QT}Gui REQUIRED)
# Newer ones have what is private in a package of its own.
find_package(Qt${QT}GuiPrivate QUIET)

add_library(byostyle MODULE style.cpp style.h look.cpp look.h style.json)
target_link_libraries(byostyle PRIVATE Qt${QT}::Widgets)

add_library(byotheme MODULE theme.cpp files.cpp files.h shell.cpp shell.h look.cpp look.h theme.json)
target_link_libraries(byotheme PRIVATE Qt${QT}::Widgets Qt${QT}::DBus Qt${QT}::GuiPrivate)
if(QT EQUAL 5)
  find_package(Qt5ThemeSupport REQUIRED)
  target_link_libraries(byotheme PRIVATE Qt5::ThemeSupportPrivate)
endif()
# So that dialogs belong to their windows on Wayland, too
find_package(PkgConfig)
if(PkgConfig_FOUND)
  pkg_check_modules(WAYLAND IMPORTED_TARGET wayland-client)
  pkg_get_variable(PROTOCOLS wayland-protocols pkgdatadir)
  find_program(SCANNER wayland-scanner)
endif()
if(WAYLAND_FOUND AND PROTOCOLS AND SCANNER)
  foreach(xml
      ${CMAKE_CURRENT_SOURCE_DIR}/../../wayland/protocols/gtk-shell.xml
      ${PROTOCOLS}/unstable/xdg-foreign/xdg-foreign-unstable-v2.xml)
    get_filename_component(name ${xml} NAME_WE)
    set(code ${CMAKE_CURRENT_BINARY_DIR}/${name}-protocol.c)
    set(header ${CMAKE_CURRENT_BINARY_DIR}/${name}-client-protocol.h)
    add_custom_command(OUTPUT ${code} ${header} DEPENDS ${xml}
      COMMAND ${SCANNER} private-code ${xml} ${code}
      COMMAND ${SCANNER} client-header ${xml} ${header})
    target_sources(byotheme PRIVATE ${code} ${header})
  endforeach()
  target_include_directories(byotheme PRIVATE ${CMAKE_CURRENT_BINARY_DIR})
  target_compile_definitions(byotheme PRIVATE BYO_WAYLAND)
  target_link_libraries(byotheme PRIVATE PkgConfig::WAYLAND)
endif()
set_target_properties(byostyle byotheme PROPERTIES PREFIX "lib" CXX_VISIBILITY_PRESET hidden)

if(QT EQUAL 5)
  get_target_property(qmake Qt5::qmake IMPORTED_LOCATION)
  execute_process(COMMAND ${qmake} -query QT_INSTALL_PLUGINS
    OUTPUT_VARIABLE plugins OUTPUT_STRIP_TRAILING_WHITESPACE)
else()
  set(plugins ${QT6_INSTALL_PREFIX}/${QT6_INSTALL_PLUGINS})
endif()
set(PLUGINS ${plugins} CACHE PATH "Where Qt has its plugins")
install(TARGETS byostyle DESTINATION ${PLUGINS}/styles)
install(TARGETS byotheme DESTINATION ${PLUGINS}/platformthemes)
