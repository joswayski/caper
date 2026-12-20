#if os(macOS)
import AppKit

/// Pure AppKit Caper Clicker view backed by `CaperClickerEngine` and
/// `AppKitSquishyCaperView`. Replaces `NSHostingController(CaperClickerView)` on
/// macOS so opening Caper Clicker from Settings or Sign-in never triggers
/// SwiftUI/AppKit nested-sheet crashes and follows both Obsidian and Paper themes.
@MainActor final class AppKitCaperClickerView: AppKitSettingsDialog {
    private let model: AppModel
    private let engine = CaperClickerEngine()
    private var buyMode: CaperClickerBuyMode = .one
    private var confirmReset = false
    private var timer: Timer?
    private var lastTick = ContinuousClock.now
    private var sinceSave: Double = 0

    private let countLabel = AppKitKit.label("0 capers", size: 28, weight: .heavy, wraps: false, selectable: true)
    private let rateLabel = AppKitKit.label("0/s · +1/squish", size: 12, color: AppKitKit.muted, wraps: false, selectable: true)
    private let badgesRow = NSStackView()
    private let frenzyPill = AppKitKit.label("", size: 11, weight: .bold, wraps: false)
    private let comboPill = AppKitKit.label("", size: 11, weight: .bold, wraps: false)
    private let arena = NSView()
    private let caper = AppKitSquishyCaperView()
    private let bannerLabel = AppKitKit.label("", size: 12, weight: .semibold, color: AppKitKit.terracottaBright)
    private lazy var goldenButton: AppKitKitButton = {
        let button = AppKitKitButton("Golden Caper!", kind: .primary) { [weak self] in
            guard let self else { return }
            self.engine.claimGolden()
            SquishyCaperSounds.shared.play(.dizzy, pokeIndex: self.engine.totalClicks)
            self.render()
        }
        button.minimumHeight = 28
        button.isHidden = true
        return button
    }()
    private let earnedLabel = AppKitKit.label(" ", size: 13, weight: .bold, color: AppKitKit.terracottaBright, wraps: false)
    private let tipLabel = AppKitKit.label("", size: 12, color: AppKitKit.muted, selectable: true)

    private let upgradesSection = AppKitKit.stack([], spacing: 8)
    private let upgradesList = AppKitKit.stack([], spacing: 6)
    private let generatorsList = AppKitKit.stack([], spacing: 6)
    private let achievementsHeader = AppKitKit.label("Badges (0/0)", size: 11, weight: .bold, color: AppKitKit.muted, selectable: true)
    private let achievementsList = AppKitKit.stack([], spacing: 6)
    private let statsLabel = AppKitKit.label("", size: 12, color: AppKitKit.muted, selectable: true)
    private var buyModeButtons: [CaperClickerBuyMode: AppKitKitButton] = [:]
    private lazy var resetCancel = AppKitKitButton("Cancel") { [weak self] in
        self?.confirmReset = false
        self?.render()
    }
    private lazy var resetButton = AppKitKitButton("Reset", kind: .destructive) { [weak self] in
        guard let self else { return }
        if self.confirmReset {
            self.engine.reset()
            self.confirmReset = false
        } else {
            self.confirmReset = true
        }
        self.render()
    }

    private var upgradeRows: [String: (button: AppKitKitButton, costLabel: NSTextField)] = [:]
    private var generatorRows: [String: (button: AppKitKitButton, titleLabel: NSTextField, ownedLabel: NSTextField, costLabel: NSTextField)] = [:]
    private var achievementRows: [String: (card: NSView, titleLabel: NSTextField)] = [:]
    private var shownUpgradeIDs: [String] = []

