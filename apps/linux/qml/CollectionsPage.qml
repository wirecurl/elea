pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import Elea

// What the user pinned, then the collections that hold something: those of what the user did, then by what photos show,
// then by their kind.
LibraryPage {
    id: root

    property string backTitle
    // Why the library could not ask the server.
    property int problem: Library.problem
    property bool refreshing: Library.refreshing

    readonly property int known: Library.collectionsState
    readonly property list<var> pinned: Library.pins.map(pin => root.pinnedCard(pin)).filter(card => card !== undefined)
    readonly property list<var> groups: [
        { title: qsTr("Pinned"), collections: root.pinned },
        { title: qsTr("For you"), group: Library.CollectionGroup.ForYou },
        { title: qsTr("Content"), group: Library.CollectionGroup.Content, notes: recognition.notes },
        { title: qsTr("Media types"), group: Library.CollectionGroup.MediaTypes }
    ].map(({ title, group, notes = [], collections }) => ({
        title, notes, collections: collections ?? Library.collections.filter(collection => collection.group === group)
                                                         .map(collection => root.collectionCard(collection)),
        mayGrow: group === Library.CollectionGroup.Content && recognition.unfinished
    })).filter(group => group.collections.length > 0 || group.mayGrow)
    readonly property int columns: Math.max(2, Math.floor(content.width / 200))
    // The collection the keys are at, by its id: every change of the library makes the cards anew.
    property string cursor
    readonly property string focused: root.groups.some(group => group.collections.some(collection => collection.id === root.cursor))
                                      ? root.cursor : root.groups.find(group => group.collections.length > 0)?.collections[0].id ?? ""

    signal back()
    signal placesRequested()

    function countOf(count: int): string {
        return qsTr("%Ln item(s)", "", count)
    }

    // What the cards show: told apart by the id, with the pin as in Library.pins and the scope that opens. Undefined for
    // a pin of something the library shows nothing of.
    function pinnedCard(pin: var): var {
        const card = (name, detail, icon, scope, cover = "") => ({
            id: "pin " + pin.kind + " " + pin.id, pin, name, detail, icon, scope, cover
        })
        switch (pin.kind) {
        case Library.PinKind.Favorites:
            return card(qsTr("Favorites"), "", "heart", Assets.Favorites)
        case Library.PinKind.Places:
            return card(qsTr("Places"), qsTr("%Ln place(s)", "", Library.places.length), "map", undefined)
        case Library.PinKind.Collection: {
            const name = Library.collectionChoices.find(choice => choice.value === pin.id)?.label ?? ""
            const collection = Library.collections.find(collection => collection.id === pin.id)
            return card(name, root.countOf(collection?.count ?? 0), "collections", Assets.Collection, collection?.cover)
        }
        case Library.PinKind.Album: {
            const album = Library.albums.find(album => album.id === pin.id)
            return album && card(album.name, root.countOf(album.count), "album", Assets.Album,
                                 Library.imageSource(album.cover, "large"))
        }
        case Library.PinKind.Person: {
            const person = Library.people.find(person => person.id === pin.id && !person.hidden)
            return person && card(person.name !== "" ? person.name : qsTr("Unnamed"), qsTr("%Ln photo(s)", "", person.count),
                                  "person", Assets.Person, Library.faceSource(person.cover))
        }
        case Library.PinKind.Place: {
            const place = Library.places.find(place => place.city === pin.id)
            return place && card(place.name, root.countOf(place.count), "map", Assets.Place,
                                 Library.imageSource(place.cover, "large"))
        }
        }
        return undefined
    }

    function collectionCard(collection: var): var {
        return {
            id: collection.id, pin: { kind: Library.PinKind.Collection, id: collection.id }, name: collection.name,
            detail: root.countOf(collection.count), icon: "collections", scope: Assets.Collection, cover: collection.cover
        }
    }

    // The collection next to the one the keys are at: by `across` cards, over the end of a row, or by `down` rows, where
    // a shorter one is entered at its end. That one itself where there is none.
    function beside(across: int, down: int): string {
        const rows = []
        for (const group of root.groups) {
            for (let first = 0; first < group.collections.length; first += root.columns)
                rows.push(group.collections.slice(first, first + root.columns))
        }
        if (across !== 0) {
            const all = [].concat(...rows)
            return all[all.findIndex(collection => collection.id === root.focused) + across]?.id ?? root.focused
        }
        const at = rows.findIndex(row => row.some(collection => collection.id === root.focused))
        const row = rows[at + down]
        if (row === undefined)
            return root.focused
        const column = rows[at].findIndex(collection => collection.id === root.focused)
        return row[Math.min(column, row.length - 1)].id
    }

    title: qsTr("Collections")

    Recognition {
        id: recognition
        library: Library
        active: root.current
    }

    component Collection: Card {
        id: card

        required property var modelData

        width: Math.floor(content.width / root.columns)
        focus: card.modelData.id === root.focused
        source: card.modelData.cover
        iconName: card.modelData.icon
        round: card.modelData.scope === Assets.Person
        caption: card.modelData.name
        detail: card.modelData.detail
        onActiveFocusChanged: {
            if (!card.activeFocus)
                return
            root.cursor = card.modelData.id
            // A click must find the card where it was.
            if (card.focusReason === Qt.MouseFocusReason)
                return
            // With the title of the group.
            const top = card.mapToItem(content, 0, 0).y - 40
            const bottom = top + 40 + card.height
            const inView = Math.max(results.contentY, bottom - results.height + results.bottomMargin)
            results.contentY = Math.max(-results.topMargin, Math.min(inView, top - results.topMargin))
        }
        onClicked: {
            if (card.modelData.scope === undefined)
                root.placesRequested()
            else
                root.opened(card.modelData.scope, card.modelData.pin.id, card.modelData.name)
        }
        onMenuRequested: position => {
            if (!Library.offersPins)
                return
            pinMenu.card = card.modelData
            const at = pinMenu.place
            pinMenu.neighbour = at < 0 ? "" : (root.pinned[at + 1] ?? root.pinned[at - 1])?.id ?? ""
            pinMenu.popup(root, card.mapToItem(root, position))
        }
    }

    AppMenu {
        id: pinMenu
        objectName: "pinMenu"

        property var card: null
        // The id of the pinned card beside it, which the keys go to when it is taken away.
        property string neighbour
        readonly property int place: root.pinned.findIndex(card => card.id === pinMenu.card?.id)

        function move(before: var): void {
            root.cursor = pinMenu.card.id
            Library.movePin(pinMenu.card.pin, before)
        }

        // The cards are made anew while it is open, so it would give the keys back to one that is no more.
        onClosed: root.forceActiveFocus(Qt.PopupFocusReason)

        AppMenuItem {
            visible: pinMenu.place > 0
            iconName: "previous"
            text: qsTr("Move forward")
            onTriggered: pinMenu.move(root.pinned[pinMenu.place - 1].pin)
        }
        AppMenuItem {
            visible: pinMenu.place >= 0 && pinMenu.place < root.pinned.length - 1
            iconName: "next"
            text: qsTr("Move back")
            onTriggered: pinMenu.move(root.pinned[pinMenu.place + 2]?.pin ?? {})
        }
        AppMenuSeparator {
            visible: pinMenu.place >= 0 && root.pinned.length > 1
        }
        PinMenuItem {
            pin: pinMenu.card?.pin ?? null
            onTriggered: {
                if (pinMenu.neighbour !== "")
                    root.cursor = pinMenu.neighbour
            }
        }
    }

    Flickable {
        id: results
        objectName: "collections"
        anchors.fill: parent
        topMargin: Theme.headerHeight + 8
        bottomMargin: 130
        contentWidth: width
        contentHeight: content.height
        boundsBehavior: Flickable.StopAtBounds
        focus: true
        ScrollBar.vertical: PageScrollBar {}

        Keys.onLeftPressed: root.cursor = root.beside(-1, 0)
        Keys.onRightPressed: root.cursor = root.beside(1, 0)
        Keys.onUpPressed: root.cursor = root.beside(0, -1)
        Keys.onDownPressed: root.cursor = root.beside(0, 1)

        SmoothScroll { flickable: results }

        Column {
            id: content
            x: Theme.margin - 8
            width: results.width - 2 * x
            spacing: 24

            Repeater {
                model: root.groups

                CardSection {
                    required property var modelData
                    width: content.width
                    title: modelData.title
                    notes: modelData.notes
                    model: modelData.collections
                    delegate: Collection {}
                }
            }
        }
    }

    Column {
        readonly property bool failed: root.known === Library.Collections.Incomplete && !root.refreshing
                                       && root.problem !== Library.Problem.None

        anchors.centerIn: parent
        visible: root.groups.length === 0 && root.known !== Library.Collections.Unread
        width: Math.min(420, parent.width - 2 * Theme.margin)
        spacing: 10

        AppBusyIndicator {
            anchors.horizontalCenter: parent.horizontalCenter
            running: root.known === Library.Collections.Incomplete && !parent.failed
            visible: running
        }
        Label {
            width: parent.width
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.Wrap
            text: root.known === Library.Collections.Incomplete ? qsTr("Putting the collections together")
                  : root.known === Library.Collections.Untold ? qsTr("The server is too old for collections")
                  : qsTr("No collections yet")
            color: Theme.text
            font.pixelSize: 20
            font.weight: Font.Bold
        }
        Label {
            width: parent.width
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.Wrap
            text: parent.failed ? qsTr("What belongs to them comes from your server.") + " " + Library.describe(root.problem)
                  : root.known === Library.Collections.Incomplete ? qsTr("This computer is still fetching what belongs to them. The photos are there meanwhile.")
                  : root.known === Library.Collections.Untold ? qsTr("They appear here by themselves once it has been updated.")
                  : qsTr("Photos and videos gather here by themselves: what you added or edited last, and by kind, such as selfies, panoramas and screenshots.")
            color: Theme.secondaryText
            font.pixelSize: 14
        }
        IconButton {
            anchors.horizontalCenter: parent.horizontalCenter
            height: 36
            visible: parent.failed
            text: qsTr("Try Again")
            fill: Theme.control
            onClicked: Library.refresh()
        }
    }

    Item {
        width: parent.width
        height: Theme.headerHeight

        HeaderGlass {
            anchors.fill: parent
            content: results
            ground: root.ground
        }

        IconButton {
            id: backButton
            x: 16
            anchors.verticalCenter: parent.verticalCenter
            height: 44
            iconName: "back"
            text: root.backTitle
            onClicked: root.back()
        }

        PageTitle {
            x: backButton.x + backButton.width + 12
            anchors.verticalCenter: parent.verticalCenter
            title: root.title
            room: filterButton.x - 16 - x
        }

        LibraryFilterButton {
            id: filterButton
            anchors.right: parent.right
            anchors.rightMargin: Theme.margin + root.accountSpace
            anchors.verticalCenter: parent.verticalCenter
            following: true
        }
    }

    Shortcut { sequences: [StandardKey.Cancel]; enabled: root.current; onActivated: root.back() }
}
