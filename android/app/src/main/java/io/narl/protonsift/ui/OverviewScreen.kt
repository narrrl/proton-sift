package io.narl.protonsift.ui

import android.text.format.DateUtils
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import io.narl.protonsift.Scanning
import io.narl.protonsift.ui.theme.LocalBrand
import uniffi.sift_bridge.Overview
import uniffi.sift_bridge.PlaceKind
import uniffi.sift_bridge.Usage

@Composable
internal fun OverviewPage(overview: Overview, enter: (String) -> Unit) {
    Total(overview)
    Section("Places") {
        overview.places.forEach { place ->
            val open = Modifier.clip(MaterialTheme.shapes.small)
                .clickable(onClickLabel = "Show on the map") { enter(place.id) }
            UsageRow(place.usage, open) { PlaceIcon(place.kind) }
        }
    }
    Section("File types") { overview.types.forEach { UsageRow(it) } }
    val scanned = overview.scannedAt * 1000
    val fresh = System.currentTimeMillis() - scanned < DateUtils.MINUTE_IN_MILLIS
    Note("Updated " + if (fresh) "just now" else DateUtils.getRelativeTimeSpanString(scanned))
}

@Composable
internal fun Section(title: String? = null, content: @Composable ColumnScope.() -> Unit) =
    Surface(Modifier.widthIn(max = 640.dp).fillMaxWidth(), MaterialTheme.shapes.medium,
        MaterialTheme.colorScheme.surfaceContainer) {
        Column(Modifier.padding(16.dp), Arrangement.spacedBy(16.dp)) {
            if (title != null) Text(title, style = MaterialTheme.typography.titleMedium)
            content()
        }
    }

@Composable
internal fun ScanCard(scanning: Scanning, first: Boolean, stop: () -> Unit) = Section {
    if (first) Note("Reading your Drive for the first time. This takes a while with many files. " +
        "Keep Sift open meanwhile. Later, only what changed is read.")
    if (scanning.fraction < 0) LinearProgressIndicator(Modifier.fillMaxWidth())
    else LinearProgressIndicator({ scanning.fraction }, Modifier.fillMaxWidth())
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text(scanning.text, Modifier.weight(1f), style = MaterialTheme.typography.bodyLarge)
        TextButton(stop) { Text("Stop") }
    }
}

@Composable
private fun Total(overview: Overview) = Section {
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(overview.drive, Modifier.alignByBaseline(), style = MaterialTheme.typography.displayLarge)
        Note("in Drive", Modifier.alignByBaseline())
    }
    Bar(overview.usedShare)
    Note("Your Proton account uses ${overview.used} of ${overview.quota}, with mail and everything else.")
    if (overview.incomplete.isNotEmpty()) Text(overview.incomplete, color = LocalBrand.current.highlight,
        style = MaterialTheme.typography.bodyLarge)
}

@Composable
private fun UsageRow(usage: Usage, modifier: Modifier = Modifier, icon: (@Composable () -> Unit)? = null) {
    Row(modifier, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        icon?.invoke()
        Column(Modifier.weight(1f), Arrangement.spacedBy(6.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                Text(usage.name, Modifier.weight(1f))
                Text(usage.size, fontWeight = FontWeight.SemiBold)
            }
            Bar(usage.share)
            Note(usage.detail)
        }
    }
}

/** What a bar shows stands next to it as text, so a screen reader skips it. */
@Composable
private fun Bar(share: Float) = Surface(Modifier.fillMaxWidth().height(6.dp), CircleShape,
    MaterialTheme.colorScheme.surfaceContainerHighest) {
    Box(Modifier.fillMaxHeight().wrapContentWidth(Alignment.Start)) {
        Surface(Modifier.fillMaxHeight().fillMaxWidth(share), CircleShape, MaterialTheme.colorScheme.primary) {}
    }
}

@Composable
private fun PlaceIcon(kind: PlaceKind) = Icon(when (kind) {
    PlaceKind.MY_FILES -> Icons.Default.Folder
    PlaceKind.PHOTOS -> Icons.Default.Photo
    PlaceKind.WINDOWS -> Icons.Default.DesktopWindows
    PlaceKind.MAC -> Icons.Default.LaptopMac
    PlaceKind.LINUX -> Icons.Default.Computer
    PlaceKind.TRASH -> Icons.Default.Delete
}, null, tint = LocalBrand.current.accentInk)