    init(model: AppModel, close: @escaping () -> Void) {
        self.model = model
        super.init(
            title: "Caper Clicker",
            detail: "",
            closeLabel: "Close Caper Clicker",
            identifier: "caper-clicker",
            close: close
        )
        CaperClickerEngine.isEasterEggUnlocked = true
        buildContent()
        render()
        NotificationCenter.default.addObserver(
            self,
            selector: #selector(handleThemeChange),
            name: CaperThemeStore.didChangeNotification,
            object: nil
        )
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    isolated deinit {
        timer?.invalidate()
        engine.save()
        NotificationCenter.default.removeObserver(self)
    }

    @objc private func handleThemeChange() {
        layer?.backgroundColor = AppKitKit.surface.cgColor
        render()
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil {
            caper.isActive = true
            startTimer()
        } else {
            stopTimer()
            caper.isActive = false
            engine.save()
        }
    }

    private func startTimer() {
        guard timer == nil else { return }
        lastTick = ContinuousClock.now
        let t = Timer(timeInterval: 0.1, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.step() }
        }
        RunLoop.main.add(t, forMode: .common)
        timer = t
    }

    private func stopTimer() {
        timer?.invalidate()
        timer = nil
    }

    private func step() {
        guard window != nil, !isHiddenOrHasHiddenAncestor else { return }
        let now = ContinuousClock.now
        let elapsed = lastTick.duration(to: now)
        lastTick = now
        let dt = Double(elapsed.components.seconds) + Double(elapsed.components.attoseconds) / 1e18
        engine.tick(dt: dt)
        sinceSave += dt
        if sinceSave >= 10 {
            sinceSave = 0
            engine.save()
        }
        render()
    }

    private func buildContent() {
        countLabel.alignment = .center
        rateLabel.alignment = .center
        earnedLabel.alignment = .center
        tipLabel.alignment = .center
        bannerLabel.alignment = .center

        for pill in [frenzyPill, comboPill] {
            pill.wantsLayer = true
            pill.layer?.cornerRadius = 10
            pill.isHidden = true
        }
        badgesRow.orientation = .horizontal
        badgesRow.spacing = 8
        badgesRow.alignment = .centerY
        badgesRow.addArrangedSubview(frenzyPill)
        badgesRow.addArrangedSubview(comboPill)

        caper.translatesAutoresizingMaskIntoConstraints = false
        caper.onReportSquishes = { [weak model] squishes, flings in
            model?.reportSquishes(squishes: squishes, flings: flings)
        }
        caper.onSquish = { [weak self] flung, power in
            guard let self else { return }
            self.engine.squish(flung: flung, power: power)
            self.render()
        }

        arena.translatesAutoresizingMaskIntoConstraints = false
        arena.addSubview(caper)
        arena.addSubview(bannerLabel)
        arena.addSubview(goldenButton)
        bannerLabel.translatesAutoresizingMaskIntoConstraints = false
        NSLayoutConstraint.activate([
            arena.heightAnchor.constraint(equalToConstant: 204),
            caper.centerXAnchor.constraint(equalTo: arena.centerXAnchor),
            caper.centerYAnchor.constraint(equalTo: arena.centerYAnchor),
            caper.widthAnchor.constraint(equalToConstant: 196),
            caper.heightAnchor.constraint(equalToConstant: 196),
            bannerLabel.leadingAnchor.constraint(equalTo: arena.leadingAnchor),
            bannerLabel.trailingAnchor.constraint(equalTo: arena.trailingAnchor),
            bannerLabel.topAnchor.constraint(equalTo: arena.topAnchor),
            goldenButton.centerXAnchor.constraint(equalTo: arena.centerXAnchor),
            goldenButton.topAnchor.constraint(equalTo: arena.topAnchor, constant: 4),
        ])

        let hero = AppKitKit.stack([countLabel, rateLabel, badgesRow, arena, earnedLabel, tipLabel], spacing: 6, alignment: .centerX)
        AppKitKit.fillWidth(arena, of: hero)
        AppKitKit.fillWidth(tipLabel, of: hero)

        let upgradesTitle = AppKitKit.label("Upgrades", size: 12, weight: .bold, color: AppKitKit.muted, selectable: true)
        upgradesSection.addArrangedSubview(upgradesTitle)
        upgradesSection.addArrangedSubview(upgradesList)
        AppKitKit.fillWidth(upgradesList, of: upgradesSection)

        let storeTitle = AppKitKit.label("Brine Works", size: 12, weight: .bold, color: AppKitKit.muted, selectable: true)
        let buySpacer = NSView()
        buySpacer.setContentHuggingPriority(.init(1), for: .horizontal)
        var modeViews: [NSView] = [storeTitle, buySpacer]
        for mode in CaperClickerBuyMode.allCases {
            let btn = AppKitKitButton(mode.label) { [weak self] in
                self?.buyMode = mode
                self?.render()
            }
            btn.minimumHeight = 26
            buyModeButtons[mode] = btn
            modeViews.append(btn)
        }
        let storeHeader = NSStackView(views: modeViews)
        storeHeader.orientation = .horizontal
        storeHeader.spacing = 6
        storeHeader.alignment = .centerY

        for gen in CaperClickerEngine.generators {
            let row = makeGeneratorRow(gen)
            generatorsList.addArrangedSubview(row)
            AppKitKit.fillWidth(row, of: generatorsList)
        }
        let storeSection = AppKitKit.stack([storeHeader, generatorsList], spacing: 8)
        AppKitKit.fillWidth(storeHeader, of: storeSection)
        AppKitKit.fillWidth(generatorsList, of: storeSection)

        for ach in CaperClickerEngine.achievements {
            let row = makeAchievementRow(ach)
            achievementsList.addArrangedSubview(row)
            AppKitKit.fillWidth(row, of: achievementsList)
        }
        let achievementsSection = AppKitKit.stack([achievementsHeader, achievementsList], spacing: 8)
        AppKitKit.fillWidth(achievementsList, of: achievementsSection)

        let footerSpacer = NSView()
        footerSpacer.setContentHuggingPriority(.init(1), for: .horizontal)
        resetCancel.minimumHeight = 28
        resetButton.minimumHeight = 28
        let footer = NSStackView(views: [statsLabel, footerSpacer, resetCancel, resetButton])
        footer.orientation = .horizontal
        footer.spacing = 8
        footer.alignment = .centerY

        setRows([hero, AppKitKit.divider(), upgradesSection, storeSection, achievementsSection, footer])
    }

