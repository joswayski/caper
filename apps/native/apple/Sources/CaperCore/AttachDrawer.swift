import Foundation

/// The attach drawer's limit line, worded as on every client (web chat/attach.ts).
/// Drafts below the limit show nothing.
public enum AttachCapacity {
    /// How to make room once full.
    public static func hint(_ attached: Int, max: Int = AttachmentPolicy.maxAttachments) -> String? {
        attached >= max ? "Remove a file to add another." : nil
    }
}

/// Library items copy in the background, but join the draft in the order they
/// were tapped: a finished copy waits for the ones tapped before it.
struct AttachDrawerQueue {
    private(set) var order: [String] = []
    private var staged: [String: LocalAttachmentFile] = [:]

    func isPending(_ source: String) -> Bool { order.contains(source) }

    mutating func enqueue(_ source: String) {
        if !order.contains(source) { order.append(source) }
    }

    /// Stops waiting for `source`; returns its copy if it had finished, for removal.
    mutating func cancel(_ source: String) -> LocalAttachmentFile? {
        order.removeAll { $0 == source }
        return staged.removeValue(forKey: source)
    }

    /// Records a finished copy (nil when it failed) and returns the files now
    /// ready for the draft, in tap order. Callers check `isPending` first.
    mutating func finish(_ source: String, _ file: LocalAttachmentFile?) -> [LocalAttachmentFile] {
        guard order.contains(source) else { return [] }
        if let file { staged[source] = file } else { order.removeAll { $0 == source } }
        return takeReady()
    }

    /// Also drain after cancelling a tap: later copies may already be ready.
    mutating func takeReady() -> [LocalAttachmentFile] {
        var ready: [LocalAttachmentFile] = []
        while let first = order.first, let file = staged.removeValue(forKey: first) {
            order.removeFirst()
            ready.append(file)
        }
        return ready
    }
}

#if os(iOS)
import Photos
import PhotosUI
import ImageIO
import SwiftUI
import UIKit
import UniformTypeIdentifiers

/// A file in the draft, as the drawer shows it.
struct AttachDrawerFile: Equatable {
    let id: String
    let source: String?
}

/// What the drawer adds to and reads from: the channel/thread draft or a
/// profile DM draft. Closures read live state, so the drawer follows edits
/// made in the composer (removing a chip deselects its tile).
struct AttachDrawerDraft {
    let files: () -> [AttachDrawerFile]
    let add: ([LocalAttachmentFile]) -> Void
    let remove: (String) -> Void
    let canSend: () -> Bool
    let send: () -> Void
    /// False once the draft can't take files (conversation changed, uploads off); the drawer closes.
    let valid: () -> Bool
    /// Starts an inline voice note recording from `+ → Voice note`.
    var startVoiceNote: (@MainActor () -> Void)? = nil
    /// Opens the Schedule message picker from `+ → Schedule`.
    var schedule: (@MainActor () -> Void)? = nil
    /// Whether scheduling can proceed right now (draft has text or files).
    var canSchedule: @MainActor () -> Bool = { false }
}

/// What the drawer is for: adding files to a message draft, or choosing one
/// picture (profile picture, space icon). Choosing hands over a loader for the
/// picture's original bytes as soon as the drawer has closed, so GIFs keep
/// every frame; the caller opens and crops it.
enum AttachDrawerMode {
    case attach(AttachDrawerDraft)
    /// Images only, one at a time: a tap, a photo, a library pick or an image
    /// file closes the drawer. No numbers, capacity line or Send.
    case picture(title: String, pick: (@escaping () async throws -> Data) -> Void)
}

@MainActor
final class AttachDrawerLibrary: NSObject, ObservableObject, PHPhotoLibraryChangeObserver {
    @Published private(set) var status = PHPhotoLibrary.authorizationStatus(for: .readWrite)
    @Published private(set) var assets: PHFetchResult<PHAsset>?
    private var observing = false
    /// Picture choosing lists photos only, never sharing the composer's warm fetch.
    private var imagesOnly = false

    var readable: Bool { status == .authorized || status == .limited }

    /// The newest fetch, shared with the composer's warm-up so the drawer opens on it.
    private(set) static var fetched: PHFetchResult<PHAsset>?
    private var fetching: Task<Void, Never>?

    /// Every photo and video (or every photo), newest first. A fetch result is
    /// lazy: tiles read only the assets they show. Sorting a large library takes
    /// long enough to hold up the drawer's entrance, so it runs off the main actor.
    static func fetch(imagesOnly: Bool = false) async -> PHFetchResult<PHAsset> {
        let assets = await Task.detached(priority: .userInitiated) {
            let options = PHFetchOptions()
            options.sortDescriptors = [NSSortDescriptor(key: "creationDate", ascending: false)]
            options.predicate = imagesOnly
                ? NSPredicate(format: "mediaType == %d", PHAssetMediaType.image.rawValue)
                : NSPredicate(format: "mediaType == %d OR mediaType == %d",
                              PHAssetMediaType.image.rawValue, PHAssetMediaType.video.rawValue)
            return PHAsset.fetchAssets(with: options)
        }.value
        if !imagesOnly { fetched = assets }
        return assets
    }

    /// Asks once, the first time the drawer opens; later opens just read.
    func start(imagesOnly: Bool = false) {
        self.imagesOnly = imagesOnly
        status = PHPhotoLibrary.authorizationStatus(for: .readWrite)
        if status == .notDetermined {
            PHPhotoLibrary.requestAuthorization(for: .readWrite) { _ in
                Task { @MainActor [weak self] in self?.reload() }
            }
        }
        // Open on the composer's warm fetch, then catch up after the sheet is up.
        if readable, !imagesOnly, let warm = Self.fetched {
            assets = warm
            if !observing { PHPhotoLibrary.shared().register(self); observing = true }
            Task { @MainActor [weak self] in await Task.yield(); self?.reload() }
        } else {
            reload()
        }
    }

