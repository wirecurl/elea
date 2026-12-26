import QtQuick
import Elea

// What can be done with a whole album.
AppMenu {
    id: root

    required property AlbumActions actions
    // As in Library.albums.
    property var album: null
    // On the page of the album, where its links are a button and picking photos is not.
    property bool onPage: false
    property bool canPick: false

    signal pickRequested()

    AppMenuItem {
        visible: root.canPick
        iconName: "select"
        text: qsTr("Select")
        onTriggered: root.pickRequested()
    }
    AppMenuSeparator {
        visible: root.canPick
    }
    AppMenuItem {
        visible: root.album?.own === true
        iconName: "pencil"
        text: qsTr("Rename…")
        onTriggered: root.actions.askNewName(root.album)
    }
    AppMenuItem {
        visible: root.album?.own === true && root.album.smart
        iconName: "zap"
        text: qsTr("Edit criteria…")
        onTriggered: root.actions.askCriteria(root.album)
    }
    AppMenuItem {
        iconName: root.album?.own === true ? "person-add" : "people"
        text: root.album?.own === true ? qsTr("Share…") : qsTr("Who is in it…")
        onTriggered: root.actions.askSharing(root.album)
    }
    AppMenuItem {
        visible: root.album?.own === true && !root.onPage
        iconName: "link"
        text: qsTr("Links…")
        onTriggered: root.actions.askLinks(root.album)
    }
    PinMenuItem {
        pin: ({ kind: Library.PinKind.Album, id: root.album?.id ?? "" })
    }
    AppMenuItem {
        visible: root.album?.own === false
        iconName: "leave"
        text: qsTr("Leave album…")
        onTriggered: root.actions.askLeave(root.album)
    }
    AppMenuSeparator {
        visible: root.album?.own === true
    }
    AppMenuItem {
        visible: root.album?.own === true
        iconName: "trash"
        text: qsTr("Delete album…")
        onTriggered: root.actions.askDelete(root.album)
    }
}
