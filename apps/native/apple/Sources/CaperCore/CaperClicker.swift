import Foundation
import SwiftUI

public struct CaperClickerGenerator: Identifiable, Sendable {
    public let id: String
    public let name: String
    public let tagline: String
    public let baseCost: Double
    public let baseCps: Double
}

public enum CaperClickerUpgradeEffect: Sendable {
    case clickMultiplier(Double)
    case clickCpsPercent(Double)
    case flingMultiplier(Double)
    case generatorMultiplier(String, Double)
    case globalMultiplier(Double)
}

public struct CaperClickerUpgrade: Identifiable, Sendable {
    public let id: String
    public let name: String
    public let description: String
    public let cost: Double
    public let effect: CaperClickerUpgradeEffect
}

public struct CaperClickerAchievement: Identifiable, Sendable {
    public let id: String
    public let name: String
    public let description: String
}

public struct CaperClickerGolden: Sendable {
    public let id: Int
    public let isFrenzy: Bool
    public var remainingSec: Double
}

@MainActor
public final class CaperClickerEngine: ObservableObject {
    public static let storageKey = "caper.clicker.v1"
    public static let unlockedKey = "caper.clicker.unlocked"
    public static let costGrowth: Double = 1.15

    public static let generators: [CaperClickerGenerator] = [
        .init(id: "dropper", name: "Brine Dropper", tagline: "Drips artisanal salt water onto a single bud.", baseCost: 15, baseCps: 0.2),
        .init(id: "jar", name: "Pickling Jar", tagline: "A mason jar humming with quiet fermentation.", baseCost: 100, baseCps: 1),
        .init(id: "bush", name: "Caper Bush", tagline: "Sun-baked Mediterranean foliage sprouting fresh buds.", baseCost: 1_100, baseCps: 8),
        .init(id: "press", name: "Brine Press", tagline: "Gently squishes capers at industrial cadence.", baseCost: 12_000, baseCps: 47),
        .init(id: "orchard", name: "Coastal Orchard", tagline: "Terraced cliffside groves overlooking the Aegean.", baseCost: 130_000, baseCps: 260),
        .init(id: "factory", name: "Pickle Factory", tagline: "Conveyor belts of endlessly bouncing berries.", baseCost: 1_400_000, baseCps: 1_400),
        .init(id: "reactor", name: "Brine Reactor", tagline: "Harnesses pure spring-physics oscillation.", baseCost: 20_000_000, baseCps: 7_800),
        .init(id: "cosmic", name: "Cosmic Caper", tagline: "Bends spacetime into one giant squishy bud.", baseCost: 330_000_000, baseCps: 44_000),
    ]

    public static let upgrades: [CaperClickerUpgrade] = [
        .init(id: "plump-fingers", name: "Plump Fingers", description: "Manual squishes earn 2× capers.", cost: 50, effect: .clickMultiplier(2)),
        .init(id: "extra-briny", name: "Extra Briny", description: "Brine Droppers produce 2× faster.", cost: 250, effect: .generatorMultiplier("dropper", 2)),
        .init(id: "spring-thumbs", name: "Spring-Loaded Thumbs", description: "Each squish adds +2% of your capers/sec.", cost: 500, effect: .clickCpsPercent(0.02)),
        .init(id: "mason-lids", name: "Heirloom Mason Lids", description: "Pickling Jars produce 2× faster.", cost: 1_000, effect: .generatorMultiplier("jar", 2)),
        .init(id: "dizzy-slingshot", name: "Dizzy Slingshot", description: "Dizzy flings pay 10× instead of 5×.", cost: 2_500, effect: .flingMultiplier(10)),
        .init(id: "sea-salt-mist", name: "Sea-Salt Mist", description: "Caper Bushes produce 2× faster.", cost: 11_000, effect: .generatorMultiplier("bush", 2)),
        .init(id: "mochi-physics", name: "Mochi Physics", description: "Manual squishes earn another 2× capers.", cost: 25_000, effect: .clickMultiplier(2)),
        .init(id: "hydraulic-jelly", name: "Hydraulic Jelly", description: "Brine Presses produce 2× faster.", cost: 120_000, effect: .generatorMultiplier("press", 2)),
        .init(id: "golden-harvest", name: "Golden Harvest", description: "All caper production +50%.", cost: 500_000, effect: .globalMultiplier(1.5)),
        .init(id: "eternal-brine", name: "Eternal Brine", description: "All caper production 2×.", cost: 5_000_000, effect: .globalMultiplier(2)),
    ]

