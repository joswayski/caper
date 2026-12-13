import AppKit
import XCTest
@testable import CaperCore

@MainActor final class NavigationSidebarTests: XCTestCase {
    func testActivityEntryRetainsFocusAndUpdatesUnreadWithoutAcknowledging() async throws {
        _ = NSApplication.shared
        let configuration = URLSessionConfiguration.ephemeral
        configuration.protocolClasses = [NavigationSidebarURLProtocol.self]
        let session = URLSession(configuration: configuration)
        defer { session.invalidateAndCancel() }
        let model = AppModel(api: APIClient(baseURL: URL(string: "https://caper.invalid")!, session: session))
        model.account = Account(id: "owner", username: "owner", displayName: "Owner")
        model.activityUnread = 17
        model.detail = SpaceDetail(space: Space(id: "space", name: "Fixture", ownerId: "owner"), channels: (0..<29).map {
            Channel(id: "channel-\($0)", spaceId: "space", name: "Channel \($0)", private: false)
        }, members: [])
        let directs = (0..<17).map {
            DirectMessageConversation(id: "direct-\($0)", peer: DirectMessagePeer(id: "peer-\($0)", username: "peer\($0)", displayName: "Person \($0)"),
                lastSeq: "9", readSeq: "0", unreadCount: 5)
        }
        func notes(_ count: Int?) -> DirectMessageConversation {
            DirectMessageConversation(id: "notes", peer: DirectMessagePeer(id: "owner", username: "owner", displayName: "Owner"),
                lastSeq: "500", readSeq: count == 0 ? "500" : "0", unreadCount: count)
        }
        model.directMessages = [notes(0)] + directs
        model.chat.setBlockedAuthors(["peer-2"])
        await model.loadNotificationSettings()
        let preference = "caper.channelSidebarChannelsShare"
        let previousShare = UserDefaults.standard.object(forKey: preference)
        UserDefaults.standard.set(0.5, forKey: preference)
        defer {
            if let previousShare { UserDefaults.standard.set(previousShare, forKey: preference) }
            else { UserDefaults.standard.removeObject(forKey: preference) }
        }
        let sidebar = NavigationSidebar(model: model)
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 340, height: 600), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false; window.contentView = sidebar
        defer { window.close() }
        var opens = 0
        sidebar.showActivity = { opens += 1 }
        sidebar.layoutSubtreeIfNeeded()
        func descendants(_ view: NSView) -> [NSView] { [view] + view.subviews.flatMap(descendants) }
        func control(_ id: String) -> NSButton? {
            descendants(sidebar).compactMap { $0 as? NSButton }.first { $0.accessibilityIdentifier() == id }
        }
        func entry() -> NSButton? {
            control("activity-inbox")
        }
        let channelsScroll = try XCTUnwrap(descendants(sidebar).first { $0.accessibilityIdentifier() == "sidebar-channels-scroll" } as? NSScrollView)
        let directScroll = try XCTUnwrap(descendants(sidebar).first { $0.accessibilityIdentifier() == "sidebar-direct-scroll" } as? NSScrollView)
        XCTAssertFalse(channelsScroll === directScroll)
        XCTAssertEqual(channelsScroll.accessibilityLabel(), "Channels")
        XCTAssertEqual(directScroll.accessibilityLabel(), "Direct messages")
        XCTAssertGreaterThan(try XCTUnwrap(channelsScroll.documentView).bounds.height, channelsScroll.contentSize.height + 137)
        XCTAssertGreaterThan(try XCTUnwrap(directScroll.documentView).bounds.height, directScroll.contentSize.height + 31)
        channelsScroll.contentView.scroll(to: NSPoint(x: 0, y: 137))
        channelsScroll.reflectScrolledClipView(channelsScroll.contentView)
        XCTAssertEqual(directScroll.contentView.bounds.origin, .zero, "Scrolling Channels must not move Direct messages")
        directScroll.contentView.scroll(to: NSPoint(x: 0, y: 31))
        directScroll.reflectScrolledClipView(directScroll.contentView)
        func assertScrollOrigins() {
            XCTAssertTrue(descendants(sidebar).first { $0.accessibilityIdentifier() == "sidebar-channels-scroll" } === channelsScroll)
            XCTAssertTrue(descendants(sidebar).first { $0.accessibilityIdentifier() == "sidebar-direct-scroll" } === directScroll)
            XCTAssertEqual(channelsScroll.contentView.bounds.origin, NSPoint(x: 0, y: 137))
            XCTAssertEqual(directScroll.contentView.bounds.origin, NSPoint(x: 0, y: 31))
        }
        assertScrollOrigins()
        let button = try XCTUnwrap(entry())
        XCTAssertEqual(button.accessibilityLabel(), "Notifications")
        XCTAssertEqual(button.accessibilityValue() as? String, "17 unread")
        XCTAssertTrue(window.makeFirstResponder(button))
        button.performClick(nil)
        XCTAssertEqual(opens, 1)
        XCTAssertEqual(model.activityUnread, 17, "Opening the inbox is not a mark-read action")
        for unread in [0, 2] {
            model.activityUnread = unread
            let updated = expectation(for: NSPredicate { _, _ in
                MainActor.assumeIsolated { entry()?.accessibilityValue() as? String == "\(unread) unread" }
            }, evaluatedWith: sidebar)
            await fulfillment(of: [updated], timeout: 3)
            sidebar.frame.size.width = 280
            sidebar.layoutSubtreeIfNeeded()
            assertScrollOrigins()
            XCTAssertTrue(entry() === button)
            XCTAssertTrue(window.firstResponder === button, "An unread refresh must not replace the keyboard-focused entry")
            XCTAssertEqual(button.accessibilityLabel(), "Notifications")
            let visibleCounts = try XCTUnwrap(button.superview).subviews.compactMap { $0 as? NSTextField }
            XCTAssertEqual(visibleCounts.map(\.stringValue), [unread > 0 ? String(unread) : ""])
            XCTAssertTrue(visibleCounts.allSatisfy { !$0.isAccessibilityElement() })
            XCTAssertTrue(visibleCounts.allSatisfy { $0.frame.minX >= 0 && $0.frame.maxX <= button.frame.maxX })
        }
        button.performClick(nil)
        XCTAssertEqual(opens, 2)
        XCTAssertEqual(model.activityUnread, 2)