    func reload() {
        status = PHPhotoLibrary.authorizationStatus(for: .readWrite)
        guard readable else { fetching?.cancel(); assets = nil; return }
        if !observing { PHPhotoLibrary.shared().register(self); observing = true }
        fetching?.cancel()
        fetching = Task { [weak self, imagesOnly] in
            let fresh = await Self.fetch(imagesOnly: imagesOnly)
            guard let self, !Task.isCancelled, readable else { return }
            // An unchanged library keeps the grid as it is instead of rebuilding every tile.
            if let assets, assets.count == fresh.count,
               assets.firstObject?.localIdentifier == fresh.firstObject?.localIdentifier,
               assets.lastObject?.localIdentifier == fresh.lastObject?.localIdentifier { return }
            assets = fresh
        }
    }

    nonisolated func photoLibraryDidChange(_ changeInstance: PHChange) {
        Task { @MainActor [weak self] in
            guard let self else { return }
            guard let assets else { reload(); return }
            // iCloud sync reports changes constantly; only ones touching this fetch redraw the grid.
            guard let details = changeInstance.changeDetails(for: assets) else { return }
            self.assets = details.fetchResultAfterChanges
            if !imagesOnly { Self.fetched = details.fetchResultAfterChanges }
        }
    }

    func stop() {
        fetching?.cancel(); fetching = nil
        if observing { PHPhotoLibrary.shared().unregisterChangeObserver(self); observing = false }
    }

    /// Lets someone with limited access choose more items, from the drawer.
    func manageLimitedAccess() {
        guard let scene = UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene })
            .first(where: { $0.activationState == .foregroundActive }),
              var controller = scene.windows.first(where: \.isKeyWindow)?.rootViewController else { return }
        while let presented = controller.presentedViewController { controller = presented }
        PHPhotoLibrary.shared().presentLimitedLibraryPicker(from: controller)
    }

    /// Copies an item's original (or its edited version) into staging,
    /// downloading it from iCloud when needed.
    static func stage(_ identifier: String) async -> LocalAttachmentFile? {
        guard let asset = PHAsset.fetchAssets(withLocalIdentifiers: [identifier], options: nil).firstObject else { return nil }
        let resources = PHAssetResource.assetResources(for: asset)
        let video = asset.mediaType == .video
        let preferred: [PHAssetResourceType] = video ? [.fullSizeVideo, .video] : [.fullSizePhoto, .photo]
        guard let resource = preferred.lazy.compactMap({ type in resources.first { $0.type == type } }).first,
              let directory = try? AttachmentStaging.newDirectory() else { return nil }
        let name = AttachmentStaging.sanitized(resource.originalFilename)
        let url = directory.appendingPathComponent(name)
        let options = PHAssetResourceRequestOptions()
        options.isNetworkAccessAllowed = true
        let written: Bool = await withCheckedContinuation { continuation in
            PHAssetResourceManager.default().writeData(for: resource, toFile: url, options: options) { error in
                continuation.resume(returning: error == nil)
            }
        }
        guard written, var file = try? AttachmentStaging.file(at: url, name: name) else {
            try? FileManager.default.removeItem(at: directory)
            return nil
        }
        file.source = AttachDrawer.source(identifier)
        return file
    }

    deinit {
        if observing { PHPhotoLibrary.shared().unregisterChangeObserver(self) }
    }
}

/// The composer's attach drawer on iPhone and iPad: recent photos and videos
/// (with the camera first) to tap into the draft, Files, and Send. Tapping adds
/// to the draft at once, so uploads start while the person keeps choosing;
/// tapping again removes it. At the limit, other tiles dim and a tap nudges
/// the capacity line instead. In picture mode the same drawer lists photos
/// only and a single tap chooses (see `AttachDrawerMode`).
struct AttachDrawer: View {
    let mode: AttachDrawerMode
    @Environment(\.dismiss) private var dismiss
    @Environment(\.scenePhase) private var scenePhase
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @StateObject private var library = AttachDrawerLibrary()
    @State private var queue = AttachDrawerQueue()
    @State private var copies: [String: Task<Void, Never>] = [:]
    @State private var nudges = 0
    @State private var notice: String?
    @State private var showingCamera = false
    @State private var showingFiles = false
    @State private var showingPhotos = false
    @State private var photoItems: [PhotosPickerItem] = []
    @State private var expanded = false
    /// The sheet rises from the bottom edge as the scrim fades in.
    @State private var entered = false
    /// Picture mode: a camera photo, chosen once the camera has closed.
    @State private var capturedPicture: LocalAttachmentFile?
    @GestureState private var drag: CGFloat = 0

    init(draft: AttachDrawerDraft) { self.mode = .attach(draft) }
    init(mode: AttachDrawerMode) { self.mode = mode }

    nonisolated static func source(_ identifier: String) -> String { "photos:\(identifier)" }

    private var draft: AttachDrawerDraft? {
        if case .attach(let draft) = mode { return draft }
        return nil
    }
    private var picking: Bool { draft == nil }
    private var valid: Bool { draft?.valid() ?? true }
    private var files: [AttachDrawerFile] { draft?.files() ?? [] }
    private var used: Int { files.count + queue.order.count }
    private var full: Bool { !picking && used >= AttachmentPolicy.maxAttachments }
    private var cameraAvailable: Bool { UIImagePickerController.isSourceTypeAvailable(.camera) }