    public static let achievements: [CaperClickerAchievement] = [
        .init(id: "first-squish", name: "First Squish", description: "Poke the Caper once."),
        .init(id: "hundred-squishes", name: "Hundred Club", description: "Squish the Caper 100 times."),
        .init(id: "dizzy-spinner", name: "Dizzy Spinner", description: "Fling the Caper into a dizzy spin."),
        .init(id: "jar-collector", name: "Jar Collector", description: "Own 10 Pickling Jars."),
        .init(id: "thousand-capers", name: "A Thousand Capers", description: "Harvest 1,000 lifetime capers."),
        .init(id: "golden-catch", name: "Golden Catch", description: "Catch a shimmering Golden Caper."),
        .init(id: "brine-baron", name: "Brine Baron", description: "Reach 100 capers per second."),
        .init(id: "millionaire", name: "Caper Millionaire", description: "Harvest 1,000,000 lifetime capers."),
    ]

    @Published public var capers: Double = 0
    @Published public var lifetimeCapers: Double = 0
    @Published public var totalClicks: Int = 0
    @Published public var totalFlings: Int = 0
    @Published public var goldenCaught: Int = 0
    @Published public var owned: [String: Int] = [:]
    @Published public var purchasedUpgrades: Set<String> = []
    @Published public var unlockedAchievements: Set<String> = []
    @Published public var combo: Int = 0
    @Published public var frenzySec: Double = 0
    @Published public var golden: CaperClickerGolden?
    @Published public var banner: String?
    @Published public var lastEarnedText: String?

    private var comboTimerSec: Double = 0
    private var nextGoldenSec: Double = 45
    private var nextGoldenID: Int = 1

    public static var isEasterEggUnlocked: Bool {
        get { UserDefaults.standard.bool(forKey: unlockedKey) }
        set { UserDefaults.standard.set(newValue, forKey: unlockedKey) }
    }

    public init(loadSaved: Bool = true) {
        if loadSaved { load() }
    }

    public func cost(for gen: CaperClickerGenerator) -> Double {
        let count = owned[gen.id, default: 0]
        return ceil(gen.baseCost * pow(Self.costGrowth, Double(count)))
    }

    public func cpsEach(for gen: CaperClickerGenerator) -> Double {
        var mult = 1.0
        for up in Self.upgrades where purchasedUpgrades.contains(up.id) {
            switch up.effect {
            case let .generatorMultiplier(id, factor) where id == gen.id: mult *= factor
            case let .globalMultiplier(factor): mult *= factor
            default: break
            }
        }
        if frenzySec > 0 { mult *= 7 }
        return gen.baseCps * mult
    }

    public var cps: Double {
        Self.generators.reduce(0) { sum, gen in
            sum + Double(owned[gen.id, default: 0]) * cpsEach(for: gen)
        }
    }

    public var comboMultiplier: Double {
        if combo < 5 { return 1 }
        if combo < 15 { return 1.5 }
        if combo < 30 { return 2 }
        return 3
    }

    public var perClick: Double {
        var base = 1.0
        var cpsPct = 0.0
        var global = 1.0
        for up in Self.upgrades where purchasedUpgrades.contains(up.id) {
            switch up.effect {
            case let .clickMultiplier(factor): base *= factor
            case let .clickCpsPercent(pct): cpsPct += pct
            case let .globalMultiplier(factor): global *= factor
            default: break
            }
        }
        let frenzy = frenzySec > 0 ? 7.0 : 1.0
        return max(1, (base * global * frenzy + cps * cpsPct) * comboMultiplier)
    }

