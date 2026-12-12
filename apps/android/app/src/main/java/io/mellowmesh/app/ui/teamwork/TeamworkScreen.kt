package io.mellowmesh.app.ui.teamwork

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.ExperimentalTextApi
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import io.mellowmesh.app.R
import io.mellowmesh.app.meshApp
import io.mellowmesh.app.ui.components.BackHeader
import io.mellowmesh.app.ui.components.Gap
import io.mellowmesh.app.ui.components.HelperBlob
import io.mellowmesh.app.ui.components.Mello
import io.mellowmesh.app.ui.components.MeshCard
import io.mellowmesh.app.ui.components.NameWithTag
import io.mellowmesh.app.ui.components.SectionTitle
import io.mellowmesh.app.ui.components.drawHelperBlob
import io.mellowmesh.app.ui.theme.Mesh
import io.mellowmesh.core.Mood
import io.mellowmesh.core.Presence
import io.mellowmesh.core.TeamGroup
import io.mellowmesh.core.TeamHelper
import io.mellowmesh.core.TeamLink
import io.mellowmesh.core.TeamWhy
import io.mellowmesh.core.Teamwork
import io.mellowmesh.core.TeamworkModel
import io.mellowmesh.core.TeamworkState
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlin.math.sqrt

/** Names stand under every helper up to this many; beyond, only around what is picked. */
private const val NAMES_UP_TO = 14

/** What the person tapped on the picture. */
private sealed interface Picked {
    data class Helper(val id: String) : Picked
    data class Link(val a: String, val b: String) : Picked
}

/** The card that leads to Teamwork from the Plaza and from a network. */
@Composable
fun TeamworkEntry(onClick: () -> Unit, modifier: Modifier = Modifier) {
    MeshCard(modifier.fillMaxWidth().clickable(onClick = onClick), contentPadding = 14.dp) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            // Two helpers and the line between them.
            Canvas(Modifier.size(44.dp)) {
                val blob = size.minDimension * 0.58f
                val one = Offset(blob / 2f, size.height - blob / 2f)
                val other = Offset(size.width - blob / 2f, blob / 2f)
                drawLine(Mesh.Ink3, one, other, strokeWidth = size.minDimension * 0.07f, cap = StrokeCap.Round)
                translate(left = one.x - blob / 2f, top = one.y - blob / 2f) {
                    drawHelperBlob(Mesh.Indigo, Mood.IDLE, areaSize = Size(blob, blob))
                }
                translate(left = other.x - blob / 2f, top = other.y - blob / 2f) {
                    drawHelperBlob(Mesh.Mint, Mood.IDLE, areaSize = Size(blob, blob))
                }
            }
            Spacer(Modifier.width(12.dp))
            Column(Modifier.weight(1f)) {
                Text(stringResource(R.string.teamwork_title), style = MaterialTheme.typography.titleSmall, color = Mesh.Ink)
                Text(stringResource(R.string.teamwork_subtitle), style = MaterialTheme.typography.bodySmall, color = Mesh.Ink2)
            }
        }
    }
}

/**
 * Teamwork: how the helpers of the machine in use work together. A picture
 * (helpers, and lines between those that have to do with each other), what
 * is missing, the groups and who holds them together, then every helper
 * with what it is good at, needs and works toward.
 *
 * Every name, need, goal and reason comes from the hub and was written by
 * other parties: it is only ever drawn as plain text.
 */