    var body: some View {
        GeometryReader { geometry in
            let height = geometry.size.height
            let collapsedHeight = height * 0.5
            let panelHeight = expanded ? height : collapsedHeight
            ZStack(alignment: .bottom) {
                Color.black.opacity(0.55).ignoresSafeArea()
                    .opacity(entered ? 1 : 0)
                    .onTapGesture { close() }
                    .accessibilityHidden(true)
                panel
                    .padding(.leading, geometry.safeAreaInsets.leading)
                    .padding(.trailing, geometry.safeAreaInsets.trailing)
                    .frame(height: min(height, max(collapsedHeight, panelHeight - drag)))
                    .background {
                        UnevenRoundedRectangle(topLeadingRadius: CaperTheme.Radius.dialog, topTrailingRadius: CaperTheme.Radius.dialog)
                            .fill(CaperTheme.surface).ignoresSafeArea(edges: .bottom)
                    }
                    .offset(y: max(0, drag - (panelHeight - collapsedHeight)))
                    .offset(y: entered ? 0 : collapsedHeight + geometry.safeAreaInsets.bottom)
            }
            // The surface reaches both window edges, including in landscape;
            // the controls still respect the notch and home-indicator safe areas.
            .frame(width: geometry.size.width + geometry.safeAreaInsets.leading + geometry.safeAreaInsets.trailing,
                   height: height)
            .offset(x: -geometry.safeAreaInsets.leading)
        }
        .foregroundStyle(CaperTheme.text)
        .font(CaperTheme.font(14))
        // A system medium sheet floats away from the edges on iOS 26.
        // Hosts use a transparent full-screen cover; this drawer owns its height.
        .presentationBackground(.clear)
        .accessibilityAction(.escape) { close() }
        .onAppear {
            guard !entered else { return }
            guard !reduceMotion else { entered = true; return }
            // Hosts present the cover without animation, and that transaction
            // would swallow an entrance started now; start it a turn later.
            DispatchQueue.main.async { withAnimation(CaperMotion.easeOut(CaperMotion.slow)) { entered = true } }
        }
        .task { library.start(imagesOnly: picking) }
        .onChange(of: scenePhase) { _, phase in if phase == .active { library.reload() } }
        .onChange(of: valid) { _, valid in if !valid { close() } }
        .onDisappear {
            // Copies still running belong to taps the person made; let them land
            // in the draft. Only the observer stops.
            library.stop()
        }
        .fullScreenCover(isPresented: $showingCamera, onDismiss: {
            // Closing the drawer waits for the camera to be gone.
            guard let file = capturedPicture else { return }
            capturedPicture = nil
            let url = file.url
            choose { try await Self.readStaged(url) }
        }) {
            AttachCameraPicker(imagesOnly: picking) { file in
                showingCamera = false
                guard let file else { return }
                guard let draft else { capturedPicture = file; return }
                guard draft.valid(), !full else { AttachmentStaging.remove(file.url); nudge(); return }
                draft.add([file])
            }
            .ignoresSafeArea()
        }
        .fileImporter(isPresented: $showingFiles, allowedContentTypes: picking ? [.image] : [.item],
                      allowsMultipleSelection: !picking) { result in
            guard case .success(let urls) = result else { return }
            guard let draft else {
                guard let url = urls.first else { return }
                choose { try await Task.detached(priority: .userInitiated) { try PictureFile.read(url) }.value }
                return
            }
            let room = max(0, AttachmentPolicy.maxAttachments - used)
            let files = urls.prefix(room).compactMap { try? AttachmentStaging.stage(copying: $0) }
            draft.add(files)
            if urls.count > room { notice = "Only \(room) more file\(room == 1 ? "" : "s") can be attached." }
            else if files.count < urls.count { notice = "Some files couldn’t be added." }
            else { close() }
        }
        // `.current` keeps the library's original bytes, so GIFs stay animated.
        .photosPicker(isPresented: $showingPhotos, selection: $photoItems,
                      maxSelectionCount: picking ? 1 : max(1, AttachmentPolicy.maxAttachments - used),
                      matching: picking ? PHPickerFilter.images : PHPickerFilter.any(of: [.images, .videos]), preferredItemEncoding: .current)
        .onChange(of: photoItems) { _, items in
            guard !items.isEmpty else { return }
            photoItems = []
            guard let draft else {
                guard let item = items.first else { return }
                choose { try await PictureFile.data(from: item) }
                return
            }
            Task { @MainActor in
                var picked: [LocalAttachmentFile] = []
                for item in items {
                    if let media = try? await item.loadTransferable(type: PickedAttachmentMedia.self) { picked.append(media.file) }
                }
                guard draft.valid() else { picked.forEach { AttachmentStaging.remove($0.url) }; return }
                draft.add(picked)
                if picked.count < items.count { notice = "Some items couldn’t be added." }
            }
        }
    }