    private final class PassThroughStack: NSStackView {
        override func hitTest(_ point: NSPoint) -> NSView? { nil }
    }

    private func makeUpgradeRow(_ up: CaperClickerUpgrade) -> NSView {
        let name = AppKitKit.label(up.name, size: 13, weight: .bold)
        let desc = AppKitKit.label(up.description, size: 11, color: AppKitKit.muted)
        let cost = AppKitKit.label(CaperClickerEngine.format(up.cost), size: 13, weight: .bold, color: AppKitKit.terracottaBright, wraps: false)
        cost.setContentHuggingPriority(.required, for: .horizontal)
        let left = AppKitKit.stack([name, desc], spacing: 2)
        let spacer = NSView(); spacer.setContentHuggingPriority(.init(1), for: .horizontal)
        let content = PassThroughStack(views: [left, spacer, cost])
        content.orientation = .horizontal; content.spacing = 10; content.alignment = .centerY

        let btn = AppKitKitButton("") { [weak self] in
            guard let self else { return }
            if self.engine.buyUpgrade(up) {
                SquishyCaperSounds.shared.play(.blep, pokeIndex: self.engine.purchasedUpgrades.count)
                self.render()
            }
        }
        btn.minimumHeight = 52
        btn.setAccessibilityLabel("\(up.name), \(up.description), cost \(CaperClickerEngine.format(up.cost))")
        content.translatesAutoresizingMaskIntoConstraints = false
        btn.addSubview(content)
        NSLayoutConstraint.activate([
            content.leadingAnchor.constraint(equalTo: btn.leadingAnchor, constant: 12),
            content.trailingAnchor.constraint(equalTo: btn.trailingAnchor, constant: -12),
            content.topAnchor.constraint(equalTo: btn.topAnchor, constant: 8),
            content.bottomAnchor.constraint(equalTo: btn.bottomAnchor, constant: -8),
        ])
        upgradeRows[up.id] = (btn, cost)
        return btn
    }

