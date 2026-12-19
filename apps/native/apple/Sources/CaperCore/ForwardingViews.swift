import SwiftUI

#if os(iOS)
struct SharedOriginalView: View {
    let message: ChatMessage
    var isAvailable: (() -> Bool)? = nil
    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                Avatar(name: message.author.name, size: 24, avatarID: message.author.avatarId, picture: message.author.avatarPicture)
                Text(message.author.name).font(CaperTheme.font(13, weight: .bold))
                if message.author.isAdmin { AdminBadge() }
                if message.editedAt != nil && !message.isDeleted { Text("edited").font(CaperTheme.font(10)).foregroundStyle(CaperTheme.muted) }
            }
            // File-only messages carry empty text; hide the empty row.
            if message.isDeleted {
                Text(MessageDeletion.placeholder).font(CaperTheme.font(14)).foregroundStyle(CaperTheme.muted)
            } else if !message.content.text.isEmpty {
                if MessageLinks.segments(in: message.content.text).contains(where: { $0.href != nil }) {
                    FormattedMessageText(source: message.content.text, mentions: message.content.mentions, quoted: true).font(CaperTheme.font(14)).tint(CaperTheme.link)
                        .modifier(MessageLinkPills())
                } else {
                    FormattedMessageText(source: message.content.text, mentions: message.content.mentions, quoted: true).font(CaperTheme.font(14)).textSelection(.enabled)
                }
            }
            if !message.isDeleted, let attachments = message.content.attachments, !attachments.isEmpty {
                // Another conversation's files: shown as delivered, without
                // this timeline's URL refresh or upload progress.
                MessageAttachmentsView(attachments: attachments, chat: nil, isAvailable: isAvailable)
            }
            if !message.isDeleted, let gif = message.content.gif { MessageGifView(gif: gif) }
            ReactionFlowLayout(spacing: 8) {
                ForEach((message.isDeleted ? nil : message.reactions) ?? []) { reaction in
                    HStack(spacing: 4) {
                        EmojiArtworkView(emoji: reaction.emoji, size: 18)
                        Text("\(reaction.authorIds.count)").font(CaperTheme.font(12))
                    }.accessibilityElement(children: .ignore)
                        .accessibilityLabel("\(reaction.emoji), \(reaction.authorIds.count) reactions")
                }
            }
        }.frame(maxWidth: .infinity, alignment: .leading)
    }
}
#endif

#if os(iOS)
struct ForwardCardView: View {
    let message: ChatMessage
    let chat: ChatModel
    let open: () -> Void
    var body: some View {
        if let forward = message.forward {
            VStack(alignment: .leading, spacing: 8) {
                CaperLabel(forward.label, icon: "forward", size: 12).font(CaperTheme.font(11)).foregroundStyle(CaperTheme.muted)
                if let original = forward.message {
                    SharedOriginalView(message: original, isAvailable: {
                        (chat.displayedMessages + chat.pinnedMessages).contains { $0.id == message.id && !$0.isDeleted && $0.forward?.message != nil }
                    })
                    Button("\(original.thread.flatMap { $0.replyCount > 0 ? "\($0.replyCount) \($0.replyCount == 1 ? "reply" : "replies") · " : nil } ?? "")View conversation", action: open)
                        .buttonStyle(CaperSecondaryButton())
                        .accessibilityIdentifier("open-forward-\(message.id)")
                } else { Text("Original conversation unavailable.").foregroundStyle(CaperTheme.muted) }
            }.padding(12).background(CaperTheme.surface, in: RoundedRectangle(cornerRadius: CaperTheme.Radius.card))
                .overlay { RoundedRectangle(cornerRadius: CaperTheme.Radius.card).stroke(CaperTheme.border) }
                // A container: otherwise the card's identifier replaces its
                // children's, hiding "View conversation" from VoiceOver and tests.
                .accessibilityElement(children: .contain)
                .accessibilityIdentifier("forward-card-\(message.id)")
        }
    }
}
#endif

#if os(iOS)
/// Live cards for the message links in a message's text (`MessageLinkCards`):
/// the original with its previews and Jump to message, or a neutral notice
/// when this account can't see it.
struct MessageLinkCardsView: View {
    let message: ChatMessage
    var body: some View {
        ForEach(MessageLinkCards.shared.cards(for: message)) { linked in
            switch linked.card {
            case .unavailable:
                CaperLabel("Message you can\u{2019}t view", icon: "lock", size: 12).font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted)
                    .accessibilityIdentifier("message-link-locked-\(linked.target.messageID)")
            case let .original(original):
                VStack(alignment: .leading, spacing: 8) {
                    CaperLabel("Linked message", icon: "link", size: 12).font(CaperTheme.font(11)).foregroundStyle(CaperTheme.muted)
                    SharedOriginalView(message: original)
                    if !original.isDeleted { MessageEmbedsView(embeds: original.content.embeds ?? []) }
                    Button("Jump to message") { if !SwipeTapGuard.swiping { MessageLinkCards.shared.jump(linked.target) } }
                        .buttonStyle(CaperSecondaryButton())
                        .accessibilityIdentifier("message-link-jump-\(linked.target.messageID)")
                }.padding(12).background(CaperTheme.surface, in: RoundedRectangle(cornerRadius: CaperTheme.Radius.card))
                    .overlay { RoundedRectangle(cornerRadius: CaperTheme.Radius.card).stroke(CaperTheme.border) }
                    .accessibilityElement(children: .contain)
                    .accessibilityIdentifier("message-link-card-\(linked.target.messageID)")
            }
        }
    }
}
#endif

