QT += widgets webenginewidgets
CONFIG += c++17 console
CONFIG -= app_bundle
TARGET = monitter-native-browser
SOURCES += browser.cpp
HEADERS += bitwarden.h
SOURCES += bitwarden.cpp

# Only this helper needs the additional Chromium extension APIs. Keep using
# distro Qt elsewhere, including when building without Omaweb installed.
exists(/usr/lib/omaweb/lib/libQt6WebEngineCore.so.6):!contains(CONFIG, stock_webengine) {
    QMAKE_RPATHDIR += /usr/lib/omaweb/lib
    LIBS += -ldl
    DEFINES += MONITTER_OMAWEB
}
