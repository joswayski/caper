import SwiftUI

// Menu items for notification levels and mutes. Each piece is its own small
// view so the type checker never sees one large menu expression.

/// "Notifications" ▸ Default (…) / All messages / Only @mentions / Nothing, for a space or channel.
struct NotificationLevelMenu: View {
    @Bindable var model: AppModel
    let scope: NotificationScope

    var body: some View {
        Menu {
            choice(nil)
            choice(.all)
            choice(.mentions)
            choice(.nothing)
        } label: {
            Label(NotificationLabels.notifications, systemImage: "bell")
        }
        .disabled(model.notificationSettings == nil || model.notificationScopesSaving.contains(scope))
        .onAppear { model.refreshNotificationSettingsIfStale() }
    }

    private var inherited: NotificationLevel {
        model.notificationSettings?.inheritedLevel(for: scope) ?? .all
    }

    private func title(_ level: NotificationLevel?) -> String {
        guard let level else { return NotificationLevel.defaultTitle(inheriting: inherited) }
        return level.overrideTitle
    }

    private func choice(_ level: NotificationLevel?) -> some View {
        let selected: Bool = model.notificationSettings?.overrideLevel(for: scope) == level
        let binding = Binding<Bool>(
            get: { selected },
            set: { on in if on { Task { await model.setNotificationLevel(level, for: scope) } } }
        )
        return Toggle(title(level), isOn: binding)
    }
}

/// "Mute …" ▸ presets, or "Unmute …" with "Muted until 5:00 PM" while muted.
struct NotificationMuteMenu: View {
    @Bindable var model: AppModel
    let scope: NotificationScope

    var body: some View {
        if let mute = model.notificationMute(scope) {
            Button {} label: { Label(NotificationLabels.mutedStatus(mute), systemImage: "clock") }.disabled(true)
            Button { save(nil) } label: { Label(NotificationLabels.muteTitle(for: scope, muted: true), systemImage: "bell") }
                .disabled(model.notificationScopesSaving.contains(scope))
        } else {
            Menu {
                preset(.fifteenMinutes)
                preset(.oneHour)
                preset(.eightHours)
                preset(.twentyFourHours)
                preset(.forever)
            } label: {
                Label(NotificationLabels.muteTitle(for: scope, muted: false), systemImage: "bell.slash")
            }
            .disabled(model.notificationSettings == nil || model.notificationScopesSaving.contains(scope))
        }
    }

    private func preset(_ preset: MutePreset) -> some View {
        Button(preset.title) { save(preset.until(from: Date())) }
    }

    private func save(_ until: MuteUntil?) {
        Task { await model.setMute(until, for: scope) }
    }
}

/// The space menu's notification items.
struct SpaceNotificationItems: View {
    @Bindable var model: AppModel
    let spaceID: String

    var body: some View {
        NotificationLevelMenu(model: model, scope: .space(spaceID))
        Menu {
            voiceChoice(nil, "Default (account)")
            voiceChoice(true, "On")
            voiceChoice(false, "Off")
        } label: {
            Label("Voice call alerts", systemImage: "bell.badge")
        }
        .disabled(model.notificationSettings == nil || model.notificationScopesSaving.contains(.space(spaceID)))
        NotificationMuteMenu(model: model, scope: .space(spaceID))
        Toggle(isOn: Binding(get: { model.hidesMutedChannels(spaceID: spaceID) },
                             set: { hide in Task { await model.setHideMutedChannels(hide, spaceID: spaceID) } })) {
            Label("Hide muted channels", systemImage: "eye.slash")
        }
        .disabled(model.notificationSettings == nil || model.notificationScopesSaving.contains(.space(spaceID)))
    }

    private func voiceChoice(_ value: Bool?, _ title: String) -> some View {
        Toggle(title, isOn: Binding(get: { model.notificationSettings?.override(for: .space(spaceID))?.voiceStarted == value },
                                   set: { on in if on { Task { await model.setVoiceStartedOverride(value, spaceID: spaceID) } } }))
    }
}

/// A channel's options-menu items. A channel in a muted space says so and
/// keeps its own mute choices.
struct ChannelNotificationItems: View {
    @Bindable var model: AppModel
    let channel: Channel

    private var scope: NotificationScope { .channel(spaceID: channel.spaceId, channelID: channel.id) }

    var body: some View {
        NotificationLevelMenu(model: model, scope: scope)
        if model.notificationsMutedWithSpace(scope) {
            Button {} label: { Label(NotificationLabels.mutedWithSpace, systemImage: "bell.slash") }.disabled(true)
        }
        NotificationMuteMenu(model: model, scope: scope)
    }
}

/// A DM row's options: notifications on or off, then mute.
struct DirectMessageNotificationItems: View {
    @Bindable var model: AppModel
    let conversationID: String

    private var scope: NotificationScope { .direct(conversationID) }
    private var off: Bool { model.notificationSettings?.notificationsOff(scope) ?? false }

    var body: some View {
        // A mute already silences all but @mentions, so a muted DM only offers turning notifications back on.
        if off || model.notificationMute(scope) == nil {
            Button {
                let level: NotificationLevel? = off ? nil : .nothing
                Task { await model.setNotificationLevel(level, for: scope) }
            } label: {
                Label(NotificationLabels.directNotificationsTitle(off: off), systemImage: off ? "bell" : "bell.slash")
            }
            .disabled(model.notificationSettings == nil || model.notificationScopesSaving.contains(scope))
        }
        NotificationMuteMenu(model: model, scope: scope)
            .onAppear { model.refreshNotificationSettingsIfStale() }
    }
}

/// The bell-slash on muted spaces, channels and DMs.
struct MutedBell: View {
    var size: CGFloat = 12

    var body: some View {
        // Web's Lucide BellOff; a little larger than the font size it replaces,
        // since Lucide's 24-unit grid keeps a margin around the glyph.
        CaperIcon(name: "bell-off", size: size + 2)
            .foregroundStyle(CaperTheme.muted)
            .accessibilityHidden(true)
    }
}

/// A failed notification change, under the sidebar header until dismissed.
struct NotificationErrorRow: View {
    @Bindable var model: AppModel

    var body: some View {
        if let message = model.notificationError {
            HStack(alignment: .top, spacing: 8) {
                Text(message)
                    .font(CaperTheme.font(11))
                    .foregroundStyle(CaperTheme.error)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: .infinity, alignment: .leading)
                Button("Dismiss") { model.notificationError = nil }
                    .buttonStyle(.plain)
                    .font(CaperTheme.font(11, weight: .bold))
                    .foregroundStyle(CaperTheme.muted)
                    .modifier(ControlPointer())
            }
            .padding(.horizontal, 16).padding(.vertical, 8)
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("notification-error")
        }
    }
}
