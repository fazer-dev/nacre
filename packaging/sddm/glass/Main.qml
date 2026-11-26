// Glass SDDM theme (theme API 2.0): the Glass lock screen look for the login screen.
import QtQuick 2.15
import SddmComponents 2.0

Rectangle {
    id: root
    width: 1280
    height: 800
    color: "#0e1226"

    readonly property color accent: config.accent ? config.accent : "#409cff"
    readonly property bool clock24: config.clock24 === "true"
    property int userIndex: userModel.lastIndex >= 0 ? userModel.lastIndex : 0
    property int sessionIndex: sessionModel.lastIndex >= 0 ? sessionModel.lastIndex : 0
    property string message: ""
    property bool failed: false
    property bool busy: false

    TextConstants { id: textConstants }

    // ---- the wallpaper, darkened
    Image {
        anchors.fill: parent
        source: config.background ? config.background : "background.jpg"
        fillMode: Image.PreserveAspectCrop
        smooth: true
    }
    Rectangle {
        anchors.fill: parent
        color: "black"
        opacity: config.dim ? Number(config.dim) : 0.28
    }

    // ---- the Glass brand, top left
    Row {
        x: 28; y: 24; spacing: 12
        Image { source: "logo.png"; width: 34; height: 34; sourceSize.width: 68; sourceSize.height: 68; smooth: true }
        Text { anchors.verticalCenter: parent.verticalCenter; text: "Glass"; color: "#f0ffffff"; font.pixelSize: 20; font.weight: Font.DemiBold }
    }

    // ---- clock
    property date now: new Date()
    Timer {
        interval: 1000; running: true; repeat: true
        onTriggered: root.now = new Date()
    }
    Column {
        id: clockBlock
        anchors.horizontalCenter: parent.horizontalCenter
        y: parent.height * 0.10
        spacing: 0
        Text {
            anchors.horizontalCenter: parent.horizontalCenter
            text: Qt.formatDate(root.now, "dddd, MMMM d")
            color: "#f0ffffff"
            font.pixelSize: Math.max(16, root.height * 0.028)
        }
        Text {
            anchors.horizontalCenter: parent.horizontalCenter
            text: root.clock24 ? Qt.formatTime(root.now, "hh:mm") : Qt.formatTime(root.now, "h:mm")
            color: "#f5ffffff"
            font.pixelSize: Math.max(60, root.height * 0.16)
            font.weight: Font.Light
        }
    }

    // ---- who is signing in
    Row {
        id: avatars
        anchors.horizontalCenter: parent.horizontalCenter
        y: parent.height * 0.52 - 40
        spacing: 22
        Repeater {
            model: userModel
            delegate: Item {
                width: 64; height: 64
                readonly property bool current: index === root.userIndex
                scale: current ? 1.15 : 0.82
                opacity: current ? 1.0 : 0.7
                Behavior on scale { NumberAnimation { duration: 140 } }
                Behavior on opacity { NumberAnimation { duration: 140 } }
                Rectangle {
                    anchors.fill: parent
                    radius: width / 2
                    gradient: Gradient {
                        GradientStop { position: 0.0; color: Qt.hsla((index * 0.17 + 0.5) % 1.0, 0.55, 0.62, 1.0) }
                        GradientStop { position: 1.0; color: Qt.hsla((index * 0.17 + 0.57) % 1.0, 0.6, 0.42, 1.0) }
                    }
                    border.color: "#78ffffff"; border.width: 1.5
                    Text {
                        anchors.centerIn: parent
                        text: {
                            var n = (model.realName && model.realName.length > 0) ? model.realName : model.name
                            var w = n.trim().split(/\s+/)
                            return (w.length > 1 ? w[0][0] + w[w.length - 1][0] : n.substring(0, 2)).toUpperCase()
                        }
                        color: "white"; font.pixelSize: 24; font.weight: Font.Medium
                    }
                }
                MouseArea { anchors.fill: parent; onClicked: { root.userIndex = index; password.text = ""; root.message = ""; password.forceActiveFocus() } }
            }
        }
    }
    Text {
        id: userName
        anchors.horizontalCenter: parent.horizontalCenter
        y: avatars.y + 64 + 24
        color: "#f5ffffff"
        font.pixelSize: 20; font.weight: Font.Medium
        text: {
            var i = userModel.index(root.userIndex, 0)
            var real = userModel.data(i, Qt.UserRole + 2)
            return (real && real.length > 0) ? real : userModel.data(i, Qt.UserRole + 1)
        }
    }

    // ---- password pill
    Rectangle {
        id: pill
        width: 320; height: 46
        radius: height / 2
        anchors.horizontalCenter: parent.horizontalCenter
        y: userName.y + 40
        color: "#33ffffff"
        border.width: password.activeFocus ? 2 : 1.5
        border.color: root.failed ? "#ff7a7a" : (password.activeFocus ? "#a0ffffff" : "#59ffffff")
        SequentialAnimation on x {
            id: shake
            running: false
            NumberAnimation { to: pill.x - 12; duration: 50 }
            NumberAnimation { to: pill.x + 12; duration: 80 }
            NumberAnimation { to: pill.x - 8; duration: 70 }
            NumberAnimation { to: pill.x; duration: 60 }
        }
        TextInput {
            id: password
            anchors { left: parent.left; right: go.left; verticalCenter: parent.verticalCenter; leftMargin: 22; rightMargin: 8 }
            echoMode: TextInput.Password
            passwordCharacter: "●"
            color: "white"
            font.pixelSize: 16
            clip: true
            focus: true
            enabled: !root.busy
            Keys.onReturnPressed: root.signIn()
            Keys.onEnterPressed: root.signIn()
            Keys.onEscapePressed: { text = ""; root.message = "" }
            Keys.onPressed: { if (event.key === Qt.Key_Tab) { root.sessionIndex = (root.sessionIndex + 1) % Math.max(1, sessionModel.count); event.accepted = true } }
            Text {
                anchors.verticalCenter: parent.verticalCenter
                visible: password.text.length === 0
                text: root.busy ? "Signing in…" : "Password"
                color: "#99ffffff"; font.pixelSize: 16
            }
        }
        Rectangle {
            id: go
            width: 34; height: 34; radius: 17
            anchors { right: parent.right; rightMargin: 6; verticalCenter: parent.verticalCenter }
            color: password.text.length > 0 && !root.busy ? root.accent : "#28ffffff"
            Canvas {
                anchors.fill: parent
                onPaint: {
                    var c = getContext("2d"); c.reset()
                    c.strokeStyle = "white"; c.lineWidth = 2; c.lineCap = "round"; c.lineJoin = "round"
                    c.beginPath(); c.moveTo(10, 17); c.lineTo(24, 17); c.moveTo(18, 10); c.lineTo(25, 17); c.lineTo(18, 24); c.stroke()
                }
            }
            MouseArea { anchors.fill: parent; onClicked: root.signIn() }
        }
    }
    Text {
        anchors.horizontalCenter: parent.horizontalCenter
        y: pill.y + pill.height + 14
        text: root.message.length > 0 ? root.message : "Enter your password"
        color: root.failed ? "#ff9a9a" : "#a8ffffff"
        font.pixelSize: 14
    }

    function signIn() {
        if (password.text.length === 0 || root.busy) return
        root.busy = true
        root.failed = false
        root.message = "Signing in…"
        sddm.login(userModel.data(userModel.index(root.userIndex, 0), Qt.UserRole + 1), password.text, root.sessionIndex)
    }
    Connections {
        target: sddm
        function onLoginFailed() {
            root.busy = false; root.failed = true
            root.message = "Incorrect password"
            password.text = ""; shake.start(); password.forceActiveFocus()
        }
        function onLoginSucceeded() { root.message = "Starting your session…" }
    }

    // ---- session, and Sleep / Restart / Shut Down
    Rectangle {
        id: sessionButton
        visible: sessionModel.count > 1
        anchors.horizontalCenter: parent.horizontalCenter
        y: parent.height - 150
        width: sessionLabel.implicitWidth + 32; height: 30; radius: 15
        color: sessionMouse.containsMouse ? "#40ffffff" : "#26ffffff"
        Text {
            id: sessionLabel
            anchors.centerIn: parent
            color: "#e6ffffff"; font.pixelSize: 13
            text: "Session: " + sessionModel.data(sessionModel.index(root.sessionIndex, 0), Qt.UserRole + 4)
        }
        MouseArea {
            id: sessionMouse
            anchors.fill: parent; hoverEnabled: true
            onClicked: root.sessionIndex = (root.sessionIndex + 1) % Math.max(1, sessionModel.count)
        }
    }
    Row {
        anchors.horizontalCenter: parent.horizontalCenter
        y: parent.height - 100
        spacing: 56
        Repeater {
            model: [
                { label: "Sleep", can: sddm.canSuspend, act: function() { sddm.suspend() } },
                { label: "Restart", can: sddm.canReboot, act: function() { sddm.reboot() } },
                { label: "Shut Down", can: sddm.canPowerOff, act: function() { sddm.powerOff() } }
            ]
            delegate: Column {
                spacing: 6
                visible: modelData.can
                Rectangle {
                    width: 38; height: 38; radius: 19
                    anchors.horizontalCenter: parent.horizontalCenter
                    color: mouse.containsMouse ? "#4dffffff" : "#26ffffff"
                    Canvas {
                        anchors.fill: parent
                        property string kind: modelData.label
                        onPaint: {
                            var c = getContext("2d"); c.reset()
                            c.strokeStyle = "white"; c.lineWidth = 2; c.lineCap = "round"; c.lineJoin = "round"
                            c.beginPath()
                            if (kind === "Sleep") { c.moveTo(14, 12); c.lineTo(24, 12); c.lineTo(14, 26); c.lineTo(24, 26) }
                            else if (kind === "Restart") { c.arc(19, 19, 8, -2.4, 3.6, false); c.moveTo(25, 10); c.lineTo(26, 17); c.lineTo(19, 16) }
                            else { c.arc(19, 20, 8, -1.0, 4.14, false); c.moveTo(19, 9); c.lineTo(19, 19) }
                            c.stroke()
                        }
                    }
                    MouseArea { id: mouse; anchors.fill: parent; hoverEnabled: true; onClicked: modelData.act() }
                }
                Text { anchors.horizontalCenter: parent.horizontalCenter; text: modelData.label; color: "#b8ffffff"; font.pixelSize: 12 }
            }
        }
    }

    Component.onCompleted: password.forceActiveFocus()
}
