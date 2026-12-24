package io.narl.protonsift.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.Logout
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.unit.dp
import io.narl.protonsift.SiftModel
import io.narl.protonsift.Tab

private val Tab.label get() = when (this) {
    Tab.Overview -> "Overview"
    Tab.Map -> "Space map"
    Tab.Chunks -> "Big chunks"
    Tab.Duplicates -> "Duplicates"
    Tab.Trash -> "Trash"
}

/** Five of them have to fit side by side. */
private val Tab.short get() = when (this) {
    Tab.Map -> "Map"
    Tab.Chunks -> "Chunks"
    Tab.Duplicates -> "Copies"
    else -> label
}

private val Tab.icon: ImageVector get() = when (this) {
    Tab.Overview -> Icons.Default.DonutLarge
    Tab.Map -> Icons.Default.Dashboard
    Tab.Chunks -> Icons.Default.CleaningServices
    Tab.Duplicates -> Icons.Default.FileCopy
    Tab.Trash -> Icons.Default.Delete
}

@Composable
internal fun MainScreen(model: SiftModel) {
    var leaving by remember { mutableStateOf(false) }
    // On the map, back drops what was picked, then goes up a folder.
    BackHandler(model.tab != Tab.Overview) {
        val folder = model.folder
        if (model.tab == Tab.Map && model.picked != null) model.stopPicking()
        else if (model.tab == Tab.Map && folder != null) model.enter(model.trail(folder).dropLast(1).lastOrNull()?.id)
        else model.tab = Tab.Overview
    }
    Scaffold(
        containerColor = MaterialTheme.colorScheme.background,
        topBar = { Bar(model) { leaving = true } },
        bottomBar = {
            NavigationBar(containerColor = MaterialTheme.colorScheme.surface) {
                Tab.entries.forEach { tab ->
                    NavigationBarItem(model.tab == tab, { model.tab = tab },
                        icon = { Icon(tab.icon, null) }, label = { Text(tab.short, maxLines = 1) })
                }
            }
        },
    ) { padding ->
        val shown = model.shown
        val scanning = model.scanning
        val gap = Arrangement.spacedBy(12.dp)
        val page = Modifier.fillMaxSize().padding(padding)
        if (model.tab == Tab.Map && shown != null) Column(page.padding(horizontal = 16.dp).padding(bottom = 12.dp), gap) {
            if (scanning != null) ScanCard(scanning, false, model::stopScan)
            Problem(model.problem)
            Waiting(model)
            val canPick = remember(shown, model.folder) { model.folder?.let(model::item)?.canPick == true }
            MapPage(shown, model.folder, model.chosen, model.picked, model::trail, model::map, model::enter,
                choose = { model.chosen = it }, pick = model::pick,
                canPick = canPick && model.moving == null) { ItemBar(model) }
        } else key(model.tab) {
            Column(page.verticalScroll(rememberScrollState()).padding(16.dp, 4.dp, 16.dp, 24.dp),
                gap, Alignment.CenterHorizontally) {
                if (scanning != null) ScanCard(scanning, shown == null, model::stopScan)
                Problem(model.problem)
                Waiting(model)
                val idle = !model.busy
                when {
                    shown == null -> if (scanning == null) Button({ model.scan(false) }) { Text("Read my Drive") }
                    model.tab == Tab.Chunks -> ChunksPage(shown, idle, model::enter, model::ask,
                        model::findVersions) { model.tab = Tab.Trash }
                    model.tab == Tab.Duplicates -> DuplicatesPage(shown.duplicates, scanning == null, model.flipped,
                        model::flip, model::ask, model::compare)
                    model.tab == Tab.Trash -> TrashPage(shown.trash, idle, model::ask)
                    else -> OverviewPage(shown.overview, model::enter)
                }
            }
        }
    }
    model.asked?.let { Ask(it.question, model::answer) }
    if (leaving) AlertDialog({ leaving = false },
        title = { Text("Sign out?") },
        text = { Text("This erases the index, its key and your session from this phone. Your Drive stays as it is.") },
        confirmButton = { TextButton({ leaving = false; model.signOut() }) { Text("Sign out") } },
        dismissButton = { TextButton({ leaving = false }) { Text("Cancel") } })
}

@Composable
private fun Waiting(model: SiftModel) {
    model.notice?.let { Said(it) { model.notice = null } }
    QueueCard(model.queue, model.working, model::undo, model::dismiss, model::tryAgain, model::forgetWaiting)
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun Bar(model: SiftModel, signOut: () -> Unit) {
    var menu by remember { mutableStateOf(false) }
    val idle = model.scanning == null
    TopAppBar(
        title = { Text(model.tab.label, style = MaterialTheme.typography.displayMedium) },
        colors = TopAppBarDefaults.topAppBarColors(containerColor = MaterialTheme.colorScheme.background),
        actions = {
            IconButton({ model.scan(false) }, enabled = idle) { Icon(Icons.Default.Refresh, "Update") }
            IconButton(model::lock) { Icon(Icons.Default.Lock, "Lock") }
            Box {
                IconButton({ menu = true }) { Icon(Icons.Default.MoreVert, "More") }
                DropdownMenu(menu, { menu = false }) {
                    DropdownMenuItem({ Text("Read everything again") }, { menu = false; model.scan(true) },
                        enabled = idle, leadingIcon = { Icon(Icons.Default.RestartAlt, null) })
                    DropdownMenuItem({ Text("Lock and erase index") }, { menu = false; model.lockAndWipe() },
                        leadingIcon = { Icon(Icons.Default.DeleteForever, null) })
                    DropdownMenuItem({ Text("Sign out") }, { menu = false; signOut() },
                        leadingIcon = { Icon(Icons.AutoMirrored.Filled.Logout, null) })
                }
            }
        },
    )
}
