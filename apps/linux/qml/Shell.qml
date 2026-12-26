pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Effects
import Elea

// The signed-in app: one section at a time, each a stack of pages, with a frosted dock at the
// bottom for the sections and the zoom.
FocusScope {
    id: root

    readonly property var destinations: [
        { icon: "photos", label: qsTr("Photos"), page: photosPage },
        { icon: "album", label: qsTr("Albums"), page: albumsPage },
        { icon: "people", label: qsTr("People"), page: peoplePage },
        { icon: "map", label: qsTr("Places"), page: placesPage },
        { icon: "sparkle", label: qsTr("Memories"), page: memoriesPage },
        { icon: "search", label: qsTr("Search"), page: searchPage }
    ]
    property int section: 0
    readonly property LibraryPage page: pages.currentItem as LibraryPage
    readonly property bool viewing: page !== null && page.viewing
    readonly property bool picking: page !== null && page.picking
    readonly property Timeline timeline: page !== null ? page.timeline : null
    readonly property color ground: page !== null ? page.ground : Theme.plainGround
    readonly property color frostTint: Qt.rgba(ground.r, ground.g, ground.b, 0.62)
    // The zoom as the last timeline left it, so the dock's zoom folds away whole when a page has none.
    property int zoomLevel: 0
    property int zoomLevelCount: 0
    readonly property real unfoldedWidth: {
        let widest = 0
        for (let i = 0; i < unfolded.children.length; ++i)
            widest = Math.max(widest, unfolded.children[i].implicitWidth)
        return widest
    }

    onTimelineChanged: {
        if (timeline === null)
            return
        zoomLevel = timeline.zoomLevel
        zoomLevelCount = timeline.zoomLevelCount
    }

    Connections {
        target: root.timeline
        function onZoomLevelChanged() {
            root.zoomLevel = root.timeline.zoomLevel
        }
    }

    function show(section) {
        if (section === root.section && pages.depth === 1)
            return
        root.section = section
        pages.replace(null, destinations[section].page, {}, StackView.Immediate)
    }

    // Out of a photo first, then back to the page before.
    function goBack() {
        if (page !== null && page.stepBack())
            return
        if (pages.depth > 1)
            pages.pop()
    }

    // Opens a part of the library as its own timeline on top of the current page.
    function open(scope, id, title) {
        pages.push(timelinePage, { scope: scope, scopeId: id, title: title, backTitle: page.title })
    }

    function openHousehold() {
        if (!(page instanceof HouseholdPage))
            pages.push(householdPage, { backTitle: page.title })
    }

    // Something decided about people, which can be taken back also once its page is gone.
    function tell(text, undo) {
        message.show(text, "", undo !== "" ? qsTr("Undo") : "", () => people.undo(undo))
    }

    function tellEdited(text, undo) {
        message.show(text, "", undo !== "" ? qsTr("Undo") : "", () => Library.undoEdits(undo))
    }

    function tellRecognised(text, undo) {
        message.show(text, "", qsTr("Undo"), () => Library.undoContents(undo))
    }

    // Corrected photos may have moved away, so there is more time to look and take it back.
    function tellCorrected(text, details, undo) {
        message.show(text, details, qsTr("Undo"), () => corrections.undo(undo), 12000)
    }

    People {
        id: people
        library: Library
    }

    Corrections {
        id: corrections
        library: Library
        onUndone: message.show(qsTr("Undone."), "")
        onFailed: (problem, details) => message.show(Library.describeLive(problem), problem === Library.Problem.Other ? details : "")
    }

    MouseBackButton {
        onPressed: root.goBack()
    }

    Household {
        id: sharing
        // The invitations the user was told of since the app started.
        property var announced: []
        library: Library

        onChanged: {
            const invitation = member ? undefined : received.find(entry => !announced.includes(entry.id))
            announced = received.map(entry => entry.id)
            if (invitation !== undefined && !(root.page instanceof HouseholdPage))
                message.show(qsTr("%1 invited you into the shared library.").arg(invitation.invitedBy), "",
                             qsTr("Show"), () => root.openHousehold())
        }
        onDone: (change, subject) => message.show(root.changeText(change, subject), "")
        onFailed: (problem, details) => message.show(Library.describeLive(problem), problem === Library.Problem.Other ? details : "")
    }

    function changeText(change: int, subject: string): string {
        switch (change) {
        case Household.Change.Create: return qsTr("%1 is created. Invite the others now.").arg(subject)
        case Household.Change.Rename: return qsTr("The shared library is now called %1.").arg(subject)
        case Household.Change.Invite: return qsTr("%1 is invited.").arg(subject)
        case Household.Change.Join: return qsTr("You are a member of the shared library.")
        case Household.Change.Decline: return qsTr("Invitation declined.")
        case Household.Change.Leave: return qsTr("You left the shared library.")
        case Household.Change.Dissolve: return qsTr("The shared library is dissolved; everything is in your personal library.")
        default: return qsTr("Rules saved. They apply to what arrives from now on.")
        }
    }

    Item {
        id: scene
        anchors.fill: parent

        Rectangle {
            anchors.fill: parent
            color: root.ground
        }

        StackView {
            id: pages
            anchors.fill: parent
            focus: true
            initialItem: photosPage

            pushEnter: Transition {
                NumberAnimation { property: "opacity"; from: 0; to: 1; duration: Theme.fast }
                NumberAnimation { property: "x"; from: 40; to: 0; duration: Theme.slow; easing.type: Easing.OutCubic }
            }
            pushExit: Transition {
                NumberAnimation { property: "opacity"; from: 1; to: 0; duration: Theme.fast }
            }
            popEnter: Transition {
                NumberAnimation { property: "opacity"; from: 0; to: 1; duration: Theme.fast }
            }
            popExit: Transition {
                NumberAnimation { property: "opacity"; from: 1; to: 0; duration: Theme.fast }
                NumberAnimation { property: "x"; from: 0; to: 40; duration: Theme.slow; easing.type: Easing.OutCubic }
            }
        }
    }

    ShaderEffectSource {
        id: sceneCapture
        visible: false
        sourceItem: scene
        textureSize: Qt.size(Math.ceil(scene.width / 2), Math.ceil(scene.height / 2))
    }

    MultiEffect {
        id: sceneBlur
        anchors.fill: scene
        visible: false
        source: sceneCapture
        autoPaddingEnabled: false
        blurEnabled: true
        blur: 1.0
        blurMax: 56
    }

    ShaderEffectSource {
        id: blurredScene
        visible: false
        sourceItem: sceneBlur
        textureSize: Qt.size(Math.ceil(scene.width / 2), Math.ceil(scene.height / 2))
    }

    Row {
        anchors.right: parent.right
        anchors.rightMargin: Theme.margin
        y: (Theme.headerHeight - height) / 2
        spacing: Theme.noticesSpace - 44
        opacity: root.viewing ? 0 : 1
        visible: opacity > 0
        Behavior on opacity { NumberAnimation { duration: Theme.fast } }

        NoticesButton {
            visible: Library.backend === Library.Backend.Elea
            backdrop: scene
            blur: blurredScene
            tint: root.frostTint
            notices: Library.notices
            unseen: Library.unseenNotices
            saving: Library.savingNotices
            canChange: !Library.readOnly && !Library.expired
            onMarkSeen: id => Library.markNoticeSeen(id)
            onRetireDevice: (id, name) => Library.retireDevice(id, name)
            onRestore: keys => Library.restore(keys)
            onShowInTrash: id => root.open(Assets.Notice, id, qsTr("Trash"))
            onShowAlbum: (id, name) => root.open(Assets.Album, id, name)
        }

        AccountButton {
            household: sharing
            onHouseholdRequested: root.openHousehold()
        }
    }

    Frost {
        id: dock
        objectName: "dock"
        // Only the sections are centred, as long as there is room beside them for the zoom, which joins at the right end on
        // pages with a timeline.
        readonly property real sectionsWidth: sectionRow.implicitWidth + 16
        readonly property real zoomSpace: zoomRow.implicitWidth + 4
        property real zoomReach: root.timeline !== null ? zoomSpace : 0
        Behavior on zoomReach { NumberAnimation { duration: Theme.slow; easing.type: Easing.OutCubic } }
        source: blurredScene
        backdrop: scene
        width: sectionsWidth + zoomReach
        height: Theme.dockHeight
        x: Math.min((parent.width - sectionsWidth) / 2, parent.width - sectionsWidth - zoomSpace - Theme.margin)
        y: parent.height - height - Theme.dockMargin
        tint: root.frostTint
        opacity: root.viewing || root.picking ? 0 : 1
        visible: opacity > 0
        Behavior on opacity { NumberAnimation { duration: 220 } }

        // The widest unfolded section, which every unfolded section takes, so the dock stays put.
        Row {
            id: unfolded
            visible: false

            Repeater {
                model: root.destinations

                IconButton {
                    required property var modelData
                    height: 44
                    iconName: modelData.icon
                    text: modelData.label
                }
            }
        }

        Row {
            id: sectionRow
            x: 8
            anchors.verticalCenter: parent.verticalCenter
            spacing: 4

            Repeater {
                model: root.destinations

                IconButton {
                    id: destination
                    required property var modelData
                    required property int index
                    readonly property bool current: destination.index === root.section
                    width: destination.current ? root.unfoldedWidth : implicitWidth
                    height: 44
                    // The label of the current section unfolds instead of appearing at once.
                    clip: true
                    iconName: destination.modelData.icon
                    text: destination.current ? destination.modelData.label : ""
                    // Through the count, so the tip follows once the shortcuts exist.
                    tip: sectionKeys.count > destination.index
                         ? qsTr("%1 (%2)").arg(destination.modelData.label).arg((sectionKeys.objectAt(destination.index) as Shortcut).nativeText)
                         : destination.modelData.label
                    fill: destination.current ? Qt.rgba(1, 1, 1, 0.16) : "transparent"
                    hoverFill: Qt.rgba(1, 1, 1, destination.current ? 0.2 : 0.1)
                    onClicked: root.show(destination.index)
                    Behavior on width { NumberAnimation { duration: Theme.slow; easing.type: Easing.OutCubic } }
                    Behavior on fill { ColorAnimation { duration: Theme.slow } }
                }
            }
        }

        Item {
            x: dock.sectionsWidth - 8
            width: dock.zoomReach
            height: parent.height
            clip: true
            opacity: root.timeline !== null ? 1 : 0
            Behavior on opacity { NumberAnimation { duration: Theme.fast } }

            Row {
                id: zoomRow
                x: 4
                anchors.verticalCenter: parent.verticalCenter
                spacing: 4

                Rectangle {
                    width: 1
                    height: 26
                    color: Qt.rgba(1, 1, 1, 0.16)
                    anchors.verticalCenter: parent.verticalCenter
                }

                IconButton {
                    height: 44
                    iconName: "minus"
                    tip: qsTr("Zoom out (%1)").arg(zoomOutKey.nativeText)
                    enabled: root.timeline !== null && root.zoomLevel < root.zoomLevelCount - 1
                    onClicked: root.timeline.zoom(1)
                }

                Row {
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 6

                    Repeater {
                        model: root.zoomLevelCount

                        Rectangle {
                            id: dot
                            required property int index
                            readonly property int level: root.zoomLevelCount - 1 - dot.index
                            anchors.verticalCenter: parent.verticalCenter
                            width: dot.level === root.zoomLevel ? 16 : 6
                            height: 6
                            radius: 3
                            color: dot.level === root.zoomLevel ? Theme.text : Qt.rgba(1, 1, 1, 0.32)
                            Behavior on width { NumberAnimation { duration: 200; easing.type: Easing.OutCubic } }
                        }
                    }
                }

                IconButton {
                    height: 44
                    iconName: "plus"
                    tip: qsTr("Zoom in (%1)").arg(zoomInKey.nativeText)
                    enabled: root.timeline !== null && root.zoomLevel > 0
                    onClicked: root.timeline.zoom(-1)
                }
            }
        }
    }

    // What was done, with a way to take it back, and what the server or this account refused.
    Frost {
        id: message
        objectName: "message"
        property string text
        property string details
        property string action
        property var act: null
        // Until somebody is at the window.
        property bool waiting: false
        readonly property bool shown: messageTimer.running || message.waiting

        function show(text: string, details: string, action = "", act = null, duration = 8000) {
            message.text = text
            message.details = details
            message.action = action
            message.act = act
            message.waiting = false
            messageTimer.interval = duration
            messageTimer.restart()
        }

        function fail(text: string, problem: int, details: string) {
            // What the server said, when nothing more specific explains it.
            show(text + " " + Library.describe(problem), problem === Library.Problem.Other ? details : "")
        }

        // Something about what was just done, which can still be taken back.
        function add(text: string) {
            if (!message.shown || message.action === "") {
                show(text, "")
                return
            }
            message.details = text
            messageTimer.restart()
        }

        Window.onActiveChanged: {
            if (!Window.active || !message.waiting)
                return
            message.waiting = false
            messageTimer.restart()
        }

        function takeAction() {
            message.waiting = false
            messageTimer.stop()
            act()
        }

        anchors.horizontalCenter: parent.horizontalCenter
        y: Theme.headerHeight + 12
        width: Math.min(Math.max(messageText.implicitWidth, messageDetails.implicitWidth) + messageRow.actionRoom + 48,
                        parent.width - 2 * Theme.margin)
        height: Math.max(48, messageColumn.implicitHeight + 28)
        radius: 22
        source: blurredScene
        backdrop: scene
        tint: root.frostTint
        opacity: message.shown ? 1 : 0
        visible: opacity > 0
        Behavior on opacity { NumberAnimation { duration: Theme.slow } }

        Row {
            id: messageRow
            readonly property real actionRoom: messageAction.visible ? messageAction.width + spacing : 0
            anchors.centerIn: parent
            spacing: 14

            Column {
                id: messageColumn
                anchors.verticalCenter: parent.verticalCenter
                width: message.width - messageRow.actionRoom - 48
                spacing: 2

                Label {
                    id: messageText
                    width: parent.width
                    text: message.text
                    wrapMode: Text.Wrap
                    horizontalAlignment: Text.AlignHCenter
                    color: Theme.text
                    font.pixelSize: 14
                    font.weight: Font.Medium
                }
                Label {
                    id: messageDetails
                    width: parent.width
                    visible: text !== ""
                    text: message.details
                    wrapMode: Text.Wrap
                    horizontalAlignment: Text.AlignHCenter
                    color: Theme.secondaryText
                    font.pixelSize: 12
                }
            }

            IconButton {
                id: messageAction
                anchors.verticalCenter: parent.verticalCenter
                height: 36
                visible: message.action !== ""
                text: message.action
                fill: Theme.control
                onClicked: message.takeAction()
            }
        }

        Timer {
            id: messageTimer
        }

        Connections {
            target: Library
            function onMoved(keys, shared, reversible) {
                message.show(shared ? qsTr("%Ln item(s) moved to the shared library.", "", keys.length)
                                    : qsTr("%Ln item(s) moved to your personal library.", "", keys.length),
                             "", reversible ? qsTr("Undo") : "", () => Library.moveToLibrary(keys, !shared))
            }
            function onFiled(album, added, count, undo) {
                const text = !added ? qsTr("%Ln item(s) removed from the album.", "", count)
                    : count > 0 ? qsTr("Added to %1.").arg(album) : qsTr("Already in %1.").arg(album)
                message.show(text, "", undo !== "" ? qsTr("Undo") : "", () => Library.undoInAlbum(undo))
            }
            function onDeviceRetired(name) {
                message.show(qsTr("You won’t be told when %1 stops backing up.").arg(name), "")
            }
            function onChangeFailed(problem, details) {
                if (problem === Library.Problem.EditOutdated)
                    message.show(Library.describe(problem), "")
                else
                    message.fail(qsTr("The change was not saved."), problem, details)
                message.waiting = !root.Window.active
            }
            function onPhotosLeftOut(count) {
                message.add(qsTr("%Ln item(s) stayed as they were: gone, in the trash or not ready on the server yet.", "", count))
            }
            function onSignOutFailed(problem, details) {
                message.fail(qsTr("Could not sign out."), problem, details)
            }
        }
    }

    Component {
        id: photosPage
        TimelinePage {
            title: qsTr("Photos")
            blurSource: blurredScene
            backdrop: scene
            onOpened: (scope, id, title) => root.open(scope, id, title)
            onTold: (text, undo) => root.tell(text, undo)
            onCorrected: (text, details, undo) => root.tellCorrected(text, details, undo)
            onEdited: (text, undo) => root.tellEdited(text, undo)
            onRecognised: (text, undo) => root.tellRecognised(text, undo)
        }
    }

    Component {
        id: timelinePage
        TimelinePage {
            blurSource: blurredScene
            backdrop: scene
            onBack: pages.pop()
            onOpened: (scope, id, title) => root.open(scope, id, title)
            onTold: (text, undo) => root.tell(text, undo)
            onCorrected: (text, details, undo) => root.tellCorrected(text, details, undo)
            onEdited: (text, undo) => root.tellEdited(text, undo)
            onRecognised: (text, undo) => root.tellRecognised(text, undo)
        }
    }

    Component {
        id: householdPage
        HouseholdPage {
            household: sharing
            onBack: pages.pop()
        }
    }

    Component {
        id: albumsPage
        AlbumsPage {
            onOpened: (scope, id, title) => root.open(scope, id, title)
            onTold: (text, undo) => root.tell(text, undo)
            onCollectionsRequested: pages.push(collectionsPage, { backTitle: title })
        }
    }

    Component {
        id: collectionsPage
        CollectionsPage {
            onBack: pages.pop()
            onPlacesRequested: root.show(root.destinations.findIndex(destination => destination.page === placesPage))
            onOpened: (scope, id, title) => root.open(scope, id, title)
        }
    }

    Component {
        id: peoplePage
        PeoplePage {
            onOpened: (scope, id, title) => root.open(scope, id, title)
            onTold: (text, undo) => root.tell(text, undo)
            onReviewRequested: pages.push(reviewPage, { backTitle: title })
        }
    }

    Component {
        id: reviewPage
        ReviewPage {
            onBack: pages.pop()
            onOpened: (scope, id, title) => root.open(scope, id, title)
            onTold: (text, undo) => root.tell(text, undo)
        }
    }

    Component {
        id: placesPage
        PlacesPage {
            onOpened: (scope, id, title) => root.open(scope, id, title)
        }
    }

    Component {
        id: memoriesPage
        MemoriesPage {
            onOpened: (scope, id, title) => root.open(scope, id, title)
        }
    }

    Component {
        id: searchPage
        SearchPage {
            onOpened: (scope, id, title) => root.open(scope, id, title)
        }
    }

    Shortcut { sequences: [StandardKey.Back]; onActivated: root.goBack() }
    Shortcut { sequences: [StandardKey.Refresh]; onActivated: Library.refresh() }
    Shortcut { sequences: [StandardKey.Undo]; enabled: message.shown && message.action !== ""; onActivated: message.takeAction() }
    Instantiator {
        id: sectionKeys
        model: root.destinations.length
        delegate: Shortcut {
            required property int index
            sequence: "Ctrl+" + (index + 1)
            onActivated: root.show(index)
        }
    }
    Shortcut {
        id: zoomInKey
        sequences: [StandardKey.ZoomIn, "Ctrl+="]
        enabled: root.timeline !== null && !root.viewing
        onActivated: root.timeline.zoom(-1)
    }
    Shortcut {
        id: zoomOutKey
        sequences: [StandardKey.ZoomOut]
        enabled: root.timeline !== null && !root.viewing
        onActivated: root.timeline.zoom(1)
    }
    Shortcut { sequences: [StandardKey.Find]; enabled: !root.viewing; onActivated: root.show(5) }
}
