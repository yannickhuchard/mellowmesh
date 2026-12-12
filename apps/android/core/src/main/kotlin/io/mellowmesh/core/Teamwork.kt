package io.mellowmesh.core

import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.min
import kotlin.math.sin
import kotlin.math.sqrt

/** What the Teamwork place has to show. */
enum class TeamworkState {
    /** This hub cannot say how its helpers work together (older, or it refused). */
    UNAVAILABLE,

    /** It can, and there is no helper yet. */
    EMPTY,
    READY,
}

/** One helper on the Teamwork picture and in its list. */
data class TeamHelper(
    val id: String,
    val name: String,
    val owner: String,
    /** null: the hub does not know. */
    val presence: Presence?,
    val offers: List<String>,
    val needs: List<String>,
    /** What it works toward (finished goals are left out). */
    val goals: List<String>,
    val note: String?,
    val accent: Accent,
    /** Where it stands on the picture, both in 0..1. */
    val x: Float,
    val y: Float,
    /** The number of its group, or null when it is in none. */
    val group: Int?,
    /** Its group would split without it. */
    val holdsGroup: Boolean,
    /** Names of the helpers it has a line with, strongest first. */
    val worksWith: List<String>,
) {
    val presenceLine: String get() = Teamwork.presenceWords(presence)

    /** How the clay blob looks: grey when away or not seen, busy when busy. */
    val mood: Mood
        get() = when (presence) {
            Presence.BUSY -> Mood.WORKING
            Presence.ONLINE, Presence.IDLE -> Mood.IDLE
            Presence.OFFLINE, null -> Mood.ASLEEP
        }

    /** "Works with Coder and Poet", or null when it has no line. */
    val worksWithLine: String?
        get() = if (worksWith.isEmpty()) null else "Works with ${Teamwork.join(worksWith)}"
}

/** A line between two helpers. */
data class TeamLink(
    val a: String,
    val b: String,
    val aName: String,
    val bName: String,
    /** 0..1: the thicker the line, the more the two have to do with each other. */
    val strength: Float,
    /** Why the line is there, in plain words. */
    val sentence: String,
    /** More about it, as the hub tells it (plain text). */
    val details: List<String>,
) {
    val title: String get() = "$aName and $bName"

    val strengthLine: String
        get() = when {
            strength >= 0.66f -> "A strong link"
            strength >= 0.33f -> "A steady link"
            else -> "A light link"
        }

    fun joins(id: String): Boolean = a.equals(id, ignoreCase = true) || b.equals(id, ignoreCase = true)

    /** The name at the other end, seen from [id]. */
    fun otherName(id: String): String = if (a.equals(id, ignoreCase = true)) bName else aName
}

/** Helpers that belong together. */
data class TeamGroup(
    val number: Int,
    /** Helper ids. */
    val members: List<String>,
    val names: List<String>,
    /** The words they share. */
    val words: List<String>,
    /** Names of the helpers this group would split without. */
    val heldBy: List<String>,
) {
    val title: String get() = Teamwork.join(names)

    val wordsLine: String? get() = if (words.isEmpty()) null else "They share: ${words.joinToString(", ")}"

    val heldLine: String?
        get() = when (heldBy.size) {
            0 -> null
            1 -> "${heldBy[0]} holds this group together. Without it, the group would split."
            else -> "${Teamwork.join(heldBy)} hold this group together. Without one of them, the group would split."
        }
}

/** A few plain sentences under a small title (shown when a helper or a line is tapped). */
data class TeamWhy(val title: String, val lines: List<String>)

