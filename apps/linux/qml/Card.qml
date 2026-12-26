pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import Elea

// A picture with a caption below, opening what it stands for.
AbstractButton {
    id: root

    property url source
    // Stands in the place of a picture there is none of.
    property string iconName
    property string caption
    property string detail
    // A small icon behind the caption, and what it says.
    property string mark
    property string markText
    // Lines of their own below the detail.
    property list<string> notes
    property real pictureRatio: 1
    // A round picture, for faces.
    property bool round: false

    readonly property point centre: Qt.point(width / 2, height / 2)

    // Asks for the menu of the card, with a right click or the menu key.
    signal menuRequested(point position)

    hoverEnabled: true
    padding: 8
    Accessible.name: caption
    Accessible.description: [markText, detail, ...notes].filter(part => part !== "").join(", ")

    contentItem: Column {
        spacing: 8

        Item {
            id: frame
            width: parent.width
            height: width * root.pictureRatio

            RoundedImage {
                id: picture
                anchors.fill: parent
                radius: root.round ? width / 2 : Theme.pictureRadius
                source: root.source
                sourceSize: Qt.size(480, 480)
            }

            Image {
                anchors.centerIn: parent
                visible: root.iconName !== "" && root.source.toString() === ""
                source: root.iconName !== "" ? Theme.icon(root.iconName) : ""
                sourceSize: Qt.size(40, 40)
                opacity: Theme.secondaryText.a
            }

            Rectangle {
                anchors.fill: parent
                radius: picture.radius
                color: "#ffffff"
                opacity: root.down ? 0.16 : root.hovered ? 0.08 : 0
                Behavior on opacity { NumberAnimation { duration: 120 } }
            }

            Rectangle {
                anchors.fill: parent
                radius: picture.radius
                visible: root.visualFocus
                color: "transparent"
                border.width: 3
                border.color: Theme.accent
            }
        }

        Item {
            width: parent.width
            height: name.height

            Label {
                id: name
                width: Math.min(root.round ? parent.width : implicitWidth, parent.width - (root.mark !== "" ? mark.width + 6 : 0))
                horizontalAlignment: root.round ? Text.AlignHCenter : Text.AlignLeft
                text: root.caption
                elide: Text.ElideRight
                color: Theme.text
                font.pixelSize: 14
                font.weight: Font.DemiBold
            }
            Image {
                id: mark
                anchors.left: name.right
                anchors.leftMargin: 6
                anchors.verticalCenter: name.verticalCenter
                visible: root.mark !== ""
                source: root.mark !== "" ? Theme.icon(root.mark) : ""
                sourceSize: Qt.size(13, 13)
                opacity: Theme.secondaryText.a
            }
        }

        Label {
            width: parent.width
            horizontalAlignment: root.round ? Text.AlignHCenter : Text.AlignLeft
            text: root.detail
            visible: text !== ""
            elide: Text.ElideRight
            color: Theme.secondaryText
            font.pixelSize: 12
        }

        Repeater {
            model: root.notes

            Label {
                required property string modelData
                width: parent.width
                // As one paragraph with the detail.
                topPadding: -6
                horizontalAlignment: root.round ? Text.AlignHCenter : Text.AlignLeft
                text: modelData
                elide: Text.ElideRight
                color: Theme.secondaryText
                font.pixelSize: 12
            }
        }
    }

    background: null

    // Moving through a grid with the arrow keys is no reason for Qt to show the focus.
    Keys.onReleased: event => {
        event.accepted = false
        root.focusReason = Qt.TabFocusReason
    }
    Keys.onReturnPressed: root.click()
    Keys.onEnterPressed: root.click()
    // Qt asks for the menu key itself, at a place outside the card.
    Keys.onPressed: event => {
        event.accepted = event.key === Qt.Key_F10 && (event.modifiers & Qt.ShiftModifier)
        if (event.accepted)
            root.menuRequested(root.centre)
    }

    ContextMenu.onRequested: position => root.menuRequested(root.contains(position) ? position : root.centre)
}
