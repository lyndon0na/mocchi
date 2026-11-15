import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// 紧凑步进器：「− 数值 +」；值由调用方绑定，点击只发 valueEdited。
Item {
    id: stepper

    property var theme: null
    property int value: 0
    property int from: 0
    property int to: 100
    property int stepSize: 1
    property string suffix: ""
    property string accessibleName: ""

    signal valueEdited(int value)

    implicitWidth: 108
    implicitHeight: 28

    function step(direction) {
        var next = Math.max(stepper.from,
                            Math.min(stepper.to, stepper.value + direction * stepper.stepSize))
        if (next !== stepper.value)
            stepper.valueEdited(next)
    }

    RowLayout {
        anchors.fill: parent
        spacing: 0

        PlayerIconButton {
            theme: stepper.theme
            iconName: "minus"
            iconSize: 14
            iconOpacity: 0.85
            implicitWidth: 26
            implicitHeight: 26
            enabled: stepper.enabled && stepper.value > stepper.from
            Accessible.name: qsTr("减小")
            onClicked: stepper.step(-1)
        }

        Label {
            Layout.fillWidth: true
            horizontalAlignment: Text.AlignHCenter
            text: stepper.value + stepper.suffix
            color: stepper.theme ? stepper.theme.mediaText : "transparent"
            font.pixelSize: 12
            Accessible.name: stepper.accessibleName
        }

        PlayerIconButton {
            theme: stepper.theme
            iconName: "plus"
            iconSize: 14
            iconOpacity: 0.85
            implicitWidth: 26
            implicitHeight: 26
            enabled: stepper.enabled && stepper.value < stepper.to
            Accessible.name: qsTr("增大")
            onClicked: stepper.step(1)
        }
    }
}
