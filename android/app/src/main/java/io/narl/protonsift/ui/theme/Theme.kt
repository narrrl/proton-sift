package io.narl.protonsift.ui.theme

import android.app.Activity
import androidx.compose.runtime.SideEffect
import androidx.compose.ui.platform.LocalView
import androidx.core.view.WindowCompat
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color

/**
 * The suite's colours, as Proton Stream resolves them, plus a light variant.
 *
 * Violet marks actions. Copper marks a warning or a highlight, never a fill
 * under text.
 */
@Immutable
internal data class SiftPalette(
    val background: Color,
    val surface: Color,
    val sunken: Color,
    val card: Color,
    val cardHover: Color,
    val border: Color,
    val text: Color,
    val muted: Color,
    val accent: Color,
    val accentDim: Color,
    val accentInk: Color,
    val onAccent: Color,
    val danger: Color,
    val dangerDim: Color,
    val elevated: Color,
    val highlight: Color,
    val light: Boolean,
)

/** `pstr_core::appearance::Palette::PROTON`, Stream's default. */
internal val DarkPalette = SiftPalette(
    background = Color(0xFF100E17),
    surface = Color(0xFF17141F),
    sunken = Color(0xFF0B0910),
    card = Color(0xFF1E1A29),
    cardHover = Color(0xFF2E283D),
    border = Color(0xFF2E283D),
    text = Color(0xFFF4F2FA),
    muted = Color(0xFFAAA4BD),
    accent = Color(0xFF6D4AFF),
    accentDim = Color(0xFF412C9B),
    accentInk = Color(0xFFA395FF),
    onAccent = Color(0xFFF4F2FA),
    danger = Color(0xFFE5858B),
    dangerDim = Color(0xFF824A4F),
    elevated = Color(0xFF3A324B),
    highlight = Color(0xFFD69B77),
    light = false,
)

internal val LightPalette = SiftPalette(
    background = Color(0xFFFAF9FC),
    surface = Color(0xFFFFFFFF),
    sunken = Color(0xFFF1EFF6),
    card = Color(0xFFF3F0F9),
    cardHover = Color(0xFFE9E4F3),
    border = Color(0xFFDDD7EA),
    text = Color(0xFF1B1340),
    muted = Color(0xFF5F5873),
    accent = Color(0xFF6D4AFF),
    accentDim = Color(0xFFE4DCFF),
    accentInk = Color(0xFF5636DB),
    onAccent = Color(0xFFFFFFFF),
    danger = Color(0xFFB4233C),
    dangerDim = Color(0xFFF6D9DE),
    elevated = Color(0xFFE9E4F3),
    highlight = Color(0xFFA35F37),
    light = true,
)

/** The colours Material has no role for. */
@Immutable
internal data class Brand(val accentInk: Color, val highlight: Color, val muted: Color, val light: Boolean)

internal val LocalBrand = staticCompositionLocalOf { brandOf(DarkPalette) }

private fun brandOf(p: SiftPalette) = Brand(p.accentInk, p.highlight, p.muted, p.light)

@Composable
internal fun SiftTheme(content: @Composable () -> Unit) {
    val palette = if (isSystemInDarkTheme()) DarkPalette else LightPalette
    // enableEdgeToEdge picks bar icon colours from the system theme alone; this follows the palette.
    val view = LocalView.current
    val light = palette === LightPalette
    if (!view.isInEditMode) SideEffect {
        val window = (view.context as? Activity)?.window ?: return@SideEffect
        WindowCompat.getInsetsController(window, view).apply {
            isAppearanceLightStatusBars = light
            isAppearanceLightNavigationBars = light
        }
    }
    CompositionLocalProvider(LocalBrand provides brandOf(palette)) {
        MaterialTheme(
            colorScheme = schemeOf(palette),
            typography = SiftTypography,
            shapes = SiftShapes,
            content = content,
        )
    }
}

/**
 * Every Material role, answered from the palette. A role left out keeps
 * Material's baseline purple-grey, which belongs to no suite palette.
 */
internal fun schemeOf(p: SiftPalette): ColorScheme {
    val base = if (p.light) lightColorScheme() else darkColorScheme()
    return base.copy(
        primary = p.accent,
        onPrimary = p.onAccent,
        primaryContainer = p.accentDim,
        onPrimaryContainer = p.text,
        inversePrimary = p.accentDim,
        secondary = p.accent,
        onSecondary = p.onAccent,
        secondaryContainer = p.accentDim,
        onSecondaryContainer = p.text,
        tertiary = p.highlight,
        onTertiary = p.background,
        tertiaryContainer = p.accentDim,
        onTertiaryContainer = p.text,
        background = p.background,
        onBackground = p.text,
        surface = p.surface,
        onSurface = p.text,
        surfaceVariant = p.card,
        onSurfaceVariant = p.muted,
        surfaceTint = Color.Transparent,
        inverseSurface = p.text,
        inverseOnSurface = p.background,
        error = p.danger,
        onError = p.background,
        errorContainer = p.dangerDim,
        onErrorContainer = p.text,
        outline = p.muted,
        outlineVariant = p.border,
        scrim = Color.Black,
        surfaceBright = p.elevated,
        surfaceDim = p.background,
        surfaceContainerLowest = p.sunken,
        surfaceContainerLow = p.surface,
        surfaceContainer = p.card,
        surfaceContainerHigh = p.cardHover,
        surfaceContainerHighest = p.elevated,
        primaryFixed = p.accentDim,
        primaryFixedDim = p.accent,
        onPrimaryFixed = p.text,
        onPrimaryFixedVariant = p.muted,
        secondaryFixed = p.accentDim,
        secondaryFixedDim = p.accent,
        onSecondaryFixed = p.text,
        onSecondaryFixedVariant = p.muted,
        tertiaryFixed = p.accentDim,
        tertiaryFixedDim = p.highlight,
        onTertiaryFixed = p.text,
        onTertiaryFixedVariant = p.muted,
    )
}
