/* The installer's slideshow while it installs: one page of plain text. */
import QtQuick 2.15
import calamares.slideshow 1.0

Presentation {
    id: presentation

    Slide {
        anchors.fill: parent

        Rectangle {
            anchors.fill: parent
            color: "#1F2933"
        }

        Text {
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            anchors.margins: 40
            color: "#FFFFFF"
            font.pixelSize: 18
            wrapMode: Text.WordWrap
            horizontalAlignment: Text.AlignLeft
            text: "Installing macOS on a PC.\n\nThis part sets up the small Linux that runs underneath, and downloads its packages, so keep the PC online. After the restart, the PC downloads macOS from Apple and installs it.\n\nIt is built on Reims OS and reims-vgpu by steelbrain and contributors, and on CachyOS and Arch Linux, and it is not connected with Apple."
        }
    }
}
