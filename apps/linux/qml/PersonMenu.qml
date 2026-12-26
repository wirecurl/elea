import QtQuick
import Elea

// What can be done with a person.
AppMenu {
    id: root

    required property PersonActions actions
    // As in Library.people.
    property var person: null

    AppMenuItem {
        iconName: "pencil"
        text: (root.person?.name ?? "") === "" ? qsTr("Add name…") : qsTr("Rename…")
        onTriggered: root.actions.askName(root.person)
    }
    AppMenuItem {
        iconName: "merge"
        text: qsTr("Merge with…")
        onTriggered: root.actions.askMerge(root.person)
    }
    AppMenuItem {
        iconName: "photos"
        text: qsTr("Choose cover photo…")
        onTriggered: root.actions.askCover(root.person)
    }
    PinMenuItem {
        visible: Library.offersPins && root.person?.hidden === false
        pin: ({ kind: Library.PinKind.Person, id: root.person?.id ?? "" })
    }
    AppMenuSeparator {}
    AppMenuItem {
        visible: (root.person?.name ?? "") !== ""
        iconName: "minus"
        text: qsTr("Remove name")
        onTriggered: root.actions.rename(root.person, "")
    }
    AppMenuItem {
        iconName: root.person?.hidden ? "eye" : "eye-off"
        text: root.person?.hidden ? qsTr("Show") : qsTr("Hide")
        onTriggered: root.actions.toggleHidden(root.person)
    }
}
