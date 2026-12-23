package io.narl.protonsift.ui

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material.icons.filled.ChevronRight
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
import uniffi.sift_bridge.BigChunk
import uniffi.sift_bridge.Crumb
import uniffi.sift_bridge.Duplicates
import uniffi.sift_bridge.MapTile

@Composable
internal fun MapPage(
    shown: Shown, folder: String?,
    trail: (String) -> List<Crumb>, map: (width: Float, height: Float) -> List<MapTile>,
    enter: (String?) -> Unit,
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
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val tiles = remember(shown, folder, maxWidth, maxHeight) { map(maxWidth.value, maxHeight.value) }
        if (tiles.isEmpty()) Note("Nothing in here uses space.", Modifier.align(Alignment.Center))
        tiles.forEach { Tile(it, enter) }
    }
}

@Composable
private fun Tile(tile: MapTile, enter: (String?) -> Unit) {
    val place = Modifier.absoluteOffset(tile.x.dp, tile.y.dp).size(tile.width.dp, tile.height.dp).padding(1.dp)
        .semantics { contentDescription = "${tile.name}, ${tile.size}" }
    val colors = MaterialTheme.colorScheme
    val folder = tile.folder
    val label = @Composable {
        // Half a line of text helps nobody.
        if (tile.width > 44 && tile.height > 26) Column(Modifier.padding(6.dp, 4.dp)) {
            Text(tile.name, style = MaterialTheme.typography.bodySmall, fontWeight = FontWeight.SemiBold,
                maxLines = if (tile.height > 80) 2 else 1, overflow = TextOverflow.Ellipsis)
            if (tile.height > 48) Text(tile.size, style = MaterialTheme.typography.labelSmall, maxLines = 1)
        }
    }
    if (folder != null) Surface({ enter(folder) }, place, shape = MaterialTheme.shapes.extraSmall,
        color = colors.primaryContainer, contentColor = colors.onPrimaryContainer, content = label)
    else Surface(place, MaterialTheme.shapes.extraSmall, colors.surfaceContainerHighest, content = label)
}

@Composable
internal fun ChunksPage(chunks: List<BigChunk>, enter: (String) -> Unit) {
    if (chunks.isEmpty()) return Section { Note("Nothing big that looks like it could go.") }
    Note("What would free the most space and is least likely to be missed comes first. Nothing is counted twice.")
    Section {
        chunks.forEach { chunk ->
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f), Arrangement.spacedBy(4.dp)) {
                    Text(chunk.name)
                    Note(chunk.why)
                }
                Text(chunk.size, fontWeight = FontWeight.SemiBold)
                if (chunk.folder) IconButton({ enter(chunk.id) }) {
                    Icon(Icons.Default.ChevronRight, "Show ${chunk.name} on the map")
                }
            }
        }
    }
}

@Composable
internal fun DuplicatesPage(duplicates: Duplicates, idle: Boolean, compare: () -> Unit) {
    Section {
        Text(duplicates.summary)
        if (duplicates.unread) {
            Note("Sift asks Proton for the checksums of these files. It does not download them. " +
                "You can stop at any time and go on later.")
            Button(compare, enabled = idle) { Text("Compare files") }
        }
    }
    duplicates.sets.forEach { set ->
        Surface(Modifier.widthIn(max = 640.dp).fillMaxWidth(), MaterialTheme.shapes.medium,
            MaterialTheme.colorScheme.surfaceContainer) {
            Column(Modifier.padding(16.dp), Arrangement.spacedBy(6.dp)) {
                Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Text(set.copies.first().name, Modifier.weight(1f), fontWeight = FontWeight.SemiBold)
                    Text("${set.extra} extra")
                }
                set.copies.forEachIndexed { n, copy ->
                    Note(if (n == 0) "Keep: ${copy.place}. ${set.keep}" else "Copy: ${copy.place} › ${copy.name}")
                }
            }
        }
    }
    Note("Files under 1 MB, files with older versions and files without a checksum can be missing.")
}
