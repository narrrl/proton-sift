package io.narl.protonsift.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.narl.protonsift.Shown
import uniffi.sift_bridge.Crumb
import uniffi.sift_bridge.MapTile

@Composable
internal fun MapPage(
    shown: Shown, folder: String?, chosen: String?,
    trail: (String) -> List<Crumb>, map: (width: Float, height: Float) -> List<MapTile>,
    enter: (String?) -> Unit, choose: (String?) -> Unit, bar: @Composable () -> Unit,
) {
    val way = remember(shown, folder) { folder?.let(trail).orEmpty() }
    val scroll = rememberScrollState()
    // The folder on the map is at the end.
    LaunchedEffect(way, scroll.maxValue) { scroll.scrollTo(scroll.maxValue) }
    Row(Modifier.horizontalScroll(scroll), verticalAlignment = Alignment.CenterVertically) {
        TextButton({ enter(null) }, enabled = way.isNotEmpty()) { Text("Drive") }
        way.forEachIndexed { depth, crumb ->
            Icon(Icons.AutoMirrored.Filled.KeyboardArrowRight, null, Modifier.size(16.dp),
                MaterialTheme.colorScheme.onSurfaceVariant)
            TextButton({ enter(crumb.id) }, enabled = depth < way.lastIndex) { Text(crumb.name, maxLines = 1) }
        }
    }
    bar()
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val tiles = remember(shown, folder, maxWidth, maxHeight) { map(maxWidth.value, maxHeight.value) }
        if (tiles.isEmpty()) Note("Nothing in here uses space.", Modifier.align(Alignment.Center))
        tiles.forEach { tile ->
            Tile(tile, tile.id != null && tile.id == chosen) {
                if (tile.folder) enter(tile.id) else choose(tile.id.takeIf { it != chosen })
            }
        }
    }
}

@Composable
private fun Tile(tile: MapTile, chosen: Boolean, press: () -> Unit) {
    val place = Modifier.absoluteOffset(tile.x.dp, tile.y.dp).size(tile.width.dp, tile.height.dp).padding(1.dp)
        .semantics { contentDescription = "${tile.name}, ${tile.size}" }
    val colors = MaterialTheme.colorScheme
    val label = @Composable {
        // Half a line of text helps nobody.
        if (tile.width > 44 && tile.height > 26) Column(Modifier.padding(6.dp, 4.dp)) {
            Text(tile.name, style = MaterialTheme.typography.bodySmall, fontWeight = FontWeight.SemiBold,
                maxLines = if (tile.height > 80) 2 else 1, overflow = TextOverflow.Ellipsis)
            if (tile.height > 48) Text(tile.size, style = MaterialTheme.typography.labelSmall, maxLines = 1)
        }
    }
    if (tile.id != null) Surface(press, place, shape = MaterialTheme.shapes.extraSmall,
        color = if (tile.folder) colors.primaryContainer else colors.surfaceContainerHighest,
        contentColor = if (tile.folder) colors.onPrimaryContainer else colors.onSurface,
        border = if (chosen) BorderStroke(2.dp, colors.primary) else null, content = label)
    // The many small ones shown as one.
    else Surface(place, MaterialTheme.shapes.extraSmall, colors.surfaceContainerHighest, content = label)
}
