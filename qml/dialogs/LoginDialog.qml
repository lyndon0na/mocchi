import QtQuick
import io.mocchi 1.0
import QtQuick.Controls
import QtQuick.Controls.impl
import QtQuick.Layouts

Dialog {
    id: dialog

    property var bangumi
    property var theme
    property bool lastLoggedIn: false
    property bool showToken: false

    readonly property bool oauthAvailable: dialog.bangumi
        ? dialog.bangumi.authAvailable === true : false
    readonly property bool busy: dialog.bangumi
        ? dialog.bangumi.busy === true : false
    readonly property string statusText: dialog.bangumi && dialog.bangumi.status
        ? String(dialog.bangumi.status) : ""
    readonly property string errorText: dialog.bangumi && dialog.bangumi.error
        ? String(dialog.bangumi.error) : ""
    readonly property string oauthUrl: dialog.bangumi && dialog.bangumi.oauthUrl
        ? String(dialog.bangumi.oauthUrl) : ""
    readonly property bool showStatus: dialog.busy
        || (dialog.statusText.length > 0 && dialog.statusText !== "未登录")
    readonly property bool canSubmitToken: !!dialog.bangumi
        && tokenField.text.trim().length > 0 && !dialog.busy

    title: "登录 Bangumi"
    modal: true
    width: 480
    padding: 0
    header: null
    standardButtons: Dialog.NoButton

    function submitToken() {
        if (!dialog.canSubmitToken)
            return
        dialog.bangumi.loginWithToken(tokenField.text.trim())
    }

    background: Rectangle {
        color: dialog.theme.surfaceRaised
        radius: dialog.theme.radiusCard
        border.width: 1
        border.color: dialog.theme.hairline
    }

    contentItem: ColumnLayout {
        spacing: 0

        RowLayout {
            Layout.fillWidth: true
            Layout.leftMargin: dialog.theme.gapLg
            Layout.rightMargin: dialog.theme.gapSm
            Layout.topMargin: dialog.theme.gapLg
            Layout.bottomMargin: dialog.theme.gapLg
            spacing: dialog.theme.gapMd

            Rectangle {
                Layout.preferredWidth: 38
                Layout.preferredHeight: 38
                radius: 10
                color: dialog.theme.selected
                border.width: 1
                border.color: Qt.rgba(dialog.theme.accent.r,
                                      dialog.theme.accent.g,
                                      dialog.theme.accent.b, 0.38)

                IconImage {
                    anchors.centerIn: parent
                    width: 26
                    height: 26
                    source: "qrc:/assets/bangumi-mark.svg"
                    sourceSize.width: Math.max(1,
                        Math.ceil(width * Screen.devicePixelRatio))
                    sourceSize.height: 0
                    color: dialog.theme.accentText
                    fillMode: Image.PreserveAspectFit
                    smooth: true
                }
            }

            ElidedLabel {
                Layout.fillWidth: true
                text: "登录 Bangumi"
                color: dialog.theme.textPrimary
                font.pixelSize: dialog.theme.fontTitle
                font.bold: true
                elide: Text.ElideRight
            }

            KFlatButton {
                id: closeButton
                Layout.preferredWidth: 30
                Layout.preferredHeight: 30
                padding: 0
                theme: dialog.theme
                variant: "flat"
                focusPolicy: Qt.NoFocus

                Accessible.name: "关闭登录窗口"
                ToolTip.visible: hovered
                ToolTip.text: "关闭"
                ToolTip.delay: 500
                onClicked: dialog.close()

                contentItem: Item {
                    NavIcon {
                        anchors.centerIn: parent
                        width: 17
                        height: 17
                        name: "x"
                        color: closeButton.hovered
                            ? dialog.theme.textPrimary
                            : dialog.theme.textMuted

                        Behavior on color {
                            ColorAnimation { duration: dialog.theme.motionFast }
                        }
                    }
                }
            }
        }

        ColumnLayout {
            Layout.fillWidth: true
            Layout.leftMargin: dialog.theme.gapLg
            Layout.rightMargin: dialog.theme.gapLg
            Layout.topMargin: dialog.theme.gapLg
            Layout.bottomMargin: dialog.theme.gapLg
            spacing: dialog.theme.gapMd

            KFlatButton {
                id: oauthButton
                Layout.fillWidth: true
                Layout.preferredHeight: 36
                visible: dialog.oauthAvailable
                theme: dialog.theme
                variant: "primary"
                text: "使用 Bangumi 登录"
                enabled: dialog.oauthAvailable && !dialog.busy
                onClicked: {
                    if (dialog.bangumi)
                        dialog.bangumi.startOAuth()
                }
            }

            RowLayout {
                Layout.fillWidth: true
                visible: dialog.oauthAvailable
                spacing: dialog.theme.gapSm

                Item {
                    Layout.fillWidth: true
                }

                Label {
                    Layout.fillWidth: true
                    text: "或使用个人令牌"
                    color: dialog.theme.textMuted
                    font.pixelSize: dialog.theme.fontCaption
                    horizontalAlignment: Text.AlignHCenter
                }

                Item {
                    Layout.fillWidth: true
                }
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: dialog.theme.gapSm

                Label {
                    Layout.fillWidth: true
                    text: "个人 Access Token"
                    color: dialog.theme.textPrimary
                    font.pixelSize: dialog.theme.fontSection
                    font.bold: true
                }

                KFlatButton {
                    id: tokenLinkButton
                    Layout.preferredHeight: 26
                    theme: dialog.theme
                    variant: "flat"
                    text: "获取令牌 ↗"
                    focusPolicy: Qt.NoFocus

                    Accessible.name: "打开 Bangumi Access Token 页面"
                    ToolTip.visible: hovered
                    ToolTip.text: "https://next.bgm.tv/demo/access-token"
                    ToolTip.delay: 500
                    onClicked: Qt.openUrlExternally(
                        "https://next.bgm.tv/demo/access-token")

                    contentItem: Text {
                        text: tokenLinkButton.text
                        color: dialog.theme.accentText
                        font.pixelSize: dialog.theme.fontMeta
                        font.bold: true
                        font.underline: tokenLinkButton.hovered
                        horizontalAlignment: Text.AlignHCenter
                        verticalAlignment: Text.AlignVCenter
                    }
                }
            }

            Item {
                Layout.fillWidth: true
                Layout.preferredHeight: 40

                KTextField {
                    id: tokenField
                    anchors.fill: parent
                    rightPadding: 52
                    theme: dialog.theme
                    placeholderText: "粘贴 Access Token"
                    echoMode: dialog.showToken
                        ? TextInput.Normal : TextInput.Password
                    enabled: !dialog.busy

                    Accessible.name: "个人 Access Token"
                    onAccepted: dialog.submitToken()
                    Keys.onEscapePressed: dialog.close()
                }

                KFlatButton {
                    anchors.right: parent.right
                    anchors.rightMargin: 4
                    anchors.verticalCenter: parent.verticalCenter
                    width: 42
                    height: 30
                    padding: 0
                    visible: tokenField.text.length > 0 && !dialog.busy
                    theme: dialog.theme
                    variant: "flat"
                    text: dialog.showToken ? "隐藏" : "显示"
                    focusPolicy: Qt.NoFocus

                    Accessible.name: dialog.showToken
                        ? "隐藏 Access Token" : "显示 Access Token"
                    onClicked: {
                        dialog.showToken = !dialog.showToken
                        tokenField.forceActiveFocus()
                    }
                }
            }

            RowLayout {
                Layout.fillWidth: true
                visible: dialog.showStatus
                spacing: dialog.theme.gapSm

                BusyIndicator {
                    Layout.preferredWidth: 18
                    Layout.preferredHeight: 18
                    running: dialog.busy
                    visible: dialog.busy
                }

                Label {
                    Layout.fillWidth: true
                    text: dialog.statusText.length > 0
                        ? dialog.statusText : "正在登录…"
                    color: dialog.theme.textSecondary
                    font.pixelSize: dialog.theme.fontMeta
                    wrapMode: Text.Wrap
                }
            }

            Rectangle {
                Layout.fillWidth: true
                visible: dialog.errorText.length > 0
                implicitHeight: errorLabel.implicitHeight + 20
                radius: dialog.theme.radiusButton
                color: dialog.theme.dangerSurface
                border.width: 1
                border.color: Qt.rgba(dialog.theme.danger.r,
                                      dialog.theme.danger.g,
                                      dialog.theme.danger.b, 0.35)

                Label {
                    id: errorLabel
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.leftMargin: dialog.theme.gapMd
                    anchors.rightMargin: dialog.theme.gapMd
                    anchors.verticalCenter: parent.verticalCenter
                    text: dialog.errorText
                    color: dialog.theme.danger
                    font.pixelSize: dialog.theme.fontMeta
                    wrapMode: Text.Wrap
                }
            }

            Rectangle {
                Layout.fillWidth: true
                visible: dialog.oauthUrl.length > 0
                implicitHeight: oauthUrlLayout.implicitHeight + 24
                radius: dialog.theme.radiusButton
                color: dialog.theme.chipSurface
                border.width: 1
                border.color: dialog.theme.hairline

                ColumnLayout {
                    id: oauthUrlLayout
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.top: parent.top
                    anchors.leftMargin: dialog.theme.gapMd
                    anchors.rightMargin: dialog.theme.gapMd
                    anchors.topMargin: dialog.theme.gapSm
                    spacing: dialog.theme.gapXs

                    Label {
                        Layout.fillWidth: true
                        text: "浏览器未打开？复制下面的授权链接"
                        color: dialog.theme.textMuted
                        font.pixelSize: dialog.theme.fontCaption
                    }

                    TextEdit {
                        Layout.fillWidth: true
                        Layout.preferredHeight: 40
                        text: dialog.oauthUrl
                        readOnly: true
                        selectByMouse: true
                        color: dialog.theme.textSecondary
                        selectionColor: dialog.theme.accent
                        selectedTextColor: dialog.theme.accentForeground
                        font.pixelSize: dialog.theme.fontMeta
                        wrapMode: TextEdit.WrapAnywhere
                        clip: true
                    }
                }
            }
        }

        RowLayout {
            Layout.fillWidth: true
            Layout.leftMargin: dialog.theme.gapLg
            Layout.rightMargin: dialog.theme.gapLg
            Layout.topMargin: dialog.theme.gapMd
            Layout.bottomMargin: dialog.theme.gapLg
            spacing: dialog.theme.gapSm

            Item { Layout.fillWidth: true }

            KFlatButton {
                theme: dialog.theme
                variant: "outline"
                text: "取消"
                onClicked: dialog.close()
            }

            KFlatButton {
                theme: dialog.theme
                variant: dialog.oauthAvailable ? "outline" : "primary"
                text: dialog.busy ? "验证中…" : "用令牌登录"
                enabled: dialog.canSubmitToken
                onClicked: dialog.submitToken()
            }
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
        showToken = false
        tokenField.text = ""
        Qt.callLater(function () {
            if (oauthButton.visible)
                oauthButton.forceActiveFocus()
            else
                tokenField.forceActiveFocus()
        })
    }

    onClosed: {
        tokenField.text = ""
        showToken = false
    }
}
