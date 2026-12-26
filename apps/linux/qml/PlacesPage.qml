pragma ComponentBehavior: Bound
import QtQuick
import Elea

// The cities photos were taken in, on a map or as cards with the most photographed first.
CollectionPage {
    id: root

    readonly property bool showsMap: settings.map && map.located
    readonly property bool onElea: Library.backend === Library.Backend.Elea

    title: qsTr("Places")
    subtitle: qsTr("%Ln place(s)", "", Library.places.length)
    model: Library.places
    gridVisible: !root.showsMap
    underHeader: root.showsMap ? map : null
    emptyText: qsTr("Photos with a location appear here by city.")

    tools: [
        SegmentedControl {
            visible: map.located
            options: [
                { value: 0, label: qsTr("Map") },
                { value: 1, label: qsTr("Grid") }
            ]
            current: settings.map ? 0 : 1
            onChosen: value => settings.map = value === 0
        },
        PinButton {
            anchors.verticalCenter: parent.verticalCenter
            pin: ({ kind: Library.PinKind.Places, id: "" })
        },
        LibraryFilterButton {
            anchors.verticalCenter: parent.verticalCenter
            following: true
        }
    ]

    AppSettings {
        id: settings
        category: "places"
        property bool map: true
    }

    PlacesMap {
        id: map
        anchors.fill: parent
        // Beneath the header, which frosts it.
        z: -1
        visible: root.showsMap
        covered: Math.max(Theme.headerHeight, Theme.dockHeight + Theme.dockMargin)
        places: Library.places
        onElea: root.onElea
        tiles: Library.mapTiles(root.Screen.devicePixelRatio)
        // The library keeps those of an Elea account, so signing out removes them.
        emptyCache: root.onElea ? Library.emptyMapCache : ""
        onPlaceChosen: (city, name) => root.opened(Assets.Place, city, name)
    }

    delegate: Card {
        id: place
        required property var modelData
        width: GridView.view.cellWidth
        source: Library.imageSource(place.modelData.cover, "large")
        caption: place.modelData.name
        detail: [place.modelData.country, qsTr("%Ln item(s)", "", place.modelData.count)].filter(part => part !== "").join("  ·  ")
        onClicked: root.opened(Assets.Place, place.modelData.city, place.modelData.name)
        onMenuRequested: position => {
            if (!Library.offersPins)
                return
            menuItem.pin = { kind: Library.PinKind.Place, id: place.modelData.city }
            menu.popup(place, position)
        }
    }

    AppMenu {
        id: menu

        PinMenuItem { id: menuItem }
    }

    // An Elea server names places from GeoNames, whose licence asks for credit.
    footer: Item {
        width: GridView.view.width
        height: root.onElea ? 48 : 0
        visible: root.onElea

        PlaceNamesCredit {
            anchors.left: parent.left
            anchors.leftMargin: 8
            anchors.verticalCenter: parent.verticalCenter
        }
    }
}