    private var panel: some View {
        let files = files
        return VStack(alignment: .leading, spacing: 0) {
            VStack(spacing: 0) {
                Button {
                    withAnimation(reduceMotion ? nil : CaperMotion.easeOut(CaperMotion.base)) { expanded.toggle() }
                } label: {
                    Capsule().fill(CaperTheme.muted).frame(width: 36, height: 5)
                        .frame(maxWidth: .infinity, minHeight: 28)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(expanded ? "Collapse \(drawerName)" : "Expand \(drawerName)")
                .accessibilityIdentifier("attach-drawer-resize")
                header
            }
            .contentShape(Rectangle())
            // Measured on the screen: the header moves with the drawer, so in its
            // own space the finger seemed to travel less each frame and the
            // drawer jittered behind it.
            .simultaneousGesture(DragGesture(coordinateSpace: .global)
                .updating($drag) { value, state, _ in state = value.translation.height }
                .onEnded { value in
                    let travel = value.predictedEndTranslation.height
                    if !expanded && travel > 80 { close() }
                    else if abs(travel) > 40 {
                        withAnimation(reduceMotion ? nil : CaperMotion.easeOut(CaperMotion.base)) { expanded = travel < 0 }
                    }
                })
            content(files)
            Divider().overlay(CaperTheme.border)
            toolbar
        }
        .overlay(alignment: .bottomTrailing) { if let draft { sendButton(draft, files) } }
        .overlay(alignment: .topTrailing) {
            Button { close() } label: {
                CaperIcon(name: "x", size: 18).frame(width: 44, height: 28).contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .foregroundStyle(CaperTheme.muted)
            .accessibilityLabel("Close \(drawerName)")
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(picking ? "picture-drawer" : "attach-drawer")
    }

    private var drawerName: String { picking ? "picture chooser" : "attachment drawer" }

    private func close() { withoutPresentationAnimation { dismiss() } }

    /// Picture mode: closes, then hands over the picture's loader.
    private func choose(_ load: @escaping () async throws -> Data) {
        guard case .picture(_, let pick) = mode else { return }
        pick(load)
        close()
    }

    /// Reads a staged copy's bytes unchanged, then removes the copy.
    private static func readStaged(_ url: URL) async throws -> Data {
        try await Task.detached(priority: .userInitiated) {
            defer { AttachmentStaging.remove(url) }
            return try PictureFile.read(url)
        }.value
    }

    // MARK: Header

    private var title: String {
        if case .picture(let title, _) = mode { return title }
        return "Attach"
    }

    private var header: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(title).font(CaperTheme.font(15, weight: .bold))
            if let hint = (picking ? nil : AttachCapacity.hint(used)) ?? notice {
                Text(hint).font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted)
                    .modifier(LimitNudge(nudges: reduceMotion ? 0 : CGFloat(nudges)))
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 16).padding(.top, 18).padding(.bottom, 10)
        .animation(reduceMotion ? nil : CaperMotion.easeOut(CaperMotion.slow), value: nudges)
    }

    // MARK: Library

    @ViewBuilder private func content(_ files: [AttachDrawerFile]) -> some View {
        switch library.status {
        case .denied, .restricted:
            accessMessage(library.status == .restricted
                ? "Photo access is restricted on this device."
                : picking ? "Caper can’t see your photos. Allow access in Settings, or choose a photo."
                    : "Caper can’t see your photos. Allow access in Settings, or choose items one at a time.",
                settings: library.status == .denied)
        default:
            VStack(spacing: 0) {
                if library.status == .limited {
                    HStack(spacing: 8) {
                        Text("Caper can see only the photos you allowed.").font(CaperTheme.font(12)).foregroundStyle(CaperTheme.muted)
                        Spacer(minLength: 4)
                        Button("Manage") { library.manageLimitedAccess() }
                            .font(CaperTheme.font(12, weight: .bold)).foregroundStyle(CaperTheme.text)
                    }
                    .padding(.horizontal, 16).padding(.bottom, 8)
                }
                AttachLibraryGrid(assets: library.assets, status: library.status, selection: Self.selection(files), attached: files.count,
                                  pending: queue.order, full: full, picking: picking, cameraAvailable: cameraAvailable,
                                  camera: { if full { nudge() } else { showingCamera = true } },
                                  tap: { source, identifier, draftID in
                                      if picking { choosePhoto(identifier) }
                                      else { toggle(source, identifier: identifier, draftID: draftID) }
                                  })
                    .equatable()
            }
        }
    }

    /// Library source -> its place in the draft.
    private static func selection(_ files: [AttachDrawerFile]) -> [String: AttachDrawerSelection] {
        var order: [String: AttachDrawerSelection] = [:]
        for (index, file) in files.enumerated() {
            if let source = file.source, order[source] == nil { order[source] = AttachDrawerSelection(position: index + 1, id: file.id) }
        }
        return order
    }

    private func accessMessage(_ text: String, settings: Bool) -> some View {
        VStack(spacing: 14) {
            Text(text).multilineTextAlignment(.center).foregroundStyle(CaperTheme.muted)
            if settings {
                Button("Open Settings") {
                    if let url = URL(string: UIApplication.openSettingsURLString) { UIApplication.shared.open(url) }
                }
                .buttonStyle(CaperPrimaryButton())
            }
            Button(picking ? "Choose a photo" : "Choose photos and videos") { if full { nudge() } else { showingPhotos = true } }
                .font(CaperTheme.font(14, weight: .bold))
            if cameraAvailable {
                Button(picking ? "Take a photo" : "Take a photo or video") { if full { nudge() } else { showingCamera = true } }
                    .font(CaperTheme.font(14, weight: .bold))
            }
        }
        .padding(24)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    // MARK: Toolbar and Send

    private var toolbar: some View {
        HStack(spacing: 0) {
            // Picture mode: the full library picker, for photos past the grid.
            toolbarItem("Photos", icon: "images", selected: true) { if picking { showingPhotos = true } }
                .accessibilityAddTraits(.isSelected)
                .accessibilityIdentifier("attach-drawer-photos")
            toolbarItem("Files", icon: "paperclip", selected: false) { if full { nudge() } else { showingFiles = true } }
                .accessibilityIdentifier("attach-drawer-files")
            if let startVoiceNote = draft?.startVoiceNote {
                toolbarItem("Voice note", icon: "audio-lines", selected: false) {
                    close()
                    startVoiceNote()
                }
                .accessibilityIdentifier("attach-drawer-voice-note")
            }
            if let schedule = draft?.schedule {
                let enabled = draft?.canSchedule() ?? false
                toolbarItem("Schedule", icon: "clock", selected: false) {
                    guard enabled else {
                        UINotificationFeedbackGenerator().notificationOccurred(.warning)
                        return
                    }
                    close()
                    schedule()
                }
                .opacity(enabled ? 1 : 0.45)
                .accessibilityIdentifier("attach-drawer-schedule")
            }
        }
        .padding(.horizontal, 12).padding(.top, 6).padding(.bottom, 4)
    }

    private func toolbarItem(_ title: String, icon: String, selected: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            VStack(spacing: 4) {
                CaperIcon(name: icon, size: 20)
                Text(title).font(CaperTheme.font(11, weight: selected ? .bold : .regular))
            }
            .foregroundStyle(selected ? CaperTheme.text : CaperTheme.muted)
            .frame(maxWidth: .infinity, minHeight: 48)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }

    @ViewBuilder private func sendButton(_ draft: AttachDrawerDraft, _ files: [AttachDrawerFile]) -> some View {
        if !files.isEmpty || !queue.order.isEmpty {
            AttachDrawerSendButton(draft: draft, copying: !queue.order.isEmpty) { close() }
                .padding(.trailing, 16).padding(.bottom, 72)
                .modifier(Entrance.chip)
        }
    }

    // MARK: Selection

    /// Picture mode: the tapped photo's original (or edited) bytes, downloaded
    /// from iCloud when needed while the editor shows its progress.
    private func choosePhoto(_ identifier: String) {
        UISelectionFeedbackGenerator().selectionChanged()
        choose {
            guard let file = await AttachDrawerLibrary.stage(identifier) else { throw PictureError.unreadable }
            return try await Self.readStaged(file.url)
        }
    }

    private func toggle(_ source: String, identifier: String, draftID: String?) {
        guard let draft else { return }
        if let draftID { draft.remove(draftID); notice = nil; return }
        if queue.isPending(source) {
            copies.removeValue(forKey: source)?.cancel()
            if let staged = queue.cancel(source) { AttachmentStaging.remove(staged.url) }
            let ready = queue.takeReady()
            if draft.valid() { draft.add(ready) } else { ready.forEach { AttachmentStaging.remove($0.url) } }
            notice = nil
            return
        }
        guard !full else { nudge(); return }
        notice = nil
        queue.enqueue(source)
        UISelectionFeedbackGenerator().selectionChanged()
        copies[source] = Task { @MainActor in
            let file = await AttachDrawerLibrary.stage(identifier)
            copies[source] = nil
            guard !Task.isCancelled, queue.isPending(source) else {
                if let file { AttachmentStaging.remove(file.url) }
                return
            }
            if file == nil { notice = "That item couldn’t be added. Check your connection and try again." }
            let ready = queue.finish(source, file)
            guard draft.valid() else { ready.forEach { AttachmentStaging.remove($0.url) }; return }
            draft.add(ready)
        }
    }

    private func nudge() {
        nudges += 1
        UINotificationFeedbackGenerator().notificationOccurred(.warning)
    }
}

/// Send keeps its icon while items are picked and copied, and only steps back
/// to neutral chrome until they're in (as on Android), rather than swapping to
/// a spinner on every pick. It reads the draft itself, so upload progress
/// redraws just this button.
private struct AttachDrawerSendButton: View {
    let draft: AttachDrawerDraft
    let copying: Bool
    let sent: () -> Void
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        let ready = draft.canSend() && !copying
        Button {
            draft.send()
            sent()
        } label: {
            CaperIcon(name: "send", size: 20)
                .frame(width: 52, height: 52)
                .foregroundStyle(ready ? CaperTheme.onAction : CaperTheme.muted)
                .background(ready ? CaperTheme.action : CaperTheme.raised, in: Circle())
                .overlay(Circle().strokeBorder(ready ? Color.clear : CaperTheme.border))
        }
        .buttonStyle(.plain)
        .disabled(!ready)
        .animation(reduceMotion ? nil : CaperMotion.easeOut(CaperMotion.fast), value: ready)
        .accessibilityLabel(ready ? "Send message" : "Uploading attachments")
        .accessibilityIdentifier("attach-drawer-send")
    }
}

/// Where a library item sits in the draft.
struct AttachDrawerSelection: Equatable {
    let position: Int
    let id: String
}

/// The library grid. The drawer redraws on every frame of a resize drag and on
/// every upload-progress tick; comparing only what the tiles show
/// (`equatable()`) keeps those redraws from rebuilding the grid.
private struct AttachLibraryGrid: View, Equatable {
    let assets: PHFetchResult<PHAsset>?
    let status: PHAuthorizationStatus
    /// Library source -> its place in the draft.
    let selection: [String: AttachDrawerSelection]
    /// How many files the draft holds; copies join after them.
    let attached: Int
    /// Sources still copying, in tap order.
    let pending: [String]
    let full: Bool
    /// A tap chooses at once (picture mode).
    let picking: Bool
    let cameraAvailable: Bool
    let camera: () -> Void
    let tap: (_ source: String, _ identifier: String, _ draftID: String?) -> Void
    /// How many library items the grid lists; grows as it scrolls.
    @State private var shown = 240