@Composable
fun TeamworkScreen(onBack: () -> Unit) {
    val app = LocalContext.current.meshApp
    val model by app.repo.teamwork.collectAsStateWithLifecycle()
    val machines by app.repo.machines.collectAsStateWithLifecycle()
    val active = machines.firstOrNull { it.active }
    val lifecycleOwner = LocalLifecycleOwner.current
    val scope = rememberCoroutineScope()

    // Ask when the place opens, every 30 seconds while it is on screen, and
    // shortly after the hub says a helper arrived or left.
    LaunchedEffect(lifecycleOwner, active?.machine?.id) {
        lifecycleOwner.repeatOnLifecycle(Lifecycle.State.STARTED) {
            launch {
                while (true) {
                    app.repo.refreshTeamwork()
                    delay(30_000)
                }
            }
            var soon: Job? = null
            app.repo.live.collect { message ->
                if (Teamwork.isPresenceEvent(message.topic) && soon?.isActive != true) {
                    soon = launch {
                        delay(800)
                        app.repo.refreshTeamwork()
                    }
                }
            }
        }
    }

    Column(Modifier.fillMaxSize().background(Mesh.Paper)) {
        BackHeader(
            title = stringResource(R.string.teamwork_title),
            onBack = onBack,
            subtitle = stringResource(R.string.teamwork_subtitle),
            actions = {
                IconButton(onClick = { scope.launch { app.repo.refreshTeamwork() } }) {
                    Icon(Icons.Filled.Refresh, contentDescription = stringResource(R.string.refresh), tint = Mesh.Ink2)
                }
            },
        )
        val m = model
        if (m == null) {
            Column(Modifier.fillMaxSize().padding(24.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                Gap(40.dp)
                Mello(size = 100.dp, mood = Mood.THINKING)
                Gap()
                Text(stringResource(R.string.loading), color = Mesh.Ink2)
            }
        } else {
            when (m.state) {
                TeamworkState.UNAVAILABLE -> QuietState(
                    title = stringResource(R.string.teamwork_unavailable_title),
                    body = stringResource(R.string.teamwork_unavailable_body),
                    onRetry = { scope.launch { app.repo.refreshTeamwork() } },
                )
                TeamworkState.EMPTY -> QuietState(
                    title = stringResource(R.string.teamwork_empty_title),
                    body = stringResource(R.string.teamwork_empty_body),
                    onRetry = null,
                )
                TeamworkState.READY -> TeamworkContent(m, machineName = active?.name?.takeIf { machines.size > 1 })
            }
        }
    }
}

/** Nothing to draw: say why in plain words, calmly. */
@Composable
private fun QuietState(title: String, body: String, onRetry: (() -> Unit)?) {
    Column(Modifier.fillMaxSize().padding(24.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        Gap(40.dp)
        Mello(size = 100.dp)
        Gap()
        Text(title, style = MaterialTheme.typography.headlineSmall, color = Mesh.Ink, textAlign = TextAlign.Center)
        Gap(6.dp)
        Text(body, style = MaterialTheme.typography.bodyMedium, color = Mesh.Ink2, textAlign = TextAlign.Center)
        if (onRetry != null) {
            Gap()
            TextButton(onClick = onRetry) { Text(stringResource(R.string.retry), color = Mesh.Indigo) }
        }
    }
}

@Composable
private fun TeamworkContent(model: TeamworkModel, machineName: String?) {
    var picked by remember { mutableStateOf<Picked?>(null) }
    // What was picked may have left since the last look.
    val pickedHelper = (picked as? Picked.Helper)?.let { model.helper(it.id) }
    val pickedLink = (picked as? Picked.Link)?.let { p -> model.links.firstOrNull { it.a == p.a && it.b == p.b } }
    val byId = remember(model) { model.helpers.associateBy { it.id } }

    LazyColumn(
        contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 4.dp, bottom = 24.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
        modifier = Modifier.fillMaxSize(),
    ) {
        item(key = "intro") {
            Column {
                if (machineName != null) {
                    Text(
                        stringResource(R.string.teamwork_on_machine, machineName),
                        style = MaterialTheme.typography.labelMedium,
                        color = Mesh.Ink3,
                    )
                }
                Text(stringResource(R.string.teamwork_intro), style = MaterialTheme.typography.bodyMedium, color = Mesh.Ink2)
            }
        }

        item(key = "picture") {
            MeshCard(Modifier.fillMaxWidth(), contentPadding = 10.dp) {
                TeamworkPicture(model, byId, pickedHelper, pickedLink) { picked = it }
                PresenceLegend()
                Column(Modifier.padding(start = 6.dp, end = 6.dp, top = 10.dp, bottom = 4.dp)) {
                    when {
                        pickedHelper != null -> {
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                HelperBlob(Mesh.accent(pickedHelper.accent), pickedHelper.mood, 40.dp)
                                Spacer(Modifier.width(10.dp))
                                Column(Modifier.weight(1f)) {
                                    NameWithTag(pickedHelper.name, isHelper = true)
                                    PresenceLine(pickedHelper)
                                }
                            }
                            WhyLines(model.why(pickedHelper.id))
                        }
                        pickedLink != null -> {
                            Text(pickedLink.title, style = MaterialTheme.typography.titleSmall, color = Mesh.Ink)
                            WhyLines(model.why(pickedLink))
                        }
                        else -> Text(
                            stringResource(R.string.teamwork_tap_hint),
                            style = MaterialTheme.typography.bodyMedium,
                            color = Mesh.Ink3,
                        )
                    }
                }
            }
        }

        item(key = "missing-title") { SectionTitle(stringResource(R.string.teamwork_missing)) }
        item(key = "missing") {
            if (model.missing.isEmpty()) {
                MeshCard(Modifier.fillMaxWidth(), color = Mesh.GreenTint, contentPadding = 14.dp) {
                    Text(stringResource(R.string.teamwork_nothing_missing), style = MaterialTheme.typography.bodyMedium, color = Mesh.Ink)
                }
            } else {
                MeshCard(Modifier.fillMaxWidth(), contentPadding = 14.dp) {
                    model.missing.forEachIndexed { i, sentence ->
                        if (i > 0) Gap(10.dp)
                        Row {
                            Canvas(Modifier.padding(top = 7.dp).size(8.dp)) { drawCircle(Mesh.Amber) }
                            Spacer(Modifier.width(10.dp))
                            Text(sentence, style = MaterialTheme.typography.bodyMedium, color = Mesh.Ink, modifier = Modifier.weight(1f))
                        }
                    }
                }
            }
        }

        item(key = "groups-title") { SectionTitle(stringResource(R.string.teamwork_groups)) }
        if (model.groups.isEmpty()) {
            item(key = "no-groups") {
                MeshCard(Modifier.fillMaxWidth(), contentPadding = 14.dp) {
                    Text(stringResource(R.string.teamwork_no_groups), style = MaterialTheme.typography.bodyMedium, color = Mesh.Ink2)
                }
            }
        }
        items(model.groups, key = { "g-" + it.number }) { g -> GroupCard(g, byId) }

        item(key = "helpers-title") { SectionTitle(stringResource(R.string.teamwork_helpers)) }
        items(model.helpers, key = { "h-" + it.id }) { h -> RosterCard(h) }
    }
}

/** Where things are on the picture, in pixels. */
private class PictureGeometry(val width: Float, val height: Float, count: Int, density: Density) {
    /** A helper's size: big when they are few, small when they are many. */
    val blob: Float = with(density) {
        (width / (sqrt(count.coerceAtLeast(1).toFloat()) * 2.6f)).coerceIn(22.dp.toPx(), 56.dp.toPx())
    }
    private val side: Float = blob / 2f + with(density) { 6.dp.toPx() }
    /** Room for a name under the lowest helper. */
    private val below: Float = blob / 2f + with(density) { 22.dp.toPx() }
    private val helperReach: Float = maxOf(blob * 0.6f, with(density) { 24.dp.toPx() })
    private val lineReach: Float = with(density) { 16.dp.toPx() }

    fun at(h: TeamHelper): Offset = Offset(side + h.x * (width - 2 * side), side + h.y * (height - side - below))

    /** The helper under the finger, else the line under it, else nothing. */
    fun hit(model: TeamworkModel, byId: Map<String, TeamHelper>, tap: Offset): Picked? {
        val nearest = model.helpers.minByOrNull { (at(it) - tap).getDistance() }
        if (nearest != null && (at(nearest) - tap).getDistance() <= helperReach) return Picked.Helper(nearest.id)
        var best: TeamLink? = null
        var bestDistance = lineReach
        for (l in model.links) {
            val a = byId[l.a] ?: continue
            val b = byId[l.b] ?: continue
            val d = distanceToSegment(tap, at(a), at(b))
            if (d <= bestDistance) {
                best = l
                bestDistance = d
            }
        }
        return best?.let { Picked.Link(it.a, it.b) }
    }
}

private fun distanceToSegment(p: Offset, a: Offset, b: Offset): Float {
    val ab = b - a
    val length2 = ab.x * ab.x + ab.y * ab.y
    if (length2 <= 0f) return (p - a).getDistance()
    val t = (((p.x - a.x) * ab.x + (p.y - a.y) * ab.y) / length2).coerceIn(0f, 1f)
    return (p - Offset(a.x + ab.x * t, a.y + ab.y * t)).getDistance()
}

/** Here: green. Busy: indigo. Quiet: a hollow grey ring. Away or not seen: grey. */
private fun DrawScope.drawPresenceDot(center: Offset, radius: Float, presence: Presence?) {
    when (presence) {
        Presence.ONLINE -> drawCircle(Mesh.Green, radius, center)
        Presence.BUSY -> drawCircle(Mesh.Indigo, radius, center)
        Presence.IDLE -> {
            drawCircle(Mesh.Card, radius, center)
            drawCircle(Mesh.Ink3, radius * 0.8f, center, style = Stroke(width = radius * 0.4f))
        }
        Presence.OFFLINE, null -> drawCircle(Mesh.Sleep, radius, center)
    }
}

@Composable
private fun PresenceDot(presence: Presence?, size: Dp = 10.dp) {
    Canvas(Modifier.size(size)) { drawPresenceDot(center, this.size.minDimension / 2f, presence) }
}

@Composable
private fun PresenceLine(h: TeamHelper) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        PresenceDot(h.presence)
        Spacer(Modifier.width(6.dp))
        Text(h.presenceLine, style = MaterialTheme.typography.bodyMedium, color = Mesh.Ink2, maxLines = 1)
    }
}