    private func makeGeneratorRow(_ gen: CaperClickerGenerator) -> NSView {
        let title = AppKitKit.label(gen.name, size: 13, weight: .bold)
        let tagline = AppKitKit.label(gen.tagline, size: 11, color: AppKitKit.muted)
        let owned = AppKitKit.label("0", size: 15, weight: .heavy, wraps: false)
        let cost = AppKitKit.label("0", size: 12, weight: .bold, color: AppKitKit.terracottaBright, wraps: false)
        owned.alignment = .right; cost.alignment = .right
        let left = AppKitKit.stack([title, tagline], spacing: 2)
        let right = AppKitKit.stack([owned, cost], spacing: 2, alignment: .trailing)
        right.setContentHuggingPriority(.required, for: .horizontal)
        let spacer = NSView(); spacer.setContentHuggingPriority(.init(1), for: .horizontal)
        let content = PassThroughStack(views: [left, spacer, right])
        content.orientation = .horizontal; content.spacing = 10; content.alignment = .centerY

        let btn = AppKitKitButton("") { [weak self] in
            guard let self else { return }
            if self.engine.buyGenerator(gen, mode: self.buyMode) {
                SquishyCaperSounds.shared.play(.boing, pokeIndex: self.engine.owned[gen.id, default: 0])
                self.render()
            }
        }
        btn.minimumHeight = 56
        content.translatesAutoresizingMaskIntoConstraints = false
        btn.addSubview(content)
        NSLayoutConstraint.activate([
            content.leadingAnchor.constraint(equalTo: btn.leadingAnchor, constant: 12),
            content.trailingAnchor.constraint(equalTo: btn.trailingAnchor, constant: -12),
            content.topAnchor.constraint(equalTo: btn.topAnchor, constant: 8),
            content.bottomAnchor.constraint(equalTo: btn.bottomAnchor, constant: -8),
        ])
        generatorRows[gen.id] = (btn, title, owned, cost)
        return btn
    }

    private func makeAchievementRow(_ ach: CaperClickerAchievement) -> NSView {
        let title = AppKitKit.label("???", size: 13, weight: .bold, selectable: true)
        let desc = AppKitKit.label(ach.description, size: 11, color: AppKitKit.muted, selectable: true)
        let inner = AppKitKit.stack([title, desc], spacing: 2)
        let card = AppKitSettingsCard(
            content: inner,
            insets: NSEdgeInsets(top: 9, left: 12, bottom: 9, right: 12),
            radius: CaperTheme.Radius.control,
            fill: { AppKitKit.raised }
        )
        achievementRows[ach.id] = (card, title)
        return card
    }

