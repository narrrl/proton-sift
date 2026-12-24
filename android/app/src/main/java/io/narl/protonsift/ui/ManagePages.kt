package io.narl.protonsift.ui

import android.text.format.DateUtils
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.narl.protonsift.Shown
import io.narl.protonsift.SiftModel
import uniffi.sift_bridge.Action
import uniffi.sift_bridge.BigChunk
import uniffi.sift_bridge.ChunkOffer
import uniffi.sift_bridge.DuplicateSet
import uniffi.sift_bridge.Duplicates
import uniffi.sift_bridge.Item
import uniffi.sift_bridge.Question
import uniffi.sift_bridge.Queue
import uniffi.sift_bridge.TrashPage

/** The question before an action. What cannot be undone is red. */
@Composable
internal fun Ask(question: Question, answer: (Boolean) -> Unit) = AlertDialog({ answer(false) },
    title = { Text(question.title) },
    text = { Text(question.text) },
    confirmButton = {
        TextButton({ answer(true) }, colors = if (question.permanent)
            ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.error)
            else ButtonDefaults.textButtonColors()) { Text(question.confirm) }
    },
    dismissButton = { TextButton({ answer(false) }) { Text("Cancel") } })

/** What waits, and what was done. People can go on meanwhile. */
@Composable
internal fun QueueCard(
    queue: Queue, working: Boolean, undo: () -> Unit, close: () -> Unit, tryAgain: () -> Unit, leave: () -> Unit,
) {
    if (queue.waiting.isNotEmpty()) Section {
        if (!queue.paused) LinearProgressIndicator(Modifier.fillMaxWidth())
        Text(queue.waiting)
        if (queue.paused) {
            Problem(queue.problem)
            Row(Modifier.fillMaxWidth(), Arrangement.End) {
                TextButton(leave, enabled = !working) { Text("Leave as it was") }
                TextButton(tryAgain, enabled = !working) { Text("Try again") }
            }
        } else Note("You can go on meanwhile.")
    }
    if (!queue.paused && queue.problem.isNotEmpty()) Said(queue.problem, close)
    if (queue.said.isNotEmpty()) Section {
        Text(queue.said)
        Row(Modifier.fillMaxWidth(), Arrangement.End) {
            if (queue.canUndo) TextButton(undo) { Text("Undo") }
            TextButton(close) { Text("Close") }
        }
    }
}

@Composable
internal fun Said(text: String, close: () -> Unit) = Section {
    Text(text)
    TextButton(close, Modifier.align(Alignment.End)) { Text("Close") }
}

private sealed interface Naming {
    val id: String
    data class Rename(override val id: String) : Naming
    data class FolderIn(override val id: String) : Naming
}

/** What can be done with the chosen file or the open folder. */
@Composable
internal fun ItemBar(model: SiftModel) {
    val idle = !model.busy
    val folder = model.folder
    val moving = model.moving
    var naming by remember { mutableStateOf<Naming?>(null) }
    if (moving != null) {
        val name = remember(moving, model.shown) { model.item(moving)?.name.orEmpty() }
        val fits = remember(moving, folder, model.shown) { folder != null && model.canMove(moving, folder) }
        Note("Moving “$name”. Open the folder it should go to.")
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button({ if (folder != null) model.ask(Action.Move(moving, folder)) }, enabled = idle && fits) {
                Text("Move here")
            }
            TextButton({ model.moving = null }) { Text("Cancel") }
        }
        return
    }
    val picked = model.picked
    if (picked != null) {
        PickedBar(remember(picked, model.shown) { model.picked(picked) }, picked, idle, model::ask, model::stopPicking)
        return
    }
    val id = model.chosen ?: folder ?: return
    val item = remember(id, model.shown) { model.item(id) } ?: return
    ItemActions(item, idle, model::ask, model::findVersions, model::startPicking, { model.chosen = null; model.moving = it },
        { naming = Naming.Rename(it) }, { naming = Naming.FolderIn(it) })
    naming?.let { asked ->
        val rename = asked is Naming.Rename
        NameDialog(if (rename) "Rename" else "New folder", if (rename) item.name else "",
            if (rename) "Rename" else "Create", { naming = null }) { name ->
            naming = null
            model.ask(if (rename) Action.Rename(asked.id, name) else Action.CreateFolder(asked.id, name))
        }
    }
}

