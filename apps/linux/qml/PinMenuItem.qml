import QtQuick
import Elea

// Pins something to the top of the collections, or takes its pin away.
AppMenuItem {
    id: root

    // As in Library.pins.
    property var pin: null
    readonly property bool pinned: Library.pins.some(pin => pin.kind === root.pin?.kind && pin.id === root.pin?.id)

    visible: Library.offersPins
    iconName: root.pinned ? "pin-off" : "pin"
    text: root.pinned ? qsTr("Unpin") : qsTr("Pin to collections")
    onTriggered: Library.setPinned(root.pin, !root.pinned)
}
