Qt.callLater(function() {
    function check(ok, message) {
        if (!ok) throw new Error(message)
    }
    try {
        const field = items.expression
        field.text = "1200+34"
        field.textEdited()
        check(items.expression === field, "editing replaced the field")
        field.accepted()
        check(items.result.text === "1,234" && field.text === "", "Enter did not evaluate")
        items.settings.clicked()
        check(items.options.transientParent === items.calculator, "missing dialog parent")
        check(items.options.modality === Qt.WindowModal, "dialog is not modal")
        items.grouping.checked = false
        items.grouping.clicked()
        check(items.result.text === "1234", "checkbox did not update formatting")
        items.size.value = 36
        items.size.moved()
        check(items.result.font.pixelSize === 36, "slider did not update size")
        items.options.close()
        check(!items.options, "close request was not acknowledged")
        items.scientific.triggered()
        check(items["key-sin"] && items.modes.popup.count === 3, "scientific keypad missing")
        items.programmer.triggered()
        check(!items["key-sin"], "stale scientific key")
        field.text = "F+1"
        field.textEdited()
        items.evaluate.clicked()
        check(items.result.text === "10", "hexadecimal result")
        items.regular.triggered()
        check(items.result.text === "16", "decimal result")
        Qt.exit(0)
    } catch (e) {
        console.error(e, e.stack)
        Qt.exit(1)
    }
})
