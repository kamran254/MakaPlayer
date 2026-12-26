import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import QtQuick.Window
import maka
import maka.video

Window {
    id: root
    title: "Maka Player - Qt"
    width: 960
    height: 600
    visible: true
    color: "black"
    flags: topmost.checked ? Qt.Window | Qt.WindowStaysOnTopHint : Qt.Window

    Player { id: player }

    Timer {
        interval: 200
        running: true
        repeat: true
        onTriggered: player.refresh()
    }

    VideoSurface {
        anchors.fill: parent
        handle: player.handle
        onReady: player.load()
    }

    Rectangle {
        anchors { left: parent.left; right: parent.right; bottom: parent.bottom }
        height: 96
        color: "#d0101018"

        ColumnLayout {
            anchors { fill: parent; margins: 10 }

            Text {
                Layout.fillWidth: true
                text: player.fileName
                color: "white"
                horizontalAlignment: Text.AlignRight
                elide: Text.ElideRight
            }
            RowLayout {
                spacing: 12
                Button {
                    text: player.paused ? "پخش" : "مکث"
                    onClicked: player.togglePause()
                }
                Slider {
                    id: slider
                    Layout.fillWidth: true
                    to: Math.max(player.duration, 0.1)
                    onPressedChanged: if (!pressed) player.seek(value)
                    Binding on value {
                        when: !slider.pressed
                        value: player.position
                    }
                }
                Text {
                    text: player.timeText
                    color: "white"
                }
                CheckBox {
                    id: topmost
                    text: "روی سایر پنجره‌ها"
                    palette.windowText: "white"
                }
            }
        }
    }
}
