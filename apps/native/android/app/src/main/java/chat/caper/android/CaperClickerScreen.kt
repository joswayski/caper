package chat.caper.android

import android.content.Context
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import chat.caper.android.ui.Border
import chat.caper.android.ui.CaperGreen
import chat.caper.android.ui.PinGold
import chat.caper.android.ui.PinGoldWash
import chat.caper.android.ui.Surface as CaperSurface
import chat.caper.android.ui.SurfaceRaised
import chat.caper.android.ui.TerracottaBright
import chat.caper.android.ui.TerracottaWash
import chat.caper.android.ui.Text as CaperText
import chat.caper.android.ui.TextMuted
import kotlinx.coroutines.delay
import org.json.JSONArray
import org.json.JSONObject
import java.util.Locale
import kotlin.math.ceil
import kotlin.math.floor
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow
import kotlin.math.roundToLong

internal data class ClickerGenerator(
    val id: String,
    val name: String,
    val tagline: String,
    val baseCost: Double,
    val baseCps: Double,
)

internal sealed interface ClickerUpgradeEffect {
    data class ClickMultiplier(val factor: Double) : ClickerUpgradeEffect
    data class ClickCpsPercent(val pct: Double) : ClickerUpgradeEffect
    data class FlingMultiplier(val factor: Double) : ClickerUpgradeEffect
    data class GeneratorMultiplier(val generatorId: String, val factor: Double) : ClickerUpgradeEffect
    data class GlobalMultiplier(val factor: Double) : ClickerUpgradeEffect
}

internal data class ClickerUpgrade(
    val id: String,
    val name: String,
    val description: String,
    val cost: Double,
    val effect: ClickerUpgradeEffect,
)

internal data class ClickerAchievement(
    val id: String,
    val name: String,
    val description: String,
)

internal data class ClickerGolden(
    val id: Int,
    val isFrenzy: Boolean,
    var remainingSec: Double,
)

internal class CaperClickerEngine {
    companion object {
        private const val PREFS_NAME = "caper_clicker"
        private const val KEY_STATE = "state_v1"
        private const val KEY_UNLOCKED = "easter_egg_unlocked"
        private const val COST_GROWTH = 1.15

        val GENERATORS = listOf(
            ClickerGenerator("dropper", "Brine Dropper", "Drips artisanal salt water onto a single bud.", 15.0, 0.2),
            ClickerGenerator("jar", "Pickling Jar", "A mason jar humming with quiet fermentation.", 100.0, 1.0),
            ClickerGenerator("bush", "Caper Bush", "Sun-baked Mediterranean foliage sprouting fresh buds.", 1_100.0, 8.0),
            ClickerGenerator("press", "Brine Press", "Gently squishes capers at industrial cadence.", 12_000.0, 47.0),
            ClickerGenerator("orchard", "Coastal Orchard", "Terraced cliffside groves overlooking the Aegean.", 130_000.0, 260.0),
            ClickerGenerator("factory", "Pickle Factory", "Conveyor belts of endlessly bouncing berries.", 1_400_000.0, 1_400.0),
            ClickerGenerator("reactor", "Brine Reactor", "Harnesses pure spring-physics oscillation.", 20_000_000.0, 7_800.0),
            ClickerGenerator("cosmic", "Cosmic Caper", "Bends spacetime into one giant squishy bud.", 330_000_000.0, 44_000.0),
        )

        val UPGRADES = listOf(
            ClickerUpgrade("plump-fingers", "Plump Fingers", "Manual squishes earn 2× capers.", 50.0, ClickerUpgradeEffect.ClickMultiplier(2.0)),
            ClickerUpgrade("extra-briny", "Extra Briny", "Brine Droppers produce 2× faster.", 250.0, ClickerUpgradeEffect.GeneratorMultiplier("dropper", 2.0)),
            ClickerUpgrade("spring-thumbs", "Spring-Loaded Thumbs", "Each squish adds +2% of your capers/sec.", 500.0, ClickerUpgradeEffect.ClickCpsPercent(0.02)),
            ClickerUpgrade("mason-lids", "Heirloom Mason Lids", "Pickling Jars produce 2× faster.", 1_000.0, ClickerUpgradeEffect.GeneratorMultiplier("jar", 2.0)),
            ClickerUpgrade("dizzy-slingshot", "Dizzy Slingshot", "Dizzy flings pay 10× instead of 5×.", 2_500.0, ClickerUpgradeEffect.FlingMultiplier(10.0)),
            ClickerUpgrade("sea-salt-mist", "Sea-Salt Mist", "Caper Bushes produce 2× faster.", 11_000.0, ClickerUpgradeEffect.GeneratorMultiplier("bush", 2.0)),
            ClickerUpgrade("mochi-physics", "Mochi Physics", "Manual squishes earn another 2× capers.", 25_000.0, ClickerUpgradeEffect.ClickMultiplier(2.0)),
            ClickerUpgrade("hydraulic-jelly", "Hydraulic Jelly", "Brine Presses produce 2× faster.", 120_000.0, ClickerUpgradeEffect.GeneratorMultiplier("press", 2.0)),
            ClickerUpgrade("golden-harvest", "Golden Harvest", "All caper production +50%.", 500_000.0, ClickerUpgradeEffect.GlobalMultiplier(1.5)),
            ClickerUpgrade("eternal-brine", "Eternal Brine", "All caper production 2×.", 5_000_000.0, ClickerUpgradeEffect.GlobalMultiplier(2.0)),
        )

        val ACHIEVEMENTS = listOf(
            ClickerAchievement("first-squish", "First Squish", "Poke the Caper once."),
            ClickerAchievement("hundred-squishes", "Hundred Club", "Squish the Caper 100 times."),
            ClickerAchievement("dizzy-spinner", "Dizzy Spinner", "Fling the Caper into a dizzy spin."),
            ClickerAchievement("jar-collector", "Jar Collector", "Own 10 Pickling Jars."),
            ClickerAchievement("thousand-capers", "A Thousand Capers", "Harvest 1,000 lifetime capers."),
            ClickerAchievement("golden-catch", "Golden Catch", "Catch a shimmering Golden Caper."),
            ClickerAchievement("brine-baron", "Brine Baron", "Reach 100 capers per second."),
            ClickerAchievement("millionaire", "Caper Millionaire", "Harvest 1,000,000 lifetime capers."),
        )

        fun isEasterEggUnlocked(context: Context): Boolean =
            context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE).getBoolean(KEY_UNLOCKED, false)