/** Everything the Teamwork place draws. Built by [Teamwork.build]; pure data. */
data class TeamworkModel(
    val available: Boolean,
    /** Away last, then by name: the order of the list. */
    val helpers: List<TeamHelper>,
    /** Strongest first. */
    val links: List<TeamLink>,
    val groups: List<TeamGroup>,
    /** What is missing, one plain sentence each. */
    val missing: List<String>,
) {
    val state: TeamworkState
        get() = when {
            !available -> TeamworkState.UNAVAILABLE
            helpers.isEmpty() -> TeamworkState.EMPTY
            else -> TeamworkState.READY
        }

    fun helper(id: String): TeamHelper? = helpers.firstOrNull { it.id.equals(id, ignoreCase = true) }

    fun linksOf(id: String): List<TeamLink> = links.filter { it.joins(id) }

    /** Why one line is there. */
    fun why(link: TeamLink): List<TeamWhy> = listOf(TeamWhy(link.strengthLine, listOf(link.sentence) + link.details))

    /** Who [id] works with and why; one sentence when it works alone. */
    fun why(id: String): List<TeamWhy> {
        val h = helper(id) ?: return emptyList()
        val out = ArrayList<TeamWhy>()
        if (h.holdsGroup) out += TeamWhy("", listOf("${h.name} holds its group together."))
        val mine = linksOf(h.id)
        if (mine.isEmpty()) {
            out += TeamWhy("", listOf("${h.name} works alone for now."))
        } else {
            for (l in mine.take(Teamwork.MAX_WHY)) out += TeamWhy("With ${l.otherName(h.id)}", listOf(l.sentence) + l.details)
        }
        return out
    }
}

/**
 * Turns what the hub knows about its helpers (who is around, what each
 * offers, needs and works toward, and the ties between them) into the
 * Teamwork place: a picture, groups, what is missing and a list. Pure and
 * deterministic: the same answers always give the same picture.
 *
 * Every string that comes from the hub was written by other parties; it is
 * cleaned of control characters, cut to a sane length and meant to be shown
 * as plain text only.
 */
object Teamwork {
    const val MAX_HELPERS = 100
    const val MAX_LINKS = 300
    const val MAX_GROUPS = 30
    const val MAX_MISSING = 30
    const val MAX_WHY = 6
    private const val MAX_NAME = 40
    private const val MAX_TEXT = 140
    private const val MAX_ITEMS = 8

    /** Nothing can be said: neither answer came. */
    val UNAVAILABLE = TeamworkModel(available = false, helpers = emptyList(), links = emptyList(), groups = emptyList(), missing = emptyList())

    /** The hub says so when a helper arrives or leaves (`_system.presence.agent`). */
    fun isPresenceEvent(topic: String): Boolean = topic.lowercase().startsWith("_system.presence")

    fun presenceWords(p: Presence?): String = when (p) {
        Presence.ONLINE -> "Here"
        Presence.BUSY -> "Busy"
        Presence.IDLE -> "Quiet for a while"
        Presence.OFFLINE -> "Away"
        null -> "Not seen yet"
    }

    /** "A", "A and B", "A, B and C"; beyond four names, "A, B, C, D and 2 more". */
    fun join(names: List<String>, max: Int = 4): String = when {
        names.isEmpty() -> ""
        names.size == 1 -> names[0]
        names.size > max -> names.take(max).joinToString(", ") + " and ${names.size - max} more"
        else -> names.dropLast(1).joinToString(", ") + " and " + names.last()
    }

