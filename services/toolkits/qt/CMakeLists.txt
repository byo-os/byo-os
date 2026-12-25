# The style and the platform theme for Qt 5 and 6. See ../TOOLKITS.md.
#
#   cmake -B build -DQT=6 && cmake --build build && cmake --install build
cmake_minimum_required(VERSION 3.16)
project(byo-qt CXX)

set(QT 6 CACHE STRING "Which Qt: 5 or 6")
set(CMAKE_AUTOMOC ON)
set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
if(NOT CMAKE_BUILD_TYPE)
  set(CMAKE_BUILD_TYPE Release)
endif()

find_package(Qt${QT} REQUIRED COMPONENTS Core Gui Widgets DBus)
find_package(Qt${QT}Gui REQUIRED)

add_library(byostyle MODULE style.cpp style.h look.cpp look.h style.json)
target_link_libraries(byostyle PRIVATE Qt${QT}::Widgets)

add_library(byotheme MODULE theme.cpp look.cpp look.h theme.json)
target_link_libraries(byotheme PRIVATE Qt${QT}::Widgets Qt${QT}::DBus Qt${QT}::GuiPrivate)
if(QT EQUAL 5)
  find_package(Qt5ThemeSupport REQUIRED)
  target_link_libraries(byotheme PRIVATE Qt5::ThemeSupportPrivate)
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