        fun setEasterEggUnlocked(context: Context, unlocked: Boolean) {
            context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE).edit().putBoolean(KEY_UNLOCKED, unlocked).apply()
        }

        fun format(value: Double): String {
            if (!value.isFinite() || value < 0.0) return "0"
            if (value < 1_000.0) return floor(value).toLong().toString()
            val tiers = listOf(1e12 to "T", 1e9 to "B", 1e6 to "M", 1e3 to "K")
            for ((limit, suffix) in tiers) {
                if (value >= limit) {
                    val scaled = value / limit
                    val fmt = if (scaled >= 100.0) "%.1f%s" else "%.2f%s"
                    return String.format(Locale.US, fmt, scaled, suffix)
                }
            }
            return floor(value).toLong().toString()
        }

        fun formatRate(value: Double): String {
            if (!value.isFinite() || value <= 0.0) return "0"
            return if (value < 10.0) String.format(Locale.US, "%.1f", value) else format(value)
        }
    }

    var capers = 0.0
    var lifetimeCapers = 0.0
    var totalClicks = 0
    var totalFlings = 0
    var goldenCaught = 0
    val owned = mutableMapOf<String, Int>()
    val purchasedUpgrades = mutableSetOf<String>()
    val unlockedAchievements = mutableSetOf<String>()
    var combo = 0
    private var comboTimerSec = 0.0
    var frenzySec = 0.0
    var golden: ClickerGolden? = null
    private var nextGoldenSec = 45.0
    private var nextGoldenId = 1
    var banner: String? = null
    var lastEarnedText: String? = null

    fun cost(gen: ClickerGenerator): Double =
        ceil(gen.baseCost * COST_GROWTH.pow(owned[gen.id] ?: 0))

    fun cpsEach(gen: ClickerGenerator): Double {
        var mult = 1.0
        for (up in UPGRADES) {
            if (up.id !in purchasedUpgrades) continue
            when (val e = up.effect) {
                is ClickerUpgradeEffect.GeneratorMultiplier -> if (e.generatorId == gen.id) mult *= e.factor
                is ClickerUpgradeEffect.GlobalMultiplier -> mult *= e.factor
                else -> Unit
            }
        }
        if (frenzySec > 0.0) mult *= 7.0
        return gen.baseCps * mult
    }

    val cps: Double
        get() = GENERATORS.sumOf { (owned[it.id] ?: 0) * cpsEach(it) }

    val comboMultiplier: Double
        get() = when {
            combo < 5 -> 1.0
            combo < 15 -> 1.5
            combo < 30 -> 2.0
            else -> 3.0
        }

    val perClick: Double
        get() {
            var base = 1.0
            var cpsPct = 0.0
            var global = 1.0
            for (up in UPGRADES) {
                if (up.id !in purchasedUpgrades) continue
                when (val e = up.effect) {
                    is ClickerUpgradeEffect.ClickMultiplier -> base *= e.factor
                    is ClickerUpgradeEffect.ClickCpsPercent -> cpsPct += e.pct
                    is ClickerUpgradeEffect.GlobalMultiplier -> global *= e.factor
                    else -> Unit
                }
            }
            val frenzy = if (frenzySec > 0.0) 7.0 else 1.0
            return max(1.0, (base * global * frenzy + cps * cpsPct) * comboMultiplier)
        }

    val flingMultiplier: Double
        get() {
            var mult = 5.0
            for (up in UPGRADES) {
                if (up.id !in purchasedUpgrades) continue
                val e = up.effect
                if (e is ClickerUpgradeEffect.FlingMultiplier) mult = max(mult, e.factor)
            }
            return mult
        }

    fun isUpgradeUnlocked(up: ClickerUpgrade): Boolean = when (up.id) {
        "plump-fingers" -> totalClicks >= 10
        "extra-briny" -> (owned["dropper"] ?: 0) >= 1
        "spring-thumbs" -> totalClicks >= 40
        "mason-lids" -> (owned["jar"] ?: 0) >= 5
        "dizzy-slingshot" -> totalFlings >= 1
        "sea-salt-mist" -> (owned["bush"] ?: 0) >= 5
        "mochi-physics" -> totalClicks >= 150
        "hydraulic-jelly" -> (owned["press"] ?: 0) >= 5
        "golden-harvest" -> lifetimeCapers >= 50_000.0
        "eternal-brine" -> lifetimeCapers >= 1_000_000.0
        else -> false
    }

    val visibleUpgrades: List<ClickerUpgrade>
        get() = UPGRADES.filter { it.id !in purchasedUpgrades && isUpgradeUnlocked(it) }

    fun squish(flung: Boolean): Double {
        totalClicks += 1
        if (flung) totalFlings += 1
        combo = min(40, combo + 1)
        comboTimerSec = 2.2
        val earned = (perClick * if (flung) flingMultiplier else 1.0).roundToLong().toDouble()
        capers += earned
        lifetimeCapers += earned
        lastEarnedText = if (flung) "+${format(earned)} FLING!" else "+${format(earned)}"
        checkAchievements()
        return earned
    }

    fun buyGenerator(gen: ClickerGenerator): Boolean {
        val price = cost(gen)
        if (capers < price) return false
        capers -= price
        owned[gen.id] = (owned[gen.id] ?: 0) + 1
        checkAchievements()
        return true
    }

    fun buyUpgrade(up: ClickerUpgrade): Boolean {
        if (up.id in purchasedUpgrades || !isUpgradeUnlocked(up) || capers < up.cost) return false
        capers -= up.cost
        purchasedUpgrades.add(up.id)
        checkAchievements()
        return true
    }

    fun claimGolden() {
        val g = golden ?: return
        golden = null
        goldenCaught += 1
        nextGoldenSec = 48.0 + ((nextGoldenId * 17) % 28)
        if (g.isFrenzy) {
            frenzySec = max(frenzySec, 15.0)
            banner = "Brine Frenzy! 7× production & clicks for 15s!"
        } else {
            val bonus = max(25.0, (capers * 0.15 + cps * 60.0).roundToLong().toDouble())
            capers += bonus
            lifetimeCapers += bonus
            banner = "Lucky Harvest! +${format(bonus)} capers!"
        }
        checkAchievements()
    }

    fun tick(rawDt: Double) {
        val dt = if (rawDt.isFinite()) rawDt.coerceIn(0.0, 3_600.0) else 0.0
        if (dt <= 0.0) return
        val gained = cps * dt
        capers += gained
        lifetimeCapers += gained
        comboTimerSec = max(0.0, comboTimerSec - dt)
        if (comboTimerSec == 0.0) combo = 0
        frenzySec = max(0.0, frenzySec - dt)
        val g = golden
        if (g != null) {
            g.remainingSec -= dt
            if (g.remainingSec <= 0.0) {
                golden = null
                nextGoldenSec = 45.0 + ((nextGoldenId * 19) % 25)
            }
        } else if (lifetimeCapers >= 25.0) {
            nextGoldenSec = max(0.0, nextGoldenSec - dt)
            if (nextGoldenSec == 0.0) {
                val id = nextGoldenId++
                golden = ClickerGolden(id, isFrenzy = id % 2 == 1, remainingSec = 12.0)
            }
        }
        checkAchievements()
    }

    fun reset() {
        capers = 0.0
        lifetimeCapers = 0.0
        totalClicks = 0
        totalFlings = 0
        goldenCaught = 0
        owned.clear()
        purchasedUpgrades.clear()
        unlockedAchievements.clear()
        combo = 0
        comboTimerSec = 0.0
        frenzySec = 0.0
        golden = null
        nextGoldenSec = 45.0
        banner = "Jar rinsed clean. Fresh brine!"
        lastEarnedText = null
    }

    private fun checkAchievements() {
        val currentCps = cps
        for (ach in ACHIEVEMENTS) {
            if (ach.id in unlockedAchievements) continue
            val met = when (ach.id) {
                "first-squish" -> totalClicks >= 1
                "hundred-squishes" -> totalClicks >= 100
                "dizzy-spinner" -> totalFlings >= 1
                "jar-collector" -> (owned["jar"] ?: 0) >= 10
                "thousand-capers" -> lifetimeCapers >= 1_000.0
                "golden-catch" -> goldenCaught >= 1
                "brine-baron" -> currentCps >= 100.0
                "millionaire" -> lifetimeCapers >= 1_000_000.0
                else -> false
            }
            if (met) {
                unlockedAchievements.add(ach.id)
                banner = "Badge unlocked: ${ach.name}!"
            }
        }
    }

    fun save(context: Context) {
        val root = JSONObject().apply {
            put("capers", capers)
            put("lifetimeCapers", lifetimeCapers)
            put("totalClicks", totalClicks)
            put("totalFlings", totalFlings)
            put("goldenCaught", goldenCaught)
            val ownedObj = JSONObject()
            for ((k, v) in owned) if (v > 0) ownedObj.put(k, v)
            put("owned", ownedObj)
            put("upgrades", JSONArray(purchasedUpgrades.toList()))
            put("achievements", JSONArray(unlockedAchievements.toList()))
        }
        context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
            .edit()
            .putString(KEY_STATE, root.toString())
            .apply()
    }

    fun load(context: Context) {
        val raw = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE).getString(KEY_STATE, null) ?: return
        runCatching {
            val root = JSONObject(raw)
            capers = max(0.0, root.optDouble("capers", 0.0))
            lifetimeCapers = max(capers, root.optDouble("lifetimeCapers", capers))
            totalClicks = max(0, root.optInt("totalClicks", 0))
            totalFlings = max(0, root.optInt("totalFlings", 0))
            goldenCaught = max(0, root.optInt("goldenCaught", 0))
            owned.clear()
            root.optJSONObject("owned")?.let { obj ->
                val keys = obj.keys()
                while (keys.hasNext()) {
                    val key = keys.next()
                    val v = obj.optInt(key, 0)
                    if (v > 0) owned[key] = v
                }
            }
            purchasedUpgrades.clear()
            root.optJSONArray("upgrades")?.let { arr ->
                for (i in 0 until arr.length()) arr.optString(i)?.takeIf { it.isNotEmpty() }?.let { purchasedUpgrades.add(it) }
            }
            unlockedAchievements.clear()
            root.optJSONArray("achievements")?.let { arr ->
                for (i in 0 until arr.length()) arr.optString(i)?.takeIf { it.isNotEmpty() }?.let { unlockedAchievements.add(it) }
            }
        }
    }
}