/** What was picked on the map goes to the trash together. */
@Composable
internal fun PickedBar(said: String, picked: Set<String>, idle: Boolean, ask: (Action) -> Unit, stop: () -> Unit) =
    Column {
        Text(said, fontWeight = FontWeight.SemiBold)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button({ ask(Action.Trash(picked.toList())) }, enabled = idle && picked.isNotEmpty()) {
                Text("Move to trash")
            }
            TextButton(stop) { Text("Cancel") }
        }
    }

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun ItemActions(
    item: Item, idle: Boolean, ask: (Action) -> Unit, versions: (String) -> Unit, select: () -> Unit,
    move: (String) -> Unit, rename: (String) -> Unit, create: (String) -> Unit,
) = Column {
    Text(item.name, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
    Note(item.detail)
    // So that the labels line up with the name.
    FlowRow(Modifier.offset(x = (-12).dp)) {
        @Composable
        fun offer(label: String, press: () -> Unit) = TextButton(press, enabled = idle) { Text(label) }
        if (item.canPick) offer("Select", select)
        if (item.canHold) offer("New folder") { create(item.id) }
        if (item.canChange || item.computer) offer("Rename") { rename(item.id) }
        if (item.canChange) offer("Move") { move(item.id) }
        if (item.canChange && !item.folder) offer("Older versions") { versions(item.id) }
        if (item.canTrash) offer("Move to trash") { ask(Action.Trash(listOf(item.id))) }
        if (item.computer) offer("Remove computer") { ask(Action.RemoveComputer(item.id)) }
    }
}

@Composable
private fun NameDialog(title: String, start: String, confirm: String, close: () -> Unit, done: (String) -> Unit) {
    var name by remember { mutableStateOf(start) }
    AlertDialog(close,
        title = { Text(title) },
        text = { OutlinedTextField(name, { name = it }, label = { Text("Name") }, singleLine = true) },
        confirmButton = { TextButton({ done(name) }, enabled = name.isNotBlank()) { Text(confirm) } },
        dismissButton = { TextButton(close) { Text("Cancel") } })
}

@Composable
internal fun ChunksPage(
    shown: Shown, idle: Boolean, enter: (String) -> Unit, ask: (Action) -> Unit,
    versions: (String) -> Unit, openTrash: () -> Unit,
) {
    if (shown.chunks.isEmpty()) Section { Note("Nothing big that looks like it could go.") }
    else {
        Note("What would free the most space and is least likely to be missed comes first. Nothing is counted twice.")
        Section { shown.chunks.forEach { Chunk(it, idle, enter, ask, versions, openTrash) } }
    }
    val empty = shown.emptyFolders
    if (empty.ids.isNotEmpty()) Section(if (empty.ids.size == 1) "1 empty folder" else "${empty.ids.size} empty folders") {
        Column { empty.examples.forEach { Note(it) } }
        val more = empty.ids.size - empty.examples.size
        if (more > 0) Note("and $more more")
        OutlinedButton({ ask(Action.Trash(empty.ids)) }, enabled = idle) { Text("Move to trash") }
    }
}

@Composable
private fun Chunk(
    chunk: BigChunk, idle: Boolean, enter: (String) -> Unit, ask: (Action) -> Unit,
    versions: (String) -> Unit, openTrash: () -> Unit,
) = Column {
    Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        Column(Modifier.weight(1f), Arrangement.spacedBy(4.dp)) {
            Text(chunk.name)
            Note(chunk.why)
        }
        Text(chunk.size, fontWeight = FontWeight.SemiBold)
    }
    Row(Modifier.fillMaxWidth(), Arrangement.End) {
        if (chunk.folder && chunk.offer != ChunkOffer.OPEN_TRASH)
            TextButton({ enter(chunk.id) }) { Text("Look inside") }
        when (chunk.offer) {
            ChunkOffer.TRASH -> TextButton({ ask(Action.Trash(listOf(chunk.id))) }, enabled = idle) { Text("Move to trash") }
            ChunkOffer.VERSIONS -> TextButton({ versions(chunk.id) }, enabled = idle) { Text("Older versions") }
            ChunkOffer.OPEN_TRASH -> TextButton(openTrash) { Text("Open trash") }
            ChunkOffer.LOOK -> {}
        }
    }
}