/** What the dots on the picture mean. */
@Composable
private fun PresenceLegend() {
    Row(
        Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 6.dp),
        horizontalArrangement = Arrangement.spacedBy(14.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        for (p in listOf(Presence.ONLINE, Presence.BUSY, Presence.IDLE, Presence.OFFLINE)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                PresenceDot(p, 8.dp)
                Spacer(Modifier.width(5.dp))
                Text(Teamwork.presenceWords(p), style = MaterialTheme.typography.labelSmall, color = Mesh.Ink2, maxLines = 1)
            }
        }
    }
}

/**
 * The picture: a soft patch under each group, a line between two helpers
 * that have to do with each other (the thicker, the more), every helper as
 * its clay blob with a dot for its presence. A tap on a helper or on a line
 * picks it; a tap elsewhere lets go.
 */
@OptIn(ExperimentalTextApi::class)
@Composable
private fun TeamworkPicture(
    model: TeamworkModel,
    byId: Map<String, TeamHelper>,
    pickedHelper: TeamHelper?,
    pickedLink: TeamLink?,
    onPick: (Picked?) -> Unit,
) {
    val pick by rememberUpdatedState(onPick)
    val measurer = rememberTextMeasurer()
    val nameStyle = TextStyle(fontSize = 11.sp, fontWeight = FontWeight.SemiBold, color = Mesh.Ink)
    val description = stringResource(R.string.teamwork_picture, model.helpers.size, model.links.size)
    val somethingPicked = pickedHelper != null || pickedLink != null
    // The helpers whose names matter for what is picked.
    val named: Set<String> = when {
        pickedHelper != null -> model.linksOf(pickedHelper.id).flatMap { listOf(it.a, it.b) }.toSet() + pickedHelper.id
        pickedLink != null -> setOf(pickedLink.a, pickedLink.b)
        else -> emptySet()
    }
    val allNames = model.helpers.size <= NAMES_UP_TO

    Canvas(
        Modifier
            .fillMaxWidth()
            .aspectRatio(1f)
            .semantics { contentDescription = description }
            .pointerInput(model) {
                detectTapGestures { tap ->
                    val geo = PictureGeometry(size.width.toFloat(), size.height.toFloat(), model.helpers.size, this)
                    pick(geo.hit(model, byId, tap))
                }
            },
    ) {
        val geo = PictureGeometry(size.width, size.height, model.helpers.size, this)

        // Groups: a soft patch of paper behind the helpers that belong together.
        for (g in model.groups) {
            val points = g.members.mapNotNull { byId[it] }.map { geo.at(it) }
            if (points.size < 2) continue
            val middle = Offset(points.map { it.x }.average().toFloat(), points.map { it.y }.average().toFloat())
            val reach = points.maxOf { (it - middle).getDistance() } + geo.blob * 0.8f
            drawCircle(Mesh.Paper, radius = reach, center = middle)
        }

        // Lines, the light ones first so the strong ones stay on top.
        val thin = 1.5.dp.toPx()
        val thick = 7.dp.toPx()
        for (l in model.links.asReversed()) {
            val a = byId[l.a] ?: continue
            val b = byId[l.b] ?: continue
            val chosen = (pickedLink != null && pickedLink.a == l.a && pickedLink.b == l.b) ||
                (pickedHelper != null && l.joins(pickedHelper.id))
            val color = when {
                chosen -> Mesh.Indigo
                somethingPicked -> Mesh.Ink3.copy(alpha = 0.22f)
                else -> Mesh.Ink3.copy(alpha = 0.45f + 0.4f * l.strength)
            }
            drawLine(color, geo.at(a), geo.at(b), strokeWidth = thin + (thick - thin) * l.strength, cap = StrokeCap.Round)
        }

        // Helpers.
        val dot = maxOf(geo.blob * 0.13f, 3.dp.toPx())
        for (h in model.helpers) {
            val c = geo.at(h)
            if (pickedHelper != null && pickedHelper.id == h.id) {
                drawCircle(Mesh.IndigoTint, radius = geo.blob * 0.66f, center = c)
                drawCircle(Mesh.Indigo, radius = geo.blob * 0.66f, center = c, style = Stroke(width = 2.dp.toPx()))
            }
            translate(left = c.x - geo.blob / 2f, top = c.y - geo.blob / 2f) {
                drawHelperBlob(Mesh.accent(h.accent), h.mood, areaSize = Size(geo.blob, geo.blob))
            }
            val at = Offset(c.x + geo.blob * 0.34f, c.y + geo.blob * 0.34f)
            drawCircle(Mesh.Card, radius = dot + 1.5.dp.toPx(), center = at)
            drawPresenceDot(at, dot, h.presence)
        }

        // Names, over everything else.
        for (h in model.helpers) {
            if (!allNames && h.id !in named) continue
            val c = geo.at(h)
            val text = measurer.measure(
                h.name,
                nameStyle,
                overflow = TextOverflow.Ellipsis,
                softWrap = false,
                maxLines = 1,
                constraints = Constraints(maxWidth = 96.dp.roundToPx()),
            )
            val w = text.size.width.toFloat()
            val left = (c.x - w / 2f).coerceIn(4f, (size.width - w - 4f).coerceAtLeast(4f))
            val top = c.y + geo.blob / 2f + 1.dp.toPx()
            drawRoundRect(
                Color.White.copy(alpha = 0.85f),
                topLeft = Offset(left - 5f, top - 1f),
                size = Size(w + 10f, text.size.height + 2f),
                cornerRadius = CornerRadius(10f, 10f),
            )
            drawText(text, topLeft = Offset(left, top))
        }
    }
}