        func labels(_ button: NSButton) throws -> [NSTextField] {
            try XCTUnwrap(button.superview).subviews.compactMap { $0 as? NSTextField }.filter { !$0.isHiddenOrHasHiddenAncestor }
        }
        let selfNotes = try XCTUnwrap(control("dm-self"))
        XCTAssertEqual(selfNotes.accessibilityLabel(), "Owner, you")
        XCTAssertEqual(try labels(selfNotes).map(\.stringValue), ["Owner", "you"])
        let initial = try XCTUnwrap(descendants(try XCTUnwrap(selfNotes.superview)).compactMap { $0 as? NSTextField }
            .first { $0.stringValue == "O" && !$0.isHiddenOrHasHiddenAncestor })
        XCTAssertFalse(initial.isAccessibilityElement(), "The self avatar is decorative, not a second focus stop")
        XCTAssertGreaterThan(initial.bounds.width, 0)
        for (id, value, visibleLabels) in [("direct-0", "5 unread messages", ["Person 0", "5"]),
            ("direct-1", "Muted", ["Person 1"]), ("direct-2", "", ["Person 2"])] {
            let row = try XCTUnwrap(control("dm-\(id)"))
            XCTAssertEqual(row.accessibilityValue() as? String, value)
            XCTAssertEqual(try labels(row).map(\.stringValue), visibleLabels, "Muted/blocked peers must not display an unread badge")
        }
        XCTAssertTrue(window.makeFirstResponder(selfNotes))
        let states: [(Int?, String?, String, Bool)] = [
            (99, "99", "Selected, 99 unread messages", false), (120, "99+", "Selected, 120 unread messages", true),
            (nil, "", "Selected, Unread activity", false), (0, nil, "", false),
        ]
        for (count, badge, value, busy) in states {
            model.directMessages = [notes(count)] + directs
            model.selectedDirectMessageID = count == 0 ? nil : "notes"
            model.busy = busy
            let updated = expectation(for: NSPredicate { _, _ in
                MainActor.assumeIsolated { control("dm-self")?.accessibilityValue() as? String == value && control("dm-self")?.isEnabled == !busy }
            }, evaluatedWith: sidebar)
            await fulfillment(of: [updated], timeout: 3)
            sidebar.layoutSubtreeIfNeeded()
            XCTAssertTrue(control("dm-self") === selfNotes)
            XCTAssertTrue(window.firstResponder === selfNotes, "Selection, unread and busy updates must retain the same focused button")
            XCTAssertEqual(selfNotes.isEnabled, !busy)
            XCTAssertEqual(selfNotes.accessibilityLabel(), "Owner, you")
            let visibleLabels = try labels(selfNotes)
            XCTAssertEqual(visibleLabels.map(\.stringValue), ["Owner", "you"] + (badge.map { [$0] } ?? []))
            XCTAssertTrue(visibleLabels.allSatisfy { !$0.isAccessibilityElement() })
            assertScrollOrigins()
        }
        let divider = try XCTUnwrap(descendants(sidebar).first { $0.accessibilityIdentifier() == "sidebar-sections-resize" })
        XCTAssertEqual(divider.accessibilityRole(), .slider)
        let channelHeight = channelsScroll.frame.height, directHeight = directScroll.frame.height
        XCTAssertTrue(divider.accessibilityPerformIncrement())
        sidebar.layoutSubtreeIfNeeded()
        XCTAssertGreaterThan(channelsScroll.frame.height, channelHeight)
        XCTAssertLessThan(directScroll.frame.height, directHeight)
        assertScrollOrigins()
        XCTAssertTrue(divider.accessibilityPerformDecrement())
        sidebar.layoutSubtreeIfNeeded()
        XCTAssertEqual(channelsScroll.frame.height, channelHeight, accuracy: 0.5)
        XCTAssertEqual(directScroll.frame.height, directHeight, accuracy: 0.5)
        assertScrollOrigins()
        XCTAssertTrue(control("dm-self") === selfNotes)
        XCTAssertTrue(window.firstResponder === selfNotes, "Resizing the lists must not detach the focused row")
    }

    func testVoiceCardPreservesFocusAndLiveRowWhenChannelsCollapse() async throws {
        // B1 nested presence sub-row caps compact faces at 3 (+N overflow) and A2
        // attaches the active call drawer inside accountPanel with zero duplicate
        // Mute/Deafen controls on macOS.
        for scrollerStyle in [NSScroller.Style.overlay, .legacy] {
            try await checkVoiceCard(scrollerStyle: scrollerStyle)
        }
    }

    private func checkVoiceCard(scrollerStyle: NSScroller.Style) async throws {
        _ = NSApplication.shared
        let model = AppModel(api: APIClient(baseURL: URL(string: "https://caper.invalid")!))
        let text = Channel(id: "text", spaceId: "space", name: "general", private: false)
        let call = Channel(id: "call", spaceId: "space", name: "design", private: false)
        let room = Channel(id: "room", spaceId: "space", name: "lounge", private: false)
        model.detail = SpaceDetail(space: Space(id: "space", name: "Fixture", ownerId: "owner"), channels: [text, call, room], members: [])
        model.selectedChannelID = text.id
        await model.voicePresence.watch(spaceID: "space", channels: [room], demo: false)
        defer { model.voicePresence.revoke(channelID: room.id) }
        model.voicePresence.receive(["type": "snapshot", "revision": 1, "participants": (0..<7).map {
            ["id": "guest-\($0)", "name": "Guest \($0)", "muted": false, "deafened": false] as [String: Any]
        }], generation: 1, channelID: room.id)
        let data = try JSONSerialization.data(withJSONObject: (0..<12).map {
            ["id": "person-\($0)", "name": "Person \($0)", "muted": false, "deafened": false, "tracks": []] as [String: Any]
        })
        model.voice.displayRosterPreview(context: VoiceContext(channelID: call.id, channelName: call.name, spaceID: "space", spaceName: "Fixture"),
            selfID: "person-3", participants: try JSONDecoder().decode([VoiceParticipant].self, from: data), speaking: ["person-11"])
        let sidebar = NavigationSidebar(model: model)
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 344, height: 600), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false; window.contentView = sidebar
        defer { model.leaveVoice(); window.close() }
        func visible(_ view: NSView) -> [NSView] {
            view.isHiddenOrHasHiddenAncestor ? [] : [view] + view.subviews.flatMap(visible)
        }
        func button(_ id: String) -> NSButton? {
            visible(sidebar).compactMap { $0 as? NSButton }.first { $0.accessibilityIdentifier() == id }
        }
        let scrollViews = visible(sidebar).compactMap { $0 as? NSScrollView }
        XCTAssertEqual(scrollViews.count, 3, "Configure the fixture's rail, Channels and Direct messages scroll views")
        func layoutSidebar() {
            // AppKit can change styles while this async test awaits. Configure
            // only these fixture views at each checkpoint, never user defaults.
            for scroll in scrollViews { scroll.scrollerStyle = scrollerStyle }
            sidebar.layoutSubtreeIfNeeded()
            for scroll in scrollViews {
                XCTAssertEqual(scroll.scrollerStyle, scrollerStyle, "Requested style must apply after layout")
            }
        }
        layoutSidebar()
        // B1 nested presence sub-row shows up to 3 compact faces + "+N" overflow.
        XCTAssertEqual(visible(sidebar).filter { $0.accessibilityIdentifier().hasPrefix("voice-face-") }.count, 3, "\(scrollerStyle), width 344")
        let callMore = try XCTUnwrap(visible(sidebar).first { $0.accessibilityIdentifier() == "voice-faces-more" } as? NSTextField)
        XCTAssertEqual(callMore.stringValue, "+9")
        XCTAssertEqual(callMore.accessibilityLabel(), "9 more in the call")
        let roomMore = try XCTUnwrap(visible(sidebar).first { $0.accessibilityIdentifier() == "room-faces-more" } as? NSTextField)
        XCTAssertEqual(roomMore.stringValue, "+4")
        XCTAssertEqual(roomMore.accessibilityLabel(), "4 more in the room")
        XCTAssertNil(button("room-faces-more"), "Other-room overflow is a passive label, not a call action")
        XCTAssertTrue(roomMore.accessibilityCustomActions()?.isEmpty ?? true, "Other-room overflow must not offer volume or everyone actions")
        XCTAssertNil(roomMore.toolTip, "Read-only occupants must not advertise call controls")
        let ownFace = try XCTUnwrap(button("voice-face-person-3"))
        let firstRemote = try XCTUnwrap(button("voice-face-person-0"))
        XCTAssertEqual(ownFace.accessibilityCustomActions()?.map(\.name), ["Your audio settings"])
        XCTAssertEqual(firstRemote.accessibilityCustomActions()?.map(\.name), ["Volume"])
        XCTAssertLessThan(ownFace.frame.minX, firstRemote.frame.minX, "Self leads join order, not speaking order")

        // A2 attached voice drawer has no duplicate Mute/Deafen on macOS; permanent
        // controls live directly beneath it in accountPanel.
        XCTAssertNil(button("voice-call-mute"), "macOS attached drawer must not duplicate Mute")
        XCTAssertNil(button("voice-call-deafen"), "macOS attached drawer must not duplicate Deafen")
        let drawerChannel = try XCTUnwrap(button("voice-call-channel"))
        XCTAssertEqual(drawerChannel.accessibilityLabel(), "#design", "Same-space call hides redundant space subtitle")
        let othersStrip = try XCTUnwrap(button("voice-drawer-others"))
        XCTAssertFalse(othersStrip.accessibilityLabel()?.contains("Person 3") ?? false, "Others strip excludes self")

        let deafen = try XCTUnwrap(button("deafen-toggle"))
        XCTAssertTrue(window.makeFirstResponder(deafen))
        deafen.performClick(nil)
        let deafened = expectation(for: NSPredicate { _, _ in
            MainActor.assumeIsolated { button("deafen-toggle")?.accessibilityValue() as? String == "Deafened" }
        }, evaluatedWith: sidebar)
        await fulfillment(of: [deafened], timeout: 3)
        layoutSidebar()
        XCTAssertTrue(window.firstResponder === deafen, "A voice update must not replace the focused control")
        XCTAssertTrue(model.voice.muted, "Deafen keeps the transport's mute semantics")
        XCTAssertEqual(model.selectedChannelID, text.id, "Call controls do not move the conversation")
        XCTAssertTrue(button("voice-face-person-3") === ownFace)
        for width in [CGFloat(220), 370, 440] {
            sidebar.frame.size.width = 60 + width
            layoutSidebar()
            XCTAssertTrue(window.firstResponder === deafen, "Resizing must preserve the focused call control")
            XCTAssertTrue(button("voice-face-person-3") === ownFace)
            XCTAssertEqual(model.selectedChannelID, text.id)
            for control in visible(sidebar).compactMap({ $0 as? NSButton }) {
                let frame = control.convert(control.bounds, to: sidebar)
                XCTAssertGreaterThanOrEqual(frame.minX, 0, control.accessibilityIdentifier())
                XCTAssertLessThanOrEqual(frame.maxX, sidebar.bounds.width, control.accessibilityIdentifier())
                XCTAssertGreaterThan(frame.width, 0, control.accessibilityIdentifier())
            }
            let railButton = try XCTUnwrap(button("create-space"))
            XCTAssertEqual(railButton.convert(railButton.bounds, to: sidebar).midX, 30, "Resizing does not stretch the 60-point space rail")
        }
        try XCTUnwrap(button("channels-toggle")).performClick(nil)
        layoutSidebar()
        XCTAssertNil(button("channel-text"))
        XCTAssertNotNil(button("channel-call"), "Collapsing Channels must not hide its live call")
        XCTAssertNotNil(button("voice-call-leave"), "Attached voice drawer stays visible when Channels collapses")
        try XCTUnwrap(button("voice-call-leave")).performClick(nil)
        XCTAssertEqual(model.voice.phase, .idle)
        XCTAssertEqual(model.selectedChannelID, text.id)
        await model.voicePresence.stop()
    }

    func testElsewhereCallStaysInAttachedDrawerWithoutReplacingSelectedChat() throws {
        _ = NSApplication.shared
        let model = AppModel(api: APIClient(baseURL: URL(string: "https://caper.invalid")!))
        let channel = Channel(id: "text", spaceId: "space", name: "general", private: false)
        model.detail = SpaceDetail(space: Space(id: "space", name: "Fixture", ownerId: "owner"), channels: [channel], members: [])
        model.selectedChannelID = channel.id
        CaperRuntime.showVoiceRosterPreview(model, environment: ["CAPER_TEST_MODE": "parity", "CAPER_UI_FIXTURE": "voice-elsewhere", "CAPER_API_BASE_URL": "http://127.0.0.1:3001"])
        defer { model.leaveVoice() }
        let sidebar = NavigationSidebar(model: model)
        sidebar.frame = NSRect(x: 0, y: 0, width: 344, height: 600)
        sidebar.layoutSubtreeIfNeeded()
        func descendants(_ view: NSView) -> [NSView] { [view] + view.subviews.flatMap(descendants) }
        let card = try XCTUnwrap(descendants(sidebar).first { $0.accessibilityIdentifier() == "voice-call-card" })
        let heading = try XCTUnwrap(descendants(sidebar).compactMap { $0 as? NSButton }.first { $0.accessibilityIdentifier() == "channels-toggle" })
        let account = try XCTUnwrap(descendants(sidebar).compactMap { $0 as? NSButton }.first { $0.accessibilityIdentifier() == "account-profile" })
        XCTAssertGreaterThanOrEqual(card.convert(card.bounds, to: sidebar).minY, heading.convert(heading.bounds, to: sidebar).maxY,
                                    "Active call lives in the attached drawer above the account row, not above Channels")
        XCTAssertLessThanOrEqual(card.convert(card.bounds, to: sidebar).maxY, account.convert(account.bounds, to: sidebar).minY)
        let callChannel = try XCTUnwrap(descendants(sidebar).compactMap { $0 as? NSButton }.first { $0.accessibilityIdentifier() == "voice-call-channel" })
        XCTAssertTrue(callChannel.accessibilityLabel()?.contains("TEST FIXTURE Elsewhere") == true,
                      "Elsewhere call shows its space name in the attached drawer")
        heading.performClick(nil); sidebar.layoutSubtreeIfNeeded()
        XCTAssertFalse(card.isHidden)
        XCTAssertEqual(model.selectedChannelID, channel.id)
        XCTAssertEqual(model.voice.context?.channelID, "fixture-elsewhere-lobby")
    }

    func testChannelNamesIncludePrivacyAndBrowseStatusAcrossRefreshes() async throws {
        _ = NSApplication.shared
        let configuration = URLSessionConfiguration.ephemeral
        configuration.protocolClasses = [NavigationSidebarURLProtocol.self]
        let session = URLSession(configuration: configuration)
        defer { session.invalidateAndCancel() }
        let model = AppModel(api: APIClient(baseURL: URL(string: "https://caper.invalid")!, session: session))
        model.selectedSpaceID = "space"
        model.selectedChannelID = "planning"
        model.account = Account(id: "owner", username: "owner", displayName: "Owner", debugEnabled: false)
        await model.loadNotificationSettings()
        await model.refreshUnreadSpaces()
        XCTAssertTrue(model.channelUnread("planning"))
        XCTAssertTrue(model.notificationsMuted(.channel(spaceID: "space", channelID: "planning")))
        let space = Space(id: "space", name: "Example", ownerId: "owner")
        func channels(planningPrivate: Bool) -> [Channel] {
            [Channel(id: "general", spaceId: "space", name: "general", private: !planningPrivate),
             Channel(id: "planning", spaceId: "space", name: "planning", private: planningPrivate),
             Channel(id: "ideas", spaceId: "space", name: "ideas", private: !planningPrivate, joined: false),
             Channel(id: "drafts", spaceId: "space", name: "drafts", private: planningPrivate, joined: false)]
        }
        model.detail = SpaceDetail(space: space, channels: channels(planningPrivate: true), members: [])
        let sidebar = NavigationSidebar(model: model)
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 344, height: 600),
            styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false; window.contentView = sidebar
        defer { window.close() }
        sidebar.layoutSubtreeIfNeeded()
        func descendants(_ view: NSView) -> [NSView] { [view] + view.subviews.flatMap(descendants) }
        func button(_ identifier: String) -> NSButton? {
            descendants(sidebar).compactMap { $0 as? NSButton }.first { $0.accessibilityIdentifier() == identifier }
        }
        func assertRows(planningPrivate: Bool, browsing: Bool) throws {
            for channel in channels(planningPrivate: planningPrivate) {
                let selected = channel.id == "planning"
                let name = channel.name + (channel.private ? ", private" : "")
                // Browse replaces the joined list rather than repeating it.
                if browsing { XCTAssertNil(button("channel-\(channel.id)"), "Browse lists each channel once") }
                for prefix in browsing ? ["browse-channel"] : ["channel"] {
                    if prefix == "channel", !channel.joined {
                        XCTAssertNil(button("\(prefix)-\(channel.id)"), "Previews must not appear in joined navigation")
                        continue
                    }
                    let row = try XCTUnwrap(button("\(prefix)-\(channel.id)"))
                    let status = channel.joined ? "Joined" : "Not joined"
                    XCTAssertEqual(row.accessibilityLabel(), prefix == "browse-channel" && channel.private ? "\(name), \(status)" : name)
                    XCTAssertEqual(row.title, channel.name + (selected ? "  •" : ""), "Privacy belongs in the accessible name, not the visible title")
                    XCTAssertEqual(row.accessibilityValue() as? String, selected ? "Selected, Unread activity, Muted" : "")
                    let image = try XCTUnwrap(row.image)
                    let symbol = try XCTUnwrap(NSImage(systemSymbolName: channel.private ? "lock" : "number", accessibilityDescription: nil))
                    XCTAssertEqual(image.tiffRepresentation, symbol.tiffRepresentation)
                    if prefix == "browse-channel" {
                        XCTAssertEqual(row.accessibilityHelp(), status)
                        // Only joined channels carry a visible tag.
                        let tags = try XCTUnwrap(row.superview).subviews.compactMap { $0 as? NSTextField }.map(\.stringValue)
                        XCTAssertEqual(tags.contains("Joined"), channel.joined)
                    }
                }
            }
        }
        try assertRows(planningPrivate: true, browsing: false)

        // Enter Browse through the real space menu, without reaching into the
        // sidebar's private browsing flag or NavigationRow implementation.
        try XCTUnwrap(button("selected-space-name")).performClick(nil)
        let menu = try XCTUnwrap(CaperMenu.current, "The space name opens a Caper menu")
        XCTAssertTrue(menu.titles.contains("Browse channels"))
        XCTAssertGreaterThan(menu.frame.width, 150, "The menu is sized to its rows, not its panel's empty starting frame")
        XCTAssertGreaterThan(menu.frame.height, 32)
        XCTAssertTrue(menu.perform("Browse channels"))
        XCTAssertNil(CaperMenu.current, "Choosing an item closes the menu")
        sidebar.layoutSubtreeIfNeeded()
        XCTAssertFalse(try XCTUnwrap(descendants(sidebar).compactMap { $0 as? NSSearchField }.first).isHidden)
        try assertRows(planningPrivate: true, browsing: true)

        // Same IDs, both directions: this must also refresh any retained rows,
        // remove stale privacy suffixes, and never accumulate duplicate suffixes.
        for planningPrivate in [false, true] {
            model.detail = SpaceDetail(space: space, channels: channels(planningPrivate: planningPrivate), members: [])
            let expected = planningPrivate ? "planning, private, Joined" : "planning"
            let refreshed = expectation(for: NSPredicate { _, _ in
                MainActor.assumeIsolated { button("browse-channel-planning")?.accessibilityLabel() == expected }
            }, evaluatedWith: sidebar)
            await fulfillment(of: [refreshed], timeout: 3)
            try assertRows(planningPrivate: planningPrivate, browsing: true)
        }
    }

    func testRequestNavigationKeepsFocusDuringSelectionRefresh() async throws {
        _ = NSApplication.shared
        let model = AppModel(api: APIClient(baseURL: URL(string: "https://caper.invalid")!))
        model.directMessages = [DirectMessageConversation(id: "request", peer: DirectMessagePeer(id: "jordan", username: "jordan", displayName: "Jordan"),
            lastSeq: "1", readSeq: "0", status: .incoming)]
        model.showingMessageRequests = true
        let sidebar = NavigationSidebar(model: model)
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 344, height: 600),
            styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false; window.contentView = sidebar
        defer { window.close() }
        sidebar.layoutSubtreeIfNeeded()
        func descendants(_ view: NSView) -> [NSView] { [view] + view.subviews.flatMap(descendants) }
        func request() -> NSButton? {
            descendants(sidebar).compactMap { $0 as? NSButton }.first { $0.accessibilityIdentifier() == "message-request-request" }
        }
        let button = try XCTUnwrap(request())
        XCTAssertTrue(window.makeFirstResponder(button))
        model.selectedDirectMessageID = "request"
        let selected = expectation(for: NSPredicate { _, _ in
            MainActor.assumeIsolated { request()?.accessibilityValue() as? String == "Selected" }
        }, evaluatedWith: sidebar)
        await fulfillment(of: [selected], timeout: 3)
        XCTAssertTrue(window.firstResponder === button, "Opening a request must not detach its focused navigation control")
    }

    func testCreateSpaceKeepsKeyboardFocusWhenNavigationRefreshes() async throws {
        _ = NSApplication.shared
        let model = AppModel(api: APIClient(baseURL: URL(string: "https://caper.invalid")!))
        let sidebar = NavigationSidebar(model: model)
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 344, height: 600),
            styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = sidebar
        defer { window.close() }
        sidebar.layoutSubtreeIfNeeded()
        func descendants(_ view: NSView) -> [NSView] { [view] + view.subviews.flatMap(descendants) }
        let button = try XCTUnwrap(descendants(sidebar).compactMap { $0 as? NSButton }
            .first { $0.accessibilityIdentifier() == "create-space" })
        XCTAssertTrue(window.makeFirstResponder(button))
        model.error = "Navigation refreshed"
        let refreshed = expectation(for: NSPredicate { _, _ in
            MainActor.assumeIsolated {
                descendants(sidebar).compactMap { $0 as? NSTextField }.contains { $0.stringValue == "Navigation refreshed" }
            }
        }, evaluatedWith: sidebar)
        await fulfillment(of: [refreshed], timeout: 3)
        XCTAssertTrue(window.firstResponder === button, "A model refresh must not remove the focused rail control")
        var opened: String?
        sidebar.show = { opened = $0.id }
        button.performClick(nil)
        XCTAssertEqual(opened, "create-space")
    }
}

private final class NavigationSidebarURLProtocol: URLProtocol, @unchecked Sendable {
    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
    override func startLoading() {
        let body: String
        switch request.url?.path {
        case "/api/notifications/settings":
            body = #"{"level":"all","mobile":"whenInactive","overrides":[{"spaceId":"space","channelId":"planning","mutedUntil":"forever"},{"conversationId":"direct-1","mutedUntil":"forever"}]}"#
        case "/api/spaces/unread":
            body = #"{"spaces":[{"id":"space","channels":[{"id":"planning","lastSeq":"2","readSeq":"0"}]}]}"#
        default:
            client?.urlProtocol(self, didFailWithError: URLError(.unsupportedURL))
            return
        }
        let response = HTTPURLResponse(url: request.url!, statusCode: 200, httpVersion: nil,
            headerFields: ["content-type": "application/json"])!
        client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
        client?.urlProtocol(self, didLoad: Data(body.utf8))
        client?.urlProtocolDidFinishLoading(self)
    }
    override func stopLoading() {}
}