/** The copies of a set that go. */
private fun DuplicateSet.ticked(flipped: Set<String>) = copies.filter { it.suggested != (it.id in flipped) }

@Composable
internal fun DuplicatesPage(
    duplicates: Duplicates, idle: Boolean, flipped: Set<String>, flip: (String) -> Unit,
    ask: (Action) -> Unit, compare: () -> Unit,
) {
    val ticked = duplicates.sets.flatMap { it.ticked(flipped) }.map { it.id }
    Section {
        Text(duplicates.summary)
        if (duplicates.unread) {
            Note("Sift asks Proton for the checksums of these files. It does not download them. " +
                "You can stop at any time and go on later.")
            Button(compare, enabled = idle) { Text("Compare files") }
        }
        if (ticked.isNotEmpty()) Button({ ask(Action.TrashCopies(ticked)) }) {
            Text(if (ticked.size == 1) "Move 1 copy to the trash" else "Move ${ticked.size} copies to the trash")
        }
    }
    duplicates.sets.forEach { DuplicateCard(it, flipped, flip) }
    Note("Ticked copies go to the trash. Copies on computers, in Photos and shared ones are not ticked by themselves. " +
        "Files under 1 MB, files with older versions and files without a checksum can be missing.")
}

@Composable
private fun DuplicateCard(set: DuplicateSet, flipped: Set<String>, flip: (String) -> Unit) = Section {
    val ticked = set.ticked(flipped)
    // One always stays, so the last one cannot be ticked.
    val last = ticked.size + 1 >= set.copies.size
    Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        Text(set.title, Modifier.weight(1f), fontWeight = FontWeight.SemiBold)
        Text("${set.extra} extra")
    }
    Column {
        set.copies.forEachIndexed { n, copy ->
            val goes = copy in ticked
            val can = goes || !last
            Row(Modifier.fillMaxWidth().heightIn(min = 48.dp)
                .toggleable(goes, enabled = can, role = Role.Checkbox) { flip(copy.id) },
                Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                Checkbox(goes, null, enabled = can)
                val stays = if (n == 0 && !goes && ticked.isNotEmpty()) " stays. ${set.keep}" else ""
                Note("${copy.place} › ${copy.name}$stays")
            }
        }
    }
}

@Composable
internal fun TrashPage(trash: TrashPage, idle: Boolean, ask: (Action) -> Unit) {
    Section {
        Text(trash.summary)
        if (trash.all.isNotEmpty()) Button({ ask(Action.Delete(trash.all)) }, enabled = idle,
            colors = ButtonDefaults.buttonColors(MaterialTheme.colorScheme.error, MaterialTheme.colorScheme.onError)) {
            Text("Empty trash")
        }
    }
    if (trash.items.isNotEmpty()) Section {
        trash.items.forEach { item ->
            Column {
                Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Column(Modifier.weight(1f), Arrangement.spacedBy(4.dp)) {
                        Text(item.name)
                        Note(if (item.since == 0L) "In the trash"
                            else "Trashed ${DateUtils.getRelativeTimeSpanString(item.since * 1000)}")
                    }
                    Text(item.size, fontWeight = FontWeight.SemiBold)
                }
                Row(Modifier.fillMaxWidth(), Arrangement.End) {
                    TextButton({ ask(Action.Restore(listOf(item.id))) }, enabled = idle) { Text("Restore") }
                    TextButton({ ask(Action.Delete(listOf(item.id))) }, enabled = idle) { Text("Delete") }
                }
            }
        }
    }
}
