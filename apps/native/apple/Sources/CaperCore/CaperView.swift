import PhotosUI
import QuickLook
import SwiftUI
import UniformTypeIdentifiers
#if os(iOS)
import MediaPlayer
import UIKit
#elseif os(macOS)
import AppKit
import ServiceManagement
#endif

public enum CaperTheme {
    // BEGIN GENERATED THEME TOKENS
    #if os(iOS)
    public static let blackout = Color(uiColor: UI.blackout)
    public static let surface = Color(uiColor: UI.surface)
    public static let raised = Color(uiColor: UI.raised)
    public static let sidebar = Color(uiColor: UI.sidebar)
    /// Web's --surface-hover (6% white) over the sidebar, opaque: a private
    /// channel's own members in the member list.
    public static let sidebarRaised = Color(uiColor: UI.sidebarRaised)
    public static let conversation = Color(uiColor: UI.conversation)
    public static let composer = Color(uiColor: UI.composer)
    /// 3% white over the conversation: the reply draft card above the composer.
    public static let replyDraft = Color(uiColor: UI.replyDraft)
    public static let border = Color(uiColor: UI.border)
    public static let borderSubtle = Color(uiColor: UI.borderSubtle)
    public static let surfaceRim = Color(uiColor: UI.surfaceRim)
    public static let text = Color(uiColor: UI.text)
    public static let muted = Color(uiColor: UI.muted)
    public static let link = Color(uiColor: UI.link)
    public static let terracotta = Color(uiColor: UI.terracotta)
    public static let terracottaBright = Color(uiColor: UI.terracottaBright)
    /// Primary actions are warm chalk white with obsidian labels (shared/themes/obsidian.json).
    public static let action = Color(uiColor: UI.action)
    public static let actionHover = Color(uiColor: UI.actionHover)
    public static let actionPress = Color(uiColor: UI.actionPress)
    public static let onAction = Color(uiColor: UI.onAction)
    public static let green = Color(uiColor: UI.green)
    public static let voiceSessionGreen = Color(uiColor: UI.voiceSessionGreen)
    public static let pinGold = Color(uiColor: UI.pinGold)
    /// Web's error text, in place of the system red.
    public static let error = Color(uiColor: UI.error)
    /// Web's muted/deafened account controls: the icon and its options chevron.
    public static let voiceOff = Color(uiColor: UI.voiceOff)
    /// The same tokens for UIKit, resolved against the active theme whenever
    /// they draw, or are read as a CGColor.
    public enum UI {
        public static let blackout = CaperTheme.themed(0x090A0C, 0xECEEF2)
        public static let surface = CaperTheme.themed(0x111216, 0xFFFFFF)
        public static let raised = CaperTheme.themed(0x191B22, 0xF4F5F8)
        public static let sidebar = CaperTheme.themed(0x0D0E11, 0xF1F2F6)
        public static let sidebarRaised = CaperTheme.themed(0x17191F, 0xE5E7ED)
        public static let conversation = CaperTheme.themed(0x121317, 0xFFFFFF)
        public static let composer = CaperTheme.themed(0x1B1D24, 0xE9EBF0)
        public static let replyDraft = CaperTheme.themed(0x171920, 0xF3F4F8)
        public static let border = CaperTheme.themed(0x24262F, 0xDCDFE6)
        public static let borderSubtle = CaperTheme.themed(UIColor.white.withAlphaComponent(0.08), UIColor(red: 15 / 255, green: 23 / 255, blue: 42 / 255, alpha: 0.08))
        public static let surfaceRim = CaperTheme.themed(UIColor.white.withAlphaComponent(0.08), UIColor.white.withAlphaComponent(0.9))
        public static let text = CaperTheme.themed(0xF4F4F6, 0x111217)
        public static let muted = CaperTheme.themed(0x8F919C, 0x656876)
        public static let link = CaperTheme.themed(0x6EB8FF, 0x1466D6)
        public static let terracotta = CaperTheme.themed(0x4E7835, 0x456C2D)
        public static let terracottaBright = CaperTheme.themed(0x77A659, 0x3A5D24)
        public static let action = CaperTheme.themed(0xF4F4F6, 0x111217)
        public static let actionHover = CaperTheme.themed(0xDFE0E5, 0x22242D)
        public static let actionPress = CaperTheme.themed(0xCDCED5, 0x000000)
        public static let onAction = CaperTheme.themed(0x090A0C, 0xFFFFFF)
        public static let green = CaperTheme.themed(0x638E46, 0x567D3B)
        public static let voiceSessionGreen = CaperTheme.themed(0x4CC970, 0x238742)
        public static let pinGold = CaperTheme.themed(0xE2C36B, 0xB58918)
        public static let error = CaperTheme.themed(0xFF9685, 0xC23244)
        public static let voiceOff = CaperTheme.themed(0xEB5265, 0xD63B4E)
    }
    #else
    public static let blackout = Color(red: 9/255, green: 10/255, blue: 12/255)
    public static let surface = Color(red: 17/255, green: 18/255, blue: 22/255)
    public static let raised = Color(red: 25/255, green: 27/255, blue: 34/255)
    public static let sidebar = Color(red: 13/255, green: 14/255, blue: 17/255)
    /// Web's --surface-hover (6% white) over the sidebar, opaque: a private
    /// channel's own members in the member list.
    public static let sidebarRaised = Color(red: 23/255, green: 25/255, blue: 31/255)
    public static let conversation = Color(red: 18/255, green: 19/255, blue: 23/255)
    public static let composer = Color(red: 27/255, green: 29/255, blue: 36/255)
    /// 3% white over the conversation: the reply draft card above the composer.
    public static let replyDraft = Color(red: 23/255, green: 25/255, blue: 32/255)
    public static let border = Color(red: 36/255, green: 38/255, blue: 47/255)
    public static let borderSubtle = Color.white.opacity(0.08)
    public static let surfaceRim = Color.white.opacity(0.08)
    public static let text = Color(red: 244/255, green: 244/255, blue: 246/255)
    public static let muted = Color(red: 143/255, green: 145/255, blue: 156/255)
    public static let link = Color(red: 110/255, green: 184/255, blue: 255/255)
    public static let terracotta = Color(red: 78/255, green: 120/255, blue: 53/255)
    public static let terracottaBright = Color(red: 119/255, green: 166/255, blue: 89/255)
    /// Primary actions are warm chalk white with obsidian labels (shared/themes/obsidian.json).
    public static let action = Color(red: 244/255, green: 244/255, blue: 246/255)
    public static let actionHover = Color(red: 223/255, green: 224/255, blue: 229/255)
    public static let actionPress = Color(red: 205/255, green: 206/255, blue: 213/255)
    public static let onAction = Color(red: 9/255, green: 10/255, blue: 12/255)
    public static let green = Color(red: 99/255, green: 142/255, blue: 70/255)
    public static let voiceSessionGreen = Color(red: 76/255, green: 201/255, blue: 112/255)
    public static let pinGold = Color(red: 226/255, green: 195/255, blue: 107/255)
    /// Web's error text, in place of the system red.
    public static let error = Color(red: 255/255, green: 150/255, blue: 133/255)
    /// Web's muted/deafened account controls: the icon and its options chevron.
    public static let voiceOff = Color(red: 235/255, green: 82/255, blue: 101/255)
    #endif
    /// One concentric corner scale (shared/themes/schema.json radii).
    public enum Radius {
        public static let small: CGFloat = 4
        public static let item: CGFloat = 8
        public static let control: CGFloat = 10
        public static let popover: CGFloat = 13
        public static let card: CGFloat = 16
        public static let canvas: CGFloat = 18
        public static let dialog: CGFloat = 18
        public static let composer: CGFloat = 20
        public static let pill: CGFloat = 999
    }
    // END GENERATED THEME TOKENS
    /// Shared bottom edge for the account dock and conversation composer.
    static let workspaceBottomInset: CGFloat = 16
    #if os(iOS)
    static let accountBarHeight: CGFloat = 52
    #else
    static let accountBarHeight: CGFloat = 42
    #endif

    public static func font(_ size: CGFloat, weight: Font.Weight = .regular) -> Font {
        let name: String
        switch weight {
        case .black, .heavy: name = "Figtree-Black"
        case .bold, .semibold: name = "Figtree-Bold"
        case .medium: name = "Figtree-Medium"
        default: name = "Figtree-Regular"
        }
        return .custom(name, size: size)
    }

    public static func displayFont(_ size: CGFloat, weight: Font.Weight = .bold) -> Font {
        let name = switch weight {
        case .black, .heavy: "Nunito-ExtraBold"
        default: "Nunito-Bold"
        }
        return .custom(name, size: size)
    }
}

#if os(iOS)
@MainActor public struct CaperRootView: View {
    @State private var model: AppModel
    @State private var themeStore = CaperThemeStore.shared
    @Environment(\.scenePhase) private var scenePhase
    public init(model: AppModel? = nil) { _model = State(initialValue: model ?? CaperRuntime.makeModel()) }

    public var body: some View {
        let active = themeStore.active
        let bgColor = CaperThemeStore.color(fromHex: active.surfaces.frame) ?? CaperTheme.blackout
        let fgColor = CaperThemeStore.color(fromHex: active.text.primary) ?? CaperTheme.text
        let tintColor = CaperThemeStore.color(fromHex: active.accent.bright) ?? CaperTheme.terracottaBright
        Group {
            switch model.phase {
            case .loading: LoadingView(api: model.api)
            case .signedOut: LoginPage(model: model) {}
            case .onboarding: ProfileView(model: model)
            case .ready:
                if model.restoringWorkspace { LoadingView(api: model.api) }
                else if model.spaces.isEmpty && model.invitations.isEmpty && model.selectedDirectMessageID == nil && model.visit == nil && !model.navigationOpen && model.spacesLoaded { FirstSpaceView(model: model) }
                else if model.spaces.isEmpty && model.invitations.isEmpty && model.selectedDirectMessageID == nil && model.visit == nil && !model.navigationOpen, let error = model.spacesError { SpacesUnavailableView(model: model, error: error) }
                else { WorkspaceView(model: model) }
            }
        }
        .preferredColorScheme(active.isLight ? .light : .dark)
        .foregroundStyle(fgColor)
        .tint(tintColor)
        .buttonStyle(CaperSecondaryButton())
        .background(bgColor.ignoresSafeArea())
        .modifier(WhatsNewPresentation(model: model))
        // A Caper message link opens its message here instead of in the browser.
        .environment(\.openURL, OpenURLAction { [model] url in model.openMessageLink(url) ? .handled : .systemAction })
        .onChange(of: scenePhase, initial: true) { _, phase in model.applicationActivityChanged(active: phase == .active) }
        .task {
            CaperFontLoader.register()
            if model.phase == .loading { await model.start() }
        }
        .modifier(VoiceSpeaking(model: model))
    }
}
#endif

/// The call's speaking rings and chimes: samples who is speaking while
/// connected, and plays join and leave. SwiftUI's root and the UIKit client's
/// root host both apply it.
struct VoiceSpeaking: ViewModifier {
    let model: AppModel

    func body(content: Content) -> some View {
        content
            .task(id: model.voice.phase) {
                while !Task.isCancelled && model.voice.phase == .connected {
                    await model.voice.sampleSpeaking()
                    do { try await Task.sleep(for: .milliseconds(100)) } catch { break }
                }
                model.voice.clearSpeaking()
            }
    }
}

private struct LoadingView: View {
    let api: APIClient
    @State private var caption: String?
    @State private var hintAlpha: CGFloat = 0

    private static var squishClient: String {
        #if os(iOS)
        "ios"
        #else
        "macos"
        #endif
    }

    var body: some View {
        VStack(spacing: 10) {
            Wordmark()
            SquishyCaperView(
                onReportSquishes: { squishes, flings in
                    let api = self.api
                    Task { await api.reportSquishes(squishes: squishes, flings: flings, client: Self.squishClient) }
                },
                onCaptionChange: { text, alpha in
                    caption = text
                    hintAlpha = alpha
                }
            )
            .frame(width: 156, height: 156)
            Text("Loading your spaces…").font(CaperTheme.font(12, weight: .medium)).foregroundStyle(CaperTheme.muted)
            Text(caption ?? "psst — squish me")
                .font(CaperTheme.font(12, weight: .medium))
                .foregroundStyle(caption != nil ? CaperTheme.terracottaBright : CaperTheme.muted)
                .opacity(caption != nil ? 1 : hintAlpha)
        }.frame(maxWidth: .infinity, maxHeight: .infinity).background(CaperTheme.blackout)
    }
}

/// Static placeholders keep the message layout visible without introducing motion.
private struct MessageSkeleton: View {
    var rows = 5
    var label = "Loading messages"

    var body: some View {
        VStack(spacing: 0) {
            ForEach(0..<rows, id: \.self) { index in
                HStack(alignment: .top, spacing: 10) {
                    Circle().fill(CaperTheme.border).frame(width: 34, height: 34)
                    VStack(alignment: .leading, spacing: 12) {
                        RoundedRectangle(cornerRadius: CaperTheme.Radius.small).fill(CaperTheme.border).frame(width: 96, height: 12)
                        RoundedRectangle(cornerRadius: CaperTheme.Radius.small).fill(CaperTheme.border)
                            .frame(width: index.isMultiple(of: 2) ? 180 : 128, height: 10)
                    }
                    Spacer(minLength: 0)
                }.frame(height: 50, alignment: .top).padding(.horizontal, 18).padding(.vertical, 10)
            }
        }.accessibilityElement(children: .ignore).accessibilityLabel(label)
    }
}

/// Web's first-space page: an account with no spaces names one here.
#if os(iOS)
struct FirstSpaceView: View {
    @Bindable var model: AppModel
    @State private var name = ""
    @State private var error: String?
    @State private var pending = false
    @State private var joining = false
    /// A link opened from another app, shown in the join dialog.
    @State private var opened: OpenedInviteLink?
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 18) {
                Wordmark(clicker: model)
                ActivityInboxEntry(model: model)
                Text("Name your space").font(CaperTheme.font(28, weight: .bold)).padding(.top, 20)
                    .fixedSize(horizontal: false, vertical: true)
                Text("Pick a name for your space. You can always change it later.")
                    .font(CaperTheme.font(14)).foregroundStyle(CaperTheme.muted).fixedSize(horizontal: false, vertical: true)
                CaperField(title: "Space name", text: $name, placeholder: "Gaming nights").onSubmit(create)
                Button(pending ? "Creating…" : "Create space", action: create)
                    .buttonStyle(CaperPrimaryButton())
                    .disabled(pending || name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || !model.canCreateSpace)
                    .accessibilityIdentifier("first-space-create")
                if !model.canCreateSpace, model.limits != nil {
                    Text("You have reached your space limit.").font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted)
                }
                if let error {
                    Text(error).font(CaperTheme.font(12)).foregroundStyle(CaperTheme.error)
                        .fixedSize(horizontal: false, vertical: true)
                }
                HStack {
                    Spacer()
                    Button("Log out") { Task { await model.logout() } }.buttonStyle(.plain)
                        .font(CaperTheme.font(13)).foregroundStyle(CaperTheme.muted).modifier(ControlHover())
                }
            }.padding(28).frame(maxWidth: 440).frame(maxWidth: .infinity)
        }.background(CaperTheme.blackout)
            .sheet(isPresented: $joining) {
                JoinInviteSheet(model: model, opened: opened, close: { joining = false })
                    .id(opened?.id)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
                    .background(CaperTheme.surface)
                    .presentationDetents([.medium, .large])
            }
            .onChange(of: model.deliverableInviteLink?.id, initial: true) { _, _ in
                guard let link = model.takeInviteLink() else { return }
                opened = link; joining = true
            }
    }
    private func create() {
        guard !pending, model.canCreateSpace, !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return }
        pending = true; error = nil
        Task {
            // The name stays in the field when creation fails, like web.
            do { try await model.createSpace(name: name) } catch { self.error = FriendlyError.message(for: error) }
            pending = false
        }
    }
}
#endif

struct SpacesUnavailableView: View {
    @Bindable var model: AppModel
    let error: String
    var body: some View {
        VStack(spacing: 14) {
            Wordmark()
            Text("Spaces are unavailable.").font(CaperTheme.font(22, weight: .bold))
            Text(error).font(CaperTheme.font(13)).foregroundStyle(CaperTheme.error).multilineTextAlignment(.center)
            Button(model.busy ? "Trying…" : "Try again") { Task { await model.loadSpaces() } }
                .buttonStyle(CaperSecondaryButton()).disabled(model.busy)
            Button("Direct messages") { model.navigationOpen = true }
            Button("Log out") { Task { await model.logout() } }.buttonStyle(.plain)
                .font(CaperTheme.font(13)).foregroundStyle(CaperTheme.muted).modifier(ControlHover())
        }.padding(28).frame(maxWidth: .infinity, maxHeight: .infinity).background(CaperTheme.blackout)
    }
}

private struct Wordmark: View {
    /// Sign-in and first-space pages pass the model: the mascot dot then opens the Caper Clicker, like web.
    var clicker: AppModel? = nil
    @State private var playing = false
    var body: some View {
        Image("CaperWordmark").renderingMode(.original).resizable().scaledToFit()
            .frame(width: 132, height: 35)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel("Caper")
            .overlay(alignment: .topLeading) {
                if let model = clicker {
                    // A 30pt target centred on the dot (122.9, 19.9 in the 132×35 mark).
                    Button {
                        CaperClickerEngine.isEasterEggUnlocked = true
                        playing = true
                    } label: {
                        Color.clear.frame(width: 30, height: 30).contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .offset(x: 107.9, y: 4.9)
                    .help("Caper Clicker")
                    .accessibilityLabel("Caper Clicker")
                    .accessibilityIdentifier("wordmark-caper-clicker")
                    .sheet(isPresented: $playing) {
                        CaperClickerView(model: model) { playing = false }
                    }
                }
            }
    }
}

// Asset catalogs are generated from the same pinned Lucide vectors as the web.
struct CaperIcon: View {
    let name: String
    var size: CGFloat = 16
    var body: some View {
        Image("caper-\(name)").renderingMode(.template).resizable()
            .frame(width: size, height: size).accessibilityHidden(true)
    }
}

/// A `Label` with a Lucide icon in place of an SF Symbol, for action lists.
struct CaperLabel: View {
    let title: String
    let icon: String
    var size: CGFloat = 18
    init(_ title: String, icon: String, size: CGFloat = 18) {
        self.title = title
        self.icon = icon
        self.size = size
    }
    var body: some View {
        Label { Text(title) } icon: { CaperIcon(name: icon, size: size) }
    }
}

/// A menu item's Lucide icon. Menus take a plain image (no frame), drawn at
/// the asset's own 24pt size and tinted like the system's symbols.
func caperMenuIcon(_ name: String) -> Image {
    Image("caper-\(name)").renderingMode(.template)
}

/// A view that slides open on phones, following a finger.
protocol SlideDrawer: AnyObject {
    /// While a finger drags: how far it is open, from 0 (closed) to 1 (open).
    var drag: CGFloat? { get set }
    /// How far it moves between closed and open.
    var travel: CGFloat { get }
    /// The slide to rest under way, so a finger that lands during it picks the
    /// view up where it is on screen instead of where it is headed.
    var settle: DrawerSettle? { get set }
    /// The resting place it was last drawn for, 0 or 1.
    var rest: CGFloat? { get set }
    /// The finger's direction to open it: right (1) or left (-1).
    static var opening: CGFloat { get }
}

extension SlideDrawer {
    /// How far open it is on screen, or nil once it is at rest.
    var inFlight: CGFloat? {
        guard let settle, !settle.finished() else { return nil }
        return settle.value()
    }
    /// Records a slide that a button starts (a swipe records its own release),
    /// from wherever the view is now.
    func slide(to target: CGFloat, timing: DrawerSettle.Timing, reduceMotion: Bool) {
        guard drag == nil, settle?.to != target else { return }
        settle = reduceMotion ? nil : DrawerSettle(from: inFlight ?? 1 - target, to: target, timing: timing)
    }
    /// Where it is drawn at `date`, from 0 (closed) to 1 (open): under the
    /// finger, along its slide, or at `rest`. A rest that changed with no slide
    /// recorded for it (a model change) slides there from where it was.
    func position(rest: CGFloat, fallback: DrawerSettle.Timing, reduceMotion: Bool, at date: Date = Date()) -> CGFloat {
        if let drag { return drag }
        // A released swipe records its slide just before it switches views. Until
        // the switch reaches this view, keep drawing the slide: drawing the rest it
        // leaves jumped the layer back for a frame.
        if let settle, settle.leads, settle.to != rest, self.rest == rest, !settle.finished(at: date) {
            return settle.value(at: date)
        }
        if let previous = self.rest, previous != rest, settle?.to != rest {
            let from = settle.flatMap { $0.finished(at: date) ? nil : $0.value(at: date) } ?? previous
            settle = reduceMotion ? nil : DrawerSettle(from: from, to: rest, start: date, timing: fallback)
        }
        self.rest = rest
        guard let settle, settle.to == rest, !settle.finished(at: date) else { return rest }
        return settle.value(at: date)
    }
}

/// A drawer slide's path and timing. Slides use one cubic curve with the web's
/// `SETTLE` easing. Each frame draws the drawer where this curve is
/// (`DrawerPose`), so a finger catching a moving view starts exactly where it
/// is drawn, and no two slides can add up past either end.
struct DrawerSettle {
    struct Timing {
        let duration: Double
        let curve: UnitCurve
        /// Web `SETTLE`: cubic-bezier(0.32, 0.72, 0, 1).
        static let easing = UnitCurve.bezier(startControlPoint: UnitPoint(x: 0.32, y: 0.72), endControlPoint: UnitPoint(x: 0, y: 1))
        /// Settling back after a cancelled drag.
        static let settle = Timing(duration: 0.32, curve: easing)
        /// Buttons, Back and channel choices (web `TAP`), which have no finger
        /// speed to carry on: it leaves at once and slows steadily, rather than
        /// leaping most of the way in two frames and then crawling into place.
        static let tap = Timing(duration: 0.30, curve: .bezier(startControlPoint: UnitPoint(x: 0.33, y: 1),
                                                              endControlPoint: UnitPoint(x: 0.68, y: 1)))
        /// A released swipe (web `releaseTiming`).
        static func release(_ release: DrawerRelease) -> Timing {
            Timing(duration: release.duration, curve: .bezier(startControlPoint: UnitPoint(x: 0.2, y: 0.2 * release.slope),
                                                               endControlPoint: UnitPoint(x: 0.35, y: 1)))
        }
        var animation: Animation { .timingCurve(curve, duration: duration) }
    }
    let from: CGFloat
    let to: CGFloat
    let start: Date
    let timing: Timing
    /// Recorded by a released swipe just before the switch that rests it at `to`.
    let leads: Bool

    init(from: CGFloat, to: CGFloat, start: Date = Date(), timing: Timing, leads: Bool = false) {
        self.from = from
        self.to = to
        self.start = start
        self.timing = timing
        self.leads = leads
    }

    func value(at date: Date = Date()) -> CGFloat {
        guard timing.duration > 0 else { return to }
        let progress = min(1, max(0, date.timeIntervalSince(start) / timing.duration))
        return from + (to - from) * CGFloat(timing.curve.value(at: progress))
    }
    func finished(at date: Date = Date()) -> Bool { date.timeIntervalSince(start) >= timing.duration }
}

/// Room past the screen's edge in a drawer's travel, so its edge shadow leaves too.
let drawerShadowRoom: CGFloat = 48

/// Where a released drawer swipe goes and how fast, as web `releaseTiming`:
/// past its distance threshold (across what is seen), or flung 40 points
/// toward the other view, it switches; a held drag gets the full finish, and a
/// fling carries its bounded speed into a curve that cannot overshoot.
public struct DrawerRelease: Equatable {
    /// Switches to the other view.
    public let commit: Bool
    /// How far open it ends, 0 or 1.
    public let target: CGFloat
    public let duration: Double
    /// The curve's initial slope: the release speed over the average speed, up to 3.
    public let slope: Double

    /// - Parameters:
    ///   - open: The swipe started on the open drawer.
    ///   - position: How far open it is, from 0 to 1.
    ///   - velocity: The finger's speed toward open, in points per second.
    ///   - distance: How far the finger moved toward open, in points.
    ///   - travel: The drawer's travel, in points.
    ///   - shadow: The part of `travel` beyond what is seen (`drawerShadowRoom`).
    ///   - threshold: The fraction of the visible travel needed without a fling.
    public init(open: Bool, position: CGFloat, velocity: CGFloat, distance: CGFloat, travel: CGFloat, shadow: CGFloat = 0, threshold: CGFloat = 0.5) {
        // Toward the other view, in points per second.
        let toward = open ? -velocity : velocity
        // The view follows from the finger's first reported move, a pickup
        // distance (12 pt or more) behind it. A slow release past the threshold
        // still switches by where the finger took it, not only where the lagging
        // view is drawn, which snapped such swipes back.
        let reached = (open ? -distance : distance) / max(travel, 1)
        let travelled = max(abs(position - (open ? 1 : 0)), reached)
        // The shadow's room past the edge doesn't count.
        let required = threshold * max(travel - shadow, 1) / max(travel, 1)
        commit = toward > -300 && (travelled >= required || (toward >= 300 && abs(distance) >= 40))
        target = commit != open ? 1 : 0
        let remaining = target - position
        let left = Double(abs(remaining))
        // Toward the target, in travels per second.
        let speed = Double((remaining > 0 ? 1 : -1) * velocity / max(travel, 1))
        duration = speed > 0 ? min(0.32, max(0.16, 3 * left / speed)) : 0.32
        slope = left > 0 ? min(3, max(0, speed * duration / left)) : 0
    }
}

/// Phones show the conversation or Browse (spaces, channels and the account
/// bar), never both. The conversation, a layer above the whole of Browse, slides
/// fully off the still Browse, following a finger from anywhere on its surface.
/// Buttons, Back and channel choices animate the same slide.
@Observable private final class BrowseDrawer: SlideDrawer {
    /// While a finger drags: how much of Browse is uncovered, from 0 (conversation) to 1 (Browse).
    var drag: CGFloat?
    /// How far the conversation moves: the full width and its edge shadow.
    var travel: CGFloat = 1
    @ObservationIgnored var settle: DrawerSettle?
    @ObservationIgnored var rest: CGFloat?
    static let opening: CGFloat = 1
    /// While a released swipe navigates, which already set its speed-matched curve.
    @ObservationIgnored var releasing = false
}

/// Marks a Browse/conversation switch. Only the conversation layer moves with
/// it: nothing inside animates on its own, so no control lags behind the slide.
private struct BrowseSlideKey: TransactionKey { static let defaultValue = false }
private extension Transaction {
    var browseSlide: Bool {
        get { self[BrowseSlideKey.self] }
        set { self[BrowseSlideKey.self] = newValue }
    }
}

/// The member list on phones: a panel that slides in from the trailing edge
/// over the conversation with Browse's curve, following a finger the same
/// way. It opens from the conversation and closes from the panel or backdrop.
@Observable private final class MembersDrawer: SlideDrawer {
    /// While a finger drags: how much of the panel is in view, from 0 to 1.
    var drag: CGFloat?
    /// How far the panel moves: its width and margin, plus room for its shadow.
    var travel: CGFloat = 1
    @ObservationIgnored var settle: DrawerSettle?
    @ObservationIgnored var rest: CGFloat?
    static let opening: CGFloat = -1
}

/// Clips sideways only, so backgrounds still reach under the status bar and
/// home indicator.
/// A trailing safe-area column that the leading side does not mirror: iPhone
/// Duo's island and status, folded and unfolded, with the iOS 27.1 SDK. iOS
/// stacks system toolbars there; Caper's conversation actions go there too.
/// Regular iPhones in landscape inset both sides alike, so they have none.
/// Surfaces run under it, as Slack's do, so it takes the color of the panel
/// beside it; text and controls other than the column's own stay out of it.
struct StatusColumn: Equatable {
    var width: CGFloat = 0
    /// Panels between the conversation and the column (the tiled member list).
    var gap: CGFloat = 0

    init() {}
    init(_ insets: EdgeInsets) {
        width = insets.trailing > insets.leading ? insets.trailing : 0
    }
}

private struct StatusColumnKey: EnvironmentKey {
    static var defaultValue: StatusColumn { StatusColumn() }
}

extension EnvironmentValues {
    var statusColumn: StatusColumn {
        get { self[StatusColumnKey.self] }
        set { self[StatusColumnKey.self] = newValue }
    }
}

/// A header's bottom rule. Beside a status column it runs under the column
/// with the header's surface, rather than stopping short of the screen edge.
private struct BottomRule: ViewModifier {
    var color = CaperTheme.border
    @Environment(\.statusColumn) private var column
    func body(content: Content) -> some View {
        content.overlay(alignment: .bottom) {
            Rectangle().fill(color).frame(height: 1)
                .ignoresSafeArea(.container, edges: column.width > 0 ? .trailing : [])
        }
    }
}

private struct SideClip: Shape {
    /// Reaches into a trailing safe-area column (a folded Duo's island and status).
    var trailing: CGFloat = 0
    func path(in rect: CGRect) -> Path {
        Path(CGRect(x: rect.minX, y: rect.minY - rect.height, width: rect.width + trailing, height: rect.height * 3))
    }
}

/// Draws a drawer's layer where it is on each frame: under the finger, along
/// its recorded slide, or at rest. SwiftUI's own curves add up where they
/// overlap: a release's drag and navigation changes each animated the layer,
/// which could draw it past its rest, on the far side, before it eased back.
/// One recorded curve, evaluated per frame, stays between its ends, and the
/// layer moves by `DrawnOffset`, which no SwiftUI animation can interpolate.
private struct DrawerPose<Drawer: SlideDrawer & Observable>: ViewModifier {
    /// Where it rests: 1 open, 0 closed.
    let rest: CGFloat
    /// The slide for a model change, which records none of its own.
    let fallback: DrawerSettle.Timing
    /// The layer's offset and opacity at a position.
    let pose: (CGFloat) -> (offset: CGSize, opacity: Double)
    @Environment(Drawer.self) private var drawer: Drawer?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// Bumped as a slide ends, which stops the frame clock.
    @State private var settled = 0

    func body(content: Content) -> some View {
        let now = Date()
        let current = position(at: now)
        let settle = drawer?.drag == nil ? drawer?.settle : nil
        let remaining = settle.map { $0.timing.duration - now.timeIntervalSince($0.start) } ?? 0
        let sliding = remaining > 0
        let _ = settled
        TimelineView(.animation(paused: !sliding)) { context in
            let drawn = pose(sliding ? position(at: context.date) : current)
            // Nothing else animates the pose: it is already where it belongs this frame.
            content.transaction { $0.animation = nil } body: { $0.modifier(DrawnOffset(offset: drawn.offset)).opacity(drawn.opacity) }
        }
        .task(id: sliding ? settle?.start : nil) {
            guard sliding else { return }
            try? await Task.sleep(for: .seconds(remaining))
            if !Task.isCancelled { settled += 1 }
        }
    }

    private func position(at date: Date) -> CGFloat {
        drawer?.position(rest: rest, fallback: fallback, reduceMotion: reduceMotion, at: date) ?? rest
    }
}

/// Moves a drawer's layer exactly where `DrawerPose` puts it. Unlike `offset`,
/// it has no animatable data, so a transaction that still carries an animation
/// to the layer (a swipe's release) can't interpolate it past either end:
/// releasing a swipe toward the conversation drew it left of the screen's edge,
/// over Browse's far side, before it eased back.
private struct DrawnOffset: GeometryEffect {
    let offset: CGSize
    var animatableData: EmptyAnimatableData {
        get { EmptyAnimatableData() }
        set {}
    }
    func effectValue(size: CGSize) -> ProjectionTransform {
        ProjectionTransform(CGAffineTransform(translationX: offset.width, y: offset.height))
    }
}

/// Poses the conversation for the slide on phones; Browse beneath it stays
/// still. Only this reads the drag, so a moving finger re-renders the pose
/// rather than the layer itself.
private struct BrowseLayer: ViewModifier {
    let showsBrowse: Bool
    /// The layer's offset for how much of Browse is uncovered.
    let pose: (CGFloat) -> CGSize

    func body(content: Content) -> some View {
        let pose = self.pose
        // Nothing inside animates with the switch, so no control lags behind the slide.
        content.transaction { transaction in
            if transaction.browseSlide { transaction.animation = nil }
        }
        .modifier(DrawerPose<BrowseDrawer>(rest: showsBrowse ? 1 : 0, fallback: .tap) { (pose($0), 1) })
    }
}

/// Lifting a drawer swipe also ends the press on the control under the finger,
/// which then taps it: the view moves with the finger, so it lifts on the same
/// image, avatar, reaction or row it started on. SwiftUI can't cancel a press
/// that has started, so controls on swiping surfaces skip a tap or long press
/// that lands while a swipe moves or just after it lifts, as the web suppresses
/// a drag's release click. It is only a time window, renewed by every move, so
/// nothing a lost gesture leaves behind can keep controls off.
@MainActor public enum SwipeTapGuard {
    private static var quietUntil = Date.distantPast
    /// A swipe moved with the finger. A held finger still reports small moves.
    public static func follow() { quiet(for: 0.35) }
    /// The finger lifted, or the system took the touch. The lift's own tap
    /// arrives with it, in the same touch event.
    public static func release() { quiet(for: 0.12) }
    private static func quiet(for seconds: Double) {
        quietUntil = max(quietUntil, Date().addingTimeInterval(seconds))
    }
    /// A control was "tapped" by a swipe.
    public static var swiping: Bool { Date() < quietUntil }
    /// `action`, skipped when a swipe's lift triggered it.
    static func unlessSwiping(_ action: @escaping @MainActor () -> Void) -> @MainActor () -> Void {
        { if !swiping { action() } }
    }
}

/// A message's links skip a swipe's lift (the text moves with the finger, so
/// it lifts on the link it started on) and otherwise open as they would have.
struct SwipeGuardedLinks: ViewModifier {
    @Environment(\.openURL) private var openURL
    func body(content: Content) -> some View {
        let openURL = self.openURL
        content.environment(\.openURL, OpenURLAction { url in
            if !SwipeTapGuard.swiping { openURL(url) }
            return .handled
        })
    }
}

private typealias BrowseSwipe = DrawerSwipe<BrowseDrawer>
private typealias MembersSwipe = DrawerSwipe<MembersDrawer>

// Horizontal swipes start across the content surface. Attach outside text entry
// and audio controls so those keep their own selection and slider gestures.
// The whole view takes touches even while disabled, so attach it only where
// the view itself would take them.
private struct DrawerSwipe<Drawer: SlideDrawer & Observable>: ViewModifier {
    let open: Bool
    let enabled: Bool
    var excludedStart: CGRect = .null
    var excludedResize: CGRect = .null
    let navigate: () -> Void
    @Environment(Drawer.self) private var drawer: Drawer?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// Undecided until the first move; then following the finger, or not this gesture's.
    @State private var tracking: Bool?
    /// Where the drawer was and the finger's offset (toward open) when it started following.
    @State private var grab: (position: CGFloat, offset: CGFloat)?
    /// The gesture this state belongs to, by where it started, and when it
    /// ended. After an end, or from another start, a move begins a new gesture
    /// decided afresh, so no earlier gesture can leave a stale slide; but only
    /// a move just past the minimum distance, as every real gesture's first is.
    /// Moves that start far along trail an ended gesture: following them
    /// reopened the slide it had just finished.
    @State private var gesture: (start: CGPoint, endedAt: Date?)?
    @GestureState private var dragging = false

    func body(content: Content) -> some View {
        let opening = Drawer.opening
        // Global coordinates: the view itself moves with the finger. The list
        // stops scrolling while it follows a slide, and only while the gesture
        // lasts. Turning off hit-testing mid-swipe let the system cancel it over
        // a scrolling list, so it slid back; controls skip the lift's tap instead
        // (`SwipeTapGuard`).
        content.contentShape(Rectangle()).scrollDisabled(dragging && tracking == true)
            .simultaneousGesture(DragGesture(minimumDistance: 12, coordinateSpace: .global)
                .updating($dragging) { _, active, _ in active = true }
                .onChanged { value in
                    if gesture?.start != value.startLocation || gesture?.endedAt != nil {
                        // A gesture's first move is just past the minimum distance;
                        // moves that start far along trail one that has already ended.
                        guard hypot(value.translation.width, value.translation.height) < 60 else { return }
                        // An abandoned slide of an earlier gesture settles back first.
                        if tracking == true, let drawer, let position = drawer.drag {
                            drawer.settle = reduceMotion ? nil : DrawerSettle(from: position, to: open ? 1 : 0, timing: .settle)
                            drawer.drag = nil
                        }
                        gesture = (value.startLocation, nil)
                        tracking = nil
                        grab = nil
                    }
                    // Toward open, in points.
                    let dx = opening * value.translation.width, dy = value.translation.height
                    if tracking == nil {
                        tracking = enabled && drawer != nil && !excludedStart.contains(value.startLocation) && !excludedResize.contains(value.startLocation) && abs(dx) >= abs(dy) * 1.5 && (open ? dx < 0 : dx > 0)
                        guard tracking == true, let drawer else { return }
                        // Catch a view still sliding where it is drawn, and follow
                        // from here rather than jumping by the gesture's start distance.
                        grab = (drawer.inFlight ?? (open ? 1 : 0), dx)
                        drawer.settle = nil
                    }
                    guard tracking == true, let drawer, let grab else { return }
                    SwipeTapGuard.follow()
                    drawer.drag = min(1, max(0, grab.position + (dx - grab.offset) / drawer.travel))
                }
                .onEnded { value in
                    // Only the current gesture's end acts; an earlier one's leaves it alone.
                    guard gesture?.start == value.startLocation else { return releaseUnfollowed(value) }
                    let followed = tracking == true && gesture?.endedAt == nil
                    defer { tracking = nil; grab = nil; if gesture?.endedAt == nil { gesture?.endedAt = Date() } }
                    guard followed, let drawer, let position = drawer.drag else { return }
                    release(drawer, from: position, value)
                }, including: enabled ? .all : .subviews)
            .onChange(of: dragging) { _, active in
                guard !active else { return }
                // After onEnded, if it runs: whatever ended the gesture, nothing of it
                // stays. A cancelled drag (by a scroll, or the system) slides back.
                // Only for that gesture: a newer one that has begun meanwhile keeps its state.
                let ended = gesture?.start
                DispatchQueue.main.async {
                    guard !dragging, gesture?.start == ended else { return }
                    let followed = tracking == true
                    tracking = nil
                    grab = nil
                    if gesture?.endedAt == nil { gesture?.endedAt = Date() }
                    guard followed, let drawer, let position = drawer.drag else { return }
                    let timing = DrawerSettle.Timing.settle
                    drawer.settle = reduceMotion ? nil : DrawerSettle(from: position, to: open ? 1 : 0, timing: timing)
                    SwipeTapGuard.release()
                    withAnimation(reduceMotion || drawer is BrowseDrawer ? nil : timing.animation) { drawer.drag = nil }
                }
            }
    }
    /// A link or button under the finger can hold a fast swipe's moves until it
    /// lifts, so only its end (or a first move far along) arrives. Decide that
    /// swipe from where it ended, as if the view had followed the whole way.
    /// Its trailing moves keep its start, which it records as ended.
    private func releaseUnfollowed(_ value: DragGesture.Value) {
        let dx = Drawer.opening * value.translation.width, dy = value.translation.height
        guard enabled, let drawer, !excludedStart.contains(value.startLocation), !excludedResize.contains(value.startLocation),
              abs(dx) >= 40, abs(dx) >= abs(dy) * 1.5, open ? dx < 0 : dx > 0 else { return }
        gesture = (value.startLocation, Date())
        tracking = nil
        grab = nil
        let moved = min(1, abs(dx) / drawer.travel)
        release(drawer, from: open ? 1 - moved : moved, value)
    }

    private func release(_ drawer: Drawer, from position: CGFloat, _ value: DragGesture.Value) {
        // As on web, a center-start thumb swipe can cross a quarter-screen,
        // but cannot cross half before reaching the edge. Members stays halfway.
        let release = DrawerRelease(open: open, position: position, velocity: Drawer.opening * value.velocity.width,
                                    distance: Drawer.opening * value.translation.width, travel: drawer.travel,
                                    shadow: drawerShadowRoom, threshold: drawer is BrowseDrawer ? 0.25 : 0.5)
        let timing = DrawerSettle.Timing.release(release)
        drawer.settle = reduceMotion ? nil : DrawerSettle(from: position, to: release.target, timing: timing, leads: release.commit)
        SwipeTapGuard.release()
        // DrawerPose already animates Browse's conversation layer. An inherited
        // animation also interpolates the stationary sidebar's scroll/layout
        // corrections, making the DM pane drift vertically as it is uncovered.
        withAnimation(reduceMotion || drawer is BrowseDrawer ? nil : timing.animation) {
            drawer.drag = nil
            if release.commit {
                // Only Browse marks its switch; the member list animates inside the conversation.
                if let browse = drawer as? BrowseDrawer {
                    browse.releasing = true
                    withTransaction(\.browseSlide, true, navigate)
                    browse.releasing = false
                } else { navigate() }
            }
        }
    }
}

public enum WorkspaceSheet: Identifiable {
    case invitePeople(spaceID: String, channelID: String?)
    /// `joinInvite` carries a link opened from another app, or nil.
    case login, profile, createSpace, joinInvite(OpenedInviteLink?), createChannel, newDirectMessage, manageSpace, manageChannel(Channel), invitation(Space), channelInvitation(ChannelInvitation), leaveSpace, audio, connection, diagnostics, privacy, notifications
    /// A group DM's name and members, and its Leave confirmation, by conversation ID.
    case groupSettings(String), leaveGroup(String)
    /// A new channel preselected in a category, a new category, and a category's settings.
    case createChannelIn(ChannelCategory), createCategory, editCategory(ChannelCategory)
    /// The one-time offer to join the official Caper space.
    case officialSpace(OfficialSpaceOffer)
    public var id: String {
        switch self {
        case .invitePeople(let spaceID, let channelID): "invite-people-\(spaceID)-\(channelID ?? "default")"
        case .login: "login"
        case .profile: "profile"
        case .createSpace: "create-space"
        case .joinInvite(let opened): opened.map { "join-invite-\($0.id)" } ?? "join-invite"
        case .createChannel: "create-channel"
        case .newDirectMessage: "new-direct-message"
        case .manageSpace: "manage-space"
        case .manageChannel(let channel): "manage-\(channel.id)"
        case .invitation(let space): "invitation-\(space.id)"
        case .channelInvitation(let invitation): "channel-invitation-\(invitation.id)"
        case .leaveSpace: "leave-space"
        case .audio: "audio"
        case .connection: "connection"
        case .diagnostics: "diagnostics"
        case .privacy: "privacy"
        case .notifications: "notifications"
        case .groupSettings(let id): "group-settings-\(id)"
        case .leaveGroup(let id): "leave-group-\(id)"
        case .createChannelIn(let category): "create-channel-\(category.id)"
        case .createCategory: "create-category"
        case .editCategory(let category): "edit-category-\(category.id)"
        case .officialSpace: "official-space"
        }
    }
}

/// A workspace dialog's height: its content's, up to `maximum`, where the
/// dialog's own scroll view takes over. Short dialogs no longer sit in a
/// mostly empty full-height panel.
struct DialogHeight: Layout {
    let maximum: CGFloat
    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let width = proposal.width ?? subviews.first?.sizeThatFits(.unspecified).width ?? 0
        guard let content = subviews.first else { return CGSize(width: width, height: 0) }
        let ideal = content.sizeThatFits(ProposedViewSize(width: width, height: nil)).height
        return CGSize(width: width, height: min(maximum, ideal))
    }
    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        for subview in subviews {
            subview.place(at: bounds.origin, anchor: .topLeading, proposal: ProposedViewSize(bounds.size))
        }
    }
}

#if os(iOS)
private struct WorkspaceView: View {
    @Bindable var model: AppModel
    @State private var sheet: WorkspaceSheet?
    /// A rail tile's Browse channels, for ChannelSidebar once its space opens.
    @State private var browseRequest: BrowseRequest?
    @AppStorage("caper.channelSidebarWidth") private var sidebarWidth = 280.0
    @State private var sidebarDragStart: Double?
    /// The width while a drag resizes the sidebar; saved once when the drag ends.
    @State private var sidebarDragWidth: Double?
    private var liveSidebarWidth: Double { sidebarDragWidth ?? sidebarWidth }
    @FocusState private var sidebarFocused: Bool
    @AppStorage("caper.membersWidth") private var membersWidth = 220.0
    @State private var membersDragStart: Double?
    @State private var membersDragWidth: Double?
    @FocusState private var membersResizeFocused: Bool
    @State private var membersPreference: Bool?
    @State private var modalDismissDisabled = false
    @State private var profileDismissAction: ProfileDismissAction?
    @State private var browseDrawer = BrowseDrawer()
    @State private var membersDrawer = MembersDrawer()
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    private let parityFixture: String?
    private let parityMode: Bool

    init(model: AppModel) {
        self.model = model
        let environment = ProcessInfo.processInfo.environment
        parityMode = environment["CAPER_TEST_MODE"] == "parity"
        parityFixture = environment["CAPER_TEST_MODE"] == "parity" ? environment["CAPER_UI_FIXTURE"] : nil
        _sheet = State(initialValue: parityFixture == "login" ? .login : nil)
    }

    var body: some View {
        workspace
    }

    private var workspaceContent: some View {
        GeometryReader { geometry in
            let narrow = geometry.size.width <= 760
            let navigationWidth = 60 + CGFloat(min(liveSidebarWidth, sidebarMaximum(for: geometry.size.width)))
            let tilesMembers = !narrow && geometry.size.width - navigationWidth >= 540
            let membersMaximum = min(440, max(220, geometry.size.width - navigationWidth - (tilesMembers ? 320 : 64)))
            let visibleMembersWidth = min(membersMaximum, max(220, membersDragWidth ?? membersWidth))
            // An intermediate-width window must not open a member list over the
            // conversation by default. The Members control can still reveal it.
            let membersVisible = membersPreference ?? tilesMembers
            let hasMembers = model.selectedDirectMessageID == nil && model.visit == nil
            // Keep the same conversation subtree when folding, rotating or
            // resizing. Switching branches recreates ChatView's scroll/picker state.
            let layout = narrow ? AnyLayout(ZStackLayout(alignment: .leading)) : AnyLayout(HStackLayout(spacing: 0))
            let statusColumn = StatusColumn(geometry.safeAreaInsets)
            VStack(spacing: 0) {
                if let error = model.navigationError {
                    HStack {
                        Text(error).font(CaperTheme.font(12)).foregroundStyle(CaperTheme.error)
                        Spacer()
                        Button("Retry opening") { Task { await model.retryNavigation() } }
                            .disabled(model.openingSpaceID != nil)
                    }.padding(12).background(CaperTheme.surface)
                }
                // Phones slide the conversation fully over Browse, account bar and
                // all; wider windows show both.
                let conversationAvailable = !model.spaces.isEmpty || model.selectedDirectMessageID != nil || model.visit != nil
                let showsBrowse = !narrow || model.navigationOpen || !conversationAvailable
                // Past the width, so the edge shadow leaves too.
                // And past a status column, where the conversation keeps its actions.
                let travel = geometry.size.width + statusColumn.width + drawerShadowRoom
                GeometryReader { viewport in
                layout {
                    VStack(spacing: 0) {
                        HStack(spacing: 0) {
                            SpaceRail(model: model, narrow: narrow, sheet: $sheet, browseRequest: $browseRequest, showLogin: { sheet = .login }, create: { sheet = .createSpace }, openInvitation: { sheet = .invitation($0) })
                                .frame(width: 60)
                                .modifier(BrowseSwipe(open: true, enabled: narrow && sheet == nil && (model.selectedChannel != nil || model.selectedDirectMessageID != nil || model.visit != nil), navigate: { slide(open: false) }))
                            ChannelSidebar(
                                model: model,
                                sheet: $sheet,
                                browseRequest: $browseRequest,
                                narrow: narrow,
                                close: { slide(open: false) }
                            )
                            .frame(width: narrow ? nil : CGFloat(min(liveSidebarWidth, sidebarMaximum(for: geometry.size.width))))
                            .frame(maxWidth: narrow ? .infinity : CGFloat(min(liveSidebarWidth, sidebarMaximum(for: geometry.size.width))))
                            .clipShape(RoundedRectangle(cornerRadius: narrow ? CaperTheme.Radius.canvas : 0))
                            .padding(.top, narrow ? 8 : 0)
                            .padding(.trailing, narrow ? 8 : 0)
                            .overlay(alignment: .trailing) {
                                if !narrow {
                                    Color.clear
                                        .frame(width: 8).frame(maxHeight: .infinity)
                                        .contentShape(Rectangle())
                                        .modifier(ResizeCursor())
                                        .highPriorityGesture(DragGesture(minimumDistance: 1, coordinateSpace: .global).onChanged { value in
                                            sidebarFocused = true
                                            if sidebarDragStart == nil { sidebarDragStart = liveSidebarWidth }
                                            // Follow the pointer without writing preferences on every move.
                                            sidebarDragWidth = clampedSidebarWidth((sidebarDragStart ?? liveSidebarWidth) + Double(value.translation.width), viewport: geometry.size.width)
                                        }.onEnded { _ in
                                            if let width = sidebarDragWidth { sidebarWidth = width }
                                            sidebarDragWidth = nil; sidebarDragStart = nil
                                        })
                                        .simultaneousGesture(TapGesture(count: 2).onEnded {
                                            resizeSidebar(280, viewport: geometry.size.width)
                                            sidebarFocused = true
                                        })
                                        .onTapGesture { sidebarFocused = true }
                                        .focusable()
                                        .focusEffectDisabled()
                                        .focused($sidebarFocused)
                                        // A plain view is a generic group to AppKit accessibility,
                                        // which carries no value. Present the handle as a slider
                                        // so VoiceOver and tests read and adjust the width.
                                        .accessibilityRepresentation {
                                            Slider(value: Binding(
                                                get: { min(liveSidebarWidth, sidebarMaximum(for: geometry.size.width)) },
                                                set: { resizeSidebar($0, viewport: geometry.size.width) }
                                            ), in: 220...max(230, sidebarMaximum(for: geometry.size.width)), step: 10)
                                        }
                                        .accessibilityLabel("Channel sidebar width")
                                        .accessibilityIdentifier("channel-sidebar-resize")
                                        .accessibilityValue("\(Int(min(liveSidebarWidth, sidebarMaximum(for: geometry.size.width)))) pixels")
                                        .accessibilityHint("Drag to resize. Arrow keys adjust by 10 pixels; Home and End select the bounds. Double-click resets.")
                                        .onKeyPress { press in
                                            switch press.key {
                                            case .leftArrow: resizeSidebar(sidebarWidth - 10, viewport: geometry.size.width)
                                            case .rightArrow: resizeSidebar(sidebarWidth + 10, viewport: geometry.size.width)
                                            case .home: resizeSidebar(220, viewport: geometry.size.width)
                                            case .end: resizeSidebar(sidebarMaximum(for: geometry.size.width), viewport: geometry.size.width)
                                            default: return .ignored
                                            }
                                            return .handled
                                        }
                                }
                            }
                        }
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                        // Phones keep the account bar in Browse, full width beneath the
                        // channels: the conversation slides off to reveal it.
                        if narrow { AccountBar(model: model, sheet: $sheet) }
                    }
                    .frame(width: narrow ? nil : navigationWidth)
                    // Browse stays full-height behind the keyboard-sized conversation.
                    .ignoresSafeArea(narrow ? .keyboard : [], edges: .bottom)
                    .allowsHitTesting(showsBrowse)
                    .accessibilityElement(children: .contain)
                    .accessibilityHidden(!showsBrowse)
                    ZStack(alignment: .trailing) {
                        ConversationStage(model: model, narrow: narrow, browse: { slide(open: true) }, createChannel: { sheet = .createChannel }, membersVisible: membersVisible) {
                            showMembers(!membersVisible)
                        }
                        .padding(.trailing, tilesMembers && membersVisible && hasMembers ? visibleMembersWidth : 0)
                        .transformEnvironment(\.statusColumn) { $0.gap = tilesMembers && membersVisible && hasMembers ? visibleMembersWidth : 0 }
                        if hasMembers {
                            if narrow {
                                MembersOverlay(model: model, shows: membersVisible && !model.previewingChannel,
                                               width: min(280, geometry.size.width - 64)) { showMembers(false) }
                            } else if membersVisible {
                                MemberPresenceView(model: model, close: { showMembers(false) })
                                    .frame(width: visibleMembersWidth)
                                    .overlay(alignment: .leading) { membersResizeHandle(width: visibleMembersWidth, maximum: membersMaximum) }
                                    .padding(.top, tilesMembers ? 0 : 50)
                            }
                        }
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    // Returning from Browse must not reopen the keyboard on its own.
                    .environment(\.composerCovered, narrow && showsBrowse)
                    // Only backgrounds extend beyond the container safe area;
                    // foreground controls also respect Duo's asymmetric side insets.
                    .background {
                        Rectangle().fill(CaperTheme.blackout)
                            .shadow(color: .black.opacity(narrow ? 0.45 : 0), radius: 16, x: -12)
                            // And under a status column, so no blackout shows beside the conversation.
                            .ignoresSafeArea(.container, edges: [.vertical, .trailing])
                    }
                    // Size before the horizontal transform, but keep keyboard avoidance
                    // enabled. Ignoring it on this fixed-height layer shifts the whole
                    // conversation down on Duo instead of just leaving Browse full-height.
                    .frame(height: narrow ? viewport.size.height : nil, alignment: .top)
                    .modifier(BrowseLayer(showsBrowse: narrow && showsBrowse) { CGSize(width: narrow ? $0 * travel : 0, height: 0) })
                    .allowsHitTesting(!narrow || !showsBrowse)
                    .accessibilityElement(children: .contain)
                    .accessibilityHidden(narrow && showsBrowse)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .clipShape(SideClip(trailing: statusColumn.width))
                .environment(\.statusColumn, statusColumn)
                .onChange(of: travel, initial: true) { _, travel in browseDrawer.travel = max(travel, 1) }
                .onChange(of: narrow, initial: true) { _, narrow in
                    model.narrowLayout = narrow
                    // A gesture from the previous layout must not leave the
                    // conversation partially translated on the new display.
                    browseDrawer.drag = nil
                    browseDrawer.settle = nil
                    browseDrawer.rest = narrow && showsBrowse ? 1 : 0
                }
                // A model change (a channel that finished opening) slides too:
                // `DrawerPose` records it, so a finger can catch the conversation mid-slide.
                .onChange(of: showsBrowse) { _, shows in if narrow && shows { endEditing() } }
                }
            }
            // The reader measures the keyboard-avoiding viewport; each layer
            // owns whether its contents resize or remain behind the keyboard.
            .frame(width: narrow ? geometry.size.width : nil, height: narrow ? geometry.size.height : nil, alignment: .topLeading)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: narrow ? .topLeading : .center)
            .background(CaperTheme.blackout)
            .environment(browseDrawer)
            .environment(membersDrawer)
        }
    }

    /// Buttons switch with the steady tap slide. A released swipe keeps the
    /// curve it set to match the finger's speed.
    private func slide(open: Bool) {
        if browseDrawer.releasing { model.navigationOpen = open; return }
        guard model.navigationOpen != open else { return }
        browseDrawer.slide(to: open ? 1 : 0, timing: .tap, reduceMotion: reduceMotion)
        // The recorded slide moves only the conversation, not Browse's contents.
        var transaction = Transaction(animation: nil)
        transaction.browseSlide = true
        withTransaction(transaction) { model.navigationOpen = open }
    }

    /// Opens or closes the member list. Recorded first, so a closing phone
    /// panel keeps its list in view until it has slid away.
    private func showMembers(_ visible: Bool) {
        guard membersPreference != visible else { return }
        membersDrawer.slide(to: visible ? 1 : 0, timing: .tap, reduceMotion: reduceMotion)
        membersPreference = visible
    }

    /// The hidden view stays in place to slide back, so it must not keep the keyboard.
    private func endEditing() {
        UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
    }

    private var workspace: some View {
        ZStack {
            workspaceContent
                .disabled(modalSheet.wrappedValue != nil)
                // Hide this container without overriding its children's own
                // hidden states when the workspace becomes accessible again.
                .accessibilityElement(children: .contain)
                .accessibilityHidden(modalSheet.wrappedValue != nil)
            // A sibling, not an overlay on disabled content: modal controls must
            // retain their own hit-testing, keyboard and accessibility environment.
            if let item = modalSheet.wrappedValue {
                GeometryReader { geometry in
                    // As on web, a dialog fits its content and hangs from a fixed top
                    // edge, so loading, errors and save bars only extend it downward.
                    let top = max(16, geometry.size.height * 0.1)
                    ZStack(alignment: .top) {
                        Color.black.opacity(0.55).ignoresSafeArea()
                            .onTapGesture {
                                if item.id == "profile" { profileDismissAction?.action() }
                                else if !modalDismissDisabled { sheet = nil }
                            }
                            .accessibilityHidden(true)
                            .modifier(Entrance.scrim)
                        DialogHeight(maximum: min(680, max(1, geometry.size.height - top - 16))) {
                            // A request finishing after its dialog was dismissed must
                            // not close the dialog that replaced it.
                            WorkspaceSheetView(item: item, model: model, show: { sheet = $0 }) { if sheet?.id == item.id { sheet = nil } }
                                .id(item.id)
                        }
                            .frame(width: min(item.id.contains("manage") ? 600 : 560, geometry.size.width - 32))
                            .background(CaperTheme.surface.onTapGesture {})
                            .clipShape(RoundedRectangle(cornerRadius: CaperTheme.Radius.dialog))
                            .overlay(RoundedRectangle(cornerRadius: CaperTheme.Radius.dialog).stroke(CaperTheme.border))
                            .shadow(color: .black.opacity(0.3), radius: 24, y: 12)
                            .modifier(Entrance.dialog)
                            .padding(.top, top)
                            .accessibilityAddTraits(.isModal)
                            .onPreferenceChange(DialogDismissDisabled.self) { modalDismissDisabled = $0 }
                            .onPreferenceChange(ProfileDismissPreference.self) { profileDismissAction = $0 }
                    }.frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            }
        }
        .modifier(LoginPresentation(sheet: $sheet, model: model))
        // Timeline, thread and (on the Mac) pinned attachments open here, over the whole window.
        .modifier(MediaViewerHost())
        // The channel and thread composers' files open in the editor here too.
        .modifier(AttachmentEditorHost())
        .onChange(of: sheet?.id, initial: true) { _, new in
            modalDismissDisabled = false
            if new != "profile" { profileDismissAction = nil }
            model.whatsNew.workspaceModalOpen = new != nil
        }
        .onDisappear { model.whatsNew.workspaceModalOpen = false }
        // A link opened from another app replaces any open dialog.
        .onChange(of: model.deliverableInviteLink?.id, initial: true) { _, _ in
            if let link = model.takeInviteLink() { sheet = .joinInvite(link) }
        }
        .onChange(of: model.notificationInvitation, initial: true) { _, invitation in
            if let invitation { sheet = .invitation(invitation); model.notificationInvitation = nil }
        }
        .onChange(of: model.notificationChannelInvitation, initial: true) { _, invitation in
            if let invitation { sheet = .channelInvitation(invitation); model.notificationChannelInvitation = nil }
        }
        .task(id: model.detail?.space.id) {
            guard sheet == nil, model.detail != nil else { return }
            if parityFixture == "manage-space" || parityFixture == "modal" { sheet = .manageSpace }
            else if parityFixture == "manage-channel", let channel = model.detail?.channels.first(where: { $0.private }) { sheet = .manageChannel(channel) }
            else if parityFixture == "new-direct-message" { sheet = .newDirectMessage }
            else if CaperRuntime.voiceRosterFixtures.contains(parityFixture ?? "") { CaperRuntime.showVoiceRosterPreview(model) }
            else if parityFixture == "whats-new" { CaperRuntime.showWhatsNewPreview(model) }
        }
        .overlay(alignment: .topLeading) { if parityMode { ParityPasteboardProbe() } }
    }

    private func sidebarMaximum(for viewport: CGFloat) -> Double {
        max(220, min(440, Double(viewport) - 60 - 320))
    }

    private func clampedSidebarWidth(_ value: Double, viewport: CGFloat) -> Double {
        min(sidebarMaximum(for: viewport), max(220, value.rounded()))
    }

    private func resizeSidebar(_ value: Double, viewport: CGFloat) {
        sidebarWidth = clampedSidebarWidth(value, viewport: viewport)
    }

    private func membersResizeHandle(width: Double, maximum: Double) -> some View {
        func resize(_ value: Double) { membersWidth = min(maximum, max(220, value.rounded())) }
        return Color.clear.frame(width: 8).frame(maxHeight: .infinity)
            .contentShape(Rectangle())
            .modifier(ResizeCursor())
            .highPriorityGesture(DragGesture(minimumDistance: 1, coordinateSpace: .global).onChanged { value in
                membersResizeFocused = true
                if membersDragStart == nil { membersDragStart = width }
                membersDragWidth = min(maximum, max(220, (membersDragStart ?? width) - Double(value.translation.width)))
            }.onEnded { _ in
                if let width = membersDragWidth { resize(width) }
                membersDragWidth = nil; membersDragStart = nil
            })
            .simultaneousGesture(TapGesture(count: 2).onEnded { resize(220); membersResizeFocused = true })
            .onTapGesture { membersResizeFocused = true }
            .focusable().focusEffectDisabled().focused($membersResizeFocused)
            .accessibilityRepresentation {
                if maximum > 220 {
                    // A live window resize can leave less than one 10pt step.
                    // SwiftUI traps when a stepped slider has zero intervals.
                    Slider(value: Binding(get: { width }, set: { resize($0) }),
                           in: 220...maximum, step: min(10, maximum - 220))
                } else { Text("\(Int(width)) pixels") }
            }
            .accessibilityLabel("Member list width")
            .accessibilityIdentifier("members-panel-resize")
            .accessibilityValue("\(Int(width)) pixels")
            .accessibilityHint("Drag to resize. Left widens and Right narrows by 10 pixels; Home and End select the bounds. Double-click resets.")
            .onKeyPress { press in
                switch press.key {
                case .leftArrow: resize(width + 10)
                case .rightArrow: resize(width - 10)
                case .home: resize(220)
                case .end: resize(maximum)
                default: return .ignored
                }
                return .handled
            }
            .onDisappear { membersDragWidth = nil; membersDragStart = nil }
    }

    private var modalSheet: Binding<WorkspaceSheet?> {
        Binding(get: { if case .login = sheet { return nil }; return sheet }, set: { sheet = $0 })
    }
}
#endif

#if os(iOS)
private struct LoginPresentation: ViewModifier {
    @Binding var sheet: WorkspaceSheet?
    @Bindable var model: AppModel
    private var presented: Binding<Bool> {
        Binding(get: { if case .login = sheet { return true }; return false }, set: { if !$0 { sheet = nil } })
    }

    @ViewBuilder func body(content: Content) -> some View {
        content.fullScreenCover(isPresented: presented) {
            LoginPage(model: model) { sheet = nil }.presentationBackground(CaperTheme.blackout)
        }
    }
}
#endif

#if os(iOS)
/// Each request is new, so a repeat for the same space still opens Browse.
private struct BrowseRequest: Equatable {
    let spaceID: String
    let id = UUID()
}

private struct SpaceRail: View {
    @Bindable var model: AppModel
    let narrow: Bool
    @Binding var sheet: WorkspaceSheet?
    @Binding var browseRequest: BrowseRequest?
    let showLogin: () -> Void
    let create: () -> Void
    let openInvitation: (Space) -> Void
    private var createHelp: String {
        if model.account == nil { return "Sign in to create a space" }
        if model.canCreateSpace { return "Create space" }
        return "Space limit reached (\(model.limits?.ownedSpaces ?? 20) owned, \(model.limits?.totalSpaces ?? 100) total)"
    }
    var body: some View {
        // A classic (always shown) scroller would squeeze the tiles off-centre in the 60pt rail.
        ScrollView(.vertical, showsIndicators: false) {
            VStack(spacing: 10) {
                ForEach(model.spaces) { space in
                    SpaceRailButton(model: model, space: space, narrow: narrow)
                        // Press and hold: the space name's menu, beside the tile.
                        .contextMenu { if space.demo != true, model.account != nil { menu(for: space) } }
                }
                if !model.invitations.isEmpty {
                    Text("INVITES").font(CaperTheme.font(8, weight: .bold)).foregroundStyle(CaperTheme.muted)
                        .accessibilityLabel("Pending invitations")
                    ForEach(model.invitations) { invitation in
                        Button { if !SwipeTapGuard.swiping { openInvitation(invitation) } } label: {
                            SpaceIconTile(name: invitation.name, picture: invitation.iconPicture, size: 40, fill: CaperTheme.surface)
                                .overlay(RoundedRectangle(cornerRadius: ProfilePicturePolicy.cornerRadius(side: 40)).stroke(CaperTheme.terracottaBright, style: StrokeStyle(lineWidth: 1, dash: [3])))
                        }.buttonStyle(.plain).modifier(ControlHover()).help("Invitation to \(invitation.name)").accessibilityLabel("Invitation to \(invitation.name)")
                    }
                }
                Button(action: SwipeTapGuard.unlessSwiping(model.account == nil ? showLogin : create)) {
                    CaperIcon(name: "plus", size: 20).foregroundStyle(CaperTheme.terracottaBright)
                        .frame(width: narrow ? 44 : 40, height: narrow ? 44 : 40)
                        .background(CaperTheme.surface)
                        .clipShape(RoundedRectangle(cornerRadius: ProfilePicturePolicy.cornerRadius(side: 40)))
                        .overlay(RoundedRectangle(cornerRadius: ProfilePicturePolicy.cornerRadius(side: 40)).stroke(CaperTheme.border, style: StrokeStyle(lineWidth: 1, dash: [4])))
                }
                // Stays enabled at the space limit: the dialog also joins by invite link.
                .buttonStyle(.plain).modifier(ControlHover())
                .help(createHelp)
            }.padding(.vertical, 14).frame(maxWidth: .infinity)
        }
        .background(CaperTheme.blackout)
        .overlay(alignment: .trailing) { if !narrow { Rectangle().fill(CaperTheme.border).frame(width: 1) } }
    }

    /// The space name's menu for `space`; Browse and the dialogs open it first.
    @ViewBuilder private func menu(for space: Space) -> some View {
        Button { open(space) { browseRequest = BrowseRequest(spaceID: space.id) } } label: { Label("Browse channels", systemImage: "magnifyingglass") }
        Divider()
        SpaceNotificationItems(model: model, spaceID: space.id)
        Divider()
        if model.can(Permission.createInvites, in: space) {
            Button { open(space) { sheet = .invitePeople(spaceID: space.id, channelID: nil) } } label: { Label("Invite people…", systemImage: "person.badge.plus") }
        }
        if model.canOpenSpaceSettings(space) {
            Button { open(space) { sheet = .manageSpace } } label: { Label("Space settings", systemImage: "gearshape") }
        }
        // The owner can't leave their own space.
        if space.ownerId != model.account?.id {
            Button(role: .destructive) { open(space) { sheet = .leaveSpace } } label: { Label("Leave space", systemImage: "rectangle.portrait.and.arrow.right") }
        }
    }

    private func open(_ space: Space, then action: @escaping () -> Void) {
        guard model.detail?.space.id != space.id else { return action() }
        Task {
            await model.select(space: space)
            if model.detail?.space.id == space.id { action() }
        }
    }
}
#endif

/// One space in the rail. Kept out of SpaceRail's body so the Swift type
/// checker handles each piece in reasonable time.
#if os(iOS)
struct SpaceRailButton: View {
    @Bindable var model: AppModel
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var hovered = false
    /// The selection glow's strength: blooms past 1, then settles at 1.
    @State private var glow: Double = 0
    let space: Space
    let narrow: Bool
    private var selected: Bool { model.selectedSpaceID == space.id }
    private var name: String { space.demo == true ? "Caper" : space.name }
    private let corner: CGFloat = 12
    private var muted: Bool { space.demo != true && model.notificationsMuted(.space(space.id)) }
    private var unread: Bool { model.unreadSpaces.contains { $0.id == space.id } }
    /// The dot means anything new; the count is only mentions and replies to you.
    private var mentionCount: Int { model.unreadSpaces.first { $0.id == space.id }?.channels.reduce(0) { $0 + ($1.mentionCount ?? 0) } ?? 0 }
    private var connected: Bool { model.account != nil && model.voice.phase == .connected && model.voice.context?.spaceID == space.id }
    private var voiceActive: Bool { model.account != nil && (connected || model.voiceActivitySpaceIDs.contains(space.id)) }
    private var state: String {
        let base: String = model.openingSpaceID == space.id ? "Opening" : selected ? "Selected" : ""
        let mentions = mentionCount > 0 ? "\(mentionCount) \(mentionCount == 1 ? "mention" : "mentions")" : ""
        return [base, unread ? "Unread messages" : "", mentions, muted ? "Muted" : "", connected ? "Connected to voice" : voiceActive ? "Voice active" : ""].filter { !$0.isEmpty }.joined(separator: ", ")
    }

    var body: some View {
        Button { if !SwipeTapGuard.swiping { Task { await model.select(space: space) } } } label: {
            // The space's icon fills the tile; badges stay on top of it.
            SpaceIconTile(name: space.demo == true ? "C" : space.name, picture: space.iconPicture, size: narrow ? 44 : 40,
                          fill: CaperTheme.surface, corner: corner, dimmed: muted)
                .overlay(alignment: .topLeading) { mutedBadge }
                .overlay(alignment: .topTrailing) {
                    if voiceActive {
                        CaperIcon(name: "volume-2", size: 11)
                            .foregroundStyle(CaperTheme.text)
                            .frame(width: 18, height: 18)
                            .background(Circle().fill(connected ? CaperTheme.voiceSessionGreen : CaperTheme.blackout))
                            .overlay(Circle().stroke(CaperTheme.blackout, lineWidth: 2))
                            .offset(x: 3, y: -3).accessibilityHidden(true)
                    }
                }
                // Selected: a terracotta ring and soft outer glow. Hover: a quiet outline.
                .background {
                    // The opaque surface keeps a muted (translucent) icon from showing the ring through it.
                    ZStack {
                        RoundedRectangle(cornerRadius: corner + 1).fill(CaperTheme.terracotta.opacity(0.9 * min(glow, 1)))
                            .padding(-1)
                            .shadow(color: CaperTheme.terracotta.opacity(0.36 * glow), radius: 6 + 3 * max(glow - 1, 0))
                        RoundedRectangle(cornerRadius: corner).fill(CaperTheme.surface)
                    }
                }
                .overlay {
                    if hovered && !selected {
                        RoundedRectangle(cornerRadius: corner + 1).stroke(CaperTheme.border, lineWidth: 1).padding(-0.5)
                    }
                }
                .overlay(alignment: .bottomTrailing) {
                    if mentionCount > 0 {
                        Text(mentionCount > 99 ? "99+" : "\(mentionCount)")
                            .font(CaperTheme.font(11, weight: .bold)).monospacedDigit()
                            .foregroundStyle(CaperTheme.text)
                            .padding(.horizontal, 4).frame(minWidth: 18, minHeight: 18)
                            .background(Capsule().fill(CaperTheme.terracotta))
                            .overlay(Capsule().stroke(CaperTheme.blackout, lineWidth: 2))
                            .offset(x: 3, y: 3).accessibilityHidden(true)
                    }
                }
        }
        .buttonStyle(.plain).help(name)
        .modifier(NavigationPrefetchModifier { model.prefetch(space: space) })
        .accessibilityLabel(name)
        .accessibilityValue(state)
        .onHover { hovered = $0 }
        // New messages: a small dot in the rail margin, beside the tile.
        .overlay(alignment: .leading) {
            if unread {
                Circle().fill(CaperTheme.text).frame(width: 6, height: 6).offset(x: -7)
                    .transition(reduceMotion ? .identity : .opacity.combined(with: .offset(x: -4)))
                    .accessibilityHidden(true)
            }
        }
        .animation(reduceMotion ? nil : .easeOut(duration: 0.2), value: unread)
        .onAppear { glow = selected ? 1 : 0 }
        .onChange(of: selected) { _, selected in bloom(selected) }
    }

    /// Selection blooms in and settles; deselection is instant.
    private func bloom(_ selected: Bool) {
        guard selected, !reduceMotion else {
            glow = selected ? 1 : 0
            return
        }
        glow = 0
        withAnimation(.easeOut(duration: 0.3)) { glow = 1.5 }
        withAnimation(.easeOut(duration: 0.4).delay(0.3)) { glow = 1 }
    }

    /// A muted space: a small bell-slash on the rail tile.
    @ViewBuilder private var mutedBadge: some View {
        if muted {
            MutedBell(size: 9)
                .frame(width: 16, height: 16)
                .background(Circle().fill(CaperTheme.blackout))
                .offset(x: -4, y: -4)
        }
    }
}
#endif

#if os(iOS)
private struct ChannelSidebar: View {
    @Bindable var model: AppModel
    @Binding var sheet: WorkspaceSheet?
    @Binding var browseRequest: BrowseRequest?
    let narrow: Bool
    let close: () -> Void
    @State private var channelsExpanded = true
    @AppStorage("caper.channelSidebarChannelsShare") private var channelsShare = 0.5
    @State private var dividerDragStart: Double?
    @State private var dividerDragShare: Double?
    @State private var dividerFrame: CGRect = .null
    @FocusState private var dividerFocused: Bool
    @State private var channelSearch = ""
    @State private var searchFrame: CGRect = .null
    @State private var browsing = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// People often type the name as it is shown, with its `#` (as on web).
    private var channelQuery: String {
        channelSearch.trimmingCharacters(in: .whitespaces).drop(while: { $0 == "#" }).trimmingCharacters(in: .whitespaces)
    }
    /// Web's Browse channels search: trimmed, without leading "#"s.
    private var browseSearch: String {
        let trimmed = channelSearch.trimmingCharacters(in: .whitespacesAndNewlines)
        return String(trimmed.drop(while: { $0 == "#" })).trimmingCharacters(in: .whitespacesAndNewlines)
    }
    private var browseResults: [Channel] {
        let search = browseSearch
        return (model.detail?.channels ?? []).filter { search.isEmpty || $0.name.localizedCaseInsensitiveContains(search) }
    }
    /// The space menu: Browse, notifications and mute, then settings or leave.
    @ViewBuilder private var spaceMenuItems: some View {
        Button {
            browsing.toggle()
            channelSearch = ""
        } label: {
            Label(browsing ? "Exit Browse channels" : "Browse channels", systemImage: browsing ? "xmark" : "magnifyingglass")
        }
        if let space = model.detail?.space, space.demo != true, model.account != nil {
            Divider()
            SpaceNotificationItems(model: model, spaceID: space.id)
            Divider()
            if let icon = space.iconPicture {
                Button { UIPasteboard.general.url = icon.url } label: { Label("Copy space icon link", systemImage: "link") }
            }
        }
        if let space = model.detail?.space, space.demo != true, model.can(Permission.createInvites) {
            Button { sheet = .invitePeople(spaceID: space.id, channelID: nil) } label: { Label("Invite people…", systemImage: "person.badge.plus") }
        }
        if model.canOpenSpaceSettings {
            Button { sheet = .manageSpace } label: { Label("Space settings", systemImage: "gearshape") }
        }
        // The owner can't leave their own space.
        if !model.isOwner && model.account != nil && model.detail?.space.demo != true {
            Button(role: .destructive) { sheet = .leaveSpace } label: { Label("Leave space", systemImage: "rectangle.portrait.and.arrow.right") }
        }
    }
    /// The Channels pane: live voice, joined channels, Browse and invitations.
    /// Kept out of `body` so the compiler type-checks each pane on its own.
    @ViewBuilder private var channelsList: some View {
        VStack(alignment: .leading, spacing: 0) {
            // Voice with no row here (a call in another space, a visit's
            // room), above the channels; live rows grow into cards in place.
            LiveNowSection(model: model, narrow: narrow)
            HStack {
                Button { if !SwipeTapGuard.swiping { channelsExpanded.toggle() } } label: {
                    HStack(spacing: 6) {
                        // One chevron that turns, as for message requests.
                        CaperIcon(name: "chevron-down")
                            .rotationEffect(.degrees(channelsExpanded ? 0 : -90))
                            .animation(reduceMotion ? nil : .easeOut(duration: 0.15), value: channelsExpanded)
                        Text("Channels")
                        Text("\(model.detail?.channels.filter(\.joined).count ?? 0)").font(CaperTheme.font(10, weight: .bold))
                    }.font(CaperTheme.font(12, weight: .bold)).foregroundStyle(CaperTheme.muted)
                        // The header's full 44pt height is the target, not just its text.
                        .frame(maxHeight: .infinity).contentShape(Rectangle())
                }.buttonStyle(.plain).modifier(ControlHover())
                    .accessibilityValue(channelsExpanded ? "Expanded" : "Collapsed")
                    .accessibilityIdentifier("channels-toggle")
                Spacer()
                if model.can(Permission.manageChannels) {
                    let createHelp = model.canCreateChannel ? "Create channel" : "Channel limit reached (\(model.limits?.channelsPerSpace ?? 100))"
                    Button { if !SwipeTapGuard.swiping { sheet = .createChannel } } label: { CaperIcon(name: "plus") }
                        .buttonStyle(SidebarIconButton()).disabled(!model.canCreateChannel).help(createHelp).accessibilityLabel("Create channel")
                    // Web's owner-only Channel options menu.
                    Menu {
                        Button("Create channel") { sheet = .createChannel }.disabled(!model.canCreateChannel)
                        Button("\(channelsExpanded ? "Collapse" : "Expand") channels") { channelsExpanded.toggle() }
                    } label: { CaperIcon(name: "ellipsis") }
                        .menuStyle(.borderlessButton).menuIndicator(.hidden)
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle()).modifier(ControlHover())
                        .help("Channel options").accessibilityLabel("Channel options")
                }
            }.frame(height: 44)

            // Collapsed, Channels still lists the open channel and its live
            // rows (your call's card and rooms with people in voice).
            // "Hide muted channels" leaves rows out through channelGroups; keep the space's order.
            let shown = Set(model.channelGroups.flatMap(\.channels).map(\.id))
            let rows = LiveNow.listed(model.detail?.channels.filter { $0.joined && shown.contains($0.id) } ?? [], expanded: channelsExpanded) {
                channelStaysListed(model, $0)
            }
            if !rows.isEmpty {
                VStack(spacing: 3) {
                    ForEach(rows) { channel in
                        ChannelSidebarItem(model: model, sheet: $sheet, channel: channel, narrow: narrow)
                    }
                }
            }

            if browsing {
            TextField("Search channels", text: $channelSearch).textFieldStyle(CaperTextFieldStyle()).padding(.vertical, 6)
                .onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { searchFrame = $0 }
            if browseResults.isEmpty {
                Text(channelSearch.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? "This space has no channels yet." : "No channels match your search.")
                    .font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted).padding(.vertical, 8)
                    .accessibilityIdentifier("browse-channels-empty")
            }
            ForEach(browseResults) { channel in
                HStack(spacing: 4) {
                    // Includes unjoined channels, such as one where you were mentioned.
                    let unread = model.channelUnread(channel.id)
                    Button { if !SwipeTapGuard.swiping { Task { await model.select(channel: channel) } } } label: {
                        HStack {
                            CaperIcon(name: channel.private ? "lock" : "hash", size: 16); Text(channel.name).lineLimit(1); Spacer()
                            if unread { Circle().fill(CaperTheme.text).frame(width: 6, height: 6).accessibilityHidden(true) }
                            if channel.joined { Text("Joined").font(CaperTheme.font(10)) }
                        }
                        // The whole row is the target, including the gap before Joined/Preview.
                        .padding(.vertical, 6)
                        .frame(minHeight: 44)
                        .contentShape(Rectangle())
                    }.buttonStyle(.plain).modifier(ControlHover())
                        .accessibilityLabel("\(channel.name)\(channel.private ? ", private" : ""), \(channel.joined ? "Joined" : "Not joined")")
                        .accessibilityValue(unread ? "Unread activity" : "")
                    // Web's Manage button, also for channels you haven't joined.
                    if model.canOpenChannelSettings {
                        Button { if !SwipeTapGuard.swiping { sheet = .manageChannel(channel) } } label: { CaperIcon(name: "settings", size: 16) }
                            .buttonStyle(SidebarIconButton()).help("Manage \(channel.name)")
                            .accessibilityLabel("Manage \(channel.name)")
                    }
                }
            }
            }
            if let invitations = model.detail?.channelInvitations, !invitations.isEmpty {
                Text("Private invitations").font(CaperTheme.font(12, weight: .bold)).foregroundStyle(CaperTheme.muted).padding(.top, 12)
                ForEach(invitations) { invitation in
                    Button { if !SwipeTapGuard.swiping { sheet = .channelInvitation(invitation) } } label: {
                        // Inrond like the channel rows, with the whole row as the target.
                        Text("#\(invitation.channel.name) · from @\(invitation.inviter.username)").lineLimit(1)
                            .font(CaperTheme.font(13, weight: .medium))
                            .frame(maxWidth: .infinity, alignment: .leading).padding(.vertical, 6)
                            .frame(minHeight: 44)
                            .contentShape(Rectangle())
                    }.buttonStyle(.plain).modifier(ControlHover())
                }
            }

            if let error = model.error ?? model.directMessagesError {
                Text(error).font(CaperTheme.font(11)).foregroundStyle(CaperTheme.error).padding(8)
            }
        }.padding(.horizontal, 16)
    }

    /// The draggable rule between Channels and Direct messages (also a slider
    /// for VoiceOver and the arrow keys).
    private func sectionDivider(height dividerHeight: Double, available: Double, lower: Double, split: Double) -> some View {
        Color.clear.frame(height: dividerHeight)
            .contentShape(Rectangle())
            .overlay { Rectangle().fill(CaperTheme.border).frame(height: 1) }
            .modifier(ResizeCursor(vertical: true))
            .onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { dividerFrame = $0 }
            .onDisappear { dividerFrame = .null; dividerDragShare = nil; dividerDragStart = nil }
            .gesture(DragGesture(minimumDistance: 1).onChanged { value in
                if dividerDragStart == nil { dividerDragStart = split }
                dividerDragShare = min(max((dividerDragStart ?? split) + Double(value.translation.height) / max(available, 1), lower), 1 - lower)
            }.onEnded { _ in
                if let share = dividerDragShare { channelsShare = share }
                dividerDragShare = nil; dividerDragStart = nil
            })
            .simultaneousGesture(TapGesture(count: 2).onEnded { channelsShare = 0.5 })
            .focusable().focusEffectDisabled().focused($dividerFocused)
            .accessibilityRepresentation {
                // Newer iOS gives the representation the enclosing
                // "channel-browser" identifier unless it carries its own.
                Slider(value: Binding(get: { split }, set: { channelsShare = $0 }), in: lower...1 - lower, step: 0.05)
                    .accessibilityIdentifier("sidebar-sections-resize")
            }
            .accessibilityLabel("Channels and direct messages divider")
            .accessibilityIdentifier("sidebar-sections-resize")
            .accessibilityValue("\(Int(split * 100)) percent channels")
            .accessibilityHint("Drag to resize the channel and direct message lists.")
            .onKeyPress { press in
                switch press.key {
                case .upArrow: channelsShare = max(lower, split - 10 / max(available, 1))
                case .downArrow: channelsShare = min(1 - lower, split + 10 / max(available, 1))
                case .home: channelsShare = lower
                case .end: channelsShare = 1 - lower
                default: return .ignored
                }
                return .handled
            }
    }

    /// The Direct messages pane, beneath the resizable divider.
    private func directMessagesList(rowHeight directRowHeight: CGFloat) -> some View {
        VStack(spacing: 0) {
            HStack {
                Text("Direct messages").font(CaperTheme.font(12, weight: .bold)).foregroundStyle(CaperTheme.muted)
                Spacer()
                Button { if !SwipeTapGuard.swiping { sheet = .newDirectMessage } } label: { CaperIcon(name: "plus") }
                    .buttonStyle(SidebarIconButton()).accessibilityLabel("New direct message")
            }.padding(.horizontal, 16).frame(height: directRowHeight)
                VStack(spacing: 2) {
                    if !model.messageRequests.isEmpty {
                        MessageRequestsRow(model: model, narrow: narrow, rowHeight: directRowHeight)
                        if !narrow && model.showingMessageRequests {
                            MessageRequestsList(model: model, pushed: false)
                        }
                    }
                    if let account = model.account {
                        let selfConversation = model.directMessages.first { $0.isSelf(accountID: account.id) }
                        Button { if !SwipeTapGuard.swiping { Task { await model.openSelfDirectMessage() } } } label: {
                            HStack(spacing: 9) {
                                Avatar(name: account.displayName ?? account.username ?? "You", size: 20, avatarID: account.avatarId, picture: account.avatarPicture).frame(width: 24, height: 20)
                                Text(account.displayName ?? account.username ?? "You").lineLimit(1)
                                    .font(CaperTheme.font(13, weight: selfConversation?.unread == true ? .bold : .medium))
                                    .foregroundStyle(selfConversation?.unread == true ? CaperTheme.text : (selfConversation.map { model.selectedDirectMessageID == $0.id } == true ? CaperTheme.text : CaperTheme.muted))
                                Text("you").font(CaperTheme.font(10, weight: .bold)).foregroundStyle(CaperTheme.muted)
                                    .fixedSize(horizontal: true, vertical: false)
                                Spacer()
                                if selfConversation?.unread == true { DirectUnreadBadge(count: selfConversation?.unreadCount) }
                            }.font(CaperTheme.font(13, weight: .medium))
                                .foregroundStyle(selfConversation.map { model.selectedDirectMessageID == $0.id } == true ? CaperTheme.text : CaperTheme.muted)
                                .padding(.horizontal, 9).frame(height: directRowHeight)
                                .background(selfConversation.map { model.selectedDirectMessageID == $0.id } == true ? CaperTheme.terracotta.opacity(0.16) : Color.clear)
                                .clipShape(RoundedRectangle(cornerRadius: CaperTheme.Radius.control))
                                .contentShape(Rectangle())
                        }.buttonStyle(.plain).disabled(model.busy)
                            .modifier(NavigationPrefetchModifier {
                                if let selfConversation { model.prefetch(directMessage: selfConversation) }
                            })
                            .accessibilityIdentifier("dm-self")
                    }
                    ForEach(model.visibleDirectMessages.filter { !$0.isSelf(accountID: model.account?.id) }) { conversation in
                        DirectMessageSidebarRow(model: model, conversation: conversation, rowHeight: directRowHeight)
                    }
                }.padding(.horizontal, 16).padding(.top, 2)
            Button {
                guard !SwipeTapGuard.swiping else { return }
                sheet = .newDirectMessage
            } label: {
                HStack(spacing: 9) {
                    CaperIcon(name: "plus", size: 17).frame(width: 24)
                    Text("New message")
                    Spacer()
                }
                .font(CaperTheme.font(13, weight: .medium)).foregroundStyle(CaperTheme.muted)
                .padding(.horizontal, 9).frame(minHeight: directRowHeight)
                .contentShape(Rectangle())
            }.buttonStyle(.plain).modifier(ControlHover()).padding(.horizontal, 16)
                .accessibilityIdentifier("new-message")
        }.padding(.top, 6).padding(.bottom, 8)
    }

    var body: some View {
        VStack(spacing: 0) {
                    HStack(spacing: 6) {
                        Menu {
                            spaceMenuItems
                        } label: {
                            HStack {
                                Text(model.detail?.space.demo == true ? "Caper" : model.detail?.space.name ?? "Caper").font(CaperTheme.font(15, weight: .bold)).lineLimit(1)
                                Spacer(); if model.detail?.space.demo != true { CaperIcon(name: "chevron-down") }
                            }.contentShape(Rectangle())
                        }
                        // .button with a plain style draws this label as laid out; the
                        // macOS 26 SDK's borderless menus centre it and tint it with the accent.
                        .menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden).disabled(model.detail?.space.demo == true)
                            .foregroundStyle(CaperTheme.text)
                            .modifier(ControlPointer())
                            .accessibilityLabel(model.detail?.space.demo == true ? "Caper" : model.detail?.space.name ?? "Caper")
                            .accessibilityIdentifier("selected-space-name")
                        if narrow { Button(action: SwipeTapGuard.unlessSwiping(close)) { CaperIcon(name: "x") }.buttonStyle(SidebarIconButton()).accessibilityLabel("Close navigation") }
                    }
                    .padding(.horizontal, 16).frame(height: 50)
                    .overlay(alignment: .bottom) { Rectangle().fill(CaperTheme.border).frame(height: 1) }
            NotificationErrorRow(model: model)

            Group {
                if model.showingFeedback && model.isFeedbackTeam && model.account != nil {
                    // The account panel's Feedback row pushes the inbox in place of the lists.
                    ScrollView { FeedbackInboxList(model: model, pushed: true) }
                } else if narrow && model.showingMessageRequests && model.account != nil {
                    // Phones push the requests list in place of the channel list.
                    ScrollView { MessageRequestsList(model: model, pushed: true) }
                } else {
                GeometryReader { geometry in
                let dividerHeight = narrow ? 24.0 : 12.0
                let available = max(0, geometry.size.height - (model.account == nil ? 0 : dividerHeight))
                let minimum = min(96.0, available / 3)
                let lower = minimum / max(available, 1)
                let split = min(max(dividerDragShare ?? channelsShare, lower), 1 - lower)
                VStack(spacing: 0) {
                ScrollView {
                channelsList
                }
                .frame(height: model.account == nil ? available : available * split)
            if model.account != nil {
                sectionDivider(height: dividerHeight, available: available, lower: lower, split: split)
                ScrollView {
                let directRowHeight: CGFloat = 44
                directMessagesList(rowHeight: directRowHeight)
                }
                .frame(height: available * (1 - split))
            }
                }
                }
            }
            }
            .modifier(FeedbackPullToRefresh(enabled: model.showingFeedback && model.isFeedbackTeam && model.account != nil) { await model.refreshFeedback() })
            .accessibilityIdentifier("channel-browser")
            if !narrow { AccountBar(model: model, sheet: $sheet) }
        }
        .modifier(BrowseSwipe(open: true, enabled: narrow && sheet == nil && (model.selectedChannel != nil || model.selectedDirectMessageID != nil || model.visit != nil), excludedStart: browsing ? searchFrame : .null, excludedResize: dividerFrame, navigate: close))
        // Browse belongs to the space it was opened in.
        // A rail tile's Browse channels survives the switch to its space.
        .onChange(of: model.selectedSpaceID) { _, id in
            if browseRequest?.spaceID != id { browsing = false }
            channelSearch = ""
        }
        .onChange(of: browseRequest) { _, request in
            if let request, request.spaceID == model.detail?.space.id { browsing = true; channelSearch = "" }
        }
        .background(CaperTheme.sidebar)
        .overlay(alignment: .trailing) { if !narrow { Rectangle().fill(CaperTheme.border).frame(width: 1) } }
    }
}
#endif

private struct DirectUnreadBadge: View {
    let count: Int?

    var body: some View {
        if let count, count > 0 {
            Text(count > 99 ? "99+" : String(count))
                .font(CaperTheme.font(10, weight: .bold)).foregroundStyle(CaperTheme.text)
                .padding(.horizontal, 6).padding(.vertical, 2)
                .background(CaperTheme.terracotta, in: Capsule())
                .fixedSize().accessibilityLabel("\(count) unread messages")
        } else {
            Circle().fill(CaperTheme.terracottaBright).frame(width: 8, height: 8).accessibilityLabel("Unread")
        }
    }
}

/// One DM in the sidebar, with its options menu: a context menu (press and
/// hold on iPhone), plus a "…" on hover on macOS. Personal notes have none.
#if os(iOS)
private struct DirectMessageSidebarRow: View {
    @Bindable var model: AppModel
    let conversation: DirectMessageConversation
    let rowHeight: CGFloat
    /// The whole row, options included: its hover wash spans them, like web.
    @State private var hovered = false

    private var selected: Bool { model.selectedDirectMessageID == conversation.id }
    private var muted: Bool { model.notificationsMuted(.direct(conversation.id)) }
    /// A muted DM shows no unread dot.
    private var showsUnread: Bool { conversation.unread && !muted && !(conversation.peer.map { model.chat.blockedAuthorIDs.contains($0.id) } ?? false) }
    private var rowState: String {
        let base: String = selected ? "Selected" : showsUnread ? "Unread" : ""
        guard muted else { return base }
        return base.isEmpty ? "Muted" : base + ", Muted"
    }

    var body: some View {
        HStack(spacing: 2) {
            rowButton
        }
        // Selection and hover span the row, trailing options included.
        .background { RoundedRectangle(cornerRadius: CaperTheme.Radius.control).fill(rowFill).allowsHitTesting(false) }
        .onHover { hovered = $0 }
        .contextMenu { DirectMessageNotificationItems(model: model, conversationID: conversation.id) }
    }

    private var rowFill: Color {
        selected ? CaperTheme.terracotta.opacity(0.16) : hovered ? Color.white.opacity(0.06) : .clear
    }

    private var rowButton: some View {
        Button { if !SwipeTapGuard.swiping { Task { await model.select(directMessage: conversation) } } } label: { rowLabel }
            .buttonStyle(.plain).accessibilityIdentifier("dm-\(conversation.id)")
            .modifier(NavigationPrefetchModifier(wash: false) { model.prefetch(directMessage: conversation) })
            .accessibilityValue(rowState)
    }

    private var rowLabel: some View {
        HStack(spacing: 9) {
            let face = conversation.pictured(accountID: model.account?.id).first
            Avatar(name: face?.displayName ?? conversation.title, size: 20, avatarID: face?.avatarId, picture: face?.avatarPicture).frame(width: 24, height: 20)
            Text(conversation.title).lineLimit(1)
                .font(CaperTheme.font(13, weight: showsUnread ? .bold : .medium))
                .foregroundStyle(selected || showsUnread ? CaperTheme.text : CaperTheme.muted)
            if muted { MutedBell() }
            Spacer()
            if showsUnread { DirectUnreadBadge(count: conversation.unreadCount) }
        }
        .font(CaperTheme.font(13, weight: .medium))
        .foregroundStyle(selected ? CaperTheme.text : CaperTheme.muted)
        .opacity(muted ? 0.55 : 1)
        .padding(.horizontal, 9).frame(height: rowHeight)
        .contentShape(Rectangle())
    }

}
#endif

/// A channel's row. A live one grows into a card in place: your call's (its
/// faces and controls beneath the row) or another room with people in voice
/// (who is in it and Join beneath).
#if os(iOS)
struct ChannelSidebarItem: View {
    @Bindable var model: AppModel
    @Binding var sheet: WorkspaceSheet?
    let channel: Channel
    /// Phones present your call's full list as a sheet.
    let narrow: Bool
    @State private var confirmLeave = false
    /// The channel's line (name, voice count, quick join and options): its
    /// hover wash spans them, like web's `.channel-line`.
    @State private var lineHovered = false

    private var muted: Bool { model.notificationsMuted(.channel(spaceID: channel.spaceId, channelID: channel.id)) }
    /// Muted channels are dimmed, with a bell-slash.
    private var nameOpacity: Double { muted ? 0.55 : 1 }
    private var rowState: String {
        let base: String = model.openingChannelID == channel.id ? "Opening" : model.selectedChannelID == channel.id ? "Selected" : ""
        return [base, unread ? "Unread activity" : "", muted ? "Muted" : ""].filter { !$0.isEmpty }.joined(separator: ", ")
    }
    private var unread: Bool { model.channelUnread(channel.id) }

    @ViewBuilder private var optionsMenuItems: some View {
        if !channel.private, model.detail?.space.demo != true, model.can(Permission.createInvites) {
            Button { sheet = .invitePeople(spaceID: channel.spaceId, channelID: channel.id) } label: { Label("Invite people…", systemImage: "person.badge.plus") }
        }
        if model.canOpenChannelSettings {
            Button { sheet = .manageChannel(channel) } label: { Label("Channel settings", systemImage: "gearshape") }
            Divider()
        }
        if model.account != nil { ChannelNotificationItems(model: model, channel: channel) }
        if channel.joined {
            Divider()
            Button(role: .destructive) { confirmLeave = true } label: { Label("Leave channel", systemImage: "rectangle.portrait.and.arrow.right") }
        }
    }

    private var lineFill: Color {
        model.selectedChannelID == channel.id ? CaperTheme.terracotta.opacity(0.16) : lineHovered ? Color.white.opacity(0.06) : .clear
    }

    /// Your call, while it is in this channel.
    private var ownCall: VoiceContext? { model.voice.isActive(channelID: channel.id) ? model.voice.context : nil }

    /// The row opens its chat, and so does a tap anywhere on its card but a control.
    private func openChat() { Task { await model.select(channel: channel) } }

    var body: some View {
        let occupants = voiceOccupants(model, channelID: channel.id)
        Group {
            if let call = ownCall {
                // Your call's row is the top line of its card, in place.
                VoiceCallCard(model: model, context: call, narrow: narrow, row: true, openChat: openChat) { callLine }
                    .padding(.vertical, 3)
            } else if !occupants.isEmpty {
                // Another live room: the row, with who is in it and Join beneath.
                let room = LiveRoom(channel: channel, people: occupants, startedAt: model.voicePresence.sessionStartedAt(for: channel.id))
                LiveRoomCard(model: model, room: room, row: true, openChat: openChat) {
                    line(live: true) { RowVoiceCount(count: occupants.count).accessibilityIdentifier("voice-count-\(channel.id)") }
                }
                .padding(.vertical, 3)
            } else {
                line(live: false) { EmptyView() }
            }
        }
        .task(id: channel.id) { await model.refreshVoiceAvailability(channel: channel) }
        .sheet(isPresented: $confirmLeave) {
            ConfirmationSheet(title: "Leave #\(channel.name)?", detail: channel.private && !model.can(Permission.administrator) ? "You’ll lose access and need another invitation to return. You’ll disconnect from this channel’s voice call." : "It will leave your sidebar. You can preview and rejoin from Browse channels. You’ll disconnect from this channel’s voice call.", action: "Leave channel", pendingLabel: "Leaving…", close: { confirmLeave = false }) { try await model.leaveChannel(channel) }
                .modifier(ConfirmationPresentation())
        }
    }

    /// The channel's line: its icon and name (which open its chat), unread dot
    /// and bell, then `mark` (who is in voice, or your call's status and time),
    /// the quick join and the menu. Selection and hover span the line; in a
    /// live card it is the card's first line.
    private func line<Mark: View>(live: Bool, @ViewBuilder mark: () -> Mark) -> some View {
        HStack(spacing: 2) {
            Button { if !SwipeTapGuard.swiping { openChat() } } label: {
                HStack(spacing: 6) {
                    CaperIcon(name: channel.private ? "lock" : "hash", size: 18)
                        .foregroundStyle(model.selectedChannelID == channel.id ? CaperTheme.terracottaBright : CaperTheme.muted)
                        .opacity(nameOpacity)
                    Text(channel.name).lineLimit(1).opacity(nameOpacity)
                    Spacer(minLength: 0)
                    // Web and Android order: the unread dot, then the bell.
                    if unread { Circle().fill(CaperTheme.text).frame(width: 6, height: 6).accessibilityHidden(true) }
                    if muted { MutedBell() }
                }
                .font(CaperTheme.font(13, weight: .medium))
                .foregroundStyle(model.selectedChannelID == channel.id ? CaperTheme.text : CaperTheme.muted)
                .padding(.horizontal, 9)
                .frame(height: 44)
                .contentShape(Rectangle())
            }.buttonStyle(.plain)
                .modifier(NavigationPrefetchModifier(wash: false) {
                    if let space = model.detail?.space { model.prefetch(space: space, channelID: channel.id) }
                })
                // The lock is hidden from VoiceOver, so the name says it, as on web.
                .accessibilityLabel(channel.private ? "\(channel.name), private" : channel.name)
                .accessibilityIdentifier("channel-\(channel.id)")
                .accessibilityValue(rowState)
            mark()
            quickJoin(live: live)
            if model.detail?.space.demo != true {
                Menu {
                    optionsMenuItems
                } label: { CaperIcon(name: "ellipsis") }
                    .menuStyle(.borderlessButton).menuIndicator(.hidden)
                    .foregroundStyle(CaperTheme.muted)
                    .frame(width: 44, height: 44)
                    .contentShape(Rectangle()).modifier(ControlHover())
                    .help("Channel options for \(channel.name)")
                    .accessibilityLabel("Channel options for \(channel.name)")
                    .accessibilityIdentifier("channel-options-\(channel.id)")
            }
        }
        // Selection and hover span the line, trailing controls included.
        .background { RoundedRectangle(cornerRadius: CaperTheme.Radius.control).fill(lineFill).allowsHitTesting(false) }
        .onHover { lineHovered = $0 }
    }

    /// Your call's row ends with its status and time when they fit beside the
    /// name; otherwise with the time, and the status drops beneath the name.
    private var callLine: some View {
        return ViewThatFits(in: .horizontal) {
            line(live: true) { callMark(status: true) }
            VStack(alignment: .leading, spacing: 0) {
                line(live: true) { callMark(status: false) }
                // Under the name: the label's 9-point inset, the icon and its gap.
                CallStatusText(voice: model.voice).padding(.leading, 33)
            }
        }
    }

    private func callMark(status: Bool) -> some View {
        HStack(spacing: 6) {
            if status { CallStatusText(voice: model.voice) }
            if let startedAt = callStartedAt(model) { VoiceTimer(startedAt: startedAt).allowsHitTesting(false) }
        }
        .padding(.horizontal, 4)
    }

    /// Web's channel-quick-join: one click joins (or switches to) this
    /// channel's voice without opening its chat; your own call's channel has none.
    /// Pointers reveal it on hover or keyboard focus like the row menu, in a slot
    /// that is always kept, so nothing shifts. Touch shows it, dimmed, on quiet
    /// rows; a live row's card has Join instead.
    @ViewBuilder private func quickJoin(live: Bool) -> some View {
        let action = ChannelVoiceAction(model: model, channel: channel)
        if !action.here && !live {
            Button(action: SwipeTapGuard.unlessSwiping(action.join)) {
                CaperIcon(name: "headphones", size: 18).frame(width: 44, height: 44).contentShape(Rectangle())
            }
            .buttonStyle(QuietJoinButtonStyle { model.prepareVoiceJoin(channel: channel) })
            .disabled(!action.enabled)
            .help(action.help)
            .accessibilityLabel(action.description)
            .accessibilityIdentifier("join-voice-\(channel.id)")
        }
    }
}
#endif

/// A live channel row's ending: a green waveform and how many are in voice. It
/// is not a control; the row's name opens the chat and its card's Join joins.
private struct RowVoiceCount: View {
    let count: Int
    var body: some View {
        HStack(spacing: 3) {
            CaperIcon(name: "audio-lines", size: 13)
            Text("\(count)").font(CaperTheme.font(11, weight: .bold).monospacedDigit())
        }
        .foregroundStyle(CaperTheme.voiceSessionGreen)
        .fixedSize()
        .padding(.horizontal, 4)
        .allowsHitTesting(false)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(count) in voice")
    }
}

#if os(iOS)
/// Touch's quiet-row join: a dim headphones icon in a 44-point target. Like
/// web, a join is prepared as the finger lands (the press), before it lifts.
private struct QuietJoinButtonStyle: ButtonStyle {
    let prepare: () -> Void
    @Environment(\.isEnabled) private var enabled
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .foregroundStyle(LiveNowPalette.quietJoin)
            .background(configuration.isPressed ? CaperTheme.border : .clear)
            .clipShape(RoundedRectangle(cornerRadius: CaperTheme.Radius.control))
            .opacity(enabled ? 1 : 0.45)
            .modifier(ControlHover())
            .onChange(of: configuration.isPressed) { _, pressed in if pressed { prepare() } }
    }
}
#endif

enum VoiceSessionDuration {
    static func format(startedAtMilliseconds: Double, now: Date) -> String {
        let seconds = max(0, Int(now.timeIntervalSince1970 - startedAtMilliseconds / 1_000))
        let hours = seconds / 3_600
        let minutes = (seconds % 3_600) / 60
        let remainder = seconds % 60
        if hours > 0 { return String(format: "%d:%02d:%02d", hours, minutes, remainder) }
        return String(format: "%02d:%02d", minutes, remainder)
    }
}

/// Prefetches a navigation target on pointer approach or keyboard focus
/// (macOS), and gives the control its hover and focus feedback. A row that
/// draws its own hover wash across its trailing controls passes `wash: false`.
#if os(iOS)
private struct NavigationPrefetchModifier: ViewModifier {
    var wash = true
    let action: () -> Void

    func body(content: Content) -> some View {
        content.modifier(ControlHover(wash: wash))
    }
}
#endif

struct SidebarIconButton: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label.font(.system(size: 14, weight: .semibold)).foregroundStyle(CaperTheme.muted)
            #if os(iOS)
            .frame(width: 44, height: 44)
            #else
            .frame(width: 28, height: 28)
            #endif
            // Press feedback on touch as well as with a pointer.
            .background(configuration.isPressed ? CaperTheme.border : .clear)
            .clipShape(RoundedRectangle(cornerRadius: CaperTheme.Radius.control))
            .modifier(ControlHover())
    }
}

/// Who is in voice in a channel: your own call's participants while you are in
/// it, else the read-only presence roster.
@MainActor func voiceOccupants(_ model: AppModel, channelID: String) -> [VoiceSpectator] {
    // `voiceRoster` also covers a visited space channel, outside the open space.
    guard model.voice.isActive(channelID: channelID) else { return model.voiceRoster(for: channelID) }
    return model.voice.participants.map { participant -> VoiceSpectator in
        // Your own picture follows a change made during the call.
        let own = model.voice.isSelf(participantID: participant.id) ? model.account : nil
        return VoiceSpectator(id: participant.id, avatarId: participant.avatarId, name: participant.name, muted: participant.muted,
                              deafened: participant.deafened, avatarAsset: own != nil ? own?.avatarAsset : participant.avatarAsset,
                              avatarUrl: own != nil ? own?.avatarUrl : participant.avatarUrl,
                              sharing: own != nil ? model.voice.screenShare?.published == true : participant.sharing)
    }
}

/// A live channel row: your call's, or one with people in voice. It grows into
/// a card, and stays listed while Channels is collapsed.
@MainActor func channelIsLive(_ model: AppModel, _ channel: Channel) -> Bool {
    model.voice.isActive(channelID: channel.id) || !voiceOccupants(model, channelID: channel.id).isEmpty
}

/// Rows a collapsed Channels section or category keeps: live ones and the open
/// channel, so collapsing never hides voice or where you are (web's `data-open`).
@MainActor func channelStaysListed(_ model: AppModel, _ channel: Channel) -> Bool {
    channelIsLive(model, channel) || (model.selectedDirectMessageID == nil && model.selectedChannelID == channel.id)
}

/// Web's voiceAction for one channel: join, switch, or a join under way. Rows
/// show it as a headphones shortcut; live rooms' cards and the phone strip
/// label it.
@MainActor public struct ChannelVoiceAction {
    let model: AppModel
    let channel: Channel

    public init(model: AppModel, channel: Channel) { self.model = model; self.channel = channel }

    /// Your call is in this channel, from joining until it has left.
    public var active: Bool { model.voice.isActive(channelID: channel.id) }
    /// Your call is here or on its way: rows offer no shortcut.
    public var here: Bool { active || model.pendingVoiceChannelID == channel.id }
    /// In a call elsewhere: the action switches your call here.
    public var switches: Bool { inVoiceCall(model.voice) && !active }
    private var pending: Bool {
        model.pendingVoiceChannelID != nil || model.voice.phase == .joining || model.voice.phase == .reconnecting || model.voice.phase == .leaving
    }
    public var enabled: Bool { !pending && model.voiceAvailable(in: channel) == true }
    /// Joining… or Leaving… here: disabled, but keeping its fill (web's aria-busy).
    public var busy: Bool { model.pendingVoiceChannelID == channel.id || active }
    /// The visible label: Join, Switch, Joining… or Leaving….
    public var title: String {
        if model.pendingVoiceChannelID == channel.id { return "Joining…" }
        if active { return model.voice.phase == .leaving ? "Leaving…" : "Joining…" }
        return switches ? "Switch" : "Join"
    }
    /// The accessible name, which also names the channel.
    public var description: String {
        // A DM's call (no space) is named for the person or group, not "#name".
        let name = channel.spaceId.isEmpty ? channel.name : "#\(channel.name)"
        let room = channel.spaceId.isEmpty ? "the call with \(name)" : "voice in \(name)"
        switch title {
        case "Joining…": return "Joining \(room)"
        case "Leaving…": return "Leaving \(room)"
        case "Switch": return channel.spaceId.isEmpty ? "Switch your call to \(name)" : "Switch voice to \(name)"
        default: return "Join \(room)"
        }
    }
    public var help: String {
        if !active, !channel.spaceId.isEmpty, model.detail?.channels.contains(where: { $0.id == channel.id }) == true,
           !model.can(Permission.connect, inChannel: channel.id) {
            return "You don't have permission to join voice in this channel."
        }
        return active ? description : voiceAvailabilityHelp(model.voiceAvailable(in: channel)) ?? description
    }
    /// Joins (verified at click time) without changing the chat being read.
    public func join() {
        CaperHaptics.tap()
        Task { await model.joinVoice(channel: channel) }
    }
}

/// Whether you are in a call, from joining until it has left.
@MainActor func inVoiceCall(_ voice: VoiceClient) -> Bool {
    voice.phase != .idle && voice.phase != .failed
}

/// Ambient Deck voice colors, beside the shared tokens.
private enum LiveNowPalette {
    /// Your call's ceramic card surface and subtle emerald border.
    static let callFill = CaperTheme.themedColor(0x121615, 0xFFFFFF)
    static let callBorder = Color(UIColorOrNSColor: (red: 76/255, green: 201/255, blue: 112/255, alpha: 0.28),
                                  light: (red: 35/255, green: 135/255, blue: 66/255, alpha: 0.30))
    static let callTopWash = Color(UIColorOrNSColor: (red: 76/255, green: 201/255, blue: 112/255, alpha: 0.07),
                                   light: (red: 35/255, green: 135/255, blue: 66/255, alpha: 0.07))
    static let callAmberBorder = Color(UIColorOrNSColor: (red: 216/255, green: 166/255, blue: 79/255, alpha: 0.30),
                                       light: (red: 180/255, green: 120/255, blue: 25/255, alpha: 0.32))
    static let callAmberWash = Color(UIColorOrNSColor: (red: 216/255, green: 166/255, blue: 79/255, alpha: 0.075),
                                     light: (red: 180/255, green: 120/255, blue: 25/255, alpha: 0.075))
    static let callTrayFill = Color(UIColorOrNSColor: (red: 0, green: 0, blue: 0, alpha: 0.28),
                                    light: (red: 15/255, green: 23/255, blue: 42/255, alpha: 0.035))
    static let callTrayBorder = Color(UIColorOrNSColor: (red: 1, green: 1, blue: 1, alpha: 0.055),
                                      light: (red: 15/255, green: 23/255, blue: 42/255, alpha: 0.07))
    static let callControlFill = Color(UIColorOrNSColor: (red: 1, green: 1, blue: 1, alpha: 0.065),
                                       light: (red: 15/255, green: 23/255, blue: 42/255, alpha: 0.05))
    /// Other live rooms.
    static let roomFill = CaperTheme.themedColor(0x131618, 0xFFFFFF)
    static let roomBorder = Color(UIColorOrNSColor: (red: 1, green: 1, blue: 1, alpha: 0.09),
                                  light: (red: 15/255, green: 23/255, blue: 42/255, alpha: 0.10))
    /// The phone strip under the chat header (#1a2622, bottom border #26352f).
    static let stripFill = CaperTheme.themedColor(0x1A2622, 0xEEF5E9)
    static let stripBorder = CaperTheme.themedColor(0x26352F, 0xC5DAB8)
    /// Connecting… and Reconnecting… (#d8a64f).
    static let connecting = Color(red: 216/255, green: 166/255, blue: 79/255)
    /// Touch's join on quiet channel rows (#687174).
    static let quietJoin = Color(red: 104/255, green: 113/255, blue: 116/255)
    /// Web's disconnect red (#ff6e7f): Leave and Cancel.
    static let disconnect = Color(red: 1, green: 110/255, blue: 127/255)
}

private extension Color {
    init(
        UIColorOrNSColor dark: (red: CGFloat, green: CGFloat, blue: CGFloat, alpha: CGFloat),
        light: (red: CGFloat, green: CGFloat, blue: CGFloat, alpha: CGFloat)
    ) {
        #if os(iOS)
        self.init(uiColor: UIColor { _ in
            let c = CaperThemeStore.isLightTheme ? light : dark
            return UIColor(red: c.red, green: c.green, blue: c.blue, alpha: c.alpha)
        })
        #else
        self.init(nsColor: NSColor(name: nil) { _ in
            let c = CaperThemeStore.isLightTheme ? light : dark
            return NSColor(srgbRed: c.red, green: c.green, blue: c.blue, alpha: c.alpha)
        })
        #endif
    }
}

/// Someone in your call, as its card, the phone strip and the full list show them.
public struct CallPerson: Identifiable {
    public let id: String
    public let name: String
    public let avatarID: Int?
    public let picture: CaperPicture?
    public let isSelf: Bool
    public let muted: Bool
    public let deafened: Bool
    public let speaking: Bool
    /// You muted them for yourself only.
    public let locallyMuted: Bool
    /// Sharing their screen (your own share once the server accepted it).
    public var sharing = false
}

/// Native hosts use the shipping presentation rules, not a second roster or
/// call engine. Timer/speaking reads belong to the card, not its navigation owner.
@MainActor public enum VoicePresentation {
    public static func people(_ model: AppModel) -> [CallPerson] { callPeople(model) }
    public static func startedAt(_ model: AppModel) -> Double? { callStartedAt(model) }
    public static func pending(_ voice: VoiceClient) -> String? { callPending(voice) }
    /// Your call's status line: connection progress, else a DM call's "Calling…" or "No answer".
    public static func status(_ voice: VoiceClient) -> String? { callPending(voice) ?? voice.ring?.label }
    public static func active(_ voice: VoiceClient) -> Bool { inVoiceCall(voice) }
    public static func isLive(_ model: AppModel, _ channel: Channel) -> Bool { channelIsLive(model, channel) }
    public static func isVisit(_ model: AppModel, _ channel: Channel) -> Bool { model.isVisitVoice(channel) }
    public static func occupants(_ model: AppModel, channelID: String) -> [VoiceSpectator] { voiceOccupants(model, channelID: channelID) }
    public static func state(_ person: CallPerson) -> String { VoiceFace.state(person) }
    public static func duration(startedAt: Double, now: Date) -> String { VoiceSessionDuration.format(startedAtMilliseconds: startedAt, now: now) }
    public static var callFill: Color { LiveNowPalette.callFill }
    public static var callBorder: Color { LiveNowPalette.callBorder }
    public static var callTopWash: Color { LiveNowPalette.callTopWash }
    public static var callAmberBorder: Color { LiveNowPalette.callAmberBorder }
    public static var callAmberWash: Color { LiveNowPalette.callAmberWash }
    public static var callTrayFill: Color { LiveNowPalette.callTrayFill }
    public static var callTrayBorder: Color { LiveNowPalette.callTrayBorder }
    public static var callControlFill: Color { LiveNowPalette.callControlFill }
    public static var roomFill: Color { LiveNowPalette.roomFill }
    public static var roomBorder: Color { LiveNowPalette.roomBorder }
    public static var connecting: Color { LiveNowPalette.connecting }
    public static var disconnect: Color { LiveNowPalette.disconnect }

    public static func toggleMute(_ voice: VoiceClient) {
        CaperHaptics.tap()
        Task { await voice.setMuted(!voice.muted) }
    }
    public static func toggleDeafen(_ voice: VoiceClient) {
        CaperHaptics.tap()
        Task { await voice.setDeafened(!voice.deafened) }
    }
    public static func leave(_ model: AppModel) {
        CaperHaptics.tap()
        model.leaveVoice()
    }
}

/// Everyone in your call: you first, then in the order they joined. Your own
/// name, picture, microphone and deafen state follow changes made during the call.
@MainActor private func callPeople(_ model: AppModel) -> [CallPerson] {
    let voice = model.voice
    let people = voice.participants.map { participant -> CallPerson in
        let mine = voice.isSelf(participantID: participant.id)
        let own = mine ? model.account : nil
        return CallPerson(id: participant.id, name: own?.displayName ?? participant.name,
                          avatarID: own?.avatarId ?? participant.avatarId,
                          picture: own != nil ? own?.avatarPicture : participant.avatarPicture,
                          isSelf: mine,
                          muted: mine ? voice.muted : participant.muted,
                          deafened: mine ? voice.deafened : participant.deafened,
                          speaking: voice.speakingParticipants.contains(participant.id),
                          locallyMuted: !mine && voice.locallyMutedParticipants.contains(participant.id),
                          sharing: mine ? voice.screenShare?.published == true : participant.sharing)
    }
    return LiveNow.selfFirst(people) { $0.isSelf }
}

/// Your call's running time; while joining, the room's shared session time.
@MainActor private func callStartedAt(_ model: AppModel) -> Double? {
    let voice = model.voice
    guard let channelID = voice.context?.channelID else { return nil }
    let shared = model.voicePresence.sessionStartedAt(for: channelID)
        ?? model.visitVoicePresence.sessionStartedAt(for: channelID)
        ?? model.directCallPresence.sessionStartedAt(for: channelID)
    return voice.phase == .joining ? shared ?? voice.sessionStartedAt : voice.sessionStartedAt
}

/// Another occupied room: a channel row's card, or a visited channel's.
private struct LiveRoom: Identifiable {
    let channel: Channel
    let people: [VoiceSpectator]
    let startedAt: Double?
    /// A visited channel's own space, which is not the one listed beside it.
    var spaceName: String? = nil
    var id: String { channel.id }
}

/// Voice with no row in the channel list, above the Channels heading and with
/// no heading of its own: your call while its channel isn't a row here (another
/// space's, or a feedback visit's), and a visited channel's live room. They
/// stay while you browse DMs or a space without channels. Live rows of the
/// listed space grow into their cards in place instead.
#if os(iOS)
struct LiveNowSection: View {
    @Bindable var model: AppModel
    let narrow: Bool

    /// Your call, while its channel has no row in this list.
    private var call: VoiceContext? {
        guard inVoiceCall(model.voice), let context = model.voice.context else { return nil }
        let rows = model.detail?.channels.filter(\.joined).map(\.id) ?? []
        return LiveNow.hasRow(context.channelID, rows: rows) ? nil : context
    }

    /// A visited channel (a feedback visit) with people in voice, while you are not in its call.
    private var visitRoom: LiveRoom? {
        guard let channel = model.visitChannel, model.isVisitVoice(channel), !model.voice.isActive(channelID: channel.id) else { return nil }
        let people = model.voiceRoster(for: channel.id)
        guard !people.isEmpty else { return nil }
        return LiveRoom(channel: channel, people: people,
                        startedAt: model.visitVoicePresence.sessionStartedAt(for: channel.id),
                        spaceName: model.visit?.spaceName)
    }

    var body: some View {
        let call = self.call
        let room = visitRoom
        if call != nil || room != nil {
            VStack(alignment: .leading, spacing: 8) {
                if let call {
                    // Its chat opens in its own space; the call stays put.
                    VoiceCallCard(model: model, context: call, narrow: narrow, row: false,
                                  openChat: { Task { await model.openVoiceContext() } }) {
                        CallHeading(model: model, context: call)
                    }
                }
                if let room {
                    // A visited channel's chat is already open beside Browse.
                    LiveRoomCard(model: model, room: room, row: false, openChat: { model.navigationOpen = false }) {
                        visitHeading(room)
                    }
                    // Its Join needs the channel's availability.
                    .task(id: room.id) { await model.refreshVoiceAvailability(channel: room.channel) }
                }
            }
            .padding(.top, 10).padding(.bottom, 2)
            // No container of its own: around a single card, macOS folded the card's
            // own group ("Your call in #lobby") into it.
        }
    }

    /// A visited room's heading: its name and space, then its session time.
    private func visitHeading(_ room: LiveRoom) -> some View {
        HStack(spacing: 6) {
            Button { if !SwipeTapGuard.swiping { model.navigationOpen = false } } label: {
                HStack(spacing: 5) {
                    CaperIcon(name: room.channel.private ? "lock" : "hash", size: 14).foregroundStyle(CaperTheme.muted)
                    Text(room.channel.name).font(CaperTheme.font(13, weight: .bold)).foregroundStyle(CaperTheme.text).lineLimit(1)
                    if let space = room.spaceName {
                        Text(space).font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted).lineLimit(1)
                            .layoutPriority(-1)
                    }
                }
                .frame(minHeight: 44)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain).modifier(ControlHover())
            .help("Open #\(room.channel.name)")
            .accessibilityLabel("#\(room.channel.name)")
            .accessibilityHint("Opens its chat")
            .accessibilityIdentifier("live-room-channel-\(room.id)")
            Spacer(minLength: 6)
            if let startedAt = room.startedAt { VoiceTimer(startedAt: startedAt, size: 11).allowsHitTesting(false) }
        }
    }
}
#endif

/// Connecting… or Reconnecting… while your call is not connected yet.
@MainActor private func callPending(_ voice: VoiceClient) -> String? {
    switch voice.phase {
    case .joining: return "Connecting…"
    case .reconnecting: return "Reconnecting…"
    default: return nil
    }
}

/// Ringing is live, not trouble; nobody answering is quiet.
@MainActor private func callRingColor(_ ring: DirectCall.Ring) -> Color {
    ring == .calling ? CaperTheme.voiceSessionGreen : CaperTheme.muted
}

/// Connecting… and Reconnecting… in amber. Not a control: a tap on it opens
/// the chat like the rest of the card.
private struct CallStatusText: View {
    @Bindable var voice: VoiceClient
    var body: some View {
        if let pending = callPending(voice) {
            Text(pending).font(CaperTheme.font(12, weight: .bold))
                .foregroundStyle(LiveNowPalette.connecting)
                .lineLimit(1).fixedSize()
                .allowsHitTesting(false)
                .accessibilityIdentifier("voice-call-status")
        } else if let ring = voice.ring {
            Text(ring.label).font(CaperTheme.font(12, weight: .bold))
                .foregroundStyle(callRingColor(ring))
                .lineLimit(1).fixedSize()
                .allowsHitTesting(false)
                .accessibilityIdentifier("voice-call-status")
        }
    }
}

/// The heading of a call with no row here: the waveform, its channel (which
/// opens its chat, in its own space) and another space's name, the status and
/// the time on one line when they fit; the status drops beneath the channel
/// when they do not.
private struct CallHeading: View {
    @Bindable var model: AppModel
    @Bindable var voice: VoiceClient
    let context: VoiceContext

    init(model: AppModel, context: VoiceContext) {
        self.model = model; voice = model.voice; self.context = context
    }

    /// The call is in another space than the one listed: its name follows, muted.
    private var otherSpace: Bool { context.spaceID != model.detail?.space.id }

    var body: some View { title }

    private var title: some View {
        let icon = CaperIcon(name: "audio-lines", size: 14)
            .foregroundStyle(callPending(voice) == nil ? CaperTheme.voiceSessionGreen : LiveNowPalette.connecting)
        let state = CallStatusText(voice: voice)
        return ViewThatFits(in: .horizontal) {
            HStack(spacing: 6) { icon; channelButton; state; Spacer(minLength: 6); timer }
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 6) { icon; channelButton; Spacer(minLength: 6); timer }
                state.padding(.leading, 20)
            }
        }
    }

    @ViewBuilder private var timer: some View {
        if let startedAt = callStartedAt(model) { VoiceTimer(startedAt: startedAt).allowsHitTesting(false) }
    }

    private var channelButton: some View {
        Button { if !SwipeTapGuard.swiping { Task { await model.openVoiceContext() } } } label: {
            HStack(spacing: 5) {
                Text("#\(context.channelName)").font(CaperTheme.font(13, weight: .bold)).foregroundStyle(CaperTheme.text).lineLimit(1)
                if otherSpace {
                    Text(context.spaceName).font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted).lineLimit(1)
                        .layoutPriority(-1)
                }
            }
            #if os(iOS)
            .frame(minHeight: 44)
            #else
            .frame(minHeight: 22)
            #endif
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain).modifier(ControlHover())
        .help("Open #\(context.channelName)")
        .accessibilityLabel(otherSpace ? "#\(context.channelName) in \(context.spaceName)" : "#\(context.channelName)")
        .accessibilityHint("Opens the call’s chat")
        .accessibilityIdentifier("voice-call-channel")
    }
}

/// A live card's surface: its fill and border, where a tap or click on any
/// part that is not a control opens the card's chat. Its text and faces let
/// the tap through (or open the chat themselves); the row's button, its menu
/// and quick join, Mute, Deafen, Leave and Join keep their own actions.
private struct LiveCardSurface: ViewModifier {
    let fill: Color
    let border: Color
    let open: () -> Void
    func body(content: Content) -> some View {
        content
            .background {
                RoundedRectangle(cornerRadius: CaperTheme.Radius.card).fill(fill)
                    .onTapGesture { if !SwipeTapGuard.swiping { open() } }
                    .modifier(ControlPointer())
                    .accessibilityHidden(true)
            }
            .overlay(RoundedRectangle(cornerRadius: CaperTheme.Radius.card).strokeBorder(border).allowsHitTesting(false))
    }
}

/// A face (or the "+N" tile) in your call's card. A tap opens the call's chat,
/// like the rest of the card. Holding it (touch), right-clicking it (macOS) or
/// its accessibility action opens everyone in the call instead, and only that.
private struct CallFaceActions: ViewModifier {
    /// The accessibility action: Volume for another person, else Show everyone.
    let action: String
    let openChat: () -> Void
    let openList: () -> Void
    func body(content: Content) -> some View {
        content
            .contentShape(Rectangle())
            #if os(iOS)
            // As on message rows: a hold opens the list, and its lift is no tap.
            .onLongPressGesture(minimumDuration: 0.5) { if !SwipeTapGuard.swiping { openList() } }
            #else
            .onRightClick(enabled: true, perform: openList)
            #endif
            .gesture(TapGesture().onEnded { if !SwipeTapGuard.swiping { openChat() } })
            .accessibilityAction(named: Text(action), openList)
    }
}

/// One face or the "+N" tile in your call's card.
private enum FaceTile: Identifiable {
    case person(CallPerson)
    case more([CallPerson])
    var id: String {
        switch self {
        case .person(let person): return person.id
        case .more: return "+more"
        }
    }
}

/// Your call's card: its heading (its channel's row in the list, or for a call
/// with no row there its own heading), everyone in it (two rows of faces at
/// most), then Mute, Deafen and Leave. A tap anywhere but a control opens the
/// call's chat; holding or right-clicking a face opens the full list, with
/// another person's volume controls open. Nothing in it changes with who speaks.
#if os(iOS)
private struct VoiceCallCard<Heading: View>: View {
    @Bindable var model: AppModel
    @Bindable var voice: VoiceClient
    let context: VoiceContext
    let narrow: Bool
    /// The heading is the call's channel row, already listed: only the faces
    /// and controls arrive beneath it.
    let row: Bool
    let openChat: () -> Void
    let heading: Heading
    @State private var listShown = false
    /// The person whose volume controls the list opens with.
    @State private var expandedID: String?
    /// How many faces fit across the card.
    @State private var columns = 5
    /// A 36-point face in a 44-point slot: room for its speaking ring, and a touch target.
    private let faceSize: CGFloat = 36
    private let facePitch: CGFloat = 44

    init(model: AppModel, context: VoiceContext, narrow: Bool, row: Bool, openChat: @escaping () -> Void,
         @ViewBuilder heading: () -> Heading) {
        self.model = model; voice = model.voice; self.context = context; self.narrow = narrow
        self.row = row; self.openChat = openChat; self.heading = heading()
    }

    var body: some View {
        let people = callPeople(model)
        let split = LiveNow.fold(people, slots: LiveNow.faceSlots(columns: columns))
        VStack(alignment: .leading, spacing: 0) {
            // A row keeps its own inset and selection, just inside the border.
            heading.padding([.horizontal, .top], row ? 3 : 12)
            VStack(alignment: .leading, spacing: 10) {
                faces(split.shown, folded: split.folded)
                Text(LiveNow.people(people.count)).font(CaperTheme.font(11))
                    .foregroundStyle(CaperTheme.muted)
                    .accessibilityIdentifier("voice-call-count")
                controls
            }
            .padding([.horizontal, .bottom], 12)
            .padding(.top, row ? 6 : 10)
            .modifier(Entrance.anchored(when: row))
        }
        .modifier(LiveCardSurface(fill: LiveNowPalette.callFill, border: LiveNowPalette.callBorder, open: openChat))
        .modifier(Entrance.anchored(when: !row))
        .modifier(VoiceListPresentation(shown: $listShown, narrow: narrow) { sheet in
            VoiceParticipantsList(model: model, channelName: context.channelName, expandedID: $expandedID, sheet: sheet) { listShown = false }
        })
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Your call in #\(context.channelName)")
        .accessibilityIdentifier("voice-call-card")
    }

    /// Up to ten faces in at most two rows; more fold into a "+N" tile.
    private func faces(_ shown: [CallPerson], folded: [CallPerson]) -> some View {
        let tiles: [FaceTile] = shown.map { FaceTile.person($0) } + (folded.isEmpty ? [] : [FaceTile.more(folded)])
        let perRow = max(1, columns)
        let rows: [[FaceTile]] = stride(from: 0, to: tiles.count, by: perRow).map { Array(tiles[$0..<min($0 + perRow, tiles.count)]) }
        let pitch = Double(facePitch)
        return VStack(alignment: .leading, spacing: 0) {
            ForEach(rows.indices, id: \.self) { index in
                HStack(spacing: 0) {
                    ForEach(rows[index]) { faceTile($0) }
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .onGeometryChange(for: Int.self) { proxy in
            LiveNow.columns(width: Double(proxy.size.width), pitch: pitch)
        } action: { columns = $0 }
        // The faces line up with the text; their slots' margins reach into the card's padding.
        .padding(.horizontal, -(facePitch - faceSize) / 2)
        .padding(.vertical, -(facePitch - faceSize) / 2)
    }

    @ViewBuilder private func faceTile(_ tile: FaceTile) -> some View {
        switch tile {
        case .person(let person):
            VoiceFace(person: person, size: faceSize).frame(width: facePitch, height: facePitch)
                .accessibilityElement(children: .ignore)
                // A tap opens the call's chat. As a button, macOS also reports its state.
                .accessibilityAddTraits(.isButton)
                .accessibilityLabel(person.name + (person.isSelf ? " (you)" : ""))
                .accessibilityValue(VoiceFace.state(person))
                .accessibilityIdentifier("voice-face-\(person.id)")
                .modifier(CallFaceActions(action: person.isSelf ? "Show everyone" : "Volume", openChat: openChat) {
                    openList(expanding: person.isSelf ? nil : person.id)
                })
        case .more(let folded):
            Text("+\(folded.count)").font(CaperTheme.font(12, weight: .bold).monospacedDigit())
                .foregroundStyle(CaperTheme.text)
                .frame(width: faceSize, height: faceSize)
                .background(Circle().fill(CaperTheme.raised))
                .overlay(Circle().strokeBorder(CaperTheme.border))
                // Someone folded in here is speaking.
                .overlay { if folded.contains(where: \.speaking) { SpeakingRing(size: faceSize, rounded: false) } }
                .frame(width: facePitch, height: facePitch)
                .accessibilityElement(children: .ignore)
                .accessibilityAddTraits(.isButton)
                .accessibilityLabel("\(folded.count) more in the call")
                .accessibilityIdentifier("voice-faces-more")
                .modifier(CallFaceActions(action: "Show everyone", openChat: openChat) { openList(expanding: nil) })
        }
    }

    private func openList(expanding id: String?) {
        expandedID = id
        listShown = true
    }

    private var controls: some View {
        HStack(spacing: 6) {
            CallMuteButton(voice: voice, identifier: "voice-call-mute")
            CallDeafenButton(voice: voice, identifier: "voice-call-deafen")
            Spacer(minLength: 8)
            Button {
                guard !SwipeTapGuard.swiping else { return }
                model.leaveVoice()
            } label: {
                CaperIcon(name: "phone-off", size: 14)
            }
            .buttonStyle(CallLeaveButtonStyle())
            .help("Disconnect")
            .accessibilityLabel("Disconnect")
            .accessibilityIdentifier("voice-call-leave")
        }
    }
}
#endif

/// A face in your call: the speaking ring and, where shown, a mic-off or
/// headphone-off badge at its corner.
private struct VoiceFace: View {
    let person: CallPerson
    let size: CGFloat
    var badges = true

    /// Spoken with the face: Speaking, then Muted or Deafened.
    static func state(_ person: CallPerson) -> String {
        [person.speaking ? "Speaking" : "", person.deafened ? "Deafened" : person.muted ? "Muted" : "",
         person.sharing ? "Sharing their screen" : ""]
            .filter { !$0.isEmpty }.joined(separator: ", ")
    }

    var body: some View {
        Avatar(name: person.name, size: size, avatarID: person.avatarID, picture: person.picture)
            .overlay { if person.speaking { SpeakingRing(size: size, rounded: person.picture != nil) } }
            .overlay(alignment: .bottomTrailing) {
                if badges && (person.muted || person.deafened) {
                    let badge = (size * 0.44).rounded()
                    CaperIcon(name: person.deafened ? "headphone-off" : "mic-off", size: (badge * 0.62).rounded())
                        .foregroundStyle(CaperTheme.error)
                        .frame(width: badge, height: badge)
                        .background(Circle().fill(CaperTheme.blackout))
                        .offset(x: 3, y: 3)
                        .accessibilityHidden(true)
                }
            }
    }
}

/// The speaking ring: a 2-point gap in the surface's own colour, then 2 points
/// of voice green, following the face's shape (custom pictures are rounded squares).
private struct SpeakingRing: View {
    let size: CGFloat
    let rounded: Bool
    var body: some View {
        Group {
            if rounded { Avatar.pictureShape(size + 8).strokeBorder(CaperTheme.voiceSessionGreen, lineWidth: 2) }
            else { Circle().strokeBorder(CaperTheme.voiceSessionGreen, lineWidth: 2) }
        }
        .frame(width: size + 8, height: size + 8)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

/// A voice session's running time, in voice green with tabular digits.
private struct VoiceTimer: View {
    let startedAt: Double
    var size: CGFloat = 12
    var body: some View {
        TimelineView(.periodic(from: .now, by: 1)) { context in
            let elapsed = VoiceSessionDuration.format(startedAtMilliseconds: startedAt, now: context.date)
            Text(elapsed)
                .font(CaperTheme.font(size, weight: .medium).monospacedDigit())
                .foregroundStyle(CaperTheme.voiceSessionGreen)
                .fixedSize()
                .accessibilityLabel("Voice session duration")
                .accessibilityValue(elapsed)
        }
    }
}

/// Your call's microphone, in its card and the phone strip: the same action and
/// state as the account bar's, which also works before joining.
private struct CallMuteButton: View {
    @Bindable var voice: VoiceClient
    let identifier: String
    var body: some View {
        Button {
            guard !SwipeTapGuard.swiping else { return }
            Task { await voice.setMuted(!voice.muted) }
        } label: {
            CaperIcon(name: voice.muted ? "mic-off" : "mic", size: 18)
        }
        .buttonStyle(CallToggleStyle(on: voice.muted))
        .help(voice.muted ? "Unmute" : "Mute")
        .accessibilityLabel(voice.muted ? "Unmute microphone" : "Mute microphone")
        .accessibilityValue(voice.muted ? "Muted" : "On")
        .accessibilityIdentifier(identifier)
    }
}

/// Your call's deafen toggle: the same action and state as the account bar's.
private struct CallDeafenButton: View {
    @Bindable var voice: VoiceClient
    let identifier: String
    var body: some View {
        Button {
            guard !SwipeTapGuard.swiping else { return }
            Task { await voice.setDeafened(!voice.deafened) }
        } label: {
            CaperIcon(name: voice.deafened ? "volume-x" : "headphones", size: 18)
        }
        .buttonStyle(CallToggleStyle(on: voice.deafened))
        .help(voice.deafened ? "Undeafen" : "Deafen")
        .accessibilityLabel(voice.deafened ? "Undeafen audio" : "Deafen audio")
        .accessibilityValue(voice.deafened ? "Deafened" : "On")
        .accessibilityIdentifier(identifier)
    }
}

/// Mute and Deafen in your call: pressed, in the account bar's muted red, while on.
private struct CallToggleStyle: ButtonStyle {
    let on: Bool
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .foregroundStyle(on ? CaperTheme.voiceOff : CaperTheme.text)
            #if os(iOS)
            .frame(width: 44, height: 44)
            #else
            .frame(width: 32, height: 32)
            #endif
            .background(on ? CaperTheme.voiceOff.opacity(configuration.isPressed ? 0.28 : 0.16)
                        : configuration.isPressed ? CaperTheme.composer : CaperTheme.raised,
                        in: RoundedRectangle(cornerRadius: CaperTheme.Radius.control))
            .overlay(RoundedRectangle(cornerRadius: CaperTheme.Radius.control).strokeBorder(on ? CaperTheme.voiceOff.opacity(0.45) : CaperTheme.border))
            .contentShape(Rectangle())
            .modifier(ControlHover())
    }
}

/// Leave (or Cancel while joining): the disconnect red on a faint red fill.
private struct CallLeaveButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        // Icon-only, square like Mute and Deafen.
        configuration.label
            .foregroundStyle(LiveNowPalette.disconnect)
            #if os(iOS)
            .frame(width: 44, height: 44)
            #else
            .frame(width: 32, height: 32)
            #endif
            .background(LiveNowPalette.disconnect.opacity(configuration.isPressed ? 0.22 : 0.12), in: RoundedRectangle(cornerRadius: CaperTheme.Radius.control))
            .contentShape(Rectangle())
            .modifier(ControlHover())
    }
}

/// The full list of who is in your call: a popover beside the sidebar on wide
/// layouts (iPad included), a bottom sheet on phones. Escape, a click or tap
/// outside, and Close dismiss it.
private struct VoiceListPresentation<Panel: View>: ViewModifier {
    @Binding var shown: Bool
    let narrow: Bool
    /// Builds the list, told whether it is a sheet.
    let panel: (Bool) -> Panel

    @ViewBuilder func body(content: Content) -> some View {
        #if os(iOS)
        if narrow {
            content.sheet(isPresented: $shown) {
                panel(true)
                    .presentationDetents([.medium, .large])
                    .presentationDragIndicator(.visible)
                    .presentationBackground(CaperTheme.surface)
            }
        } else {
            content.popover(isPresented: $shown, arrowEdge: .trailing) {
                panel(false).frame(width: 320).presentationCompactAdaptation(.popover)
            }
        }
        #else
        content.popover(isPresented: $shown, arrowEdge: .trailing) { panel(false).frame(width: 320) }
        #endif
    }
}

/// Everyone in your call ("In #design · 12 people"): what each is doing and,
/// for everyone else, the volume and mute that only change what you hear.
private struct VoiceParticipantsList: View {
    @Bindable var model: AppModel
    @Bindable var voice: VoiceClient
    let channelName: String
    @Binding var expandedID: String?
    let sheet: Bool
    let close: () -> Void

    init(model: AppModel, channelName: String, expandedID: Binding<String?>, sheet: Bool, close: @escaping () -> Void) {
        self.model = model; voice = model.voice; self.channelName = channelName
        _expandedID = expandedID; self.sheet = sheet; self.close = close
    }

    var body: some View {
        let people = callPeople(model)
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 8) {
                Text("In #\(channelName) · \(LiveNow.people(people.count))")
                    .font(CaperTheme.font(13, weight: .bold)).lineLimit(1)
                    .accessibilityAddTraits(.isHeader)
                    .accessibilityIdentifier("voice-list-title")
                Spacer(minLength: 0)
                Button(action: close) { CaperIcon(name: "x") }
                    .buttonStyle(SidebarIconButton()).help("Close")
                    .accessibilityLabel("Close").accessibilityIdentifier("voice-list-close")
            }
            .padding(.leading, 16).padding(.trailing, 8).padding(.vertical, 6)
            .overlay(alignment: .bottom) { Rectangle().fill(CaperTheme.border).frame(height: 1) }
            ScrollView {
                VStack(alignment: .leading, spacing: 2) {
                    ForEach(people) { row($0) }
                }
                .padding(8)
            }
            // A popover fits its rows, scrolling past 440 points; a sheet scrolls within its height.
            .frame(maxHeight: sheet ? .infinity : 440)
            .fixedSize(horizontal: false, vertical: !sheet)
        }
        .foregroundStyle(CaperTheme.text)
        .background(CaperTheme.surface)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("voice-participants")
        // The call ended while the list was open.
        .onChange(of: inVoiceCall(voice)) { _, inCall in if !inCall { close() } }
    }

    @ViewBuilder private func row(_ person: CallPerson) -> some View {
        let expanded = !person.isSelf && expandedID == person.id
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 10) {
                VoiceFace(person: person, size: 30, badges: false)
                VStack(alignment: .leading, spacing: 2) {
                    Text(person.name + (person.isSelf ? " (you)" : ""))
                        .font(CaperTheme.font(13, weight: person.speaking ? .black : .medium)).lineLimit(1)
                        .foregroundStyle(person.speaking ? CaperTheme.text : CaperTheme.muted)
                    status(person)
                }
                Spacer(minLength: 0)
                if !person.isSelf {
                    Button { expandedID = expanded ? nil : person.id } label: {
                        HStack(spacing: 4) {
                            Text("Audio").font(CaperTheme.font(11, weight: .bold))
                            CaperIcon(name: "chevron-down", size: 11).rotationEffect(.degrees(expanded ? 180 : 0))
                        }
                        .foregroundStyle(CaperTheme.muted)
                        #if os(iOS)
                        .frame(minWidth: 44, minHeight: 44)
                        #else
                        .padding(.horizontal, 6).frame(minHeight: 24)
                        #endif
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain).modifier(ControlHover())
                    .help("Audio controls for \(person.name)")
                    .accessibilityLabel("Audio controls for \(person.name)")
                    .accessibilityValue(expanded ? "Expanded" : "Collapsed")
                    .accessibilityIdentifier("participant-audio-\(person.id)")
                }
            }
            if expanded { audioControls(person) }
        }
        .padding(.horizontal, 8).padding(.vertical, 6)
        .background(expanded ? CaperTheme.raised : Color.clear, in: RoundedRectangle(cornerRadius: CaperTheme.Radius.control))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("voice-participant-\(person.id)")
    }

    /// One status: You muted X, Speaking, Deafened or Muted.
    @ViewBuilder private func status(_ person: CallPerson) -> some View {
        if person.locallyMuted {
            HStack(spacing: 4) {
                CaperIcon(name: "volume-x", size: 10)
                Text("You muted \(person.name)")
                    .accessibilityIdentifier("participant-local-muted-\(person.id)")
            }.font(CaperTheme.font(11)).foregroundStyle(CaperTheme.terracottaBright)
        } else if person.speaking {
            Text("Speaking").font(CaperTheme.font(11, weight: .medium)).foregroundStyle(CaperTheme.voiceSessionGreen)
        } else if person.deafened {
            Text("Deafened").font(CaperTheme.font(11)).foregroundStyle(CaperTheme.muted)
        } else if person.muted {
            Text("Muted").font(CaperTheme.font(11)).foregroundStyle(CaperTheme.muted)
        }
    }

    /// The per-person audio controls: they only change what you hear.
    private func audioControls(_ person: CallPerson) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("User volume · \(voice.participantGains[person.id] ?? 100)%")
                .font(CaperTheme.font(12, weight: .bold))
            CaperSlider(value: gain(person.id), in: 0...200, step: 1, defaultValue: 100)
                .accessibilityLabel("\(person.name) volume")
            Toggle("Mute for me", isOn: mutedForMe(person.id))
                .font(CaperTheme.font(12, weight: .medium))
            Text("Only changes what you hear.").font(CaperTheme.font(10)).foregroundStyle(CaperTheme.muted)
        }
        .padding(.leading, 40)
    }

    private func gain(_ id: String) -> Binding<Double> {
        Binding(
            get: { Double(voice.participantGains[id] ?? 100) },
            set: { voice.setParticipantGain(Int($0), participantID: id) }
        )
    }

    private func mutedForMe(_ id: String) -> Binding<Bool> {
        Binding(
            get: { voice.locallyMutedParticipants.contains(id) },
            set: { voice.setParticipantMuted($0, participantID: id) }
        )
    }
}

/// Another live room's card: its heading (its channel's row in the list, or a
/// visited channel's name and session time), then faces, names, (beneath a
/// row) the session time, and one Join (or Switch) that never changes the chat
/// being read. A tap anywhere but a control opens its chat. No speaking rings:
/// there is no audio from rooms you are not in.
#if os(iOS)
private struct LiveRoomCard<Heading: View>: View {
    @Bindable var model: AppModel
    let room: LiveRoom
    /// The heading is the room's channel row, already listed: only its body
    /// arrives beneath it, with the session time the row has no room for.
    let row: Bool
    let openChat: () -> Void
    let heading: Heading

    init(model: AppModel, room: LiveRoom, row: Bool, openChat: @escaping () -> Void, @ViewBuilder heading: () -> Heading) {
        self.model = model; self.room = room; self.row = row; self.openChat = openChat; self.heading = heading()
    }

    var body: some View {
        let action = ChannelVoiceAction(model: model, channel: room.channel)
        VStack(alignment: .leading, spacing: 0) {
            // A row keeps its own inset and selection, just inside the border.
            heading.padding([.horizontal, .top], row ? 3 : 10)
            HStack(spacing: 8) {
                RoomFaces(people: room.people, limit: 3)
                // The names truncate first; the time and Join keep their size.
                Text(LiveNow.names(room.people.map(\.name)))
                    .font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted)
                    .lineLimit(1).truncationMode(.tail)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .layoutPriority(-1)
                    .allowsHitTesting(false)
                    .accessibilityIdentifier("live-room-names-\(room.id)")
                if row, let startedAt = room.startedAt { VoiceTimer(startedAt: startedAt, size: 11).allowsHitTesting(false) }
                Button(action.title, action: SwipeTapGuard.unlessSwiping(action.join))
                    .buttonStyle(LiveJoinButtonStyle(primary: !action.switches, busy: action.busy) { model.prepareVoiceJoin(channel: room.channel) })
                    .disabled(!action.enabled)
                    .help(action.help)
                    .accessibilityLabel(action.description)
                    .accessibilityIdentifier("live-join-\(room.id)")
                    .modifier(PrepareVoiceOnApproach { model.prepareVoiceJoin(channel: room.channel) })
            }
            .padding([.horizontal, .bottom], 10)
            .padding(.top, row ? 2 : 6)
            .modifier(Entrance.anchored(when: row))
        }
        .modifier(LiveCardSurface(fill: LiveNowPalette.roomFill, border: LiveNowPalette.roomBorder, open: openChat))
        .modifier(Entrance.anchored(when: !row))
        .accessibilityElement(children: .contain)
        .accessibilityLabel("#\(room.channel.name), \(room.people.count) in voice")
        .accessibilityIdentifier("live-room-\(room.id)")
    }
}
#endif

/// Up to `limit` overlapping faces of a room you are not in, then a "+N" chip.
/// Not a control: a tap on them goes to the card or strip beneath.
private struct RoomFaces: View {
    let people: [VoiceSpectator]
    let limit: Int
    var size: CGFloat = 24
    var body: some View {
        HStack(spacing: 4) {
            HStack(spacing: -6) {
                ForEach(people.prefix(limit)) { person in
                    Avatar(name: person.name, size: size, avatarID: person.avatarId, picture: person.avatarPicture)
                }
            }
            if people.count > limit { MoreChip(count: people.count - limit) }
        }
        .fixedSize()
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

/// The "+N" chip after a short stack of faces.
private struct MoreChip: View {
    let count: Int
    var body: some View {
        Text("+\(count)").font(CaperTheme.font(10, weight: .bold).monospacedDigit())
            .foregroundStyle(CaperTheme.text)
            .padding(.horizontal, 6).frame(height: 20)
            .background(Capsule().fill(CaperTheme.raised))
            .overlay(Capsule().strokeBorder(CaperTheme.border))
    }
}

/// A live room's Join (eggshell fill, blackout label) and Switch (neutral surface).
/// Joining…/Leaving… keep their fill while disabled; an unavailable one steps
/// back to neutral chrome, with its tooltip. Touch prepares the join on press.
private struct LiveJoinButtonStyle: ButtonStyle {
    let primary: Bool
    var busy = false
    var prepare: () -> Void = {}
    func makeBody(configuration: Configuration) -> some View {
        LiveJoinLabel(configuration: configuration, primary: primary, busy: busy)
            .onChange(of: configuration.isPressed) { _, pressed in if pressed { prepare() } }
    }
}

private struct LiveJoinLabel: View {
    let configuration: ButtonStyleConfiguration
    let primary: Bool
    let busy: Bool
    @Environment(\.isEnabled) private var enabled
    @State private var hovered = false
    var body: some View {
        let accent = primary && (enabled || busy)
        let pressed = configuration.isPressed
        let fill: Color = accent ? (pressed ? CaperTheme.actionPress : hovered && enabled ? CaperTheme.actionHover : CaperTheme.action)
            : (pressed ? CaperTheme.composer : CaperTheme.raised)
        configuration.label
            .font(CaperTheme.font(12, weight: .bold))
            .foregroundStyle(accent ? CaperTheme.onAction : enabled || busy ? CaperTheme.text : CaperTheme.muted)
            .lineLimit(1).fixedSize()
            .padding(.horizontal, 12)
            #if os(iOS)
            .frame(height: 40)
            #else
            .frame(height: 26)
            #endif
            .background(fill, in: RoundedRectangle(cornerRadius: CaperTheme.Radius.control))
            .overlay(RoundedRectangle(cornerRadius: CaperTheme.Radius.control).strokeBorder(accent ? Color.clear : CaperTheme.border))
            #if os(iOS)
            // A 40-point control in a 44-point touch target.
            .frame(minHeight: 44)
            #endif
            .contentShape(Rectangle())
            .onHover { hovered = $0 }
            .modifier(ControlHover(wash: !accent))
    }
}

/// Phones (narrow layouts): a slim strip directly under the chat header. In a
/// call it shows the call's channel, the card's people in the card's order (up
/// to five faces, else four and "+N"), Connecting… or Reconnecting… until
/// connected, the time and Mute; the rest opens Browse, where the call's card
/// is. No name comes and goes with who speaks: their face's ring shows it.
/// Otherwise a channel with people in voice offers Join, which never changes
/// the chat being read.
#if os(iOS)
struct PhoneVoiceStrip: View {
    @Bindable var model: AppModel
    @Bindable var voice: VoiceClient
    /// The open channel, if it has voice: DMs and previews have none.
    let channel: Channel?
    let browse: () -> Void

    init(model: AppModel, channel: Channel?, browse: @escaping () -> Void) {
        self.model = model; voice = model.voice; self.channel = channel; self.browse = browse
    }

    var body: some View {
        let occupants = channel.map { voiceOccupants(model, channelID: $0.id) } ?? []
        if inVoiceCall(voice), let context = voice.context {
            strip { callStrip(context) }
        } else if let channel, !occupants.isEmpty {
            strip { joinStrip(channel, people: occupants) }
        }
    }

    private func strip<Content: View>(@ViewBuilder _ content: () -> Content) -> some View {
        content()
            .frame(maxWidth: .infinity, minHeight: 56, maxHeight: 56)
            .background(LiveNowPalette.stripFill)
            .modifier(BottomRule(color: LiveNowPalette.stripBorder))
            .modifier(Entrance(offset: CGSize(width: 0, height: -4), animation: CaperMotion.easeOut(CaperMotion.fast)))
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("voice-strip")
    }

    private func callStrip(_ context: VoiceContext) -> some View {
        let people = callPeople(model)
        let faces = LiveNow.stripFold(people)
        let pending = callPending(voice)
        let startedAt = callStartedAt(model)
        return HStack(spacing: 6) {
            Button(action: SwipeTapGuard.unlessSwiping(browse)) {
                HStack(spacing: 8) {
                    CaperIcon(name: "audio-lines", size: 16)
                        .foregroundStyle(pending == nil ? CaperTheme.voiceSessionGreen : LiveNowPalette.connecting)
                    Text("#\(context.channelName)").font(CaperTheme.font(13, weight: .bold)).foregroundStyle(CaperTheme.text)
                        .lineLimit(1)
                    HStack(spacing: 4) {
                        HStack(spacing: -6) {
                            ForEach(faces.shown) { VoiceFace(person: $0, size: 24, badges: false) }
                        }
                        if !faces.folded.isEmpty { MoreChip(count: faces.folded.count) }
                    }
                    .fixedSize()
                    if let pending {
                        Text(pending).font(CaperTheme.font(12, weight: .bold)).foregroundStyle(LiveNowPalette.connecting)
                            .lineLimit(1).fixedSize()
                    } else if let ring = voice.ring {
                        Text(ring.label).font(CaperTheme.font(12, weight: .bold)).foregroundStyle(callRingColor(ring))
                            .lineLimit(1).fixedSize()
                    }
                    Spacer(minLength: 4)
                    if let startedAt { VoiceTimer(startedAt: startedAt) }
                }
                .frame(maxHeight: .infinity)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Voice in #\(context.channelName)")
            .accessibilityValue([pending, LiveNow.people(people.count)].compactMap { $0 }.joined(separator: ", "))
            .accessibilityHint("Opens Browse, where your call is")
            .accessibilityIdentifier("voice-strip-open")
            CallMuteButton(voice: voice, identifier: "voice-strip-mute")
        }
        .padding(.leading, 13).padding(.trailing, 6)
    }

    private func joinStrip(_ channel: Channel, people: [VoiceSpectator]) -> some View {
        let action = ChannelVoiceAction(model: model, channel: channel)
        return HStack(spacing: 8) {
            CaperIcon(name: "audio-lines", size: 16).foregroundStyle(CaperTheme.voiceSessionGreen)
            Text("\(people.count) talking").font(CaperTheme.font(13, weight: .bold)).foregroundStyle(CaperTheme.text)
                .lineLimit(1).fixedSize()
                .accessibilityIdentifier("voice-strip-count")
            RoomFaces(people: Array(people.prefix(2)), limit: 2)
            Spacer(minLength: 4)
            Button(action.title, action: SwipeTapGuard.unlessSwiping(action.join))
                .buttonStyle(LiveJoinButtonStyle(primary: !action.switches, busy: action.busy) { model.prepareVoiceJoin(channel: channel) })
                .disabled(!action.enabled)
                .help(action.help)
                .accessibilityLabel(action.description)
                .accessibilityIdentifier("voice-strip-join")
                .modifier(PrepareVoiceOnApproach { model.prepareVoiceJoin(channel: channel) })
        }
        .padding(.leading, 13).padding(.trailing, 10)
    }
}
#endif

#if os(iOS)
private struct MemberPresenceView: View {
    @Bindable var model: AppModel
    @Bindable var presence: PresenceModel
    var close: (() -> Void)?
    @State private var profile: MentionCardTarget?
    @State private var pointer = MentionPointer()
    @State private var searching = false
    @FocusState private var searchFocused: Bool
    init(model: AppModel, close: (() -> Void)? = nil) { self.model = model; presence = model.presence; self.close = close }
    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text("Members").font(CaperTheme.font(12, weight: .bold)).foregroundStyle(CaperTheme.muted)
                if model.detail?.space.demo != true {
                    Text("\(model.detail?.members.count ?? 0)").font(CaperTheme.font(10, weight: .bold)).foregroundStyle(CaperTheme.muted)
                }
                Spacer()
                if model.detail?.space.demo != true && !searching {
                    Button { searching = true } label: { Image(systemName: "magnifyingglass").font(.system(size: 16)) }
                        .buttonStyle(SidebarIconButton()).accessibilityLabel("Search members")
                }
                if let close {
                    Button(action: SwipeTapGuard.unlessSwiping(close)) { CaperIcon(name: "x") }
                        .buttonStyle(SidebarIconButton()).accessibilityLabel("Close member list")
                }
            }.padding(.horizontal, 12).frame(height: 50)
                .modifier(BottomRule())
            if searching {
            HStack {
                    TextField("Name or username", text: $presence.query)
                        .font(CaperTheme.font(12))
                        .focused($searchFocused)
                        .onAppear { searchFocused = true }
                    Button { presence.query = ""; searching = false } label: { CaperIcon(name: "x") }
                        .buttonStyle(SidebarIconButton()).accessibilityLabel("Clear and close member search")
            }.padding(.horizontal, 12)
            }
            ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
            if model.detail?.space.demo == true {
                Text("General is open to everyone. People in voice appear in the channel sidebar.")
                    .font(CaperTheme.font(11)).foregroundStyle(CaperTheme.muted)
            } else if model.detail?.members.isEmpty != false {
                Text("No members to show.").font(CaperTheme.font(11)).foregroundStyle(CaperTheme.muted)
            } else if presence.loading {
                Text("Loading members…").font(CaperTheme.font(11)).foregroundStyle(CaperTheme.muted)
            } else {
                if presence.visibleMembers.isEmpty {
                    Text("No matching members.").font(CaperTheme.font(11)).foregroundStyle(CaperTheme.muted)
                }
                if let groups = model.detail?.memberGroups(channelID: model.selectedChannelID) {
                    // A private channel's readers lead on a slightly brighter
                    // neutral fill; the rest of the space follows, quieter.
                    let ids = Set(groups.inChannel.map(\.id))
                    let top = presence.visibleMembers.filter { ids.contains($0.id) }
                    let rest = presence.visibleMembers.filter { !ids.contains($0.id) }
                    if !top.isEmpty {
                        LazyVStack(alignment: .leading, spacing: 0) {
                            groupLabel("In #\(channelName)", count: top.count, primary: true)
                            presenceSections(top, quiet: false, ring: CaperTheme.sidebarRaised)
                        }.padding(.horizontal, 6).padding(.vertical, 4)
                            .background(CaperTheme.sidebarRaised, in: RoundedRectangle(cornerRadius: CaperTheme.Radius.card))
                            .accessibilityElement(children: .contain).accessibilityLabel("In #\(channelName)")
                    }
                    if !rest.isEmpty {
                        LazyVStack(alignment: .leading, spacing: 0) {
                            groupLabel("Others in this space", count: rest.count, primary: false)
                            presenceSections(rest, quiet: true, ring: CaperTheme.sidebar)
                        }.padding(.horizontal, 6).padding(.top, top.isEmpty ? 0 : 4)
                            .accessibilityElement(children: .contain).accessibilityLabel("Others in this space")
                    }
                } else {
                    presenceSections(presence.visibleMembers, quiet: false, ring: CaperTheme.sidebar)
                }
            }
            }.padding(.horizontal, 12)
            }
        }.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .background(CaperTheme.sidebar)
            .overlay(alignment: .leading) { Rectangle().fill(CaperTheme.border).frame(width: 1) }
            .coordinateSpace(.named(MentionCard.timelineSpace))
            .modifier(MentionCardHost(target: $profile, model: model, viewerID: model.account?.id))
            .onChange(of: model.detail?.space.id) { _, _ in profile = nil; searching = false }
            .onDisappear { presence.query = ""; searching = false }
    }
    private var channelName: String {
        model.detail?.channels.first { $0.id == model.selectedChannelID }?.name ?? ""
    }
    private func groupLabel(_ title: String, count: Int, primary: Bool) -> some View {
        HStack(spacing: 6) {
            Text(title).lineLimit(1)
            Text("\(count)").font(CaperTheme.font(10, weight: .bold))
        }.font(CaperTheme.font(11, weight: .bold))
            .foregroundStyle(primary ? CaperTheme.text : CaperTheme.muted)
            .padding(.horizontal, 6).padding(.top, 6).padding(.bottom, 2)
            .accessibilityElement(children: .combine).accessibilityAddTraits(.isHeader)
    }
    @ViewBuilder private func presenceSections(_ visible: [Member], quiet: Bool, ring: Color) -> some View {
        // Preserve the roster's order within each section.
        ForEach([PresenceStatus.online, .offline, .unknown], id: \.rawValue) { section in
            let rows = visible.filter { member in
                let status = model.memberStatus(for: member)
                return section == .online ? status.connected : status == section
            }
            if !rows.isEmpty {
                groupLabel(section == .online ? "Online" : section == .offline ? "Offline" : "Status unavailable", count: rows.count, primary: false)
                ForEach(rows) { memberRow($0, quiet: quiet || section == .offline, ring: ring) }
            }
        }
    }
    @ViewBuilder private func memberRow(_ listed: Member, quiet: Bool, ring: Color) -> some View {
        // Rows show live profile updates and your latest saved name and picture.
        let member = model.profiled(listed)
        let offline = model.memberStatus(for: member) == .offline
        Button {
            // Swiping the phone panel closed lifts on the row it started on.
            guard !SwipeTapGuard.swiping else { return }
            profile = MentionCardTarget(pill: MentionPill(id: member.id, username: member.username), pointer: pointer.location)
        } label: {
            HStack(spacing: 10) {
                ZStack(alignment: .bottomTrailing) {
                    Avatar(name: member.displayName, size: 30, avatarID: member.avatarId, picture: member.avatarPicture)
                    let status = model.memberStatus(for: member)
                    Circle().fill(statusColor(status)).frame(width: status == .dnd ? 13 : 10, height: status == .dnd ? 13 : 10)
                        .overlay(Circle().stroke(ring, lineWidth: 2))
                        .overlay { if status == .dnd { DoNotDisturbMoon() } }
                }
                Text(member.displayName).font(CaperTheme.font(12, weight: .medium)).lineLimit(1)
                    .foregroundStyle(quiet && !offline ? CaperTheme.muted : CaperTheme.text)
                Spacer(minLength: 0)
            }.frame(maxWidth: .infinity, minHeight: 38, alignment: .leading)
                .opacity(offline ? 0.6 : 1)
        }.buttonStyle(ProfileButtonStyle())
            .accessibilityLabel("Open profile for \(member.displayName)")
    }
    private func statusColor(_ status: PresenceStatus) -> Color {
        switch status { case .online: CaperTheme.green; case .idle: Color(red: 0.72, green: 0.60, blue: 0.35); case .dnd: CaperTheme.raised; case .offline, .unknown: CaperTheme.muted }
    }
}
#endif

/// The member list on phones, over the conversation below its header. It
/// slides in and out with Browse's curve and follows a finger the same way.
#if os(iOS)
private struct MembersOverlay: View {
    @Bindable var model: AppModel
    let shows: Bool
    let width: CGFloat
    let close: () -> Void
    @Environment(MembersDrawer.self) private var drawer: MembersDrawer?
    @Environment(\.statusColumn) private var statusColumn
    /// Bumped once a closing slide ends, to drop the list it kept in view.
    @State private var settled = 0

    var body: some View {
        let drag = drawer?.drag
        let settle = drawer?.settle
        let shown = drag ?? (shows ? 1 : 0)
        // Still sliding: the list stays until it is out of view (`settled`).
        let moving = settled >= 0 && settle.map { !$0.finished() } == true
        // Past the screen's edge, so the panel's shadow leaves with it.
        let travel = width + 8 + drawerShadowRoom
        let rest: CGFloat = shows ? 1 : 0
        ZStack(alignment: .trailing) {
            // The dimming also covers a status column, which shares the
            // conversation's surface; touches there stay with the system.
            Color.clear
                .background {
                    Color.black.opacity(0.25).allowsHitTesting(false)
                        .ignoresSafeArea(.container, edges: statusColumn.width > 0 ? .trailing : [])
                }
                .contentShape(Rectangle())
                .onTapGesture { if !SwipeTapGuard.swiping { close() } }
                // Each layer swipes closed within its own bounds, before its
                // margins: closed, the overlay must leave the conversation's
                // header and timeline gestures alone.
                .modifier(MembersSwipe(open: true, enabled: shows, navigate: close))
                .padding(.top, 50)
                .modifier(DrawerPose<MembersDrawer>(rest: rest, fallback: .tap) { (.zero, Double($0)) })
                .allowsHitTesting(shows)
                .accessibilityHidden(true)
            Group {
                // Only rendered while some of it is in view: hidden or transparent,
                // the closed list's "Members" header stayed in the iOS accessibility
                // tree for VoiceOver and the UI tests. Closing keeps the list until
                // it has slid away, rather than emptying the panel as it leaves.
                if shown > 0 || moving { MemberPresenceView(model: model, close: close) } else { Color.clear }
            }
                .frame(width: width)
                .clipShape(RoundedRectangle(cornerRadius: CaperTheme.Radius.canvas))
                // Outlined on every side, and lifted by the same shadow the conversation casts over Browse.
                .overlay(RoundedRectangle(cornerRadius: CaperTheme.Radius.canvas).strokeBorder(CaperTheme.border))
                .background {
                    RoundedRectangle(cornerRadius: CaperTheme.Radius.canvas).fill(CaperTheme.sidebar)
                        .shadow(color: .black.opacity(0.45), radius: 16, x: -12)
                }
                .modifier(MembersSwipe(open: true, enabled: shows, navigate: close))
                .padding(.top, 58).padding(.trailing, 8).padding(.bottom, 8)
                .modifier(DrawerPose<MembersDrawer>(rest: rest, fallback: .tap) { shown in
                    (CGSize(width: (1 - shown) * travel, height: 0), shown == 0 && !moving ? 0 : 1)
                })
                .allowsHitTesting(shows)
                .accessibilityElement(children: .contain)
                .accessibilityHidden(!shows)
        }
        .onChange(of: travel, initial: true) { _, travel in drawer?.travel = travel }
        .onChange(of: shown == 0) { _, closed in
            // Buttons and swipes record their slide first; `DrawerPose` records a model change's.
            guard closed, let settle = drawer?.settle, !settle.finished() else { return }
            let remaining = settle.timing.duration - Date().timeIntervalSince(settle.start)
            DispatchQueue.main.asyncAfter(deadline: .now() + remaining + 0.02) { settled += 1 }
        }
    }
}
#endif

#if os(macOS)
/// Web opens a participant's audio menu on right-click. A local event monitor
/// checks the row's frame, so nothing is layered over the row's own controls.
private final class RightClickBox {
    var frame: CGRect = .zero
    var monitor: Any?
}

private struct RightClickModifier: ViewModifier {
    let enabled: Bool
    let action: () -> Void
    @State private var box = RightClickBox()
    func body(content: Content) -> some View {
        content
            .background(GeometryReader { proxy in
                Color.clear
                    .onAppear { box.frame = proxy.frame(in: .global) }
                    .onChange(of: proxy.frame(in: .global)) { _, frame in box.frame = frame }
            })
            .onAppear {
                guard enabled, box.monitor == nil else { return }
                let box = box
                box.monitor = NSEvent.addLocalMonitorForEvents(matching: .rightMouseDown) { event in
                    guard let height = event.window?.contentView?.bounds.height else { return event }
                    let point = CGPoint(x: event.locationInWindow.x, y: height - event.locationInWindow.y)
                    guard box.frame.contains(point) else { return event }
                    action()
                    return nil
                }
            }
            .onDisappear {
                if let monitor = box.monitor { NSEvent.removeMonitor(monitor) }
                box.monitor = nil
            }
    }
}

private extension View {
    func onRightClick(enabled: Bool, perform action: @escaping () -> Void) -> some View {
        modifier(RightClickModifier(enabled: enabled, action: action))
    }
}
#endif

/// Web prepares a join as the pointer nears Join. Touch prepares on the press
/// instead, in the Join buttons' styles: a touch-down gesture on each button
/// would compete with the sidebar's scrolling.
#if os(iOS)
private struct PrepareVoiceOnApproach: ViewModifier {
    let prepare: () -> Void
    func body(content: Content) -> some View {
        content
    }
}
#endif

private struct VoiceJoinButton: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label.font(CaperTheme.font(11, weight: .bold)).foregroundStyle(CaperTheme.terracottaBright)
            .padding(.horizontal, 10)
            #if os(iOS)
            .frame(height: 44)
            #else
            .frame(height: 32)
            #endif
            .background(CaperTheme.terracotta.opacity(configuration.isPressed ? 0.25 : 0.14))
            .overlay(RoundedRectangle(cornerRadius: CaperTheme.Radius.control).stroke(CaperTheme.terracotta.opacity(0.7))).clipShape(RoundedRectangle(cornerRadius: CaperTheme.Radius.control))
            .modifier(ControlHover())
    }
}

#if os(iOS)
private struct AccountBar: View {
    @Bindable var model: AppModel
    @Bindable var voice: VoiceClient
    @Binding var sheet: WorkspaceSheet?
    @Bindable private var voiceMessages = VoiceMessageSettings.shared
    @State private var inputOptions = false
    @State private var outputOptions = false
    /// The narrowest sidebars leave room for a letter or two ("F…"): the avatar then stands alone.
    @State private var showsName = true
    init(model: AppModel, sheet: Binding<WorkspaceSheet?>) { self.model = model; voice = model.voice; _sheet = sheet }
    /// Web's identityName: the account's display name, else the chat identity's.
    private var identityName: String { model.account?.displayName ?? model.chat.currentAuthor?.name ?? "Guest" }
    var body: some View {
        VStack(spacing: 0) {
            // Your call lives in its channel's card in the list; its errors stay here.
            if let error = voice.error {
                HStack(alignment: .top, spacing: 8) {
                    // At least the dismiss button's height, so one line sits centred on its X.
                    Text(error).font(CaperTheme.font(11)).foregroundStyle(CaperTheme.error)
                        .fixedSize(horizontal: false, vertical: true)
                        .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                    Button { voice.error = nil } label: { CaperIcon(name: "x", size: 14) }
                        .buttonStyle(SidebarIconButton()).accessibilityLabel("Dismiss voice error")
                }.padding(9).background(CaperTheme.raised).clipShape(RoundedRectangle(cornerRadius: CaperTheme.Radius.control))
                    .accessibilityIdentifier("voice-error")
            }
            // Notifications and the team's Feedback stack above the account
            // row inside the same panel, separated from it by a hairline.
            if model.account != nil {
                VStack(spacing: 0) {
                    AccountPanelRow(symbol: "bell", title: "Notifications", count: model.activityUnread, capsule: false,
                                    selected: model.activityShown, value: model.activityUnread > 0 ? "\(model.activityUnread) unread" : "",
                                    hint: "Opens your notifications", identifier: "activity-inbox") { model.activityShown = true }
                    if model.isFeedbackTeam {
                        AccountPanelRow(symbol: "lifepreserver", title: FeedbackInbox.title, count: model.feedbackWaiting, capsule: true,
                                        selected: model.showingFeedback,
                                        value: model.feedbackWaiting > 0 ? FeedbackInbox.waitingLabel(model.feedbackWaiting) : "",
                                        hint: "Opens the feedback inbox", identifier: "feedback-inbox") { model.showingFeedback = true }
                    }
                }.padding(4).background(CaperTheme.raised)
                Rectangle().fill(CaperTheme.border).frame(height: 1)
            }
            HStack(spacing: 5) {
                Button { sheet = model.account == nil ? .login : .profile } label: {
                    HStack(spacing: 7) {
                        Avatar(name: identityName, size: 30, avatarID: model.account?.avatarId, picture: model.account?.avatarPicture)
                            .overlay(alignment: .bottomTrailing) { PresenceDot(status: model.ownStatusDot) }
                        if showsName {
                            Text(identityName).font(CaperTheme.font(13, weight: .medium)).lineLimit(1).truncationMode(.tail)
                        }
                    }.frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
                        // The width is what the controls leave, whether or not the name shows.
                        .onGeometryChange(for: Bool.self) { $0.size.width >= 76 } action: { showsName = $0 }
                }.buttonStyle(.plain).modifier(ControlHover())
                    .help(identityName)
                    // Web: the account's name, else the guest chat identity, with its profile label.
                    .accessibilityLabel(model.account == nil ? "Sign in to edit your profile" : "Edit profile for \(identityName)")
                    .accessibilityIdentifier("account-profile")
            Menu {
                Section("Audio settings") {
                    Toggle(VoiceMessage.sendOnStopTitle, isOn: $voiceMessages.sendOnStop)
                        .accessibilityIdentifier("voice-messages-send-on-stop")
                }
                Button("Audio test") { sheet = .audio }
                    .disabled(voice.phase == .leaving)
                if voice.phase == .connected || CaperRuntime.isAudioPreview("audio-statistics") {
                    Button("Connection details") { sheet = .connection }
                }
                if model.account?.debugEnabled == true && voice.phase == .connected {
                    Button("Audio diagnostics") { sheet = .diagnostics }
                }
                Button("What’s new") { model.whatsNew.open() }
                    .accessibilityIdentifier("open-whats-new")
                if model.account != nil {
                    Button("Notifications") { sheet = .notifications }
                        .accessibilityIdentifier("open-notifications")
                    Button("Privacy and blocked accounts") { sheet = .privacy }
                        .accessibilityIdentifier("open-privacy")
                    Button("Log out", role: .destructive) { Task { await model.logout() } }
                }
                else { Button("Sign in") { sheet = .login } }
            } label: {
                CaperIcon(name: "settings", size: 20).foregroundStyle(CaperTheme.muted)
                    .frame(width: 44, height: 44)
                    .contentShape(Rectangle())
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel("Account settings")
            }
                // Native borderless-menu chrome has its own bounds. Use the label's
                // rect for the hit target, hover wash and focus ring, as for Attach files.
                .menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden)
                .fixedSize()
                // The same hover and focus feedback as the microphone and deafen buttons beside it.
                .modifier(ControlHover())
                .accessibilityLabel("Account settings").accessibilityIdentifier("account-settings-menu")
            }.padding(4)
                .frame(height: CaperTheme.accountBarHeight)
                .background(CaperTheme.raised)
        }
        .overlay(RoundedRectangle(cornerRadius: CaperTheme.Radius.composer).stroke(CaperTheme.border)).clipShape(RoundedRectangle(cornerRadius: CaperTheme.Radius.composer))
        .sheet(isPresented: $model.activityShown) { ActivityInboxView(model: model) }
        .padding(.horizontal, 12).padding(.top, 12).padding(.bottom, CaperTheme.workspaceBottomInset)
        // Browse stays still beneath the sliding conversation. Its identity
        // must not crossfade or interpolate with the drawer's transaction.
        .transaction { transaction in
            if transaction.browseSlide { transaction.animation = nil }
        }
    }
}
#endif

/// Do Not Disturb's moon, over a member's status badge.
private struct DoNotDisturbMoon: View {
    var body: some View {
        Image(systemName: "moon.fill").font(.system(size: 7, weight: .bold)).foregroundStyle(CaperTheme.text)
            .accessibilityHidden(true)
    }
}

/// Web's Input Options / Output Options menus.
/// Web's PresenceDot: colored by status, labelled "Online", "Idle (last known;
/// reconnecting)" or "Status unavailable".
private struct PresenceDot: View {
    let status: PresenceStatus?
    var live = true
    var body: some View {
        let label = status.map { "\($0.label)\(live ? "" : " (last known; reconnecting)")" } ?? "Status unavailable"
        Circle().fill(color).frame(width: 10, height: 10).overlay(Circle().stroke(CaperTheme.raised, lineWidth: 2))
            .help(label).accessibilityElement().accessibilityLabel(label)
    }
    private var color: Color {
        switch status { case .online?: CaperTheme.green; case .idle?: Color(red: 0.72, green: 0.60, blue: 0.35); default: CaperTheme.muted }
    }
}

#if os(iOS)
private struct AccountAudioMenu: View {
    @Bindable var voice: VoiceClient
    let input: Bool
    @State private var error: String?
    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(input ? "Microphone" : "Audio output").font(CaperTheme.font(13, weight: .bold))
            IOSCurrentAudioRoute(voice: voice, input: input)
            if let error { Text(error).font(CaperTheme.font(11)).foregroundStyle(CaperTheme.error) }
            if input {
                Text("Input volume · \(voice.inputGain)%").font(CaperTheme.font(12))
                CaperSlider(value: Binding(get: { Double(voice.inputGain) }, set: { voice.setInputGain(Int($0)) }), in: 0...200, step: 1, defaultValue: 100)
                    .accessibilityLabel("Input volume")
            } else {
                Text("Output volume · \(voice.outputGain)%").font(CaperTheme.font(12))
                CaperSlider(value: Binding(get: { Double(voice.outputGain) }, set: { voice.setOutputGain(Int($0)) }), in: 0...200, step: 1, defaultValue: 100)
                    .accessibilityLabel("Output volume")
            }
        }.padding(16).frame(width: 260).background(CaperTheme.surface)
            .presentationCompactAdaptation(.popover)
            .task { await voice.refreshAudioDevices() }
    }
}
#endif

struct Avatar: View {
    let name: String; let size: CGFloat
    var avatarID: Int? = nil
    /// A custom picture replaces the saved mascot once it loads; the mascot
    /// (or initials) shows meanwhile and whenever it fails.
    var picture: CaperPicture? = nil
    var speaking = false
    var body: some View {
        PictureLoading(picture: picture, size: size) { frames in
            if let frames {
                // Custom pictures are rounded squares (30% corners, web's
                // --radius-avatar); the speaking ring follows that shape.
                PictureFrames(frames: frames, size: size)
                    .clipShape(Self.pictureShape(size))
                    .overlay { if speaking { Self.pictureShape(size).stroke(CaperTheme.green, lineWidth: 2) } }
                    .background { if speaking { Self.pictureShape(size + 6).fill(CaperTheme.green.opacity(0.2)).padding(-3) } }
            } else {
                // The saved mascot keeps its circle.
                saved.clipShape(Circle())
                    // Web: caper-green border with a soft outer ring while speaking.
                    .overlay { if speaking { Circle().stroke(CaperTheme.green, lineWidth: 2) } }
                    .background { if speaking { Circle().fill(CaperTheme.green.opacity(0.2)).padding(-3) } }
            }
        }
        .frame(width: size, height: size)
    }

    /// A custom picture's rounded square for a `side`-point avatar.
    static func pictureShape(_ side: CGFloat) -> RoundedRectangle {
        RoundedRectangle(cornerRadius: ProfilePicturePolicy.cornerRadius(side: side), style: .continuous)
    }

    /// The saved mascot, or initials when it is missing.
    private var saved: some View {
        Group {
            if let image = CaperAvatar.image(for: avatarID, side: size) {
                #if os(iOS)
                Image(uiImage: image).renderingMode(.original)
                    .resizable()
                    .scaledToFit()
                    .frame(width: size, height: size)
                #else
                Image(nsImage: image).renderingMode(.original)
                    .resizable()
                    .scaledToFit()
                    .frame(width: size, height: size)
                #endif
            } else {
                Text(String(name.prefix(1)).uppercased()).font(CaperTheme.font(size * 0.36, weight: .black))
                    .frame(width: size, height: size).background(CaperTheme.raised)
            }
        }.frame(width: size, height: size)
    }
}

private final class CaperResourceAnchor: NSObject {}
var caperResourceBundle: Bundle {
    #if SWIFT_PACKAGE
    return .module
    #else
    return Bundle(for: CaperResourceAnchor.self)
    #endif
}

extension AvatarArtwork {
    /// The mascots in the framework/package's own resources, trimmed with the
    /// other image caches when backgrounded or under memory pressure.
    static let core: AvatarArtwork = {
        let artwork = AvatarArtwork(bundle: caperResourceBundle)
        _ = NotificationCenter.default.addObserver(forName: BackgroundMemoryTrim.notification, object: nil, queue: nil) { _ in
            artwork.clearCache()
        }
        return artwork
    }()
}

extension CaperAvatar {
    /// The saved mascot, drawn from the bundled designs. Missing designs must
    /// show initials rather than a blank frame that still takes up avatar space.
    /// `side` is the size, in points, it is shown at.
    #if os(iOS)
    @MainActor public static func image(for avatarID: Int?, side: CGFloat = 256) -> UIImage? {
        guard let index = index(for: avatarID) else { return nil }
        return AvatarArtwork.core.image(index, side: side)
    }
    #else
    @MainActor public static func image(for avatarID: Int?, side: CGFloat = 256) -> NSImage? {
        guard let index = index(for: avatarID) else { return nil }
        return AvatarArtwork.core.image(index, side: side)
    }
    #endif
}

extension CaperDailyIcon {
    #if os(iOS)
    @MainActor public static func brandingImage(for index: Int) -> UIImage? {
        guard (0..<count).contains(index) else { return nil }
        return AvatarArtwork.core.image(index, branding: true)
    }
    #else
    @MainActor public static func brandingImage(for index: Int) -> NSImage? {
        guard (0..<count).contains(index) else { return nil }
        return AvatarArtwork.core.image(index, branding: true)
    }
    #endif
}

#if os(iOS)
private struct ConversationStage: View {
    @Bindable var model: AppModel
    let narrow: Bool
    let browse: () -> Void
    var createChannel: () -> Void = {}
    let membersVisible: Bool
    let toggleMembers: () -> Void
    var body: some View {
        if model.selectedChannelID == nil && model.selectedDirectMessageID == nil && model.visit == nil {
            VStack(spacing: 8) {
                // Wider windows already show Browse beside this, where the button did nothing.
                if narrow { Button(action: browse) { Label { Text("Browse spaces") } icon: { CaperIcon(name: "arrow-left", size: 14) } }.buttonStyle(CaperSecondaryButton()) }
                SquishyCaperView { squishes, flings in
                    model.reportSquishes(squishes: squishes, flings: flings)
                }
                .frame(width: 140, height: 140)
                let manage = model.can(Permission.manageChannels)
                // A space with nothing to browse points people at whoever can add channels (web).
                let noChannels = model.spaceHasNoChannels
                Text(model.spaces.isEmpty ? "Select a direct message" : noChannels ? "No channels yet" : "No joined channels").font(CaperTheme.font(20, weight: .bold))
                Text(model.spaces.isEmpty ? "Open a conversation from Direct messages."
                     : !noChannels ? "Browse public channels or accept a private invitation from the channel list."
                     : manage ? "Create a channel to start a conversation."
                     : "Ask \(model.spaceOwner?.displayName ?? "the space owner") to create one.")
                    .font(CaperTheme.font(13)).foregroundStyle(CaperTheme.muted)
                    // Centred under the heading, clear of the edges when it wraps.
                    .multilineTextAlignment(.center).padding(.horizontal, 24)
                if manage { Button("Create channel", action: createChannel).buttonStyle(CaperPrimaryButton()).frame(width: 160).padding(.top, 6) }
                else if noChannels, let owner = model.spaceOwner {
                    Button("Message \(owner.displayName)") { Task { await model.messageSpaceOwner() } }
                        .buttonStyle(CaperPrimaryButton()).padding(.top, 6)
                }
            }.frame(maxWidth: .infinity, maxHeight: .infinity).background(CaperTheme.conversation)
        } else { ChatView(model: model, narrow: narrow, browse: browse, membersVisible: membersVisible, toggleMembers: toggleMembers) }
    }
}
#endif

/// The timeline's content/viewport heights and whether its end is visible.
extension TimelinePin {
    /// `geometry` is the scrolled content's; `viewport` names the scroll view's space.
    init(_ geometry: GeometryProxy, viewport: String, firstID: String?, recent: [TimelineEntry]) {
        let visible = geometry.bounds(of: .named(viewport)) ?? CGRect(origin: .zero, size: geometry.size)
        height = visible.height
        contentHeight = geometry.size.height
        offset = visible.minY
        atBottom = visible.maxY >= geometry.size.height - 24
        self.firstID = firstID
        self.recent = recent
    }
}

#if os(iOS)
private struct ChatView: View {
    @Bindable var model: AppModel
    @Bindable var chat: ChatModel
    @Bindable var voice: VoiceClient
    let narrow: Bool
    let browse: () -> Void
    let membersVisible: Bool
    let toggleMembers: () -> Void
    @Environment(\.statusColumn) private var statusColumn
    @AppStorage("caper.threadPanelWidth") private var threadWidth = 400.0
    @State private var threadDragStart: Double?
    @State private var threadDragWidth: Double?
    @FocusState private var threadResizeFocused: Bool
    /// Web shows Connecting…/Offline only after a second without the gateway.
    @State private var showConnectionStatus = false
    /// The channel whose Join is running. Another channel's preview offers its own
    /// Join, and only the channel still open shows a failure.
    @State private var joiningChannelID: String?
    @State private var joinError: String?
    private var joining: Bool { joiningChannelID != nil && joiningChannelID == model.selectedChannelID }
    // A lazy message row can leave the viewport when the keyboard appears or
    // live messages arrive. Keep the picker presenter and target outside it.
    @State private var reactionMessage: ChatMessage?
    @State private var showingEmojiPicker = false
    /// Who reacted: opened by holding a chip (iOS) or its VoiceOver action.
    @State private var reactorsTarget: ReactorsTarget?
    /// The person card for a clicked `@mention` pill: a popover on macOS, a
    /// sheet on iPhone. Opening another pill replaces it.
    @State private var mentionCard: MentionCardTarget?
    @State private var mentionPointer = MentionPointer()
    /// Files are being dragged over the conversation.
    @State private var fileDropTargeted = false
    @State private var fileDropTarget: ChatModel.AttachmentTarget?

    /// The signed-in person, also while previewing without a chat session.
    private var viewerID: String? { chat.currentAuthor?.id ?? model.account?.id }

    private var reactorContext: ReactorContext {
        ReactorContext(viewerID: viewerID, sheetOpen: reactorsTarget != nil) { messageID, emoji in
            guard !SwipeTapGuard.swiping else { return }
            reactionMessage = nil; showingEmojiPicker = false
            reactorsTarget = ReactorsTarget(messageID: messageID, emoji: emoji)
        }
    }
    @StateObject private var composerAutocomplete = ComposerAutocompleteController()
    @State private var showingPins = false
    /// The row that was first before older history loaded: kept in place once it arrives.
    @State private var olderAnchor: String?
    @State private var timelinePin = TimelinePinBox()
    @State private var arrivals = MessageArrivals()
    @State private var timelineScrolling = false
    /// Block confirmation, from the DM header, the request bar or message actions.
    @State private var blockTarget: BlockTarget?
    /// Blocked runs shown in place (in memory only).
    @State private var revealedBlocked: Set<String> = []

    /// Channels offer the member list; phones only once the channel is joined.
    /// A feedback visit has none.
    private var membersAvailable: Bool {
        model.selectedDirectMessageID == nil && model.visit == nil && !(narrow && model.previewingChannel)
    }
    /// The open channel once joined, which has voice: the phone strip offers it
    /// and the phone subtitle counts it. Previews and DMs have none.
    private var voiceChannel: Channel? {
        // A visited space channel has voice too; DMs have none.
        if model.visit != nil { return model.visitChannel.flatMap { model.isVisitVoice($0) ? $0 : nil } }
        guard model.selectedDirectMessageID == nil, let channel = model.selectedChannel, channel.joined else { return nil }
        return channel
    }
    /// The open 1:1 DM, not personal notes.
    private var peerConversation: DirectMessageConversation? {
        model.selectedDirectMessage.flatMap { $0.peer == nil || $0.peer?.id == model.account?.id ? nil : $0 }
    }
    private var headerTitle: String {
        // A visit reads "#plans · Studio" or "Alice & Bob", from the visited history.
        if let visit = model.visit { return FeedbackInbox.title(channelName: chat.channelName, spaceName: chat.spaceName, direct: visit.direct) }
        return model.selectedDirectMessageID == nil ? "# \(chat.channelName.lowercased())" : chat.channelName
    }
    private var headerTitleLabel: String {
        if model.visit != nil { return "Visiting \(headerTitle)" }
        return model.selectedDirectMessageID == nil ? "# \(chat.channelName.lowercased())" : "Direct message with \(chat.channelName)"
    }
    /// The space's member count, where the member list applies to a joined channel.
    private var memberCount: Int? {
        guard membersAvailable, voiceChannel != nil, let detail = model.detail, detail.space.demo != true else { return nil }
        return detail.members.count
    }
    /// Web's headerSubtitle under a phone's title: "N members · M in voice", omitting what does not apply.
    private var headerSubtitle: String? {
        var parts: [String] = []
        if let count = memberCount { parts.append("\(count) \(count == 1 ? "member" : "members")") }
        if let channel = voiceChannel {
            let inVoice = voiceOccupants(model, channelID: channel.id).count
            if inVoice > 0 { parts.append("\(inVoice) in voice") }
        }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }
    /// Phones: the name is the conversation's menu trigger, as in Slack, holding
    /// Pins, Members and (in a 1:1 DM) Block. It fills the header's width.
    private var titleMenu: some View {
        let direct = model.selectedDirectMessageID != nil
        let membersTitle = membersVisible ? "Hide members" : "Members"
        let membersLabel: String = memberCount.map { "\(membersTitle) · \($0)" } ?? membersTitle
        return Menu {
            Button { showingPins = true } label: { Label { Text("Pins") } icon: { caperMenuIcon("pin") } }
            if membersAvailable {
                Button(action: toggleMembers) {
                    Label { Text(membersLabel) } icon: { caperMenuIcon("users") }
                }
            }
            if let conversation = peerConversation {
                Divider()
                peerMenuItems(conversation)
            }
        } label: {
            VStack(alignment: .leading, spacing: 1) {
                HStack(spacing: 4) {
                    Text(headerTitle).font(CaperTheme.font(14, weight: .bold)).foregroundStyle(CaperTheme.text).lineLimit(1)
                    CaperIcon(name: "chevron-down", size: 14).foregroundStyle(CaperTheme.muted)
                }
                if let subtitle = headerSubtitle {
                    Text(subtitle).font(CaperTheme.font(11)).foregroundStyle(CaperTheme.muted).lineLimit(1)
                }
            }
            .padding(.horizontal, 6)
            .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
            .contentShape(Rectangle())
        }
        .menuStyle(.borderlessButton).menuIndicator(.hidden)
        .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
        .modifier(ControlHover())
        .accessibilityLabel(model.visit != nil ? "\(headerTitle) options"
                            : "\(direct ? "" : "#")\(direct ? chat.channelName : chat.channelName.lowercased()) options")
        .accessibilityIdentifier("channel-title-menu")
        // Web keeps its visually hidden heading beside the menu: the conversation's
        // name for assistive technology, as on wider layouts.
        .background {
            Text(headerTitleLabel).font(CaperTheme.font(14, weight: .bold)).lineLimit(1)
                .foregroundStyle(Color.clear)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
                .allowsHitTesting(false)
                .accessibilityAddTraits(.isHeader)
                .accessibilityLabel(headerTitleLabel)
                .accessibilityIdentifier("selected-channel-name")
        }
    }
    private var timelineEntries: [TimelineEntry] {
        BlockedMessages.entries(chat.displayedChannelMessages, blocked: chat.blockedAuthorIDs, viewerID: viewerID, revealed: revealedBlocked)
    }
    private func channelRow(_ message: ChatMessage, grouping: MessageGrouping.Layout) -> some View {
        MessageRow(message: message, chat: chat, currentUserID: viewerID, reactors: reactorContext, mentionCards: mentionCards,
                   grouped: grouping.grouped.contains(message.id), continued: grouping.continued.contains(message.id),
                   requestBlock: { blockTarget = BlockTarget(author: $0) },
                   addReaction: {
                       guard chat.canInteract, reactorsTarget == nil, !SwipeTapGuard.swiping else { return }
                       showingEmojiPicker = true
                       reactionMessage = message
                   }) {
            // Holding a chip opens who reacted, not message actions; a swipe
            // that paused before moving opens neither.
            guard reactorsTarget == nil, !SwipeTapGuard.swiping else { return }
            showingEmojiPicker = false
            reactionMessage = message
        }
        .modifier(Entrance.message(arrivals.claim(message.clientMessageId)))
    }
    private func invitableSpaces(for peerID: String) -> [Space] {
        let open = model.detail.flatMap { detail in detail.members.contains { $0.id == peerID } ? detail.space.id : nil }
        return model.spaces.filter { model.can(Permission.createInvites, in: $0) && $0.demo != true && $0.id != open }
    }
    private func hasPeerMenuActions(_ conversation: DirectMessageConversation) -> Bool {
        guard let peer = conversation.peer else { return false }
        let blocked = conversation.blocked || model.blockedIDs.contains(peer.id)
        let canInvite = !blocked && !invitableSpaces(for: peer.id).isEmpty
        let canBlock = blocked || peer.canBlock
        return canInvite || canBlock
    }
    @ViewBuilder private func peerMenuItems(_ conversation: DirectMessageConversation) -> some View {
        if let peer = conversation.peer {
            let blocked = conversation.blocked || model.blockedIDs.contains(peer.id)
            let spaces = blocked ? [] : invitableSpaces(for: peer.id)
            if !spaces.isEmpty {
                Menu {
                    ForEach(spaces) { space in
                        Button(space.name) {
                            Task {
                                do { try await model.addSpaceMember(username: peer.username, spaceID: space.id) }
                                catch { chat.error = FriendlyError.message(for: error) }
                            }
                        }
                    }
                } label: {
                    Label { Text("Invite to space") } icon: { caperMenuIcon("user-plus") }
                }
                .accessibilityIdentifier("dm-invite-to-space")
            }
        }
        blockMenuItem(conversation)
    }
    @ViewBuilder private func blockMenuItem(_ conversation: DirectMessageConversation) -> some View {
        if let peer = conversation.peer {
            if conversation.blocked || model.blockedIDs.contains(peer.id) {
                Button("Unblock @\(peer.username)") { unblock(peer.id) }
                    .accessibilityIdentifier("dm-unblock")
            } else if peer.canBlock {
                Button("Block @\(peer.username)…", role: .destructive) { blockTarget = BlockTarget(peer: peer) }
                    .accessibilityIdentifier("dm-block")
            }
        }
    }
    private func unblock(_ accountID: String) {
        Task {
            do { try await model.unblock(accountID: accountID) }
            catch { chat.error = FriendlyError.message(for: error) }
        }
    }

    private var mentionCards: MentionCardContext {
        // A swipe that starts on an avatar, a name or a pill lifts on it too.
        MentionCardContext(pointer: mentionPointer, name: { model.mentionPerson($0, viewerID: viewerID).title }, open: { pill in
            guard !SwipeTapGuard.swiping else { return }
            reactionMessage = nil; showingEmojiPicker = false; reactorsTarget = nil
            mentionCard = MentionCardTarget(pill: pill, pointer: mentionPointer.location)
        }, openAuthor: { author in
            guard !SwipeTapGuard.swiping else { return }
            reactionMessage = nil; showingEmojiPicker = false; reactorsTarget = nil
            mentionCard = MentionCardTarget(author: author, pointer: mentionPointer.location)
        })
    }

    /// Reveal in the same update that clears the composer. Content geometry
    /// repeats this after lazy history resolves, without an extra task/frame.
    private func revealPending(_ proxy: ScrollViewProxy) {
        guard !timelineScrolling, let pending = chat.pendingMessage, pending.threadRootId == nil else { return }
        proxy.scrollTo("pending-\(pending.id)", anchor: .bottom)
    }
    /// The newest message (or the pending send) at the bottom, as when one arrives.
    private func revealLatest(_ proxy: ScrollViewProxy) {
        if chat.pendingMessage != nil { revealPending(proxy) }
        else if !chat.hasNewer, chat.focusedMessageID == nil, let id = chat.channelMessages.last?.id { proxy.scrollTo(id, anchor: .bottom) }
    }
    /// Older history goes above the reader's place. Remember the first row so
    /// the page that arrives cannot push it (and what they were reading) away.
    private func loadOlder() {
        let first = chat.channelMessages.first?.id
        olderAnchor = timelineEntries.first?.scrollID
        timelinePin.leftEnd()
        Task {
            await chat.loadOlder()
            // Nothing was added (an error, or a load already running): forget it.
            if chat.channelMessages.first?.id == first { olderAnchor = nil }
        }
    }
    init(model: AppModel, narrow: Bool, browse: @escaping () -> Void, membersVisible: Bool, toggleMembers: @escaping () -> Void) {
        self.model = model; chat = model.chat; voice = model.voice; self.narrow = narrow; self.browse = browse
        self.membersVisible = membersVisible; self.toggleMembers = toggleMembers
    }
    var body: some View {
        Group {
        GeometryReader { geometry in
            let maximum = Double(min(600, geometry.size.width - min(300, geometry.size.width / 2)))
            HStack(spacing: 0) {
                channelBody
                if chat.threadRootID != nil {
                    if narrow {
                    } else { resizableThread(maximum: maximum) }
                }
            }
        }
        .fullScreenCover(isPresented: Binding(get: { narrow && chat.threadRootID != nil }, set: { if !$0 { chat.closeThread() } })) {
            NativeThreadView(chat: chat, model: model, viewerID: viewerID, mentions: mentionSource, fullScreen: true)
                // A presentation: carry the column for its header rule.
                .environment(\.statusColumn, statusColumn)
                .presentationBackground(.clear)
        }
        }
        .overlay(alignment: .bottomTrailing) { statusColumnControls }
        .sheet(item: $chat.forwardTarget) { message in ForwardPickerView(chat: chat, message: message) }
        .sheet(item: $chat.forwardConversationTarget) { message in ForwardConversationView(chat: chat, messageID: message.id) }
    }
    /// iOS stacks system toolbars in iPhone Duo's status column. The header's
    /// actions go there the same way, level with the composer: below the island
    /// and status however tall they are. A phone thread covers the column.
    @ViewBuilder private var statusColumnControls: some View {
        if statusColumn.width > 0 && !(narrow && chat.threadRootID != nil) {
            VStack(spacing: 4) {
                Button { showingPins = true } label: { CaperIcon(name: "pin", size: 20) }
                    .buttonStyle(SidebarIconButton()).help("Pins").accessibilityLabel("Pins")
                    .accessibilityIdentifier("channel-pins")
                if membersAvailable {
                    Button(action: toggleMembers) { CaperIcon(name: "users", size: 20) }
                        .buttonStyle(SidebarIconButton())
                        .accessibilityLabel(membersVisible ? "Hide member list" : "Show member list")
                }
                if let conversation = peerConversation {
                    Menu { peerMenuItems(conversation) } label: {
                        CaperIcon(name: "ellipsis", size: 20).frame(width: 44, height: 44).contentShape(Rectangle())
                    }
                    .menuStyle(.borderlessButton).menuIndicator(.hidden).foregroundStyle(CaperTheme.muted)
                    .accessibilityLabel("Conversation options").accessibilityIdentifier("dm-options")
                }
            }
            .padding(4)
            // The composer's fill, so the capsule reads as its neighbour.
            .background(CaperTheme.composer, in: Capsule())
            .overlay(Capsule().strokeBorder(CaperTheme.border))
            .frame(width: statusColumn.width)
            .padding(.bottom, CaperTheme.workspaceBottomInset)
            .offset(x: statusColumn.width + statusColumn.gap)
        }
    }
    private var threadContent: some View {
        NativeThreadView(chat: chat, model: model, viewerID: viewerID, mentions: mentionSource)
    }
    private func resizableThread(maximum: Double) -> some View {
        let minimum = min(300, maximum)
        let width = min(maximum, max(minimum, threadDragWidth ?? threadWidth))
        func resize(_ value: Double) {
            threadWidth = max(300, min(maximum, max(minimum, value)))
        }
        return threadContent.frame(width: width)
            .overlay(alignment: .leading) {
                Color.clear.frame(width: 8).frame(maxHeight: .infinity)
                    .contentShape(Rectangle())
                    .overlay(alignment: .leading) {
                        if threadResizeFocused { Rectangle().fill(CaperTheme.terracotta).frame(width: 2) }
                    }
                    .modifier(ResizeCursor())
                    .highPriorityGesture(DragGesture(minimumDistance: 1, coordinateSpace: .global).onChanged { value in
                        threadResizeFocused = true
                        if threadDragStart == nil { threadDragStart = width }
                        threadDragWidth = min(maximum, max(minimum, (threadDragStart ?? width) - Double(value.translation.width)))
                    }.onEnded { _ in
                        if let value = threadDragWidth { resize(value) }
                        threadDragWidth = nil; threadDragStart = nil
                    })
                    .simultaneousGesture(TapGesture(count: 2).onEnded { resize(400); threadResizeFocused = true })
                    .onTapGesture { threadResizeFocused = true }
                    .focusable().focusEffectDisabled().focused($threadResizeFocused)
                    .accessibilityRepresentation {
                        if maximum > minimum {
                            Slider(value: Binding(get: { width }, set: { resize($0) }),
                                   in: minimum...maximum, step: min(10, maximum - minimum))
                        } else { Text("\(Int(width)) pixels") }
                    }
                    .accessibilityLabel("Thread width")
                    .accessibilityIdentifier("thread-panel-resize")
                    .accessibilityValue("\(Int(width)) pixels")
                    .accessibilityHint("Drag to resize. Left widens and Right narrows by 10 pixels; Home and End select the bounds. Double-click resets.")
                    .onKeyPress { press in
                        switch press.key {
                        case .leftArrow: resize(width + 10)
                        case .rightArrow: resize(width - 10)
                        case .home: resize(minimum)
                        case .end: resize(maximum)
                        default: return .ignored
                        }
                        return .handled
                    }
            }
            .modifier(Entrance.panel)
    }
    /// The channel's text field box, with the draft's link preview below the
    /// text inside it. A separate property keeps `channelBody` within the Swift
    /// type checker's time limit.
    private var channelComposerField: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(alignment: .bottom, spacing: 0) {
                HStack(alignment: .bottom, spacing: 0) {
                    AttachmentPickerButton(chat: chat).frame(height: composerMinHeight).padding(.leading, 4)
                    ZStack(alignment: .topLeading) {
                        if chat.draft.isEmpty {
                            Text(composerPlaceholder).font(CaperTheme.font(14)).foregroundStyle(CaperTheme.muted)
                                .padding(.leading, 5).padding(.top, 12).allowsHitTesting(false).accessibilityHidden(true)
                        }
                        messageComposer
                    }
                    .frame(minHeight: composerMinHeight, maxHeight: 174)
                    // Measure the text view instead of filling the 174-point maximum.
                    .fixedSize(horizontal: false, vertical: true)
                    .onChange(of: chat.draft) { _, value in chat.draftChanged(value) }
                    // The first link's card, after a pause in typing (a newer link cancels it).
                    .task(id: chat.composerPreviewLink) { await chat.loadComposerLinkPreview() }
                    .overlay(alignment: .topLeading) { ParityKeyboardProbe() }
                    channelGifButton
                }
                // The held microphone stays put while the bar covers the field.
                .modifier(VoiceComposerCover(chat: chat, inThread: false, height: composerMinHeight, controller: composerAutocomplete))
                VoiceRecordButton(chat: chat, inThread: false, height: composerMinHeight, controller: composerAutocomplete).padding(.trailing, 2)
            }
            ComposerEmbedPreview(chat: chat)
        }
        .modifier(ComposerBezelModifier())
    }
    /// Its own property: inline in `channelBody` it pushed that expression past
    /// the Swift type checker's time limit.
    @ViewBuilder private var channelGifButton: some View {
        ComposerEmojiButton(controller: composerAutocomplete, configuration: chat.klipy, mediaEnabled: chat.canSendGif(), send: { gif, query in
            Task { await chat.sendGif(gif, query: query) }
        }).frame(height: composerMinHeight)
    }
    private var channelBody: some View {
        VStack(spacing: 0) {
            HStack(spacing: narrow ? 5 : 10) {
                if narrow {
                    Button(action: SwipeTapGuard.unlessSwiping(browse)) { CaperIcon(name: "arrow-left", size: 20).frame(width: 44, height: 44).contentShape(Rectangle()) }
                        .buttonStyle(.plain).foregroundStyle(CaperTheme.muted).modifier(ControlHover()).accessibilityLabel("Back to Browse")
                }
                if model.visit == nil, let conversation = model.selectedDirectMessage {
                    let face = conversation.pictured(accountID: model.account?.id).first
                    Avatar(name: face?.displayName ?? conversation.title, size: 28, avatarID: face?.avatarId, picture: face?.avatarPicture)
                        .accessibilityHidden(true)
                }
                if narrow {
                    // Phones: the name opens the conversation's menu, as in Slack; Pins,
                    // Members and a 1:1 DM's Invite/Block move there.
                    titleMenu
                } else if let conversation = peerConversation, hasPeerMenuActions(conversation) {
                    Menu { peerMenuItems(conversation) } label: {
                        HStack(spacing: 4) {
                            Text(headerTitle).font(CaperTheme.font(14, weight: .medium)).foregroundStyle(CaperTheme.text).lineLimit(1)
                            CaperIcon(name: "chevron-down", size: 14).foregroundStyle(CaperTheme.muted)
                        }
                        .padding(.horizontal, 6).padding(.vertical, 4)
                        .contentShape(Rectangle())
                    }
                    .menuStyle(.borderlessButton).menuIndicator(.hidden)
                    .fixedSize(horizontal: false, vertical: true)
                    .layoutPriority(1)
                    .modifier(ControlHover())
                    .accessibilityLabel("\(headerTitle) options")
                    .accessibilityIdentifier("selected-channel-name")
                    Spacer()
                } else {
                    Text(headerTitle).font(CaperTheme.font(14, weight: .medium)).lineLimit(1)
                        .layoutPriority(1)
                        .accessibilityLabel(headerTitleLabel)
                        .accessibilityIdentifier("selected-channel-name")
                    Spacer()
                }
                // Before the buttons, so they stay put when the status comes and goes.
                if chat.liveState != .connected && showConnectionStatus {
                    Text(chat.liveState == .disconnected ? "Offline" : "Connecting…").font(CaperTheme.font(11, weight: .bold)).foregroundStyle(CaperTheme.muted)
                        .lineLimit(1).fixedSize()
                        .accessibilityIdentifier("chat-connection-status")
                }
                // Voice is not in the header: the channel list's live cards hold
                // your call and the rooms to join, and phones add a strip beneath it.
                // A status column holds these instead (`statusColumnControls`).
                if !narrow && statusColumn.width == 0 {
                    Button { showingPins = true } label: { CaperIcon(name: "pin", size: 20) }
                        .buttonStyle(SidebarIconButton()).help("Pins").accessibilityLabel("Pins")
                        .accessibilityIdentifier("channel-pins")
                    // Right of Pins, as on web.
                    if membersAvailable {
                        Button(action: toggleMembers) { CaperIcon(name: "users", size: 20) }
                            .buttonStyle(SidebarIconButton()).help(membersVisible ? "Hide member list" : "Show member list")
                            .accessibilityLabel(membersVisible ? "Hide member list" : "Show member list")
                    }
                    if let conversation = peerConversation {
                        Menu { peerMenuItems(conversation) } label: { CaperIcon(name: "ellipsis", size: 20) }
                            .menuStyle(.borderlessButton).menuIndicator(.hidden).frame(width: 28, height: 28)
                            .contentShape(Rectangle()).modifier(ControlHover())
                            .help("Conversation options").accessibilityLabel("Conversation options")
                            .accessibilityIdentifier("dm-options")
                    }
                }
                // Wider layouts close a visit back to the conversation before it;
                // phones go back to Browse, where the inbox stays open.
                if !narrow, model.visit != nil {
                    Button { Task { await model.closeVisit() } } label: { CaperIcon(name: "x", size: 20) }
                        .buttonStyle(SidebarIconButton()).help("Close").accessibilityLabel("Close conversation")
                        .accessibilityIdentifier("feedback-visit-close")
                }
            }
            .padding(.leading, narrow ? 13 : 18).padding(.trailing, narrow ? 10 : 18).frame(height: 50)
                .modifier(BottomRule())
                .modifier(BrowseSwipe(open: false, enabled: narrow && !membersVisible && !showingPins && reactionMessage == nil && reactorsTarget == nil && !showingEmojiPicker && mentionCard == nil, navigate: browse))
                .modifier(MembersSwipe(open: membersVisible, enabled: narrow && membersAvailable && !showingPins && reactionMessage == nil && reactorsTarget == nil && !showingEmojiPicker && mentionCard == nil, navigate: toggleMembers))
                // Checked as a channel opens: the strip's Join needs it, and a
                // visited channel has no sidebar row to check it.
                .task(id: voiceChannel?.id) {
                    if let channel = voiceChannel { await model.refreshVoiceAvailability(channel: channel) }
                }

            // Phones: your call, or the open channel's voice, directly under the header.
            if narrow { PhoneVoiceStrip(model: model, channel: voiceChannel, browse: browse) }

            ScrollViewReader { proxy in
                ScrollView(showsIndicators: false) {
                    let entries = timelineEntries
                    let recentRows = Array(entries.suffix(TimelinePin.recentRows))
                    // Read once per render: the geometry transform below runs on every
                    // scroll frame and must not re-derive the whole timeline each time.
                    let channelMessages = chat.channelMessages
                    let firstID = channelMessages.first?.id
                    // The channel's own pending message; a thread reply's shows in the thread.
                    let pending: PendingMessage? = chat.pendingMessage.flatMap { $0.threadRootId == nil ? $0 : nil }
                    let newMessagesID = model.channelNewMessagesDividerID()
                    let grouping = MessageGrouping.layout(entries, inThread: false, pending: pending, author: chat.currentAuthor, breakBeforeID: newMessagesID)
                    // Before any row is built, so rows see this render's arrivals.
                    let _ = arrivals.observe("channel", key: chat.channelID ?? "",
                                             ids: channelMessages.map(\.clientMessageId) + (pending.map { [$0.id] } ?? []),
                                             live: !chat.loading && !chat.loadFailed && !chat.hasNewer && !chat.loadingNewer)
                    VStack(spacing: 0) {
                        LazyVStack(spacing: 0) {
                            if !chat.loadFailed { HStack(spacing: 6) {
                                if chat.olderError != nil {
                                    Text("Couldn’t load older messages.")
                                    Button("Retry", action: SwipeTapGuard.unlessSwiping(loadOlder)).disabled(chat.loadingOlder)
                                        .accessibilityIdentifier("load-older-messages")
                                } else if chat.hasMore {
                                    Button(chat.loadingOlder ? "Loading…" : "Load older messages", action: SwipeTapGuard.unlessSwiping(loadOlder))
                                        .disabled(chat.loadingOlder)
                                        .accessibilityIdentifier("load-older-messages")
                                }
                                else { Text("Beginning of conversation") }
                            }.font(CaperTheme.font(11, weight: .medium)).foregroundStyle(CaperTheme.muted).frame(height: 44) }
                            if chat.loading && chat.messages.isEmpty {
                                MessageSkeleton()
                            }
                            ForEach(Array(entries.enumerated()), id: \.element.id) { index, entry in
                                VStack(spacing: 0) {
                                    if index == 0 || !ChatDateDivider.sameLocalDay(entries[index - 1].lastCreatedAt, entry.firstCreatedAt) {
                                        ChatDateDivider(createdAt: entry.firstCreatedAt)
                                    }
                                    switch entry {
                                    case let .message(message):
                                        if message.id == newMessagesID {
                                            HStack(spacing: 8) {
                                                Rectangle().frame(height: 1)
                                                Text("New messages").font(CaperTheme.font(11, weight: .medium)).fixedSize()
                                                Rectangle().frame(height: 1)
                                            }
                                            .foregroundStyle(CaperTheme.terracotta)
                                            .padding(.horizontal, 16).padding(.vertical, 8)
                                            .accessibilityIdentifier("channel-new-messages")
                                        }
                                        channelRow(message, grouping: grouping)
                                    case let .blocked(run):
                                        VStack(spacing: 0) {
                                            BlockedRunRow(run: run) { revealedBlocked = BlockedMessages.toggling(run, in: revealedBlocked) }
                                            if run.revealed { ForEach(run.messages) { channelRow($0, grouping: grouping) } }
                                        }
                                        .background(run.revealed ? CaperTheme.surface : .clear)
                                        .overlay(alignment: .leading) {
                                            if run.revealed { Rectangle().fill(CaperTheme.border).frame(width: 2) }
                                        }
                                    }
                                }.id(entry.scrollID)
                            }
                        }
                        // Keep the scroll target eager even when lazy history
                        // has not yet resolved the heights of preceding rows.
                        if let pending {
                            VStack(spacing: 0) {
                                if chat.channelMessages.last.map({ ChatDateDivider.sameLocalDay($0.createdAt, pending.createdAt) }) != true {
                                    ChatDateDivider(createdAt: pending.createdAt)
                                }
                                PendingMessageRow(pending: pending, author: chat.currentAuthor, error: chat.error,
                                                  rejected: chat.sendRejected, canEdit: chat.draft.isEmpty && chat.attachmentDrafts.isEmpty, chat: chat, uploadFailed: chat.sendUploadFailed, grouped: grouping.pendingGrouped,
                                                  retry: { Task { await chat.send() } },
                                                  edit: { _ = chat.discardRejected(edit: true) },
                                                  dismiss: { _ = chat.discardRejected() })
                                    .modifier(Entrance.message(arrivals.claim(pending.id)))
                            }.id("pending-\(pending.id)")
                                .onAppear { revealPending(proxy) }
                        }
                        if chat.loadFailed, let error = chat.error {
                            // Web's failed first load: worried Squishy Caper and the error with Try again.
                            VStack(spacing: 10) {
                                SquishyCaperView(error: true) { squishes, flings in
                                    model.reportSquishes(squishes: squishes, flings: flings)
                                }
                                .frame(width: 132, height: 132)
                                Text(error).font(CaperTheme.font(13)).foregroundStyle(CaperTheme.muted).multilineTextAlignment(.center)
                                Button("Try again") { if !SwipeTapGuard.swiping { Task { await chat.retryLoad() } } }.buttonStyle(CaperSecondaryButton())
                                    .accessibilityIdentifier("chat-try-again")
                            }.padding(.top, 48).padding(.horizontal, 24)
                        } else if chat.messages.isEmpty && !chat.loading && chat.pendingMessage == nil {
                            VStack(spacing: 7) {
                                SquishyCaperView { squishes, flings in
                                    model.reportSquishes(squishes: squishes, flings: flings)
                                }
                                .id(chat.channelID ?? "empty")
                                .frame(width: 140, height: 140)
                                if let conversation = model.selectedDirectMessage, conversation.isSelf(accountID: model.account?.id) {
                                    Text("You can message yourself here to keep notes, reminders, and ideas.")
                                        .font(CaperTheme.font(14, weight: .medium)).foregroundStyle(CaperTheme.muted).multilineTextAlignment(.center)
                                } else {
                                    Text("No messages yet.").font(CaperTheme.font(14, weight: .medium))
                                    Text(model.selectedDirectMessageID == nil ? "Start the conversation in #\(chat.channelName.lowercased())." : FeedbackInbox.emptyDirectNote(model.selectedDirectMessage, name: chat.channelName))
                                        .font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted).multilineTextAlignment(.center).padding(.horizontal, 24)
                                }
                            }.padding(.top, 56)
                        }
                    }
                    .modifier(TimelineArrivalMotion(key: chat.channelID ?? "", revision: arrivals.revision("channel"),
                                                    enabled: !timelineScrolling && !chat.loading && !chat.loadingOlder && !chat.loadingNewer && !chat.hasNewer && chat.focusedMessageID == nil))
                    // Preceding history can move the pending row without
                    // changing that row's own height; observe the whole extent.
                    .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { _ in revealPending(proxy) }
                    // Reactions grow existing rows; a draft or keyboard shrinks
                    // the viewport. Both retain a reader already at the bottom.
                    .onGeometryChange(for: TimelinePin.self) { TimelinePin($0, viewport: MentionCard.timelineSpace, firstID: firstID, recent: recentRows) } action: { pin in
                        if timelinePin.needsReveal(to: pin, scrolling: timelineScrolling) { revealLatest(proxy) }
                    }
                }
                .scrollDismissesKeyboard(.interactively)
                .accessibilityIdentifier("chat-timeline")
                .modifier(TimelineScrollActivity(active: $timelineScrolling))
                // Pills report the pointer in this space; the popover anchors in it too.
                .coordinateSpace(.named(MentionCard.timelineSpace))
                .modifier(MentionCardHost(target: $mentionCard, model: model, viewerID: viewerID))
                .modifier(BrowseSwipe(open: false, enabled: narrow && !membersVisible && reactionMessage == nil && reactorsTarget == nil && !showingEmojiPicker && mentionCard == nil, navigate: browse))
                // Right opens Browse; left opens Members, from anywhere in the timeline.
                .modifier(MembersSwipe(open: false, enabled: narrow && membersAvailable && !membersVisible && reactionMessage == nil && reactorsTarget == nil && !showingEmojiPicker && mentionCard == nil, navigate: toggleMembers))
                .onChange(of: chat.channelMessages.last?.id, initial: true) { old, id in
                    guard !timelineScrolling else { return }
                    if chat.pendingMessage != nil { revealPending(proxy) }
                    else if chat.focusedMessageID == nil, let id {
                        // As on web, only local sends (revealPending) override the reader's
                        // place: a new message follows a reader already at the end, while a
                        // new conversation or replaced history (the old last row is gone) opens there.
                        // History already loaded when the timeline appears (old == id) opens at
                        // the end too; the first layout measures the top before this runs.
                        let opening = old == id && !chat.hasNewer
                        let replaced = old.map { old in !chat.channelMessages.contains { $0.id == old } } ?? true
                        if opening || replaced { timelinePin.opened() }
                        if opening || replaced || timelinePin.atBottom { proxy.scrollTo(id, anchor: .bottom) }
                    }
                }
                // Older history arrived above: the row that was first stays at the top.
                .onChange(of: chat.channelMessages.first?.id) { _, _ in
                    guard let anchor = olderAnchor else { return }
                    olderAnchor = nil
                    proxy.scrollTo(anchor, anchor: .top)
                }
                .onChange(of: chat.focusRevision) { _, _ in
                    // A jump replaces the history window; it is not an older page.
                    olderAnchor = nil
                    if chat.focusedMessageID != nil { timelinePin.leftEnd() }
                    if let id = chat.focusedMessageID, chat.channelMessages.contains(where: { $0.id == id }) {
                        revealedBlocked.insert(id)
                        Task { @MainActor in
                            await Task.yield()
                            if chat.focusedMessageID == id { proxy.scrollTo(id, anchor: .center) }
                        }
                    }
                }
                .onChange(of: chat.pendingMessage?.id, initial: true) { _, _ in revealPending(proxy) }
                // A rejection adds the "Not sent" line with Edit and Dismiss after
                // the first scroll, so the row grows below the viewport; reveal it again.
                .onChange(of: chat.sendRejected) { _, _ in revealPending(proxy) }
                .onChange(of: chat.error) { _, _ in revealPending(proxy) }
            }

            if chat.hasNewer {
                HStack {
                    Button(chat.loadingNewer ? "Loading…" : "Load newer messages") { Task { await chat.loadNewer() } }.disabled(chat.loadingNewer)
                    Button("Back to latest") { Task { await chat.retryLoad() } }
                }.font(CaperTheme.font(11)).padding(10)
            }
            if let sessionError = chat.sessionError {
                HStack(spacing: 8) {
                    Text(sessionError).font(CaperTheme.font(11)).foregroundStyle(CaperTheme.error)
                    Button("Reconnect") { Task { await chat.retrySession() } }.buttonStyle(.plain)
                        .font(CaperTheme.font(11, weight: .bold)).foregroundStyle(CaperTheme.text).modifier(ControlHover())
                    Spacer()
                }.padding(.horizontal, 18)
            }
            if let error = chat.error, chat.pendingMessage == nil, !chat.loadFailed {
                Text(error).font(CaperTheme.font(11)).foregroundStyle(CaperTheme.error).frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 18)
            }
            // Phones show the conversation alone, without the account bar,
            // so voice permission and failure errors come with it.
            if narrow, let error = voice.error {
                HStack(alignment: .top, spacing: 8) {
                    Text(error).font(CaperTheme.font(11)).foregroundStyle(CaperTheme.error)
                        .fixedSize(horizontal: false, vertical: true)
                        .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                    Button { voice.error = nil } label: { CaperIcon(name: "x", size: 14) }
                        .buttonStyle(SidebarIconButton()).accessibilityLabel("Dismiss voice error")
                }.padding(9).background(CaperTheme.raised).clipShape(RoundedRectangle(cornerRadius: CaperTheme.Radius.control))
                    .overlay(RoundedRectangle(cornerRadius: CaperTheme.Radius.control).stroke(CaperTheme.border))
                    .padding(.horizontal, 18).padding(.top, 8)
                    .accessibilityElement(children: .contain)
                    .accessibilityIdentifier("voice-error-inline")
            }
            Group {
            if model.previewingChannel {
                VStack(alignment: .leading, spacing: 8) {
                HStack {
                    VStack(alignment: .leading, spacing: 5) {
                        Text("Preview").font(CaperTheme.font(12, weight: .bold))
                        (Text("Join ") + Text("#\(chat.channelName)").font(CaperTheme.font(12, weight: .bold)) + Text(" to interact with people here"))
                            .font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted)
                    }
                    Spacer()
                    Button(joining ? "Joining…" : "Join channel") {
                        guard !joining, let channel = model.selectedChannel else { return }
                        joiningChannelID = channel.id; joinError = nil
                        Task {
                            do { try await model.joinChannel(channel) }
                            catch { if model.selectedChannelID == channel.id { joinError = FriendlyError.message(for: error) } }
                            if joiningChannelID == channel.id { joiningChannelID = nil }
                        }
                    }.buttonStyle(CaperPrimaryButton()).disabled(joining)
                }
                if let joinError { Text(joinError).font(CaperTheme.font(11)).foregroundStyle(CaperTheme.error) }
                }.padding(12)
            } else if let request = model.selectedDirectMessage, let peer = request.peer, request.status == .incoming {
                // Requests are read-only: Accept, Decline or Block replace the composer.
                MessageRequestBar(model: model, conversation: request, peer: peer) { blockTarget = BlockTarget(peer: peer) }
            } else if let conversation = peerConversation, let peer = conversation.peer, conversation.blocked {
                BlockedConversationBar(peer: peer) { unblock(peer.id) }
            } else { VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 7) {
                if !chat.typingIndicator.isEmpty {
                    TypingDots(emojis: chat.typingIndicator.emojis)
                    Text(chat.typingIndicator.label).font(CaperTheme.font(11)).foregroundStyle(CaperTheme.muted).lineLimit(1)
                }
                Spacer()
            // A short row that pulls the next item closer keeps the gap above the field small.
            }.frame(height: 16).padding(.bottom, -4)
            if let reference = chat.replyTargets["channel"] { NativeReplyDraft(reference: reference, chat: chat, root: "channel") }
            if let notice = chat.attachmentNotice {
                Text(notice).font(CaperTheme.font(11)).foregroundStyle(CaperTheme.error)
            }
            VoiceComposerNotice(chat: chat, inThread: false)
            UploadWaitNotice(chat: chat, inThread: false)
            AttachmentDraftsView(chat: chat)
            HStack(alignment: .bottom, spacing: 8) {
                VStack(spacing: 6) {
                    if let conversation = peerConversation, let peer = conversation.peer, conversation.status == .outgoing {
                        Text(MessageRequests.waitingNotice(for: peer))
                            .font(CaperTheme.font(11)).foregroundStyle(CaperTheme.muted)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .accessibilityIdentifier("message-request-waiting")
                    }
                    if let root = chat.pendingMessage?.threadRootId, !chat.sending,
                       chat.error != nil || chat.sendRejected, chat.threadRootID != root {
                        HStack(spacing: 8) {
                            Text(chat.sendRejected ? "A thread reply wasn’t sent." : "A thread reply may not have sent.")
                                .foregroundStyle(CaperTheme.error)
                            Button("Review reply") { Task { await chat.openThread(root) } }
                        }.font(CaperTheme.font(11))
                    }
                    ComposerSuggestionsView(controller: composerAutocomplete)
                    channelComposerField
                }
                Button { Task { await chat.send() } } label: {
                    CaperIcon(name: "send", size: 16)
                        // Size the actual label, not only its styled background: clicks
                        // beside the glyph must submit too, especially on macOS.
                        .frame(width: 42, height: composerMinHeight)
                        .contentShape(Rectangle())
                }
                .buttonStyle(PrimaryIconButton())
                .disabled(!chat.canPressSend(inThread: false) || chat.pendingMessage?.threadRootId != nil)
                .help(chat.sending ? "Sending…" : chat.sendRejected ? "Edit or dismiss the rejected message before sending another." : "Send message")
                .accessibilityLabel("Send message")
                .accessibilityValue(chat.sending ? "Sending" : "")
                .accessibilityIdentifier("send-message-button")
            }
            .modifier(VoiceLockLayer())
            }
            }
            }.padding(.horizontal, 18).padding(.top, 4)
            // Keep breathing room above the keyboard/home-indicator safe area.
            .padding(.bottom, CaperTheme.workspaceBottomInset)
            .overlay(alignment: .top) { ComposerLip() }
            if chat.draft.unicodeScalars.count >= 3000 {
                Text("\(chat.draft.unicodeScalars.count.formatted()) / 4,000").font(CaperTheme.font(10)).monospacedDigit().foregroundStyle(counterTone).padding(.bottom, 6)
            }
        }
            // Paint behind iOS's rounded keyboard corners and under a status
            // column; only the background ignores the safe area, so the
            // controls still avoid the keyboard and the column.
            .background { CaperTheme.conversation.ignoresSafeArea() }
            // Uploads and GIFs (KLIPY_APP_KEY) are optional server configuration;
            // recheck per conversation.
            .task(id: model.selectedDirectMessageID ?? model.selectedChannelID ?? model.visit?.channelID) {
                await chat.checkUploadAvailability()
                await chat.checkKlipyAvailability()
            }
            // Finder, Files, Photos and other apps (iPad split view and Slide Over).
            // addAttachments keeps the first files that fit and removes the rest.
            .dropDestination(for: DroppedAttachment.self) { items, _ in
                guard let target = fileDropTarget ?? chat.attachmentTarget(), !items.isEmpty else {
                    items.forEach { AttachmentStaging.remove($0.file.url) }
                    return false
                }
                chat.addAttachments(items.map(\.file), to: target)
                fileDropTarget = nil
                return true
            } isTargeted: {
                fileDropTargeted = $0
                if $0 { fileDropTarget = chat.attachmentTarget() }
            }
            .overlay {
                if fileDropTargeted && chat.canAttach {
                    let text = AttachmentPolicy.dropText(channel: chat.channelName, direct: model.selectedDirectMessageID != nil || model.visit?.direct == true,
                                                         attached: chat.attachmentDrafts.count)
                    FileDropOverlay(title: text.title, detail: text.detail)
                }
            }
            .sheet(item: $reactorsTarget) { target in
                ReactorsSheet(chat: chat, messageID: target.messageID, emoji: target.emoji, viewerID: viewerID)
            }
            .sheet(item: $reactionMessage) { message in
                MessageActionsSheet(message: message, chat: chat, showingEmojiPicker: $showingEmojiPicker,
                                    canReact: chat.canInteract,
                                    canPin: chat.canInteract && !chat.pendingPins.contains(message.id),
                                    togglePin: {
                                        reactionMessage = nil
                                        Task { await chat.setPin(messageID: message.id, active: message.pin == nil) }
                                    },
                                    reply: { reactionMessage = nil; chat.replyInThread(to: message) },
                                    canForward: chat.canForward,
                                    forward: { reactionMessage = nil; chat.forwardTarget = message },
                                    quickReaction: { emoji in
                                        guard chat.canInteract, let author = chat.currentAuthor,
                                              let current = chat.messages.first(where: { $0.id == message.id }) else { return }
                                        let own = current.reactions?.first(where: { $0.emoji == emoji })?.authorIds.contains(author.id) == true
                                        reactionMessage = nil
                                        Task { await chat.setReaction(messageID: message.id, emoji: emoji, active: !own) }
                                    }, selectReaction: { emoji in
                                        guard chat.canInteract else { return }
                                        reactionMessage = nil
                                        Task { await chat.setReaction(messageID: message.id, emoji: emoji, active: true) }
                                    },
                                    block: BlockedMessages.canBlock(message.author, viewerID: viewerID, blocked: chat.blockedAuthorIDs)
                                        ? { blockTarget = BlockTarget(author: message.author) } : nil,
                                    unblock: BlockedMessages.canUnblock(message.author, viewerID: viewerID, blocked: chat.blockedAuthorIDs)
                                        ? { chat.unblock(message.author) } : nil,
                                    viewReactions: { emoji in reactorContext.show(message.id, emoji) },
                                    markUnread: model.canMarkUnread(message) ? { reactionMessage = nil; model.markUnread(message) } : nil)
            }
            .sheet(isPresented: $showingPins) {
                PinnedMessagesView(chat: chat, model: model, close: { showingPins = false })
            }
            .modifier(BlockConfirmation(target: $blockTarget) { target in
                do { try await model.block(target) } catch { chat.error = FriendlyError.message(for: error) }
            })
            .onChange(of: chat.isPreview) { _, preview in
                if preview { reactionMessage = nil; showingEmojiPicker = false }
            }
            .onChange(of: chat.currentAuthor?.id) { _, _ in reactionMessage = nil; showingEmojiPicker = false }
            .onChange(of: model.selectedChannelID) { _, _ in
                reactionMessage = nil; showingEmojiPicker = false; reactorsTarget = nil; showingPins = false; mentionCard = nil; olderAnchor = nil
                joinError = nil
            }
            .onChange(of: model.selectedDirectMessageID) { _, _ in
                reactionMessage = nil; showingEmojiPicker = false; reactorsTarget = nil; showingPins = false; mentionCard = nil; olderAnchor = nil
                joinError = nil
            }
            .onChange(of: model.visit?.channelID) { _, _ in
                reactionMessage = nil; showingEmojiPicker = false; reactorsTarget = nil; showingPins = false; mentionCard = nil; olderAnchor = nil
                joinError = nil
            }
            .task(id: chat.liveState) {
                showConnectionStatus = false
                guard chat.liveState != .connected else { return }
                do { try await Task.sleep(for: .seconds(1)) } catch { return }
                showConnectionStatus = true
            }
    }
    /// Web: "Message #general" in a channel, "Message Alice Smith" in a DM
    /// (including your own notes, named for you).
    private var composerPlaceholder: String {
        let direct = model.selectedDirectMessageID != nil || model.visit?.direct == true
        return direct ? "Message \(chat.channelName)" : "Message #\(chat.channelName.lowercased())"
    }
    /// Side-by-side layouts match the account bar; phones retain their compact editor.
    private var composerMinHeight: CGFloat { narrow ? 42 : CaperTheme.accountBarHeight }
    // Type-check the native editor and its optional callback separately from
    // channelBody's large SwiftUI builder; keep the editor at the same position.
    private var messageComposer: some View {
        let pasteAttachments: (() -> Bool)?
        if chat.canAttach {
            pasteAttachments = { chat.pasteAttachments() }
        } else {
            pasteAttachments = nil
        }
        return NativeMessageComposer(text: $chat.draft, placeholder: composerPlaceholder,
                                     controller: composerAutocomplete, mentions: mentionSource,
                                     submit: { Task { await chat.send() } },
                                     pasteAttachments: pasteAttachments, conversation: chat.editingContext)
            .modifier(ReplyComposerFocus(chat: chat, controller: composerAutocomplete, inThread: false))
    }
    /// `@` suggestions: the open space's members as `GET /api/spaces/{space}`
    /// returned them (only the specials until loaded), or in a DM everyone from
    /// `GET /api/people` (the DM's other participant until that loads); in a
    /// feedback visit, the reporter and people in the loaded messages. The
    /// signed-in account is never suggested; `@feedback` is offered everywhere.
    private var mentionSource: MentionSource { model.composerMentions }
    /// Web's counter tones at 3500 / 3750 / 3900 characters.
    private var counterTone: Color { ComposerCounter.tone(chat.draft.unicodeScalars.count) }
}
#endif

/// A leading checkbox keeps the broadcast option away from the reply's Send button.
private struct ThreadBroadcastToggleStyle: ToggleStyle {
    func makeBody(configuration: Configuration) -> some View {
        Button { configuration.isOn.toggle() } label: {
            HStack(spacing: 8) {
                Image(systemName: configuration.isOn ? "checkmark.square.fill" : "square")
                    .font(.system(size: 18))
                    .foregroundStyle(configuration.isOn ? CaperTheme.terracottaBright : CaperTheme.muted)
                    .frame(width: 24, height: 24)
                    .contentTransition(.identity)
                    .symbolEffectsRemoved()
                configuration.label.fixedSize(horizontal: false, vertical: true)
            }
            .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        // A binary choice should acknowledge the tap immediately, not inherit
        // a presentation animation or the system's symbol replacement effect.
        .transaction { $0.animation = nil; $0.disablesAnimations = true }
        // Preserve the native toggle's label, value and action for VoiceOver.
        .accessibilityRepresentation {
            Toggle(isOn: configuration.$isOn) { configuration.label }.toggleStyle(.switch)
        }
    }
}

#if os(iOS)
/// Follow a rightward drag over history, without borrowing the composer's gestures.
private struct ThreadBackSwipe: ViewModifier {
    let enabled: Bool
    let move: (CGFloat) -> Void
    let release: (Bool) -> Void
    // GestureState can reset before onEnded; the direction decision must survive
    // until release. The separate active flag also handles system cancellation.
    @State private var direction = 0
    @GestureState private var active = false

    /// Leave text selection, controls and nested horizontal scrollers alone.
    private func reservedStart(_ point: CGPoint) -> Bool {
        let window = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
            .flatMap(\.windows).first(where: \.isKeyWindow)
        var view = window?.hitTest(point, with: nil)
        while let current = view {
            if current is UIControl { return true }
            // Read-only message text can also be backed by UITextView; only
            // editors and active text selections should reserve its gesture.
            if let text = current as? UITextView,
               text.isEditable || text.selectedRange.length > 0 { return true }
            if let scroll = current as? UIScrollView,
               scroll.contentSize.width > scroll.bounds.width + 1 { return true }
            view = current.superview
        }
        return false
    }

    func body(content: Content) -> some View {
        content.contentShape(Rectangle()).scrollDisabled(active && direction == 1).simultaneousGesture(
            DragGesture(minimumDistance: 16, coordinateSpace: .global)
                .updating($active) { _, active, _ in active = true }
                .onChanged { value in
                    if direction == 0 {
                        direction = enabled && !reservedStart(value.startLocation) &&
                            value.translation.width > abs(value.translation.height) * 1.5 ? 1 : -1
                    }
                    if direction == 1 {
                        SwipeTapGuard.follow()
                        move(max(0, value.translation.width))
                    }
                }
                .onEnded { value in
                    let followed = direction == 1
                    // A child control can defer a fast drag's moves until lift.
                    let unobserved = direction == 0 && !reservedStart(value.startLocation)
                    direction = 0
                    guard followed || unobserved else { return }
                    SwipeTapGuard.release()
                    release(enabled && value.translation.width >= 72 &&
                            value.translation.width > abs(value.translation.height) * 1.5)
                }
        )
        .onChange(of: active) { _, active in
            guard !active else { return }
            DispatchQueue.main.async {
                guard !self.active, direction != 0 else { return }
                let followed = direction == 1
                direction = 0
                if followed { SwipeTapGuard.release(); release(false) }
            }
        }
    }
}
#endif

#if os(iOS)
private struct NativeThreadView: View {
    @Bindable var chat: ChatModel
    /// For the mention card: names from loaded members/people/DMs, and Message.
    let model: AppModel
    /// The signed-in person, for the mentions-me tint on replies.
    let viewerID: String?
    /// The conversation's `@` candidates, shared with the main composer.
    let mentions: MentionSource
    var fullScreen = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var backOffset: CGFloat = 0
    @State private var backWidth: CGFloat = 0
    @State private var closingBack = false
    @StateObject private var composerAutocomplete = ComposerAutocompleteController()
    @State private var fileDropTargeted = false
    @State private var fileDropTarget: ChatModel.AttachmentTarget?
    @State private var reactionMessage: ChatMessage?
    @State private var showingEmojiPicker = false
    @State private var reactorsTarget: ReactorsTarget?
    /// Pills in the thread open their own card, anchored in this panel.
    @State private var mentionCard: MentionCardTarget?
    @State private var mentionPointer = MentionPointer()
    private var mentionCards: MentionCardContext {
        MentionCardContext(pointer: mentionPointer, name: { model.mentionPerson($0, viewerID: viewerID).title }, open: { pill in
            guard !SwipeTapGuard.swiping else { return }
            reactionMessage = nil; showingEmojiPicker = false; reactorsTarget = nil
            mentionCard = MentionCardTarget(pill: pill, pointer: mentionPointer.location)
        }, openAuthor: { author in
            guard !SwipeTapGuard.swiping else { return }
            reactionMessage = nil; showingEmojiPicker = false; reactorsTarget = nil
            mentionCard = MentionCardTarget(author: author, pointer: mentionPointer.location)
        })
    }
    @State private var blockTarget: BlockTarget?
    @State private var revealedBlocked: Set<String> = []
    /// iOS: the forward picker for a thread message, presented by this view.
    @State private var forwardMessage: ChatMessage?
    /// As in the channel: the first reply before older ones load stays in place.
    @State private var olderAnchor: String?
    @State private var timelinePin = TimelinePinBox()
    @State private var arrivals = MessageArrivals()
    @State private var timelineScrolling = false
    /// Your latest reply sent from this thread: its arrival scrolls to it.
    @State private var localReplyID: String?
    /// Kept out of the body so the type checker handles it separately.
    private var sendReplyButton: some View {
        Button { Task { await chat.send(inThread: true) } } label: {
            CaperIcon(name: "send", size: 18)
                .frame(width: 42, height: 42)
                .contentShape(Rectangle())
        }
        .buttonStyle(PrimaryIconButton())
        .disabled(chat.threadLoading || chat.pendingMessage != nil || !chat.canPressSend(inThread: true))
        .help("Send reply")
        .accessibilityLabel("Send reply")
    }
    private func entries(_ messages: [ChatMessage]) -> [TimelineEntry] {
        BlockedMessages.entries(messages, blocked: chat.blockedAuthorIDs, viewerID: chat.viewerID, revealed: revealedBlocked)
    }
    private func threadRow(_ message: ChatMessage, grouping: MessageGrouping.Layout) -> some View {
        MessageRow(message: message, chat: chat, currentUserID: viewerID, reactors: reactors, mentionCards: mentionCards, inThread: true,
                   grouped: grouping.grouped.contains(message.id), continued: grouping.continued.contains(message.id),
                   requestBlock: { blockTarget = BlockTarget(author: $0) },
                   addReaction: {
                       showingEmojiPicker = true
                       reactionMessage = message
                   }) { showingEmojiPicker = false; reactionMessage = message }
            .modifier(Entrance.message(arrivals.claim(message.clientMessageId)))
            .onGeometryChange(for: String?.self) { geometry in
                // A later own or collapsed blocked reply must not hide a read acknowledgement.
                guard let rootID = message.threadRootId, message.seq == chat.unreadThreads[rootID],
                      !chat.threadHasNewer, !chat.threadLoading,
                      let visible = geometry.bounds(of: .named(MentionCard.timelineSpace)),
                      visible.height > 0, visible.minY < geometry.size.height,
                      visible.maxY >= geometry.size.height - 1 else { return nil }
                return message.seq
            } action: { seq in
                guard message.threadRootId == chat.threadRootID,
                      message.seq == chat.unreadThreads[chat.threadRootID ?? ""] else { return }
                model.threadVisibilityChanged(rootID: chat.threadRootID, seq: seq)
            }
            .onDisappear {
                if chat.visibleThreadReply?.seq == message.seq {
                    model.threadVisibilityChanged(rootID: nil, seq: nil)
                }
            }
    }
    /// The root and replies collapse like the channel: blocked runs show "Show".
    /// Replies group among themselves; the root never groups (empty `grouping`).
    /// Date dividers follow the channel's rule; `previous` is the shown root above the replies.
    @ViewBuilder private func threadEntries(_ rows: [TimelineEntry], grouping: MessageGrouping.Layout = .init(), after previous: String? = nil) -> some View {
        let divided = ChatDateDivider.divided(rows, after: previous)
        ForEach(rows) { entry in
            if divided.contains(entry.id) { ChatDateDivider(createdAt: entry.firstCreatedAt) }
            switch entry {
            case let .message(message): threadRow(message, grouping: grouping).id(message.id)
            case let .blocked(run):
                VStack(spacing: 0) {
                    BlockedRunRow(run: run) { revealedBlocked = BlockedMessages.toggling(run, in: revealedBlocked) }
                    if run.revealed { ForEach(run.messages) { threadRow($0, grouping: grouping) } }
                }
                .background(run.revealed ? CaperTheme.surface : .clear)
                .overlay(alignment: .leading) {
                    if run.revealed { Rectangle().fill(CaperTheme.border).frame(width: 2) }
                }
                .id(entry.scrollID)
            }
        }
    }
    private var replies: [ChatMessage] { chat.displayedThreadMessages }
    private func loadOlderReplies() {
        let first = chat.threadMessages.first?.id
        olderAnchor = entries(replies).first?.scrollID
        timelinePin.leftEnd()
        Task {
            await chat.loadThread(older: true)
            if chat.threadMessages.first?.id == first { olderAnchor = nil }
        }
    }
    /// DMs are named after the other person, without a channel `#`.
    private var direct: Bool { model.selectedDirectMessageID != nil || model.visit?.direct == true }
    private var reactors: ReactorContext {
        ReactorContext(viewerID: chat.currentAuthor?.id, sheetOpen: reactorsTarget != nil) { messageID, emoji in
            reactorsTarget = ReactorsTarget(messageID: messageID, emoji: emoji)
        }
    }
    private var canSwipeBack: Bool {
        fullScreen && !closingBack && reactionMessage == nil && !showingEmojiPicker && reactorsTarget == nil && mentionCard == nil &&
        blockTarget == nil && forwardMessage == nil && !fileDropTargeted
    }
    private func moveBack(_ offset: CGFloat) {
        guard !closingBack else { return }
        backOffset = reduceMotion ? 0 : min(backWidth, offset)
    }
    private func releaseBack(_ commit: Bool) {
        guard !closingBack else { return }
        closingBack = commit
        withAnimation(reduceMotion ? nil : CaperMotion.easeOut(CaperMotion.fast), completionCriteria: .removed) {
            backOffset = commit && !reduceMotion ? backWidth : 0
        } completion: {
            if commit {
                // The horizontal slide has already left the screen; don't run
                // fullScreenCover's second, vertical dismissal animation.
                var transaction = Transaction()
                transaction.disablesAnimations = true
                withTransaction(transaction) { chat.closeThread() }
            }
        }
    }
    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Button(action: SwipeTapGuard.unlessSwiping { chat.closeThread() }) {
                    CaperIcon(name: "arrow-left", size: 20)
                        .frame(width: 44, height: 44).contentShape(Rectangle())
                }.buttonStyle(.plain)
                    .accessibilityLabel(direct ? "Back to conversation" : "Back to channel")
                VStack(alignment: .leading, spacing: 3) { Text("Thread").font(CaperTheme.font(15, weight: .bold)); Text(direct ? "with \(chat.channelName)" : "in #\(chat.channelName)").font(CaperTheme.font(11)).foregroundStyle(CaperTheme.muted).lineLimit(1) }
                Spacer()
            }.padding(.horizontal, 18).frame(height: 50)
                .modifier(BottomRule())
                .modifier(ThreadBackSwipe(enabled: canSwipeBack, move: moveBack, release: releaseBack))
            ScrollViewReader { proxy in
                ScrollView(showsIndicators: false) {
                    // Read once per render, never per scroll frame in the geometry below.
                    let threadReplies = replies
                    let firstReplyID = threadReplies.first?.id
                    let replyRows = entries(threadReplies)
                    let root = chat.displayedMessages.first(where: { $0.id == chat.threadRootID })
                    // The row above the first reply, for its date divider.
                    let rootAbove: ChatMessage? = root.flatMap { $0.isDeleted ? nil : $0 }
                    // The root's reactions grow the thread as well as its replies'.
                    let recentRows: [TimelineEntry] = (root.flatMap { $0.isDeleted ? nil : entries([$0]) } ?? []) + replyRows.suffix(TimelinePin.recentRows)
                    let threadPending: PendingMessage? = chat.pendingMessage.flatMap { $0.threadRootId == chat.threadRootID ? $0 : nil }
                    let _ = arrivals.observe("thread", key: chat.threadRootID ?? "",
                                             ids: chat.threadMessages.map(\.clientMessageId) + (threadPending.map { [$0.id] } ?? []),
                                             live: chat.threadRootID != nil && !chat.threadLoading && !chat.threadHasNewer)
                    LazyVStack(spacing: 0) {
                        let grouping = MessageGrouping.layout(replyRows, inThread: true, pending: threadPending, author: chat.currentAuthor)
                        if let root {
                            if !root.isDeleted { threadEntries(entries([root])) }
                            if let summary = root.thread, summary.replyCount > 0 {
                                Text("\(summary.replyCount) \(summary.replyCount == 1 ? "reply" : "replies")").font(CaperTheme.font(11)).foregroundStyle(CaperTheme.muted).padding(12)
                            }
                        }
                        if chat.threadLoading && replies.isEmpty {
                            MessageSkeleton(rows: 2, label: "Loading thread replies")
                        }
                        // Styled like the channel's "Load older messages" row.
                        if let error = chat.threadError {
                            HStack(spacing: 6) {
                                Text(error).foregroundStyle(CaperTheme.error).fixedSize(horizontal: false, vertical: true)
                                Button("Retry") { Task { await chat.loadThread() } }.disabled(chat.threadLoading)
                            }.font(CaperTheme.font(11, weight: .medium)).padding(.horizontal, 18).frame(minHeight: 44)
                        }
                        if chat.threadHasMore {
                            Button(chat.threadLoading ? "Loading…" : "Load older replies", action: loadOlderReplies)
                                .disabled(chat.threadLoading).frame(height: 44)
                        }
                        threadEntries(replyRows, grouping: grouping, after: rootAbove?.createdAt)
                        if chat.threadHasNewer {
                            Button(chat.threadLoading ? "Loading…" : "Load newer replies") { Task { await chat.loadThread(newer: true) } }
                                .disabled(chat.threadLoading).frame(height: 44)
                        }
                        if replies.isEmpty && !chat.threadLoading && chat.threadError == nil { Text(chat.isPreview ? "No replies yet." : "No replies yet. Start the thread.").font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted).padding(18) }
                        if let pending = threadPending {
                            if (threadReplies.last ?? rootAbove).map({ ChatDateDivider.sameLocalDay($0.createdAt, pending.createdAt) }) != true {
                                ChatDateDivider(createdAt: pending.createdAt)
                            }
                            PendingMessageRow(pending: pending, author: chat.currentAuthor, error: chat.error, rejected: chat.sendRejected, canEdit: chat.threadDraft.isEmpty && chat.threadAttachmentDrafts.isEmpty, chat: chat,
                                uploadFailed: chat.sendUploadFailed, grouped: grouping.pendingGrouped,
                                retry: { Task { await chat.send(inThread: true) } },
                                edit: { _ = chat.discardRejected(edit: true) }, dismiss: { _ = chat.discardRejected() })
                                .modifier(Entrance.message(arrivals.claim(pending.id)))
                        }
                    }
                    .modifier(TimelineArrivalMotion(key: chat.threadRootID ?? "", revision: arrivals.revision("thread"),
                                                    enabled: !timelineScrolling && !chat.threadLoading && !chat.threadHasNewer && chat.focusedMessageID == nil))
                    // Follow reaction height changes as well as a shorter viewport.
                    .onDisappear { model.threadVisibilityChanged(rootID: nil, seq: nil) }
                    .onGeometryChange(for: TimelinePin.self) { TimelinePin($0, viewport: MentionCard.timelineSpace, firstID: firstReplyID, recent: recentRows) } action: { pin in
                        if timelinePin.needsReveal(to: pin, scrolling: timelineScrolling), !chat.threadHasNewer, chat.focusedMessageID == nil, let id = replies.last?.id ?? chat.threadRootID { proxy.scrollTo(id, anchor: .bottom) }
                    }
                }
                .scrollDismissesKeyboard(.interactively)
                .modifier(ThreadBackSwipe(enabled: canSwipeBack, move: moveBack, release: releaseBack))
                .modifier(TimelineScrollActivity(active: $timelineScrolling))
                .coordinateSpace(.named(MentionCard.timelineSpace))
                .modifier(MentionCardHost(target: $mentionCard, model: model, viewerID: viewerID))
                .onChange(of: replies.last?.id, initial: true) { old, id in
                    guard !timelineScrolling, chat.focusedMessageID == nil, let id else { return }
                    // As on web: another person's reply follows only a reader at the end;
                    // a newly opened thread (including one whose replies were already
                    // loaded, old == id) and your own reply always show the latest.
                    let opening = old == id && !chat.threadHasNewer
                    let replaced = old.map { old in !replies.contains { $0.id == old } } ?? true
                    if opening || replaced { timelinePin.opened() }
                    if opening || replaced || timelinePin.atBottom || replies.last?.clientMessageId == localReplyID { proxy.scrollTo(id, anchor: .bottom) }
                }
                .onChange(of: chat.pendingMessage?.id) { _, id in
                    if let id, let root = chat.pendingMessage?.threadRootId, root == chat.threadRootID { localReplyID = id }
                }
                // Older replies arrived above: the reply that was first stays at the top.
                .onChange(of: chat.threadMessages.first?.id) { _, _ in
                    guard let anchor = olderAnchor else { return }
                    olderAnchor = nil
                    proxy.scrollTo(anchor, anchor: .top)
                }
                    .onChange(of: chat.focusRevision, initial: true) { _, _ in
                        if chat.focusedMessageID != nil { timelinePin.leftEnd() }
                        if let id = chat.focusedMessageID, replies.contains(where: { $0.id == id }) {
                            revealedBlocked.insert(id)
                            Task { @MainActor in
                                await Task.yield()
                                if chat.focusedMessageID == id { proxy.scrollTo(id, anchor: .center) }
                            }
                        }
                    }
            }
            if chat.isPreview { Text(direct ? "You can’t reply in this conversation." : "Join the channel to reply.").font(CaperTheme.font(12)).padding(18) }
            else { VStack(alignment: .leading, spacing: 8) {
                if let root = chat.threadRootID, let reference = chat.replyTargets[root] { NativeReplyDraft(reference: reference, chat: chat, root: root) }
                if let error = chat.error, chat.pendingMessage == nil { Text(error).font(CaperTheme.font(11)).foregroundStyle(CaperTheme.error) }
                if let error = chat.sessionError {
                    // As under the channel's composer.
                    HStack(spacing: 8) {
                        Text(error).font(CaperTheme.font(11)).foregroundStyle(CaperTheme.error)
                        Button("Reconnect") { Task { await chat.retrySession() } }.buttonStyle(.plain)
                            .font(CaperTheme.font(11, weight: .bold)).foregroundStyle(CaperTheme.text).modifier(ControlHover())
                    }
                }
                if let notice = chat.threadAttachmentNotice {
                    Text(notice).font(CaperTheme.font(11)).foregroundStyle(CaperTheme.terracottaBright)
                }
                VoiceComposerNotice(chat: chat, inThread: true)
                UploadWaitNotice(chat: chat, inThread: true)
                AttachmentDraftsView(chat: chat, inThread: true)
                Toggle(isOn: $chat.threadBroadcast) {
                    (Text("Also send to ") + Text(direct ? chat.channelName : "#\(chat.channelName)").font(CaperTheme.font(11, weight: .bold)))
                        .font(CaperTheme.font(11)).foregroundStyle(CaperTheme.muted)
                }
                .toggleStyle(ThreadBroadcastToggleStyle())
                .disabled(chat.pendingMessage != nil)
                ComposerSuggestionsView(controller: composerAutocomplete)
                HStack(alignment: .bottom, spacing: 8) {
                    // As the channel's field: the reply draft's link preview sits below the text inside the box.
                    VStack(alignment: .leading, spacing: 0) {
                    HStack(alignment: .bottom, spacing: 0) {
                        HStack(alignment: .bottom, spacing: 0) {
                            AttachmentPickerButton(chat: chat, inThread: true).padding(.leading, 4)
                            // Like the channel composer: the placeholder sits behind the clear editor, which draws none.
                            ZStack(alignment: .topLeading) {
                                if chat.threadDraft.isEmpty {
                                    Text("Reply to thread…").font(CaperTheme.font(14)).foregroundStyle(CaperTheme.muted)
                                        .padding(.leading, 5).padding(.top, 12).allowsHitTesting(false).accessibilityHidden(true)
                                }
                                threadComposer
                            }
                                .frame(minHeight: 42, maxHeight: 174)
                                .fixedSize(horizontal: false, vertical: true)
                                .overlay(alignment: .topLeading) { ParityKeyboardProbe() }
                            threadGifButton
                        }
                        .modifier(VoiceComposerCover(chat: chat, inThread: true, controller: composerAutocomplete))
                        VoiceRecordButton(chat: chat, inThread: true, controller: composerAutocomplete).padding(.trailing, 2)
                    }
                        ComposerEmbedPreview(chat: chat, inThread: true)
                    }
                        .task(id: chat.draftPreviewLink(inThread: true)) { await chat.loadComposerLinkPreview(inThread: true) }
                        .modifier(ComposerBezelModifier())
                    sendReplyButton
                }
                .modifier(VoiceLockLayer())
                if let pending = chat.pendingMessage, pending.threadRootId != chat.threadRootID,
                   !chat.sending, chat.error != nil || chat.sendRejected {
                    Text("Confirm or dismiss the pending message before sending a reply.").font(CaperTheme.font(11)).foregroundStyle(CaperTheme.error)
                }
            }.padding(.horizontal, 12)
            .padding(.top, 12)
            .padding(.bottom, 16)
            .overlay(alignment: .top) { ComposerLip() }
            }
        }.background { CaperTheme.conversation.ignoresSafeArea() }
            .overlay(alignment: .leading) { Rectangle().fill(CaperTheme.border).frame(width: 1) }
            .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { backWidth = $0 }
            .offset(x: backOffset)
            .allowsHitTesting(!closingBack)
            .dropDestination(for: DroppedAttachment.self) { items, _ in
                guard let target = fileDropTarget ?? chat.attachmentTarget(inThread: true), !items.isEmpty else {
                    items.forEach { AttachmentStaging.remove($0.file.url) }
                    return false
                }
                chat.addAttachments(items.map(\.file), to: target)
                fileDropTarget = nil
                return true
            } isTargeted: {
                fileDropTargeted = $0
                if $0 { fileDropTarget = chat.attachmentTarget(inThread: true) }
            }
            .overlay {
                if fileDropTargeted && chat.canAttach {
                    let text = AttachmentPolicy.dropText(channel: chat.channelName, direct: direct, attached: chat.threadAttachmentDrafts.count)
                    FileDropOverlay(title: "Add files to thread", detail: text.detail)
                }
            }
            .sheet(item: $reactionMessage) { message in
                MessageActionsSheet(message: message, chat: chat, showingEmojiPicker: $showingEmojiPicker,
                    canReact: chat.canInteract,
                    canPin: chat.canInteract && !chat.pendingPins.contains(message.id),
                    togglePin: { reactionMessage = nil; Task { await chat.setPin(messageID: message.id, active: message.pin == nil) } },
                    reply: nil, inThread: true,
                    // The conversation's forward sheet is under this cover on iPhone; the thread presents its own.
                    canForward: chat.canForward, forward: { forwardMessage = message },
                    quickReaction: { emoji in
                        let own = message.reactions?.first { $0.emoji == emoji }?.authorIds.contains(chat.currentAuthor?.id ?? "") == true
                        reactionMessage = nil; Task { await chat.setReaction(messageID: message.id, emoji: emoji, active: !own) }
                    }, selectReaction: { emoji in reactionMessage = nil; Task { await chat.setReaction(messageID: message.id, emoji: emoji, active: true) } },
                    block: BlockedMessages.canBlock(message.author, viewerID: chat.viewerID, blocked: chat.blockedAuthorIDs)
                        ? { blockTarget = BlockTarget(author: message.author) } : nil,
                    unblock: BlockedMessages.canUnblock(message.author, viewerID: chat.viewerID, blocked: chat.blockedAuthorIDs)
                        ? { chat.unblock(message.author) } : nil,
                    viewReactions: { emoji in reactors.show(message.id, emoji) },
                    markUnread: model.canMarkUnread(message) ? { reactionMessage = nil; model.markUnread(message) } : nil)
            }
            .sheet(item: $reactorsTarget) { target in ReactorsSheet(chat: chat, messageID: target.messageID, emoji: target.emoji, viewerID: chat.currentAuthor?.id) }
            .sheet(item: $forwardMessage) { message in ForwardPickerView(chat: chat, message: message) }
            .onChange(of: reactionMessage?.id) { _, id in if id == nil { showingEmojiPicker = false } }
            .onChange(of: chat.editingContext) { _, _ in reactionMessage = nil; reactorsTarget = nil; forwardMessage = nil }
            .modifier(BlockConfirmation(target: $blockTarget) { await chat.block($0) })
            // The thread is a cover on iPhone, which only it can present over.
            .modifier(MediaViewerHost())
            .modifier(AttachmentEditorHost())
            // One element for the whole panel; without it SwiftUI copies the
            // identifier onto every child and a query for the panel is ambiguous.
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("message-thread")
    }

    /// Kept out of `body`, like the channel's, for the Swift type checker.
    @ViewBuilder private var threadGifButton: some View {
        ComposerEmojiButton(controller: composerAutocomplete, enabled: !chat.threadLoading, configuration: chat.klipy,
                            mediaEnabled: chat.canSendGif(inThread: true), send: { gif, query in
            Task { await chat.sendGif(gif, inThread: true, query: query) }
        })
    }

    private var threadComposer: some View {
        let paste: (() -> Bool)? = chat.canAttach ? { chat.pasteAttachments(inThread: true) } : nil
        return NativeMessageComposer(text: $chat.threadDraft, placeholder: "Reply to thread…", controller: composerAutocomplete,
                                     mentions: mentions, submit: { Task { await chat.send(inThread: true) } }, pasteAttachments: paste,
                                     conversation: "\(chat.editingContext):\(chat.threadRootID ?? "")")
            .modifier(ReplyComposerFocus(chat: chat, controller: composerAutocomplete, inThread: true))
    }
}
#endif

/// Keep the intent until the destination is mounted and covering sheets have finished dismissing.
private struct ReplyComposerFocus: ViewModifier {
    @Bindable var chat: ChatModel
    let controller: ComposerAutocompleteController
    let inThread: Bool
    func body(content: Content) -> some View {
        content.task(id: chat.composerFocusRequest(inThread: inThread)) { @MainActor in
            guard let request = chat.composerFocusRequest(inThread: inThread) else { return }
            while !Task.isCancelled, chat.composerFocusRequest(inThread: inThread) == request {
                if controller.requestFocusAction?() == true {
                    chat.consumeComposerFocus(request)
                    return
                }
                do { try await Task.sleep(for: .milliseconds(50)) } catch { return }
            }
        }
    }
}

/// Web's three bouncing typing dots (chat.css typing-bounce).
private struct TypingDots: View {
    /// A lone typist's typing status: their emoji bounce in place of the dots.
    var emojis: [String] = []
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    var body: some View {
        TimelineView(.animation(paused: reduceMotion)) { timeline in
            if emojis.isEmpty {
                HStack(spacing: 3) {
                    ForEach(0..<3, id: \.self) { index in
                        let phase = reduceMotion ? 0 : Self.bounce(timeline.date.timeIntervalSinceReferenceDate - Double(index) * 0.15)
                        Circle().frame(width: 4, height: 4).opacity(0.45 + 0.55 * phase).offset(y: -3 * phase)
                    }
                }.foregroundStyle(CaperTheme.muted).accessibilityHidden(true)
            } else {
                HStack(spacing: 2) {
                    ForEach(Array(emojis.enumerated()), id: \.offset) { index, emoji in
                        let phase = reduceMotion ? 1 : Self.bounce(timeline.date.timeIntervalSinceReferenceDate - Double(index) * 0.15)
                        EmojiArtworkView(emoji: emoji, size: 14).opacity(reduceMotion ? 1 : 0.45 + 0.55 * phase)
                            .offset(y: reduceMotion ? 0 : -3 * phase)
                    }
                }.accessibilityHidden(true)
            }
        }
    }
    /// 0→1→0 over the first 60% of a 1.2 s cycle, like the web keyframes.
    static func bounce(_ time: Double) -> Double {
        let t = (time.truncatingRemainder(dividingBy: 1.2) + 1.2).truncatingRemainder(dividingBy: 1.2) / 1.2
        guard t < 0.6 else { return 0 }
        return t < 0.3 ? t / 0.3 : (0.6 - t) / 0.3
    }
}

/// Web's Join tooltip while voice availability is unknown or off.
@MainActor private func voiceAvailabilityHelp(_ available: Bool?) -> String? {
    switch available {
    case true?: return nil
    case false?: return "Joining is not available at this time."
    case nil: return "Checking voice availability…"
    }
}

/// The draft's length under the composer from 3,000 of 4,000 characters,
/// warming as it nears the limit.
enum ComposerCounter {
    /// The theme's muted gray, then gold, orange and red along the eased
    /// warm-up, as web's counter.ts.
    private static let warm: [(at: Double, rgb: SIMD3<Double>)] = [
        (0.35, [226, 195, 107]), (0.65, [237, 163, 97]), (1, [255, 130, 124]),
    ]
    /// sRGB components (0–1) for `count`, from the muted gray's components.
    static func rgb(_ count: Int, muted: SIMD3<Double>) -> SIMD3<Double> {
        // 0 at 3,000, 1 at 3,950; squared, so it stays near gray, then hurries toward red.
        let linear = min(1, max(0, Double(count - 3000) / 950))
        let warmth = linear * linear
        var from: (at: Double, rgb: SIMD3<Double>) = (0, muted * 255)
        for to in warm {
            if warmth < to.at {
                return (from.rgb + (to.rgb - from.rgb) * ((warmth - from.at) / (to.at - from.at))) / 255
            }
            from = to
        }
        return from.rgb / 255
    }
    #if os(macOS)
    static func nsColor(_ count: Int) -> NSColor {
        let muted = CaperThemeStore.mutedColor.usingColorSpace(.sRGB) ?? .gray
        let c = rgb(count, muted: [Double(muted.redComponent), Double(muted.greenComponent), Double(muted.blueComponent)])
        return NSColor(srgbRed: c.x, green: c.y, blue: c.z, alpha: 1)
    }
    static func tone(_ count: Int) -> Color { Color(nsColor: nsColor(count)) }
    #else
    static func uiColor(_ count: Int) -> UIColor {
        var r: CGFloat = 0, g: CGFloat = 0, b: CGFloat = 0, a: CGFloat = 0
        UIColor(CaperTheme.muted).resolvedColor(with: .current).getRed(&r, green: &g, blue: &b, alpha: &a)
        let c = rgb(count, muted: [Double(r), Double(g), Double(b)])
        return UIColor(red: c.x, green: c.y, blue: c.z, alpha: 1)
    }
    static func tone(_ count: Int) -> Color { Color(uiColor: uiColor(count)) }
    #endif
}

struct PrimaryIconButton: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label.modifier(PrimaryActionFill(pressed: configuration.isPressed))
    }
}

struct ChatDateDivider: View {
    let createdAt: String

    var body: some View {
        // Reading the store redraws the divider when the reader's date format changes.
        if let label = Self.fullDateLabel(createdAt, format: CaperDateFormatStore.shared.format) {
            HStack(spacing: 10) {
                Rectangle().fill(CaperTheme.border).frame(height: 1)
                Text(label).font(CaperTheme.font(10, weight: .bold)).foregroundStyle(CaperTheme.muted)
                    .fixedSize(horizontal: true, vertical: false)
                Rectangle().fill(CaperTheme.border).frame(height: 1)
            }.padding(.horizontal, 18).padding(.vertical, 8)
        }
    }

    static func date(_ value: String) -> Date? { ChatTimestamp.date(value) }

    static func sameLocalDay(_ first: String, _ second: String, calendar: Calendar = .current) -> Bool {
        guard let firstDate = date(first), let secondDate = date(second) else { return false }
        return calendar.isDate(firstDate, inSameDayAs: secondDate)
    }

    static func fullDateLabel(_ value: String, locale: Locale = .current, timeZone: TimeZone = .current,
                              format: CaperDateFormat = CaperDates.current) -> String? {
        guard let date = date(value) else { return nil }
        return ChatTimestamp.fullDate(date, locale: locale, timeZone: timeZone, format: format)
    }

    /// The thread view's rule, the channel timeline's applied to its own rows:
    /// the ids of the rows that get a divider. The first row gets one unless it
    /// shares its local day with `previous` (the shown root above the replies),
    /// and each later row when its day differs from the row directly above it.
    static func divided(_ rows: [TimelineEntry], after previous: String? = nil, calendar: Calendar = .current) -> Set<String> {
        var above = previous
        var ids: Set<String> = []
        for row in rows {
            if above.map({ !sameLocalDay($0, row.firstCreatedAt, calendar: calendar) }) ?? true { ids.insert(row.id) }
            above = row.lastCreatedAt
        }
        return ids
    }
}

/// Shared timestamp parsers and the divider's date. Timelines parse every row
/// on each render (grouping, dividers, times), and creating
/// ISO8601DateFormatter/DateFormatter per call is expensive; `CaperDates`
/// keeps the divider's formatter per date format, locale and time zone.
enum ChatTimestamp {
    private static let lock = NSLock()

    /// Parsed timestamps: grouping, day dividers and row times each ask for
    /// the same message's date, and ISO 8601 parsing is slow enough to show
    /// in a cold launch.
    private static var parsed: [String: Date?] = [:]

    /// RFC 3339, with or without fractional seconds.
    static func date(_ value: String) -> Date? {
        lock.lock()
        if let cached = parsed[value] { lock.unlock(); return cached }
        lock.unlock()
        let date = CaperDates.parseISO8601(value)
        lock.lock(); defer { lock.unlock() }
        if parsed.count >= 4096 { parsed.removeAll(keepingCapacity: true) }
        parsed[value] = date
        return date
    }

    /// "Monday, September 28, 2026" (the locale's full date style), or
    /// "Monday, 28 September 2026" for Day/Month/Year.
    static func fullDate(_ date: Date, locale: Locale, timeZone: TimeZone, format: CaperDateFormat = CaperDates.current) -> String {
        var calendar = Calendar.current
        calendar.timeZone = timeZone
        return CaperDates.written(date, .full, format: format, locale: locale, calendar: calendar)
    }
}

/// The account's quick reactions, first in message actions. `AppModel`
/// keeps them current: its most used in the last 30 days, then defaults.
@MainActor enum MessageQuickReactions {
    static var emoji = Account.defaultQuickReactions {
        didSet { EmojiArtwork.prewarm(emoji) }
    }
}

#if os(iOS)
private struct MessageRow: View {
    let message: ChatMessage
    @Bindable var chat: ChatModel
    let currentUserID: String?
    let reactors: ReactorContext
    let mentionCards: MentionCardContext
    var inThread = false
    var inPins = false
    /// Compact, under the same person's previous row (see `MessageGrouping`):
    /// no avatar or header, presentation only.
    var grouped = false
    /// A grouped row follows: this row gives up its bottom padding.
    var continued = false
    /// Asks the containing view to confirm blocking this message's author.
    var requestBlock: ((ChatAuthor) -> Void)? = nil
    var forwardOpened: (() -> Void)? = nil
    /// Pins opt in; child links and controls keep their own interactions.
    var openMessage: (() -> Void)? = nil
    /// The row shortcut bypasses iOS's long-press message actions.
    let addReaction: () -> Void
    let showReactionPicker: () -> Void
    private var canBlockAuthor: Bool {
        requestBlock != nil && BlockedMessages.canBlock(message.author, viewerID: chat.viewerID, blocked: chat.blockedAuthorIDs)
    }
    private var edited: Bool { message.forward == nil && !message.isDeleted && (message.revision ?? 1) > 1 }
    /// A deleted message still opens its thread when it has one.
    private var hasThread: Bool { message.threadRootId != nil || (message.thread?.replyCount ?? 0) > 0 }
    /// A shown message from someone you blocked offers Unblock instead.
    private var canUnblockAuthor: Bool {
        requestBlock != nil && BlockedMessages.canUnblock(message.author, viewerID: chat.viewerID, blocked: chat.blockedAuthorIDs)
    }
    @State private var editing = false
    @State private var history = false
    @State private var confirmingDelete = false
    @State private var pressing = false
    @State private var jumpStrength: CGFloat = 0
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var pressWash: Task<Void, Never>?
    var body: some View {
        let mentionsMe = MentionAutocomplete.mentionsCurrentUser(message, currentUserID: currentUserID)
        let pills = MentionAutocomplete.pills(in: message.content.text, mentions: message.content.mentions)
        let rendered = messageText
        let row = VStack(alignment: .leading, spacing: 5) {
            if let pin = message.pin, !message.isDeleted {
                Button { mentionCards.openAuthor?(pin.author) } label: {
                    HStack(spacing: 4) {
                        CaperIcon(name: "pin", size: 12)
                        Text("Pinned by \(pin.author.id == currentUserID ? "you" : pin.author.name)")
                    }.contentShape(Rectangle())
                }
                    .buttonStyle(.plain).font(CaperTheme.font(10, weight: .medium)).foregroundStyle(CaperTheme.muted)
                    .accessibilityLabel("Open profile for \(pin.author.name)")
                    .padding(.leading, 44)
                    .highPriorityGesture(LongPressGesture(minimumDuration: 0.5).onEnded { _ in mentionCards.openAuthor?(pin.author) })
                    .accessibilityIdentifier("pinned-by-\(message.id)")
            }
            if !message.isDeleted, let reference = message.replyTo { NativeReplyContext(reference: reference, motionKey: message.clientMessageId, chat: chat) }
            // A grouped row lines its text up with the avatar column's time.
            HStack(alignment: grouped ? .firstTextBaseline : .top, spacing: 10) {
                if grouped { groupedGutter } else {
                    authorProfile("avatar") { Avatar(name: message.author.name, size: 34, avatarID: message.author.avatarId, picture: message.author.avatarPicture) }
                        .pictureMenu(message.author.avatarPicture)
                }
                VStack(alignment: .leading, spacing: 4) {
                if !grouped {
                    HStack(alignment: .firstTextBaseline, spacing: 7) {
                        authorProfile("name") { Text(message.author.name).font(CaperTheme.font(13, weight: .bold)) }
                        if message.author.isAdmin { AdminBadge() }
                        if message.author.isGuest { Text("GUEST").font(CaperTheme.font(9, weight: .bold)).foregroundStyle(CaperTheme.muted).padding(.horizontal, 5).overlay(RoundedRectangle(cornerRadius: CaperTheme.Radius.small).stroke(CaperTheme.border)) }
                        Text(timeLabel(message.createdAt, includingDate: inPins)).font(CaperTheme.font(10)).foregroundStyle(CaperTheme.muted)
                        if edited { editedMarker }
                    }
                }
                // A deleted message keeps its place, header and thread link; nothing else.
                if message.isDeleted { deletedText } else {
                    // File-only messages carry empty text; hide the empty row.
                    if !message.content.text.isEmpty || (grouped && edited) {
                    HStack(alignment: .lastTextBaseline, spacing: 7) {
                        rendered.text.font(CaperTheme.font(14)).foregroundStyle(Color(red: 222/255, green: 223/255, blue: 224/255))
                            .tint(CaperTheme.link)
                            .modifier(MessageLinkPills(enabled: rendered.hasLinks))
                            .modifier(SwipeGuardedLinks())
                            .modifier(MentionPillInteraction(pills: pills, cards: mentionCards))
                        if grouped && edited { editedMarker }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    if let attachments = message.content.attachments, !attachments.isEmpty {
                        MessageAttachmentsView(attachments: attachments, chat: chat)
                    }
                    if let gif = message.content.gif {
                        MessageGifView(gif: gif)
                    }
                    // Always built, so cards that arrive while the row is shown animate in.
                    MessageEmbedsView(embeds: message.content.embeds ?? [])
                    if MentionAutocomplete.asksFeedback(message) {
                        Text(FeedbackInbox.notified).font(CaperTheme.font(11)).foregroundStyle(CaperTheme.muted)
                            .accessibilityIdentifier("feedback-notified-\(message.id)")
                    }
                    ForwardCardView(message: message, chat: chat) {
                        guard !SwipeTapGuard.swiping else { return }
                        Task { if await chat.onOpenForward?(message) == true { forwardOpened?() } }
                    }
                    MessageLinkCardsView(message: message)
                    ReactionRow(message: message, chat: chat, reactors: reactors, showReactionPicker: addReaction)
                    if let error = chat.pinErrors[message.id] {
                        HStack(spacing: 8) {
                            Text(error)
                            Button("Retry") { if !SwipeTapGuard.swiping { Task { await chat.retryPin(messageID: message.id) } } }
                                .disabled(!chat.canInteract || chat.pendingPins.contains(message.id))
                            // As on web, the error can be put away without retrying.
                            Button("Dismiss") { if !SwipeTapGuard.swiping { chat.pinErrors[message.id] = nil } }
                        }.font(CaperTheme.font(11, weight: .medium)).foregroundStyle(CaperTheme.error)
                    }
                }
                if !inThread && hasThread {
                    Button { if !SwipeTapGuard.swiping { Task { await chat.openThread(message.threadRootId ?? message.id) } } } label: {
                        HStack(spacing: 5) {
                            if message.threadRootId == nil, let summary = message.thread {
                                ForEach(summary.participants, id: \.id) { Avatar(name: $0.name, size: 24, avatarID: $0.avatarId, picture: $0.avatarPicture) }
                                // As on web: the count in terracotta, then a quiet "View thread".
                                Text("\(summary.replyCount) \(summary.replyCount == 1 ? "reply" : "replies")")
                                    .font(CaperTheme.font(11, weight: .bold)).foregroundStyle(CaperTheme.terracottaBright)
                                    .padding(.leading, 3)
                                if chat.threadUnread(message.id) {
                                    Circle().fill(CaperTheme.pinGold).frame(width: 5, height: 5)
                                    Text("Unread").foregroundStyle(CaperTheme.pinGold)
                                }
                                Text("View thread").foregroundStyle(CaperTheme.muted).padding(.leading, 3)
                            } else {
                                CaperIcon(name: "thread", size: 14); Text("Replied to a thread · View thread")
                            }
                        }.font(CaperTheme.font(11, weight: .medium)).foregroundStyle(CaperTheme.terracottaBright)
                            .padding(.horizontal, 6)
                            .frame(maxWidth: .infinity, minHeight: 32, alignment: .leading)
                    }
                        .buttonStyle(ProfileButtonStyle())
                        .accessibilityLabel(chat.threadUnread(message.threadRootId ?? message.id) ? "View thread, unread" : "View thread")
                }
                if let error = chat.reactionErrors[message.id] {
                    HStack(spacing: 8) {
                        Text(error)
                        Button("Retry") { if !SwipeTapGuard.swiping { Task { await chat.retryReaction(messageID: message.id) } } }
                            .disabled(!chat.canInteract)
                        Button("Dismiss") { if !SwipeTapGuard.swiping { chat.reactionErrors[message.id] = nil } }
                    }.font(CaperTheme.font(11, weight: .medium)).foregroundStyle(CaperTheme.error)
                }
            }
            }
        // As on web, a run reads as one block: 2pt instead of 10 between its rows.
        }.padding(.horizontal, 18).padding(.top, grouped ? 2 : 10).padding(.bottom, continued ? 2 : 10)
            .coordinateSpace(name: "reply-row-\(message.id)")
            .background(CaperTheme.text.opacity(pressing ? 0.08 : 0))
            .background(rowBackground(mentionsMe: mentionsMe).opacity(1 - jumpStrength))
            .background(CaperTheme.terracotta.opacity(0.12 * jumpStrength))
            .overlay(alignment: .leading) {
                if showsAccentBar(mentionsMe: mentionsMe) || jumpStrength > 0 {
                    Rectangle().fill((!threadOpen && jumpStrength == 0 && message.pin != nil) ? CaperTheme.pinGold : CaperTheme.terracotta).frame(width: 3)
                        .opacity(showsAccentBar(mentionsMe: mentionsMe) ? 1 : jumpStrength).accessibilityHidden(true)
                }
            }
            .task(id: jumpTarget ? chat.focusedAt : nil) { await fadeJump() }
            // An identifier on a plain container is copied onto every child,
            // replacing their own (add-reaction-…, reaction chips). Make the
            // row a containing element so children keep their identifiers.
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("message-row-\(message.id)")
            .sheet(isPresented: $editing) { MessageEditorView(chat: chat, message: message) { editing = false } }
            .sheet(isPresented: $history) { MessageHistoryView(chat: chat, message: message) { history = false } }
            .alert(MessageDeletion.confirmTitle, isPresented: $confirmingDelete) {
                Button("Delete", role: .destructive) { Task { await chat.deleteMessage(message) } }
                Button("Cancel", role: .cancel) {}
            } message: {
                Text(MessageDeletion.confirmMessage)
            }
        row.contentShape(Rectangle())
            .onLongPressGesture(perform: showReactionPicker, onPressingChanged: { down in
                // The wash waits 0.15s, so a finger that starts a scroll never shows it.
                pressWash?.cancel()
                pressing = false
                guard down else { return }
                pressWash = Task { @MainActor in
                    try? await Task.sleep(for: .milliseconds(150))
                    if !Task.isCancelled { pressing = true }
                }
            })
            .gesture(TapGesture().onEnded { if !SwipeTapGuard.swiping { openMessage?() } }, including: openMessage == nil ? .subviews : .all)
            .onDisappear { pressWash?.cancel(); pressing = false }
            .accessibilityAction(named: Text("Message actions")) { showReactionPicker() }
    }
    @ViewBuilder private func authorProfile<Content: View>(_ control: String, @ViewBuilder _ content: () -> Content) -> some View {
        if !message.author.isGuest, let openAuthor = mentionCards.openAuthor {
            Button { openAuthor(message.author) } label: { content() }
                .buttonStyle(ProfileButtonStyle())
                .accessibilityLabel("Open profile for \(message.author.name)")
        } else { content() }
    }
    /// The jump target (a link or search result) and the open thread's root
    /// are selections: terracotta, like web. Other people's pins are faded gold.
    private var jumpTarget: Bool { !inPins && chat.focusedMessageID == message.id }
    /// Holds a second, then fades over four (`JumpHighlight`); a row built
    /// mid-fade picks it up where the clock says it is.
    private func fadeJump() async {
        let start = chat.focusedAt
        jumpStrength = jumpTarget ? JumpHighlight.strength(since: start, reduceMotion: reduceMotion) : 0
        guard jumpStrength > 0 else { return }
        let elapsed = Date().timeIntervalSince(start)
        if elapsed < 1 || reduceMotion {
            do { try await Task.sleep(for: .seconds((reduceMotion ? JumpHighlight.duration : 1) - elapsed)) } catch { return }
        }
        withAnimation(reduceMotion ? nil : .timingCurve(0.33, 0.67, 0.67, 1, duration: JumpHighlight.duration - max(1, Date().timeIntervalSince(start)))) {
            jumpStrength = 0
        }
    }
    private var threadOpen: Bool { !inPins && !inThread && chat.threadRootID == message.id }
    private var repliesToMe: Bool {
        !message.isDeleted && message.author.id != currentUserID
            && message.replyTo?.author.id == currentUserID
    }
    /// Web's inset 3px terracotta bar on selected rows and mentions of you.
    private func showsAccentBar(mentionsMe: Bool) -> Bool { threadOpen || message.pin != nil || mentionsMe || repliesToMe }
    private func rowBackground(mentionsMe: Bool) -> Color {
        // Pins paints the whole card, including its navigation footer.
        if inPins { return .clear }
        if threadOpen { return CaperTheme.terracotta.opacity(0.12) }
        if message.pin != nil {
            return CaperTheme.pinGold.opacity(0.11)
        }
        if repliesToMe { return CaperTheme.terracotta.opacity(0.12) }
        if mentionsMe { return CaperTheme.terracotta.opacity(0.08) }
        if message.replyTo != nil && !message.isDeleted { return CaperTheme.text.opacity(0.03) }
        return .clear
    }
    /// The deleted message's body, in the muted text colour.
    private var deletedText: some View {
        Text(MessageDeletion.placeholder).font(CaperTheme.font(14)).foregroundStyle(CaperTheme.muted)
            .frame(maxWidth: .infinity, alignment: .leading)
            .accessibilityIdentifier("message-deleted-\(message.id)")
    }
    /// Resolved `@mention` tokens render as pills: #F3F4F5 medium text on 24%
    /// terracotta. SwiftUI `Text` styles an inline run's background but cannot
    /// pad or round it, so the pill is a square-cornered span tight to its
    /// glyphs (spec: 2pt padding, 4pt corners). Unresolved names stay plain.
    /// Links are found after mentions, in the text between pills only.
    private var messageText: (text: FormattedMessageText, hasLinks: Bool) {
        let content = message.content
        return (FormattedMessageText(source: content.text, mentions: content.mentions),
                MessageLinks.segments(in: content.text).contains { $0.href != nil })
    }
    /// "(edited)": opens the edit history, in the header or, on a grouped row, after the text.
    private var editedMarker: some View {
        let marker = Button("(edited)") { if !SwipeTapGuard.swiping { history = true } }.buttonStyle(.plain).font(CaperTheme.font(10)).foregroundStyle(CaperTheme.muted)
        return marker.modifier(ControlHover()).accessibilityLabel("Message history, version \(message.revision ?? 1)")
    }
    /// A grouped row's empty avatar column. With a pointer (macOS) it shows
    /// the short time ("8:28") while the row is hovered or one of its controls
    /// has keyboard focus; on touch it stays empty. VoiceOver always gets the
    /// author and time from it, as from the header it replaces.
    private var groupedGutter: some View {
        let visible = false
        let time = ChatDateDivider.date(message.createdAt)
            .map { CaperDates.compactTime($0, format: CaperDateFormatStore.shared.timeFormat) } ?? ""
        // A clear colour, not opacity or `hidden()`, so VoiceOver keeps the element.
        return Text(time).font(CaperTheme.font(10)).monospacedDigit().lineLimit(1).fixedSize()
            .foregroundStyle(visible ? CaperTheme.muted : Color.clear)
            .frame(width: 34, alignment: .trailing)
            .accessibilityLabel("\(message.author.name), \(timeLabel(message.createdAt))")
    }
    /// Reading the store redraws the row when the reader's date or time format changes.
    private func timeLabel(_ value: String, includingDate: Bool = false) -> String {
        let store = CaperDateFormatStore.shared
        return NativePresentation.time(value, includingDate: includingDate, format: store.format, timeFormat: store.timeFormat)
    }
}
#endif

/// Native menu actions use the HTTP(S) destination, including https for bare www links.
#if os(iOS)
private struct MessageLinkMenuItems: View {
    let text: String
    @Environment(\.openURL) private var openURL

    var body: some View {
        let links = MessageLinks.segments(in: text).filter { $0.href != nil }
        ForEach(Array(links.enumerated()), id: \.offset) { _, link in
            if let href = link.href, let url = URL(string: href) {
                if links.count == 1 {
                    actions(link, url: url)
                } else {
                    Menu(link.text) { actions(link, url: url) }
                }
            }
        }
    }

    @ViewBuilder private func actions(_ link: LinkSegment, url: URL) -> some View {
        Button("Open link") { openURL(url) }
        // "Copy link" copies the message's own link; this is a link in its text.
        Button("Copy link address") {
            UIPasteboard.general.string = link.href ?? link.text
        }
    }
}
#endif

/// Only sent linked-text hosts opt in; composers and mention-only text stay native.
struct MessageLinkPills: ViewModifier {
    var enabled = true
    @State private var pointer: CGPoint?

    @ViewBuilder func body(content: Content) -> some View {
        if enabled {
            if #available(iOS 18.0, macOS 15.0, *) {
                content.textRenderer(MessageLinkRenderer(pointer: pointer))
                    .onContinuousHover { phase in
                        switch phase {
                        case .active(let location): pointer = location
                        case .ended: pointer = nil
                        }
                    }
            } else {
                content
            }
        } else {
            content
        }
    }
}

@available(iOS 18.0, macOS 15.0, *)
private struct MessageLinkAttribute: TextAttribute {
    // An occurrence, not a destination: repeated links remain separate pills.
    let id: UUID
}

@available(iOS 18.0, macOS 15.0, *)
private struct MessageLinkRenderer: TextRenderer {
    var pointer: CGPoint?

    func draw(layout: Text.Layout, in context: inout GraphicsContext) {
        var hovered: UUID?
        if let pointer {
            for line in layout {
                for run in line where run.typographicBounds.rect.insetBy(dx: -2, dy: -1).contains(pointer) {
                    if let attribute = run[MessageLinkAttribute.self] { hovered = attribute.id }
                }
            }
        }
        // Union adjacent URL/symbol/font runs per line, never across a wrap.
        // Paint every background before any glyphs so padding cannot cover text.
        for line in layout {
            var pending: (id: UUID, rect: CGRect)?
            func paint(_ pill: (id: UUID, rect: CGRect)) {
                let hot = pill.id == hovered
                let path = RoundedRectangle(cornerRadius: CaperTheme.Radius.small)
                    .path(in: pill.rect.insetBy(dx: -2, dy: -1))
                var glow = context
                glow.addFilter(.blur(radius: 2))
                glow.fill(path, with: .color(CaperTheme.link.opacity(hot ? 0.14 : 0.08)))
                context.fill(path, with: .color(CaperTheme.link.opacity(hot ? 0.18 : 0.10)))
            }
            for run in line {
                if let attribute = run[MessageLinkAttribute.self] {
                    if let previous = pending, previous.id == attribute.id {
                        pending = (previous.id, previous.rect.union(run.typographicBounds.rect))
                    } else {
                        if let previous = pending { paint(previous) }
                        pending = (attribute.id, run.typographicBounds.rect)
                    }
                } else {
                    if let previous = pending { paint(previous) }
                    pending = nil
                }
            }
            if let previous = pending { paint(previous) }
        }
        for line in layout {
            for run in line { context.draw(run) }
        }
    }
}

extension MessageLinks {
    /// Inline linked text, with a decorative SF Symbol on iOS. macOS native
    /// selection copies inline images as U+FFFC, so its text contains only the
    /// source characters. Links and wrapping survive in forwarded originals too.
    /// Hosts set `.tint` to the same colour:
    /// SwiftUI may draw link runs in the tint rather than their own colour.
    static func renderedText(_ text: String) -> Text? {
        let runs = segments(in: text)
        guard runs.contains(where: { $0.href != nil }) else { return nil }
        var rendered = Text("")
        for run in runs {
            var part = AttributedString(run.text)
            // iOS 17/macOS 14 URL parsing percent-encodes what a URL can't hold, e.g. a non-ASCII path.
            if let href = run.href, let url = URL(string: href) {
                part.link = url
                part.foregroundColor = CaperTheme.link
                #if os(iOS)
                let icon = Text(Image(systemName: "link"))
                    .font(.system(size: 10))
                    .kerning(3)
                    .foregroundColor(CaperTheme.link)
                    .accessibilityLabel(Text(""))
                #endif
                if #available(iOS 18.0, macOS 15.0, *) {
                    let attribute = MessageLinkAttribute(id: UUID())
                    #if os(macOS)
                    rendered = rendered + Text(part).underline(false).customAttribute(attribute)
                    #else
                    rendered = rendered + icon.customAttribute(attribute)
                        + Text(part).underline(false).customAttribute(attribute)
                    #endif
                } else {
                    // iOS 17/macOS 14: native attributed backgrounds preserve
                    // wrapping/actions, but have square corners, no padding or
                    // glow. The iOS image attachment sits outside the background.
                    part.backgroundColor = CaperTheme.link.opacity(0.10)
                    #if os(macOS)
                    rendered = rendered + Text(part).underline(false)
                    #else
                    rendered = rendered + icon + Text(part).underline(false)
                    #endif
                }
            } else {
                rendered = rendered + Text(part)
            }
        }
        return rendered
    }
}

/// How a message's person pills reach the mention card.
private struct MentionCardContext {
    let pointer: MentionPointer
    /// "Open profile for <display name or @username>".
    let name: (MentionPill) -> String
    let open: (MentionPill) -> Void
    var openAuthor: ((ChatAuthor) -> Void)? = nil
}

/// The pointer over message text, in the timeline's space, read only when a
/// pill opens. A plain reference box, so hover tracking never re-renders rows.
private final class MentionPointer {
    var location: CGPoint?
}

private struct MentionCardTarget: Identifiable {
    enum Reference {
        case mention(MentionPill)
        case author(ChatAuthor)
    }
    let id = UUID()
    let reference: Reference
    /// macOS: the click point; nil (keyboard or VoiceOver) centres the popover.
    let anchor: CGRect?

    /// The click point becomes a pill-high rect, so the popover sits below the pill.
    init(pill: MentionPill, pointer: CGPoint?) {
        self.init(reference: .mention(pill), pointer: pointer)
    }

    init(author: ChatAuthor, pointer: CGPoint?) {
        self.init(reference: .author(author), pointer: pointer)
    }

    private init(reference: Reference, pointer: CGPoint?) {
        self.reference = reference
        anchor = pointer.map { CGRect(x: $0.x - 1, y: $0.y - 9, width: 2, height: 18) }
    }
}

private extension AppModel {
    /// The mention card's data, from what this client has already loaded.
    func mentionPerson(_ pill: MentionPill, viewerID: String?) -> MentionCardPerson {
        MentionCard.resolve(pill, members: detail?.members ?? [], people: people,
                            peers: directMessages.flatMap(\.people), account: account, viewerID: viewerID)
    }

    func mentionPerson(_ target: MentionCardTarget, viewerID: String?) -> MentionCardPerson {
        switch target.reference {
        case .mention(let pill): mentionPerson(pill, viewerID: viewerID)
        case .author(let author): MentionCard.resolve(author, members: detail?.members ?? [], people: people,
            peers: directMessages.flatMap(\.people), account: account, viewerID: viewerID)
        }
    }
}

/// Presents the mention card: a popover at the clicked pill on macOS, a sheet
/// on iPhone. Attach it to the scroll view that names `MentionCard.timelineSpace`,
/// so the pointer and the anchor share coordinates (the channel and the thread
/// panel each host their own).
#if os(iOS)
private struct MentionCardHost: ViewModifier {
    @Binding var target: MentionCardTarget?
    let model: AppModel
    let viewerID: String?
    /// Block closes the card first, as on web, so the confirmation belongs to the host.
    @State private var blockTarget: BlockTarget?
    @State private var profileDismissAction: ProfileDismissAction?

    @ViewBuilder func body(content: Content) -> some View {
        content.sheet(item: protectedTarget) { target in
            MentionCardView(model: model, person: model.mentionPerson(target, viewerID: viewerID),
                            requestBlock: { blockTarget = $0 }) { self.target = nil }
                .onPreferenceChange(ProfileDismissPreference.self) { profileDismissAction = $0 }
        }
        .modifier(BlockConfirmation(target: $blockTarget) { await model.chat.block($0) })
    }

    private var protectedTarget: Binding<MentionCardTarget?> {
        Binding(get: { target }, set: { next in
            if next == nil, let profileDismissAction { profileDismissAction.action(); return }
            if let target {
                let person = model.mentionPerson(target, viewerID: viewerID)
                let draft = model.profileMessageDraft(personID: person.id)
                if draft.preventsImplicitDismissal { return }
            }
            target = next
        })
    }

}
#endif

#if os(iOS)
/// Observe only the sheet's backdrop, keeping native detents, dragging and keyboard handling.
struct ProfileSheetOutsideTap: UIViewControllerRepresentable {
    let close: () -> Void

    func makeUIViewController(context: Context) -> Controller { Controller() }
    func updateUIViewController(_ controller: Controller, context: Context) { controller.close = close }
    static func dismantleUIViewController(_ controller: Controller, coordinator: ()) { controller.removeTap() }

    final class Controller: UIViewController, UIGestureRecognizerDelegate {
        var close: (() -> Void)?
        private weak var presentation: UIPresentationController?
        private var tap: UITapGestureRecognizer?

        override func loadView() {
            view = UIView()
            view.isUserInteractionEnabled = false
        }

        override func viewDidAppear(_ animated: Bool) {
            super.viewDidAppear(animated)
            var ancestor = parent
            while let controller = ancestor {
                if let presentation = controller.presentationController, let container = presentation.containerView {
                    removeTap()
                    self.presentation = presentation
                    let tap = UITapGestureRecognizer(target: self, action: #selector(outsideTap))
                    tap.delegate = self
                    tap.cancelsTouchesInView = false
                    container.addGestureRecognizer(tap)
                    self.tap = tap
                    break
                }
                ancestor = controller.parent
            }
        }

        func removeTap() {
            if let tap { tap.view?.removeGestureRecognizer(tap) }
            tap = nil
        }

        func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
            guard let presentation, let container = presentation.containerView, let sheet = presentation.presentedView,
                  presentation.presentedViewController.presentedViewController == nil else { return false }
            return !sheet.convert(sheet.bounds, to: container).contains(touch.location(in: container))
        }

        func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer,
                               shouldRecognizeSimultaneouslyWith otherGestureRecognizer: UIGestureRecognizer) -> Bool { true }

        @objc private func outsideTap() { close?() }
    }
}
#endif

/// Routes pill links (`caper-mention:`) to the mention card instead of the
/// system; web links (`http(s)`) open in the system browser. A tap on a link
/// is handled by the Text itself; the row's message actions still need a
/// long press. The message host enables macOS selection independently of
/// its links, so linked text and the surrounding words remain selectable.
/// VoiceOver gets one "Open profile for …" action per person.
#if os(iOS)
private struct MentionPillInteraction: ViewModifier {
    let pills: [MentionPill]
    let cards: MentionCardContext
    @Environment(\.openURL) private var openURL

    @ViewBuilder func body(content: Content) -> some View {
        if pills.isEmpty {
            content
        } else {
            let openURL = self.openURL
            content
                .environment(\.openURL, OpenURLAction { url in
                    // A swipe that starts on a pill or link lifts on it too.
                    if SwipeTapGuard.swiping { return .handled }
                    // Web and message links open as the surrounding views do.
                    guard url.scheme == MentionCard.scheme else { openURL(url); return .handled }
                    if let id = MentionCard.userID(from: url), let pill = pills.first(where: { $0.id == id }) { cards.open(pill) }
                    return .handled
                })
                .accessibilityActions {
                    ForEach(pills) { pill in
                        Button("Open profile for " + cards.name(pill)) { cards.open(pill) }
                    }
                }
        }
    }
}
#endif

/// Profile composition has its own per-person draft; only Send opens a DM.
#if os(iOS)
struct MentionCardView: View {
    @Bindable var model: AppModel
    @Bindable var draft: ProfileMessageDraft
    let person: MentionCardPerson
    private let activity: ActivityItem?
    private let nativeComposerOnly: Bool
    /// Shows the host's block confirmation once the card has closed.
    let requestBlock: (BlockTarget) -> Void
    let close: () -> Void
    @StateObject private var autocomplete = ComposerAutocompleteController()
    @State private var showingEmojiPicker = false
    @State private var insertEmoji: ((String) -> Void)?
    @State private var showingGifPicker = false
    @State private var showingFiles = false
    @State private var showingPhotos = false
    /// The attach drawer (iPhone and iPad).
    @State private var showingDrawer = false
    @State private var photoItems: [PhotosPickerItem] = []
    @State private var photoLoading: Task<Void, Never>?
    @State private var uploadsAvailable = false
    @State private var previewFile: URL?
    @State private var pending: String?
    @State private var error: String?
    @State private var status: String?
    @State private var choosingSpace = false
    /// Space ID -> "Invited" or "Member", so a sent or redundant invitation can't be retried.
    @State private var invited: [String: String] = [:]
    @State private var blockRequested = false
    @State private var editingProfile = false
    @State private var pictureViewer: MediaViewerRequest?
    @State private var copyingPicture = false
    @State private var pictureCopyError = false
    @Environment(\.openURL) private var openURL
    /// A staged file open in the attachment editor (viewing, or on a tool).
    @State private var editingFile: AttachmentEditRequest?
    private var blocked: Bool { model.blockedIDs.contains(person.id) }
    private var ownedSpaces: [Space] {
        // Don't offer the open space to someone who is already in it.
        let open: String? = model.detail.flatMap { detail in detail.members.contains(where: { $0.id == person.id }) ? detail.space.id : nil }
        // Spaces you may invite people to (Create invites).
        return model.spaces.filter { model.can(Permission.createInvites, in: $0) && $0.demo != true && $0.id != open }
    }
    private static let redundantInvitation = ["user already in space": "Member", "user already invited": "Invited"]

    init(model: AppModel, person: MentionCardPerson, requestBlock: @escaping (BlockTarget) -> Void, close: @escaping () -> Void,
         nativeComposerOnly: Bool = false) {
        self.model = model
        self.draft = model.profileMessageDraft(person: person)
        self.person = person
        self.activity = nil
        self.nativeComposerOnly = nativeComposerOnly
        self.requestBlock = requestBlock
        self.close = close
    }

    init(model: AppModel, activity: ActivityItem) {
        self.model = model
        self.draft = model.activityDraft(activity)
        self.activity = activity
        self.nativeComposerOnly = true
        self.person = MentionCardPerson(id: activity.actorId, username: activity.actorName,
                                       displayName: nil, avatarId: activity.avatarId, isSelf: false)
        self.requestBlock = { _ in }
        self.close = {}
    }

    var body: some View {
        if editingProfile {
            // Replace the card inside its presentation, so opening the editor
            // does not race the profile sheet's dismissal on iPhone.
            ProfileSheet(model: model, close: close)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
                .presentationDetents([.large])
                .presentationDragIndicator(.visible)
                .presentationBackground(CaperTheme.surface)
        } else {
            profileCard
                .sheet(item: $pictureViewer) { shown in
                    MediaViewer(request: shown) { pictureViewer = nil }
                        .presentationDetents([.large])
                        .presentationBackground(.black).preferredColorScheme(.dark)
                }
        }
    }

    private func openPicture(_ picture: CaperPicture) {
        // avatarUrl is already the signed original. Do not derive a thumbnail
        // URL or mark GIFs as looping videos; the viewer decodes their frames
        // and honors Reduce Motion itself.
        let type = UTType(filenameExtension: picture.url.pathExtension)
        let item = ChatAttachment(id: picture.asset, kind: .image,
            contentType: type?.preferredMIMEType ?? "image/*",
            name: "\(person.title)’s profile picture", size: 0, url: picture.url.absoluteString)
        pictureViewer = MediaViewerRequest(items: [item], start: 0, chat: nil, hideSpoiler: { _ in })
    }

    @ViewBuilder private var profilePicture: some View {
        let avatar = Avatar(name: person.avatarName, size: 48, avatarID: person.avatarId, picture: person.picture)
        if let picture = person.picture {
            Button { openPicture(picture) } label: { avatar }
                .buttonStyle(.plain)
                .accessibilityLabel("Open \(person.title)’s profile picture")
                .accessibilityIdentifier("mention-card-picture")
                .contextMenu {
                    Button("Open full-size picture") { openPicture(picture) }
                    Button("Copy image") {
                        copyingPicture = true
                        Task {
                            do {
                                let copied = try await copyMediaImage(picture.url)
                                pictureCopyError = !copied
                            }
                            catch { pictureCopyError = true }
                            copyingPicture = false
                        }
                    }.disabled(copyingPicture)
                    Button("Copy image link") { UIPasteboard.general.url = picture.url }
                    Button("Open in browser") { openURL(picture.url) }
                }
                .alert("Couldn’t copy image. Try opening it and saving it instead.", isPresented: $pictureCopyError) {
                    Button("OK", role: .cancel) {}
                }
        } else {
            avatar.accessibilityHidden(true)
        }
    }

    /// The editor: viewing a staged file, or on a tool.
    @ViewBuilder private var presentedFile: some View {
        if let editingFile {
            AttachmentEditor(request: editingFile) { withoutPresentationAnimation { self.editingFile = nil } }
                .id(editingFile.id)
        }
    }

    private var profileContents: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 12) {
                // Identity, then Open conversation and Close at the end, as on web.
                HStack(alignment: .center, spacing: 12) {
                    profilePicture
                    VStack(alignment: .leading, spacing: 2) {
                        Text(person.title).font(CaperTheme.font(15, weight: .semibold)).foregroundStyle(CaperTheme.text).lineLimit(1)
                            .accessibilityIdentifier("mention-card-title")
                        if let subtitle = person.subtitle {
                            Text(subtitle).font(CaperTheme.font(13)).foregroundStyle(CaperTheme.muted).lineLimit(1)
                                .accessibilityIdentifier("mention-card-username")
                        }
                    }
                    Spacer(minLength: 0)
                    HStack(spacing: 2) {
                        if !person.isSelf && (blocked || person.canBlock || (person.username != nil && !ownedSpaces.isEmpty)) {
                            Menu {
                                if !blocked, person.username != nil, !ownedSpaces.isEmpty {
                                    Button("Invite to space") { choosingSpace.toggle() }
                                        .accessibilityIdentifier("mention-card-invite")
                                }
                                if blocked || person.canBlock {
                                    Button(blocked ? "Unblock" : "Block") {
                                        if blocked { Task { await unblock() } }
                                        else { blockRequested = true; close() }
                                    }.accessibilityIdentifier("mention-card-block")
                                }
                            } label: {
                                // The label must stay an accessibility element: with only
                                // CaperIcon's hidden image, the menu leaves the tree entirely.
                                CaperIcon(name: "ellipsis", size: 16)
                                    .foregroundStyle(CaperTheme.muted)
                                    .frame(width: 32, height: 32).contentShape(Rectangle())
                                    .accessibilityElement(children: .ignore)
                                    .accessibilityLabel("More profile actions")
                            }
                            .menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden)
                            .fixedSize()
                            .disabled(pending != nil || draft.sending || draft.presentingDialog)
                            .accessibilityLabel("More profile actions")
                            .accessibilityIdentifier("mention-card-more")
                        }
                        if canMessage {
                            CardIconButton(icon: "message-circle", label: pending == "message" ? "Opening…" : "Open conversation") {
                                Task { await openConversation() }
                            }
                            .disabled(pending != nil || draft.sending || draft.presentingDialog)
                            .accessibilityIdentifier("mention-card-message")
                        }
                        CardIconButton(icon: "x", label: "Close profile") { close() }
                            .disabled(draft.sending || draft.presentingDialog)
                            .accessibilityIdentifier("mention-card-close")
                    }
                }
                if person.isSelf {
                    HStack(spacing: 12) {
                        Text("You").font(CaperTheme.font(13)).foregroundStyle(CaperTheme.muted)
                            .accessibilityIdentifier("mention-card-you")
                        Spacer(minLength: 0)
                        if model.account?.id == person.id {
                            Button("Edit profile") { editingProfile = true }
                                .buttonStyle(CaperSecondaryButton(minHeight: 30))
                                .accessibilityIdentifier("mention-card-edit-profile")
                        }
                    }
                } else {
                    if choosingSpace, !blocked, person.username != nil {
                        VStack(spacing: 6) {
                            ForEach(ownedSpaces) { space in
                                Button(pending == space.id ? "Sending…" : space.name + (invited[space.id].map { " · \($0)" } ?? "")) {
                                    Task { await invite(space) }
                                }.buttonStyle(CaperSecondaryButton(minHeight: 42))
                                    .disabled(pending != nil || draft.sending || invited[space.id] != nil)
                            }
                        }.accessibilityLabel("Spaces you own")
                    }
                    if let status {
                        Text(status).font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted)
                            .fixedSize(horizontal: false, vertical: true)
                            .accessibilityIdentifier("mention-card-status")
                    }
                    if let error {
                        Text(error).font(CaperTheme.font(12)).foregroundStyle(CaperTheme.error)
                            .fixedSize(horizontal: false, vertical: true)
                            .accessibilityIdentifier("mention-card-error")
                    }
                    if canMessage {
                        // The composer sits below a full-width divider, as on web.
                        Rectangle().fill(CaperTheme.border).frame(height: 1).padding(.horizontal, -16)
                        composer
                    }
                }
            }.padding(16)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .presentationDetents(person.isSelf ? [.height(196)] : [.medium, .large])
        .presentationDragIndicator(.visible)
        .presentationBackground(CaperTheme.surface)
        .background(ProfileSheetOutsideTap {
            if pending == nil && !draft.preventsImplicitDismissal { close() }
        })
    }

    private var profileCard: some View {
        Group {
            if nativeComposerOnly { composer }
            else { profileContents }
        }
        .interactiveDismissDisabled(draft.preventsImplicitDismissal)
        .photosPicker(isPresented: $showingPhotos, selection: $photoItems,
                      maxSelectionCount: max(1, AttachmentPolicy.maxAttachments - draft.files.count),
                      matching: .any(of: [.images, .videos]), preferredItemEncoding: .current)
        .onChange(of: photoItems) { _, items in
            guard !items.isEmpty else { return }
            photoItems = []
            photoLoading = Task { @MainActor in
                defer { photoLoading = nil; updateDialogState() }
                var files: [LocalAttachmentFile] = []
                // Until the draft owns them, cancellation must remove staged copies.
                defer { files.forEach { AttachmentStaging.remove($0.url) } }
                for item in items {
                    guard !Task.isCancelled, !draft.discarded else { return }
                    if let picked = try? await item.loadTransferable(type: PickedAttachmentMedia.self) {
                        files.append(picked.file)
                    }
                }
                guard !Task.isCancelled, draft.editable else { return }
                let failed = files.count < items.count
                draft.add(files)
                files = []
                if failed { draft.error = "Some items couldn’t be added." }
            }
            updateDialogState()
        }
        .fileImporter(isPresented: $showingFiles, allowedContentTypes: [.item], allowsMultipleSelection: true) { result in
            defer { draft.presentingDialog = false }
            switch result {
            case .success(let urls):
                var files: [LocalAttachmentFile] = []
                for url in urls.prefix(AttachmentPolicy.maxAttachments) {
                    do { files.append(try AttachmentStaging.stage(copying: url)) }
                    catch { draft.error = "Some files couldn’t be added." }
                }
                let failed = files.count < min(urls.count, AttachmentPolicy.maxAttachments)
                draft.add(files)
                if failed { draft.error = "Some files couldn’t be added." }
            case .failure(let error):
                if (error as NSError).code != NSUserCancelledError { draft.error = "Files couldn’t be added. Try again." }
            }
        }
        .quickLookPreview($previewFile)
        .sheet(isPresented: $showingEmojiPicker, onDismiss: finishEmojiPicker) { emojiPicker }
        .fullScreenCover(isPresented: Binding(get: { editingFile != nil }, set: { if !$0 { editingFile = nil } })) {
            presentedFile
                .presentationBackground(.clear)
                .preferredColorScheme(CaperTheme.colorScheme)
        }
        .onChange(of: showingFiles) { _, _ in updateDialogState() }
        .onChange(of: showingPhotos) { _, _ in updateDialogState() }
        .onChange(of: showingEmojiPicker) { _, _ in updateDialogState() }
        .onChange(of: previewFile) { _, _ in updateDialogState() }
        .onChange(of: editingFile?.id) { _, _ in updateDialogState() }
        .onChange(of: draft.editable) { _, editable in if !editable { autocomplete.update(nil) } }
        .onDisappear {
            photoLoading?.cancel()
            draft.presentingDialog = false
            if blockRequested {
                requestBlock(BlockTarget(id: person.id, username: person.username, displayName: person.title, avatarId: person.avatarId,
                                         avatarAsset: person.picture?.asset, avatarUrl: person.picture?.url.absoluteString, admin: person.admin, team: person.team))
            }
        }
        // Contain, so this identifier does not replace each child's own.
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(nativeComposerOnly ? "mention-card-composer-leaf" : "mention-card")
    }

    private var canMessage: Bool {
        if let activity { return model.canReplyToActivity(activity) }
        let inDirect = model.visit == nil && model.selectedDirectMessage?.group == nil && model.selectedDirectMessage?.peer?.id == person.id
        return !person.isSelf && !blocked && person.username != nil && !inDirect
    }
    private var composerPlaceholder: String { activity?.replyLabel ?? "Message @\(person.username ?? person.title)" }

    /// The channel composer's shell: Attach, the field, Emoji and Send in one
    /// box, with staged files (image thumbnails included) above it.
    private var composer: some View {
        VStack(alignment: .leading, spacing: 8) {
            if activity == nil && model.directMessages.contains(where: { $0.peer?.id == person.id && $0.status == .incoming }) {
                Text("Open the conversation and accept this message request before replying.")
                    .font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted)
            }
            if !draft.files.isEmpty {
                let failed = draft.files.filter { $0.uploadError != nil }.count
                if failed > 0 {
                    Text(failed == 1 ? "1 file failed to upload. Send will retry it, or you can remove it." : "\(failed) files failed to upload. Send will retry them, or you can remove them.")
                        .font(CaperTheme.font(12)).foregroundStyle(CaperTheme.terracottaBright)
                        .padding(8).frame(maxWidth: .infinity, alignment: .leading)
                        .background(CaperTheme.terracotta.opacity(0.12), in: RoundedRectangle(cornerRadius: CaperTheme.Radius.control))
                }
                ForEach(draft.files.filter { $0.uploadError == AttachmentMetadata.refusalMessage }) { file in
                    Text("\(file.spoiler ? "Spoiler attachment" : file.local.name): \(AttachmentMetadata.refusalMessage)")
                        .font(CaperTheme.font(12)).foregroundStyle(CaperTheme.error)
                        .fixedSize(horizontal: false, vertical: true)
                        .accessibilityIdentifier("attachment-metadata-refusal")
                }
                ForEach(draft.files.filter { $0.voiceDurationMs != nil }) { file in stagedChip(file).modifier(Entrance.chip) }
                StagedFileLayout() {
                    ForEach(draft.files.filter { $0.voiceDurationMs == nil }) { file in stagedChip(file) }
                }.accessibilityLabel("Files to send")
            }
            ComposerSuggestionsView(controller: autocomplete).disabled(!draft.editable || pending != nil)
            VoiceComposerNotice(owner: voiceTarget.owner, identifier: voiceTarget.identifier)
            HStack(alignment: .bottom, spacing: 0) {
                HStack(alignment: .bottom, spacing: 0) {
                Group {
                Button { withoutPresentationAnimation { showingDrawer = true }; updateDialogState() } label: {
                    CaperIcon(name: "plus", size: 18).foregroundStyle(showingDrawer ? CaperTheme.text : CaperTheme.muted)
                        .frame(width: 40, height: 42).contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .fixedSize()
                .disabled(!uploadsAvailable || !draft.editable || pending != nil || draft.presentingDialog)
                .fullScreenCover(isPresented: $showingDrawer, onDismiss: updateDialogState) { AttachDrawer(draft: drawerDraft) }
                // Prepare the gallery while the composer is up, so the drawer opens filled.
                .task { AttachGalleryCache.warm() }
                }
                .opacity(uploadsAvailable ? 1 : 0.4)
                .help(uploadsAvailable ? "Attach files" : "File uploads are unavailable")
                .accessibilityLabel("Attach files")
                .accessibilityIdentifier("mention-card-files")
                ZStack(alignment: .topLeading) {
                    if draft.text.isEmpty {
                        Text(composerPlaceholder).font(CaperTheme.font(14)).foregroundStyle(CaperTheme.muted)
                            .lineLimit(1).padding(.leading, 5).padding(.top, 12).allowsHitTesting(false).accessibilityHidden(true)
                    }
                    NativeMessageComposer(text: Binding(get: { draft.text }, set: { if draft.editable { draft.text = $0 } }),
                                          placeholder: composerPlaceholder, controller: autocomplete, mentions: .empty,
                                          submit: { send() }, editable: draft.editable && pending == nil,
                                          accessibilityID: "mention-card-composer", pasteAttachments: uploadsAvailable ? pasteAttachments : nil,
                                          highlightSource: MentionSource(members: person.username.map { [.member(id: person.id, username: $0, displayName: person.title)] } ?? [], specials: false))
                }
                .frame(minHeight: 42, maxHeight: 140).fixedSize(horizontal: false, vertical: true)
                ComposerEmojiButton(controller: autocomplete, enabled: draft.editable && pending == nil,
                                    configuration: model.chat.klipy, presenting: { showingGifPicker = $0; updateDialogState() },
                                    send: { gif, query in
                    sendGif(gif, query: query)
                })
                }
                // The held microphone stays put while the bar covers the field.
                .modifier(VoiceComposerCover(target: voiceTarget))
                VoiceRecordButton(target: voiceTarget)
                Button { send() } label: {
                    CaperIcon(name: "send", size: 15)
                        .frame(width: 32, height: 32).contentShape(Rectangle())
                }
                .buttonStyle(PrimaryIconButton())
                .disabled(!draft.canSend || pending != nil || draft.presentingDialog)
                .padding(.trailing, 5).padding(.bottom, 5)
                .help(draft.pending == nil ? "Send" : "Retry send")
                .accessibilityLabel(draft.pending == nil ? "Send" : "Retry send")
                .accessibilityIdentifier("mention-card-send")
            }
            .background(CaperTheme.composer).clipShape(RoundedRectangle(cornerRadius: CaperTheme.Radius.control))
            .overlay(RoundedRectangle(cornerRadius: CaperTheme.Radius.control).stroke(CaperTheme.border))
            .modifier(VoiceLockLayer())
            if let voice = draft.voice, !draft.sending {
                // A voice message that didn't go stays for Retry; typed text is untouched.
                HStack(spacing: 10) {
                    CaperIcon(name: "mic", size: 14).foregroundStyle(CaperTheme.muted)
                    Text(VoiceMessage.retryNotice(unconfirmed: voice.command != nil))
                        .font(CaperTheme.font(12)).foregroundStyle(CaperTheme.error)
                        .fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: 0)
                    Button("Retry") { retryVoice() }
                        .buttonStyle(.plain).font(CaperTheme.font(12, weight: .bold)).foregroundStyle(CaperTheme.text)
                        .disabled(pending != nil || draft.presentingDialog)
                        .accessibilityLabel("Retry voice message")
                        .accessibilityIdentifier("mention-card-voice-retry")
                    Button("Discard") { draft.discardVoice() }
                        .buttonStyle(.plain).font(CaperTheme.font(12, weight: .bold)).foregroundStyle(CaperTheme.muted)
                        .accessibilityLabel("Discard voice message")
                        .accessibilityIdentifier("mention-card-voice-discard")
                }
            }
            // As the Mac and UIKit composers: the error, when there is one, already says so.
            if draft.pending != nil, !draft.sending, draft.error == nil {
                Text("Your message may not have sent. Send retries the same message.")
                    .font(CaperTheme.font(12)).foregroundStyle(CaperTheme.error)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if let progress = draft.progress { Text(progress).font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted) }
            if let error = draft.error {
                Text(error).font(CaperTheme.font(12)).foregroundStyle(CaperTheme.error)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityIdentifier("mention-card-error")
            }
        }
        .task { await model.chat.checkKlipyAvailability() }
        .task {
            do {
                _ = try await model.api.assetUsage()
                try Task.checkCancellation()
                uploadsAvailable = !draft.discarded
            } catch { uploadsAvailable = false }
        }
    }

    private func send() {
        guard draft.canSend, pending == nil, !draft.presentingDialog else { return }
        Task {
            guard !draft.discarded else { return }
            if let activity { _ = await model.sendActivityReply(activity) }
            else if await model.sendProfileMessage(to: person) { close() }
        }
    }

    private func sendGif(_ gif: ChatGif, query: String) {
        Task {
            guard !draft.discarded else { return }
            if let activity { _ = await model.sendActivityReply(activity, gif: gif, query: query) }
            else if await model.sendProfileGif(to: person, gif: gif, query: query) { close() }
        }
    }

    /// The card's microphone: a voice message goes to this person's DM on
    /// its own, and success closes the card into the DM as Send does.
    private var voiceTarget: VoiceTarget {
        let model = model, person = person, close = close, draft = draft
        let incoming = activity == nil && model.directMessages.contains { $0.peer?.id == person.id && $0.status == .incoming }
        let sendsOnStop = VoiceMessageSettings.shared.sendOnStop
        let ready = sendsOnStop ? draft.canRecordVoice : draft.canStageVoice
        let reason: String
        if !uploadsAvailable { reason = "File uploads are unavailable" }
        else if draft.files.contains(where: { $0.voiceDurationMs != nil }) { reason = VoiceMessage.oneVoicePerMessage }
        else { reason = "Send or retry the current message first." }
        return VoiceTarget(owner: VoiceComposerID(profilePersonID: activity?.draftKey ?? person.id),
                           enabled: uploadsAvailable && canMessage && !incoming && ready && pending == nil && !draft.presentingDialog,
                           unavailableReason: reason, identifier: "mention-card-voice",
                           send: { recording in
                               guard !draft.discarded else { AttachmentStaging.remove(recording.fileURL); return }
                               if await model.sendProfileVoice(recording, to: person, activity: activity), activity == nil { close() }
                           },
                           stage: { recording in _ = draft.stageVoice(recording) },
                           transcribe: { try await model.chat.dictate($0) },
                           insert: { [autocomplete] in autocomplete.dictateAction?($0) ?? false },
                           liveDictation: model.chat.liveDictation)
    }

    /// A staged file's square, or a staged voice note's chip.
    @ViewBuilder private func stagedChip(_ file: ProfileMessageDraft.File) -> some View {
        if let duration = file.voiceDurationMs {
            VoiceDraftChip(id: file.id, url: file.local.url, durationMs: duration, waveform: file.voiceWaveform,
                           status: file.uploadError ?? (file.progress != nil ? "Uploading…" : nil), failed: file.uploadError != nil,
                           removable: draft.editable, remove: { draft.remove(id: file.id) })
        } else {
            StagedFileChip(id: file.id, name: file.local.name,
                           kind: AttachmentKind.local(contentType: file.local.contentType),
                           localURL: file.local.url,
                           thumbnailURL: file.editPreview,
                           status: file.uploadError ?? AttachmentPolicy.formatBytes(file.local.size),
                           failed: file.uploadError != nil,
                           busyLabel: file.progress != nil ? "Uploading…" : nil,
                           progress: file.progress,
                           removable: draft.editable,
                           spoiler: file.spoiler,
                           // Unavailable while sending (not `removable`).
                           toggleSpoiler: { draft.toggleSpoiler(id: file.id) },
                           previewable: canEdit(file),
                           preview: { preview(file) },
                           remove: { draft.remove(id: file.id) })
        }
    }

    private func retryVoice() {
        guard draft.voice != nil, !draft.sending, pending == nil, !draft.presentingDialog else { return }
        Task {
            guard !draft.discarded else { return }
            if await model.sendProfileVoice(nil, to: person, activity: activity), activity == nil { close() }
        }
    }

    private var emojiPicker: some View {
        ReactionPicker(title: "Insert emoji") { emoji in
            if draft.editable { insertEmoji?(emoji) }
            showingEmojiPicker = false
        }
    }

    private func finishEmojiPicker() {
        insertEmoji = nil
        autocomplete.restoreFocus()
    }

    private func updateDialogState() {
        draft.presentingDialog = showingFiles || showingPhotos || photoLoading != nil || showingEmojiPicker || showingGifPicker || previewFile != nil
            || editingFile != nil || showingDrawer
    }

    private var drawerDraft: AttachDrawerDraft {
        let draft = draft, uploadsAvailable = uploadsAvailable
        return AttachDrawerDraft(
            files: { draft.files.map { AttachDrawerFile(id: $0.id, source: $0.local.source) } },
            add: { draft.add($0) },
            remove: { draft.remove(id: $0) },
            canSend: { draft.canSend && !draft.sending },
            send: {
                // Send refuses while a dialog is open, so close the drawer first.
                withoutPresentationAnimation { showingDrawer = false }
                updateDialogState()
                send()
            },
            valid: { uploadsAvailable && draft.editable })
    }

    /// Files the editor can open show in it, viewing with no tool picked,
    /// with Spoiler and Remove beside its tools (the pencil opens it too);
    /// QuickLook shows the rest.
    private func preview(_ file: ProfileMessageDraft.File) {
        draft.presentingDialog = true
        guard let request = editRequest(file) else { previewFile = file.editPreview ?? file.local.url; return }
        withoutPresentationAnimation { editingFile = request }
    }

    private func canEdit(_ file: ProfileMessageDraft.File) -> Bool { file.editable && draft.editable && pending == nil }

    private func editRequest(_ file: ProfileMessageDraft.File) -> AttachmentEditRequest? {
        guard canEdit(file) else { return nil }
        let id = file.id
        let draft = draft
        let kind = AttachmentKind.local(contentType: file.local.contentType)
        let spoiler = AttachmentDraftSpoiler(isOn: { draft.files.first(where: { $0.id == id })?.spoiler ?? false },
                                             toggle: { draft.toggleSpoiler(id: id) })
        return AttachmentEditRequest(name: file.local.name, kind: kind, original: file.local.url, edit: file.edit,
                                     // The original plays only while unedited; an edit shows the editor's frame.
                                     playback: kind == .video && file.editPreview == nil ? file.local.url : nil,
                                     spoiler: spoiler, remove: { draft.remove(id: id) }) { edit, preview in
            draft.setEdit(id: id, edit: edit, preview: preview)
        }
    }

    private func pasteAttachments() -> Bool {
        guard uploadsAvailable else { return false }
        guard draft.editable, pending == nil else { return true }
        do {
            let files = try NativeAttachmentPaste.stage()
            guard !files.isEmpty else { return false }
            draft.add(files)
        } catch { draft.error = "Pasted files couldn’t be added. Try selecting them with Files." }
        return true
    }

    private func openConversation() async {
        guard pending == nil, !draft.sending, !blocked, let username = person.username else { return }
        pending = "message"; error = nil
        defer { pending = nil }
        // Open an incoming request as a preview; never run the create endpoint
        // for a known request because that endpoint would accept it.
        await model.refreshDirectMessages()
        guard model.account != nil, !draft.discarded else { return }
        if let failure = model.directMessagesError { error = failure; return }
        do {
            if let conversation = model.directMessages.first(where: { $0.peer?.id == person.id }) {
                await model.select(directMessage: conversation)
                close()
            } else if try await model.createDirectMessage(username: username) { close() }
            else { error = "Couldn’t open that conversation." }
        } catch { self.error = FriendlyError.message(for: error) }
    }

    private func invite(_ space: Space) async {
        guard pending == nil, !draft.sending, !blocked, invited[space.id] == nil, let username = person.username else { return }
        pending = space.id; error = nil; status = nil
        defer { pending = nil }
        do {
            try await model.addSpaceMember(username: username, spaceID: space.id)
            invited[space.id] = "Invited"
            status = "Invitation sent to \(space.name)."
        } catch {
            // Redundant invitations still mark the row so it isn't retried.
            if let already = (error as? APIError).flatMap({ Self.redundantInvitation[$0.message] }) { invited[space.id] = already }
            self.error = FriendlyError.message(for: error)
        }
    }

    /// Unblock keeps the card open and says so, as on web.
    private func unblock() async {
        guard pending == nil, !draft.sending else { return }
        pending = "unblock"; error = nil
        defer { pending = nil }
        do {
            try await model.unblock(accountID: person.id)
            status = "Unblocked."
        } catch { self.error = FriendlyError.message(for: error) }
    }
}
#endif

#if os(iOS)
private struct ReactionRow: View {
    let message: ChatMessage
    @Bindable var chat: ChatModel
    let reactors: ReactorContext
    let showReactionPicker: () -> Void

    var body: some View {
        ReactionFlowLayout(spacing: 6) {
            ForEach(message.reactions ?? []) { reaction in
                ReactionChip(message: message, reaction: reaction, chat: chat, reactors: reactors)
            }
            if !(message.reactions ?? []).isEmpty && chat.canInteract {
                Button {
                    guard !SwipeTapGuard.swiping else { return }
                    showReactionPicker()
                } label: {
                    CaperIcon(name: "smile-plus", size: 18)
                        .foregroundStyle(CaperTheme.muted)
                        .frame(width: 28, height: 28)
                        .frame(minWidth: 44, minHeight: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .modifier(ControlHover())
                .help("Add reaction").accessibilityLabel("Add reaction")
                .accessibilityIdentifier("reaction-row-add-\(message.id)")
            }
        }
        // Preserve individual reaction-chip identifiers inside the flow layout.
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("reaction-row-\(message.id)")
    }
}
#endif

#if os(iOS)
private struct ReactionChip: View {
    let message: ChatMessage
    let reaction: MessageReaction
    @Bindable var chat: ChatModel
    let reactors: ReactorContext
    /// The release that ends a hold must not also toggle the reaction.
    @State private var suppressTap = false
    private var own: Bool { reactors.viewerID.map { reaction.authorIds.contains($0) } ?? false }

    /// Names once loaded; until then, or after a failure, the snapshot count.
    private var summary: String {
        NativePresentation.reactionSummary(message, emoji: reaction.emoji, chat: chat, viewerID: reactors.viewerID)
    }


    var body: some View {
        Button {
            if suppressTap { suppressTap = false; return }
            guard !SwipeTapGuard.swiping else { return }
            Task { await chat.setReaction(messageID: message.id, emoji: reaction.emoji, active: !own) }
        } label: {
            HStack(spacing: 4) {
                EmojiArtworkView(emoji: reaction.emoji, size: 18)
                Text("\(reaction.authorIds.count)").font(CaperTheme.font(11, weight: .bold))
            }
            .padding(.horizontal, 7).frame(height: 28)
            // Filled in the border's shape: a plain fill's square corners showed outside it.
            .background(own ? CaperTheme.terracotta.opacity(0.24) : CaperTheme.surface, in: Capsule())
            .overlay(Capsule().stroke(own ? CaperTheme.terracottaBright : CaperTheme.border))
            // A 44pt touch target around the chip, which is drawn at its usual size, as on web.
            .frame(minHeight: 44)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .modifier(ControlHover())
        .disabled(!chat.canInteract)
        .accessibilityLabel("\(reaction.emoji) reaction, \(reaction.authorIds.count), \(own ? "selected by you" : "not selected by you")")
        .accessibilityAddTraits(own ? .isSelected : [])
        // Outside .disabled: read-only previews can still see who reacted.
        .accessibilityAction(named: Text("Show who reacted")) { reactors.show(message.id, reaction.emoji) }
        // Just under the row's 0.5 s hold, so the chip's sheet wins over
        // message actions; the row's handler also yields while it is open.
        .simultaneousGesture(LongPressGesture(minimumDuration: 0.45).onEnded { _ in
            suppressTap = true
            reactors.show(message.id, reaction.emoji)
        })
        // A hold whose touch was cancelled never delivers the suppressed tap.
        .onChange(of: reactors.sheetOpen) { _, open in if !open { suppressTap = false } }
    }
}
#endif

/// How chips reveal who reacted: the viewer (shown as "You") and the
/// press-and-hold sheet, which a chip must know has closed.
private struct ReactorContext {
    let viewerID: String?
    let sheetOpen: Bool
    let show: (_ messageID: String, _ emoji: String) -> Void
}

private struct ReactorsTarget: Identifiable, Equatable {
    let messageID: String
    let emoji: String
    var id: String { "\(messageID)|\(emoji)" }
}

/// Who reacted, by emoji: tabs in chip order, then each person.
struct ReactorsSheet: View {
    @Environment(\.dismiss) private var dismiss
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Bindable var chat: ChatModel
    let messageID: String
    let viewerID: String?
    private let close: (() -> Void)?
    @State private var selected: String

    init(chat: ChatModel, messageID: String, emoji: String, viewerID: String?, close: (() -> Void)? = nil) {
        self.chat = chat
        self.messageID = messageID
        self.viewerID = viewerID
        self.close = close
        _selected = State(initialValue: emoji)
    }

    private var message: ChatMessage? { chat.messages.first { $0.id == messageID } }
    private var reactions: [MessageReaction] { message?.reactions ?? [] }
    private func requestClose() { if let close { close() } else { dismiss() } }

    var body: some View {
        Group {
            if close != nil {
                // An embedded AppKit dialog has no SwiftUI scene toolbar.
                VStack(spacing: 0) {
                    HStack {
                        Text("Reactions").font(CaperTheme.font(20, weight: .bold))
                        Spacer()
                        Button("Done", action: requestClose).keyboardShortcut(.cancelAction)
                    }.padding(16)
                    content
                }.frame(height: 420)
            } else {
                NavigationStack {
                    content.navigationTitle("Reactions")
                        #if os(iOS)
                        .navigationBarTitleDisplayMode(.inline)
                        #endif
                        .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done", action: requestClose) } }
                }
            }
        }
        #if os(iOS)
        .presentationDetents([.medium, .large])
        .presentationDragIndicator(.visible)
        .presentationBackground(CaperTheme.raised)
        #else
        .frame(minWidth: 360, minHeight: 420)
        #endif
        // Opening again after a change, or a change while open, refetches.
        .task(id: message?.reactionSeq) { _ = chat.requestReactors(messageID: messageID) }
        .onChange(of: reactions.map(\.emoji)) { _, emojis in
            guard let first = emojis.first else { requestClose(); return }
            if !emojis.contains(selected) { selected = first }
        }
    }

    private var content: some View {
        VStack(spacing: 0) {
            tabs
            Rectangle().fill(CaperTheme.border).frame(height: 1)
            people
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .background(CaperTheme.raised)
        // Contain, so this identifier does not replace each tab's and row's own.
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("reactors-sheet")
    }

    private var tabs: some View {
        ScrollViewReader { proxy in
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 4) {
                    ForEach(reactions) { reaction in
                        let isSelected = reaction.emoji == selected
                        let count = reaction.authorIds.count
                        Button { selected = reaction.emoji } label: {
                            HStack(spacing: 5) {
                                EmojiArtworkView(emoji: reaction.emoji, size: 20)
                                Text("\(count)").font(CaperTheme.font(12, weight: .bold))
                            }
                            .foregroundStyle(isSelected ? CaperTheme.text : CaperTheme.muted)
                            .padding(.horizontal, 10)
                            .frame(minHeight: 44)
                            .overlay(alignment: .bottom) {
                                Rectangle().fill(isSelected ? CaperTheme.terracotta : Color.clear).frame(height: 2)
                            }
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .modifier(ControlHover())
                        .id(reaction.emoji)
                        .accessibilityLabel("\(reaction.emoji), \(count) \(count == 1 ? "person" : "people")")
                        .accessibilityAddTraits(isSelected ? .isSelected : [])
                        .accessibilityIdentifier("reactors-tab-\(reaction.emoji)")
                    }
                }
                .padding(.horizontal, 12)
            }
            .onAppear { proxy.scrollTo(selected, anchor: .center) }
            .onChange(of: selected) { _, emoji in withAnimation(reduceMotion ? nil : .default) { proxy.scrollTo(emoji, anchor: .center) } }
        }
    }

    @ViewBuilder private var people: some View {
        if let message, let reaction = reactions.first(where: { $0.emoji == selected }) {
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    Text(ReactionSummary.emojiLabel(emojiName: EmojiArtwork.name(for: reaction.emoji), emoji: reaction.emoji))
                        .font(CaperTheme.font(12, weight: .medium)).foregroundStyle(CaperTheme.muted)
                        .padding(.horizontal, 16).padding(.top, 14).padding(.bottom, 6)
                        .accessibilityIdentifier("reactors-emoji-name")
                    switch chat.reactorsState(for: message, emoji: reaction.emoji, viewerID: viewerID) {
                    case .loaded(let reactors):
                        ForEach(reactors) { person in ReactorRow(person: person) }
                    case .loading:
                        HStack(spacing: 8) {
                            ProgressView().controlSize(.small)
                            Text("Loading…").font(CaperTheme.font(13)).foregroundStyle(CaperTheme.muted)
                        }
                        .padding(16)
                        .accessibilityElement(children: .combine)
                        .accessibilityIdentifier("reactors-loading")
                    case .failed:
                        VStack(alignment: .leading, spacing: 10) {
                            Text("Couldn’t load reactions").font(CaperTheme.font(13)).foregroundStyle(CaperTheme.muted)
                            Button("Retry") { _ = chat.requestReactors(messageID: messageID, force: true) }
                                .buttonStyle(CaperSecondaryButton())
                                .accessibilityIdentifier("reactors-retry")
                        }
                        .padding(16)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
    }
}

private struct ReactorRow: View {
    let person: ReactorPerson
    var body: some View {
        HStack(spacing: 10) {
            Avatar(name: person.name, size: 34, avatarID: person.avatarId, picture: person.avatarPicture)
            VStack(alignment: .leading, spacing: 2) {
                Text(person.name).font(CaperTheme.font(14, weight: .bold)).foregroundStyle(CaperTheme.text).lineLimit(1)
                if let username = person.username, !username.isEmpty {
                    Text("@\(username)").font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted).lineLimit(1)
                }
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 16).padding(.vertical, 7)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("reactor-row-\(person.id)")
    }
}

struct ReactionFlowLayout: Layout {
    let spacing: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        layout(subviews: subviews, width: proposal.width ?? .infinity).size
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let result = layout(subviews: subviews, width: bounds.width)
        for (index, point) in result.points.enumerated() {
            subviews[index].place(at: CGPoint(x: bounds.minX + point.x, y: bounds.minY + point.y), anchor: .topLeading, proposal: .unspecified)
        }
    }

    private func layout(subviews: Subviews, width: CGFloat) -> (size: CGSize, points: [CGPoint]) {
        var x: CGFloat = 0, y: CGFloat = 0, rowHeight: CGFloat = 0
        var points: [CGPoint] = []
        for subview in subviews {
            let size = subview.sizeThatFits(.unspecified)
            if x > 0, x + size.width > width { x = 0; y += rowHeight + spacing; rowHeight = 0 }
            points.append(CGPoint(x: x, y: y))
            x += size.width + spacing
            rowHeight = max(rowHeight, size.height)
        }
        return (CGSize(width: width.isFinite ? width : max(0, x - spacing), height: y + rowHeight), points)
    }
}

#if os(iOS)
/// Parity tests only. XCUITest's keyboard element excludes the prediction bar
/// on iOS 26; UIKit reports the full system keyboard in screen coordinates.
/// This measures the system boundary, not the composer's own layout.
private struct ParityKeyboardProbe: View {
    @State private var top: CGFloat?

    var body: some View {
        if ProcessInfo.processInfo.environment["CAPER_TEST_MODE"] == "parity" {
            Color.clear.frame(width: 1, height: 1)
                .allowsHitTesting(false)
                .accessibilityElement()
                .accessibilityIdentifier("parity-keyboard-top")
                .accessibilityLabel("System keyboard top")
                .accessibilityValue(top.map { String(Double($0)) } ?? "")
                .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardDidChangeFrameNotification)) { notification in
                    top = (notification.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? NSValue)?.cgRectValue.minY
                }
        }
    }
}

/// Parity tests only. Since iOS 26 the UI test runner is not authorized to
/// read a pasteboard item another app wrote (PBErrorDomain code 13), so the app
/// that wrote it reads its own pasteboard back and exposes the exact string.
private struct ParityPasteboardProbe: View {
    @State private var copied = ""

    var body: some View {
        Color.clear.frame(width: 1, height: 1)
            .accessibilityElement()
            .accessibilityLabel(copied)
            .accessibilityIdentifier("parity-pasteboard")
            .onReceive(NotificationCenter.default.publisher(for: UIPasteboard.changedNotification)) { _ in
                copied = UIPasteboard.general.string ?? ""
            }
    }
}

struct MessageActionsSheet: View {
    @Environment(\.dismiss) private var dismiss
    let message: ChatMessage
    @Bindable var chat: ChatModel
    @Binding var showingEmojiPicker: Bool
    @State private var editing = false
    @State private var history = false
    let canReact: Bool
    let canPin: Bool
    let togglePin: () -> Void
    let reply: (() -> Void)?
    var inThread = false
    let canForward: Bool
    let forward: () -> Void
    let quickReaction: (String) -> Void
    let selectReaction: (String) -> Void
    /// Block the author, offered for other signed-in accounts. The parent
    /// confirms once this sheet has gone, since one view presents at a time.
    var block: (() -> Void)? = nil
    /// Unblock an author you already blocked, on a message you chose to show.
    var unblock: (() -> Void)? = nil
    /// Who reacted, from the first reaction's tab; opened once this sheet has gone.
    var viewReactions: ((String) -> Void)? = nil
    /// Mark unread, when this message offers it (`AppModel.canMarkUnread`).
    var markUnread: (() -> Void)? = nil
    @State private var blockRequested = false
    @State private var confirmingDelete = false
    /// Forward also waits for this sheet to go, so its picker can present.
    @State private var forwardRequested = false
    @State private var reactionsRequested: String?

    private var quickReactions: [String] { MessageQuickReactions.emoji }

    /// A deleted message opens its thread, when it has one, and copies its link.
    private var deletedThread: Bool { reply != nil && (message.threadRootId != nil || (message.thread?.replyCount ?? 0) > 0) }

    /// Fits every offered action without scrolling.
    private var actionsHeight: CGFloat {
        if message.isDeleted { return deletedThread ? 140 : 96 }
        var height: CGFloat = 286
        if reply != nil { height += 44 }
        if canForward { height += 50 }
        if chat.canEdit(message) { height += 44 }
        if message.forward == nil && (message.revision ?? 1) > 1 { height += 44 }
        if viewReactions != nil && message.reactions?.isEmpty == false { height += 44 }
        if block != nil || unblock != nil { height += 44 }
        if chat.canDelete(message) { height += 44 }
        if markUnread != nil { height += 44 }
        if message.content.text.isEmpty { height -= 44 }
        return height
    }

    private var quickReactionRow: some View {
        HStack(spacing: 4) {
            ForEach(quickReactions, id: \.self) { emoji in
                Button { quickReaction(emoji) } label: {
                    EmojiArtworkView(emoji: emoji, size: 28).frame(maxWidth: .infinity, minHeight: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .disabled(!canReact)
                .accessibilityLabel("React with \(emoji)")
                .accessibilityIdentifier("quick-reaction-\(emoji)")
            }
            Button { showingEmojiPicker = true } label: {
                CaperIcon(name: "smile-plus", size: 24)
                    .frame(maxWidth: .infinity, minHeight: 44)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .disabled(!canReact)
            .accessibilityLabel("Add reaction")
            .accessibilityIdentifier("message-action-add-reaction")
        }
    }

    private var actionList: some View {
        VStack(spacing: 0) {
            Button {
                chat.reply(to: message, inThread: inThread)
                dismiss()
            } label: {
                CaperLabel("Reply", icon: "reply")
                    .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                    .contentShape(Rectangle())
            }.disabled(!chat.canInteract || chat.pendingMessage != nil)
            Divider()
            if chat.canEdit(message) {
                Button {
                    dismiss()
                    chat.startEditing(message, inThread: inThread)
                } label: {
                    CaperLabel("Edit message", icon: "pencil")
                        .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                        .contentShape(Rectangle())
                }
                Divider()
            }
            if message.forward == nil && (message.revision ?? 1) > 1 {
                Button { history = true } label: {
                    CaperLabel("Message history", icon: "history")
                        .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                        .contentShape(Rectangle())
                }
                Divider()
            }
            if viewReactions != nil, let reaction = message.reactions?.first {
                Button {
                    reactionsRequested = reaction.emoji
                    dismiss()
                } label: {
                    CaperLabel("View reactions", icon: "users").frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                        .contentShape(Rectangle())
                }.accessibilityIdentifier("message-action-view-reactions")
                Divider()
            }
            Button(action: togglePin) {
                CaperLabel(message.pin == nil ? "Pin message" : "Unpin message", icon: message.pin == nil ? "pin" : "pin-off")
                    .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                    .contentShape(Rectangle())
            }.disabled(!canPin)
            if let reply {
                Divider()
                Button(action: reply) {
                    Label { Text("Reply in thread") } icon: { CaperIcon(name: "thread") }
                        .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                        .contentShape(Rectangle())
                }
            }
            if canForward {
                Divider()
                Button {
                    forwardRequested = true
                    dismiss()
                } label: {
                    CaperLabel("Forward message", icon: "forward").frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                        .contentShape(Rectangle())
                }
            }
            // Attachment-only messages have no text to copy.
            if !message.content.text.isEmpty {
                Divider()
                if MessageLinks.segments(in: message.content.text).contains(where: { $0.href != nil }) {
                    Menu("Links") { MessageLinkMenuItems(text: message.content.text) }
                        .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                }
                Button {
                    UIPasteboard.general.string = message.content.text
                    dismiss()
                } label: {
                    CaperLabel("Copy text", icon: "copy").frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                        .contentShape(Rectangle())
                }
            }
            Divider()
            Button {
                UIPasteboard.general.string = MessageLinkTarget.url(channelID: message.channelId, messageID: message.id)
                dismiss()
            } label: {
                CaperLabel("Copy link", icon: "link").frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                    .contentShape(Rectangle())
            }
            if let markUnread {
                Divider()
                Button {
                    markUnread()
                    dismiss()
                } label: {
                    CaperLabel("Mark unread", icon: "eye-off").frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                        .contentShape(Rectangle())
                }
            }
            if chat.canDelete(message) {
                Divider()
                Button(role: .destructive) { confirmingDelete = true } label: {
                    CaperLabel("Delete message", icon: "trash-2").frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                        .foregroundStyle(CaperTheme.terracottaBright)
                        .contentShape(Rectangle())
                }.accessibilityIdentifier("message-action-delete")
            }
            if block != nil {
                Divider()
                Button(role: .destructive) {
                    blockRequested = true
                    dismiss()
                } label: {
                    CaperLabel("Block \(message.author.name)", icon: "ban").frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                        .foregroundStyle(CaperTheme.terracottaBright)
                        .contentShape(Rectangle())
                }.accessibilityIdentifier("message-action-block")
            } else if let unblock {
                Divider()
                Button {
                    unblock()
                    dismiss()
                } label: {
                    CaperLabel("Unblock \(message.author.name)", icon: "ban").frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                        .contentShape(Rectangle())
                }.accessibilityIdentifier("message-action-unblock")
            }
        }
        .buttonStyle(.plain)
        .padding(.horizontal, 12)
        .background(CaperTheme.surface, in: RoundedRectangle(cornerRadius: CaperTheme.Radius.control))
    }

    private var deletedActionList: some View {
        VStack(spacing: 0) {
            if deletedThread, let reply {
                Button(action: reply) {
                    Label { Text("View thread") } icon: { CaperIcon(name: "thread") }
                        .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                        .contentShape(Rectangle())
                }
                Divider()
            }
            Button {
                UIPasteboard.general.string = MessageLinkTarget.url(channelID: message.channelId, messageID: message.id)
                dismiss()
            } label: {
                CaperLabel("Copy link", icon: "link").frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                    .contentShape(Rectangle())
            }
        }
        .buttonStyle(.plain)
        .padding(.horizontal, 12)
        .background(CaperTheme.surface, in: RoundedRectangle(cornerRadius: CaperTheme.Radius.control))
    }

    // The sheet is split into properties and its height is built in typed
    // steps: as one expression, Xcode 16's type checker gave up on the body.
    var body: some View {
        Group {
            if showingEmojiPicker {
                ReactionPicker(select: selectReaction)
            } else {
                VStack(spacing: 16) {
                    if message.isDeleted { deletedActionList } else {
                        quickReactionRow
                        actionList
                    }
                }
                .padding(16)
                .font(CaperTheme.font(15))
                // Contain, so the sheet's identifier does not replace each
                // action's own (iOS 27 applies it to every child button).
                .accessibilityElement(children: .contain)
                .accessibilityIdentifier("message-actions-sheet")
            }
        }
        .presentationBackground(CaperTheme.raised)
        .presentationDetents(showingEmojiPicker ? [.medium, .large] : [.height(actionsHeight), .large])
        .onDisappear {
            if blockRequested { block?() }
            if forwardRequested { forward() }
            if let emoji = reactionsRequested { viewReactions?(emoji) }
        }
        .presentationDragIndicator(.visible)
        .sheet(isPresented: $editing) {
            UIKitMessageDialogSheet(UIKitMessageEditor(chat: chat, message: message) { editing = false; dismiss() })
        }
        .sheet(isPresented: $history) { MessageHistoryView(chat: chat, message: message) { history = false } }
        .alert(MessageDeletion.confirmTitle, isPresented: $confirmingDelete) {
            Button("Delete", role: .destructive) {
                Task { await chat.deleteMessage(message) }
                dismiss()
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text(MessageDeletion.confirmMessage)
        }
        .onChange(of: chat.editingContext) { _, _ in editing = false; history = false; confirmingDelete = false; dismiss() }
    }
}
#endif

#if os(iOS)
struct PinnedMessagesView: View {
    @Bindable var chat: ChatModel
    let model: AppModel
    let close: () -> Void
    @State private var actionTarget: ChatMessage?
    @State private var showingEmojiPicker = false
    @State private var reactorsTarget: ReactorsTarget?
    @State private var mentionCard: MentionCardTarget?
    @State private var mentionPointer = MentionPointer()
    private var viewerID: String? { chat.currentAuthor?.id ?? model.account?.id }
    private var mentionCards: MentionCardContext {
        MentionCardContext(pointer: mentionPointer, name: { model.mentionPerson($0, viewerID: viewerID).title }, open: { pill in
            actionTarget = nil; showingEmojiPicker = false; reactorsTarget = nil
            mentionCard = MentionCardTarget(pill: pill, pointer: mentionPointer.location)
        }, openAuthor: { author in
            if case .author(let shown)? = mentionCard?.reference, shown.id == author.id { return }
            actionTarget = nil; showingEmojiPicker = false; reactorsTarget = nil
            mentionCard = MentionCardTarget(author: author, pointer: mentionPointer.location)
        })
    }
    var body: some View {
        VStack(spacing: 0) {
            // Web: one close control, an X, at the trailing edge.
            HStack {
                Spacer()
                Button(action: close) { CaperIcon(name: "x", size: 18) }
                    .buttonStyle(SidebarIconButton())
                    .help("Close pins")
                    .accessibilityLabel("Close pins")
                    .accessibilityIdentifier("close-pins")
            }.padding(.horizontal, 12).frame(height: 50)
                // Centred on the bar.
                .overlay { Text("Pins").font(CaperTheme.font(15, weight: .bold)).accessibilityAddTraits(.isHeader) }
                .overlay(alignment: .bottom) { Rectangle().fill(CaperTheme.border).frame(height: 1) }
            if let error = chat.jumpError { Text(error).font(CaperTheme.font(12)).foregroundStyle(CaperTheme.error).padding(12) }
            if chat.displayedPins.isEmpty {
                VStack(spacing: 6) {
                    SquishyCaperView { squishes, flings in
                        model.reportSquishes(squishes: squishes, flings: flings)
                    }
                    .frame(width: 120, height: 120)
                    Text("No pinned messages").font(CaperTheme.font(17, weight: .bold))
                    Text("Pinned messages in this channel will appear here.")
                        .font(CaperTheme.font(13)).foregroundStyle(CaperTheme.muted).multilineTextAlignment(.center)
                }
                .padding(.horizontal, 24)
                // Fill the popover so its background reaches the bottom edge.
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                ScrollView {
                    LazyVStack(spacing: 12) {
                        ForEach(chat.displayedPins) { message in
                            VStack(alignment: .leading, spacing: 0) {
                                MessageRow(message: message, chat: chat, currentUserID: viewerID,
                                    reactors: ReactorContext(viewerID: chat.currentAuthor?.id, sheetOpen: reactorsTarget != nil) { id, emoji in reactorsTarget = ReactorsTarget(messageID: id, emoji: emoji) },
                                    mentionCards: mentionCards, inThread: true, inPins: true, forwardOpened: close,
                                    openMessage: { goToMessage(message) },
                                    addReaction: { showingEmojiPicker = true; actionTarget = message }) {
                                        showingEmojiPicker = false; actionTarget = message
                                    }
                                HStack {
                                    Spacer()
                                    Button { goToMessage(message) } label: {
                                        HStack(spacing: 6) {
                                            Text(chat.jumpingToMessage ? "Loading message…" : "Go to message")
                                            CaperIcon(name: "arrow-right", size: 14)
                                        }
                                    }.buttonStyle(CaperSecondaryButton(minHeight: 44))
                                        .disabled(chat.jumpingToMessage)
                                        .accessibilityIdentifier("go-to-message-\(message.id)")
                                }.padding(.horizontal, 18).padding(.bottom, 12)
                            }.frame(maxWidth: .infinity, alignment: .leading)
                                .background(CaperTheme.pinGold.opacity(0.11), in: RoundedRectangle(cornerRadius: CaperTheme.Radius.card))
                                .accessibilityElement(children: .contain)
                                .accessibilityIdentifier("pinned-message-\(message.id)")
                        }
                    }.padding(12)
                }
            }
        }.background(CaperTheme.conversation)
            .coordinateSpace(.named(MentionCard.timelineSpace))
            .modifier(MentionCardHost(target: $mentionCard, model: model, viewerID: viewerID))
            .sheet(item: $reactorsTarget) { target in ReactorsSheet(chat: chat, messageID: target.messageID, emoji: target.emoji, viewerID: chat.currentAuthor?.id) }
            .sheet(item: $actionTarget) { message in
                MessageActionsSheet(message: message, chat: chat, showingEmojiPicker: $showingEmojiPicker,
                    canReact: chat.canInteract,
                    canPin: chat.canInteract && !chat.pendingPins.contains(message.id),
                    togglePin: { actionTarget = nil; Task { await chat.setPin(messageID: message.id, active: message.pin == nil) } },
                    reply: { actionTarget = nil; close(); chat.replyInThread(to: message) },
                    canForward: chat.canForward, forward: { actionTarget = nil; close(); chat.forwardTarget = message },
                    quickReaction: { emoji in
                        let active = !(message.reactions?.first(where: { $0.emoji == emoji })?.authorIds.contains(chat.currentAuthor?.id ?? "") ?? false)
                        actionTarget = nil; Task { await chat.setReaction(messageID: message.id, emoji: emoji, active: active) }
                    }, selectReaction: { emoji in actionTarget = nil; Task { await chat.setReaction(messageID: message.id, emoji: emoji, active: true) } },
                    viewReactions: { emoji in reactorsTarget = ReactorsTarget(messageID: message.id, emoji: emoji) })
            }
            .onChange(of: chat.editingContext) { _, _ in actionTarget = nil; reactorsTarget = nil; close() }
            .onChange(of: chat.replyTargets) { _, _ in actionTarget = nil; close() }
            .onChange(of: chat.composerFocusRequest) { _, request in if request != nil { actionTarget = nil; close() } }
            .onChange(of: chat.focusRevision) { _, _ in close() }
            .modifier(MediaViewerHost())
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("pinned-messages")
    }

    private func goToMessage(_ message: ChatMessage) {
        guard !chat.jumpingToMessage else { return }
        mentionCard = nil
        Task { if await chat.goToMessage(message) { close() } }
    }
}
#endif

/// A muted icon control in a card header (Open conversation, Close).
private struct CardIconButton: View {
    /// A shared Lucide glyph (`CaperIcon`); else `systemImage`, where the catalog has none yet.
    var icon: String? = nil
    var systemImage = ""
    let label: String
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            glyph.foregroundStyle(CaperTheme.muted)
                .frame(width: 32, height: 32)
                #if os(iOS)
                .frame(minWidth: 44, minHeight: 44)
                #endif
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .modifier(ControlHover())
        .help(label)
        .accessibilityLabel(label)
    }

    @ViewBuilder private var glyph: some View {
        if let icon { CaperIcon(name: icon, size: 15) }
        else { Image(systemName: systemImage).font(.system(size: 15, weight: .medium)) }
    }
}

/// A composer's emoji control: the emoji picker, inserting at the text view's
/// selection when it opened. The `:name:` shortcut still works.
#if os(iOS)
private struct ComposerEmojiButton: View {
    let controller: ComposerAutocompleteController
    var enabled = true
    var configuration: KlipyConfiguration? = nil
    var mediaEnabled = true
    var presenting: ((Bool) -> Void)? = nil
    var send: ((ChatGif, String) -> Void)? = nil
    @State private var showing = false
    @State private var insert: ((String) -> Void)?

    var body: some View {
        Button {
            insert = controller.insertAction
            showing = true
        } label: {
            CaperIcon(name: "smile", size: 18).foregroundStyle(CaperTheme.muted)
                .frame(width: 36, height: 42).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(!enabled)
        .help("Emojis, GIFs and stickers")
        .accessibilityLabel("Emojis, GIFs and stickers")
        .accessibilityIdentifier("composer-emoji")
        .sheet(isPresented: $showing, onDismiss: finish) {
            ComposerExpressionPicker(configuration: configuration, mediaEnabled: mediaEnabled, select: { emoji in
                insert?(emoji); showing = false
            }, send: { gif, query in
                showing = false; send?(gif, query)
            })
            .presentationDetents([.medium, .large])
            .presentationBackground(CaperTheme.surface)
            .preferredColorScheme(CaperTheme.colorScheme)
        }
        .onChange(of: showing) { _, value in presenting?(value) }
    }

    private var picker: some View {
        ReactionPicker(title: "Insert emoji") { emoji in
            insert?(emoji)
            showing = false
        }
    }

    private func finish() {
        insert = nil
        controller.restoreFocus()
    }
}
#endif

#if os(iOS)
struct ComposerExpressionPicker: View {
    let configuration: KlipyConfiguration?
    let mediaEnabled: Bool
    let select: (String) -> Void
    let send: (ChatGif, String) -> Void
    @State private var tab = "Emojis"
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            VStack(spacing: 0) {
                Picker("Expression type", selection: $tab) {
                    Text("Emojis").tag("Emojis")
                    Text("GIFs").tag("GIFs")
                    Text("Stickers").tag("Stickers")
                }.pickerStyle(.segmented).padding(12)
                if tab == "Emojis" {
                    ReactionPicker(embedded: true, select: select)
                } else if let configuration, mediaEnabled {
                    KlipyPicker(configuration: configuration, embeddedKind: tab == "GIFs" ? .gif : .sticker, select: send)
                        .id(tab)
                } else {
                    ContentUnavailableView("\(tab) unavailable", systemImage: "photo", description: Text(configuration == nil ? "KLIPY is not configured." : "Media cannot be sent right now."))
                }
            }
            .navigationTitle("Emojis, GIFs & Stickers")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } } }
        }
    }
}
#endif

#if os(iOS)
struct ReactionPicker: View {
    @Environment(\.dismiss) private var dismiss
    var title = "Add reaction"
    var embedded = false
    var close: (() -> Void)? = nil
    let select: (String) -> Void
    var body: some View {
        NativeReactionPickerBridge(title: title, embedded: embedded, close: { if let close { close() } else { dismiss() } }, select: select)
            .frame(minWidth: 320, minHeight: 420)
    }
}
#endif

struct NativeReplyContext: View {
    let reference: MessageReply
    let motionKey: String
    @Bindable var chat: ChatModel
    var replyGap: CGFloat = 6
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var expanded = false
    @State private var fullHeight: CGFloat = 0
    @State private var collapsedHeight: CGFloat = 0
    /// The reply's hanging thread (`ReplyRope`) and the row's latest y on screen;
    /// a reference, so the Canvas can create it without invalidating its draw.
    @State private var rope = ReplyRopeHolder()
    /// Bumped each simulated frame, so the Canvas redraws.
    @State private var ropeFrame = 0
    @State private var motion: Task<Void, Never>?
    private var hidden: Bool { chat.blockedAuthorIDs.contains(reference.author.id) && reference.author.id != chat.viewerID }
    private var excerpt: String {
        if reference.deleted == true { return MessageDeletion.quote }
        let text = reference.fullText ?? reference.text
        return text.isEmpty ? VoiceMessage.excerptFallback(hasAttachments: reference.hasAttachments, hasVoice: reference.hasVoice, attachments: reference.attachments ?? []) : text
    }
    var body: some View {
        let canExpand = !hidden && reference.deleted != true && (expanded || fullHeight > collapsedHeight + 1)
        VStack(alignment: .leading, spacing: 0) {
            let source = VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 6) {
                    if hidden { Text("Blocked message").lineLimit(1) }
                    else {
                        Avatar(name: reference.author.name, size: 16, avatarID: reference.author.avatarId, picture: reference.author.avatarPicture)
                        Text(reference.author.name).fontWeight(.bold).lineLimit(1)
                        if reference.hasAttachments && reference.deleted != true { CaperIcon(name: reference.hasVoice ? "mic" : "paperclip", size: 13) }
                    }
                    Spacer(minLength: 4)
                    if reference.deleted != true { Text("View original").font(CaperTheme.font(11)).fixedSize() }
                }.frame(minHeight: 20)
                if !hidden {
                    ReplyMentions.text(excerpt, mentions: reference.mentions).lineLimit(expanded ? nil : 3).fixedSize(horizontal: false, vertical: true)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { if !expanded { collapsedHeight = $0 } }
                        .background {
                            Text(excerpt).lineLimit(nil).fixedSize(horizontal: false, vertical: true)
                                .frame(maxWidth: .infinity, alignment: .leading).hidden().accessibilityHidden(true)
                                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { fullHeight = $0 }
                        }
                    if reference.deleted != true, let attachments = reference.attachments, !attachments.isEmpty {
                        HStack(spacing: 4) {
                            ForEach(Array(attachments.prefix(3))) { attachment in
                                ReplyAttachmentThumbnail(attachment: attachment, chat: chat)
                            }
                            if attachments.count > 3 {
                                Text("+\(attachments.count - 3)").font(CaperTheme.font(12))
                                    .frame(width: 44, height: 44)
                            }
                        }
                    }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
            #if os(iOS)
            .frame(minHeight: 44, alignment: .topLeading)
            #else
            .frame(minHeight: 24, alignment: .topLeading)
            #endif
            if reference.deleted == true {
                source
            } else {
                Button { Task { _ = await chat.goToReply(reference) } } label: { source }
                .buttonStyle(.plain)
                .accessibilityLabel(hidden ? "View original blocked message" : "View original message from \(reference.author.name)")
                .accessibilityHint(hidden ? "" : excerpt)
            }
            if canExpand {
                Button(expanded ? "Show less" : "Show more") { expanded.toggle() }
                    .buttonStyle(ReplyExpandButton())
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .accessibilityValue(expanded ? "Expanded" : "Collapsed")
            }
        }.padding(.horizontal, 12).padding(.vertical, 10)
            .background(RoundedRectangle(cornerRadius: CaperTheme.Radius.item).fill(CaperTheme.surface))
            .overlay(RoundedRectangle(cornerRadius: CaperTheme.Radius.item).stroke(CaperTheme.border.opacity(0.7), lineWidth: 1))
            .padding(.leading, 44).padding(.bottom, 13)
            .font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted)
            .overlay(alignment: .topLeading) {
                GeometryReader { geometry in
                    if !hidden {
                        Canvas { context, _ in
                            _ = ropeFrame
                            let bottom = geometry.size.height + replyGap + 17
                            // Both cup mouths on their avatars' left edges: the quote's 16pt one, the reply's 34pt one.
                            let dangle = rope.dangle(key: motionKey, anchors: ReplyRope.Anchors(
                                source: CGPoint(x: 56, y: 20), sourceR: 8, target: CGPoint(x: 0, y: bottom), targetR: 17))
                            var string = context
                            string.translateBy(x: 20, y: 0)
                            // Tin-can red, like the cups' metal: artwork, not a theme colour.
                            string.stroke(Path(dangle.thread.path), with: .color(Color(red: 217/255, green: 54/255, blue: 62/255).opacity(0.85)), style: StrokeStyle(lineWidth: 1.1, lineCap: .round))
                            drawSocket(context, at: CGPoint(x: 56, y: 20), angle: CGFloat(dangle.sourceTurn))
                            drawSocket(context, at: CGPoint(x: 0, y: bottom), angle: CGFloat(dangle.targetTurn))
                        }
                        // Canvas clips to its bounds; reserve the gutter and the avatar below.
                        .frame(width: 78, height: geometry.size.height + 45)
                        .offset(x: -20)
                    }
                }.allowsHitTesting(false).accessibilityHidden(true)
            }
            .onGeometryChange(for: CGFloat.self) { $0.frame(in: .global).minY } action: { y in
                rope.y = Double(y)
                guard !reduceMotion && !hidden, motion == nil, let dangle = rope.current,
                      dangle.tick(y: Double(y), dt: 1.0 / 60, animate: true) else { return }
                motion = Task { @MainActor in
                    var previousTime = Date()
                    while !Task.isCancelled {
                        do { try await Task.sleep(for: .milliseconds(16)) } catch { return }
                        let now = Date(), dt = now.timeIntervalSince(previousTime)
                        previousTime = now
                        let more = dangle.tick(y: rope.y, dt: dt, animate: !reduceMotion)
                        ropeFrame &+= 1
                        if !more { break }
                    }
                    motion = nil
                }
            }
            .onChange(of: reduceMotion) { _, _ in stopMotion() }
            .onChange(of: hidden) { _, _ in stopMotion() }
            .onChange(of: motionKey) { _, _ in stopMotion() }
            .onDisappear { stopMotion() }
    }

    private func stopMotion() {
        motion?.cancel(); motion = nil; rope.current?.rest(); ropeFrame &+= 1
    }

    private func drawSocket(_ context: GraphicsContext, at position: CGPoint, angle: CGFloat) {
        var socket = context
        socket.translateBy(x: position.x + 20, y: position.y)
        socket.rotate(by: .radians(Double(angle)))
        let cup = Path { path in
            path.move(to: CGPoint(x: -12, y: -2.4))
            path.addQuadCurve(to: CGPoint(x: -12, y: 2.4), control: CGPoint(x: -13, y: 0))
            path.addLine(to: CGPoint(x: -1, y: 4.5)); path.addLine(to: CGPoint(x: -1, y: -4.5)); path.closeSubpath()
        }
        let metal = Gradient(stops: [
            .init(color: Color(red: 100/255, green: 107/255, blue: 112/255), location: 0),
            .init(color: Color(red: 162/255, green: 169/255, blue: 173/255), location: 0.32),
            .init(color: Color(red: 112/255, green: 120/255, blue: 125/255), location: 0.55),
            .init(color: Color(red: 48/255, green: 54/255, blue: 58/255), location: 1),
        ])
        socket.fill(cup, with: .linearGradient(metal, startPoint: CGPoint(x: 0, y: -4.5), endPoint: CGPoint(x: 0, y: 4.5)))
        socket.stroke(cup, with: .color(CaperTheme.border), lineWidth: 0.6)
        let highlight = Path { $0.move(to: CGPoint(x: -11, y: -1.6)); $0.addLine(to: CGPoint(x: -3, y: -3)) }
        socket.stroke(highlight, with: .color(CaperTheme.text.opacity(0.35)), lineWidth: 0.6)
        let rim = Path(ellipseIn: CGRect(x: -2.6, y: -4.5, width: 3.2, height: 9))
        socket.fill(rim, with: .color(Color(red: 37/255, green: 42/255, blue: 45/255)))
        socket.stroke(rim, with: .color(CaperTheme.terracotta), lineWidth: 0.8)
        socket.fill(Path(ellipseIn: CGRect(x: -1.7, y: -3.4, width: 1.4, height: 6.8)), with: .color(CaperTheme.surface))
    }
}

private struct ReplyExpandButton: ButtonStyle {
    @Environment(\.isFocused) private var focused
    func makeBody(configuration: Configuration) -> some View {
        configuration.label.font(CaperTheme.font(11)).underline().foregroundStyle(CaperTheme.link)
            #if os(iOS)
            .frame(minHeight: 44)
            #else
            .frame(minHeight: 32)
            #endif
            .contentShape(Rectangle())
            .overlay(RoundedRectangle(cornerRadius: CaperTheme.Radius.small).stroke(focused ? CaperTheme.terracotta : .clear, lineWidth: 2))
            .modifier(ControlPointer())
    }
}

/// A soft shadow just above a composer's top edge, over the end of the
/// timeline (web's .chat-typing::before), marking where the chat ends.
/// Drawn as an overlay, so it neither takes hits nor changes layout.
struct ComposerLip: View {
    var body: some View {
        LinearGradient(colors: [.black.opacity(0.14), .clear], startPoint: .bottom, endPoint: .top)
            .frame(height: 8)
            .offset(y: -8)
            .allowsHitTesting(false)
            .accessibilityHidden(true)
    }
}

/// Recessed dark outer well and subtle top specular shine around the composer capsule, matching web and AppKit.
struct ComposerBezelModifier: ViewModifier {
    func body(content: Content) -> some View {
        content
            .background(CaperTheme.composer)
            .clipShape(RoundedRectangle(cornerRadius: CaperTheme.Radius.composer, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: CaperTheme.Radius.composer, style: .continuous)
                    .strokeBorder(Color.white.opacity(0.075), lineWidth: 1)
            )
            .overlay(
                RoundedRectangle(cornerRadius: CaperTheme.Radius.composer - 1, style: .continuous)
                    .inset(by: 1)
                    .strokeBorder(
                        LinearGradient(
                            stops: [
                                .init(color: Color.white.opacity(0.14), location: 0),
                                .init(color: Color.white.opacity(0), location: 0.26),
                                .init(color: Color.black.opacity(0), location: 0.8),
                                .init(color: Color.black.opacity(0.42), location: 1),
                            ],
                            startPoint: .top,
                            endPoint: .bottom
                        ),
                        lineWidth: 1
                    )
            )
            .shadow(color: Color.black.opacity(0.45), radius: 2, y: 1)
            .padding(4)
            .background(
                LinearGradient(
                    colors: [Color.black.opacity(0.42), Color.black.opacity(0.52)],
                    startPoint: .top,
                    endPoint: .bottom
                ),
                in: RoundedRectangle(cornerRadius: CaperTheme.Radius.composer + 4, style: .continuous)
            )
            .overlay(
                RoundedRectangle(cornerRadius: CaperTheme.Radius.composer + 4, style: .continuous)
                    .stroke(Color.white.opacity(0.055), lineWidth: 1)
            )
    }
}

struct NativeReplyDraft: View {
    let reference: MessageReply
    @Bindable var chat: ChatModel
    let root: String
    @Environment(\.mediaViewer) private var mediaViewer
    @Environment(\.openURL) private var openURL
    private var hidden: Bool { chat.blockedAuthorIDs.contains(reference.author.id) && reference.author.id != chat.viewerID }
    private var isJoin: Bool { !hidden && reference.isJoin }
    private var visuals: [ChatAttachment] { hidden || reference.deleted == true ? [] : (reference.attachments ?? []).filter { $0.kind == .image || $0.kind == .video } }
    private var nonVisuals: [ChatAttachment] { hidden || reference.deleted == true ? [] : (reference.attachments ?? []).filter { $0.kind != .image && $0.kind != .video } }
    private var embeds: [ChatEmbed] { hidden || reference.deleted == true ? [] : (reference.embeds ?? []) }
    private var viewerItems: [ChatAttachment] {
        var items = visuals.filter { !$0.unavailable && $0.status == .ready && $0.url != nil }
        if !hidden, reference.deleted != true, let gif = reference.gif, let adapted = gif.mediaViewerAttachment { items.append(adapted) }
        return items
    }
    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(alignment: .center, spacing: 6) {
                Image(systemName: "arrowshape.turn.up.left")
                    .font(.system(size: 12, weight: .bold))
                    .foregroundStyle(CaperTheme.terracottaBright)
                if !hidden {
                    Avatar(name: reference.author.name, size: 16, avatarID: reference.author.avatarId, picture: reference.author.avatarPicture)
                }
                if isJoin {
                    (Text(reference.author.name).fontWeight(.bold).foregroundColor(CaperTheme.text)
                     + Text(" \(reference.text.isEmpty ? "joined the space." : reference.text)"))
                        .lineLimit(1).truncationMode(.tail)
                } else {
                    (Text("Replying to ") + Text(hidden ? "blocked message" : reference.author.name).fontWeight(.bold).foregroundColor(CaperTheme.text))
                        .lineLimit(1).truncationMode(.tail)
                }
                Spacer(minLength: 4)
                CardIconButton(icon: "x", label: "Cancel reply") { chat.replyTargets[root] = nil }
            }
            if !hidden && !isJoin {
                let text = reference.fullText ?? reference.text
                let fallback = VoiceMessage.excerptFallback(hasAttachments: reference.hasAttachments, hasVoice: reference.hasVoice, attachments: reference.attachments ?? [])
                let shown = text.isEmpty ? fallback : text
                if !shown.isEmpty {
                    ReplyMentions.text(shown, mentions: reference.mentions)
                        .lineLimit(2).truncationMode(.tail).fixedSize(horizontal: false, vertical: true)
                }
            }
            if !visuals.isEmpty || (!hidden && reference.deleted != true && reference.gif != nil) {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 6) {
                        ForEach(visuals, id: \.id) { file in
                            Button {
                                if let index = viewerItems.firstIndex(where: { $0.id == file.id }) {
                                    mediaViewer?(MediaViewerRequest(items: viewerItems, start: index, chat: chat, hideSpoiler: { _ in }))
                                }
                            } label: {
                                ZStack {
                                    CaperTheme.raised
                                    Image(systemName: file.spoiler ? "eye.slash" : file.kind == .video ? "play.fill" : "photo")
                                        .foregroundStyle(CaperTheme.muted)
                                }
                                .frame(width: 52, height: 52)
                                .clipShape(RoundedRectangle(cornerRadius: CaperTheme.Radius.item))
                                .overlay(RoundedRectangle(cornerRadius: CaperTheme.Radius.item).strokeBorder(CaperTheme.border, lineWidth: 1))
                            }
                            .buttonStyle(.plain)
                            .disabled(file.unavailable || file.status != .ready || file.url == nil)
                            .accessibilityLabel("View \(file.spoiler ? "spoiler attachment" : file.name)")
                        }
                        if !hidden, reference.deleted != true, let gif = reference.gif {
                            Button {
                                if !viewerItems.isEmpty {
                                    mediaViewer?(MediaViewerRequest(items: viewerItems, start: viewerItems.count - 1, chat: nil, hideSpoiler: { _ in }))
                                }
                            } label: {
                                ZStack {
                                    CaperTheme.raised
                                    Text(gif.kind.label).font(CaperTheme.font(10, weight: .bold)).foregroundStyle(CaperTheme.text)
                                }
                                .frame(width: 52, height: 52)
                                .clipShape(RoundedRectangle(cornerRadius: CaperTheme.Radius.item))
                                .overlay(RoundedRectangle(cornerRadius: CaperTheme.Radius.item).strokeBorder(CaperTheme.border, lineWidth: 1))
                            }
                            .buttonStyle(.plain)
                            .accessibilityLabel("View \(gif.kind.label)")
                        }
                    }
                }
            }
            ForEach(nonVisuals, id: \.id) { file in
                let playableVoice = file.voice && !file.spoiler && !file.unavailable && file.status == .ready && file.url != nil
                Button {
                    if playableVoice { VoiceMessagePlayer.shared.toggle(file, chat: chat) }
                    else if !file.spoiler, !file.unavailable, let s = file.url, let url = URL(string: s) { openURL(url) }
                } label: {
                    HStack(spacing: 6) {
                        Image(systemName: file.spoiler ? "eye.slash" : playableVoice ? "play.fill" : "doc.text")
                            .foregroundStyle(playableVoice ? CaperTheme.terracottaBright : CaperTheme.muted)
                        Text(file.spoiler ? (file.voice ? "Spoiler voice message" : "Spoiler attachment")
                             : file.voice ? (file.durationMs.map { "Voice · \(VoiceDuration.format(ms: $0))" } ?? "Voice message")
                             : file.name)
                            .lineLimit(1).truncationMode(.tail).foregroundStyle(CaperTheme.text)
                    }
                    .padding(.horizontal, 8).padding(.vertical, 5)
                    .background(CaperTheme.raised, in: RoundedRectangle(cornerRadius: CaperTheme.Radius.item))
                    .overlay(RoundedRectangle(cornerRadius: CaperTheme.Radius.item).strokeBorder(CaperTheme.border, lineWidth: 1))
                }
                .buttonStyle(.plain)
                .disabled(!playableVoice && (file.spoiler || file.unavailable || file.url == nil))
            }
            ForEach(embeds, id: \.url) { embed in
                Button {
                    if let url = LinkEmbeds.openableURL(embed.url) { openURL(url) }
                } label: {
                    HStack(spacing: 6) {
                        Text("\(embed.site.name) · \(embed.heading)").lineLimit(1).truncationMode(.tail).foregroundStyle(CaperTheme.text)
                        Spacer(minLength: 4)
                        Image(systemName: "arrow.up.right.square").foregroundStyle(CaperTheme.muted)
                    }
                    .padding(.horizontal, 8).padding(.vertical, 5)
                    .background(CaperTheme.raised, in: RoundedRectangle(cornerRadius: CaperTheme.Radius.item))
                    .overlay(RoundedRectangle(cornerRadius: CaperTheme.Radius.item).strokeBorder(CaperTheme.border, lineWidth: 1))
                }
                .buttonStyle(.plain)
            }
        }
        .padding(.leading, 10).padding(.trailing, 6).padding(.vertical, isJoin ? 5 : 8)
        // Recessed concentric quote card (12pt radius inside 20pt composer shell; no side stripe).
        .background(CaperTheme.conversation, in: RoundedRectangle(cornerRadius: CaperTheme.Radius.composer - 8))
        .overlay(RoundedRectangle(cornerRadius: CaperTheme.Radius.composer - 8).strokeBorder(CaperTheme.border, lineWidth: 1))
        .padding(8)
        .background(CaperTheme.composer, in: RoundedRectangle(cornerRadius: CaperTheme.Radius.composer))
        .overlay(RoundedRectangle(cornerRadius: CaperTheme.Radius.composer).strokeBorder(CaperTheme.border, lineWidth: 1))
        .font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted)
    }
}

#if os(iOS)
struct PendingMessageRow: View {
    let pending: PendingMessage; let author: ChatAuthor?; let error: String?
    let rejected: Bool; let canEdit: Bool
    var chat: ChatModel? = nil
    var uploadFailed = false
    /// Under the author's own previous row: no avatar or name, as `MessageRow`.
    var grouped = false
    let retry: () -> Void; let edit: () -> Void; let dismiss: () -> Void
    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
        if let reference = pending.replyTo, let chat { NativeReplyContext(reference: reference, motionKey: pending.id, chat: chat, replyGap: 5) }
        HStack(alignment: .top, spacing: 10) {
            if grouped {
                // Keep the avatar column empty; a clear name still reaches VoiceOver.
                Text(author?.name ?? "Guest").font(CaperTheme.font(10)).lineLimit(1)
                    .foregroundStyle(Color.clear).frame(width: 34)
            } else {
                Avatar(name: author?.name ?? "Guest", size: 34, avatarID: author?.avatarId, picture: author?.avatarPicture)
            }
            VStack(alignment: .leading, spacing: 4) {
                if !grouped {
                    HStack(alignment: .firstTextBaseline, spacing: 7) {
                        Text(author?.name ?? "Guest").font(CaperTheme.font(13, weight: .bold))
                        if author?.isAdmin == true { AdminBadge() }
                        if author?.isGuest == true { Text("GUEST").font(CaperTheme.font(9, weight: .bold)).foregroundStyle(CaperTheme.muted).padding(.horizontal, 5).overlay(RoundedRectangle(cornerRadius: CaperTheme.Radius.small).stroke(CaperTheme.border)) }
                    }
                }
                if !pending.text.isEmpty {
                    Text(pending.text).font(CaperTheme.font(14)).foregroundStyle(CaperTheme.muted)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                if !pending.attachments.isEmpty {
                    // Local copies until the server's signed URLs arrive.
                    MessageAttachmentsView(attachments: pending.attachments, chat: nil).opacity(0.7)
                }
                if let gif = pending.gif { MessageGifView(gif: gif).opacity(0.7) }
                // The composer's card, where the confirmed row draws it, so confirming keeps the height.
                MessageEmbedsView(embeds: pending.embeds)
                if let error {
                    VStack(alignment: .leading, spacing: 5) {
                        Text(uploadFailed ? error : "\(rejected ? "Not sent." : "May not have sent.") \(error)")
                        HStack(spacing: 12) {
                            if rejected {
                                // A GIF has no draft to return to.
                                if pending.gif == nil {
                                    Button("Edit", action: edit).disabled(!canEdit)
                                        .help(canEdit ? "" : "Clear your current draft to edit this message.")
                                }
                                Button("Dismiss", action: dismiss)
                            } else { Button(uploadFailed ? "Retry" : "Retry send", action: retry) }
                        }
                    }
                    .font(CaperTheme.font(11, weight: .medium)).foregroundStyle(CaperTheme.error)
                }
            }
        }
        }.frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 18).padding(.top, grouped ? 2 : 10).padding(.bottom, 10)
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("pending-message-\(pending.id)")
    }
}
#endif

struct ProfileView: View {
    @Bindable var model: AppModel
    @State private var username = ""
    @State private var displayName = ""
    @FocusState private var displayNameFocused: Bool
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 22) {
                Wordmark()
                Text("Set up your profile").font(CaperTheme.font(28, weight: .bold))
                    .fixedSize(horizontal: false, vertical: true).padding(.top, 20)
                CaperField(title: "Username", text: $username)
                    .submitLabel(.next).onSubmit { displayNameFocused = true }
                Text("Must be unique across Caper. 3–32 lowercase letters, numbers, or underscores.")
                    .font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted)
                CaperField(title: "Display name", text: $displayName, focus: $displayNameFocused)
                let nameError = ProfileValidation.hiddenCharacterError(displayName: displayName, saved: model.account?.displayName)
                Text(nameError ?? "This is what people see in conversations.")
                    .font(CaperTheme.font(12)).foregroundStyle(nameError == nil ? CaperTheme.muted : CaperTheme.error)
                if let error = model.error {
                    Text(error).font(CaperTheme.font(12)).foregroundStyle(CaperTheme.error)
                        .fixedSize(horizontal: false, vertical: true)
                }
                // The sign-in page's action style, as on web.
                Button { Task { await model.saveProfile(username: username, displayName: displayName) } } label: {
                    LoginActionLabel(title: "Finish setup", busyTitle: "Saving…", busy: model.busy)
                }
                    .buttonStyle(LoginActionButton(minWidth: 200))
                    .disabled(model.busy || ProfileValidation.error(username: username, displayName: displayName, saved: model.account?.displayName) != nil)
                    .accessibilityLabel(model.busy ? "Saving…" : "Finish setup")
                    .accessibilityIdentifier("profile-continue")
                    .frame(maxWidth: .infinity, alignment: .trailing)
                HStack {
                    Spacer()
                    Button("Log out") { Task { await model.logout() } }.buttonStyle(.plain)
                        .font(CaperTheme.font(13)).foregroundStyle(CaperTheme.muted).modifier(ControlHover())
                }
            }.padding(28).frame(maxWidth: 440).frame(maxWidth: .infinity)
        }.background(CaperTheme.blackout)
    }
}

#if os(macOS)
/// The macOS host supplies updater actions; shared views never launch processes.
public struct DesktopUpdateControls {
    public let isChecking: Bool
    public let canApply: Bool
    public let lastSuccessfulCheck: Date?
    public let installedVersion: String
    public let sourceRevision: String?
    public var commitURL: URL? {
        sourceRevision.flatMap { WhatsNewSnapshot.validRevision($0) ? URL(string: "https://github.com/joswayski/caper/commit/\($0)") : nil }
    }
    public let check: (@MainActor () -> Void)?
    public let review: (@MainActor () -> Void)?

    public init(isChecking: Bool = false, canApply: Bool = false,
                lastSuccessfulCheck: Date? = nil, installedVersion: String = "Installed: Development build",
                sourceRevision: String? = nil,
                check: (@MainActor () -> Void)? = nil, review: (@MainActor () -> Void)? = nil) {
        self.isChecking = isChecking
        self.canApply = canApply
        self.lastSuccessfulCheck = lastSuccessfulCheck
        self.installedVersion = installedVersion
        self.sourceRevision = sourceRevision
        self.check = check
        self.review = review
    }
}

private struct DesktopUpdatesKey: EnvironmentKey {
    static let defaultValue = DesktopUpdateControls()
}

extension EnvironmentValues {
    public var desktopUpdates: DesktopUpdateControls {
        get { self[DesktopUpdatesKey.self] }
        set { self[DesktopUpdatesKey.self] = newValue }
    }
}

#endif

#if os(iOS)
struct WorkspaceSheetView: View {
    let item: WorkspaceSheet
    @Bindable var model: AppModel
    /// Replaces this dialog with another, e.g. Create a space → Join with invite link.
    var show: (WorkspaceSheet) -> Void = { _ in }
    let close: () -> Void
    var body: some View {
        Group {
            switch item {
            case .login: EmptyView() // Presented full-screen by LoginPresentation.
            case .profile: ProfileSheet(model: model, close: close)
            case .createSpace: SpaceEditor(model: model, close: close, managing: false, joinInvite: { show(.joinInvite(nil)) })
            case .joinInvite(let opened): JoinInviteSheet(model: model, opened: opened, close: close)
            case .createChannel: ChannelEditor(model: model, channel: nil, close: close)
            case .newDirectMessage: NewDirectMessageSheet(model: model, close: close)
            case .invitePeople(let spaceID, let channelID):
                Group {
                    if model.can(Permission.createInvites), model.detail?.space.id == spaceID {
                        SpaceEditor(model: model, close: close, managing: true, inviteOnly: true, inviteChannelID: channelID)
                    }
                }
                .onChange(of: model.selectedSpaceID) { _, _ in close() }
                .onChange(of: model.can(Permission.createInvites)) { _, allowed in if !allowed { close() } }
            case .manageSpace: SpaceEditor(model: model, close: close, managing: true)
            case .manageChannel(let channel): ChannelEditor(model: model, channel: channel, close: close)
            case .invitation(let space): InvitationSheet(model: model, invitation: space, close: close)
            case .channelInvitation(let invitation): ChannelInvitationSheet(model: model, invitation: invitation, close: close)
            case .leaveSpace: ConfirmationSheet(title: "Leave \(model.detail?.space.name ?? "space")?", detail: "You will lose access to its channels and conversations. An owner can add you again later.", action: "Leave space", pendingLabel: "Leaving…", close: close) { try await model.leaveCurrentSpace() }
            case .audio: AudioPreferencesView(voice: model.voice, debugEnabled: model.account?.debugEnabled == true, close: close)
            case .connection: ScrollView { ConnectionDetailsView(voice: model.voice, close: close) }
            case .privacy: PrivacySheet(model: model, close: close)
            case .notifications: NotificationsSheet(model: model, close: close)
            // The SwiftUI comparison app opens no group or category dialogs or offers (fixture benchmark only).
            case .groupSettings, .createCategory, .editCategory, .officialSpace: EmptyView()
            case .createChannelIn: ChannelEditor(model: model, channel: nil, close: close)
            case .leaveGroup(let id):
                ConfirmationSheet(title: GroupDirect.leaveTitle(model.directMessages.first { $0.id == id }), detail: GroupDirect.leaveDetail,
                                  action: "Leave group", pendingLabel: "Leaving…", close: close) { try await model.leaveGroup(id: id) }
            case .diagnostics:
                VStack(alignment: .leading, spacing: 18) {
                    SheetHeader(title: "Audio diagnostics", detail: "Local processing counters", close: close)
                    ScrollView {
                        if model.account?.debugEnabled == true { AudioDiagnosticsView(voice: model.voice).padding(22) }
                    }
                }
            }
        }.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
    }
}
#endif

// MARK: Message requests and blocking

/// "Message requests" with a count of conversations, at the top of the DM
/// section. Requests never show unread dots or count toward unread.
private struct MessageRequestsRow: View {
    @Bindable var model: AppModel
    let narrow: Bool
    let rowHeight: CGFloat
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    var body: some View {
        let count = model.messageRequests.count
        Button { if !SwipeTapGuard.swiping { model.showingMessageRequests.toggle() } } label: {
            HStack(spacing: 9) {
                // Turns like the Channels chevron instead of swapping icons.
                CaperIcon(name: "chevron-down", size: 14)
                    .rotationEffect(.degrees(!narrow && model.showingMessageRequests ? 0 : -90))
                    .animation(reduceMotion ? nil : .easeOut(duration: 0.15), value: model.showingMessageRequests)
                    .frame(width: 24)
                Text("Message requests").lineLimit(1)
                Spacer()
                Text("\(count)").font(CaperTheme.font(10, weight: .bold)).foregroundStyle(CaperTheme.text)
                    .padding(.horizontal, 6).frame(minWidth: 20, minHeight: 18)
                    .background(CaperTheme.raised, in: Capsule())
                    .overlay(Capsule().stroke(CaperTheme.border))
            }.font(CaperTheme.font(13, weight: .medium)).foregroundStyle(CaperTheme.muted)
                .padding(.horizontal, 9).frame(height: rowHeight)
                .contentShape(Rectangle())
        }.buttonStyle(.plain).modifier(ControlHover())
            .accessibilityLabel("Message requests")
            .accessibilityValue("\(count) \(count == 1 ? "request" : "requests")")
            .accessibilityHint(narrow ? "Opens the list of requests" : model.showingMessageRequests ? "Collapses the list" : "Expands the list")
            .accessibilityIdentifier("message-requests")
    }
}

/// A row in the account panel, above the account row: Notifications with its
/// unread count, or the team's Feedback with the reports waiting for a reply.
#if os(iOS)
private struct AccountPanelRow: View {
    let symbol: String
    let title: String
    let count: Int
    /// Feedback's waiting count is a terracotta capsule; Notifications' is terracotta text.
    let capsule: Bool
    let selected: Bool
    let value: String
    let hint: String
    let identifier: String
    let action: () -> Void
    var body: some View {
        Button { if !SwipeTapGuard.swiping { action() } } label: {
            HStack(spacing: 9) {
                Image(systemName: symbol).foregroundStyle(CaperTheme.muted).frame(width: 24)
                Text(title).lineLimit(1)
                Spacer()
                if count > 0 {
                    if capsule {
                        Text("\(count)").font(CaperTheme.font(10, weight: .bold)).foregroundStyle(CaperTheme.text)
                            .padding(.horizontal, 6).frame(minWidth: 20, minHeight: 18)
                            .background(CaperTheme.terracotta, in: Capsule())
                    } else {
                        Text("\(count)").foregroundStyle(CaperTheme.terracotta)
                    }
                }
            }.font(CaperTheme.font(13, weight: .medium)).foregroundStyle(CaperTheme.text)
                .padding(.horizontal, 9).frame(minHeight: 36)
                .background(selected ? CaperTheme.terracotta.opacity(0.16) : Color.clear, in: RoundedRectangle(cornerRadius: CaperTheme.Radius.control))
                .contentShape(Rectangle())
        }.buttonStyle(.plain).modifier(ControlHover())
            .accessibilityLabel(title)
            .accessibilityValue([selected ? "Selected" : "", value].filter { !$0.isEmpty }.joined(separator: ", "))
            .accessibilityHint(hint)
            .accessibilityIdentifier(identifier)
    }
}
#endif

/// Pull to refresh for the pushed feedback inbox on phones.
private struct FeedbackPullToRefresh: ViewModifier {
    let enabled: Bool
    let refresh: () async -> Void
    @ViewBuilder func body(content: Content) -> some View {
        #if os(iOS)
        if enabled { content.refreshable { await refresh() } } else { content }
        #else
        content
        #endif
    }
}

/// The feedback team's inbox: nested under its row in a sidebar, or a pushed
/// page in Browse on narrow layouts. Newest first; a row visits its
/// conversation at the reported message, with its thread open. "Show
/// archived" switches it to the threads the team archived.
#if os(iOS)
struct FeedbackInboxList: View {
    @Bindable var model: AppModel
    let pushed: Bool
    private var archived: Bool { model.showingArchivedFeedback }
    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            if pushed {
                HStack(spacing: 6) {
                    Button { model.showingFeedback = false } label: {
                        HStack(spacing: 4) {
                            CaperIcon(name: "arrow-left", size: 16)
                            Text("Direct messages")
                        }.font(CaperTheme.font(12, weight: .bold)).foregroundStyle(CaperTheme.muted)
                            .frame(minHeight: 44).contentShape(Rectangle())
                    }.buttonStyle(.plain).modifier(ControlHover()).accessibilityIdentifier("feedback-back")
                    Spacer()
                }
                Text(archived ? FeedbackInbox.archivedTitle : FeedbackInbox.title)
                    .font(CaperTheme.font(15, weight: .bold)).padding(.bottom, 4)
                if !archived {
                    Text(FeedbackInbox.subtitle)
                        .font(CaperTheme.font(11)).foregroundStyle(CaperTheme.muted).padding(.bottom, 8)
                        .fixedSize(horizontal: false, vertical: true)
                }
            } else if archived {
                Text(FeedbackInbox.archivedTitle).font(CaperTheme.font(12, weight: .bold)).foregroundStyle(CaperTheme.muted)
                    .padding(.horizontal, 9).padding(.vertical, 4)
            }
            if let error = model.feedbackError {
                HStack(spacing: 8) {
                    Text(error).font(CaperTheme.font(12)).foregroundStyle(CaperTheme.error)
                    Button("Retry") { Task { await model.refreshFeedback() } }.buttonStyle(.plain)
                        .font(CaperTheme.font(12, weight: .bold)).foregroundStyle(CaperTheme.text).modifier(ControlHover())
                        .disabled(model.feedbackLoading)
                        .accessibilityIdentifier("feedback-retry")
                }.padding(.vertical, 6)
            }
            if model.feedbackReports.isEmpty {
                if !model.feedbackLoaded && model.feedbackLoading {
                    Text("Loading…").font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted).padding(.vertical, 8)
                } else if model.feedbackLoaded {
                    // Like an empty conversation: an interactive Squishy Caper over a heading and a muted line.
                    VStack(spacing: 4) {
                        SquishyCaperView { squishes, flings in
                            model.reportSquishes(squishes: squishes, flings: flings)
                        }
                        .frame(width: 108, height: 108)
                        Text(archived ? FeedbackInbox.archivedEmpty : FeedbackInbox.empty)
                            .font(CaperTheme.font(12, weight: .bold)).foregroundStyle(CaperTheme.text)
                        Text(archived ? FeedbackInbox.archivedEmptyNote : FeedbackInbox.emptyNote)
                            .font(CaperTheme.font(11)).foregroundStyle(CaperTheme.muted).multilineTextAlignment(.center)
                    }.frame(maxWidth: .infinity).padding(.vertical, 12).accessibilityIdentifier("feedback-empty")
                }
            }
            // Relative times stay current while the inbox is open.
            TimelineView(.everyMinute) { context in
                VStack(spacing: 2) {
                    ForEach(model.feedbackReports) { report in
                        FeedbackReportRow(model: model, report: report, pushed: pushed, archived: archived, now: context.date)
                    }
                }
            }
            if model.feedbackCursor != nil {
                Button(model.feedbackLoading ? "Loading…" : "Load older feedback") { Task { await model.loadMoreFeedback() } }
                    .buttonStyle(.plain).font(CaperTheme.font(11, weight: .medium)).foregroundStyle(CaperTheme.muted)
                    .frame(minHeight: 32).contentShape(Rectangle()).modifier(ControlHover())
                    .disabled(model.feedbackLoading)
                    .accessibilityIdentifier("feedback-load-older")
            }
            // Quiet, at the bottom: archived threads, and back.
            Button(archived ? FeedbackInbox.backToFeedback : FeedbackInbox.showArchived) {
                Task { await model.showArchivedFeedback(!archived) }
            }
                .buttonStyle(.plain).font(CaperTheme.font(11, weight: .medium)).foregroundStyle(CaperTheme.muted)
                .frame(minHeight: 44)
                .padding(.horizontal, pushed ? 0 : 9)
                .contentShape(Rectangle()).modifier(ControlHover())
                .accessibilityIdentifier("feedback-show-archived")
        }
        .padding(.horizontal, pushed ? 16 : 0).padding(.leading, pushed ? 0 : 16)
        .padding(.vertical, pushed ? 8 : 0)
        .frame(maxWidth: .infinity, alignment: .leading)
        // Refreshed each time it opens.
        .task { await model.refreshFeedback() }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("feedback-list")
    }
}
#endif

/// One report: who asked, where, what, when, and (in the inbox) whether the
/// team answered. Archive (Restore in the archived list) is a hover button
/// on macOS and a context menu (press and hold on iPhone) everywhere.
#if os(iOS)
private struct FeedbackReportRow: View {
    @Bindable var model: AppModel
    let report: FeedbackReport
    let pushed: Bool
    let archived: Bool
    let now: Date
    private var selected: Bool { model.visit?.channelID == report.channel.id && model.visit?.reportID == report.messageId }
    private var actionLabel: String { archived ? FeedbackInbox.restore : FeedbackInbox.archiveLabel(report) }
    private func toggleArchive() {
        Task { await model.setFeedbackArchived(report, archived: !archived) }
    }
    var body: some View {
        HStack(alignment: .top, spacing: 2) {
            rowButton
        }
        .contextMenu {
            Button(action: toggleArchive) {
                Label { Text(actionLabel) } icon: { caperMenuIcon(archived ? "archive-restore" : "archive") }
            }
        }
    }
    private var rowButton: some View {
        let preview = FeedbackInbox.preview(report)
        return Button { Task { await model.openFeedback(report) } } label: {
            HStack(alignment: .top, spacing: 9) {
                Avatar(name: report.reporter.displayName, size: pushed ? 32 : 22, avatarID: report.reporter.avatarId, picture: report.reporter.avatarPicture)
                VStack(alignment: .leading, spacing: 2) {
                    HStack(alignment: .firstTextBaseline, spacing: 6) {
                        Text(report.reporter.displayName).font(CaperTheme.font(13, weight: .medium))
                            .foregroundStyle(CaperTheme.text).lineLimit(1)
                        Spacer(minLength: 4)
                        Text(FeedbackInbox.relativeTime(report.createdAt, now: now)).font(CaperTheme.font(10))
                            .foregroundStyle(CaperTheme.muted).fixedSize()
                    }
                    Text(FeedbackInbox.location(report)).font(CaperTheme.font(11)).foregroundStyle(CaperTheme.muted).lineLimit(1)
                    if !preview.isEmpty {
                        Text(preview).font(CaperTheme.font(12)).foregroundStyle(CaperTheme.text).lineLimit(2)
                            .multilineTextAlignment(.leading)
                    }
                    if !archived {
                        Text(FeedbackInbox.status(report)).font(CaperTheme.font(10, weight: .bold))
                            .foregroundStyle(report.answered ? CaperTheme.muted : CaperTheme.terracottaBright)
                    }
                }
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 9).padding(.vertical, 6)
            .frame(maxWidth: .infinity, alignment: .leading)
            .frame(minHeight: 44)
            .background(selected ? CaperTheme.terracotta.opacity(0.16) : Color.clear)
            .clipShape(RoundedRectangle(cornerRadius: CaperTheme.Radius.control))
            .contentShape(Rectangle())
        }.buttonStyle(.plain).modifier(ControlHover())
            .accessibilityLabel(FeedbackInbox.accessibilityLabel(report, now: now, archived: archived))
            .accessibilityValue(selected ? "Selected" : "")
            .accessibilityIdentifier("feedback-report-\(report.id)")
            .accessibilityAction(named: Text(actionLabel), toggleArchive)
    }
}
#endif

/// Marks a Caper admin's (feedback team member's) message, in the pin gold
/// with a soft glow. The server stamps it, so a look-alike name can't claim it.
struct AdminBadge: View {
    var body: some View {
        Text("ADMIN").font(CaperTheme.font(9, weight: .bold)).foregroundStyle(CaperTheme.pinGold)
            .padding(.horizontal, 5)
            .background(CaperTheme.pinGold.opacity(0.1), in: RoundedRectangle(cornerRadius: CaperTheme.Radius.small))
            .overlay(RoundedRectangle(cornerRadius: CaperTheme.Radius.small).stroke(CaperTheme.pinGold.opacity(0.55)))
            .shadow(color: CaperTheme.pinGold.opacity(0.45), radius: 4)
            .accessibilityLabel("Admin")
    }
}

/// Incoming requests: nested under the row in a sidebar, or a pushed page on
/// narrow layouts. Opening one reads it by id and never accepts it.
#if os(iOS)
struct MessageRequestsList: View {
    @Bindable var model: AppModel
    let pushed: Bool
    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            if pushed {
                HStack(spacing: 6) {
                    Button { model.showingMessageRequests = false } label: {
                        HStack(spacing: 4) {
                            CaperIcon(name: "arrow-left", size: 16)
                            Text("Direct messages")
                        }.font(CaperTheme.font(12, weight: .bold)).foregroundStyle(CaperTheme.muted)
                            .frame(minHeight: 44).contentShape(Rectangle())
                    }.buttonStyle(.plain).modifier(ControlHover()).accessibilityIdentifier("message-requests-back")
                    Spacer()
                }
                Text("Message requests").font(CaperTheme.font(15, weight: .bold)).padding(.bottom, 4)
                Text("People who want to message you. Accept to reply.")
                    .font(CaperTheme.font(11)).foregroundStyle(CaperTheme.muted).padding(.bottom, 8)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if model.messageRequests.isEmpty {
                Text("No message requests.").font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted).padding(.vertical, 8)
            }
            ForEach(model.messageRequests.filter { $0.peer != nil }) { request in
                let selected = model.selectedDirectMessageID == request.id
                let peer = request.peer
                Button { Task { await model.select(directMessage: request) } } label: {
                    HStack(spacing: 9) {
                        Avatar(name: request.title, size: pushed ? 32 : 22, avatarID: peer?.avatarId, picture: peer?.avatarPicture)
                        VStack(alignment: .leading, spacing: 1) {
                            Text(request.title).font(CaperTheme.font(13, weight: .medium)).lineLimit(1)
                            Text("@\(peer?.username ?? "")").font(CaperTheme.font(11)).foregroundStyle(CaperTheme.muted).lineLimit(1)
                        }
                        Spacer(minLength: 0)
                    }.foregroundStyle(selected ? CaperTheme.text : CaperTheme.muted)
                        .padding(.horizontal, 9).padding(.vertical, 5)
                        .frame(minHeight: 44)
                        .background(selected ? CaperTheme.terracotta.opacity(0.16) : Color.clear)
                        .clipShape(RoundedRectangle(cornerRadius: CaperTheme.Radius.control))
                        .contentShape(Rectangle())
                }.buttonStyle(.plain)
                    .modifier(NavigationPrefetchModifier { model.prefetch(directMessage: request) })
                    .accessibilityLabel("\(request.title), @\(peer?.username ?? "")")
                    .accessibilityValue(selected ? "Selected" : "")
                    .accessibilityIdentifier("message-request-\(request.id)")
            }
        }
        .padding(.horizontal, pushed ? 16 : 0).padding(.leading, pushed ? 0 : 16)
        .padding(.vertical, pushed ? 8 : 0)
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("message-requests-list")
    }
}
#endif

/// Replaces the composer in an incoming request.
struct MessageRequestBar: View {
    @Bindable var model: AppModel
    let conversation: DirectMessageConversation
    /// The request's sender: requests are always two-person DMs.
    let peer: DirectMessagePeer
    let block: () -> Void
    @State private var pending: String?
    @State private var error: String?
    var body: some View {
        let prompt = MessageRequests.prompt(for: peer)
        VStack(alignment: .leading, spacing: 10) {
            (Text(prompt.name).font(CaperTheme.font(13, weight: .bold)) + Text(prompt.detail).font(CaperTheme.font(13)))
                .foregroundStyle(CaperTheme.text).fixedSize(horizontal: false, vertical: true)
                .accessibilityIdentifier("message-request-prompt")
            HStack(spacing: 8) {
                Button(pending == "accept" ? "Accepting…" : "Accept") { run("accept") { try await model.acceptRequest(conversation) } }
                    .buttonStyle(CaperPrimaryButton()).frame(maxWidth: 160)
                    .accessibilityIdentifier("message-request-accept")
                Button(pending == "decline" ? "Declining…" : "Decline") { run("decline") { try await model.declineRequest(conversation) } }
                    .buttonStyle(CaperSecondaryButton(minHeight: 42))
                    .accessibilityIdentifier("message-request-decline")
                if peer.canBlock {
                    Button("Block", role: .destructive, action: block).buttonStyle(CaperSecondaryButton(minHeight: 42))
                        .accessibilityIdentifier("message-request-block")
                }
                Spacer(minLength: 0)
            }.disabled(pending != nil)
            if let error {
                Text(error).font(CaperTheme.font(12)).foregroundStyle(CaperTheme.error)
                    .accessibilityIdentifier("message-request-error")
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("message-request-bar")
    }

    private func run(_ action: String, _ operation: @escaping @MainActor () async throws -> Void) {
        pending = action; error = nil
        Task { @MainActor in
            do { try await operation() } catch { self.error = FriendlyError.message(for: error) }
            pending = nil
        }
    }
}

/// Replaces the composer in a DM whose peer you blocked.
struct BlockedConversationBar: View {
    let peer: DirectMessagePeer
    let unblock: () -> Void
    var body: some View {
        HStack(spacing: 10) {
            Text(MessageRequests.blockedNotice(for: peer)).font(CaperTheme.font(13)).foregroundStyle(CaperTheme.muted)
            Spacer(minLength: 0)
            Button("Unblock", action: unblock).buttonStyle(CaperSecondaryButton())
                .accessibilityIdentifier("dm-blocked-unblock")
        }
        .frame(maxWidth: .infinity, minHeight: 42, alignment: .leading)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("dm-blocked-bar")
    }
}

/// (Ban icon) "2 blocked messages — Show": a run of blocked authors' messages.
private struct BlockedRunRow: View {
    let run: BlockedRun
    let toggle: () -> Void
    var body: some View {
        HStack(spacing: 6) {
            CaperIcon(name: "ban", size: 16).foregroundStyle(CaperTheme.muted)
            Text("\(run.label) —").font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted)
                .accessibilityHidden(true)
            Button(run.revealed ? "Hide" : "Show", action: toggle).buttonStyle(.plain)
                .font(CaperTheme.font(12, weight: .bold)).foregroundStyle(CaperTheme.terracottaBright)
                .frame(minHeight: 32).contentShape(Rectangle())
                .modifier(ControlPointer())
                .accessibilityLabel("\(run.revealed ? "Hide" : "Show") \(run.label)")
                .accessibilityIdentifier("blocked-run-toggle")
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 18).padding(.vertical, 4)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("blocked-run-\(run.messages.first?.id ?? "")")
    }
}

/// "Block Alex?" before any block. Unblocking needs no confirmation.
struct BlockConfirmation: ViewModifier {
    @Binding var target: BlockTarget?
    let block: (BlockTarget) async -> Void
    func body(content: Content) -> some View {
        content.alert(target?.confirmationTitle ?? "Block?",
                      isPresented: Binding(get: { target != nil }, set: { if !$0 { target = nil } }),
                      presenting: target) { target in
            Button("Block", role: .destructive) { Task { await block(target) } }
            Button("Cancel", role: .cancel) {}
        } message: { _ in
            Text(BlockTarget.confirmationMessage)
        }
    }
}

/// Clickable miniature app preview card for choosing Obsidian (Dark) or Paper (Light).
private struct ThemePresetCardView: View {
    let preset: CaperThemeDocument
    let selected: Bool
    let action: () -> Void

    private var frameColor: Color { CaperThemeStore.color(fromHex: preset.surfaces.frame) ?? CaperTheme.blackout }
    private var sidebarColor: Color { CaperThemeStore.color(fromHex: preset.surfaces.sidebar) ?? frameColor }
    private var convoColor: Color { CaperThemeStore.color(fromHex: preset.surfaces.conversation) ?? frameColor }
    private var brandColor: Color { CaperThemeStore.color(fromHex: preset.brand.caper) ?? CaperTheme.terracotta }
    private var primaryText: Color { CaperThemeStore.color(fromHex: preset.text.primary) ?? CaperTheme.text }
    private var mutedText: Color { CaperThemeStore.color(fromHex: preset.text.muted) ?? CaperTheme.muted }
    private var actionColor: Color { CaperThemeStore.color(fromHex: preset.action.primary) ?? primaryText }

    var body: some View {
        Button(action: action) {
            VStack(alignment: .leading, spacing: 10) {
                GeometryReader { proxy in
                    let innerW = max(0, proxy.size.width - 12)
                    let sidebarW = max(24, floor(innerW * 0.28))
                    HStack(spacing: 5) {
                        VStack(alignment: .leading, spacing: 4) {
                            Capsule().fill(brandColor.opacity(0.9)).frame(maxWidth: .infinity, maxHeight: 4.5).padding(.trailing, 4)
                            Capsule().fill(mutedText.opacity(0.72)).frame(maxWidth: .infinity, maxHeight: 4.5).padding(.trailing, 10)
                            Capsule().fill(mutedText.opacity(0.72)).frame(maxWidth: .infinity, maxHeight: 4.5).padding(.trailing, 6)
                            Spacer(minLength: 0)
                        }
                        .padding(5)
                        .frame(width: sidebarW)
                        .frame(maxHeight: .infinity)
                        .background(sidebarColor, in: RoundedRectangle(cornerRadius: CaperTheme.Radius.small))

                        VStack(alignment: .leading, spacing: 4) {
                            Capsule().fill(primaryText.opacity(0.78)).frame(maxWidth: .infinity, maxHeight: 4.5).padding(.trailing, 16)
                            Capsule().fill(mutedText.opacity(0.68)).frame(maxWidth: .infinity, maxHeight: 4.5).padding(.trailing, 32)
                            Spacer(minLength: 0)
                            HStack {
                                Spacer(minLength: 0)
                                Capsule().fill(actionColor).frame(width: 26, height: 8.5)
                            }
                        }
                        .padding(6)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                        .background(convoColor, in: RoundedRectangle(cornerRadius: CaperTheme.Radius.small))
                    }
                    .padding(6)
                }
                .frame(height: 54)
                .background(frameColor, in: RoundedRectangle(cornerRadius: CaperTheme.Radius.item))
                .overlay(RoundedRectangle(cornerRadius: CaperTheme.Radius.item).stroke(Color.gray.opacity(0.24), lineWidth: 1))

                HStack(spacing: 6) {
                    Text(preset.name)
                        .font(CaperTheme.font(13, weight: .bold))
                        .foregroundStyle(CaperTheme.text)
                    Spacer(minLength: 0)
                    Text(preset.isLight ? "Light" : "Dark")
                        .font(CaperTheme.font(11.5, weight: .medium))
                        .foregroundStyle(CaperTheme.muted)
                }
            }
            .padding(11)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(CaperTheme.raised, in: RoundedRectangle(cornerRadius: CaperTheme.Radius.card))
            .overlay(
                RoundedRectangle(cornerRadius: CaperTheme.Radius.card)
                    .stroke(selected ? CaperTheme.terracottaBright : CaperTheme.border, lineWidth: selected ? 1.5 : 1)
            )
            .overlay(
                RoundedRectangle(cornerRadius: CaperTheme.Radius.card + 1)
                    .stroke(selected ? CaperTheme.terracottaBright.opacity(0.26) : .clear, lineWidth: 3)
            )
        }
        .buttonStyle(.plain)
        .accessibilityLabel("\(preset.name) (\(preset.isLight ? "Light" : "Dark"))")
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

/// Account privacy: who can start a DM with you, blocked accounts, and how to delete your account.
private struct PrivacySheet: View {
    @Bindable var model: AppModel
    let close: () -> Void
    @State private var themeStore = CaperThemeStore.shared
    @State private var dateFormat = CaperDateFormatStore.shared
    @State private var unblocking: Set<String> = []
    @State private var unblockError: String?

    /// This device's date order, each choice showing today in it.
    private var dateFormatSection: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text("Date format").font(CaperTheme.font(13, weight: .bold)).padding(.top, 18).padding(.bottom, 8)
            ForEach(CaperDateFormat.allCases.filter { $0.isListed(selected: dateFormat.format) }) { option in
                let selected = dateFormat.format == option
                Button { dateFormat.select(option) } label: {
                    HStack(alignment: .top, spacing: 10) {
                        Image(systemName: selected ? "largecircle.fill.circle" : "circle")
                            .foregroundStyle(selected ? CaperTheme.terracottaBright : CaperTheme.muted)
                            .font(.system(size: 15)).padding(.top, 1)
                        VStack(alignment: .leading, spacing: 3) {
                            Text(option.title).font(CaperTheme.font(14)).foregroundStyle(CaperTheme.text)
                            if option == .auto {
                                Text(CaperDateFormat.automaticUsing()).font(CaperTheme.font(12, weight: .semibold))
                                    .foregroundStyle(CaperTheme.text)
                            }
                            Text(option.example()).font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted)
                            if option == .auto {
                                Text(CaperDateFormat.automaticNote).font(CaperTheme.font(11)).foregroundStyle(CaperTheme.muted)
                                    .fixedSize(horizontal: false, vertical: true)
                            }
                        }
                        Spacer(minLength: 0)
                    }.padding(.vertical, 10).frame(minHeight: 48).contentShape(Rectangle())
                }.buttonStyle(.plain)
                    .modifier(ControlPointer())
                    .accessibilityAddTraits(selected ? .isSelected : [])
                    .accessibilityIdentifier("date-format-\(option.rawValue)")
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Date format")
    }

    /// This device's clock, each choice showing 1:45 PM today in it.
    private var timeFormatSection: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text("Time format").font(CaperTheme.font(13, weight: .bold)).padding(.top, 18).padding(.bottom, 4)
            Text(CaperTimeFormat.settingsNote).font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted)
                .fixedSize(horizontal: false, vertical: true).padding(.bottom, 8)
            ForEach(CaperTimeFormat.allCases.filter { $0.isListed(selected: dateFormat.timeFormat) }) { option in
                let selected = dateFormat.timeFormat == option
                Button { dateFormat.selectTime(option) } label: {
                    HStack(alignment: .top, spacing: 10) {
                        Image(systemName: selected ? "largecircle.fill.circle" : "circle")
                            .foregroundStyle(selected ? CaperTheme.terracottaBright : CaperTheme.muted)
                            .font(.system(size: 15)).padding(.top, 1)
                        VStack(alignment: .leading, spacing: 3) {
                            Text(option.title).font(CaperTheme.font(14)).foregroundStyle(CaperTheme.text)
                            if option == .auto {
                                Text(CaperTimeFormat.automaticUsing()).font(CaperTheme.font(12, weight: .semibold))
                                    .foregroundStyle(CaperTheme.text)
                            }
                            Text(option.example()).font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted)
                            if option == .auto {
                                Text(CaperTimeFormat.automaticNote).font(CaperTheme.font(11)).foregroundStyle(CaperTheme.muted)
                                    .fixedSize(horizontal: false, vertical: true)
                            }
                        }
                        Spacer(minLength: 0)
                    }.padding(.vertical, 10).frame(minHeight: 48).contentShape(Rectangle())
                }.buttonStyle(.plain)
                    .modifier(ControlPointer())
                    .accessibilityAddTraits(selected ? .isSelected : [])
                    .accessibilityIdentifier("time-format-\(option.rawValue)")
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Time format")
    }

    var body: some View {
        VStack(spacing: 0) {
            SheetHeader(title: "Settings & Privacy", detail: "Appearance, message requests, and blocked accounts.", closeLabel: "Close privacy settings", close: close)
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    Text("Appearance").font(CaperTheme.font(13, weight: .bold))
                    Text("Choose how Caper looks on this device.")
                        .font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted)
                        .fixedSize(horizontal: false, vertical: true)
                    HStack(spacing: 10) {
                        ThemePresetCardView(
                            preset: .obsidian,
                            selected: themeStore.active.id != "paper"
                        ) {
                            themeStore.selectPreset("obsidian")
                        }
                        ThemePresetCardView(
                            preset: .paper,
                            selected: themeStore.active.id == "paper"
                        ) {
                            themeStore.selectPreset("paper")
                        }
                    }
                    dateFormatSection
                    timeFormatSection
                    Rectangle().fill(CaperTheme.border).frame(height: 1).padding(.vertical, 6)
                    Text("Who can message you").font(CaperTheme.font(13, weight: .bold))
                    VStack(spacing: 0) {
                        ForEach(DirectMessagePrivacy.allCases) { option in
                            let selected = model.directMessagePrivacy == option
                            Button { Task { await model.setDirectMessagePrivacy(option) } } label: {
                                HStack(alignment: .top, spacing: 10) {
                                    Image(systemName: selected ? "largecircle.fill.circle" : "circle")
                                        .foregroundStyle(selected ? CaperTheme.terracottaBright : CaperTheme.muted)
                                        .font(.system(size: 15)).padding(.top, 1)
                                    VStack(alignment: .leading, spacing: 3) {
                                        Text(option.title).font(CaperTheme.font(14)).foregroundStyle(CaperTheme.text)
                                        if let detail = option.detail {
                                            Text(detail).font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted)
                                                .fixedSize(horizontal: false, vertical: true)
                                        }
                                    }
                                    Spacer(minLength: 0)
                                }.padding(.vertical, 8).frame(minHeight: 44).contentShape(Rectangle())
                            }.buttonStyle(.plain).disabled(model.directMessagePrivacy == nil)
                                .modifier(ControlPointer())
                                .accessibilityAddTraits(selected ? .isSelected : [])
                                .accessibilityIdentifier("dm-privacy-\(option.rawValue)")
                        }
                    }
                    .accessibilityElement(children: .contain)
                    .accessibilityLabel("Who can message you")
                    if model.directMessagePrivacy == nil && model.privacyError == nil {
                        Text("Loading…").font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted)
                    }
                    if let error = model.privacyError {
                        Text(error).font(CaperTheme.font(12)).foregroundStyle(CaperTheme.error)
                            .accessibilityIdentifier("dm-privacy-error")
                    }
                    Rectangle().fill(CaperTheme.border).frame(height: 1).padding(.vertical, 6)
                    Text("Blocked accounts").font(CaperTheme.font(13, weight: .bold))
                    if model.blockedAccounts.isEmpty {
                        Text(model.blocksLoaded ? "You haven’t blocked anyone." : model.blocksError ?? "Loading…")
                            .font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted)
                            .accessibilityIdentifier("blocked-accounts-empty")
                    }
                    ForEach(model.blockedAccounts) { account in
                        HStack(spacing: 10) {
                            Avatar(name: account.displayName, size: 30, avatarID: account.avatarId, picture: account.avatarPicture)
                            VStack(alignment: .leading, spacing: 1) {
                                Text(account.displayName).font(CaperTheme.font(13, weight: .medium)).lineLimit(1)
                                if !account.username.isEmpty {
                                    Text("@\(account.username)").font(CaperTheme.font(11)).foregroundStyle(CaperTheme.muted).lineLimit(1)
                                }
                            }
                            Spacer(minLength: 0)
                            Button(unblocking.contains(account.id) ? "Unblocking…" : "Unblock") { unblock(account.id) }
                                .buttonStyle(CaperSecondaryButton()).disabled(unblocking.contains(account.id))
                                .accessibilityLabel("Unblock \(account.displayName)")
                                .accessibilityIdentifier("unblock-\(account.id)")
                        }.frame(minHeight: 44)
                            .accessibilityElement(children: .contain)
                            .accessibilityIdentifier("blocked-account-\(account.id)")
                    }
                    if let unblockError {
                        Text(unblockError).font(CaperTheme.font(12)).foregroundStyle(CaperTheme.error)
                    }
                    Rectangle().fill(CaperTheme.border).frame(height: 1).padding(.vertical, 6)
                    Link(destination: PrivacySettings.deleteAccountURL) {
                        HStack(spacing: 4) {
                            Text("Delete account").font(CaperTheme.font(13))
                            CaperIcon(name: "external-link", size: 12)
                        }
                    }
                    .buttonStyle(.plain).foregroundStyle(CaperTheme.error)
                    .frame(minHeight: 44).modifier(ControlPointer())
                    .accessibilityIdentifier("delete-account-link")
                }.padding(22).frame(maxWidth: .infinity, alignment: .leading)
            }
        }
        .background(CaperTheme.surface)
        .accessibilityIdentifier("privacy-settings")
        .task {
            await model.loadPrivacy()
            await model.refreshBlocks()
        }
    }

    private func unblock(_ id: String) {
        unblocking.insert(id); unblockError = nil
        Task { @MainActor in
            do { try await model.unblock(accountID: id) } catch { unblockError = FriendlyError.message(for: error) }
            unblocking.remove(id)
        }
    }
}

/// One radio choice in a settings sheet, like the DM privacy options.
private struct SettingsChoiceRow: View {
    let title: String
    let selected: Bool
    let action: () -> Void
    var body: some View {
        Button(action: action) {
            HStack(alignment: .top, spacing: 10) {
                Image(systemName: selected ? "largecircle.fill.circle" : "circle")
                    .foregroundStyle(selected ? CaperTheme.terracottaBright : CaperTheme.muted)
                    .font(.system(size: 15)).padding(.top, 1)
                Text(title).font(CaperTheme.font(14)).foregroundStyle(CaperTheme.text)
                Spacer(minLength: 0)
            }.padding(.vertical, 8).frame(minHeight: 44).contentShape(Rectangle())
        }.buttonStyle(.plain)
            // The pointing hand, like the DM privacy choices.
            .modifier(ControlPointer())
            .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

/// Account notifications: what notifies you, and on an iPhone with push
/// available, this phone's delivery and its on/off switch.
private struct NotificationsSheet: View {
    @Bindable var model: AppModel
    let close: () -> Void
    var body: some View {
        VStack(spacing: 0) {
            SheetHeader(title: NotificationLabels.notifications, detail: "Choose when and how Caper notifies you.",
                        closeLabel: "Close notification settings", close: close)
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    levelSection
                    Toggle("When a voice call starts in a space", isOn: Binding(
                        get: { model.notificationSettings?.voiceStarted ?? true },
                        set: { enabled in Task { await model.setVoiceStartedNotifications(enabled) } }))
                        .disabled(model.notificationSettings == nil)
                    if model.doNotDisturb != nil { pausedNote }
                    if model.pushAvailable { phoneSection }
                    status
                }.padding(22).frame(maxWidth: .infinity, alignment: .leading)
            }
        }
        .background(CaperTheme.surface)
        .accessibilityIdentifier("notification-settings")
        .task { await model.loadNotificationSettings() }
    }

    private var levelSection: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(NotificationLabels.notifyMeAbout).font(CaperTheme.font(13, weight: .bold)).padding(.bottom, 6)
            if model.doNotDisturb != nil { pausedNote }
            ForEach(NotificationLevel.allCases) { level in
                SettingsChoiceRow(title: level.accountTitle, selected: model.notificationSettings?.level == level) {
                    Task { await model.setAccountNotificationLevel(level) }
                }
                .disabled(model.notificationSettings == nil)
                .accessibilityIdentifier("notify-level-\(level.rawValue)")
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(NotificationLabels.notifyMeAbout)
    }

    /// Do Not Disturb overrides these while on; they still save for when it ends.
    private var pausedNote: some View {
        Text(DoNotDisturbLabels.pausedNote).font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted)
    }

    private var phoneSection: some View {
        VStack(alignment: .leading, spacing: 0) {
            Rectangle().fill(CaperTheme.border).frame(height: 1).padding(.bottom, 14)
            Text(NotificationLabels.sendToThisPhone).font(CaperTheme.font(13, weight: .bold)).padding(.bottom, 6)
            ForEach(MobilePushPolicy.allCases) { policy in
                SettingsChoiceRow(title: policy.title, selected: model.notificationSettings?.mobile == policy) {
                    Task { await model.setMobilePushPolicy(policy) }
                }
                .disabled(model.notificationSettings == nil)
                .accessibilityIdentifier("notify-mobile-\(policy.rawValue)")
            }
            Toggle("Notifications on this phone", isOn: pushBinding)
                .font(CaperTheme.font(14)).padding(.top, 8)
                .accessibilityIdentifier("push-opt-in")
        }
        .accessibilityElement(children: .contain)
    }

    /// The existing per-device opt-in (permission prompt and APNs registration).
    private var pushBinding: Binding<Bool> {
        Binding(get: { model.pushEnabled }, set: { value in Task { await model.changePushEnabled(value) } })
    }

    @ViewBuilder private var status: some View {
        if let error = model.notificationError ?? model.notificationsLoadError {
            Text(error).font(CaperTheme.font(12)).foregroundStyle(CaperTheme.error)
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityIdentifier("notification-settings-error")
        } else if model.notificationSettings == nil {
            Text("Loading…").font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted)
        }
    }
}

#if os(iOS)
struct NewDirectMessageSheet: View {
    @Bindable var model: AppModel
    let close: () -> Void
    @State private var username = ""
    @State private var pending = false
    @State private var error: String?
    @State private var resolved: Person?
    @FocusState private var usernameFocused: Bool
    @State private var suggestions = PeopleSuggestionState()
    private var candidates: [MentionCandidate] { PeopleSuggestions.directMessage(people: model.people, accountID: model.account?.id) }
    private var recipientName: String? { resolved?.displayName ?? candidates.first(where: { $0.username == username })?.displayName }
    private var validUsername: Bool { username.range(of: "^[a-z0-9_]{3,32}$", options: .regularExpression) != nil }
    private var actionLabel: String { recipientName == nil ? "Find person" : "Open conversation" }
    private var pendingLabel: String { recipientName == nil ? "Finding…" : "Opening…" }
    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            SheetHeader(title: "New direct message", detail: "Enter an account’s exact username.", closeDisabled: pending, close: close)
            let choices = suggestions.choices(text: username, candidates: candidates, enabled: !pending)
            VStack(alignment: .leading, spacing: 6) {
                TextField("Exact username", text: Binding(get: { username }, set: { if !pending { username = ProfileValidation.normalizeUsername($0) } })).textFieldStyle(.roundedBorder)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    // Not disabled while pending: the binding already ignores edits,
                    // and disabling drops focus, so the iPhone keyboard closed and
                    // the dialog jumped as a lookup or refusal came back.
                    .focused($usernameFocused)
                    .onChange(of: username) { _, _ in error = nil; resolved = nil }
                    // Return only picks a suggestion; the button starts the conversation.
                    .onSubmit(pickHighlighted)
                    .modifier(PeopleSuggestionKeys(text: username, count: choices.count, state: $suggestions))
                    .accessibilityIdentifier("dm-username")
                if !choices.isEmpty {
                    PeopleSuggestionList(choices: choices, state: suggestions, identifier: "dm-username-suggestions", pick: pick)
                }
            }
            // The frame keeps the error's space; iOS still exposes a transparent
            // placeholder to accessibility, so the text exists only with an error.
            ZStack(alignment: .leading) {
                if let error {
                    Text(error).font(CaperTheme.font(12)).foregroundStyle(CaperTheme.error)
                        .fixedSize(horizontal: false, vertical: true)
                        .accessibilityIdentifier("dm-create-error")
                } else if let recipientName {
                    HStack(spacing: 8) {
                        if let person = resolved ?? model.people?.first(where: { $0.username == username }) {
                            Avatar(name: person.displayName, size: 20, avatarID: person.avatarId, picture: person.avatarPicture)
                                .accessibilityHidden(true)
                        }
                        Text("\(recipientName) (@\(resolved?.username ?? username))")
                            .font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted)
                    }
                }
            }
            .frame(maxWidth: .infinity, minHeight: 48, alignment: .leading)
            HStack {
                Spacer()
                Button(action: start) {
                    Text("Open conversation").hidden().overlay { Text(pending ? pendingLabel : actionLabel) }
                }
                // The primary action stays neutral until a valid username is entered.
                .buttonStyle(CaperPrimaryButton()).frame(width: 180)
                .disabled(pending || !validUsername)
                .accessibilityLabel(pending ? pendingLabel : actionLabel)
                .accessibilityIdentifier("dm-create-submit")
            }
        }.padding(22).onAppear { usernameFocused = true }
            // Suggestions; a refresh keeps the previous list until it lands.
            .task { await model.refreshPeople() }
            .interactiveDismissDisabled(pending).preference(key: DialogDismissDisabled.self, value: pending)
    }
    private func pickHighlighted() {
        let choices = suggestions.choices(text: username, candidates: candidates, enabled: !pending)
        if let choice = suggestions.highlightedChoice(in: choices) { pick(choice) }
    }
    /// Fills in the exact username without opening the conversation; the list
    /// stays closed until it is edited.
    private func pick(_ candidate: MentionCandidate) {
        guard !pending else { return }
        username = candidate.username
        suggestions.close(for: username)
    }
    private func start() {
        guard !pending, validUsername else { return }
        let submitted = resolved?.username ?? username
        let opening = recipientName != nil
        pending = true; error = nil
        Task {
            defer { pending = false }
            do {
                if opening {
                    if try await model.createDirectMessage(username: submitted) { close() }
                    else { error = "Couldn’t open that conversation." }
                } else {
                    resolved = try await model.lookupDirectPerson(username: submitted)
                }
            } catch { self.error = FriendlyError.message(for: error) }
        }
    }
}
#endif

private struct ChannelInvitationSheet: View {
    @Bindable var model: AppModel
    let invitation: ChannelInvitation
    let close: () -> Void
    @State private var pending = false
    @State private var error: String?
    var body: some View {
        VStack(spacing: 0) {
            SheetHeader(title: "Private channel invitation", detail: "#\(invitation.channel.name)", closeDisabled: pending, close: { if !pending { close() } })
            VStack(alignment: .leading, spacing: 14) {
                Text("\(invitation.inviter.displayName) (@\(invitation.inviter.username)) invited you to private channel #\(invitation.channel.name).")
                    .font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted)
                if let error { Text(error).font(CaperTheme.font(12)).foregroundStyle(CaperTheme.error) }
                HStack {
                    Spacer()
                    Button("Decline") { run { try await model.declineChannelInvitation(invitation) } }.buttonStyle(CaperSecondaryButton(minHeight: 42))
                    // A compact Accept: the primary style otherwise stretches across the dialog.
                    Button("Accept") { run { try await model.acceptChannelInvitation(invitation) } }.buttonStyle(CaperPrimaryButton()).frame(width: 120)
                }.disabled(pending)
            }.padding(22)
        }.background(CaperTheme.surface)
            // Like InvitationSheet: no backdrop or Escape dismissal while the answer is sent.
            .interactiveDismissDisabled(pending).preference(key: DialogDismissDisabled.self, value: pending)
    }
    private func run(_ action: @escaping () async throws -> Void) {
        guard !pending else { return }; pending = true; error = nil
        Task { do { try await action(); close() } catch { self.error = FriendlyError.message(for: error) }; pending = false }
    }
}

private struct SheetHeader: View {
    let title: String; var detail: String?; var closeLabel = "Close"; var titleIcon: Image? = nil
    /// A request is running: closing now could still navigate when it completes.
    var closeDisabled = false
    let close: () -> Void
    var body: some View {
        HStack(alignment: .top) {
            VStack(alignment: .leading, spacing: 6) {
                HStack(spacing: 12) {
                    if let titleIcon { titleIcon.resizable().interpolation(.high).frame(width: 32, height: 32).accessibilityHidden(true) }
                    Text(title).font(CaperTheme.font(20, weight: .bold))
                }
                if let detail { Text(detail).font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted) }
            }
            Spacer()
            Button(action: close) { CaperIcon(name: "x") }.buttonStyle(SidebarIconButton()).disabled(closeDisabled).accessibilityLabel(closeLabel)
                .keyboardShortcut(.cancelAction)
                // Centred on the title's line: laid out at that line's height, while
                // the 44pt iPhone target extends evenly into the header's padding.
                .frame(height: titleIcon == nil ? 27 : 32)
        }.padding(22).overlay(alignment: .bottom) { Rectangle().fill(CaperTheme.border).frame(height: 1) }
    }
}

#if os(iOS)
private struct LoginPage: View {
    @Bindable var model: AppModel
    let close: () -> Void
    @State private var email = ""
    @State private var code = ""
    @FocusState private var emailFocused: Bool
    @FocusState private var codeFocused: Bool
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                Wordmark(clicker: model).padding(.bottom, 58)
                Text(model.challengeID == nil ? "Welcome to Caper" : "Check your email.")
                    .font(CaperTheme.font(52, weight: .black)).tracking(-2.5).padding(.bottom, 4)
                Text(model.challengeID == nil ? "Enter your email to sign in or create an account." : "We sent a 6-character code to \(email.trimmingCharacters(in: .whitespacesAndNewlines)). It expires in 10 minutes.")
                    .font(CaperTheme.font(16)).foregroundStyle(CaperTheme.muted).lineSpacing(7).padding(.bottom, 20)
                if model.challengeID == nil {
                    CaperField(title: "Email address", text: input($email, clearsError: true), placeholder: "you@example.com", focus: $emailFocused)
                        .submitLabel(.send).onSubmit(submitEmail)
                    if let error = model.error { LoginError(message: error).padding(.top, 18) }
                    Button(action: submitEmail) { actionLabel("Email me a code", busy: "Sending…") }
                        .buttonStyle(LoginActionButton(minWidth: 200)).disabled(model.busy || email.isEmpty)
                        .accessibilityLabel(model.busy ? "Sending…" : "Email me a code")
                        .frame(maxWidth: .infinity, alignment: .trailing).padding(.top, 12)
                } else {
                    // An exhausted code keeps its error; a new code re-enables the field.
                    CaperField(title: "Sign-in code", text: input($code, clearsError: model.loginAttemptsRemaining != 0), placeholder: "e.g. ABC234", focus: $codeFocused)
                        .disabled(model.loginAttemptsRemaining == 0)
                        .onChange(of: code) { _, value in
                            // A keystroke during a request is put back by `input`, not filtered into the code.
                            guard !model.busy else { return }
                            // Web accepts the unambiguous code alphabet only, uppercased, six characters.
                            let filtered = NativePresentation.signInCode(value)
                            guard filtered != value else { return }
                            code = filtered
                        }
                    if let error = model.error { LoginError(message: error).padding(.top, 18) }
                    if model.loginAttemptsRemaining == 1 {
                        Text("One try left — double-check your code before continuing.").font(CaperTheme.font(14, weight: .bold)).padding(.top, 12)
                    }
                    if let notice = model.codeNotice, model.error == nil {
                        Text(notice).font(CaperTheme.font(14)).foregroundStyle(CaperTheme.muted)
                            .fixedSize(horizontal: false, vertical: true).padding(.top, 12)
                            .accessibilityIdentifier("login-code-resent")
                    }
                    if model.loginAttemptsRemaining == 0 {
                        // Also a resend: it counts toward the limit and starts the wait. While
                        // no more codes can be requested, only the note below remains.
                        TimelineView(.periodic(from: model.codeSentAt ?? .now, by: 1)) { context in
                            if resendState(at: context.date).allowed {
                                Button { code = ""; sendNewCode() } label: { actionLabel("Email me a new code", busy: "Sending…") }
                                    .buttonStyle(LoginActionButton(minWidth: 232)).disabled(model.busy)
                                    .accessibilityLabel(model.busy ? "Sending…" : "Email me a new code")
                                    .frame(maxWidth: .infinity, alignment: .trailing).padding(.top, 12)
                            }
                        }
                    } else {
                        Button { Task { await model.verify(code: code); if model.account != nil && model.phase != .onboarding { close() } } } label: {
                            actionLabel("Continue", busy: "Checking…")
                        }.buttonStyle(LoginActionButton(minWidth: 200)).disabled(model.busy || code.count != 6)
                            .accessibilityLabel(model.busy ? "Checking…" : "Continue")
                            .frame(maxWidth: .infinity, alignment: .trailing).padding(.top, 12)
                    }
                    // Side by side when they fit; otherwise Resend code goes below.
                    ViewThatFits(in: .horizontal) {
                        HStack(alignment: .firstTextBaseline, spacing: 24) { differentEmailButton; resendButton }
                        VStack(alignment: .leading, spacing: 14) { differentEmailButton; resendButton }
                    }.padding(.top, 18)
                    if model.resendsRemaining <= 0 {
                        // In place of Resend code until the server's wait ends.
                        TimelineView(.periodic(from: model.codeSentAt ?? .now, by: 1)) { context in
                            if let note = resendState(at: context.date).note {
                                Text(note).foregroundStyle(CaperTheme.muted).monospacedDigit()
                                    .fixedSize(horizontal: false, vertical: true).padding(.top, 14)
                                    .accessibilityIdentifier("login-resend-limit")
                            }
                        }
                    }
                }
            }
            .frame(maxWidth: 440)
            .padding(.horizontal, 20)
            .padding(.vertical, 32)
            .frame(maxWidth: .infinity, alignment: .center)
        }.background(CaperTheme.blackout.ignoresSafeArea())
            .textSelection(.enabled)
            // As on web, the current field is focused on each step and when a request ends.
            .onChange(of: model.busy) { _, busy in if !busy { focusField() } }
            .onChange(of: model.challengeID) { _, _ in if !model.busy { focusField() } }
    }

    private func submitEmail() {
        Task {
            guard !model.busy, !email.isEmpty, model.challengeID == nil else { return }
            await model.requestCode(email: email)
        }
    }

    private func focusField() {
        if model.challengeID == nil { emailFocused = true }
        else if model.loginAttemptsRemaining != 0 { codeFocused = true }
    }

    /// The label, then an arrow; while a request runs, a spinner and the pending label.
    private func actionLabel(_ title: String, busy: String) -> some View {
        LoginActionLabel(title: title, busyTitle: busy, busy: model.busy)
    }

    private var differentEmailButton: some View {
        Button("Use a different email") { model.challengeID = nil; model.error = nil }
            .buttonStyle(.plain).foregroundStyle(CaperTheme.muted).modifier(ControlHover()).disabled(model.busy)
    }

    private func resendState(at date: Date) -> (label: String, enabled: Bool, allowed: Bool, note: String?, waiting: Bool) {
        NativePresentation.resend(availableAt: model.resendAvailableAt, resendsRemaining: model.resendsRemaining, now: date)
    }

    /// Web's Resend code: unavailable for a minute after each code, with an
    /// m:ss countdown, and at most two resends per email entry; after the last,
    /// the note below replaces it until the server's wait ends. Hidden once
    /// the code's attempts are used up, where Email me a new code does the same.
    @ViewBuilder private var resendButton: some View {
        if model.loginAttemptsRemaining != 0 {
            TimelineView(.periodic(from: model.codeSentAt ?? .now, by: 1)) { context in
                let state = resendState(at: context.date)
                if state.allowed {
                    Button(action: sendNewCode) {
                        // Sized for the countdown, so the row never re-wraps as it ticks.
                        ZStack(alignment: .leading) {
                            Text(CodeResend.label(secondsRemaining: 60)).hidden()
                            Text(state.label)
                        }.monospacedDigit()
                    }
                    .buttonStyle(.plain).foregroundStyle(CaperTheme.muted).modifier(ControlHover())
                    .disabled(model.busy || !state.enabled)
                    .accessibilityLabel(state.label)
                    .accessibilityIdentifier("login-resend-code")
                }
            }
        }
    }

    /// Requests another code for the same email, as the first request did.
    private func sendNewCode() {
        guard !model.busy, model.challengeID != nil, resendState(at: .now).allowed else { return }
        let sent = model.codesSent
        Task {
            // On success the model switches to the new challenge and resets attempts.
            await model.requestCode(email: email)
            // Errors keep the sign-in mapping; focus returns to the code field when the request ends.
            guard model.codesSent > sent, model.challengeID != nil, model.error == nil else { return }
            code = ""
        }
    }

    /// While a request runs, a field keeps focus but takes no edits, like web's
    /// read-only input: disabling it dropped focus, so a retry needed another
    /// click or tap. A rejected keystroke is written and put back next turn so
    /// the field redraws with the kept text. Other edits clear the last error.
    private func input(_ text: Binding<String>, clearsError: Bool) -> Binding<String> {
        Binding(get: { text.wrappedValue }, set: { value in
            guard value != text.wrappedValue else { return }
            let kept = text.wrappedValue
            text.wrappedValue = value
            if model.busy { DispatchQueue.main.async { text.wrappedValue = kept } }
            else if clearsError, model.error != nil { model.error = nil }
        })
    }
}
#endif

private struct LoginError: View {
    let message: String
    var body: some View {
        Text(message).font(CaperTheme.font(14)).foregroundStyle(CaperTheme.text).padding(.horizontal, 14)
            .frame(maxWidth: .infinity, minHeight: 50, alignment: .leading)
            .background(CaperTheme.surface, in: RoundedRectangle(cornerRadius: CaperTheme.Radius.control))
            .overlay(RoundedRectangle(cornerRadius: CaperTheme.Radius.control).stroke(CaperTheme.terracottaBright))
    }
}

/// Web's primary action on sign-in and the profile page: compact and
/// right-aligned, at least `minWidth` wide so a pending label never resizes it.
private struct LoginActionButton: ButtonStyle {
    var minWidth: CGFloat? = nil
    func makeBody(configuration: Configuration) -> some View {
        configuration.label.font(CaperTheme.font(16, weight: .bold))
            .padding(.horizontal, 20).frame(minWidth: minWidth).frame(height: 58)
            .modifier(PrimaryActionFill(pressed: configuration.isPressed))
    }
}

/// A `LoginActionButton` label: the title and an arrow, or a spinner and the
/// pending title while its request runs.
private struct LoginActionLabel: View {
    let title: String
    let busyTitle: String
    let busy: Bool
    var body: some View {
        HStack(spacing: 12) {
            if busy {
                // Busy buttons are disabled, so the spinner sits on neutral chrome.
                ProgressView().controlSize(.small).tint(CaperTheme.muted)
                Text(busyTitle)
            } else {
                Text(title)
                CaperIcon(name: "arrow-right", size: 14)
            }
        }
    }
}

#if os(iOS)
struct ProfileSheet: View {
    @Bindable var model: AppModel
    let close: () -> Void
    var body: some View { NativeProfileEditorSheet(model: model, close: close) }
}
#endif

/// Hosts route backdrop/Escape/popover dismissal to the editor, rather than
/// dropping its private draft. Identity equality avoids storing new closures on every render.
struct ProfileDismissAction: Equatable {
    let id: UUID
    let action: () -> Void
    static func == (lhs: Self, rhs: Self) -> Bool { lhs.id == rhs.id }
}
struct ProfileDismissPreference: PreferenceKey {
    static let defaultValue: ProfileDismissAction? = nil
    static func reduce(value: inout ProfileDismissAction?, nextValue: () -> ProfileDismissAction?) {
        value = nextValue() ?? value
    }
}

private struct InvitationSheet: View {
    @Bindable var model: AppModel
    let invitation: Space
    let close: () -> Void
    /// The answer being sent ("accept" or "decline"); only that button shows progress.
    @State private var pending: String?
    @State private var error: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            SheetHeader(title: "You’re invited!", detail: nil, titleIcon: Image("IncomingEnvelope", bundle: artworkBundle), closeDisabled: pending != nil, close: close)
            Text("Join \(invitation.name)?").font(CaperTheme.font(20, weight: .bold)).padding(.horizontal, 22)
            if let inviter = invitation.inviter {
                Text("\(inviter.displayName) (@\(inviter.username)) invited you.").font(CaperTheme.font(13)).foregroundStyle(CaperTheme.muted).padding(.horizontal, 22)
            }
            if let error { Text(error).font(CaperTheme.font(12)).foregroundStyle(CaperTheme.error).padding(.horizontal, 22) }
            HStack {
                Spacer()
                Button(pending == "decline" ? "Declining…" : "Decline") { perform("decline") { try await model.declineInvitation(invitation); close() } }.buttonStyle(CaperSecondaryButton(minHeight: 42))
                Button(pending == "accept" ? "Accepting…" : "Accept") { perform("accept") { try await model.acceptInvitation(invitation); close() } }.buttonStyle(CaperPrimaryButton()).frame(width: 120)
            }.disabled(pending != nil).padding(22)
        }.background(CaperTheme.surface)
            .interactiveDismissDisabled(pending != nil).preference(key: DialogDismissDisabled.self, value: pending != nil)
    }

    private var artworkBundle: Bundle {
        #if SWIFT_PACKAGE
        Bundle.module
        #else
        Bundle(for: SpeakerTest.self)
        #endif
    }

    private func perform(_ answer: String, _ action: @escaping () async throws -> Void) {
        guard pending == nil else { return }
        pending = answer; error = nil
        Task { do { try await action() } catch { self.error = FriendlyError.message(for: error) }; pending = nil }
    }
}

/// "Join with invite link": paste a link or code, preview the space, then join.
private struct JoinInviteSheet: View {
    @Bindable var model: AppModel
    /// A link opened from another app: filled in and looked up at once.
    var opened: OpenedInviteLink? = nil
    let close: () -> Void
    @State private var link = ""
    @State private var preview: InvitePreview?
    @State private var pending = false
    @State private var error: String?
    @FocusState private var linkFocused: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            SheetHeader(title: preview?.space.name ?? "Join with invite link", closeDisabled: pending, close: close)
            VStack(alignment: .leading, spacing: 16) {
                if let preview { InvitePreviewCard(preview: preview) } else { linkField }
                if let error {
                    Text(error).font(CaperTheme.font(12)).foregroundStyle(CaperTheme.error)
                        .fixedSize(horizontal: false, vertical: true)
                        .accessibilityIdentifier("invite-link-error")
                }
                actions
            }.padding(22)
        }.background(CaperTheme.surface)
            .onAppear {
                // As if the link had been pasted and Continue pressed.
                if let opened, link.isEmpty { link = opened.link; lookUp() } else { linkFocused = true }
            }
            .interactiveDismissDisabled(pending).preference(key: DialogDismissDisabled.self, value: pending)
    }

    private var linkField: some View {
        VStack(alignment: .leading, spacing: 7) {
            Text("Paste it below to join!").font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted)
            TextField("Invite link", text: Binding(get: { link }, set: { if !pending { link = $0; error = nil } }),
                      prompt: Text(verbatim: ""))
                .textFieldStyle(CaperTextFieldStyle())
                .foregroundStyle(CaperTheme.text)
                .overlay(alignment: .leading) {
                    if link.isEmpty {
                        HStack(spacing: 4) {
                            Text("it looks like")
                            CaperIcon(name: "arrow-right", size: 12)
                            Text(verbatim: "caper.chat/invite/AbCdE12345")
                        }
                        .font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted.opacity(0.65))
                        .lineLimit(1).padding(.horizontal, 11)
                        .allowsHitTesting(false).accessibilityHidden(true)
                    }
                }
                .autocorrectionDisabled()
                #if os(iOS)
                .textInputAutocapitalization(.never)
                .keyboardType(.URL)
                #endif
                .focused($linkFocused)
                .submitLabel(.go).onSubmit(lookUp)
                .accessibilityLabel("Invite link")
                .accessibilityIdentifier("invite-link-field")
        }
    }

    private var actions: some View {
        HStack {
            Spacer()
            if preview == nil {
                Button(pending ? "Checking…" : "Continue", action: lookUp).buttonStyle(CaperPrimaryButton()).frame(width: 140)
                    .disabled(pending || link.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    .keyboardShortcut(.defaultAction)
                    .accessibilityIdentifier("invite-link-continue")
            } else {
                Button("Cancel", action: close).buttonStyle(CaperSecondaryButton(minHeight: 42)).disabled(pending)
                    .keyboardShortcut(.cancelAction)
                Button(preview?.alreadyMember == true ? (pending ? "Opening…" : "Open space") : (pending ? "Joining…" : "Join space"), action: join).buttonStyle(CaperPrimaryButton()).frame(width: 140)
                    .disabled(pending).keyboardShortcut(.defaultAction)
                    .accessibilityIdentifier("invite-link-join")
            }
        }
    }

    private func lookUp() {
        guard !pending, preview == nil else { return }
        guard let code = InviteLinks.code(from: link) else { error = InviteLinks.invalid; return }
        pending = true; error = nil
        Task {
            do { preview = try await model.invitePreview(code: code) }
            catch { self.error = Self.message(for: error) }
            pending = false
        }
    }

    private func join() {
        guard !pending, let code = preview?.code else { return }
        pending = true; error = nil
        Task {
            do {
                try await model.joinInvite(code: code)
                pending = false
                close()
            } catch {
                self.error = Self.message(for: error)
                pending = false
            }
        }
    }

    /// A dead link (404) reads the same however it died; refusals (403/409)
    /// show the server's text as a sentence.
    static func message(for error: Error) -> String {
        if let failure = error as? APIError, failure.status == 404 { return InviteLinks.invalid }
        return FriendlyError.message(for: error)
    }
}

/// What an invite link opens, under its space's name (the sheet's title), as
/// on web's invite page: who invited you where, then its members.
private struct InvitePreviewCard: View {
    let preview: InvitePreview
    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 10) {
                Avatar(name: preview.inviter.displayName, size: 28, avatarID: preview.inviter.avatarId, picture: preview.inviter.avatarPicture)
                Text(invited).font(CaperTheme.font(13)).foregroundStyle(CaperTheme.muted)
                    .fixedSize(horizontal: false, vertical: true)
                if preview.inviter.admin == true { AdminBadge().fixedSize() }
                Spacer(minLength: 0)
            }
            Text(InviteLinks.membersLine(preview)).font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("invite-preview")
    }

    private var invited: AttributedString {
        InviteLinks.invitedLine(preview).reduce(into: AttributedString()) { line, run in
            var part = AttributedString(run.text)
            if run.strong {
                part.swiftUI.font = CaperTheme.font(13, weight: .bold)
                part.swiftUI.foregroundColor = CaperTheme.text
            }
            line += part
        }
    }
}

/// Opening prepares (or reuses) a link, but never touches the clipboard.
#if os(iOS)
/// Web's VanityLinkSettings: one readable link that never expires.
private struct VanityLinkSection: View {
    @State var state: NativeVanityLink
    @State private var confirming: Bool?
    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Vanity link").font(CaperTheme.font(14, weight: .bold))
            Text("A short link that never expires. Names you use stay reserved for this space, so no other space can take them.")
                .font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted)
            HStack(spacing: 0) {
                Text(state.prefix).foregroundStyle(CaperTheme.muted)
                TextField("your-space", text: Binding(get: { state.name }, set: { state.setName($0) }))
                    .textFieldStyle(.plain).autocorrectionDisabled().onSubmit(submit)
                    .accessibilityLabel("Vanity link name").accessibilityIdentifier("vanity-link-name")
                    #if os(iOS)
                    .textInputAutocapitalization(.never).keyboardType(.URL)
                    #endif
            }
            .font(CaperTheme.font(12)).disabled(!state.loaded)
            HStack {
                Button(state.current == nil ? "Save" : "Change", action: submit)
                    .disabled(state.pending || !state.changed || state.name.isEmpty).accessibilityIdentifier("vanity-link-save")
                if state.current != nil, !state.changed {
                    Button(state.copied ? "Copied" : "Copy") { state.copy() }
                    Button("Turn off") { confirming = true }.disabled(state.pending)
                }
            }
            .font(CaperTheme.font(12))
            if let error = state.error { Text(error).font(CaperTheme.font(12)).foregroundStyle(CaperTheme.error) }
        }
        .task { await state.load() }
        .alert(confirming == true ? "Turn off vanity link?" : "Change vanity link?", isPresented: Binding(get: { confirming != nil }, set: { if !$0 { confirming = nil } })) {
            Button("Cancel", role: .cancel) { confirming = nil }
            Button(confirming == true ? "Turn off" : "Change link", role: .destructive) {
                let off = confirming == true; confirming = nil; state.apply(off ? nil : state.name)
            }
        } message: {
            Text("\(state.currentURL) will stop working. The name stays reserved for this space.")
        }
    }
    private func submit() {
        switch state.check() {
        case nil: state.apply(state.name)
        case "confirm": confirming = false
        default: break
        }
    }
}

private struct DefaultInviteLinkSection: View {
    @Bindable var model: AppModel
    let channelID: String?
    @State private var link: InviteLink?
    @State private var pending = false
    @State private var deactivated = false
    @State private var copied = false
    @State private var error: String?
    @State private var settingsRevision = 0
    @State private var settingsExpanded = false
    @State private var customPending = false
    @State private var confirmation: InviteLink?
    @State private var confirmingRegenerate = false

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Invite link").font(CaperTheme.font(14, weight: .bold))
            Text("Anyone with this link can join. Up to 100 total joins, valid for 30 days from creation.")
                .font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted)
            if let link {
                Text(model.inviteLinkURL(link.code)).font(.system(size: 12, design: .monospaced))
                    .textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
                TimelineView(.everyMinute) { context in
                    Text(InviteLinks.meta(for: link, now: context.date)).font(CaperTheme.font(11)).foregroundStyle(CaperTheme.muted)
                        .accessibilityIdentifier("default-invite-link-summary")
                }
                HStack {
                    Button(copied ? "Copied" : "Copy link") { copy(link) }.buttonStyle(CaperPrimaryButton())
                        .accessibilityIdentifier("default-invite-link-copy")
                    Menu {
                        Button("Regenerate link") { confirmingRegenerate = true; confirmation = link }
                            .accessibilityIdentifier("default-invite-link-regenerate")
                        Text("The previous link stops working. The new link allows 100 joins for 30 days.")
                        Button("Custom links") { settingsExpanded = true }
                        Button("Deactivate link", role: .destructive) { confirmingRegenerate = false; confirmation = link }
                            .accessibilityIdentifier("default-invite-link-deactivate")
                    } label: {
                        CaperIcon(name: "ellipsis", size: 16)
                            .foregroundStyle(CaperTheme.muted)
                            .frame(width: 32, height: 32).contentShape(Rectangle())
                            .accessibilityElement(children: .ignore)
                            .accessibilityLabel("More invite options")
                    }
                    .menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden)
                    .fixedSize().accessibilityLabel("More invite options")
                    .accessibilityIdentifier("default-invite-link-options")
                }.disabled(pending || customPending)
            } else if pending {
                ProgressView("Preparing invite link…")
            } else {
                if deactivated {
                    Text("This link is deactivated. Opening Invite people again prepares a new link, or you can create another now.")
                        .font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted)
                }
                Button(deactivated ? "Create another link" : "Prepare link") { Task { await prepare() } }
                    .buttonStyle(CaperPrimaryButton()).accessibilityIdentifier("default-invite-link-create")
                    .disabled(customPending)
            }
            if let error { Text(error).font(CaperTheme.font(12)).foregroundStyle(CaperTheme.error) }
            if settingsExpanded || link == nil {
                DisclosureGroup("Custom links", isExpanded: $settingsExpanded) {
                    Text("Create a separate custom link. These settings do not edit existing links.")
                        .font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted)
                    InviteLinksSection(model: model, mutationPending: $customPending, onRevoked: { code in
                        if link?.code == code { link = nil; copied = false; deactivated = true }
                    }).id(settingsRevision).disabled(pending)
                }.font(CaperTheme.font(12))
            }
        }
        .task(id: model.detail?.space.id) {
            link = nil; deactivated = false
            await prepare()
        }
        .alert(confirmingRegenerate ? "Regenerate link?" : "Deactivate link?", isPresented: Binding(
            get: { confirmation != nil }, set: { if !$0 { confirmation = nil } }
        ), presenting: confirmation) { target in
            Button("Cancel", role: .cancel) { confirmation = nil }
            Button(confirmingRegenerate ? "Regenerate link" : "Deactivate link", role: .destructive) {
                confirmation = nil
                if confirmingRegenerate { regenerate(target) } else { deactivate(target) }
            }
        } message: { _ in
            Text("The previous URL stops admitting new members." +
                 (confirmingRegenerate ? " The new link resets to 30 days and 100 joins." : ""))
        }
    }

    private func prepare() async {
        guard !pending, !customPending else { return }
        pending = true; error = nil; copied = false
        defer { pending = false }
        do {
            link = try await model.defaultInviteLink(channelID: channelID)
            deactivated = false; settingsRevision += 1
        }
        catch is CancellationError {}
        catch { self.error = FriendlyError.message(for: error) }
    }

    private func regenerate(_ current: InviteLink) {
        guard !pending, !customPending else { return }
        pending = true; error = nil
        Task {
            defer { pending = false }
            do {
                let replacement = try await model.regenerateInviteLink(current)
                guard link?.code == current.code else { return }
                link = replacement
                copied = false; deactivated = false; settingsRevision += 1
            } catch is CancellationError {}
            catch { self.error = FriendlyError.message(for: error) }
        }
    }

    private func deactivate(_ current: InviteLink) {
        guard !pending, !customPending else { return }
        pending = true; error = nil
        Task {
            do {
                try await model.revokeInviteLink(current)
                link = nil; copied = false; deactivated = true; settingsRevision += 1
            } catch let failure as APIError where failure.status == 404 {
                link = nil; copied = false; deactivated = true; settingsRevision += 1
            } catch is CancellationError {}
            catch { self.error = FriendlyError.message(for: error) }
            pending = false
        }
    }

    private func copy(_ current: InviteLink) {
        let url = model.inviteLinkURL(current.code)
        UIPasteboard.general.string = url
        copied = true
    }
}
#endif

/// Manage space's "Invite link": owners create, copy and revoke shareable links.
#if os(iOS)
private struct InviteLinksSection: View {
    @Bindable var model: AppModel
    @Binding var mutationPending: Bool
    var onRevoked: ((String) -> Void)? = nil
    @State private var expiryNumber = InviteLinks.defaultExpiryNumber
    @State private var expiryUnit = InviteLinks.defaultExpiryUnit
    /// Empty is No limit.
    @State private var maxUses = InviteLinks.defaultMaxUses
    @State private var expiryError: String?
    @State private var maxUsesError: String?
    @State private var channelID: String?
    @State private var links: [InviteLink] = []
    @State private var loading = false
    /// "create", or the code of the link being revoked.
    @State private var pending: String?
    @State private var error: String?
    /// The link whose Copy button reads "Copied".
    @State private var copied: String?
    @State private var copiedReset: Task<Void, Never>?
    @State private var revokeTarget: InviteLink?

    private var publicChannels: [Channel] { (model.detail?.channels ?? []).filter { !$0.private } }
    private var unitOptions: [InviteOption<InviteExpiryUnit>] {
        InviteExpiryUnit.allCases.map { InviteOption(label: $0.label, value: $0) }
    }
    private var channelOptions: [InviteOption<String?>] {
        publicChannels.isEmpty
            ? [InviteOption<String?>(label: "No public channels", value: nil)]
            : publicChannels.map { InviteOption<String?>(label: "#\($0.name)", value: $0.id) }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            VStack(alignment: .leading, spacing: 4) {
                Text("Create a separate link").font(CaperTheme.font(14, weight: .bold))
                Text("Choose different limits or a landing channel. Existing links keep their settings.").font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted)
            }
            ViewThatFits(in: .horizontal) {
                HStack(alignment: .top, spacing: 10) { pickers }
                VStack(alignment: .leading, spacing: 10) { pickers }
            }
            Button(pending == "create" ? "Creating…" : "Create link", action: create)
                .buttonStyle(CaperSecondaryButton(minHeight: 42)).disabled(pending != nil || loading)
                .accessibilityIdentifier("invite-link-create")
            if let error {
                Text(error).font(CaperTheme.font(12)).foregroundStyle(CaperTheme.error)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if loading && links.isEmpty { ProgressView("Loading invite links…").font(CaperTheme.font(12)) }
            ForEach(links) { link in row(link) }
        }
        .onAppear {
            channelID = publicChannels.first?.id
        }
        .task(id: model.detail?.space.id) { await load() }
        .onDisappear { copiedReset?.cancel() }
        .alert("Revoke link?", isPresented: Binding(
            get: { revokeTarget != nil }, set: { if !$0 { revokeTarget = nil } }
        ), presenting: revokeTarget) { target in
            Button("Cancel", role: .cancel) { revokeTarget = nil }
            Button("Revoke", role: .destructive) { revokeTarget = nil; revoke(target) }
        } message: { _ in
            Text("The previous URL stops admitting new members.")
        }
    }

    @ViewBuilder private var pickers: some View {
        expiryField
        maxUsesField
        InviteOptionPicker(title: "Opens in", selection: $channelID, options: channelOptions)
            .disabled(pending != nil || publicChannels.isEmpty)
    }

    /// A whole number and its unit; Never hides the number.
    private var expiryField: some View {
        VStack(alignment: .leading, spacing: 7) {
            Text("Expire after").font(CaperTheme.font(12, weight: .bold))
            HStack(spacing: 8) {
                if expiryUnit != .never {
                    numberField("30", text: Binding(get: { expiryNumber }, set: { expiryNumber = $0; expiryError = nil }))
                        .frame(width: 76)
                        .accessibilityLabel("Expire after")
                        .accessibilityIdentifier("invite-link-expiry-number")
                }
                InviteOptionPicker(title: "Expiry unit", selection: Binding(get: { expiryUnit }, set: { expiryUnit = $0; expiryError = nil }),
                                   options: unitOptions, showsTitle: false)
                    .accessibilityIdentifier("invite-link-expiry-unit")
            }
            if let expiryError { fieldError(expiryError).accessibilityIdentifier("invite-link-expiry-error") }
        }
    }

    private var maxUsesField: some View {
        VStack(alignment: .leading, spacing: 7) {
            Text("Max uses").font(CaperTheme.font(12, weight: .bold))
            numberField("No limit", text: Binding(get: { maxUses }, set: { maxUses = $0; maxUsesError = nil }))
                .frame(width: 140)
                .accessibilityLabel("Max uses")
                .accessibilityIdentifier("invite-link-max-uses")
            if let maxUsesError { fieldError(maxUsesError).accessibilityIdentifier("invite-link-max-uses-error") }
        }
    }

    private func numberField(_ placeholder: String, text: Binding<String>) -> some View {
        TextField(placeholder, text: text)
            .textFieldStyle(CaperTextFieldStyle())
            .autocorrectionDisabled()
            .keyboardType(.numberPad)
    }

    private func fieldError(_ message: String) -> some View {
        Text(message).font(CaperTheme.font(12)).foregroundStyle(CaperTheme.error)
            .fixedSize(horizontal: false, vertical: true)
    }

    private func row(_ link: InviteLink) -> some View {
        HStack(spacing: 8) {
            VStack(alignment: .leading, spacing: 3) {
                Text(model.inviteLinkURL(link.code)).font(.system(size: 12, design: .monospaced))
                    .lineLimit(1).truncationMode(.middle).textSelection(.enabled)
                TimelineView(.everyMinute) { context in
                    Text(InviteLinks.meta(for: link, now: context.date)).font(CaperTheme.font(11)).foregroundStyle(CaperTheme.muted)
                }
            }
            Spacer(minLength: 8)
            Button(copied == link.code ? "Copied" : "Copy") { copy(link) }.buttonStyle(CaperSecondaryButton())
                .accessibilityLabel(copied == link.code ? "Copied" : "Copy invite link")
            Button(pending == link.code ? "Revoking…" : "Revoke", role: .destructive) { revokeTarget = link }
                .buttonStyle(CaperSecondaryButton()).disabled(pending != nil || loading)
        }
        .padding(10).background(CaperTheme.composer).clipShape(RoundedRectangle(cornerRadius: CaperTheme.Radius.card))
        .overlay(RoundedRectangle(cornerRadius: CaperTheme.Radius.card).stroke(CaperTheme.border))
        .accessibilityIdentifier("invite-link-\(link.code)")
    }

    private func load() async {
        guard !loading, pending == nil else { return }
        loading = true; mutationPending = true; error = nil
        defer { loading = false; mutationPending = false }
        do { links = try await model.loadInviteLinks() }
        catch is CancellationError {}
        catch { self.error = FriendlyError.message(for: error) }
    }

    private func create() {
        guard pending == nil, !loading else { return }
        // Out-of-range options show beside their fields and aren't sent.
        let expiry = InviteLinks.expirySeconds(expiryNumber, unit: expiryUnit)
        let uses = InviteLinks.maxUses(maxUses)
        if case .failure(let failure) = expiry { expiryError = failure.message } else { expiryError = nil }
        if case .failure(let failure) = uses { maxUsesError = failure.message } else { maxUsesError = nil }
        guard case .success(let maxAge) = expiry, case .success(let useLimit) = uses else { return }
        // A channel made private since it was picked falls back to the oldest public channel.
        let channel = channelID.flatMap { id in publicChannels.contains { $0.id == id } ? id : nil } ?? publicChannels.first?.id
        pending = "create"; mutationPending = true; error = nil
        Task {
            defer { mutationPending = false }
            do {
                let link = try await model.createInviteLink(channelID: channel, maxAge: maxAge, maxUses: useLimit)
                links.removeAll { $0.code == link.code }
                links.insert(link, at: 0)
                copy(link)
            } catch { self.error = FriendlyError.message(for: error) }
            pending = nil
        }
    }

    private func revoke(_ link: InviteLink) {
        guard pending == nil, !loading else { return }
        pending = link.code; mutationPending = true; error = nil
        Task {
            defer { mutationPending = false }
            do {
                try await model.revokeInviteLink(link)
                links.removeAll { $0.code == link.code }
                onRevoked?(link.code)
            } catch let failure as APIError where failure.status == 404 {
                // Already expired, used up or revoked elsewhere.
                links.removeAll { $0.code == link.code }
                onRevoked?(link.code)
            } catch { self.error = FriendlyError.message(for: error) }
            pending = nil
        }
    }

    private func copy(_ link: InviteLink) {
        let url = model.inviteLinkURL(link.code)
        UIPasteboard.general.string = url
        copied = link.code
        copiedReset?.cancel()
        copiedReset = Task {
            try? await Task.sleep(for: .seconds(2))
            guard !Task.isCancelled else { return }
            copied = nil
        }
    }
}
#endif

/// A labelled menu of fixed choices, styled like the audio device pickers.
private struct InviteOptionPicker<Value: Hashable & Sendable>: View {
    let title: String
    @Binding var selection: Value
    let options: [InviteOption<Value>]
    /// False when a surrounding label already names the menu; `title` stays its accessibility label.
    var showsTitle = true
    @Environment(\.isEnabled) private var isEnabled
    private var current: String { options.first { $0.value == selection }?.label ?? options.first?.label ?? "" }
    var body: some View {
        VStack(alignment: .leading, spacing: 7) {
            if showsTitle { Text(title).font(CaperTheme.font(12, weight: .bold)) }
            Menu {
                ForEach(options, id: \.label) { option in
                    Button(option.label) { selection = option.value }
                }
            } label: {
                HStack(spacing: 8) {
                    Text(current).lineLimit(1)
                    Spacer(minLength: 0)
                    CaperIcon(name: "chevron-down", size: 12)
                }.font(CaperTheme.font(12)).foregroundStyle(CaperTheme.text)
                    .padding(.horizontal, 11).frame(minWidth: 140, minHeight: 42)
                    .background(CaperTheme.composer)
                    .clipShape(RoundedRectangle(cornerRadius: CaperTheme.Radius.control))
                    .overlay(RoundedRectangle(cornerRadius: CaperTheme.Radius.control).stroke(CaperTheme.border))
                    .opacity(isEnabled ? 1 : 0.45)
            }.menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden)
                .accessibilityLabel(title).accessibilityValue(current)
                .modifier(ControlHover())
        }
    }
}

#if os(iOS)
private struct SpaceEditor: View {
    @Bindable var model: AppModel; let close: () -> Void; let managing: Bool
    var inviteOnly = false
    var inviteChannelID: String? = nil
    /// Create a space only: switches to "Join with invite link".
    var joinInvite: (() -> Void)? = nil
    @State private var name = ""; @State private var username = ""; @State private var error: String?; @State private var pending = false
    @State private var confirmDelete = false
    @State private var customLinksExpanded = false
    /// The member whose removal is being confirmed.
    @State private var removing: Member?
    @FocusState private var nameFocused: Bool
    @FocusState private var memberFocused: Bool
    /// An invite finished: return focus to the field so several people can be invited in a row.
    @State private var refocusMember = false
    /// Creating can still navigate when it completes, so the sheet stays until then.
    private var creating: Bool { !managing && pending }
    /// Web's member form: its confirmation or its error, under the field.
    @State private var memberStatus: String?
    @State private var memberError: String?
    @State private var suggestions = PeopleSuggestionState()
    /// People you know who are neither in the space nor invited to it.
    private var inviteCandidates: [MentionCandidate] {
        PeopleSuggestions.spaceInvite(people: model.people, members: model.detail?.members ?? [],
                                      invited: model.pendingMembers, accountID: model.account?.id)
    }
    var body: some View {
        VStack(spacing: 0) {
            SheetHeader(title: inviteOnly ? "Invite people" : managing ? "Manage space" : "Create a space", detail: inviteOnly ? model.detail?.space.name : managing ? "Only the owner can change this space and its membership." : nil, closeDisabled: creating, close: close)
            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    if !inviteOnly {
                        CaperField(title: "Space name", text: $name, placeholder: "Gaming nights", focus: $nameFocused)
                            .onChange(of: name) { _, _ in error = nil }
                        if managing {
                            HStack {
                                Spacer(minLength: 0)
                                Button(pending ? "Saving…" : "Save name") { run { try await model.renameSpace(name) } }
                                    .buttonStyle(CaperSecondaryButton(minHeight: 42))
                                    .disabled(pending || name.trimmingCharacters(in: .whitespacesAndNewlines) == model.detail?.space.name)
                            }
                        } else {
                            Button(pending ? "Creating…" : "Create space") { run { try await model.createSpace(name: name); close() } }
                                .buttonStyle(CaperPrimaryButton())
                                .disabled(pending || (model.limits != nil && !model.canCreateSpace))
                        }
                        if !managing { createFooter }
                    }
                    if managing {
                        if inviteOnly {
                            DefaultInviteLinkSection(model: model, channelID: inviteChannelID).id(model.detail?.space.id)
                        } else {
                            iconSection
                            Divider().overlay(CaperTheme.border)
                            DisclosureGroup(isExpanded: $customLinksExpanded) {
                                InviteLinksSection(model: model, mutationPending: .constant(false)).id(model.detail?.space.id)
                                    .padding(.top, 12)
                            } label: {
                                // A group-level identifier overrides every
                                // child field's identifier on macOS 15.
                                Text("Custom links").accessibilityIdentifier("space-custom-links")
                            }
                            .font(CaperTheme.font(12, weight: .medium)).tint(CaperTheme.text)
                            Divider().overlay(CaperTheme.border)
                            VanityLinkSection(state: NativeVanityLink(model: model)).id(model.detail?.space.id)
                        }
                        Divider().overlay(CaperTheme.border)
                        Text("Pending invitations  \(model.pendingMembers.count)").font(CaperTheme.font(14, weight: .bold))
                        ForEach(model.pendingMembers) { member in
                            HStack { Avatar(name: member.displayName, size: 30, avatarID: member.avatarId, picture: member.avatarPicture); VStack(alignment: .leading) { Text(member.displayName); Text("@\(member.username)").foregroundStyle(CaperTheme.muted) }; Spacer(); Button("Cancel") { run { try await model.cancelSpaceInvitation(member) } } }.font(CaperTheme.font(12))
                        }
                        if !inviteOnly {
                            Text("Members  \(model.detail?.members.count ?? 0)").font(CaperTheme.font(14, weight: .bold))
                                .accessibilityLabel("Members \(model.detail?.members.count ?? 0)")
                                .accessibilityIdentifier("space-members-heading")
                        } else {
                            Text("Invite by username").font(CaperTheme.font(14, weight: .bold))
                        }
                        let choices = suggestions.choices(text: username, candidates: inviteCandidates)
                        VStack(alignment: .leading, spacing: 6) {
                            // The field stays enabled during a request so it keeps focus; addMember ignores it until then.
                            HStack {
                                TextField("Exact username", text: usernameField).textFieldStyle(CaperTextFieldStyle())
                                    .autocorrectionDisabled()
                                    .textInputAutocapitalization(.never)
                                    .focused($memberFocused)
                                    .submitLabel(.done).onSubmit(submitMember)
                                    .modifier(PeopleSuggestionKeys(text: username, count: choices.count, state: $suggestions))
                                    .accessibilityLabel("Exact username")
                                Button("Invite", action: addMember).buttonStyle(CaperSecondaryButton(minHeight: 42))
                                    .disabled(pending || WorkspaceValidation.usernameError(username) != nil)
                            }
                            if !choices.isEmpty {
                                PeopleSuggestionList(choices: choices, state: suggestions, identifier: "space-invite-suggestions", pick: pickMember)
                            }
                        }
                        if let memberStatus { Text(memberStatus).font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted) }
                        if let memberError { Text(memberError).font(CaperTheme.font(12)).foregroundStyle(CaperTheme.error) }
                        if !inviteOnly {
                            ForEach(model.detail?.members ?? []) { member in
                                HStack { Avatar(name: member.displayName, size: 30, avatarID: member.avatarId, picture: member.avatarPicture); VStack(alignment: .leading) { Text(member.displayName); Text("@\(member.username)\(member.owner ? " · Owner" : "")").foregroundStyle(CaperTheme.muted) }; Spacer(); if !member.owner { Button("Remove") { removing = member }.disabled(pending) } }.font(CaperTheme.font(12))
                            }
                        }
                        if !inviteOnly {
                            Divider().overlay(CaperTheme.border)
                            Text("Delete space").font(CaperTheme.font(14, weight: .bold))
                            Text("Delete this space and all its channels for every member.").font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted)
                            Button("Delete space", role: .destructive) { confirmDelete = true }.buttonStyle(CaperSecondaryButton()).disabled(pending)
                        }
                    }
                    if let error { Text(error).font(CaperTheme.font(12)).foregroundStyle(CaperTheme.error) }
                }.padding(22)
            }.scrollDismissesKeyboard(.interactively).accessibilityIdentifier("space-settings-scroll")
        }.background(CaperTheme.surface).onAppear { name = managing ? model.detail?.space.name ?? "" : ""; if !managing { nameFocused = true } }
        .onChange(of: pending) { _, running in if !running && refocusMember { refocusMember = false; memberFocused = true } }
        .interactiveDismissDisabled(creating).preference(key: DialogDismissDisabled.self, value: creating)
        .task(id: model.detail?.space.id) { if managing { do { try await model.loadSpaceInvitations() } catch { self.error = FriendlyError.message(for: error) } } }
        // Invite suggestions; a refresh keeps the previous list until it lands.
        .task { if managing { await model.refreshPeople() } }
        .sheet(isPresented: $confirmDelete) {
            ConfirmationSheet(title: "Delete space", detail: "Delete \(model.detail?.space.name ?? name) for everyone? All its channels and their messages will disappear from the space. This cannot be undone.", action: "Delete space", close: { confirmDelete = false }) {
                try await model.deleteCurrentSpace()
                close()
            }
            .modifier(ConfirmationPresentation())
        }
        // Removing a member asks first; the dialog stays open with them gone.
        .sheet(item: $removing) { member in
            ConfirmationSheet(title: "Remove \(member.displayName)?", detail: "They’ll lose access to \(model.detail?.space.name ?? name) and its channels. You can invite them again later.", action: "Remove", pendingLabel: "Removing…", close: { removing = nil }) {
                try await model.removeSpaceMember(member)
            }
            .modifier(ConfirmationPresentation())
        }
    }
    /// Manage space: the space's icon (or its initial tile) in its frame.
    @ViewBuilder private var iconSection: some View {
        if model.can(Permission.manageSpace), let space = model.detail?.space, space.demo != true {
            Divider().overlay(CaperTheme.border)
            let side = PictureEditor<EmptyView>.side
            PictureEditor(purpose: .spaceIcon, hasPicture: space.iconAsset != nil, currentURL: space.iconPicture?.url,
                          upload: {
                              guard model.detail?.space.id == space.id, model.can(Permission.manageSpace) else { throw CancellationError() }
                              try await model.changeSpaceIcon($0)
                          }, remove: { try await model.removeSpaceIcon() }) {
                SpaceIconTile(name: space.name, picture: space.iconPicture, size: side, fontSize: 34, corner: 0)
            }
            .id(space.id)
        }
    }

    /// Create a space: the space limit, and joining by invite link instead.
    @ViewBuilder private var createFooter: some View {
        if model.limits != nil && !model.canCreateSpace {
            Text("You have reached your space limit.").font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted)
        }
        if let joinInvite {
            Divider().overlay(CaperTheme.border)
            HStack {
                Text("Have an invite link?").font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted)
                Spacer()
                Button("Join with invite link", action: joinInvite).buttonStyle(CaperSecondaryButton(minHeight: 42))
                    .disabled(pending).accessibilityIdentifier("join-invite-link")
            }
        }
    }
    /// Typing another username clears the last result, as on web.
    private var usernameField: Binding<String> {
        Binding(get: { username }, set: { value in
            let next = WorkspaceValidation.normalizeUsername(value)
            if next != username { memberStatus = nil; memberError = nil }
            username = next
        })
    }
    /// Return picks the highlighted suggestion while the list is open; it invites otherwise.
    private func submitMember() {
        let choices = suggestions.choices(text: username, candidates: inviteCandidates)
        if let choice = suggestions.highlightedChoice(in: choices) { pickMember(choice) } else { addMember() }
    }
    /// Fills in the exact username without inviting; the list stays closed until it is edited.
    private func pickMember(_ candidate: MentionCandidate) {
        usernameField.wrappedValue = candidate.username
        suggestions.close(for: username)
    }
    private func addMember() {
        guard !pending, WorkspaceValidation.usernameError(username) == nil else { return }
        let submitted = username
        memberStatus = nil; memberError = nil
        if let duplicate = WorkspaceValidation.inviteError(username: submitted, members: model.detail?.members ?? [],
                                                           invited: model.pendingMembers, channel: false) {
            memberError = duplicate; return
        }
        // A failure keeps the typed username, and so does anything typed while the invite was sent.
        pending = true; error = nil; refocusMember = true
        Task {
            do { try await model.addSpaceMember(username: submitted); if username == submitted { username = "" }; memberStatus = WorkspaceValidation.invitationSent }
            catch { memberError = WorkspaceValidation.memberMessage(error) }
            pending = false
        }
    }
    private func run(_ action: @escaping () async throws -> Void) { guard !pending else { return }; pending = true; error = nil; Task { do { try await action() } catch { self.error = FriendlyError.message(for: error) }; pending = false } }
}
#endif

#if os(iOS)
private struct ChannelEditor: View {
    @Bindable var model: AppModel; @State var channel: Channel?; let close: () -> Void
    @State private var name = ""; @State private var privateChannel = false; @State private var members: [Member] = []; @State private var username = ""; @State private var error: String?; @State private var pending = false
    @State private var confirmDelete = false
    /// The member whose removal is being confirmed.
    @State private var removing: Member?
    @State private var membersError: String?
    @State private var invitations: [Member] = []
    @State private var memberError: String?
    @State private var memberStatus: String?
    @State private var loadingMembers = false
    @FocusState private var nameFocused: Bool
    @FocusState private var memberFocused: Bool
    /// An invite finished: return focus to the field so several people can be invited in a row.
    @State private var refocusMember = false
    @State private var suggestions = PeopleSuggestionState()
    /// Space members without access to this channel or an invitation to it;
    /// none until both lists have loaded.
    private var grantCandidates: [MentionCandidate] {
        guard !loadingMembers, membersError == nil else { return [] }
        return PeopleSuggestions.channelGrant(spaceMembers: model.detail?.members ?? [], channelMembers: members,
                                              invited: invitations, accountID: model.account?.id)
    }
    private var dirty: Bool { channel.map { name != $0.name || privateChannel != $0.private } ?? false }
    /// Creating can still navigate when it completes, so the sheet stays until then.
    private var creating: Bool { channel == nil && pending }
    var body: some View {
        VStack(spacing: 0) {
            SheetHeader(title: channel == nil ? "Create a channel" : "Channel settings", closeDisabled: creating, close: close)
            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    VStack(alignment: .leading, spacing: 7) {
                        Text("Channel name").font(CaperTheme.font(12, weight: .bold))
                        HStack(spacing: 8) {
                            if channel == nil { CaperIcon(name: privateChannel ? "lock" : "hash", size: 16).foregroundStyle(CaperTheme.muted) }
                            TextField("project-updates", text: Binding(get: { name }, set: { name = WorkspaceValidation.normalizeChannelName($0) }))
                                .focused($nameFocused).onSubmit(submit)
                                .onChange(of: name) { _, _ in error = nil }
                        }.textFieldStyle(CaperTextFieldStyle())
                    }
                    if channel == nil {
                        Text("Channels are where conversations happen around a topic. Use a name that is easy to find and understand.")
                            .font(CaperTheme.font(11)).foregroundStyle(CaperTheme.muted).fixedSize(horizontal: false, vertical: true)
                    }
                    Toggle(isOn: Binding(get: { privateChannel }, set: { privateChannel = $0 })) { VStack(alignment: .leading) { Text("Private channel").font(CaperTheme.font(13, weight: .bold)); Text(privateChannel ? "Only you and the people you add can view or join." : "Anyone in \(model.detail?.space.name ?? "this space") can view or join this channel.").font(CaperTheme.font(11)).foregroundStyle(CaperTheme.muted) }.frame(minHeight: channel == nil ? nil : 32, alignment: .topLeading) }.toggleStyle(.switch)
                    if let error { Text(error).font(CaperTheme.font(12)).foregroundStyle(CaperTheme.error) }
                    if channel == nil {
                        HStack {
                            Spacer()
                            Button("Cancel", action: close).buttonStyle(CaperSecondaryButton(minHeight: 42)).disabled(pending).keyboardShortcut(.cancelAction)
                            Button(pending ? "Creating…" : "Create channel", action: submit).buttonStyle(CaperPrimaryButton()).frame(width: 160)
                                .disabled(pending || name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty).keyboardShortcut(.defaultAction)
                        }
                    }
                    if let channel, channel.private {
                        Divider().overlay(CaperTheme.border)
                        HStack { Text("Members").font(CaperTheme.font(14, weight: .bold)); Text("\(members.count)").font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted) }
                        if loadingMembers { ProgressView("Loading members…") }
                        if let membersError {
                            Text(membersError).font(CaperTheme.font(12)).foregroundStyle(CaperTheme.error)
                            Button("Retry loading members") { Task { await loadMembers(channel) } }.disabled(loadingMembers)
                        }
                        let choices = suggestions.choices(text: username, candidates: grantCandidates)
                        VStack(alignment: .leading, spacing: 6) {
                            // Not disabled while an invite is sent, so the field keeps focus; addMember ignores it until then.
                            HStack {
                                TextField("Exact username", text: usernameField).textFieldStyle(CaperTextFieldStyle())
                                    .autocorrectionDisabled()
                                    .textInputAutocapitalization(.never)
                                    .focused($memberFocused)
                                    .submitLabel(.done).onSubmit { submitMember(channel) }
                                    .modifier(PeopleSuggestionKeys(text: username, count: choices.count, state: $suggestions))
                                    .accessibilityLabel("Exact username")
                                Button("Invite") { addMember(channel) }.buttonStyle(CaperSecondaryButton(minHeight: 42))
                                    .disabled(pending || WorkspaceValidation.usernameError(username) != nil)
                            }
                                .disabled(loadingMembers || membersError != nil)
                            if !choices.isEmpty {
                                PeopleSuggestionList(choices: choices, state: suggestions, identifier: "channel-member-suggestions", pick: pickMember)
                            }
                        }
                        if let memberStatus { Text(memberStatus).font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted) }
                        if let memberError { Text(memberError).font(CaperTheme.font(12)).foregroundStyle(CaperTheme.error) }
                        ForEach(members.map { model.profiled($0) }) { member in
                            HStack {
                                Avatar(name: member.displayName, size: 30, avatarID: member.avatarId, picture: member.avatarPicture)
                                VStack(alignment: .leading, spacing: 1) {
                                    Text(member.displayName).font(CaperTheme.font(12, weight: .bold))
                                    Text("@\(member.username)\(member.owner ? " · Owner" : "")").font(CaperTheme.font(11)).foregroundStyle(CaperTheme.muted)
                                }
                                Spacer()
                                if !member.owner { Button("Remove") { removing = member } }
                            }.font(CaperTheme.font(12))
                        }.disabled(pending || loadingMembers || membersError != nil)
                        Text("Pending invitations  \(invitations.count)").font(CaperTheme.font(14, weight: .bold))
                        ForEach(invitations.map { model.profiled($0) }) { member in
                            HStack {
                                Avatar(name: member.displayName, size: 30, avatarID: member.avatarId, picture: member.avatarPicture)
                                VStack(alignment: .leading, spacing: 1) {
                                    Text(member.displayName).font(CaperTheme.font(12, weight: .bold))
                                    Text("@\(member.username)").font(CaperTheme.font(11)).foregroundStyle(CaperTheme.muted)
                                }
                                Spacer()
                                Button("Cancel") { run { try await model.removeChannelMember(channel, member: member); invitations.removeAll { $0.id == member.id } } }
                            }.font(CaperTheme.font(12))
                        }.disabled(pending || loadingMembers || membersError != nil)
                    }
                    if channel != nil {
                        Divider().overlay(CaperTheme.border)
                        VStack(alignment: .leading, spacing: 8) {
                            Text("Delete channel").font(CaperTheme.font(14, weight: .bold))
                            Text("Delete this channel for everyone in the space.").font(CaperTheme.font(11)).foregroundStyle(CaperTheme.muted)
                            Button("Delete channel", role: .destructive) { confirmDelete = true }.buttonStyle(CaperSecondaryButton()).disabled(pending)
                        }
                    }
                }.padding(22)
            }.accessibilityIdentifier("channel-settings-scroll")
            if channel != nil {
                // Reserve the save bar while clean so toggling privacy cannot resize the sheet.
                let saveBar = HStack {
                    Text("You have unsaved changes.").font(CaperTheme.font(12))
                    Spacer()
                    Button("Reset") { name = channel?.name ?? ""; privateChannel = channel?.private ?? false; error = nil }.buttonStyle(CaperSecondaryButton(minHeight: 42)).disabled(pending)
                    Button(pending ? "Saving…" : "Save changes", action: submit).buttonStyle(CaperPrimaryButton()).frame(width: 150).disabled(pending)
                }.padding(.horizontal, 22).padding(.vertical, 12).background(CaperTheme.raised)
                    .accessibilityIdentifier("channel-save-bar")
                if dirty { saveBar } else { saveBar.hidden().allowsHitTesting(false) }
            }
        }.background(CaperTheme.surface).onAppear { name = channel?.name ?? ""; privateChannel = channel?.private ?? false; if channel == nil { nameFocused = true } }
        .onChange(of: pending) { _, running in if !running && refocusMember { refocusMember = false; memberFocused = true } }
        .interactiveDismissDisabled(creating).preference(key: DialogDismissDisabled.self, value: creating)
        .task(id: channel?.private) { if let channel, channel.private { await loadMembers(channel) } }
        .sheet(isPresented: $confirmDelete) {
            if let channel {
                ConfirmationSheet(title: "Delete channel", detail: "Delete #\(channel.name) for everyone? This channel and its messages will disappear from the space. This cannot be undone.", action: "Delete channel", close: { confirmDelete = false }) {
                    try await model.deleteChannel(channel)
                    close()
                }
                .modifier(ConfirmationPresentation())
            }
        }
        // Removing a member asks first; the overview stays open with them gone.
        .sheet(item: $removing) { member in
            if let channel {
                ConfirmationSheet(title: "Remove \(member.displayName) from #\(channel.name)?", detail: "They’ll lose access to this private channel. You can add them again later.", action: "Remove", pendingLabel: "Removing…", close: { removing = nil }) {
                    try await model.removeChannelMember(channel, member: member)
                    members.removeAll { $0.id == member.id }
                }
                .modifier(ConfirmationPresentation())
            }
        }
    }
    private func submit() {
        guard !pending else { return }
        if let existing = channel {
            guard dirty else { return }
            run { let updated = try await model.updateChannel(existing, name: name, privateChannel: privateChannel); channel = updated; name = updated.name; privateChannel = updated.private }
        } else {
            // Return does nothing until there is a name, as the disabled Create channel button.
            guard !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return }
            run {
                let created = try await model.createChannel(name: name, privateChannel: privateChannel)
                // Web opens a new private channel's overview so people can be added.
                if let created, created.private { channel = created; name = created.name; privateChannel = created.private } else { close() }
            }
        }
    }
    /// Typing another username clears the last result, as on web.
    private var usernameField: Binding<String> {
        Binding(get: { username }, set: { value in
            let next = WorkspaceValidation.normalizeUsername(value)
            if next != username { memberStatus = nil; memberError = nil }
            username = next
        })
    }
    /// Return picks the highlighted suggestion while the list is open; it invites otherwise.
    private func submitMember(_ channel: Channel) {
        let choices = suggestions.choices(text: username, candidates: grantCandidates)
        if let choice = suggestions.highlightedChoice(in: choices) { pickMember(choice) } else { addMember(channel) }
    }
    /// Fills in the exact username without inviting; the list stays closed until it is edited.
    private func pickMember(_ candidate: MentionCandidate) {
        usernameField.wrappedValue = candidate.username
        suggestions.close(for: username)
    }
    private func addMember(_ channel: Channel) {
        guard !pending, !loadingMembers, membersError == nil else { return }
        guard !username.isEmpty else { memberError = "Enter an exact username."; return }
        let submitted = username
        memberStatus = nil; memberError = nil
        if let duplicate = WorkspaceValidation.inviteError(username: submitted, members: members, invited: invitations, channel: true) {
            memberError = duplicate; return
        }
        // A failure keeps the typed username, and so does anything typed while the invite was sent.
        pending = true; error = nil; refocusMember = true
        Task {
            do {
                let member = try await model.addChannelMember(channel, username: submitted)
                invitations.removeAll { $0.id == member.id }; invitations.append(member)
                if username == submitted { username = "" }
                memberStatus = WorkspaceValidation.invitationSent
            } catch { memberError = WorkspaceValidation.memberMessage(error) }
            pending = false
        }
    }
    private func loadMembers(_ channel: Channel) async {
        guard !loadingMembers else { return }
        loadingMembers = true; membersError = nil
        defer { loadingMembers = false }
        do { members = try await model.channelMembers(channel); invitations = try await model.channelInvitations(channel) }
        catch { membersError = FriendlyError.message(for: error) }
    }
    private func run(_ action: @escaping () async throws -> Void) { pending = true; error = nil; Task { do { try await action() } catch { self.error = FriendlyError.message(for: error) }; pending = false } }
}
#endif

struct DialogDismissDisabled: PreferenceKey {
    static let defaultValue = false
    static func reduce(value: inout Bool, nextValue: () -> Bool) { value = value || nextValue() }
}

struct ConfirmationSheet: View {
    let title: String; let detail: String; let action: String
    /// The action's label while it runs, e.g. "Leaving…"; deletes default to "Deleting…".
    var pendingLabel: String? = nil
    let close: () -> Void; let perform: () async throws -> Void
    @State private var pending = false; @State private var error: String?
    var body: some View {
        VStack(spacing: 0) {
            SheetHeader(title: title, detail: detail, closeDisabled: pending, close: { if !pending { close() } })
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    if let error { Text(error).font(CaperTheme.font(12)).foregroundStyle(CaperTheme.error).fixedSize(horizontal: false, vertical: true) }
                    // Trailing, like the other dialogs' actions.
                    HStack {
                        Spacer()
                        Button("Cancel", action: close).disabled(pending).keyboardShortcut(.cancelAction)
                        Button(pending ? (pendingLabel ?? (action.hasPrefix("Delete") ? "Deleting…" : "Saving…")) : action, role: .destructive) {
                            guard !pending else { return }
                            pending = true; error = nil
                            Task { do { try await perform(); close() } catch { self.error = FriendlyError.message(for: error) }; pending = false }
                        }.disabled(pending).accessibilityIdentifier("confirm-destructive-action")
                    }
                }.padding(22)
            }
        }.background(CaperTheme.surface).interactiveDismissDisabled(pending).preference(key: DialogDismissDisabled.self, value: pending)
    }
}

private struct ConfirmationPresentation: ViewModifier {
    func body(content: Content) -> some View {
        content
            .frame(maxWidth: 560, maxHeight: .infinity, alignment: .top)
            #if os(iOS)
            .presentationDetents([.medium])
            #else
            .frame(width: 520, height: 280, alignment: .top)
            #endif
    }
}

private struct CaperField: View {
    let title: String; @Binding var text: String; var placeholder: String?
    /// Lets a form move focus between fields, e.g. Return on Username focuses
    /// Display name so the keyboard never hides the next field on iPhone.
    var focus: FocusState<Bool>.Binding?
    var body: some View {
        VStack(alignment: .leading, spacing: 7) {
            Text(title).font(CaperTheme.font(12, weight: .bold))
            let field = TextField(placeholder ?? title, text: $text).textFieldStyle(CaperTextFieldStyle()).accessibilityLabel(title)
            if let focus { field.focused(focus) } else { field }
        }
    }
}

private struct CaperTextFieldStyle: TextFieldStyle {
    func _body(configuration: TextField<Self._Label>) -> some View {
        configuration.textFieldStyle(.plain)
            .font(CaperTheme.font(14))
            .padding(.horizontal, 13)
            .frame(height: 44)
            .background(CaperTheme.composer)
            .overlay(RoundedRectangle(cornerRadius: CaperTheme.Radius.control).stroke(CaperTheme.borderSubtle))
            .clipShape(RoundedRectangle(cornerRadius: CaperTheme.Radius.control))
    }
}

struct CaperPrimaryButton: ButtonStyle {
    /// The button's own focus, where a focusable ancestor would otherwise ring it (see ControlHover).
    var isFocused: Bool? = nil
    func makeBody(configuration: Configuration) -> some View { configuration.label.font(CaperTheme.font(13, weight: .bold)).frame(maxWidth: .infinity).frame(height: 42).modifier(PrimaryActionFill(pressed: configuration.isPressed, isFocused: isFocused)) }
}

/// Web's primary action: a tactile warm chalk pill with an obsidian ink label,
/// subtle top highlight, soft elevation, and press detent. Disabled, it steps
/// back to neutral chrome rather than a faded fill.
struct PrimaryActionFill: ViewModifier {
    let pressed: Bool
    var isFocused: Bool? = nil
    @Environment(\.isEnabled) private var enabled
    @Environment(\.isFocused) private var environmentFocused
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var hovered = false
    private var focused: Bool { isFocused ?? environmentFocused }
    func body(content: Content) -> some View {
        content.foregroundStyle(enabled ? CaperTheme.onAction : CaperTheme.muted)
            .background {
                if !enabled {
                    CaperTheme.raised
                } else if pressed {
                    CaperTheme.actionPress
                } else if hovered {
                    CaperTheme.actionHover
                } else {
                    CaperTheme.action
                }
            }
            .clipShape(Capsule())
            .overlay {
                Capsule()
                    .strokeBorder(
                        !enabled
                            ? CaperTheme.borderSubtle
                            : focused
                                ? CaperTheme.terracottaBright
                                : Color.clear,
                        lineWidth: focused && enabled ? 2 : 1
                    )
                    .allowsHitTesting(false)
            }
            .shadow(color: enabled ? Color.black.opacity(hovered ? 0.22 : 0.16) : .clear, radius: hovered ? 8 : 5, y: pressed ? 1 : 2)
            .scaleEffect(pressed && enabled && !reduceMotion ? 0.98 : 1)
            .animation(reduceMotion ? nil : .easeOut(duration: 0.14), value: pressed)
            .animation(reduceMotion ? nil : .easeOut(duration: 0.14), value: hovered)
            .focusEffectDisabled()
            .onHover { hovered = $0 }
            .modifier(ControlPointer())
    }
}

/// Profile entry points keep their content's size and use the common control feedback.
private struct ProfileButtonStyle: ButtonStyle {
    var isFocused: Bool? = nil
    func makeBody(configuration: Configuration) -> some View {
        configuration.label.foregroundStyle(CaperTheme.text)
            .contentShape(Rectangle())
            .background(configuration.isPressed ? CaperTheme.border.opacity(0.55) : Color.clear)
            .clipShape(RoundedRectangle(cornerRadius: CaperTheme.Radius.control))
            .modifier(ControlHover(isFocused: isFocused))
    }
}

/// Web's control feedback: a --surface-hover (white 6%) wash under the pointer
/// and a 2pt terracotta ring for keyboard focus, in place of the system's.
struct ControlHover: ViewModifier {
    @Environment(\.isEnabled) private var enabled
    @Environment(\.isFocused) private var focused
    @State private var hovered = false
    // Modifiers outside a button see its focusable ancestor (e.g. the whole
    // timeline), not that button. Those controls bind their own focus instead.
    var isFocused: Bool? = nil
    /// False where a containing row draws the hover wash across all its controls.
    var wash = true
    private var ringed: Bool { (isFocused ?? focused) && enabled }
    func body(content: Content) -> some View {
        content.overlay {
            RoundedRectangle(cornerRadius: CaperTheme.Radius.control)
                .fill(Color.white.opacity(wash && hovered && enabled ? 0.06 : 0))
                .allowsHitTesting(false)
        }
        .overlay {
            RoundedRectangle(cornerRadius: CaperTheme.Radius.control)
                .strokeBorder(CaperTheme.terracotta, lineWidth: 2)
                .opacity(ringed ? 1 : 0)
                .allowsHitTesting(false)
        }
        .focusEffectDisabled()
        .onHover { hovered = $0 }
        .modifier(ControlPointer())
    }
}

/// AppKit owns the cursor throughout the control's rect, including after SwiftUI redraws.
struct ControlPointer: ViewModifier {
    @Environment(\.isEnabled) private var enabled
    func body(content: Content) -> some View {
        #if os(macOS)
        content.background(PointerRegion(enabled: enabled).allowsHitTesting(false))
        #else
        content
        #endif
    }
}

/// Let SwiftUI own the pointer on the divider's hit target rather than relying
/// on a background NSView's cursor rect beneath the hosting view.
#if os(iOS)
private struct ResizeCursor: ViewModifier {
    var vertical = false
    @State private var pushed = false

    func body(content: Content) -> some View {
        content
    }
}
#endif

#if os(macOS)
private struct PointerRegion: NSViewRepresentable {
    let enabled: Bool
    var cursor: NSCursor = .pointingHand
    func makeNSView(context: Context) -> PointerView { PointerView() }
    func updateNSView(_ view: PointerView, context: Context) {
        view.enabled = enabled
        view.cursor = cursor
        view.window?.invalidateCursorRects(for: view)
    }
    final class PointerView: NSView {
        var enabled = true
        var cursor: NSCursor = .pointingHand
        override func hitTest(_ point: NSPoint) -> NSView? { nil }
        override func resetCursorRects() {
            super.resetCursorRects()
            if enabled { addCursorRect(visibleRect, cursor: cursor) }
        }
        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            window?.invalidateCursorRects(for: self)
        }
    }
}
#endif

struct CaperSecondaryButton: ButtonStyle {
    /// Beside a primary button or a field (42pt), match their height.
    var minHeight: CGFloat? = nil
    /// The button's own focus, where a focusable ancestor would otherwise ring it (see ControlHover).
    var isFocused: Bool? = nil
    @Environment(\.isEnabled) private var enabled
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    func makeBody(configuration: Configuration) -> some View {
        configuration.label.font(CaperTheme.font(12, weight: .semibold))
            .foregroundStyle(configuration.role == .destructive ? CaperTheme.error : CaperTheme.text)
            .padding(.horizontal, 14).padding(.vertical, 8)
            .frame(minHeight: minHeight)
            .background(configuration.isPressed ? CaperTheme.composer : CaperTheme.raised)
            .clipShape(Capsule())
            .overlay(Capsule().stroke(CaperTheme.borderSubtle))
            .opacity(enabled ? 1 : 0.45)
            .scaleEffect(configuration.isPressed && enabled && !reduceMotion ? 0.97 : 1)
            .animation(reduceMotion ? nil : .easeOut(duration: 0.14), value: configuration.isPressed)
            .modifier(ControlHover(isFocused: isFocused))
    }
}

/// Caper's slider: the platform's own control in Caper's colour. It keeps native
/// keyboard, VoiceOver and pointer behaviour. A drawn track and thumb only
/// imitated a slider to accessibility, which could not report its geometry, so
/// VoiceOver adjustment and UI automation could not move it.
private struct CaperSlider: View {
    @Binding var value: Double
    let bounds: ClosedRange<Double>
    let step: Double
    let defaultValue: Double
    init(value: Binding<Double>, in bounds: ClosedRange<Double>, step: Double, defaultValue: Double) {
        _value = value; self.bounds = bounds; self.step = step; self.defaultValue = defaultValue
    }
    var body: some View {
        DefaultSlider(value: $value, in: bounds, step: step, defaultValue: defaultValue)
            .accessibilityValue("\(Int(value))%")
    }
}

/// Keep the system slider's keyboard/VoiceOver adjustments exact; magnetism is
/// restricted to an observed pointer/touch gesture, not every binding write.
struct DefaultSlider: View {
    @Binding var value: Double
    let bounds: ClosedRange<Double>
    let step: Double
    let defaultValue: Double
    @GestureState private var dragging = false
    @Environment(\.layoutDirection) private var layoutDirection
    @Environment(\.isEnabled) private var enabled

    init(value: Binding<Double>, in bounds: ClosedRange<Double>, step: Double, defaultValue: Double) {
        _value = value; self.bounds = bounds; self.step = step; self.defaultValue = defaultValue
    }

    var body: some View {
        Slider(value: Binding(get: { value }, set: { next in
            let radius = max(step, (bounds.upperBound - bounds.lowerBound) * 0.02)
            value = dragging && abs(next - defaultValue) <= radius ? defaultValue : next
        }), in: bounds, step: step)
            .tint(CaperTheme.terracottaBright)
            .frame(height: 32)
            .simultaneousGesture(DragGesture(minimumDistance: 0).updating($dragging) { _, active, _ in active = true })
            .overlay {
                GeometryReader { geometry in
                    let fraction = (defaultValue - bounds.lowerBound) / (bounds.upperBound - bounds.lowerBound)
                    let position = layoutDirection == .rightToLeft ? 1 - fraction : fraction
                    Rectangle().fill(CaperTheme.muted.opacity(enabled ? 0.8 : 0.35))
                        .frame(width: 2, height: 4)
                        .position(x: 10 + max(0, geometry.size.width - 20) * position, y: 28)
                }.allowsHitTesting(false).accessibilityHidden(true)
            }
    }
}

private struct AudioDeviceIcon: View {
    let name: String
    var body: some View {
        if ["bluetooth", "headset", "monitor"].contains(name) {
            CaperIcon(name: name, size: 18)
        } else {
            Image(systemName: name).accessibilityHidden(true)
        }
    }
}

#if os(iOS)
private struct CaperDevicePicker: View {
    let title: String
    @Binding var selection: String
    let devices: [AudioDevice]
    var input = false
    @State private var showingDevices = false
    @FocusState private var focusedDevice: String?
    @Environment(\.isEnabled) private var isEnabled
    private var current: AudioDevice? { devices.first(where: { $0.id == selection }) }
    private var summary: String { selection.isEmpty ? "System default" : current?.name ?? "Device unavailable" }
    var body: some View {
        Button { showingDevices = true } label: {
            HStack(spacing: 8) {
                AudioDeviceIcon(name: current?.icon(input: input) ?? (input ? "mic" : "speaker.wave.2"))
                Text(summary).lineLimit(1)
                Spacer(minLength: 0)
                CaperIcon(name: "chevron-right", size: 12)
            }.font(CaperTheme.font(12)).foregroundStyle(CaperTheme.text)
                .padding(10).background(CaperTheme.composer)
                .clipShape(RoundedRectangle(cornerRadius: CaperTheme.Radius.control))
                .overlay(RoundedRectangle(cornerRadius: CaperTheme.Radius.control).stroke(CaperTheme.border))
                // Dimmed like the other controls while it can't be changed (during a microphone test).
                .opacity(isEnabled ? 1 : 0.45)
        }.buttonStyle(.plain)
            .accessibilityLabel(title).accessibilityValue(summary)
            .accessibilityHint("Opens device choices")
            .modifier(ControlHover())
            .popover(isPresented: $showingDevices) {
                VStack(alignment: .leading, spacing: 12) {
                    HStack {
                        Text(title).font(CaperTheme.font(13, weight: .bold))
                        Spacer()
                        Button { showingDevices = false } label: { Image(systemName: "xmark") }
                            .accessibilityLabel("Close device picker")
                            .keyboardShortcut(.cancelAction)
                    }
                    ScrollView {
                        VStack(spacing: 4) {
                            choice(id: "", name: "System default", icon: input ? "mic" : "speaker.wave.2")
                            ForEach(devices) { device in
                                choice(id: device.id, name: device.name, icon: device.icon(input: input))
                            }
                        }
                    }.frame(maxHeight: 280)
                        .onAppear { focusedDevice = selection }
                }.padding(16).frame(width: 280).background(CaperTheme.surface)
            }
            // Escape belongs to the open choices, not the dialog around them.
            .preference(key: DialogDismissDisabled.self, value: showingDevices)
    }

    private func choice(id: String, name: String, icon: String) -> some View {
        Button {
            selection = id
            showingDevices = false
        } label: {
            HStack(spacing: 10) {
                AudioDeviceIcon(name: icon).frame(width: 20)
                Text(name).multilineTextAlignment(.leading)
                Spacer(minLength: 4)
                Image(systemName: selection == id ? "largecircle.fill.circle" : "circle")
                    .foregroundStyle(selection == id ? CaperTheme.terracottaBright : CaperTheme.muted)
                    .accessibilityHidden(true)
            }.font(CaperTheme.font(12)).foregroundStyle(CaperTheme.text)
                .padding(10).frame(maxWidth: .infinity, minHeight: 44)
                .contentShape(Rectangle())
        }.buttonStyle(.plain)
            .focused($focusedDevice, equals: id)
            .accessibilityLabel(name)
            .accessibilityValue(selection == id ? "Selected" : "Not selected")
            .accessibilityAddTraits(selection == id ? [.isSelected] : [])
    }
}
#endif

/// Web's "Audio test" (Call.tsx audio dialog + MicPlayback.tsx).
#if os(iOS)
private struct AudioPreferencesView: View {
    @Bindable var voice: VoiceClient
    var debugEnabled = false
    let close: () -> Void
    @State private var controlsHeight: CGFloat = 500
    @State private var choosingDevice = false
    @State private var speakerTest = SpeakerTest()
    @State private var micTest = IOSMicrophoneTest()
    @State private var strata = VoiceStrataMeter(theme: .prismatic)
    @State private var strataTick = 0
    @State private var playbackEnhanced = false
    @State private var scrubFraction: Double?
    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            HStack {
                Text("Voice & audio").font(CaperTheme.font(20, weight: .bold))
                    .accessibilityIdentifier("audio-preferences-sheet")
                Spacer()
                // The dialogs' shared close button: 44pt on iPhone, with a pressed state on macOS.
                Button(action: close) { CaperIcon(name: "x") }
                .buttonStyle(SidebarIconButton())
                .accessibilityLabel("Close audio settings")
                .accessibilityIdentifier("close-audio-preferences")
                // macOS 15 also delivers a device picker's Escape here, closing the dialog under it.
                .keyboardShortcut(choosingDevice ? nil : .cancelAction)
            }
            ScrollView {
                controls.fixedSize(horizontal: false, vertical: true)
                    .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { controlsHeight = $0 }
            }
            .onPreferenceChange(DialogDismissDisabled.self) { choosingDevice = $0 }
            .accessibilityIdentifier("audio-preferences-controls")
            .frame(maxHeight: min(controlsHeight, 620))
        }.padding(22)
            .frame(maxWidth: .infinity)
            .background(CaperTheme.surface)
            .presentationDetents([.height(min(controlsHeight, 620) + 90)])
            .task { await voice.refreshAudioDevices() }
            .onChange(of: voice.phase) { _, phase in
                if phase != .idle && phase != .failed { micTest.close() }
            }
            .onChange(of: voice.outputGain) { _, gain in
                speakerTest.setGain(gain)
                micTest.setOutputGain(gain)
            }
            .onChange(of: micTest.playing) { _, playing in
                if let playing { playbackEnhanced = playing }
            }
            .onDisappear { micTest.close(); speakerTest.stop() }
            .task(id: micTest.recording || micTest.playing != nil) {
                if micTest.recording { strata.reset(theme: .prismatic) }
                while !Task.isCancelled && (micTest.recording || micTest.playing != nil) {
                    if micTest.recording {
                        strata.sample(VoiceWaveform.level(rms: micTest.level))
                    }
                    strataTick &+= 1
                    do { try await Task.sleep(for: .milliseconds(33)) } catch { return }
                }
            }
    }

    private var controls: some View {
        VStack(alignment: .leading, spacing: 18) {
            Text("Only you can hear audio tests.").font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted)
            microphoneColumn
            speakerColumn
            microphoneTestCard
            if debugEnabled {
                DisclosureGroup("Audio diagnostics") { AudioDiagnosticsView(voice: voice) }
            }
        }
    }

    private var microphoneColumn: some View {
        VStack(alignment: .leading, spacing: 10) {
            IOSCurrentAudioRoute(voice: voice, input: true)
            HStack { Text("Microphone volume"); Spacer(); Text("\(voice.inputGain)%") }.font(CaperTheme.font(12)).monospacedDigit()
            CaperSlider(value: inputGain, in: 0...200, step: 1, defaultValue: 100)
                .accessibilityLabel("Test microphone volume")
                .accessibilityValue("\(voice.inputGain)%")
        }.frame(maxWidth: .infinity, alignment: .leading)
    }

    private var speakerColumn: some View {
        VStack(alignment: .leading, spacing: 10) {
            IOSCurrentAudioRoute(voice: voice, input: false)
            HStack { Text("Speaker volume"); Spacer(); Text("\(voice.outputGain)%") }.font(CaperTheme.font(12)).monospacedDigit()
            CaperSlider(value: outputGain, in: 0...200, step: 1, defaultValue: 100)
                .accessibilityLabel("Test speaker volume")
                .accessibilityValue("\(voice.outputGain)%")
        }.frame(maxWidth: .infinity, alignment: .leading)
    }

    private var hasPlayableClip: Bool {
        (micTest.hasRecording && !micTest.silent) || recordedPreview
    }

    private var showPlayhead: Bool {
        scrubFraction != nil || micTest.playing != nil
    }

    private var displayProgress: Double {
        if let scrub = scrubFraction { return scrub }
        return micTest.playing != nil ? micTest.playbackProgress : 0
    }

    private var microphoneTestCard: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(alignment: .center, spacing: 10) {
                Text("Sound check").font(CaperTheme.font(14, weight: .bold))
                Spacer()
                Button {
                    speakerTest.toggle(voice: voice)
                } label: {
                    Label(speakerTest.playing ? "Stop test" : "Test speakers",
                          systemImage: speakerTest.playing ? "stop.fill" : "speaker.wave.2.fill")
                }
                .buttonStyle(VoiceJoinButton())
                .accessibilityIdentifier("speaker-test")
                .accessibilityValue(speakerTest.playing ? "Playing" : "")
            }
            Text("Only you can hear this. Test your speakers or compare Natural and Enhanced mic audio.")
                .font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted)
            if let error = speakerTest.error { Text(error).font(CaperTheme.font(11)).foregroundStyle(CaperTheme.error) }
            Divider()
            HStack {
                Text("Microphone check").font(CaperTheme.font(12, weight: .semibold)).foregroundStyle(CaperTheme.muted)
                Spacer()
                if let started = micTest.startedAt {
                    TimelineView(.periodic(from: started, by: 0.1)) { timeline in
                        Text(String(format: "%.1fs", min(30, timeline.date.timeIntervalSince(started))))
                            .font(CaperTheme.font(11, weight: .bold)).monospacedDigit().foregroundStyle(CaperTheme.terracottaBright)
                    }
                } else if micTest.hasRecording && !micTest.silent && micTest.duration > 0 {
                    let total = NativeAudioTest.formatClock(micTest.duration)
                    let label = showPlayhead
                        ? "\(NativeAudioTest.formatClock(displayProgress * micTest.duration)) / \(total)"
                        : total
                    Text(label)
                        .font(CaperTheme.font(11, weight: .semibold)).monospacedDigit().foregroundStyle(CaperTheme.muted)
                }
            }
            GeometryReader { geo in
                Canvas { context, size in
                    let _ = strataTick
                    let inset = CGRect(origin: .zero, size: size).insetBy(dx: 8, dy: 4)
                    context.withCGContext { cg in
                        if micTest.recording {
                            let phase = CaperAccessibility.reduceMotion ? 0 : Date().timeIntervalSinceReferenceDate * 2.4
                            strata.draw(in: cg, rect: inset, scrollFraction: 0, phaseShift: phase)
                        } else if !activeWaveform.isEmpty {
                            VoiceStrataMeter.drawPreviewWave(in: cg, rect: inset, waveform: activeWaveform, progress: displayProgress, showPlayhead: showPlayhead)
                        } else {
                            cg.setStrokeColor(UIColor(CaperTheme.border).cgColor)
                            cg.setLineWidth(1.5)
                            cg.move(to: CGPoint(x: inset.minX, y: inset.midY))
                            cg.addLine(to: CGPoint(x: inset.maxX, y: inset.midY))
                            cg.strokePath()
                        }
                    }
                }
                .contentShape(Rectangle())
                .gesture(
                    DragGesture(minimumDistance: 0)
                        .onChanged { value in
                            guard !recordedPreview, micTest.hasRecording, !micTest.silent, !micTest.recording else { return }
                            let usable = max(1.0, geo.size.width - 16.0)
                            let frac = min(0.99, max(0.0, Double((value.location.x - 8.0) / usable)))
                            if scrubFraction == nil && micTest.playing != nil {
                                micTest.stopPlayback()
                            }
                            scrubFraction = frac
                        }
                        .onEnded { value in
                            guard !recordedPreview, micTest.hasRecording, !micTest.silent, !micTest.recording else {
                                scrubFraction = nil
                                return
                            }
                            let usable = max(1.0, geo.size.width - 16.0)
                            let frac = min(0.99, max(0.0, Double((value.location.x - 8.0) / usable)))
                            scrubFraction = nil
                            micTest.play(enhanced: playbackEnhanced, from: frac)
                        }
                )
            }
            .frame(height: 56)
            .background(CaperTheme.composer, in: RoundedRectangle(cornerRadius: CaperTheme.Radius.control))
            .overlay(RoundedRectangle(cornerRadius: CaperTheme.Radius.control).stroke(CaperTheme.border))
            .accessibilityElement()
            .accessibilityLabel(micTest.recording ? "Received microphone level" : hasPlayableClip ? "Recorded audio waveform" : "Microphone level inactive")

            Button {
                scrubFraction = nil
                if micTest.recording { micTest.stopRecording() }
                else { Task { await micTest.start(voice: voice) } }
            } label: {
                Label(
                    micTest.recording ? "Stop recording" : micTest.hasRecording ? "Record again" : "Mic test",
                    systemImage: micTest.recording ? "stop.fill" : micTest.hasRecording ? "arrow.counterclockwise" : "mic.fill"
                )
            }
            .buttonStyle(CaperPrimaryButton()).frame(maxWidth: .infinity)
            .accessibilityIdentifier("local-mic-test")
            .disabled(recordedPreview || (voice.phase != .idle && voice.phase != .failed && voice.phase != .connected && !micTest.recording))

            if recordedPreview { Text("TEST FIXTURE — completed local recording layout only; no microphone or playback.")
                .font(CaperTheme.font(11, weight: .bold)).foregroundStyle(CaperTheme.terracottaBright) }
            if let error = micTest.error { Text(error).font(CaperTheme.font(11)).foregroundStyle(CaperTheme.error) }
            if micTest.silent {
                Text("No audio detected. Check your microphone and try again.").font(CaperTheme.font(11)).foregroundStyle(CaperTheme.error)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if hasPlayableClip && !micTest.recording {
                HStack(spacing: 10) {
                    Button {
                        scrubFraction = nil
                        if micTest.playing != nil { micTest.stopPlayback() }
                        else { micTest.play(enhanced: playbackEnhanced, from: 0) }
                    } label: {
                        Label(micTest.playing != nil ? "Stop" : "Play",
                              systemImage: micTest.playing != nil ? "stop.fill" : "play.fill")
                    }
                    .disabled(recordedPreview)
                    .accessibilityLabel(micTest.playing != nil ? "Stop playback" : "Play")
                    Spacer()
                    Picker("Version", selection: Binding(
                        get: { playbackEnhanced },
                        set: { next in
                            playbackEnhanced = next
                            if micTest.playing != nil {
                                let p = micTest.playbackProgress
                                micTest.play(enhanced: next, from: p >= 0.98 ? 0 : p)
                            }
                        }
                    )) {
                        Text("Natural").tag(false)
                        Text("Enhanced").tag(true)
                    }
                    .pickerStyle(.segmented)
                    .frame(width: 170)
                    .disabled(recordedPreview)
                }
                .accessibilityElement(children: .contain)
                .accessibilityLabel("Recorded samples")
            }
            Divider()
            VStack(alignment: .leading, spacing: 6) {
                HStack { Text("Voice enhancement"); Spacer(); Text("\(voice.voiceProcessingStrength)%") }.font(CaperTheme.font(12)).monospacedDigit()
                Text("Cuts low rumble, evens out volume, and boosts vocal clarity.")
                    .font(CaperTheme.font(11)).foregroundStyle(CaperTheme.muted)
                CaperSlider(value: liveStrength, in: 0...100, step: 1, defaultValue: 25)
                    .accessibilityLabel("Voice processing")
                    .accessibilityValue("\(voice.voiceProcessingStrength)%")
                    .disabled(micTest.recording)
                HStack { Text("Natural"); Spacer(); Text("Enhanced") }.font(CaperTheme.font(10)).foregroundStyle(CaperTheme.muted)
            }
        }.padding(14).overlay(RoundedRectangle(cornerRadius: CaperTheme.Radius.card).stroke(CaperTheme.border))
    }

    private var activeWaveform: [UInt8] {
        if micTest.silent { return [] }
        let wave = playbackEnhanced ? micTest.enhancedWaveform : micTest.naturalWaveform
        if !wave.isEmpty { return wave }
        if recordedPreview {
            return (0..<64).map { idx in
                let t = Double(idx) / 63.0
                let v = 0.25 + 0.55 * abs(sin(t * .pi * 3.2 + (playbackEnhanced ? 0.8 : 0.0)))
                return UInt8(min(255, max(12, Int(v * 220))))
            }
        }
        return []
    }

    private var outputGain: Binding<Double> {
        Binding(get: { Double(voice.outputGain) }, set: { voice.setOutputGain(Int($0)) })
    }
    private var inputGain: Binding<Double> {
        Binding(get: { Double(voice.inputGain) }, set: { voice.setInputGain(Int($0)) })
    }
    private var liveStrength: Binding<Double> {
        Binding(get: { Double(voice.voiceProcessingStrength) }, set: { voice.setVoiceProcessingStrength(Int($0)) })
    }
    private var recordedPreview: Bool { CaperRuntime.isAudioPreview("audio-recorded") }
}
#endif

/// Web's "Connection details" (Call.tsx ConnectionDiagnostics): only counters
/// this client measures; web's join timing rows need join instrumentation.
#if os(iOS)
private struct ConnectionDetailsView: View {
    @Bindable var voice: VoiceClient
    let close: () -> Void
    @State private var copyStatus = ""
    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Text("Connection details").font(CaperTheme.font(20, weight: .bold))
                Spacer()
                Button(action: close) { CaperIcon(name: "x") }
                    .buttonStyle(SidebarIconButton()).accessibilityLabel("Close connection details").keyboardShortcut(.cancelAction)
            }
            if statisticsPreview { Text("TEST FIXTURE — synthetic statistics layout; no voice connection.")
                .font(CaperTheme.font(11, weight: .bold)).foregroundStyle(CaperTheme.terracottaBright) }
            if let stats = statisticsPreview ? previewStatistics : voice.diagnostics {
                VStack(alignment: .leading, spacing: 6) {
                    ForEach(Self.rows(stats), id: \.0) { row in AudioRouteRow(title: row.0, value: row.1) }
                }.accessibilityElement(children: .contain).accessibilityLabel("Connection statistics")
                Text("Counters reset on reconnect.").font(CaperTheme.font(11)).foregroundStyle(CaperTheme.muted)
                HStack {
                    Button("Copy connection details") { copy(stats) }.buttonStyle(VoiceJoinButton())
                    Text(copyStatus).font(CaperTheme.font(11)).foregroundStyle(CaperTheme.muted)
                }
            } else if voice.phase == .connected {
                Text("Waiting for transport statistics…").font(CaperTheme.font(11)).foregroundStyle(CaperTheme.muted)
            } else {
                Text("Join voice to see connection details.").font(CaperTheme.font(11)).foregroundStyle(CaperTheme.muted)
            }
        }.padding(22).frame(maxWidth: .infinity).background(CaperTheme.surface)
            .task(id: voice.phase) {
                while !Task.isCancelled && voice.phase == .connected {
                    await voice.refreshDiagnostics()
                    do { try await Task.sleep(for: .seconds(2)) } catch { return }
                }
            }
    }

    static func rows(_ stats: VoiceDiagnostics) -> [(String, String)] {
        func megabytes(_ bytes: Int64) -> String { String(format: "%.2f MB", Double(bytes) / 1e6) }
        func kbps(_ bits: Int?) -> String { bits.map { "\(Int((Double($0) / 1_000).rounded())) kbps" } ?? "Not observed yet" }
        func ms(_ value: Int?) -> String { value.map { "\($0) ms" } ?? "Not observed yet" }
        // Join stages appear only after this client measured a join, as on Android and desktop.
        let timing: [(String, String)] = stats.timing.map { timing in [
            ("Joined", "Joined in \(timing.joinedMs) ms"),
            ("Session + publish", "\(timing.sessionMs) ms"),
            ("Transport + state", "\(timing.transportMs) ms"),
            ("Connectivity checks", stats.checks ?? "Not observed yet"),
            ("Roster", "\(timing.rosterMs) ms"),
        ] } ?? []
        return timing + [
            ("Received", megabytes(stats.receivedBytes)),
            ("Live receive", kbps(stats.receiveBitrate)),
            ("Sent", megabytes(stats.sentBytes)),
            ("Live send", kbps(stats.sendBitrate)),
            ("Packets lost", String(stats.packetsLost)),
            ("Max jitter", ms(stats.maxJitterMs)),
            ("RTT", ms(stats.roundTripMs)),
            ("Route", stats.route == "relay" ? "TURN relay" : stats.route == "direct" ? "Direct" : "Not observed yet"),
        ]
    }

    private func copy(_ stats: VoiceDiagnostics) {
        var object: [String: Any] = [
            "receivedBytes": stats.receivedBytes, "sentBytes": stats.sentBytes,
            "receiveBitrate": stats.receiveBitrate ?? 0, "sendBitrate": stats.sendBitrate ?? 0,
            "packetsLost": stats.packetsLost, "maxJitterMs": stats.maxJitterMs ?? 0,
            "roundTripMs": stats.roundTripMs ?? 0, "route": stats.route,
        ]
        if let timing = stats.timing {
            object["join"] = "Joined in \(timing.joinedMs) ms"
            object["sessionMs"] = timing.sessionMs; object["transportMs"] = timing.transportMs; object["rosterMs"] = timing.rosterMs
            if let checks = stats.checks { object["checks"] = checks }
        }
        guard let data = try? JSONSerialization.data(withJSONObject: object, options: [.prettyPrinted, .sortedKeys]),
              let text = String(data: data, encoding: .utf8) else { copyStatus = "Copy failed; try again."; return }
        UIPasteboard.general.string = text
        copyStatus = "Copied connection details"
    }

    private var statisticsPreview: Bool { CaperRuntime.isAudioPreview("audio-statistics") }
    private var previewStatistics: VoiceDiagnostics {
        VoiceDiagnostics(receivedBytes: 65_432, sentBytes: 12_345,
                         receiveBitrate: 12_800, sendBitrate: 24_000,
                         packetsLost: 3, maxJitterMs: 17, roundTripMs: 42, route: "relay",
                         checks: "4 sent · 4 answered",
                         timing: VoiceJoinTiming(joinedMs: 812, sessionMs: 214, transportMs: 391, rosterMs: 88))
    }
}
#endif

#if os(iOS)
private struct AudioDiagnosticsView: View {
    let voice: VoiceClient
    @State private var copyStatus = ""

    var body: some View {
        TimelineView(.periodic(from: .now, by: 1)) { _ in
            let report = reportJSON
            VStack(alignment: .leading, spacing: 10) {
                Text("Local diagnostics only. No audio, device identifiers, or credentials. Nothing is uploaded.")
                    .font(CaperTheme.font(11)).foregroundStyle(CaperTheme.muted)
                if voice.phase != .connected {
                    Text("No microphone capture started. Open Mic Test or join voice first.")
                        .font(CaperTheme.font(11)).foregroundStyle(CaperTheme.muted)
                }
                Text(voice.noiseSuppressionStatus).font(CaperTheme.font(12))
                HStack {
                    Button("Copy diagnostics") {
                        UIPasteboard.general.string = report
                        copyStatus = "Copied diagnostics"
                    }
                    Text(copyStatus).font(CaperTheme.font(11))
                }
                Text(report).font(.system(size: 11, design: .monospaced)).textSelection(.enabled)
            }.accessibilityIdentifier("audio-diagnostics")
        }
    }

    private var reportJSON: String {
        let platform = "iOS"
        var values: [String: Any] = ["platform": platform, "processing": NSNull()]
        if let stats = voice.audioProcessingReport {
            values["processing"] = [
                "mode": stats.mode, "processedHops": stats.processedHops,
                "meanProcessingMs": stats.meanProcessingMs, "maxProcessingMs": stats.maxProcessingMs,
                "queuedInputMs": stats.queuedInputMs, "hopBudgetMs": 10,
            ] as [String: Any]
        }
        guard let data = try? JSONSerialization.data(withJSONObject: values, options: [.prettyPrinted, .sortedKeys]),
              let report = String(data: data, encoding: .utf8) else { return "Diagnostics unavailable." }
        return report
    }
}
#endif

private struct AudioRouteRow: View {
    let title: String
    let value: String
    var body: some View {
        HStack {
            Text(title).font(CaperTheme.font(13, weight: .bold))
            Spacer()
            Text(value).font(CaperTheme.font(13)).foregroundStyle(CaperTheme.muted).lineLimit(1)
        }
    }
}

#if os(iOS)
/// Routing remains owned by iOS. Inputs describe the active route, not a
/// fabricated list of selectable microphones; output opens the real OS picker.
private struct IOSCurrentAudioRoute: View {
    let voice: VoiceClient
    let input: Bool
    private var device: AudioDevice? {
        (input ? voice.availableInputs : voice.availableOutputs).first(where: {
            $0.id == (input ? voice.selectedInputID : voice.selectedOutputID)
        })
    }
    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 8) {
                AudioDeviceIcon(name: device?.icon(input: input) ?? (input ? "mic" : "speaker.wave.2"))
                Text(device?.name ?? "System default").font(CaperTheme.font(12)).lineLimit(1)
                Spacer(minLength: 0)
                if !input {
                    SystemAudioRoutePicker().frame(width: 44, height: 44)
                        .accessibilityLabel("Choose system audio route")
                        .accessibilityIdentifier("system-audio-route-picker")
                }
            }
            if input {
                Text("Microphone follows the system audio route.")
                    .font(CaperTheme.font(11)).foregroundStyle(CaperTheme.muted)
            }
        }.padding(10).background(CaperTheme.composer)
            .clipShape(RoundedRectangle(cornerRadius: CaperTheme.Radius.card))
            .overlay(RoundedRectangle(cornerRadius: CaperTheme.Radius.card).stroke(CaperTheme.border))
    }
}

private struct SystemAudioRoutePicker: UIViewRepresentable {
    func makeUIView(context: Context) -> MPVolumeView {
        let picker = MPVolumeView()
        picker.showsVolumeSlider = false
        picker.tintColor = UIColor(CaperTheme.text)
        picker.accessibilityLabel = "Choose system audio route"
        return picker
    }

    func updateUIView(_ view: MPVolumeView, context: Context) {}
}
#endif

extension View {
    /// macOS: a right click on an uploaded picture offers it as the image it
    /// is (copy it, copy its link, open it), as browsers do on web. iOS keeps
    /// press and hold for the message's own actions.
    @ViewBuilder func pictureMenu(_ picture: CaperPicture?) -> some View {
        #if os(macOS)
        if let picture {
            contextMenu {
                Button("Copy image") { Task { _ = try? await copyMediaImage(picture.url) } }
                Button("Copy image link") {
                    NSPasteboard.general.clearContents(); NSPasteboard.general.setString(picture.url.absoluteString, forType: .string)
                }
                Button("Open in browser") { NSWorkspace.shared.open(picture.url) }
            }
        } else { self }
        #else
        self
        #endif
    }
}
