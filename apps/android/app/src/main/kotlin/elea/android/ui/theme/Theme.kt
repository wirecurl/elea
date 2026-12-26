package elea.android.ui.theme

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.lerp

/** Roles of the web app's design that Material has none for. */
@Immutable
data class EleaColors(
    /** Tints the bars of a page, frosted over what scrolls beneath. */
    val frosted: Color,
    /** Tints what floats over the photos, such as the tab bar. */
    val glass: Color,
    val glassBorder: Color,
    /** What is drawn on a photo itself, with an edge that sets it off from any. */
    val mark: Color = Color(0xFFFCFCFC),
    val markEdge: Color = Color(0x99000000),
    /** A marker pen over words found in a photo. */
    val found: Color = Color(0xFFF6CE00),
    /** Over the photo where a mask is. */
    val masked: Color = Color(0x8CEE0B2A),
    /** What the ends of the sliders for the white of a photo stand for, and between them no colour. */
    val cold: Color = Color(0xFF2A74DD),
    val warm: Color = Color(0xFFE8B51C),
    val green: Color = Color(0xFF38D138),
    val magenta: Color = Color(0xFFD138D1),
    val uncoloured: Color = Color(0xFF8C8C8C),
    val dark: Color = Color(0xFF141414),
    val light: Color = Color(0xFFF0F0F0),
    /** Of the curves for one channel. */
    val redChannel: Color,
    val greenChannel: Color,
    val blueChannel: Color,
) {
    /** The colour at so many [degrees] on the wheel, or a [part] of it. */
    fun wheel(
        degrees: Float,
        part: Float,
    ): Color = lerp(uncoloured, Color.hsv(degrees.mod(360f), 1f, 1f), part)
}

// The colours of the web app: neutral greys without a hue, so the ground never tints the photos, and blue as the
// one accent. Every role is set, since Material's own defaults are tinted.
private val Light =
    lightColorScheme(
        primary = Color(0xFF1F6DB9),
        onPrimary = Color(0xFFFCFCFC),
        primaryContainer = Color(0xFFE9E9E9),
        onPrimaryContainer = Color(0xFF161616),
        inversePrimary = Color(0xFF6AA9ED),
        secondary = Color(0xFF5D5D5D),
        onSecondary = Color(0xFFFCFCFC),
        secondaryContainer = Color(0xFFE9E9E9),
        onSecondaryContainer = Color(0xFF161616),
        tertiary = Color(0xFF5D5D5D),
        onTertiary = Color(0xFFFCFCFC),
        tertiaryContainer = Color(0xFFE9E9E9),
        onTertiaryContainer = Color(0xFF161616),
        background = Color(0xFFF7F7F7),
        onBackground = Color(0xFF161616),
        surface = Color(0xFFF7F7F7),
        onSurface = Color(0xFF161616),
        surfaceVariant = Color(0xFFEBEBEB),
        onSurfaceVariant = Color(0xFF5D5D5D),
        surfaceTint = Color.Transparent,
        inverseSurface = Color(0xFF161616),
        inverseOnSurface = Color(0xFFF7F7F7),
        surfaceBright = Color(0xFFFFFFFF),
        surfaceDim = Color(0xFFEBEBEB),
        surfaceContainerLowest = Color(0xFFFFFFFF),
        surfaceContainerLow = Color(0xFFFFFFFF),
        surfaceContainer = Color(0xFFFFFFFF),
        surfaceContainerHigh = Color(0xFFFFFFFF),
        surfaceContainerHighest = Color(0xFFE9E9E9),
        outline = Color(0xFF8A8A8A),
        outlineVariant = Color(0xFFDEDEDE),
        error = Color(0xFFD02C2A),
        onError = Color(0xFFFCFCFC),
        errorContainer = Color(0xFFFCE4E3),
        onErrorContainer = Color(0xFF7A1312),
    )

private val Dark =
    darkColorScheme(
        primary = Color(0xFF6AA9ED),
        onPrimary = Color(0xFF0D0D0D),
        primaryContainer = Color(0xFF262626),
        onPrimaryContainer = Color(0xFFF2F2F2),
        inversePrimary = Color(0xFF1F6DB9),
        secondary = Color(0xFF9E9E9E),
        onSecondary = Color(0xFF0D0D0D),
        secondaryContainer = Color(0xFF262626),
        onSecondaryContainer = Color(0xFFF2F2F2),
        tertiary = Color(0xFF9E9E9E),
        onTertiary = Color(0xFF0D0D0D),
        tertiaryContainer = Color(0xFF262626),
        onTertiaryContainer = Color(0xFFF2F2F2),
        background = Color(0xFF0C0C0C),
        onBackground = Color(0xFFF2F2F2),
        surface = Color(0xFF0C0C0C),
        onSurface = Color(0xFFF2F2F2),
        surfaceVariant = Color(0xFF1F1F1F),
        onSurfaceVariant = Color(0xFF9E9E9E),
        surfaceTint = Color.Transparent,
        inverseSurface = Color(0xFFF2F2F2),
        inverseOnSurface = Color(0xFF161616),
        surfaceBright = Color(0xFF262626),
        surfaceDim = Color(0xFF0C0C0C),
        surfaceContainerLowest = Color(0xFF0C0C0C),
        surfaceContainerLow = Color(0xFF161616),
        surfaceContainer = Color(0xFF161616),
        surfaceContainerHigh = Color(0xFF1B1B1B),
        surfaceContainerHighest = Color(0xFF242424),
        outline = Color(0xFF6C6C6C),
        outlineVariant = Color(0x1AFFFFFF),
        error = Color(0xFFFA686A),
        onError = Color(0xFF0D0D0D),
        errorContainer = Color(0xFF3B1212),
        onErrorContainer = Color(0xFFFFC9C8),
    )

private val LightExtras =
    EleaColors(
        frosted = Color(0xB8F7F7F7),
        glass = Color(0xB8FFFFFF),
        glassBorder = Color(0x14000000),
        redChannel = Color(0xFFCB3A36),
        greenChannel = Color(0xFF2B8038),
        blueChannel = Color(0xFF1F6DB9),
    )

private val DarkExtras =
    EleaColors(
        frosted = Color(0xB80C0C0C),
        glass = Color(0x9E1F1F1F),
        glassBorder = Color(0x1AFFFFFF),
        redChannel = Color(0xFFF75D59),
        greenChannel = Color(0xFF57C665),
        blueChannel = Color(0xFF539AF2),
    )

private val LocalEleaColors = staticCompositionLocalOf { LightExtras }

object EleaTheme {
    val colors: EleaColors
        @Composable get() = LocalEleaColors.current
}

@Composable
fun EleaTheme(
    dark: Boolean = isSystemInDarkTheme(),
    content: @Composable () -> Unit,
) {
    CompositionLocalProvider(LocalEleaColors provides if (dark) DarkExtras else LightExtras) {
        MaterialTheme(
            colorScheme = if (dark) Dark else Light,
            typography = EleaTypography,
            shapes = EleaShapes,
            content = content,
        )
    }
}
