import QtQuick
import io.mocchi 1.0
import QtQuick.Controls
import QtQuick.Layouts

ColumnLayout {
    id: root

    property var group
    property var catalog
    property var theme
    property bool showHeading: true

    spacing: root.group && root.group.compact ? 8 : 12

    RowLayout {
        Layout.fillWidth: true
        visible: root.showHeading && root.group
            && ((root.group.title || "").length > 0
                || (root.group.hint || "").length > 0)
        spacing: 8

        Rectangle {
            visible: root.group && (root.group.title || "").length > 0
            Layout.alignment: Qt.AlignVCenter
            Layout.preferredWidth: 3
            Layout.preferredHeight: 16
            radius: 1.5
            color: root.theme ? root.theme.accent : "transparent"
        }

        Label {
            visible: root.group && (root.group.title || "").length > 0
            Layout.alignment: Qt.AlignVCenter
            text: root.group && root.group.title ? root.group.title : ""
            color: root.theme ? root.theme.textPrimary : palette.windowText
            font.pixelSize: root.theme ? root.theme.fontSectionLarge : 16
            font.bold: true
        }

        ElidedLabel {
            Layout.fillWidth: true
            Layout.alignment: Qt.AlignVCenter
            visible: root.group && (root.group.hint || "").length > 0
            text: root.group && root.group.hint ? root.group.hint : ""
            color: root.theme ? root.theme.textMuted : palette.windowText
            font.pixelSize: root.theme ? root.theme.fontMeta : 12
            horizontalAlignment: Text.AlignRight
            elide: Text.ElideRight
        }
    }

    SettingsRows {
        Layout.fillWidth: true
        rows: root.group ? root.group.rows : []
        columns: root.group && root.group.columns ? root.group.columns : 1
        spacing: root.group && root.group.compact ? 12 : 16
        catalog: root.catalog
        theme: root.theme
    }

    Label {
        Layout.fillWidth: true
        visible: root.group && (root.group.footer || "").length > 0
        text: root.group && root.group.footer ? root.group.footer : ""
        color: root.theme ? root.theme.textMuted : palette.windowText
        font.pixelSize: root.theme ? root.theme.fontMeta : 12
        wrapMode: Text.Wrap
        lineHeight: 1.3
    }
}