#if os(iOS)
struct ForwardPickerView: View {
    @Environment(\.dismiss) private var dismiss
    let chat: ChatModel
    let message: ChatMessage
    var close: (() -> Void)? = nil
    @State private var destinations: [ForwardDestination]?
    @State private var selected: Set<String> = []
    @State private var search = ""
    @State private var note = ""
    @StateObject private var autocomplete = ComposerAutocompleteController()
    @State private var pending: [(destination: String, key: String)]?
    @State private var confirmed = 0
    @State private var sending = false
    @State private var sendTask: Task<Void, Never>?
    @State private var error: String?
    @State private var attempt = 0
    private var visible: [ForwardDestination] {
        let terms = search.split(whereSeparator: { $0.isWhitespace }).map { $0.hasPrefix("#") ? String($0.dropFirst()) : String($0) }
        return (destinations ?? []).filter { destination in
            terms.allSatisfy { "\(destination.spaceName) \(destination.name)".localizedCaseInsensitiveContains($0) || $0.isEmpty }
        }
    }
    var body: some View {
        VStack(spacing: 0) {
            HStack { Text("Forward message").font(CaperTheme.font(16, weight: .bold)); Spacer(); Button("Close", action: finish) }.padding(16)
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    Text("Shares this conversation, including future edits, reactions and replies. People in the destination can read and forward it.")
                        .font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted)
                    SharedOriginalView(message: message.forward?.message ?? message)
                    TextField("Find a space, channel or DM", text: $search).textFieldStyle(.roundedBorder).disabled(pending != nil)
                    ForEach(visible) { destination in
                        Button {
                            if selected.contains(destination.id) { selected.remove(destination.id) }
                            else { selected.insert(destination.id) }
                        } label: {
                            HStack(spacing: 12) {
                                VStack(alignment: .leading, spacing: 2) {
                                    Text("\(destination.direct ? "" : "# ")\(destination.name)").fontWeight(.bold)
                                    Text(destination.spaceName).font(CaperTheme.font(11)).foregroundStyle(CaperTheme.muted)
                                }
                                Spacer()
                                Image(systemName: selected.contains(destination.id) ? "checkmark.square.fill" : "square")
                                    .foregroundStyle(selected.contains(destination.id) ? CaperTheme.terracottaBright : CaperTheme.muted)
                            }.frame(minHeight: 44)
                                // The whole row toggles, including the gap before the checkbox.
                                .contentShape(Rectangle())
                        }.buttonStyle(.plain).disabled(pending != nil)
                            .accessibilityValue(selected.contains(destination.id) ? "Selected" : "Not selected")
                            .accessibilityIdentifier("forward-destination-\(destination.id)")
                            .modifier(ControlPointer())
                    }
                    if destinations == nil && error == nil { ProgressView("Loading destinations…") }
                    if destinations?.isEmpty == true { Text("Join a channel or start a DM to forward here.") }
                    else if destinations != nil && visible.isEmpty { Text("No matching destinations.") }
                    NativeMessageComposer(text: $note, placeholder: "Add a note (optional)", controller: autocomplete,
                                          mentions: .empty, submit: {}, submitOnReturn: false, editable: pending == nil,
                                          accessibilityID: "forward-note")
                        .padding(6).background(CaperTheme.composer, in: RoundedRectangle(cornerRadius: CaperTheme.Radius.control))
                        .overlay(RoundedRectangle(cornerRadius: CaperTheme.Radius.control).stroke(CaperTheme.border).allowsHitTesting(false))
                    ComposerSuggestionsView(controller: autocomplete)
                    if let error {
                        Text(error).font(CaperTheme.font(12)).foregroundStyle(CaperTheme.error)
                        if destinations == nil { Button("Retry loading") { attempt += 1 } }
                    }
                    Button(sending ? "Forwarding…" : pending == nil ? "Forward (\(selected.count))" : "Retry forwards (\(selected.count))") {
                        guard !selected.isEmpty, !sending else { return }
                        let intent = pending ?? (destinations ?? []).filter { selected.contains($0.id) }.map { (destination: $0.id, key: UUID().uuidString.lowercased()) }
                        let text = note.trimmingCharacters(in: .whitespacesAndNewlines)
                        pending = intent; sending = true; error = nil
                        sendTask = Task { @MainActor in
                            defer { sending = false }
                            do {
                                for next in intent {
                                    try Task.checkCancellation()
                                    try await chat.forward(message: message, destinationID: next.destination, key: next.key, text: text)
                                    confirmed += 1
                                    selected.remove(next.destination)
                                    pending?.removeFirst()
                                }
                                finish()
                            } catch is CancellationError { }
                            catch {
                                let rejected = (error as? APIError).map { [400, 401, 403, 404, 409, 422].contains($0.status) } ?? false
                                if rejected { pending = nil }
                                let outcome = rejected ? "Remaining forwards not sent." : confirmed > 0 ? "The rest may not have sent." : "May not have sent."
                                let detail = (error as? APIError)?.message ?? error.localizedDescription
                                self.error = "\(confirmed > 0 ? "Forwarded to \(confirmed) \(confirmed == 1 ? "destination" : "destinations"). " : "")\(outcome)\(detail.isEmpty ? "" : " \(detail)")\(rejected ? "" : " Retry to make sure it arrives.")"
                            }
                        }
                    }.buttonStyle(CaperPrimaryButton()).disabled(selected.isEmpty || sending || note.unicodeScalars.count > 4000)
                }.padding(16)
            }
        }.background(CaperTheme.raised).foregroundStyle(CaperTheme.text)
            .frame(idealWidth: 460, idealHeight: 560)
            // A sheet: only it can present the viewer over itself.
            .modifier(MediaViewerHost())
            .onDisappear { sendTask?.cancel() }
            .task(id: attempt) {
                do { destinations = try await chat.forwardDestinations().sorted { "\($0.spaceName) \($0.name)" < "\($1.spaceName) \($1.name)" }; error = nil }
                catch is CancellationError { }
                catch { self.error = error.localizedDescription }
            }
    }

    private func finish() { if let close { close() } else { dismiss() } }
}
#endif