    static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.assets === rhs.assets && lhs.status == rhs.status && lhs.selection == rhs.selection
            && lhs.attached == rhs.attached && lhs.pending == rhs.pending && lhs.full == rhs.full && lhs.picking == rhs.picking
            && lhs.cameraAvailable == rhs.cameraAvailable
    }

    private var readable: Bool { status == .authorized || status == .limited }

    var body: some View {
        let count = min(assets?.count ?? 0, shown)
        ScrollView {
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 88), spacing: 2)], spacing: 2) {
                if cameraAvailable {
                    Button(action: camera) {
                        Color.clear.aspectRatio(1, contentMode: .fit)
                            .background(CaperTheme.raised)
                            .overlay(CaperIcon(name: "camera", size: 26).foregroundStyle(CaperTheme.muted))
                            .opacity(full ? 0.4 : 1)
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(picking ? "Take a photo" : "Camera")
                    .accessibilityIdentifier("attach-drawer-camera")
                }
                if let assets {
                    ForEach(0..<count, id: \.self) { index in
                        let asset = assets.object(at: index)
                        let source = AttachDrawer.source(asset.localIdentifier)
                        let selected = selection[source]
                        let queued = pending.firstIndex(of: source)
                        let copying = queued != nil
                        Button { tap(source, asset.localIdentifier, selected?.id) } label: {
                            // A tap shows its place at once (as on Android); the copy
                            // landing in the draft keeps the same number, in tap order.
                            AttachLibraryTile(asset: asset, order: selected?.position ?? queued.map { attached + $0 + 1 },
                                              dimmed: full && selected == nil && !copying)
                            .id(asset.localIdentifier)
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(AttachLibraryTile.label(asset))
                        .accessibilityValue(selected.map { "Attached \($0.position)" }
                            ?? (copying ? "Adding" : full ? "Attachment limit reached" : ""))
                        .accessibilityAddTraits(selected != nil ? .isSelected : [])
                        .accessibilityIdentifier("attach-drawer-tile")
                        .onAppear { if index >= count - 30 && count < assets.count { shown += 240 } }
                    }
                }
            }
            .padding(.horizontal, 2)
            // Keep the last row clear of the floating Send button.
            .padding(.bottom, 72)
        }
        .accessibilityIdentifier("attach-drawer-grid")
        .overlay {
            if status == .notDetermined {
                ProgressView().tint(CaperTheme.muted)
            } else if readable && assets?.count == 0 {
                Text(picking ? "No photos yet." : "No photos or videos yet.").font(CaperTheme.font(13)).foregroundStyle(CaperTheme.muted)
            }
        }
    }
}

