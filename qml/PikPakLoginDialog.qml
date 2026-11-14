import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Dialog {
    id: dialog

    property var pikpak
    property var theme
    property bool lastLoggedIn: false
    readonly property bool needsCaptcha: pikpak
        && (pikpak.captchaUrl.length > 0 || pikpak.status === "需要人机验证")
    readonly property bool useSavedPassword: pikpak
        && passwordField.text.length === 0
        && pikpak.credentialsSaved
        && needsCaptcha
        && usernameField.text.trim() === pikpak.savedUsername

    title: "登录 PikPak"
    modal: true
    width: 480
    padding: theme.gapLg
    standardButtons: Dialog.NoButton

    function submit() {
        if (useSavedPassword)
            pikpak.retryCaptcha(captchaField.text)
        else
            pikpak.login(usernameField.text, passwordField.text, captchaField.text,
                         rememberBox.checked)
    }

    background: Rectangle {
        color: dialog.theme.surfaceRaised
        radius: dialog.theme.radiusSurface
        border.color: dialog.theme.hairline
    }

    contentItem: ColumnLayout {
        spacing: dialog.theme.gapMd

        Label {
            Layout.fillWidth: true
            text: "登录后可以把磁力秒传到 PikPak，并获取播放直链。账号只在本机使用。"
            color: dialog.theme.textSecondary
            font.pixelSize: dialog.theme.fontBody
            wrapMode: Text.Wrap
        }

        Label {
            Layout.fillWidth: true
            text: "PikPak 账号"
            color: dialog.theme.textPrimary
            font.pixelSize: dialog.theme.fontSection
            font.bold: true
        }

        TextField {
            id: usernameField
            Layout.fillWidth: true
            placeholderText: "邮箱或用户名"
            selectByMouse: true
            onAccepted: passwordField.forceActiveFocus()
        }

        Label {
            Layout.fillWidth: true
            text: "密码"
            color: dialog.theme.textPrimary
            font.pixelSize: dialog.theme.fontSection
            font.bold: true
        }

        TextField {
            id: passwordField
            Layout.fillWidth: true
            placeholderText: dialog.pikpak.credentialsSaved
                ? "留空则使用已保存的密码"
                : "PikPak 密码"
            echoMode: TextInput.Password
            selectByMouse: true
            onAccepted: dialog.submit()
        }

        Rectangle {
            Layout.fillWidth: true
            Layout.preferredHeight: 1
            visible: dialog.pikpak.captchaUrl.length > 0
            color: dialog.theme.hairline
        }

        ColumnLayout {
            Layout.fillWidth: true
            visible: dialog.pikpak.captchaUrl.length > 0
            spacing: dialog.theme.gapSm

            Label {
                Layout.fillWidth: true
                text: "PikPak 要求先完成人机验证"
                color: dialog.theme.textPrimary
                font.pixelSize: dialog.theme.fontSection
                font.bold: true
            }

            Text {
                Layout.fillWidth: true
                textFormat: Text.RichText
                color: dialog.theme.textMuted
                linkColor: dialog.theme.accent
                font.pixelSize: dialog.theme.fontMeta
                wrapMode: Text.Wrap
                text: "在浏览器完成验证后，把页面给出的验证令牌粘贴到下面。"
            }

            TextEdit {
                Layout.fillWidth: true
                Layout.preferredHeight: 48
                text: dialog.pikpak.captchaUrl
                readOnly: true
                selectByMouse: true
                color: dialog.theme.textSecondary
                selectionColor: dialog.theme.accent
                selectedTextColor: dialog.theme.accentForeground
                font.pixelSize: dialog.theme.fontMeta
                wrapMode: TextEdit.Wrap
            }

            Button {
                text: "打开验证页面"
                onClicked: Qt.openUrlExternally(dialog.pikpak.captchaUrl)
            }

            TextField {
                id: captchaField
                Layout.fillWidth: true
                placeholderText: "粘贴验证令牌（可选）"
                selectByMouse: true
                onAccepted: dialog.submit()
            }
        }

        BusyIndicator {
            Layout.alignment: Qt.AlignHCenter
            Layout.preferredWidth: 32
            Layout.preferredHeight: 32
            running: dialog.pikpak.busy
            visible: dialog.pikpak.busy
        }

        Label {
            Layout.fillWidth: true
            visible: dialog.pikpak.status.length > 0
            text: dialog.pikpak.status
            color: dialog.theme.textMuted
            font.pixelSize: dialog.theme.fontMeta
            wrapMode: Text.Wrap
        }

        Label {
            Layout.fillWidth: true
            visible: dialog.pikpak.error.length > 0
            text: dialog.pikpak.error
            color: dialog.theme.danger
            font.pixelSize: dialog.theme.fontMeta
            wrapMode: Text.Wrap
        }

        CheckBox {
            id: rememberBox
            Layout.fillWidth: true
            text: "记住密码，过期后自动重新登录"
            checked: true
            enabled: !dialog.pikpak.busy
        }

        Label {
            Layout.fillWidth: true
            text: "勾选后，账号和密码只保存在系统钥匙串，用于令牌失效时自动重新登录；"
                + "遇到人机验证仍需要你确认。"
            color: dialog.theme.textMuted
            font.pixelSize: dialog.theme.fontMeta
            wrapMode: Text.Wrap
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
                text: dialog.pikpak.captchaUrl.length > 0 ? "验证后重试" : "登录"
                enabled: usernameField.text.trim().length > 0
                    && (passwordField.text.length > 0 || dialog.useSavedPassword)
                    && !dialog.pikpak.busy
                onClicked: dialog.submit()
            }
        }
    }

    Connections {
        target: dialog.pikpak
        function onChanged() {
            if (dialog.pikpak.loggedIn !== dialog.lastLoggedIn) {
                dialog.lastLoggedIn = dialog.pikpak.loggedIn
            }
            if (dialog.pikpak.loggedIn && dialog.visible)
                dialog.close()
        }
    }

    onOpened: {
        lastLoggedIn = pikpak.loggedIn
        captchaField.text = ""
        passwordField.text = ""
        if (usernameField.text.length === 0 && pikpak.loggedIn)
            usernameField.text = pikpak.username
        if (usernameField.text.length === 0 && pikpak.savedUsername.length > 0)
            usernameField.text = pikpak.savedUsername
        usernameField.forceActiveFocus()
    }

    onClosed: {
        passwordField.text = ""
        captchaField.text = ""
    }
}
