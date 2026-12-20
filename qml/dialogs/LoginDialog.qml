import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Dialog {
    id: dialog

    property var bangumi
    property var theme
    property bool lastLoggedIn: false

    title: "登录 Bangumi"
    modal: true
    width: 460
    padding: theme.gapLg
    standardButtons: Dialog.NoButton

    background: Rectangle {
        color: dialog.theme.surfaceRaised
        radius: dialog.theme.radiusSurface
        border.color: dialog.theme.hairline
    }

    contentItem: ColumnLayout {
        spacing: dialog.theme.gapMd

        Label {
            Layout.fillWidth: true
            text: "登录后可以读取你的在看、想看与收藏状态。"
            color: dialog.theme.textSecondary
            font.pixelSize: dialog.theme.fontBody
            wrapMode: Text.Wrap
        }

        Button {
            Layout.fillWidth: true
            text: "使用 Bangumi 登录"
            visible: dialog.bangumi.authAvailable
            enabled: !dialog.bangumi.busy
            onClicked: dialog.bangumi.startOAuth()
        }

        Label {
            Layout.fillWidth: true
            visible: !dialog.bangumi.authAvailable
            text: "当前构建未配置 OAuth 凭据，请使用下方 Access Token 登录。"
            color: dialog.theme.textMuted
            font.pixelSize: dialog.theme.fontMeta
            wrapMode: Text.Wrap
        }

        Rectangle {
            Layout.fillWidth: true
            Layout.preferredHeight: 1
            color: dialog.theme.hairline
        }

        Label {
            Layout.fillWidth: true
            text: "个人 Access Token"
            color: dialog.theme.textPrimary
            font.pixelSize: dialog.theme.fontSection
            font.bold: true
        }

        TextField {
            id: tokenField
            Layout.fillWidth: true
            placeholderText: "粘贴 Access Token"
            echoMode: TextInput.Password
            selectByMouse: true
            onAccepted: dialog.bangumi.loginWithToken(text)
        }

        Text {
            Layout.fillWidth: true
            textFormat: Text.RichText
            color: dialog.theme.textMuted
            linkColor: dialog.theme.accent
            font.pixelSize: dialog.theme.fontMeta
            wrapMode: Text.Wrap
            text: "可以在 <a href=\"https://next.bgm.tv/demo/access-token\">next.bgm.tv/demo/access-token</a> 生成个人令牌。令牌只保存在系统钥匙串中。"
            onLinkActivated: function (link) { Qt.openUrlExternally(link) }
        }

        RowLayout {
            Layout.fillWidth: true
            spacing: dialog.theme.gapSm

            Item { Layout.fillWidth: true }

            Button {
                text: "取消"
                onClicked: dialog.close()
            }

            Button {
                text: "用令牌登录"
                enabled: tokenField.text.trim().length > 0 && !dialog.bangumi.busy
                onClicked: dialog.bangumi.loginWithToken(tokenField.text)
            }
        }

        BusyIndicator {
            Layout.alignment: Qt.AlignHCenter
            Layout.preferredWidth: 32
            Layout.preferredHeight: 32
            running: dialog.bangumi.busy
            visible: dialog.bangumi.busy
        }

        Label {
            Layout.fillWidth: true
            visible: dialog.bangumi.status.length > 0
            text: dialog.bangumi.status
            color: dialog.theme.textMuted
            font.pixelSize: dialog.theme.fontMeta
            wrapMode: Text.Wrap
        }

        Label {
            Layout.fillWidth: true
            visible: dialog.bangumi.error.length > 0
            text: dialog.bangumi.error
            color: dialog.theme.danger
            font.pixelSize: dialog.theme.fontMeta
            wrapMode: Text.Wrap
        }

        TextEdit {
            Layout.fillWidth: true
            visible: dialog.bangumi.oauthUrl.length > 0
            text: dialog.bangumi.oauthUrl
            readOnly: true
            selectByMouse: true
            color: dialog.theme.textSecondary
            selectionColor: dialog.theme.accent
            selectedTextColor: dialog.theme.accentForeground
            font.pixelSize: dialog.theme.fontMeta
            wrapMode: TextEdit.Wrap
            Layout.preferredHeight: 64
        }
    }

    Connections {
        target: dialog.bangumi
        function onChanged() {
            if (dialog.bangumi.loggedIn !== dialog.lastLoggedIn) {
                dialog.lastLoggedIn = dialog.bangumi.loggedIn
            }
            if (dialog.bangumi.loggedIn && dialog.visible)
                dialog.close()
        }
    }

    onOpened: {
        lastLoggedIn = bangumi.loggedIn
        tokenField.forceActiveFocus()
    }

    onClosed: tokenField.text = ""
}