@Composable
internal fun CaperClickerDialog(
    onReportSquishes: (Int, Int) -> Unit,
    onDismiss: () -> Unit,
) {
    val context = LocalContext.current
    val engine = remember { CaperClickerEngine().apply { load(context) } }
    var revision by remember { mutableIntStateOf(0) }
    var confirmReset by remember { mutableStateOf(false) }

    LaunchedEffect(Unit) {
        CaperClickerEngine.setEasterEggUnlocked(context, true)
        var ticks = 0
        while (true) {
            delay(100L)
            engine.tick(0.1)
            ticks++
            if (ticks % 20 == 0) engine.save(context)
            revision++
        }
    }

    DisposableEffect(Unit) {
        onDispose { engine.save(context) }
    }

    // Read revision so Compose recomposes when engine ticks or mutates.
    @Suppress("UNUSED_EXPRESSION")
    revision

    Dialog(
        onDismissRequest = onDismiss,
        properties = DialogProperties(usePlatformDefaultWidth = false),
    ) {
        Surface(Modifier.fillMaxSize(), color = CaperSurface) {
            Column(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing)) {
                Row(
                    Modifier.fillMaxWidth().height(56.dp).padding(horizontal = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    IconButton(onDismiss, Modifier.size(48.dp)) {
                        Icon(painterResource(R.drawable.lucide_chevron_left), "Close Caper Clicker", Modifier.size(20.dp), tint = CaperText)
                    }
                    Text(
                        "Caper Clicker",
                        Modifier.weight(1f),
                        fontSize = 17.sp,
                        fontWeight = FontWeight.Bold,
                        color = CaperText,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                HorizontalDivider(color = Border)

                Box(Modifier.weight(1f).fillMaxWidth(), contentAlignment = Alignment.TopCenter) {
                    Column(
                        Modifier
                            .widthIn(max = 640.dp)
                            .fillMaxWidth()
                            .verticalScroll(rememberScrollState())
                            .padding(horizontal = 18.dp, vertical = 16.dp),
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.spacedBy(12.dp),
                    ) {
                        Text(
                            "${CaperClickerEngine.format(engine.capers)} capers",
                            fontSize = 30.sp,
                            fontWeight = FontWeight.ExtraBold,
                            color = CaperText,
                        )
                        Text(
                            "${CaperClickerEngine.formatRate(engine.cps)}/s · +${CaperClickerEngine.format(engine.perClick.roundToLong().toDouble())}/squish",
                            fontSize = 13.sp,
                            color = TextMuted,
                        )

                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            if (engine.frenzySec > 0.0) {
                                Surface(color = PinGoldWash, shape = RoundedCornerShape(999.dp)) {
                                    Text(
                                        "Brine Frenzy 7× · ${ceil(engine.frenzySec).toInt()}s",
                                        Modifier.padding(horizontal = 10.dp, vertical = 4.dp),
                                        color = PinGold,
                                        fontSize = 12.sp,
                                        fontWeight = FontWeight.Bold,
                                    )
                                }
                            }
                            if (engine.comboMultiplier > 1.0) {
                                Surface(color = TerracottaWash, shape = RoundedCornerShape(999.dp)) {
                                    Text(
                                        String.format(Locale.US, "Combo %.1f×", engine.comboMultiplier),
                                        Modifier.padding(horizontal = 10.dp, vertical = 4.dp),
                                        color = TerracottaBright,
                                        fontSize = 12.sp,
                                        fontWeight = FontWeight.Bold,
                                    )
                                }
                            }
                        }

                        engine.banner?.let { msg ->
                            Text(msg, fontSize = 12.sp, fontWeight = FontWeight.SemiBold, color = TerracottaBright)
                        }

                        Box(contentAlignment = Alignment.Center) {
                            SquishyCaperMascot(
                                size = 200.dp,
                                onReportSquishes = onReportSquishes,
                                onSquish = { flung ->
                                    engine.squish(flung)
                                    revision++
                                },
                            )
                            engine.golden?.let { g ->
                                Surface(
                                    modifier = Modifier
                                        .offset(y = (-84).dp)
                                        .clip(RoundedCornerShape(999.dp))
                                        .clickable {
                                            engine.claimGolden()
                                            SquishyCaperSounds.play(context, SquishySoundKind.Dizzy, engine.totalClicks)
                                            engine.save(context)
                                            revision++
                                        },
                                    color = PinGold,
                                    shape = RoundedCornerShape(999.dp),
                                ) {
                                    Text(
                                        "Golden Caper! (${ceil(g.remainingSec).toInt()}s)",
                                        Modifier.padding(horizontal = 12.dp, vertical = 6.dp),
                                        color = Color(0xFF090A0C),
                                        fontSize = 12.sp,
                                        fontWeight = FontWeight.ExtraBold,
                                    )
                                }
                            }
                        }

                        engine.lastEarnedText?.let { earned ->
                            Text(earned, fontSize = 13.sp, fontWeight = FontWeight.Bold, color = TerracottaBright)
                        }

                        val upgrades = engine.visibleUpgrades
                        if (upgrades.isNotEmpty()) {
                            Text(
                                "UPGRADES",
                                Modifier.fillMaxWidth(),
                                fontSize = 11.sp,
                                fontWeight = FontWeight.Bold,
                                color = TextMuted,
                            )
                            for (up in upgrades) {
                                val canAfford = engine.capers >= up.cost
                                Surface(
                                    modifier = Modifier
                                        .fillMaxWidth()
                                        .clip(MaterialTheme.shapes.small)
                                        .clickable(enabled = canAfford) {
                                            if (engine.buyUpgrade(up)) {
                                                SquishyCaperSounds.play(context, SquishySoundKind.Blep, engine.purchasedUpgrades.size)
                                                engine.save(context)
                                                revision++
                                            }
                                        },
                                    color = if (canAfford) SurfaceRaised else Color.Transparent,
                                    border = BorderStroke(1.dp, if (canAfford) CaperGreen else Border),
                                    shape = MaterialTheme.shapes.small,
                                ) {
                                    Row(Modifier.padding(12.dp), verticalAlignment = Alignment.CenterVertically) {
                                        Column(Modifier.weight(1f)) {
                                            Text(up.name, fontSize = 14.sp, fontWeight = FontWeight.Bold, color = CaperText)
                                            Text(up.description, fontSize = 12.sp, color = TextMuted)
                                        }
                                        Text(
                                            CaperClickerEngine.format(up.cost),
                                            fontSize = 13.sp,
                                            fontWeight = FontWeight.Bold,
                                            color = if (canAfford) TerracottaBright else TextMuted,
                                        )
                                    }
                                }
                            }
                        }

                        Text(
                            "BRINE WORKS",
                            Modifier.fillMaxWidth(),
                            fontSize = 11.sp,
                            fontWeight = FontWeight.Bold,
                            color = TextMuted,
                        )
                        for (gen in CaperClickerEngine.GENERATORS) {
                            val price = engine.cost(gen)
                            val count = engine.owned[gen.id] ?: 0
                            val canAfford = engine.capers >= price
                            Surface(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .clip(MaterialTheme.shapes.small)
                                    .clickable(enabled = canAfford) {
                                        if (engine.buyGenerator(gen)) {
                                            SquishyCaperSounds.play(context, SquishySoundKind.Boing, engine.owned[gen.id] ?: 0)
                                            engine.save(context)
                                            revision++
                                        }
                                    },
                                color = if (canAfford) SurfaceRaised else Color.Transparent,
                                border = BorderStroke(1.dp, if (canAfford) CaperGreen else Border),
                                shape = MaterialTheme.shapes.small,
                            ) {
                                Row(Modifier.padding(12.dp), verticalAlignment = Alignment.CenterVertically) {
                                    Column(Modifier.weight(1f)) {
                                        Text(
                                            "${gen.name} · +${CaperClickerEngine.formatRate(engine.cpsEach(gen))}/s",
                                            fontSize = 14.sp,
                                            fontWeight = FontWeight.Bold,
                                            color = CaperText,
                                        )
                                        Text(
                                            gen.tagline,
                                            fontSize = 12.sp,
                                            color = TextMuted,
                                            maxLines = 1,
                                            overflow = TextOverflow.Ellipsis,
                                        )
                                    }
                                    Column(horizontalAlignment = Alignment.End) {
                                        Text("$count", fontSize = 16.sp, fontWeight = FontWeight.ExtraBold, color = CaperText)
                                        Text(
                                            CaperClickerEngine.format(price),
                                            fontSize = 12.sp,
                                            fontWeight = FontWeight.Bold,
                                            color = if (canAfford) TerracottaBright else TextMuted,
                                        )
                                    }
                                }
                            }
                        }

                        Spacer(Modifier.height(4.dp))
                        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                            Text(
                                "${engine.totalClicks} squishes · ${engine.unlockedAchievements.size}/${CaperClickerEngine.ACHIEVEMENTS.size} badges",
                                Modifier.weight(1f),
                                fontSize = 12.sp,
                                color = TextMuted,
                            )
                            if (confirmReset) {
                                OutlinedButton({ confirmReset = false }) { Text("Cancel") }
                                Spacer(Modifier.size(6.dp))
                            }
                            OutlinedButton({
                                if (confirmReset) {
                                    engine.reset()
                                    engine.save(context)
                                    confirmReset = false
                                    revision++
                                } else {
                                    confirmReset = true
                                }
                            }) {
                                Text(if (confirmReset) "Confirm reset" else "Reset")
                            }
                        }
                    }
                }
            }
        }
    }
}
