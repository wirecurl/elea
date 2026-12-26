# SPDX-License-Identifier: GPL-3.0-only
cmake_minimum_required(VERSION 3.24)
project(elea VERSION 0.1.0 LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

find_package(Qt6 6.12 REQUIRED COMPONENTS DBus Location Multimedia Network OpenGL Positioning Quick QuickControls2 ShaderTools Test)
find_package(Qt6 6.12 QUIET COMPONENTS LinguistTools)
find_package(ICU REQUIRED COMPONENTS i18n uc)
qt_standard_project_setup(REQUIRES 6.12 I18N_SOURCE_LANGUAGE en I18N_TRANSLATED_LANGUAGES de)

include(FetchContent)
FetchContent_Declare(Corrosion
    GIT_REPOSITORY https://github.com/corrosion-rs/corrosion.git
    GIT_TAG v0.6.1
)
FetchContent_MakeAvailable(Corrosion)

set(WORKSPACE_DIR ${CMAKE_CURRENT_SOURCE_DIR}/../..)
corrosion_import_crate(MANIFEST_PATH ${WORKSPACE_DIR}/Cargo.toml CRATES elea-bridge)
set(CXXBRIDGE_DIR ${CMAKE_BINARY_DIR}/cxxbridge)
# AWS_LC_SYS_USE_SYSTEM: aws-lc-sys would link an AWS-LC it finds installed, which only cargo knows
# to link; built from source, it ends up inside the bridge library.
corrosion_set_env_vars(elea_bridge ELEA_CXXBRIDGE_DIR=${CXXBRIDGE_DIR} AWS_LC_SYS_USE_SYSTEM=0)
target_include_directories(elea_bridge INTERFACE ${CXXBRIDGE_DIR} ${WORKSPACE_DIR}/crates/bridge/include)
# Ninja would not see that cargo writes them and compile what includes them only in the build after.
add_custom_command(TARGET cargo-build_elea_bridge POST_BUILD
    COMMAND ${CMAKE_COMMAND} -E true
    BYPRODUCTS ${CXXBRIDGE_DIR}/elea-bridge/src/lib.rs.h ${CXXBRIDGE_DIR}/rust/cxx.h
    VERBATIM
)

# Everything but main(), so the tests can link it. Its sources include headers that cargo generates.
qt_add_library(eleaui STATIC)
set_source_files_properties(qml/Theme.qml PROPERTIES QT_QML_SINGLETON_TYPE TRUE)
qt_add_qml_module(eleaui
    URI Elea
    OUTPUT_DIRECTORY ${CMAKE_BINARY_DIR}/qml/Elea
    DEPENDENCIES QtPositioning
    SOURCES
        src/albumlinks.cpp src/albumlinks.h
        src/albummembers.cpp src/albummembers.h
        src/librarycall.h
        src/smartalbumform.cpp src/smartalbumform.h
        src/alerts.cpp src/alerts.h
        src/assetinfo.cpp src/assetinfo.h
        src/assets.cpp src/assets.h
        src/capturetimes.cpp src/capturetimes.h
        src/codetext.cpp src/codetext.h
        src/collections.cpp src/collections.h
        src/contentsearch.cpp src/contentsearch.h
        src/corrections.cpp src/corrections.h
        src/countries.cpp src/countries.h
        src/darkroom.cpp src/darkroom.h
        src/datetexts.cpp src/datetexts.h
        src/editcontrols.cpp src/editcontrols.h
        src/edithistory.cpp src/edithistory.h
        src/editlooks.cpp src/editlooks.h
        src/exporter.cpp src/exporter.h
        src/faceframes.cpp src/faceframes.h
        src/foundnotes.cpp src/foundnotes.h
        src/grainlayer.cpp src/grainlayer.h
        src/household.cpp src/household.h
        src/imageprovider.cpp src/imageprovider.h
        src/lookrun.cpp src/lookrun.h
        src/mapflight.cpp src/mapflight.h
        src/memorydays.cpp src/memorydays.h
        src/mousebackbutton.cpp src/mousebackbutton.h
        src/people.cpp src/people.h
        src/photoeditor.cpp src/photoeditor.h
        src/photolibrary.cpp src/photolibrary.h
        src/photopreview.cpp src/photopreview.h
        src/vignettelayer.cpp src/vignettelayer.h
        src/phototext.cpp src/phototext.h
        src/placeclusters.cpp src/placeclusters.h
        src/placesearch.cpp src/placesearch.h
        src/recognition.cpp src/recognition.h
        src/scrollmotion.cpp src/scrollmotion.h
        src/screenawake.cpp src/screenawake.h
        src/selection.cpp src/selection.h
        src/slideshow.cpp src/slideshow.h
        src/smoothscroll.cpp src/smoothscroll.h
        src/stackassets.cpp src/stackassets.h
        src/suggestions.cpp src/suggestions.h
        src/thumbnailloader.cpp src/thumbnailloader.h
        src/stylepicture.cpp src/stylepicture.h
        src/tilemarks.cpp src/tilemarks.h
        src/timelineitem.cpp src/timelineitem.h
        src/typeface.cpp src/typeface.h
    QML_FILES
        qml/Main.qml
        qml/Shell.qml
        qml/LibraryPage.qml
        qml/TimelinePage.qml
        qml/CollectionPage.qml
        qml/Card.qml
        qml/AlbumsPage.qml
        qml/CollectionsPage.qml
        qml/CardSection.qml
        qml/PeoplePage.qml
        qml/PlacesPage.qml
        qml/PlaceNamesCredit.qml
        qml/PlacesMap.qml
        qml/TileMap.qml
        qml/MapCredit.qml
        qml/PinButton.qml
        qml/PinMap.qml
        qml/PinMenuItem.qml
        qml/RoundedImage.qml
        qml/MemoriesPage.qml
        qml/PeriodsView.qml
        qml/SearchPage.qml
        qml/Slide.qml
        qml/SlideshowView.qml
        qml/StackStrip.qml
        qml/Viewer.qml
        qml/InfoPanel.qml
        qml/Face.qml
        qml/FaceButton.qml
        qml/FaceEditor.qml
        qml/FaceFrame.qml
        qml/FaceLayer.qml
        qml/FaceMenu.qml
        qml/FaceTags.qml
        qml/TextLayer.qml
        qml/CodeDialog.qml
        qml/ContentActions.qml
        qml/ContentsDialog.qml
        qml/CorrectionActions.qml
        qml/CaptureTimeDialog.qml
        qml/LocationDialog.qml
        qml/BeforeAfter.qml
        qml/Peek.qml
        qml/PeekButton.qml
        qml/OriginalPicture.qml
        qml/PictureNote.qml
        qml/EditBadge.qml
        qml/PhotoEditorView.qml
        qml/CropFrame.qml
        qml/CropControls.qml
        qml/LightControls.qml
        qml/ColourControls.qml
        qml/DetailControls.qml
        qml/LookControls.qml
        qml/LookActions.qml
        qml/LookDialog.qml
        qml/ControlsPage.qml
        qml/DialogScroll.qml
        qml/EditedPhoto.qml
        qml/HistoryPanel.qml
        qml/SavePresetDialog.qml
        qml/AmountField.qml
        qml/AmountSlider.qml
        qml/ToneCurve.qml
        qml/Histogram.qml
        qml/EditSection.qml
        qml/Choice.qml
        qml/TurnMenu.qml
        qml/PersonActions.qml
        qml/PersonDelegate.qml
        qml/PersonDialog.qml
        qml/SamePersonDialog.qml
        qml/CoverDialog.qml
        qml/CriteriaChoicesDialog.qml
        qml/CriteriaFields.qml
        qml/CriteriaMatches.qml
        qml/PersonMenu.qml
        qml/ReviewPage.qml
        qml/VideoControls.qml
        qml/Scrubber.qml
        qml/Frost.qml
        qml/HeaderGlass.qml
        qml/PageTitle.qml
        qml/PageScrollBar.qml
        qml/IconButton.qml
        qml/MainButton.qml
        qml/LeadingText.qml
        qml/AlbumActions.qml
        qml/AlbumActionsMenu.qml
        qml/AlbumLinksDialog.qml
        qml/AlbumMembersDialog.qml
        qml/AlbumMenu.qml
        qml/AlbumOrderButton.qml
        qml/LinkAddressDialog.qml
        qml/NewLinkDialog.qml
        qml/Paragraph.qml
        qml/ShareAlbumDialog.qml
        qml/SmartAlbumDialog.qml
        qml/SmartSharingNote.qml
        qml/AppMenu.qml
        qml/AppMenuItem.qml
        qml/AppMenuSeparator.qml
        qml/AppSettings.qml
        qml/AppProgressBar.qml
        qml/AppSlider.qml
        qml/AppBusyIndicator.qml
        qml/AppComboBox.qml
        qml/AppRadioButton.qml
        qml/AppSpinBox.qml
        qml/AppSwitch.qml
        qml/AppTextField.qml
        qml/ChoiceRow.qml
        qml/FieldGround.qml
        qml/RadioMark.qml
        qml/RaisedPanel.qml
        qml/TextMenu.qml
        qml/Avatar.qml
        qml/SignInView.qml
        qml/Theme.qml
        qml/MonthHeading.qml
        qml/MoveMenu.qml
        qml/ColourActions.qml
        qml/ColourMenu.qml
        qml/HouseholdPage.qml
        qml/NameDialog.qml
        qml/InviteDialog.qml
        qml/UserList.qml
        qml/LeaveDialog.qml
        qml/RuleDialog.qml
        qml/DayField.qml
        qml/DayPicker.qml
        qml/Initials.qml
        qml/AppDialog.qml
        qml/AccountButton.qml
        qml/ConfirmDialog.qml
        qml/SegmentedControl.qml
        qml/SignOutDialog.qml
        qml/TrashDialog.qml
        qml/LibraryFilterButton.qml
        qml/NoteCard.qml
        qml/NoticesButton.qml
    RESOURCES
        icons/album.svg icons/archive.svg icons/back.svg icons/clock.svg icons/heart.svg icons/info.svg icons/link.svg icons/map.svg
        icons/minus.svg icons/next.svg icons/pause.svg icons/people.svg icons/photos.svg icons/pin.svg icons/pin-off.svg icons/play.svg icons/plus.svg icons/previous.svg
        icons/slideshow.svg icons/sound.svg icons/sparkle.svg icons/stack.svg icons/trash.svg icons/video.svg
        icons/muted.svg icons/search.svg icons/export.svg icons/live.svg icons/bell.svg icons/collections.svg
        icons/check.svg icons/close.svg icons/more.svg icons/names.svg icons/person-add.svg
        icons/across.svg icons/compare.svg icons/edit.svg icons/history.svg icons/mirror.svg icons/palette.svg icons/redo.svg
        icons/reset.svg icons/rotate-3d.svg icons/select.svg icons/sort.svg icons/zap.svg icons/copy.svg icons/paste.svg icons/eye.svg icons/pencil.svg
        icons/bookmark-plus.svg icons/crop.svg icons/sliders.svg icons/sparkles.svg icons/sun.svg icons/swatches.svg icons/wand.svg
        icons/turn-left.svg icons/turn-right.svg icons/undo.svg icons/upright.svg icons/warning.svg
        icons/eye-off.svg icons/leave.svg icons/merge.svg icons/open.svg icons/person.svg icons/text.svg icons/qr-code.svg icons/recognise.svg
        fonts/FiraSans-Regular.ttf fonts/FiraSans-Italic.ttf fonts/FiraSans-Medium.ttf fonts/FiraSans-SemiBold.ttf
        fonts/FiraSans-Bold.ttf fonts/FiraSans-ExtraBold.ttf fonts/OFL.txt
)
qt_add_shaders(eleaui "shaders"
    PREFIX "/"
    FILES shaders/frost.frag shaders/ambient.frag shaders/rounded.frag shaders/veil.frag shaders/grain.frag
)
# These look numbers up in tables, which older dialects cannot. They belong to a material of the scene graph.
qt_add_shaders(eleaui "tables"
    BATCHABLE
    PREFIX "/"
    GLSL "300es,330"
    FILES shaders/develop.vert shaders/develop.frag
)

set(ELEA_WARNINGS -Wall -Wextra -Wpedantic -Werror)
target_compile_options(eleaui PRIVATE ${ELEA_WARNINGS})
target_compile_definitions(eleaui PUBLIC QT_NO_CAST_FROM_ASCII QT_NO_CAST_TO_ASCII)
target_include_directories(eleaui PUBLIC src)
target_link_libraries(eleaui PUBLIC Qt6::Location Qt6::Multimedia Qt6::Positioning Qt6::Quick Qt6::QuickControls2 elea_bridge)
# The desktop is asked over it to keep the screen on.
target_link_libraries(eleaui PRIVATE Qt6::DBus)
# Names countries and spans of days in the user's language, which Qt cannot.
target_link_libraries(eleaui PRIVATE ICU::i18n ICU::uc)
add_dependencies(eleaui cargo-build_elea_bridge)

# qmllint reports warnings but succeeds; the check treats every warning as an error.
add_custom_target(lint-qml
    COMMAND $<TARGET_FILE:Qt6::qmllint> --max-warnings 0 @${CMAKE_BINARY_DIR}/.rcc/qmllint/eleaui.rsp
    DEPENDS eleaui
    VERBATIM
)

qt_add_executable(elea src/main.cpp)
target_compile_options(elea PRIVATE ${ELEA_WARNINGS})
target_compile_definitions(elea PRIVATE ELEA_VERSION="${PROJECT_VERSION}")
target_link_libraries(elea PRIVATE eleaui eleauiplugin)

if(Qt6LinguistTools_FOUND)
    qt_add_translations(elea
        TS_FILE_DIR i18n
        TS_FILE_BASE elea
        SOURCE_TARGETS elea eleaui
        LUPDATE_OPTIONS -no-obsolete -locations none
    )
else()
    message(WARNING "Qt Linguist tools not found: the app is built without translations.")
endif()

enable_testing()
add_subdirectory(tests)

install(TARGETS elea RUNTIME DESTINATION bin)