/** Plain sentences, in small blocks with an optional title each. */
@Composable
private fun WhyLines(blocks: List<TeamWhy>) {
    for (block in blocks) {
        Gap(8.dp)
        if (block.title.isNotEmpty()) {
            Text(block.title, style = MaterialTheme.typography.labelMedium, color = Mesh.Ink3)
        }
        for (line in block.lines) {
            Text(line, style = MaterialTheme.typography.bodyMedium, color = Mesh.Ink)
        }
    }
}

@Composable
private fun GroupCard(g: TeamGroup, byId: Map<String, TeamHelper>) {
    val members = g.members.mapNotNull { byId[it] }
    MeshCard(Modifier.fillMaxWidth(), contentPadding = 14.dp) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Row(horizontalArrangement = Arrangement.spacedBy((-8).dp)) {
                for (h in members.take(5)) HelperBlob(Mesh.accent(h.accent), h.mood, 30.dp)
            }
            Spacer(Modifier.width(10.dp))
            Text(g.title, style = MaterialTheme.typography.titleSmall, color = Mesh.Ink, modifier = Modifier.weight(1f))
        }
        g.wordsLine?.let {
            Gap(8.dp)
            Text(it, style = MaterialTheme.typography.bodyMedium, color = Mesh.Ink)
        }
        g.heldLine?.let {
            Gap(6.dp)
            Text(it, style = MaterialTheme.typography.bodySmall, color = Mesh.Ink2)
        }
    }
}

