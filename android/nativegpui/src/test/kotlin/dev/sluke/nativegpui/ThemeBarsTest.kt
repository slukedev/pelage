package dev.sluke.nativegpui

import java.io.File
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Test

/**
 * The platform can reset the bar appearance to the theme's own (on a configuration change, or
 * when SystemUI restarts). Theme.Material.Light declares light icons, which vanish on a light
 * surface, so Theme.NativeGpui must declare what NativeGpuiActivity.followAppearance sets.
 */
class ThemeBarsTest {
    private fun item(dir: String, name: String): String? {
        val xml = File("src/main/res/$dir/themes.xml").readText()
        return Regex("""<item name="android:$name">(\w+)</item>""").find(xml)?.groupValues?.get(1)
    }

    @Test
    fun lightModeDeclaresDarkBarIcons() {
        assertEquals("true", item("values", "windowLightStatusBar"))
        assertEquals("true", item("values", "windowLightNavigationBar"))
    }

    @Test
    fun darkModeDeclaresLightBarIcons() {
        assertEquals("false", item("values-night", "windowLightStatusBar"))
        assertEquals("false", item("values-night", "windowLightNavigationBar"))
    }
}