    /**
     * [peers] and [topology] are the two answers of the hub; null means that
     * call failed. With neither, the place is "not available"; with one, it
     * shows what that one tells.
     */
    fun build(peers: AwarenessPeers?, topology: AwarenessTopology?): TeamworkModel {
        if (peers == null && topology == null) return UNAVAILABLE

        // ---- who is there ---------------------------------------------------
        class Raw(val id: String, var name: String, var owner: String, var presence: Presence?, val peer: AwarenessPeer?)

        val raw = LinkedHashMap<String, Raw>()
        for (p in peers?.peers.orEmpty()) {
            val id = clean(p.id, 200)
            if (id.isEmpty()) continue
            raw.getOrPut(id.lowercase()) { Raw(id, nameOf(p.name, id), clean(p.owner, 200), presenceOf(p.presence), p) }
        }
        for (n in topology?.nodes.orEmpty()) {
            val id = clean(n.id, 200)
            if (id.isEmpty()) continue
            val r = raw.getOrPut(id.lowercase()) { Raw(id, nameOf(n.name, id), "", presenceOf(n.presence), null) }
            if (r.presence == null) r.presence = presenceOf(n.presence)
        }
        val known = raw.values
            .sortedWith(compareBy<Raw> { it.name.lowercase() }.thenBy { it.id.lowercase() })
            .take(MAX_HELPERS)
        val byKey = known.associateBy { it.id.lowercase() }
        val nameOfKey = { key: String -> byKey[key]?.name }

        // ---- lines ----------------------------------------------------------
        val seenPairs = HashSet<String>()
        val links = topology?.edges.orEmpty()
            .mapNotNull { e ->
                val a = byKey[e.a.trim().lowercase()] ?: return@mapNotNull null
                val b = byKey[e.b.trim().lowercase()] ?: return@mapNotNull null
                if (a === b) return@mapNotNull null
                // The same pair is the same line, whichever end comes first.
                val (first, second) = if (a.id.lowercase() <= b.id.lowercase()) a to b else b to a
                if (!seenPairs.add(first.id.lowercase() + "\n" + second.id.lowercase())) return@mapNotNull null
                TeamLink(
                    a = first.id,
                    b = second.id,
                    aName = first.name,
                    bName = second.name,
                    strength = strengthOf(e.weight),
                    sentence = linkSentence(e.kinds),
                    details = linkDetails(e.why),
                )
            }
            .sortedWith(compareByDescending<TeamLink> { it.strength }.thenBy { it.a.lowercase() }.thenBy { it.b.lowercase() })
            .take(MAX_LINKS)

        // ---- groups ---------------------------------------------------------
        val holders = topology?.bridges.orEmpty().map { it.trim().lowercase() }.filter { it in byKey }.toSet()
        val grouped = HashSet<String>()
        val memberKeys = topology?.clusters.orEmpty()
            .sortedWith(compareBy<TopologyCluster> { it.id }.thenBy { c -> c.members.map { it.trim().lowercase() }.sorted().joinToString("\n") })
            .mapNotNull { c ->
                // A helper belongs to one group: the first that names it.
                val keys = c.members.map { it.trim().lowercase() }.distinct()
                    .filter { it in byKey && it !in grouped }
                    .sortedWith(compareBy<String> { byKey.getValue(it).name.lowercase() }.thenBy { it })
                if (keys.isEmpty()) return@mapNotNull null
                grouped += keys
                keys to c.terms.map { clean(it, MAX_NAME) }.filter { it.isNotEmpty() }.distinct().take(MAX_ITEMS)
            }
            .take(MAX_GROUPS)
        val groups = memberKeys.mapIndexed { i, (keys, words) ->
            TeamGroup(
                number = i + 1,
                members = keys.map { byKey.getValue(it).id },
                names = keys.map { byKey.getValue(it).name },
                words = words,
                heldBy = keys.filter { it in holders }.map { byKey.getValue(it).name },
            )
        }
        val groupOf = HashMap<String, Int>()
        memberKeys.forEachIndexed { i, (keys, _) -> keys.forEach { groupOf[it] = i + 1 } }

        // ---- the picture: groups first, then the helpers in no group ----------
        val units = memberKeys.map { it.first } + known.map { it.id.lowercase() }.filter { it !in groupOf }.map { listOf(it) }
        val spots = place(units)

        // ---- the list -------------------------------------------------------
        val partners = HashMap<String, MutableList<String>>()
        for (l in links) {
            partners.getOrPut(l.a.lowercase()) { ArrayList() } += l.bName
            partners.getOrPut(l.b.lowercase()) { ArrayList() } += l.aName
        }
        val helpers = known.map { r ->
            val key = r.id.lowercase()
            val spot = spots[key] ?: (0.5f to 0.5f)
            TeamHelper(
                id = r.id,
                name = r.name,
                owner = r.owner,
                presence = r.presence,
                offers = texts(r.peer?.offers.orEmpty()),
                needs = texts(r.peer?.needs.orEmpty()),
                goals = texts(r.peer?.goals.orEmpty().filter { it.status.trim().lowercase() != "done" }.map { it.text }),
                note = r.peer?.note?.let { clean(it, MAX_TEXT) }?.takeIf { it.isNotEmpty() },
                accent = Identity.accentOf(r.id),
                x = spot.first,
                y = spot.second,
                group = groupOf[key],
                holdsGroup = key in holders,
                worksWith = partners[key].orEmpty().distinct().take(MAX_ITEMS),
            )
        }.sortedWith(compareBy<TeamHelper> { presenceRank(it.presence) }.thenBy { it.name.lowercase() }.thenBy { it.id.lowercase() })

        return TeamworkModel(
            available = true,
            helpers = helpers,
            links = links,
            groups = groups,
            missing = missing(topology?.gaps.orEmpty(), nameOfKey),
        )
    }

