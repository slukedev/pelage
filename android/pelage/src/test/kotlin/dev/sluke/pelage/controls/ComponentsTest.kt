package dev.sluke.pelage.controls

import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import dev.sluke.pelage.bridge.Kind
import dev.sluke.pelage.host.Metrics
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test

class ComponentsTest {
    @Test
    fun aBannerButtonGoesUnderTheTextOnlyWhenBothDoNotFitOnOneLine() {
        val button = BannerLayout.buttonWidth(40f)
        // 16 + 24 + 16 + 200 + 8 + 64 + 8 = 336.
        assertFalse(BannerLayout.stacked(336f, 200f, button))
        assertTrue(BannerLayout.stacked(335f, 200f, button))
        assertFalse(BannerLayout.stacked(10f, 500f, null))
    }

    @Test
    fun aBannerTextWrapsInWhatTheIconAndTheButtonLeave() {
        val button = BannerLayout.buttonWidth(40f)
        assertEquals(400f - 16f - 24f - 16f - 8f - 64f - 8f, BannerLayout.textWidth(400f, button, stacked = false))
        assertEquals(400f - 16f - 24f - 16f - 8f, BannerLayout.textWidth(400f, button, stacked = true))
        assertEquals(0f, BannerLayout.textWidth(20f, button, stacked = false))
    }

    @Test
    fun aOneLineBannerIsAtLeastItsMinimumAndAStackedOneAddsTheButton() {
        assertEquals(BannerLayout.ROW_MIN, BannerLayout.height(20f, stacked = false, hasButton = true))
        assertEquals(40f + 32f, BannerLayout.height(40f, stacked = false, hasButton = false))
        assertEquals(16f + 60f + 4f + 40f + 8f, BannerLayout.height(60f, stacked = true, hasButton = true))
    }

    @Test
    fun anErrorBannerWearsTheErrorContainerAndTheOthersATonalSurface() {
        for (scheme in listOf(lightColorScheme(), darkColorScheme())) {
            val (container, content, _) = Severity.colors(scheme, Severity.ERROR)
            assertEquals(scheme.errorContainer, container)
            assertEquals(scheme.onErrorContainer, content)
            for (severity in listOf(Severity.INFORMATIONAL, Severity.SUCCESS, Severity.WARNING)) {
                assertEquals(scheme.surfaceContainerHigh, Severity.colors(scheme, severity).first)
            }
        }
        assertEquals("check_circle", Severity.symbol(Severity.SUCCESS))
        assertEquals("info", Severity.symbol(99))
    }

    @Test
    fun everySeverityGlyphIsBundled() {
        for (severity in Severity.INFORMATIONAL..Severity.ERROR) {
            assertTrue(Symbols.has(Severity.symbol(severity)), Severity.symbol(severity))
        }
        assertTrue(Symbols.has("expand_more"))
    }

    @Test
    fun aCompactStatusPageIsSmallerThroughout() {
        assertTrue(StatusPageLayout.icon(true) < StatusPageLayout.icon(false))
        assertTrue(StatusPageLayout.margin(true) < StatusPageLayout.margin(false))
    }

    @Test
    fun theNewKindsNeedAContextToMeasure() {
        assertEquals(-1L, Metrics.measure(Kind.BANNER, null))
        assertEquals(-1L, Metrics.measure(Kind.SPLIT_BUTTON, null))
    }
}