    public var flingMultiplier: Double {
        var mult = 5.0
        for up in Self.upgrades where purchasedUpgrades.contains(up.id) {
            if case let .flingMultiplier(factor) = up.effect { mult = max(mult, factor) }
        }
        return mult
    }

    public func isUpgradeUnlocked(_ up: CaperClickerUpgrade) -> Bool {
        switch up.id {
        case "plump-fingers": return totalClicks >= 10
        case "extra-briny": return owned["dropper", default: 0] >= 1
        case "spring-thumbs": return totalClicks >= 40
        case "mason-lids": return owned["jar", default: 0] >= 5
        case "dizzy-slingshot": return totalFlings >= 1
        case "sea-salt-mist": return owned["bush", default: 0] >= 5
        case "mochi-physics": return totalClicks >= 150
        case "hydraulic-jelly": return owned["press", default: 0] >= 5
        case "golden-harvest": return lifetimeCapers >= 50_000
        case "eternal-brine": return lifetimeCapers >= 1_000_000
        default: return false
        }
    }

    public var visibleUpgrades: [CaperClickerUpgrade] {
        Self.upgrades.filter { !purchasedUpgrades.contains($0.id) && isUpgradeUnlocked($0) }
    }

    @discardableResult
    public func squish(flung: Bool) -> Double {
        totalClicks += 1
        if flung { totalFlings += 1 }
        combo = min(40, combo + 1)
        comboTimerSec = 2.2
        let earned = (perClick * (flung ? flingMultiplier : 1)).rounded()
        capers += earned
        lifetimeCapers += earned
        lastEarnedText = flung ? "+\(Self.format(earned)) FLING!" : "+\(Self.format(earned))"
        checkAchievements()
        return earned
    }

    @discardableResult
    public func buyGenerator(_ gen: CaperClickerGenerator) -> Bool {
        let price = cost(for: gen)
        guard capers >= price else { return false }
        capers -= price
        owned[gen.id, default: 0] += 1
        checkAchievements()
        save()
        return true
    }

    @discardableResult
    public func buyUpgrade(_ up: CaperClickerUpgrade) -> Bool {
        guard !purchasedUpgrades.contains(up.id), isUpgradeUnlocked(up), capers >= up.cost else { return false }
        capers -= up.cost
        purchasedUpgrades.insert(up.id)
        checkAchievements()
        save()
        return true
    }

    public func claimGolden() {
        guard let g = golden else { return }
        golden = nil
        goldenCaught += 1
        nextGoldenSec = 48 + Double((nextGoldenID * 17) % 28)
        if g.isFrenzy {
            frenzySec = max(frenzySec, 15)
            banner = "Brine Frenzy! 7× production & clicks for 15s!"
        } else {
            let bonus = max(25, (capers * 0.15 + cps * 60).rounded())
            capers += bonus
            lifetimeCapers += bonus
            banner = "Lucky Harvest! +\(Self.format(bonus)) capers!"
        }
        checkAchievements()
        save()
    }

    public func tick(dt rawDt: Double) {
        let dt = rawDt.isFinite ? min(max(0, rawDt), 3_600) : 0
        guard dt > 0 else { return }
        let gained = cps * dt
        capers += gained
        lifetimeCapers += gained
        comboTimerSec = max(0, comboTimerSec - dt)
        if comboTimerSec == 0 { combo = 0 }
        frenzySec = max(0, frenzySec - dt)
        if var g = golden {
            g.remainingSec -= dt
            if g.remainingSec <= 0 {
                golden = nil
                nextGoldenSec = 45 + Double((nextGoldenID * 19) % 25)
            } else {
                golden = g
            }
        } else if lifetimeCapers >= 25 {
            nextGoldenSec = max(0, nextGoldenSec - dt)
            if nextGoldenSec == 0 {
                let id = nextGoldenID
                nextGoldenID += 1
                golden = CaperClickerGolden(id: id, isFrenzy: !id.isMultiple(of: 2), remainingSec: 12)
            }
        }
        checkAchievements()
    }

