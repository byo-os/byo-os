import SwiftUI

/// The value of a picker, which is none until someone has chosen one
@MainActor private func selection(_ widget: Widget, _ chosen: String?, _ act: Act)
  -> Binding<String?>
{
  let now: String? = chosen ?? widget.props["value"]
  return Binding<String?>(
    get: { now },
    set: { (new: String?) in
      if let new = new, new != now { act.change("value", new) }
    })
}

struct SegmentedWidget: View {
  let widget: Widget
  let chosen: String?
  let act: Act

  var body: some View {
    Picker(selection: selection(widget, chosen, act)) {
      ForEach(widget.choices(withSeparators: false)) { (choice: Choice) in
        Text(verbatim: choice.label).tag(Optional<String>(choice.value))
      }
    } label: {
      Text(verbatim: widget.spoken)
    }
    .pickerStyle(.segmented)
    .labelsHidden()
  }
}

struct RadioWidget: View {
  let widget: Widget
  let chosen: String?
  let act: Act

  #if os(macOS)
    var body: some View {
      if widget.has("inline") {
        picker.horizontalRadioGroupLayout()
      } else {
        picker
      }
    }

    private var picker: some View {
      Picker(selection: selection(widget, chosen, act)) {
        ForEach(widget.choices(withSeparators: false)) { (choice: Choice) in
          Text(verbatim: choice.label).tag(Optional<String>(choice.value))
        }
      } label: {
        Text(verbatim: widget.spoken)
      }
      .pickerStyle(.radioGroup)
      .labelsHidden()
    }
  #else
    // iOS has no radio buttons. Its own lists have a checkmark at the one that is chosen, and next to each other, it is a
    // segmented control.
    var body: some View {
      if widget.has("inline") {
        SegmentedWidget(widget: widget, chosen: chosen, act: act)
      } else {
        VStack(alignment: .leading, spacing: 0) {
          ForEach(widget.choices(withSeparators: false)) { (choice: Choice) in row(choice) }
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text(verbatim: widget.spoken))
      }
    }

    private func row(_ choice: Choice) -> some View {
      let isChosen: Bool = (chosen ?? widget.props["value"]) == choice.value
      return Button(action: { if !isChosen { act.change("value", choice.value) } }) {
        HStack {
          Text(verbatim: choice.label).foregroundStyle(Color.primary)
          Spacer(minLength: 16)
          Image(systemName: "checkmark")
            .fontWeight(.semibold)
            .foregroundStyle(Color.accentColor)
            .opacity(isChosen ? 1 : 0)
            .accessibilityHidden(true)
        }
        .frame(minHeight: 44)
        .contentShape(Rectangle())
      }
      .buttonStyle(.plain)
      .accessibilityAddTraits(isChosen ? .isSelected : [])
    }
  #endif
}

#if os(iOS)
  struct SelectWidget: View {
    let widget: Widget
    let chosen: String?
    let act: Act

    var body: some View {
      #if compiler(>=6.2)
        if #available(iOS 26, *), widget.text("variant") == "bubble" {
          menu.buttonStyle(.glass)
        } else {
          menu.buttonStyle(.bordered)
        }
      #else
        menu.buttonStyle(.bordered)
      #endif
    }

    private var menu: some View {
      let choices: [Choice] = widget.choices(withSeparators: true)
      let value: String? = chosen ?? widget.props["value"]
      let current: Choice? = choices.first { !$0.isSeparator && $0.value == value }
      return Menu {
        ForEach(choices) { (choice: Choice) in entry(choice, isChosen: choice.id == current?.id) }
      } label: {
        HStack {
          if let name = current?.symbol { Image(systemName: name) }
          Text(verbatim: current?.label ?? widget.text("placeholder")).lineLimit(1)
          Spacer(minLength: 4)
          Image(systemName: "chevron.up.chevron.down").imageScale(.small)
        }
      }
      .frame(width: act.item == nil ? widget.number("width").map { CGFloat($0) } : nil)
      .accessibilityLabel(Text(verbatim: widget.spoken))
      .accessibilityValue(Text(verbatim: current?.label ?? ""))
    }

    @ViewBuilder private func entry(_ choice: Choice, isChosen: Bool) -> some View {
      if choice.isSeparator {
        Divider()
      } else {
        // In a menu, this has a checkmark.
        Toggle(isOn: chooses(choice, isChosen)) {
          if let name = choice.symbol {
            Label { Text(verbatim: choice.label) } icon: { Image(systemName: name) }
          } else {
            Text(verbatim: choice.label)
          }
        }
      }
    }

    private func chooses(_ choice: Choice, _ isChosen: Bool) -> Binding<Bool> {
      Binding<Bool>(
        get: { isChosen },
        set: { (_: Bool) in if !isChosen { act.change("value", choice.value) } })
    }
  }
#endif
