import QtQuick
import Elea

// The same as PinMenuItem on the page of what is pinned.
IconButton {
    id: root

    // As in Library.pins.
    property var pin: null
    readonly property bool pinned: Library.pins.some(pin => pin.kind === root.pin?.kind && pin.id === root.pin?.id)

    height: 36
    visible: Library.offersPins && root.pin !== null
    iconName: root.pinned ? "pin-off" : "pin"
    tip: root.pinned ? qsTr("Unpin") : qsTr("Pin to collections")
    onClicked: Library.setPinned(root.pin, !root.pinned)
}