    public func reset() {
        capers = 0
        lifetimeCapers = 0
        totalClicks = 0
        totalFlings = 0
        goldenCaught = 0
        owned = [:]
        purchasedUpgrades = []
        unlockedAchievements = []
        combo = 0
        comboTimerSec = 0
        frenzySec = 0
        golden = nil
        nextGoldenSec = 45
        banner = "Jar rinsed clean. Fresh brine!"
        lastEarnedText = nil
        save()
    }

    private func checkAchievements() {
        let currentCps = cps
        for ach in Self.achievements where !unlockedAchievements.contains(ach.id) {
            let met: Bool
            switch ach.id {
            case "first-squish": met = totalClicks >= 1
            case "hundred-squishes": met = totalClicks >= 100
            case "dizzy-spinner": met = totalFlings >= 1
            case "jar-collector": met = owned["jar", default: 0] >= 10
            case "thousand-capers": met = lifetimeCapers >= 1_000
            case "golden-catch": met = goldenCaught >= 1
            case "brine-baron": met = currentCps >= 100
            case "millionaire": met = lifetimeCapers >= 1_000_000
            default: met = false
            }
            if met {
                unlockedAchievements.insert(ach.id)
                banner = "Badge unlocked: \(ach.name)!"
            }
        }
    }

    private struct Saved: Codable {
        let capers: Double
        let lifetimeCapers: Double
        let totalClicks: Int
        let totalFlings: Int
        let goldenCaught: Int
        let owned: [String: Int]
        let upgrades: [String]
        let achievements: [String]
    }

    public func save() {
        let payload = Saved(
            capers: capers,
            lifetimeCapers: lifetimeCapers,
            totalClicks: totalClicks,
            totalFlings: totalFlings,
            goldenCaught: goldenCaught,
            owned: owned,
            upgrades: Array(purchasedUpgrades),
            achievements: Array(unlockedAchievements)
        )
        if let data = try? JSONEncoder().encode(payload) {
            UserDefaults.standard.set(data, forKey: Self.storageKey)
        }
    }

    public func load() {
        guard let data = UserDefaults.standard.data(forKey: Self.storageKey),
              let saved = try? JSONDecoder().decode(Saved.self, from: data)
        else { return }
        capers = max(0, saved.capers)
        lifetimeCapers = max(capers, saved.lifetimeCapers)
        totalClicks = max(0, saved.totalClicks)
        totalFlings = max(0, saved.totalFlings)
        goldenCaught = max(0, saved.goldenCaught)
        owned = saved.owned.filter { $0.value > 0 }
        purchasedUpgrades = Set(saved.upgrades)
        unlockedAchievements = Set(saved.achievements)
    }

    public static func format(_ value: Double) -> String {
        guard value.isFinite, value >= 0 else { return "0" }
        if value < 1_000 { return "\(Int(floor(value)))" }
        for (limit, suffix) in [(1e12, "T"), (1e9, "B"), (1e6, "M"), (1e3, "K")] {
            if value >= limit {
                let scaled = value / limit
                return String(format: scaled >= 100 ? "%.1f%@" : "%.2f%@", scaled, suffix)
            }
        }
        return "\(Int(floor(value)))"
    }

    public static func formatRate(_ value: Double) -> String {
        guard value.isFinite, value > 0 else { return "0" }
        return value < 10 ? String(format: "%.1f", value) : format(value)
    }
}

public struct CaperClickerView: View {
    private let model: AppModel
    @StateObject private var engine = CaperClickerEngine()
    @State private var confirmReset = false
    private let onClose: (() -> Void)?

    public init(model: AppModel, onClose: (() -> Void)? = nil) {
        self.model = model
        self.onClose = onClose
    }

