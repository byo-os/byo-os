// All code is bundled at build time. Application strings are data, never QML.
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Item {
    id: host
    property var records: Object.create(null)
    property var items: Object.create(null)
    property bool applying: false

    function flag(value) {
        return value === true || value === "true" || value === "1"
    }

    function has(props, name) {
        return (props.class || "").split(/\s+/).includes(name)
    }

    function units(props, prefix, fallback) {
        for (const token of (props.class || "").split(/\s+/)) {
            if (!token.startsWith(prefix + "-")) continue
            const value = Number(token.slice(prefix.length + 1))
            if (isFinite(value) && value >= 0) return Math.min(8192, value * 4)
        }
        return fallback
    }

    function send(item, action, value) {
        const node = records[item.objectName]
        if (applying || !node || !node.handle) return
        const result = byoHost.control(node.handle, action, value === undefined ? "" : String(value))
        if (result) apply(JSON.parse(result))
    }

    function options(raw) {
        return (raw || "").split("\n").filter(line => line.length).map(line => {
            const at = line.indexOf("=")
            return at < 0 ? {value:line, label:line} :
                {value:line.slice(0, at), label:line.slice(at + 1)}
        })
    }

    Component { id: frame; GridLayout {} }
    Component {
        id: window
        ApplicationWindow {
            id: surface
            property alias body: panel
            property bool dialog: false
            property int inset: 20
            onClosing: function(request) {
                if (dialog && !host.applying) {
                    request.accepted = false
                    host.send(surface, 1)
                }
            }
            Shortcut {
                sequence: "Escape"
                enabled: surface.dialog && surface.active
                onActivated: surface.close()
            }
            GridLayout {
                id: panel
                anchors.fill: parent
                anchors.margins: surface.inset
            }
        }
    }
    Component {
        id: toolbar
        ToolBar { property alias body: bar; contentItem: GridLayout { id: bar } }
    }
    Component {
        id: menu
        ToolButton {
            property alias popup: options
            onClicked: options.open()
            Menu { id: options; y: parent.height }
        }
    }
    Component { id: option; MenuItem { onTriggered: host.send(this, 0) } }
    Component { id: button; Button { onClicked: host.send(this, 0) } }
    Component { id: label; Label { textFormat: Text.PlainText; elide: Text.ElideRight } }
    Component {
        id: field
        TextField {
            onTextEdited: host.send(this, 2, text)
            onAccepted: host.send(this, 4, text)
            onEditingFinished: host.send(this, 3, text)
        }
    }
    Component {
        id: check
        CheckBox { onClicked: host.send(this, 3, checked) }
    }
    Component {
        id: range
        Slider {
            snapMode: Slider.SnapAlways
            onMoved: host.send(this, 2, value)
            onPressedChanged: if (!pressed) host.send(this, 3, value)
        }
    }
    Component {
        id: toggle
        Switch { onClicked: host.send(this, 3, checked) }
    }
    Component {
        id: picker
        ComboBox {
            property string raw: ""
            textRole: "label"
            valueRole: "value"
            model: host.options(raw)
            onActivated: host.send(this, 3, currentValue)
        }
    }
    Component {
        id: choices
        GridLayout {
            id: group
            property string raw: ""
            property string value: ""
            property bool radio: false
            columnSpacing: radio ? 12 : 0
            Repeater {
                model: host.options(group.raw)
                Loader {
                    id: choice
                    required property var modelData
                    Layout.fillWidth: !group.radio
                    Layout.preferredWidth: group.radio ? -1 : 1
                    sourceComponent: group.radio ? radioOption : segment
                    Component {
                        id: radioOption
                        RadioButton {
                            text: choice.modelData.label
                            autoExclusive: false
                            checked: group.value === choice.modelData.value
                            onClicked: {
                                checked = Qt.binding(() => group.value === choice.modelData.value)
                                host.send(group, 3, choice.modelData.value)
                            }
                        }
                    }
                    Component {
                        id: segment
                        Button {
                            text: choice.modelData.label
                            checked: group.value === choice.modelData.value
                            highlighted: checked
                            onClicked: host.send(group, 3, choice.modelData.value)
                        }
                    }
                }
            }
        }
    }
    Component {
        id: stepper
        SpinBox {
            // Qt's SpinBox is integer based. Scale its model for fractional steps.
            property int factor: 1
            property int digits: 0
            property string unit: ""
            editable: true
            textFromValue: (n, locale) => Number(n / factor).toLocaleString(locale, "f", digits) + unit
            valueFromText: (text, locale) => Math.round(Number.fromLocaleString(locale,
                unit && text.endsWith(unit) ? text.slice(0, -unit.length) : text) * factor)
            onValueModified: host.send(this, 3, value / factor)
        }
    }
    Component {
        id: progress
        ProgressBar {}
    }
    Component {
        id: navigator
        ColumnLayout {
            id: panel
            property alias body: panes
            property alias backButton: back
            property int edge: 24
            property int previousPage: -1
            property real previousWidth: 0
            function showPage(page, nav) {
                edge = nav.edge
                if (previousWidth !== width || page !== previousPage) {
                    transition.stop()
                    shift.x = 0
                    if (!reducedMotion && previousWidth === width && width > 0 &&
                            previousPage >= 0 && previousPage !== 2 && page !== 2) {
                        transition.from = ((page === 1) !== nav.reverse) ? width : -0.28 * width
                        transition.duration = nav.duration
                        transition.start()
                    }
                }
                previousWidth = width
                previousPage = page
            }
            onWidthChanged: if (objectName) Qt.callLater(host.layoutPages, objectName)
            ToolButton {
                id: back
                text: "‹  Back"
                onClicked: host.send(panel, 5)
            }
            Shortcut {
                sequences: ["Alt+Left", "Ctrl+["]
                enabled: back.visible && panel.visible && panel.Window.active
                onActivated: host.send(panel, 5)
            }
            Item {
                id: viewport
                Layout.fillWidth: true
                Layout.fillHeight: true
                implicitWidth: panes.implicitWidth
                implicitHeight: panes.implicitHeight
                clip: true
                RowLayout {
                    id: panes
                    anchors.fill: parent
                    spacing: 12
                    transform: Translate { id: shift }
                }
                NumberAnimation {
                    id: transition
                    target: shift
                    property: "x"
                    to: 0
                    easing.type: Easing.OutCubic
                }
                Item {
                    width: panel.edge
                    height: parent.height
                    visible: back.visible
                    DragHandler {
                        id: swipe
                        target: null
                        property real startWidth: 0
                        property bool rejected: false
                        onGrabChanged: function(change, point) {
                            if (change === PointerDevice.GrabExclusive) {
                                startWidth = panel.width
                                rejected = false
                                transition.stop()
                            } else if (change === PointerDevice.UngrabExclusive ||
                                       change === PointerDevice.CancelGrabExclusive) {
                                const dx = point.scenePosition.x - point.scenePressPosition.x
                                const dy = point.scenePosition.y - point.scenePressPosition.y
                                const commit = change === PointerDevice.UngrabExclusive &&
                                    !rejected && startWidth === panel.width && back.visible &&
                                    byoHost.backDrag(panel.width, dx, dy) === 3
                                if (commit) host.send(panel, 5)
                                if (shift.x !== 0 && !transition.running) {
                                    transition.from = shift.x
                                    transition.duration = 150
                                    transition.start()
                                }
                            }
                        }
                        onActiveTranslationChanged: {
                            if (!active || rejected) return
                            const d = activeTranslation
                            rejected = byoHost.backDrag(panel.width, d.x, d.y) === 1
                            if (!reducedMotion) shift.x = rejected ? 0 : Math.max(0, d.x)
                        }
                    }
                }
            }
        }
    }

    function factory(kind) {
        switch (kind) {
        case "app-window": return window
        case "toolbar": return toolbar
        case "navigation-view": return navigator
        case "menu": return menu
        case "menu-item": return option
        case "button": return button
        case "text": return label
        case "text-field": return field
        case "checkbox": return check
        case "switch": return toggle
        case "select": return picker
        case "radio-group": case "segmented": return choices
        case "stepper": return stepper
        case "progress-bar": return progress
        case "slider": return range
        default: return frame
        }
    }

    function layoutPages(id) {
        const node = records[id]
        if (!node || !node.navigation) return
        const nav = node.navigation
        const item = items[id]
        const state = item.width >= nav.split ? nav.wide : nav.compact
        item.backButton.visible = state.back
        item.showPage(state.sidebar && state.content ? 2 : state.content ? 1 : 0, nav)
        for (const key of node.children) {
            const visible = key === nav.sidebar ? state.sidebar : state.content
            items[key].visible = visible && !has(records[key].props, "hidden")
        }
    }

    function configure(node, fresh) {
        const item = items[node.id]
        const p = node.props
        const kind = node.kind
        if (kind === "app-window") {
            item.title = p.title || ""
            item.dialog = !!p.parent
            if (fresh) {
                item.width = Number(p.width || 360)
                item.height = Number(p.height || 420)
            }
            item.inset = units(p, "p", 20)
            if (item.dialog) {
                item.transientParent = items[p.parent] || null
                item.flags = Qt.Dialog
                item.modality = flag(p.modal) || flag(p.sheet) ? Qt.WindowModal : Qt.NonModal
                if (flag(p.fixed)) {
                    item.minimumWidth = item.maximumWidth = item.width
                    item.minimumHeight = item.maximumHeight = item.height
                }
            }
        } else {
            item.enabled = !flag(p.disabled)
            item.visible = !has(p, "hidden")
        }
        switch (kind) {
        case "text":
            item.text = p.content || ""
            item.wrapMode = has(p, "wrap") ? Text.Wrap : Text.NoWrap
            item.horizontalAlignment = has(p, "text-left") ? Text.AlignLeft :
                has(p,"text-right") ? Text.AlignRight : Text.AlignHCenter
            item.verticalAlignment = Text.AlignVCenter
            item.font.bold = has(p,"font-bold")
            item.font.pixelSize = Number(p["font-size"]) ||
                (has(p,"text-8xl") ? 96 : has(p,"text-3xl") ? 30 : has(p,"text-xl") ? 20 : has(p,"text-xs") ? 12 : 15)
            break
        case "button":
            item.highlighted = flag(p.primary) || flag(p.selected)
            item.font.pixelSize = has(p, "text-3xl") ? 30 : 15
            item.text = p.label || ""
            break
        case "menu": item.text = (p.label || "Menu") + "  ▾"; break
        case "menu-item": item.text = p.label || ""; break
        case "switch":
            item.text = p.label || ""
            item.checked = flag(p.checked)
            break
        case "select":
            item.Accessible.name = p.label || node.id
            item.raw = p.options || ""
            item.currentIndex = item.model.findIndex(option => option.value === p.value)
            if (item.currentIndex < 0) item.displayText = p.placeholder || ""
            else item.displayText = Qt.binding(() => item.currentText)
            break
        case "segmented": case "radio-group":
            item.Accessible.name = p.label || node.id
            item.radio = kind === "radio-group"
            item.raw = p.options || ""
            item.value = p.value || ""
            item.columns = item.radio && !flag(p.inline) ? 1 : Math.max(1, options(item.raw).length)
            break
        case "stepper": {
            item.Accessible.name = p.label || node.id
            const decimals = value => ((value || "").split(".")[1] || "").length
            item.digits = Math.min(6, Math.max(decimals(p.step),decimals(p.min)))
            item.factor = 10 ** item.digits
            item.unit = p.unit || ""
            item.from = Math.round(Number(p.min || 0) * item.factor)
            item.to = Math.round(Number(p.max || 100) * item.factor)
            item.stepSize = Math.max(1, Math.round(Number(p.step || 1) * item.factor))
            item.value = p.value === undefined ? item.from : Math.round(Number(p.value) * item.factor)
            break
        }
        case "progress-bar":
            item.Accessible.name = p.label || p.detail || node.id
            item.to = Number(p.max || 1)
            item.indeterminate = p.value === undefined
            item.value = Number(p.value || 0)
            break
        case "checkbox":
            item.text = p.label || ""
            item.checkState = p.checked === "mixed" ? Qt.PartiallyChecked :
                flag(p.checked) ? Qt.Checked : Qt.Unchecked
            break
        case "text-field":
            item.placeholderText = p.placeholder || ""
            item.Accessible.name = p.label || item.placeholderText
            if (p.value !== undefined && p.value !== item.text) item.text = p.value
            break
        case "slider":
            item.Accessible.name = p.label || ""
            item.from = Number(p.min || 0)
            item.to = Number(p.max || 100)
            item.stepSize = Number(p.step || 1)
            item.value = Number(p.value || item.from)
            break
        case "navigation-view": break
        default: {
            const grid = item.body || item
            const vertical = has(p, "flex-col") || kind === "app-window"
            const count = Math.max(1, node.children.length)
            // Let a dense button row wrap before its labels become unreadable.
            const dense = !vertical && count > 6 && node.children.every(k => records[k].kind === "button")
            grid.columns = dense ? Qt.binding(function() {
                return grid.width < count * 54 ? Math.ceil(count / 2) : count
            }) : vertical ? 1 : count
            grid.rowSpacing = grid.columnSpacing = units(p,"gap",0)
        }
        }
    }

    function sizeChild(id, parent) {
        const item = items[id]
        const p = records[id].props
        const vert = has(parent.props,"flex-col") || parent.kind === "app-window"
        const flex = has(p, "flex-1") || flag(p.flexible)
        const pane = !!parent.navigation
        item.Layout.fillWidth = vert || pane || flex || has(p,"w-full")
        const stretch = !vert && flex && has(parent.props,"flex-1")
        item.Layout.fillHeight = pane || (vert && flex) || stretch || has(p,"h-full")
        if (records[id].kind === "button" && flex) {
            item.leftPadding = item.rightPadding = 3
            item.Layout.minimumWidth = 0
            item.font.pixelSize = has(p, "text-3xl") ? 30 : parent.children.length > 6 ? 13 : 16
        }
        item.Layout.alignment = vert ? Qt.AlignTop : Qt.AlignVCenter
        item.Layout.preferredWidth = units(p,"w", !vert && flex ? 1 : -1)
        item.Layout.preferredHeight = units(p,"h", vert && flex ? 1 : -1)
        item.Layout.margins = units(p,"p",0)
    }

    // The parent can arrive after its children. Never recreate a focused
    // control just because the application echoed an edit.
    function link(node, reorder) {
        const item = items[node.id]
        const body = item.body || item
        if (node.kind === "menu") {
            if (reorder) {
                while (item.popup.count) item.popup.takeItem(0)
                for (const id of node.children) item.popup.addItem(items[id])
            }
            return
        }
        for (const key of node.children) {
            const child = items[key]
            if (reorder && child.parent === body) child.parent = null
            if (child.parent !== body) child.parent = body
            sizeChild(key, node)
        }
        if (node.navigation) layoutPages(node.id)
    }

    function apply(batch) {
        if (batch.error) { console.error(batch.error); Qt.exit(1); return }
        applying = true
        try {
            const fresh = new Set()
            const changed = new Set()
            const order = new Set()
            for (const id of batch.removed) {
                const item = items[id]
                if (!item) continue
                item.visible = false
                item.destroy()
                delete items[id]
                delete records[id]
            }
            for (const node of batch.nodes) {
                const old = records[node.id]
                if (!old || old.kind !== node.kind) {
                    if (old) items[node.id].destroy()
                    items[node.id] = factory(node.kind).createObject(host, {objectName:node.id})
                    fresh.add(node.id)
                }
                if (!old || JSON.stringify(old.children) !== JSON.stringify(node.children))
                    order.add(node.id)
                records[node.id] = node
                changed.add(node.id)
                if (node.parent !== null) changed.add(node.parent)
            }
            for (const node of batch.nodes) configure(node, fresh.has(node.id))
            for (const id of changed) if (records[id]) link(records[id], order.has(id))
            for (const id of fresh) {
                if (records[id].kind !== "app-window") continue
                const surface = items[id]
                if (!surface.dialog && fullscreenMode) surface.showFullScreen()
                else surface.show()
            }
        } catch (e) {
            console.error(e, e.stack)
            Qt.exit(1)
        } finally {
            applying = false
        }
    }
    function start() {
        apply(JSON.parse(initialBatch))
    }
    Component.onCompleted: Qt.callLater(host.start)
}