/// What gallery tiles keep between scrolls and drawer openings, so a tile shows
/// its thumbnail and plays its GIF as soon as it appears. The composer warms it
/// before the drawer opens. NSCache gives the memory back under pressure.
@MainActor
enum AttachGalleryCache {
    private final class Frames {
        let original: AttachmentOriginal
        init(_ original: AttachmentOriginal) { self.original = original }
    }

    private static let thumbnails: NSCache<NSString, UIImage> = {
        let cache = NSCache<NSString, UIImage>()
        cache.totalCostLimit = 16 * 1024 * 1024
        cache.countLimit = 80
        return cache
    }()
    private static let animations: NSCache<NSString, Frames> = {
        let cache = NSCache<NSString, Frames>()
        cache.totalCostLimit = 24 * 1024 * 1024
        cache.countLimit = 16
        return cache
    }()
    private static let lifecycleObservers: [NSObjectProtocol] = {
        let center = NotificationCenter.default
        let memory = center.addObserver(forName: UIApplication.didReceiveMemoryWarningNotification, object: nil, queue: .main) { _ in
            MainActor.assumeIsolated { clearCaches() }
        }
        let background = center.addObserver(forName: UIApplication.didEnterBackgroundNotification, object: nil, queue: .main) { _ in
            MainActor.assumeIsolated { clearCaches() }
        }
        return [memory, background]
    }()
    /// GIFs whose originals could not be decoded within the limits; they stay stills.
    private static var stills: Set<String> = []
    private static var stillsOrder: [String] = []
    private static let maxStills = 512
    private static var warmed: Date?

    /// Tiles are about 90-130pt wide; larger thumbnails only cost decode time and memory.
    private static let thumbnailPoints: CGFloat = 120
    /// The newest items the composer prepares before the drawer opens: enough to fill the initial viewport.
    private static let warmCount = 24

    private static func clearCaches() {
        thumbnails.removeAllObjects()
        animations.removeAllObjects()
        warmed = nil
    }

    private static func markStill(_ key: String) {
        guard stills.insert(key).inserted else { return }
        stillsOrder.append(key)
        if stillsOrder.count > maxStills {
            let overflow = stillsOrder.count - maxStills
            for old in stillsOrder.prefix(overflow) { stills.remove(old) }
            stillsOrder.removeFirst(overflow)
        }
    }

    /// An edited item keeps its identifier, so it is cached by version too.
    static func key(_ asset: PHAsset) -> String {
        "\(asset.localIdentifier)|\(asset.modificationDate?.timeIntervalSince1970 ?? 0)"
    }

    /// Read from the fetched asset itself: asking PhotoKit for its resources on
    /// every render made scrolling stutter. The original's type is still checked
    /// before it is decoded.
    static func isGIF(_ asset: PHAsset) -> Bool {
        asset.mediaType == .image && asset.playbackStyle == .imageAnimated
    }

    static func thumbnail(_ key: String) -> UIImage? { thumbnails.object(forKey: key as NSString) }