    public var body: some View {
        VStack(spacing: 0) {
            // The Caper stays put while the store scrolls, so squishing and
            // flinging never drag the page or the sheet along with it.
            VStack(spacing: 10) {
                HStack {
                    Text("Caper Clicker")
                        .font(.system(size: 20, weight: .bold))
                        .foregroundStyle(CaperTheme.text)
                    Spacer()
                    if let onClose {
                        Button("Done", action: onClose)
                            .buttonStyle(.bordered)
                    }
                }

                VStack(spacing: 6) {
                    Text("\(CaperClickerEngine.format(engine.capers)) capers")
                        .font(.system(size: 32, weight: .heavy).monospacedDigit())
                        .foregroundStyle(CaperTheme.text)
                    Text("\(CaperClickerEngine.formatRate(engine.cps))/s · +\(CaperClickerEngine.format(engine.perClick.rounded()))/squish")
                        .font(.system(size: 13).monospacedDigit())
                        .foregroundStyle(CaperTheme.muted)
                    HStack(spacing: 8) {
                        if engine.frenzySec > 0 {
                            Text("Brine Frenzy 7× · \(Int(ceil(engine.frenzySec)))s")
                                .font(.system(size: 12, weight: .bold))
                                .padding(.horizontal, 10)
                                .padding(.vertical, 4)
                                .background(CaperTheme.pinGold.opacity(0.2))
                                .clipShape(Capsule())
                        }
                        if engine.comboMultiplier > 1 {
                            Text("Combo \(String(format: "%.1f", engine.comboMultiplier))×")
                                .font(.system(size: 12, weight: .bold))
                                .padding(.horizontal, 10)
                                .padding(.vertical, 4)
                                .background(CaperTheme.terracotta.opacity(0.25))
                                .clipShape(Capsule())
                        }
                    }
                    if let banner = engine.banner {
                        Text(banner)
                            .font(.system(size: 12, weight: .semibold))
                            .foregroundStyle(CaperTheme.terracottaBright)
                    }
                }

                ZStack {
                    SquishyCaperView(
                        onReportSquishes: { [weak model] squishes, flings in
                            model?.reportSquishes(squishes: squishes, flings: flings)
                        },
                        onSquish: { flung in
                            engine.squish(flung: flung)
                        }
                    )
                    .frame(width: 200, height: 200)

                    if let golden = engine.golden {
                        Button(action: {
                            engine.claimGolden()
                            SquishyCaperSounds.shared.play(.dizzy, pokeIndex: engine.totalClicks)
                        }) {
                            Text("Golden Caper! (\(Int(ceil(golden.remainingSec)))s)")
                                .font(.system(size: 12, weight: .heavy))
                                .padding(.horizontal, 12)
                                .padding(.vertical, 6)
                                .background(CaperTheme.pinGold)
                                .foregroundStyle(Color.black)
                                .clipShape(Capsule())
                        }
                        .buttonStyle(.plain)
                        .offset(y: -82)
                    }
                }

                // Always laid out so the store below doesn't jump on the first squish.
                Text(engine.lastEarnedText ?? " ")
                    .font(.system(size: 13, weight: .bold).monospacedDigit())
                    .foregroundStyle(CaperTheme.terracottaBright)
            }
            .padding(.horizontal, 20)
            .padding(.top, 20)
            .padding(.bottom, 10)

            Rectangle()
                .fill(CaperTheme.border)
                .frame(height: 1)

            ScrollView {
                VStack(spacing: 16) {
                    if !engine.visibleUpgrades.isEmpty {
                        VStack(alignment: .leading, spacing: 8) {
                            Text("UPGRADES")
                                .font(.system(size: 11, weight: .bold))
                                .foregroundStyle(CaperTheme.muted)
                            ForEach(engine.visibleUpgrades) { up in
                                let canAfford = engine.capers >= up.cost
                                Button(action: {
                                    if engine.buyUpgrade(up) {
                                        SquishyCaperSounds.shared.play(.blep, pokeIndex: engine.purchasedUpgrades.count)
                                    }
                                }) {
                                    HStack {
                                        VStack(alignment: .leading, spacing: 2) {
                                            Text(up.name)
                                                .font(.system(size: 14, weight: .bold))
                                                .foregroundStyle(CaperTheme.text)
                                            Text(up.description)
                                                .font(.system(size: 12))
                                                .foregroundStyle(CaperTheme.muted)
                                        }
                                        Spacer()
                                        Text(CaperClickerEngine.format(up.cost))
                                            .font(.system(size: 13, weight: .bold).monospacedDigit())
                                            .foregroundStyle(canAfford ? CaperTheme.terracottaBright : CaperTheme.muted)
                                    }
                                    .storeRow(canAfford: canAfford)
                                }
                                .buttonStyle(.plain)
                                .disabled(!canAfford)
                            }
                        }
                    }

                    VStack(alignment: .leading, spacing: 8) {
                        Text("BRINE WORKS")
                            .font(.system(size: 11, weight: .bold))
                            .foregroundStyle(CaperTheme.muted)
                        ForEach(CaperClickerEngine.generators) { gen in
                            let price = engine.cost(for: gen)
                            let owned = engine.owned[gen.id, default: 0]
                            let canAfford = engine.capers >= price
                            Button(action: {
                                if engine.buyGenerator(gen) {
                                    SquishyCaperSounds.shared.play(.boing, pokeIndex: engine.owned[gen.id, default: 0])
                                }
                            }) {
                                HStack {
                                    VStack(alignment: .leading, spacing: 2) {
                                        Text("\(gen.name) · +\(CaperClickerEngine.formatRate(engine.cpsEach(for: gen)))/s")
                                            .font(.system(size: 14, weight: .bold))
                                            .foregroundStyle(CaperTheme.text)
                                        Text(gen.tagline)
                                            .font(.system(size: 12))
                                            .foregroundStyle(CaperTheme.muted)
                                            .lineLimit(1)
                                    }
                                    Spacer()
                                    VStack(alignment: .trailing, spacing: 2) {
                                        Text("\(owned)")
                                            .font(.system(size: 16, weight: .heavy).monospacedDigit())
                                            .foregroundStyle(CaperTheme.text)
                                        Text(CaperClickerEngine.format(price))
                                            .font(.system(size: 12, weight: .bold).monospacedDigit())
                                            .foregroundStyle(canAfford ? CaperTheme.terracottaBright : CaperTheme.muted)
                                    }
                                }
                                .storeRow(canAfford: canAfford)
                            }
                            .buttonStyle(.plain)
                            .disabled(!canAfford)
                        }
                    }

                    HStack {
                        Text("\(engine.totalClicks) squishes · \(engine.unlockedAchievements.count)/\(CaperClickerEngine.achievements.count) badges")
                            .font(.system(size: 12).monospacedDigit())
                            .foregroundStyle(CaperTheme.muted)
                        Spacer()
                        if confirmReset {
                            Button("Cancel") { confirmReset = false }
                                .buttonStyle(.bordered)
                        }
                        Button(confirmReset ? "Confirm reset" : "Reset") {
                            if confirmReset {
                                engine.reset()
                                confirmReset = false
                            } else {
                                confirmReset = true
                            }
                        }
                        .buttonStyle(.bordered)
                    }
                }
                .padding(20)
            }
        }
        .interactiveDismissDisabled()
        .background(CaperTheme.surface)
        .task {
            CaperClickerEngine.isEasterEggUnlocked = true
            var ticks = 0
            while !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(100))
                engine.tick(dt: 0.1)
                ticks += 1
                if ticks % 20 == 0 { engine.save() }
            }
        }
        .onDisappear { engine.save() }
    }
}

private extension View {
    /// Store rows keep full-contrast names even when unaffordable (only the
    /// fill and price step back), and a hairline border keeps them visible on
    /// the light theme, where the raised fill is nearly white.
    func storeRow(canAfford: Bool) -> some View {
        padding(10)
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(Rectangle())
            .background(canAfford ? CaperTheme.raised : CaperTheme.surface)
            .overlay(
                RoundedRectangle(cornerRadius: 12)
                    .strokeBorder(canAfford ? CaperTheme.green : CaperTheme.border, lineWidth: 1)
            )
            .clipShape(RoundedRectangle(cornerRadius: 12))
    }
}