    private func render() {
        countLabel.stringValue = "\(CaperClickerEngine.format(engine.capers)) capers"
        rateLabel.stringValue = "\(CaperClickerEngine.formatRate(engine.cps))/s · +\(CaperClickerEngine.format(engine.perClick.rounded()))/squish"

        if engine.frenzySec > 0 {
            frenzyPill.stringValue = "  Brine Frenzy 7× · \(Int(ceil(engine.frenzySec)))s  "
            frenzyPill.layer?.backgroundColor = CaperThemeStore.pinGoldColor.withAlphaComponent(0.22).cgColor
            frenzyPill.isHidden = false
        } else {
            frenzyPill.isHidden = true
        }
        if engine.comboMultiplier > 1 {
            comboPill.stringValue = "  Combo \(CaperClickerEngine.formatMultiplier(engine.comboMultiplier))×  "
            comboPill.layer?.backgroundColor = AppKitKit.terracotta.withAlphaComponent(0.25).cgColor
            comboPill.isHidden = false
        } else {
            comboPill.isHidden = true
        }
        badgesRow.isHidden = frenzyPill.isHidden && comboPill.isHidden

        bannerLabel.stringValue = engine.banner ?? ""
        bannerLabel.isHidden = engine.banner == nil
        if let golden = engine.golden {
            goldenButton.title = "Golden Caper! (\(Int(ceil(golden.remainingSec)))s)"
            goldenButton.isHidden = false
        } else {
            goldenButton.isHidden = true
        }
        earnedLabel.stringValue = engine.lastEarnedText ?? " "
        earnedLabel.font = AppKitKit.font(CGFloat(13 * (1 + 0.5 * engine.lastEarnedPower)), weight: .bold)
        tipLabel.stringValue = engine.tip

        let visibleUpgrades = engine.visibleUpgrades
        let upgradeIDs = visibleUpgrades.map(\.id)
        if upgradeIDs != shownUpgradeIDs {
            shownUpgradeIDs = upgradeIDs
            upgradesList.arrangedSubviews.forEach { $0.removeFromSuperview() }
            upgradeRows.removeAll()
            for up in visibleUpgrades {
                let row = makeUpgradeRow(up)
                upgradesList.addArrangedSubview(row)
                AppKitKit.fillWidth(row, of: upgradesList)
            }
        }
        upgradesSection.isHidden = visibleUpgrades.isEmpty
        for up in visibleUpgrades {
            guard let row = upgradeRows[up.id] else { continue }
            let canAfford = engine.capers >= up.cost
            row.button.isEnabled = canAfford
            row.costLabel.textColor = canAfford ? AppKitKit.terracottaBright : AppKitKit.muted
        }

        for (mode, btn) in buyModeButtons {
            btn.showsSelection = mode == buyMode
        }

        for gen in CaperClickerEngine.generators {
            guard let row = generatorRows[gen.id] else { continue }
            let order = engine.purchase(gen, mode: buyMode)
            let owned = engine.owned[gen.id, default: 0]
            row.titleLabel.stringValue = "\(gen.name) · +\(CaperClickerEngine.formatRate(engine.cpsEach(for: gen)))/s"
            row.ownedLabel.stringValue = "\(owned)"
            let prefix = buyMode == .max && order.count > 1 ? "×\(order.count) · " : ""
            row.costLabel.stringValue = prefix + CaperClickerEngine.format(order.cost)
            row.costLabel.textColor = order.affordable ? AppKitKit.terracottaBright : AppKitKit.muted
            row.button.isEnabled = order.affordable
            row.button.setAccessibilityLabel("\(gen.name), owned \(owned), cost \(row.costLabel.stringValue)")
        }

        achievementsHeader.stringValue = "Badges (\(engine.unlockedAchievements.count)/\(CaperClickerEngine.achievements.count))"
        for ach in CaperClickerEngine.achievements {
            guard let row = achievementRows[ach.id] else { continue }
            let unlocked = engine.unlockedAchievements.contains(ach.id)
            row.titleLabel.stringValue = unlocked ? ach.name : "???"
            row.card.alphaValue = unlocked ? 1 : 0.5
        }

        statsLabel.stringValue = "\(engine.totalClicks) squishes · \(engine.totalFlings) flings · \(engine.unlockedAchievements.count)/\(CaperClickerEngine.achievements.count) badges"
        resetCancel.isHidden = !confirmReset
        resetButton.title = confirmReset ? "Confirm reset" : "Reset"
    }
}

/// Standalone sheet presenter for Caper Clicker (used on the Sign-in screen).
@MainActor public final class AppKitCaperClickerSheet: NSWindow {
    private let finish: () -> Void

    public init(model: AppModel, close: @escaping () -> Void) {
        self.finish = close
        super.init(
            contentRect: NSRect(x: 0, y: 0, width: 520, height: 640),
            styleMask: [.titled],
            backing: .buffered,
            defer: false
        )
        appearance = NSAppearance(named: CaperThemeStore.shared.active.isLight ? .aqua : .darkAqua)
        backgroundColor = CaperThemeStore.baseColor
        isReleasedWhenClosed = false
        let clicker = AppKitCaperClickerView(model: model, close: close)
        contentView = clicker
    }

    public override func cancelOperation(_ sender: Any?) { finish() }
}
#endif