    /// Asks PhotoKit for a tile-sized thumbnail. `deliver` may run twice, a quick
    /// degraded image first; only the final one is cached.
    @discardableResult
    static func requestThumbnail(_ asset: PHAsset, scale: CGFloat, allowNetwork: Bool = true,
                                 deliver: @escaping @MainActor (UIImage) -> Void = { _ in }) -> PHImageRequestID {
        _ = lifecycleObservers
        let key = key(asset)
        let options = PHImageRequestOptions()
        options.deliveryMode = .opportunistic
        options.resizeMode = .fast
        options.isNetworkAccessAllowed = allowNetwork
        let side = thumbnailPoints * scale
        return PHImageManager.default().requestImage(for: asset, targetSize: CGSize(width: side, height: side),
                                                     contentMode: .aspectFill, options: options) { result, info in
            let degraded = (info?[PHImageResultIsDegradedKey] as? Bool) ?? false
            Task { @MainActor in
                guard let result else { return }
                if !degraded {
                    let pixels = result.size.width * result.scale * result.size.height * result.scale
                    thumbnails.setObject(result, forKey: key as NSString, cost: Int(pixels) * 4)
                }
                deliver(result)
            }
        }
    }

    /// A GIF's frames, decoded once and then shared by every tile showing it.
    /// Cancelling stops the decode; a cancelled GIF is tried again next time.
    static func animation(for asset: PHAsset) async -> AttachmentOriginal? {
        _ = lifecycleObservers
        let key = key(asset)
        if let cached = animations.object(forKey: key as NSString) { return cached.original }
        guard isGIF(asset), !stills.contains(key), let original = await originalData(asset), !Task.isCancelled else { return nil }
        guard original.data.count <= 16 * 1024 * 1024, let type = original.type, UTType(type)?.conforms(to: .gif) == true else {
            markStill(key)
            return nil
        }
        let data = original.data
        let worker = Task.detached(priority: .userInitiated) { () -> AttachmentOriginal? in
            guard let source = CGImageSourceCreateWithData(data as CFData, [kCGImageSourceShouldCache: false] as CFDictionary) else { return nil }
            return try? AttachmentImageLoader.decodeAnimation(source, maxPixelSize: 240, maxFrames: 200, byteLimit: 2 * 1024 * 1024)
        }
        let result = await withTaskCancellationHandler { await worker.value } onCancel: { worker.cancel() }
        guard !Task.isCancelled else { return nil }
        guard let result else { markStill(key); return nil }
        let bytes = result.images.reduce(0) { $0 + $1.bytesPerRow * $1.height }
        animations.setObject(Frames(result), forKey: key as NSString, cost: bytes)
        return result
    }

    /// The local original; cloud-only GIFs are not downloaded just to animate a tile.
    private static func originalData(_ asset: PHAsset) async -> (data: Data, type: String?)? {
        let options = PHImageRequestOptions()
        options.version = .original
        options.deliveryMode = .highQualityFormat
        options.isNetworkAccessAllowed = false
        return await withCheckedContinuation { continuation in
            PHImageManager.default().requestImageDataAndOrientation(for: asset, options: options) { data, type, _, _ in
                continuation.resume(returning: data.map { ($0, type) })
            }
        }
    }

    /// Called while a composer is on screen: reads the library and prepares the
    /// newest local thumbnails, so the drawer opens filled. GIF decoding waits
    /// until the drawer opens and tiles appear. Never asks for access.
    static func warm() {
        _ = lifecycleObservers
        let status = PHPhotoLibrary.authorizationStatus(for: .readWrite)
        guard status == .authorized || status == .limited else { return }
        if let warmed, Date().timeIntervalSince(warmed) < 30 { return }
        warmed = Date()
        let scale = UIApplication.shared.connectedScenes.compactMap { ($0 as? UIWindowScene)?.screen.scale }.first ?? 3
        Task { @MainActor in
            let assets = await AttachDrawerLibrary.fetch()
            let newest = (0..<min(assets.count, warmCount)).map { assets.object(at: $0) }
            for asset in newest where thumbnail(key(asset)) == nil {
                requestThumbnail(asset, scale: scale, allowNetwork: false)
            }
        }
    }
}

/// Plays decoded GIF frames with Core Animation, so a screen full of GIFs costs
/// no SwiftUI updates per frame.
private struct AttachGalleryAnimationView: UIViewRepresentable {
    let animation: AttachmentOriginal

    final class Coordinator { var first: CGImage? }

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeUIView(context: Context) -> UIView {
        let view = UIView()
        view.isUserInteractionEnabled = false
        view.clipsToBounds = true
        view.layer.contentsGravity = .resizeAspectFill
        return view
    }

    func updateUIView(_ view: UIView, context: Context) {
        guard context.coordinator.first !== animation.images.first else { return }
        context.coordinator.first = animation.images.first
        view.layer.removeAnimation(forKey: "frames")
        view.layer.contents = animation.images.first
        let total = animation.durations.reduce(0, +)
        guard animation.images.count > 1, total > 0 else { return }
        // Discrete key times bracket each frame, so there is one more than there are frames.
        var elapsed = 0.0
        var times: [NSNumber] = [0]
        for duration in animation.durations {
            elapsed += duration
            times.append(NSNumber(value: min(1, elapsed / total)))
        }
        let frames = CAKeyframeAnimation(keyPath: "contents")
        frames.values = animation.images
        frames.keyTimes = times
        frames.calculationMode = .discrete
        frames.duration = total
        frames.repeatCount = .infinity
        frames.isRemovedOnCompletion = false
        view.layer.add(frames, forKey: "frames")
    }
}

