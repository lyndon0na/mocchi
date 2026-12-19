import QtQuick

// 分段切换条：选中胶囊在选项之间滑动。
Item {
    id: bar

    property var theme
    property var options: []
    property string textRole: "label"
    property string valueRole: "value"
    property var currentValue
    property int spacing: theme ? theme.gapXs : 4
    readonly property int motionDuration: theme ? theme.motionSelection : 160
    property Item activeItem: null
    property bool animateIndicator: false
    signal selected(var value)

    implicitWidth: row.implicitWidth
    implicitHeight: row.implicitHeight

    Component.onCompleted: Qt.callLater(function () {
        bar.animateIndicator = true
    })

    Rectangle {
        id: indicator
        x: bar.activeItem ? bar.activeItem.x : 0
        y: bar.activeItem ? bar.activeItem.y : 0
        width: bar.activeItem ? bar.activeItem.width : 0
        height: bar.activeItem ? bar.activeItem.height : 0
        radius: bar.theme ? bar.theme.radiusButton : 8
        visible: bar.activeItem !== null && bar.activeItem.active
        color: bar.theme ? bar.theme.selected : "transparent"
        border.width: 1
        border.color: bar.theme
            ? Qt.rgba(bar.theme.accent.r, bar.theme.accent.g,
                      bar.theme.accent.b, 0.55)
            : "transparent"

        Behavior on x {
            enabled: bar.animateIndicator
            NumberAnimation {
                duration: bar.motionDuration
                easing.type: Easing.OutCubic
            }
        }
        Behavior on width {
            enabled: bar.animateIndicator
            NumberAnimation {
                duration: bar.motionDuration
                easing.type: Easing.OutCubic
            }
        }
    }

    Row {
        id: row
        spacing: bar.spacing

        Repeater {
            model: bar.options

            delegate: ChipTab {
                id: tab
                required property var modelData
                readonly property bool active: modelData[bar.valueRole] === bar.currentValue
                theme: bar.theme
                text: modelData[bar.textRole]
                selected: active
                onClicked: bar.selected(modelData[bar.valueRole])

                onActiveChanged: if (active) bar.activeItem = tab
                Component.onCompleted: if (active) bar.activeItem = tab
                Component.onDestruction: if (bar.activeItem === tab) bar.activeItem = null
            }
        }
    }
}