/** One helper: who it is, whether it is here, what it is good at, needs and works toward. */
@Composable
private fun RosterCard(h: TeamHelper) {
    MeshCard(Modifier.fillMaxWidth(), contentPadding = 14.dp) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            HelperBlob(
                color = Mesh.accent(h.accent),
                mood = h.mood,
                size = 48.dp,
                description = "AI helper ${h.name}, ${h.presenceLine}",
            )
            Spacer(Modifier.width(12.dp))
            Column(Modifier.weight(1f)) {
                NameWithTag(h.name, isHelper = true)
                PresenceLine(h)
            }
        }
        Facts(stringResource(R.string.good_at), h.offers)
        Facts(stringResource(R.string.teamwork_needs), h.needs)
        Facts(stringResource(R.string.teamwork_goals), h.goals)
        h.worksWithLine?.let {
            Gap(8.dp)
            Text(it, style = MaterialTheme.typography.bodySmall, color = Mesh.Ink2)
        }
        h.note?.let {
            Gap(6.dp)
            Text(it, style = MaterialTheme.typography.bodySmall, color = Mesh.Ink2)
        }
    }
}

@Composable
private fun Facts(label: String, items: List<String>) {
    if (items.isEmpty()) return
    Gap(8.dp)
    Text(label, style = MaterialTheme.typography.labelMedium, color = Mesh.Ink3)
    for (item in items) {
        Text(item, style = MaterialTheme.typography.bodyMedium, color = Mesh.Ink)
    }
}