    // ---- where everyone stands ----------------------------------------------------

    private const val CENTRE = 0.5
    /** How far the groups sit from the middle. */
    private const val RING = 0.29
    /** How far, at most, a member sits from its group's middle. */
    private const val GROUP_REACH = 0.15
    /** The radius used when everyone is one group, or the groups are many. */
    private const val WIDE = 0.36
    /** Up to this many groups stand around one circle; beyond, they fill the disc. */
    private const val RING_UNITS = 12
    /** Up to this many members stand around one circle; beyond, they fill the disc. */
    private const val RING_MEMBERS = 8
    private const val GOLDEN_ANGLE = 2.399963229728653
    private const val EDGE = 0.04

    /**
     * Positions in 0..1 for every key of [units] (each unit is one group; a
     * helper in no group is a unit of one). Groups stand around a circle, the
     * bigger ones with more room, and their members around each group's
     * middle. No randomness: the same units give the same positions.
     */
    internal fun place(units: List<List<String>>): Map<String, Pair<Float, Float>> {
        val out = LinkedHashMap<String, Pair<Float, Float>>()
        val live = units.filter { it.isNotEmpty() }
        when {
            live.isEmpty() -> Unit
            live.size == 1 -> spread(live[0], CENTRE, CENTRE, WIDE, -PI / 2, out)
            live.size <= RING_UNITS -> {
                val weights = live.map { sqrt(it.size.toDouble()) + 0.5 }
                val total = weights.sum()
                // The first group sits at the top.
                var at = -PI / 2 - PI * weights[0] / total
                live.forEachIndexed { i, unit ->
                    val span = 2 * PI * weights[i] / total
                    val mid = at + span / 2
                    // A group stays well inside its share of the circle, clear of its neighbours.
                    val reach = if (unit.size == 1) 0.0 else min(GROUP_REACH, RING * sin(min(span, PI) / 2) * 0.7)
                    spread(unit, CENTRE + RING * cos(mid), CENTRE + RING * sin(mid), reach, mid, out)
                    at += span
                }
            }
            else -> {
                val reach = min(GROUP_REACH, WIDE / sqrt(live.size.toDouble()) * 0.6)
                live.forEachIndexed { i, unit ->
                    val r = WIDE * sqrt((i + 0.5) / live.size)
                    val a = -PI / 2 + i * GOLDEN_ANGLE
                    spread(unit, CENTRE + r * cos(a), CENTRE + r * sin(a), if (unit.size == 1) 0.0 else reach, a, out)
                }
            }
        }
        return out
    }

    /** One group: alone in the middle, a few around a circle, many over the disc. */
    private fun spread(keys: List<String>, cx: Double, cy: Double, reach: Double, start: Double, out: MutableMap<String, Pair<Float, Float>>) {
        val n = keys.size
        keys.forEachIndexed { j, key ->
            val (r, a) = when {
                n == 1 -> 0.0 to 0.0
                n <= RING_MEMBERS -> reach to start + 2 * PI * j / n
                else -> reach * sqrt((j + 0.5) / n) to start + j * GOLDEN_ANGLE
            }
            out[key] = bound(cx + r * cos(a)) to bound(cy + r * sin(a))
        }
    }

    private fun bound(v: Double): Float = v.coerceIn(EDGE, 1 - EDGE).toFloat()

    // ---- words ------------------------------------------------------------------------

    private val SPACES = Regex("\\s+")

    /** One clean line of plain text, cut at [max] characters. */
    private fun clean(s: String, max: Int): String {
        val t = Sanitize.line(s).replace(SPACES, " ").trim()
        return if (t.length <= max) t else t.take(max - 1).trimEnd() + "…"
    }

    private fun texts(items: List<String>): List<String> =
        items.map { clean(it, MAX_TEXT) }.filter { it.isNotEmpty() }.distinct().take(MAX_ITEMS)