#if os(iOS)
struct ForwardConversationView: View {
    @Environment(\.dismiss) private var dismiss
    let chat: ChatModel
    let messageID: String
    var close: (() -> Void)? = nil
    @State private var conversation: ForwardConversationHistory?
    @State private var oldest: String?
    @State private var pages = 1
    @State private var loading = false
    @State private var error: String?
    @State private var attempt = 0
    private var message: ChatMessage? { (chat.displayedMessages + chat.pinnedMessages).first { $0.id == messageID } }
    private var available: Bool { message?.isDeleted == false && message?.forward?.message != nil }
    private var root: ChatMessage? { guard available else { return nil }; if let conversation { return conversation.root } else if error == nil { return message?.forward?.message } else { return nil } }
    var body: some View {
        VStack(spacing: 0) {
            HStack { Text("Forwarded conversation").font(CaperTheme.font(16, weight: .bold)); Spacer(); Button("Close", action: finish) }.padding(16)
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    if let root {
                        SharedOriginalView(message: root, isAvailable: { available })
                        let count = conversation?.root?.thread?.replyCount ?? conversation?.messages.count ?? 0
                        if count > 0 { Text("\(count) \(count == 1 ? "reply" : "replies")").font(CaperTheme.font(13, weight: .bold)) }
                        if conversation?.hasMore == true { Button("Load older replies") { pages += 1 }.disabled(loading) }
                        ForEach(conversation?.messages ?? []) { SharedOriginalView(message: $0, isAvailable: { available }) }
                        if conversation?.messages.isEmpty == true { Text("No replies yet.") }
                    } else if !loading && error == nil { Text("Original conversation unavailable.") }
                    if let error {
                        Text(error).foregroundStyle(CaperTheme.error)
                        Button("Retry") { attempt += 1 }
                    }
                }.padding(16).frame(maxWidth: .infinity, alignment: .leading)
            }
        }.background(CaperTheme.raised).foregroundStyle(CaperTheme.text).frame(idealWidth: 520, idealHeight: 560)
            // A sheet: only it can present the viewer over itself.
            .modifier(MediaViewerHost())
            .onChange(of: available) { _, value in if !value { finish() } }
            .task(id: "\(message?.forward?.seq ?? "0"):\(pages):\(attempt)") {
                guard available, let message else { conversation = nil; finish(); return }
                loading = true; error = nil
                defer { loading = false }
                do {
                    var fresh = try await chat.forwardedConversation(message: message)
                    var loaded = 1
                    while fresh.hasMore, let first = fresh.messages.first,
                          loaded < pages || oldest.map({ (try? Sequence.compare(first.seq, $0)) == .orderedDescending }) == true {
                        let earlier = try await chat.forwardedConversation(message: message, before: first.seq)
                        if earlier.messages.isEmpty { fresh.hasMore = false; break }
                        fresh.messages = earlier.messages + fresh.messages; fresh.hasMore = earlier.hasMore; loaded += 1
                    }
                    try Task.checkCancellation()
                    oldest = fresh.messages.first?.seq; conversation = fresh
                } catch is CancellationError { }
                catch { conversation = nil; self.error = error.localizedDescription }
            }
    }

    private func finish() { if let close { close() } else { dismiss() } }
}
#endif
