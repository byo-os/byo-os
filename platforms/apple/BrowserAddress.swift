import SwiftUI

#if os(iOS)
  private struct URLInput: UIViewRepresentable {
    let state: Browsing
    let text: String
    let request: UUID?
    @Binding var focus: Bool
    final class Coordinator: NSObject, UITextFieldDelegate {
      var owner: URLInput
      var request: UUID?
      init(_ owner: URLInput) {
        self.owner = owner
      }
      @objc func changed(_ field: UITextField) { owner.state.text = field.text ?? "" }
      func textFieldDidBeginEditing(_ field: UITextField) {
        owner.focus = true
        DispatchQueue.main.async {
          if field.isFirstResponder { field.selectAll(nil) }
        }
      }
      func textFieldDidEndEditing(_ field: UITextField) { owner.focus = false }
      func textFieldShouldReturn(_ field: UITextField) -> Bool {
        field.resignFirstResponder()
        owner.state.load()
        return true
      }
    }
    func makeCoordinator() -> Coordinator { Coordinator(self) }
    func makeUIView(context: Context) -> UITextField {
      let field = UITextField()
      field.delegate = context.coordinator
      field.addTarget(
        context.coordinator, action: #selector(Coordinator.changed(_:)), for: .editingChanged)
      field.keyboardType = .URL
      field.returnKeyType = .go
      field.autocapitalizationType = .none
      field.autocorrectionType = .no
      field.smartQuotesType = .no
      field.smartDashesType = .no
      field.clearButtonMode = .whileEditing
      field.placeholder = "Search or enter address"
      field.font = .preferredFont(forTextStyle: .body)
      field.adjustsFontForContentSizeCategory = true
      field.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
      if #unavailable(iOS 26) { field.borderStyle = .roundedRect }
      return field
    }
    func updateUIView(_ field: UITextField, context: Context) {
      let coordinator = context.coordinator
      coordinator.owner = self
      if field.markedTextRange == nil && field.text != text { field.text = text }
      let requested = request != nil && coordinator.request != request
      coordinator.request = request
      if requested || focus != field.isFirstResponder {
        DispatchQueue.main.async { [weak field] in
          guard let field, field.window != nil else { return }
          if requested && coordinator.owner.state.addressRequest == coordinator.request {
            coordinator.owner.state.addressRequest = nil
          }
          if requested || coordinator.owner.focus {
            if !field.isFirstResponder { field.becomeFirstResponder() }
            if requested { field.selectAll(nil) }
          } else {
            field.resignFirstResponder()
          }
        }
      }
    }
  }

  struct BrowserAddress: View {
    @ObservedObject var state: Browsing
    @Binding var focus: Bool
    var body: some View {
      if #available(iOS 26, *) {
        HStack(spacing: 8) {
          if state.isPrivate {
            Image(systemName: "hand.raised.fill").accessibilityLabel("Private Browsing")
          }
          URLInput(state: state, text: state.text, request: state.addressRequest, focus: $focus)
            .frame(maxWidth: .infinity)
        }
        .padding(.horizontal, 14).frame(minHeight: 44)
        .glassEffect(.regular, in: .capsule)
      } else {
        URLInput(state: state, text: state.text, request: state.addressRequest, focus: $focus)
      }
    }
  }
#else
  @available(macOS 15, iOS 18, *)
  private struct AddressInput: View {
    @Binding var text: String
    var focus: FocusState<Bool>.Binding
    let request: UUID?
    @State private var selection: TextSelection?

    private func selectAddress() {
      guard focus.wrappedValue, !text.isEmpty else { return }
      selection = TextSelection(range: text.startIndex..<text.endIndex)
    }
    var body: some View {
      TextField("Search or enter address", text: $text, selection: $selection)
        .focused(focus)
        .task(id: focus.wrappedValue) {
          guard focus.wrappedValue else { return }
          await Task.yield()
          if !Task.isCancelled { selectAddress() }
        }
        .onChange(of: request) { selectAddress() }
    }
  }

  struct BrowserAddress: View {
    @ObservedObject var state: Browsing
    var focus: FocusState<Bool>.Binding
    @ViewBuilder private var input: some View {
      if #available(macOS 15, iOS 18, *) {
        AddressInput(text: $state.text, focus: focus, request: state.addressRequest)
      } else {
        TextField("Search or enter address", text: $state.text).focused(focus)
      }
    }
    var body: some View {
      input.textFieldStyle(.roundedBorder)
        .onExitCommand {
          state.text = (state.web.url ?? state.web.saved?.url)?.absoluteString ?? ""
          focus.wrappedValue = false
        }
        .onChange(of: state.addressRequest) { focus.wrappedValue = true }
        .onSubmit {
          focus.wrappedValue = false
          state.load()
        }
        .autocorrectionDisabled()
    }
  }
#endif
