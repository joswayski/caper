package chat.caper.android

import android.content.ComponentName
import android.content.Context
import android.content.pm.PackageManager
import android.graphics.Color
import androidx.compose.ui.graphics.vector.VectorGroup
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.time.Clock
import java.time.Instant
import java.time.ZoneOffset
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class AvatarRenderingTest {
    @Test fun legacyLauncherAliasesKeepTheOriginalIconWithoutSwitchingEntries() = runBlocking {
        // Component mutations belong only to the disposable fixture APK.
        assertTrue(BuildConfig.FIXTURE_MODE)
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val manager = context.packageManager
        val default = ComponentName(context, "chat.caper.android.launcher.Default")
        val legacy = (0 until 800).map { ComponentName(context, "chat.caper.android.launcher.Avatar$it") }
        val components = listOf(default) + legacy
        val originalStates = components.associateWith(manager::getComponentEnabledSetting)
        components.forEach { component ->
            assertEquals("Legacy shortcut ${component.className} must use the plain mascot",
                R.drawable.ic_caper_app, manager.getActivityInfo(component, PackageManager.GET_DISABLED_COMPONENTS).icon)
        }
        val preferences = context.getSharedPreferences("launcher_avatar", Context.MODE_PRIVATE)
        val savedDay = preferences.all["utc_day"] as? Long
        val savedIndex = preferences.all["avatar_index"] as? Int
        val flags = PackageManager.DONT_KILL_APP
        try {
            // Model an upgrade with the last legacy alias enabled and today's choice saved.
            manager.setComponentEnabledSetting(legacy[799], PackageManager.COMPONENT_ENABLED_STATE_ENABLED, flags)
            manager.setComponentEnabledSetting(default, PackageManager.COMPONENT_ENABLED_STATE_DISABLED, flags)
            val upgradedStates = components.associateWith(manager::getComponentEnabledSetting)
            preferences.edit().putLong("utc_day", 20_000).putInt("avatar_index", 799).commit()
            val now = Instant.ofEpochSecond(20_000L * 86_400)
            val sameDay = DailyBrandingAvatar(context, Clock.fixed(now, ZoneOffset.UTC)) { error("must not draw again") }
            assertEquals(799, sameDay.update())
            assertEquals(upgradedStates, components.associateWith(manager::getComponentEnabledSetting))

            val nextDay = DailyBrandingAvatar(context, Clock.fixed(now.plusSeconds(86_400), ZoneOffset.UTC)) { 46 }
            assertEquals("Only the in-app character rotates", 46, nextDay.update())
            assertEquals("A day rollover must not switch or disable the existing launcher entry",
                upgradedStates, components.associateWith(manager::getComponentEnabledSetting))
        } finally {
            // Keep an entry enabled while restoring the fixture's original state.
            manager.setComponentEnabledSetting(default, PackageManager.COMPONENT_ENABLED_STATE_ENABLED, flags)
            originalStates.forEach { (component, state) -> manager.setComponentEnabledSetting(component, state, flags) }
            preferences.edit().apply {
                if (savedDay == null) remove("utc_day") else putLong("utc_day", savedDay)
                if (savedIndex == null) remove("avatar_index") else putInt("avatar_index", savedIndex)
            }.commit()
        }
    }

    @Test fun brandingArtworkRemovesTheTileWithoutChangingProfileArtwork() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        (0 until AvatarArtwork.COUNT).forEach { index ->
            assertNotNull("Missing bundled branding $index", AvatarArtwork.vector(context, index, branding = true))
        }
        listOf(0, 46, 80, 537, 799).forEach { index ->
            val branding = requireNotNull(AvatarArtwork.vector(context, index, branding = true))
            val avatar = requireNotNull(AvatarArtwork.vector(context, index))
            // One clip group of layer groups; the tile is the avatar's first layer.
            val avatarLayers = avatar.root[0] as VectorGroup
            val brandingLayers = branding.root[0] as VectorGroup
            assertTrue("Avatar $index must clip to its circle", avatarLayers.clipPathData.isNotEmpty())
            assertTrue("Branding $index must not clip", brandingLayers.clipPathData.isEmpty())
            assertEquals("Branding $index must not have a circular tile", avatarLayers.size - 1, brandingLayers.size)
        }
    }

    @Test fun shippedAvatarsResolveAndRenderOriginalColors() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        (0 until AvatarArtwork.COUNT).forEach { index ->
            assertNotNull("Missing bundled avatar $index", AvatarArtwork.vector(context, index))
        }
        listOf(-1, AvatarArtwork.COUNT).forEach { assertEquals(null, AvatarArtwork.vector(context, it)) }
        listOf(0, 31, 32, 799).forEach { index ->
            val image = requireNotNull(AvatarArtwork.bitmap(context, index, 64))
            try {
                val pixels = IntArray(64 * 64)
                image.getPixels(pixels, 0, 64, 0, 0, 64, 64)
                val colors = pixels.filter { Color.alpha(it) == 255 }.toSet()
                assertTrue("Avatar $index must contain original multicolor artwork", colors.size > 3)
                assertEquals("The corner must remain transparent", 0, Color.alpha(image.getPixel(0, 0)))
                assertTrue("The center cannot be blank", Color.alpha(image.getPixel(32, 32)) > 0)
            } finally {
                image.recycle()
            }
        }
    }
}