private struct AttachLibraryTile: View {
    let asset: PHAsset
    let order: Int?
    let dimmed: Bool
    @State private var image: UIImage?
    @State private var request: PHImageRequestID?
    @State private var frames: AttachmentOriginal?
    @State private var shown = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.scenePhase) private var scenePhase
    @Environment(\.displayScale) private var displayScale

    /// Every GIF on screen plays, unless motion is reduced or the app is in the background.
    private var playing: Bool {
        shown && !reduceMotion && scenePhase == .active && AttachGalleryCache.isGIF(asset)
    }

    var body: some View {
        Color.clear.aspectRatio(1, contentMode: .fit)
            .background(CaperTheme.raised)
            .overlay {
                if let frames, !frames.images.isEmpty {
                    AttachGalleryAnimationView(animation: frames)
                } else if let still = image ?? AttachGalleryCache.thumbnail(AttachGalleryCache.key(asset)) {
                    Image(uiImage: still).resizable().scaledToFill()
                }
            }
            .clipShape(RoundedRectangle(cornerRadius: CaperTheme.Radius.item))
            .overlay { if order != nil { RoundedRectangle(cornerRadius: CaperTheme.Radius.item).fill(CaperTheme.blackout.opacity(0.25)) } }
            .overlay { RoundedRectangle(cornerRadius: CaperTheme.Radius.item).strokeBorder(order != nil ? CaperTheme.terracotta : .clear, lineWidth: 3) }
            .overlay(alignment: .topTrailing) {
                Group {
                    if let order {
                        Text("\(order)").font(CaperTheme.font(12, weight: .bold)).foregroundStyle(CaperTheme.text)
                            .frame(width: 24, height: 24).background(CaperTheme.terracotta, in: Circle())
                            .modifier(Entrance.chip)
                    }
                }
                .padding(6)
            }
            .overlay(alignment: .bottomLeading) {
                if asset.mediaType == .video || AttachGalleryCache.isGIF(asset) {
                    HStack(spacing: 4) {
                        if asset.mediaType == .video {
                            Image(systemName: "play.fill")
                            Text(String(format: "%d:%02d", Int(asset.duration) / 60, Int(asset.duration) % 60))
                        } else {
                            Text("GIF")
                        }
                    }
                        .font(CaperTheme.font(11, weight: .bold).monospacedDigit()).foregroundStyle(CaperTheme.text)
                        .padding(.horizontal, 5).padding(.vertical, 2)
                        .background(CaperTheme.blackout.opacity(0.7), in: RoundedRectangle(cornerRadius: CaperTheme.Radius.small))
                        .padding(5)
                }
            }
            .opacity(dimmed ? 0.4 : 1)
            .contentShape(Rectangle())
            .onAppear { shown = true; load() }
            .onDisappear {
                shown = false
                if let request { PHImageManager.default().cancelImageRequest(request) }
                request = nil; image = nil
            }
            .task(id: playing) {
                guard playing else { frames = nil; return }
                frames = await AttachGalleryCache.animation(for: asset)
            }
    }

    /// Read by the tile's button, which VoiceOver activates.
    static func label(_ asset: PHAsset) -> String {
        let date = asset.creationDate.map { CaperDates.written($0, .abbreviated) } ?? ""
        if asset.mediaType == .video { return "Video, \(Int(asset.duration)) seconds, \(date)" }
        return "\(AttachGalleryCache.isGIF(asset) ? "GIF" : "Photo"), \(date)"
    }

    private func load() {
        guard image == nil, request == nil else { return }
        if let cached = AttachGalleryCache.thumbnail(AttachGalleryCache.key(asset)) { image = cached; return }
        request = AttachGalleryCache.requestThumbnail(asset, scale: displayScale) { result in image = result }
    }
}

/// The system camera for one photo or video (or only a photo), staged like any picked file.
struct AttachCameraPicker: UIViewControllerRepresentable {
    var imagesOnly = false
    let finish: (LocalAttachmentFile?) -> Void

    func makeUIViewController(context: Context) -> UIImagePickerController {
        let picker = UIImagePickerController()
        picker.sourceType = .camera
        picker.mediaTypes = imagesOnly ? [UTType.image.identifier] : [UTType.image.identifier, UTType.movie.identifier]
        if !imagesOnly { picker.videoQuality = .typeHigh }
        picker.delegate = context.coordinator
        return picker
    }

    func updateUIViewController(_ controller: UIImagePickerController, context: Context) {}

    func makeCoordinator() -> Coordinator { Coordinator(finish: finish) }

    final class Coordinator: NSObject, UIImagePickerControllerDelegate, UINavigationControllerDelegate {
        let finish: (LocalAttachmentFile?) -> Void
        init(finish: @escaping (LocalAttachmentFile?) -> Void) { self.finish = finish }

        func imagePickerController(_ picker: UIImagePickerController, didFinishPickingMediaWithInfo info: [UIImagePickerController.InfoKey: Any]) {
            var file: LocalAttachmentFile?
            if let url = info[.mediaURL] as? URL {
                file = try? AttachmentStaging.stage(copying: url, filename: "Video.\(url.pathExtension.isEmpty ? "mov" : url.pathExtension)")
            } else if let image = info[.originalImage] as? UIImage, let data = image.jpegData(compressionQuality: 0.92) {
                file = try? AttachmentStaging.stage(data: data, filename: "Photo.jpg")
            }
            finish(file)
        }

        func imagePickerControllerDidCancel(_ picker: UIImagePickerController) { finish(nil) }
    }
}
#endif
