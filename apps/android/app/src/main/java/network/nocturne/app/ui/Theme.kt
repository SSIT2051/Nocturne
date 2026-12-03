package network.nocturne.app.ui

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp

/** The same palette the web build and the desktop shells use. */
object Ink {
    val base950 = Color(0xFF08080A)
    val base900 = Color(0xFF0C0C0F)
    val base850 = Color(0xFF111115)
    val base800 = Color(0xFF17171C)
    val base700 = Color(0xFF212127)
    val foreground = Color(0xFFE9E9EE)
    val accent = Color(0xFF4F86F7)
    val accentSoft = Color(0xFF7AA2FF)
    val positive = Color(0xFF4ADE80)
    val warning = Color(0xFFF5B759)
}

private val DarkScheme = darkColorScheme(
    primary = Ink.accent,
    onPrimary = Color.White,
    secondary = Ink.accentSoft,
    background = Ink.base950,
    onBackground = Ink.foreground,
    surface = Ink.base850,
    onSurface = Ink.foreground,
    surfaceVariant = Ink.base800,
    onSurfaceVariant = Color(0xFF9A9AA6),
    outline = Color(0x22E9E9EE),
    outlineVariant = Color(0x14E9E9EE),
    error = Color(0xFFFF6B6B),
)

private val LightScheme = lightColorScheme(
    primary = Color(0xFF2563EB),
    onPrimary = Color.White,
    background = Color(0xFFFAFAFB),
    onBackground = Color(0xFF111317),
    surface = Color.White,
    onSurface = Color(0xFF111317),
    surfaceVariant = Color(0xFFF3F4F6),
    onSurfaceVariant = Color(0xFF5B5F6B),
    outline = Color(0x1F111317),
)

private val NocturneTypography = Typography(
    displaySmall = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.SemiBold,
        fontSize = 30.sp,
        lineHeight = 34.sp,
        letterSpacing = (-0.5).sp,
    ),
    headlineSmall = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.SemiBold,
        fontSize = 22.sp,
        lineHeight = 28.sp,
    ),
    titleMedium = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.Medium,
        fontSize = 15.sp,
        lineHeight = 20.sp,
    ),
    bodyMedium = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontSize = 14.sp,
        lineHeight = 20.sp,
    ),
    bodySmall = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontSize = 12.sp,
        lineHeight = 17.sp,
    ),
    labelSmall = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.Medium,
        fontSize = 10.sp,
        letterSpacing = 1.4.sp,
    ),
)

@Composable
fun NocturneTheme(
    dark: Boolean = isSystemInDarkTheme(),
    content: @Composable () -> Unit,
) {
    MaterialTheme(
        colorScheme = if (dark) DarkScheme else LightScheme,
        typography = NocturneTypography,
        content = content,
    )
}
