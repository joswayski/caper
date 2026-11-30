package chat.caper.android

import android.graphics.Bitmap
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.assertHasClickAction
import androidx.compose.ui.test.captureToImage
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.unit.dp
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import chat.caper.android.ui.CaperTheme
import chat.caper.android.ui.SurfaceSidebar
import java.io.File
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/** "Update available": a button that opens Google Play, with its edge and its glint over the label. */
@RunWith(AndroidJUnit4::class)
class UpdateAvailableUiTest {
    @get:Rule val compose = createComposeRule()

    @Test fun showsTheButtonAndItsGlint() {
        compose.mainClock.autoAdvance = false
        compose.setContent {
            CaperTheme {
                Box(Modifier.testTag("update").background(SurfaceSidebar).padding(12.dp).width(300.dp)) {
                    // The emulator turns animations off, which keeps the edge still; the glint is what is checked here.
                    UpdateAvailableButton(still = false)
                }
            }
        }
        compose.onNodeWithText("Update available").assertHasClickAction()
        // The first glint starts at once and crosses in 0.78 s at constant speed: mid-button at about 0.4 s.
        compose.mainClock.advanceTimeBy(400)
        capture("update-available-glint-test-fixture.png")
        compose.mainClock.advanceTimeBy(1_500)
        capture("update-available-test-fixture.png")
    }

    private fun capture(name: String) {
        val directory = File(requireNotNull(InstrumentationRegistry.getArguments().getString("additionalTestOutputDir")))
        check(directory.mkdirs() || directory.isDirectory)
        val screenshot = compose.onNodeWithTag("update").captureToImage().asAndroidBitmap()
        try {
            File(directory, name).outputStream().use { check(screenshot.compress(Bitmap.CompressFormat.PNG, 100, it)) }
        } finally { screenshot.recycle() }
    }
}