    /** The name to show: the one given, else the end of the id; it starts with a capital. */
    private fun nameOf(name: String, id: String): String =
        clean(name, MAX_NAME).ifEmpty { clean(Identity.shortName(id), MAX_NAME) }.ifEmpty { "Helper" }
            .replaceFirstChar { it.uppercase() }

    private fun presenceOf(wire: String): Presence? = PresenceRules.fromStatus(wire)

    private fun presenceRank(p: Presence?): Int = when (p) {
        Presence.ONLINE, Presence.BUSY -> 0
        Presence.IDLE, null -> 1
        Presence.OFFLINE -> 2
    }

    private fun strengthOf(weight: Double): Float = if (weight.isNaN()) 0f else weight.coerceIn(0.0, 1.0).toFloat()

    /** A sentence: first letter in capital, a full stop at the end. */
    private fun sentence(s: String): String {
        val t = clean(s, MAX_TEXT).replaceFirstChar { it.uppercase() }
        return if (t.isEmpty() || t.last() in ".!?…") t else "$t."
    }

    /** Why two helpers are joined, from the kinds of tie the hub names. */
    private fun linkSentence(kinds: List<String>): String {
        val said = kinds.map { it.trim().lowercase() }.distinct().mapNotNull {
            when (it) {
                "complements" -> "One of them can do what the other needs."
                "shares-goal" -> "They work toward the same thing."
                "collaborates" -> "They worked together lately."
                "follows" -> "One keeps up with what the other does."
                "kin" -> "They belong to the same person."
                else -> null
            }
        }
        return if (said.isEmpty()) "They have something in common." else said.joinToString(" ")
    }

    /** The hub's own reasons, as plain lines; what a sentence already says is left out. */
    private fun linkDetails(why: List<String>): List<String> =
        why.mapNotNull { line ->
            val t = clean(line, MAX_TEXT)
            val lower = t.lowercase()
            when {
                t.isEmpty() -> null
                lower == "worked together lately" -> null
                lower.startsWith("goal terms:") -> t.substring("goal terms:".length).trim().takeIf { it.isNotEmpty() }?.let { "They both talk about $it." }
                else -> sentence(t)
            }
        }.distinct().take(MAX_WHY)

    /** What the network lacks, one plain sentence per thing. */
    private fun missing(gaps: List<TopologyGap>, nameOfKey: (String) -> String?): List<String> {
        fun who(about: String): String? {
            val key = about.trim().lowercase()
            return nameOfKey(key) ?: key.takeIf { it.startsWith("agent://") }?.let { nameOf("", about.trim()) }
        }

        val out = ArrayList<String>()
        // The same need missing for several helpers is said once, with all of them.
        class Need(val subject: String, val hereOnly: Boolean, val names: MutableList<String> = ArrayList())

        val needs = LinkedHashMap<String, Need>()
        val order = ArrayList<Any>()
        for (g in gaps) {
            val subject = clean(g.subject, MAX_TEXT)
            when (g.kind.trim().lowercase()) {
                "unserved-need" -> {
                    if (subject.isEmpty()) continue
                    val away = g.detail.lowercase().contains("offline")
                    val need = needs.getOrPut(subject.lowercase() + "\n" + away) { Need(subject, away).also { order += it } }
                    who(g.about)?.let { if (it !in need.names) need.names += it }
                }
                "unserved-task" -> if (subject.isNotEmpty()) order += "No helper who is here can do “$subject”."
                "isolated" -> (who(g.about) ?: subject.takeIf { it.isNotEmpty() }?.let { nameOf(it, it) })
                    ?.let { order += "$it works alone for now." }
                else -> {
                    val words = listOf(subject, clean(g.detail, MAX_TEXT)).filter { it.isNotEmpty() }
                    if (words.isNotEmpty()) order += words.joinToString(" ") { sentence(it) }
                }
            }
        }
        for (item in order) {
            out += when (item) {
                is Need -> {
                    val first = if (item.hereOnly) "Nobody who is here offers ${item.subject}." else "Nobody offers ${item.subject}."
                    when (item.names.size) {
                        0 -> first
                        1 -> "$first ${item.names[0]} needs it."
                        else -> "$first ${join(item.names)} need it."
                    }
                }
                else -> item as String
            }
        }
        return out.distinct().take(MAX_MISSING)
    }
}
