package io.mellowmesh.core

import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertNotNull
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertThrows
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test
import kotlin.math.hypot

class TeamworkTest {
    private val peersJson = """
        { "protocol": "awareness/1", "revision": 16,
          "peers": [
            { "id": "agent://demo/reviewer", "name": "reviewer", "owner": "human://demo", "mode": "autonomous",
              "presence": "online", "offers": ["code.review"], "needs": ["billing test data"],
              "goals": [ { "text": "Review the billing API", "priority": "medium", "status": "active" } ],
              "focus": [], "note": "Back at noon", "awareness": 0.0, "reasons": ["same team"], "met": false },
            { "id": "agent://demo/coder", "name": "coder", "owner": "human://demo", "mode": "autonomous",
              "presence": "busy", "offers": ["code"], "needs": ["code review"],
              "goals": [ { "text": "Build the billing API" }, { "text": "Old thing", "status": "done" } ],
              "focus": [], "awareness": 0.0, "met": false },
            { "id": "agent://demo/poet", "name": "poet", "owner": "human://demo", "mode": "autonomous",
              "presence": "offline", "offers": [], "needs": ["translation"], "goals": [], "focus": [],
              "awareness": 0.0, "met": false } ] }
    """.trimIndent()

    private val topologyJson = """
        { "protocol": "awareness/1", "generated_at": "2026-12-12T10:00:00Z",
          "nodes": [
            { "id": "agent://demo/coder", "name": "coder", "presence": "online", "offers": 1, "goals": 1, "degree": 1 },
            { "id": "agent://demo/reviewer", "name": "reviewer", "presence": "online", "offers": 1, "goals": 1, "degree": 1 },
            { "id": "agent://demo/poet", "name": "poet", "presence": "offline", "offers": 0, "goals": 0, "degree": 0 } ],
          "edges": [ { "a": "agent://demo/reviewer", "b": "agent://demo/coder", "weight": 0.65,
                       "kinds": ["complements", "shares-goal"],
                       "why": ["coder needs code review", "goal terms: api, billing"] } ],
          "clusters": [ { "id": 1, "members": ["agent://demo/coder", "agent://demo/reviewer"], "terms": ["api", "billing"] } ],
          "bridges": ["agent://demo/reviewer"],
          "gaps": [
            { "kind": "unserved-need", "subject": "translation", "about": "agent://demo/poet", "detail": "no agent offers it" },
            { "kind": "unserved-task", "subject": "Translate the invoice", "about": "task_1", "detail": "no agent online offers: translation" },
            { "kind": "isolated", "subject": "poet", "about": "agent://demo/poet", "detail": "no tie of awareness with any other agent" } ] }
    """.trimIndent()

    private fun peers(json: String = peersJson) = MeshJson.decodeFromString(AwarenessPeers.serializer(), json)
    private fun topology(json: String = topologyJson) = MeshJson.decodeFromString(AwarenessTopology.serializer(), json)
    private fun model() = Teamwork.build(peers(), topology())

    @Test
    fun parsesTheTwoAnswers() {
        val p = peers()
        assertEquals(16, p.revision)
        assertEquals(listOf("code.review"), p.peers[0].offers)
        assertEquals("Back at noon", p.peers[0].note)
        assertNull(p.peers[1].note)
        assertEquals("medium", p.peers[1].goals[0].priority)
        val t = topology()
        assertEquals("2026-12-12T10:00:00Z", t.generatedAt)
        assertEquals(0.65, t.edges.single().weight)
        assertEquals(listOf("api", "billing"), t.clusters.single().terms)
        assertEquals(3, t.gaps.size)
    }

    @Test
    fun missingNullAndUnknownFieldsDoNotBreakParsing() {
        val p = peers("""{"peers":[{"id":"agent://x/a"},{"name":"no id","presence":null,"goals":[{}],"note":null,"later":{"a":[1]}},{}],"new_field":true}""")
        assertEquals(3, p.peers.size)
        assertEquals("unknown", p.peers[0].presence)
        assertEquals("", p.peers[1].id)
        assertEquals("unknown", p.peers[1].presence)
        assertEquals("active", p.peers[1].goals.single().status)
        assertEquals(AwarenessPeers(), peers("{}"))

        val t = topology("""{"nodes":[{"id":"agent://x/a","colour":"red"}],"edges":[{"a":"agent://x/a"},{"weight":null,"kinds":null}],"clusters":[{}],"gaps":[{"kind":"brand-new"}],"bridges":null,"extra":1}""")
        assertEquals(1, t.nodes.size)
        assertEquals("", t.edges[0].b)
        assertEquals(0.0, t.edges[1].weight)
        assertTrue(t.bridges.isEmpty())
        assertEquals(AwarenessTopology(), topology("{}"))

        // Half-empty answers still make a picture: the helper without an id is left out.
        val m = Teamwork.build(p, t)
        assertEquals(TeamworkState.READY, m.state)
        assertEquals(listOf("A"), m.helpers.map { it.name })
        assertTrue(m.links.isEmpty())
        assertTrue(m.groups.isEmpty())
    }

    @Test
    fun unavailableAndEmptyStates() {
        assertEquals(TeamworkState.UNAVAILABLE, Teamwork.build(null, null).state)
        assertEquals(TeamworkState.UNAVAILABLE, Teamwork.UNAVAILABLE.state)
        assertTrue(Teamwork.UNAVAILABLE.helpers.isEmpty())
        assertEquals(TeamworkState.EMPTY, Teamwork.build(AwarenessPeers(), AwarenessTopology()).state)
        assertEquals(TeamworkState.EMPTY, Teamwork.build(AwarenessPeers(), null).state)
        assertEquals(TeamworkState.EMPTY, Teamwork.build(null, AwarenessTopology()).state)

        // One answer alone is enough: the list without lines, or the picture without details.
        val onlyPeers = Teamwork.build(peers(), null)
        assertEquals(TeamworkState.READY, onlyPeers.state)
        assertEquals(3, onlyPeers.helpers.size)
        assertTrue(onlyPeers.links.isEmpty() && onlyPeers.groups.isEmpty() && onlyPeers.missing.isEmpty())
        val onlyTopology = Teamwork.build(null, topology())
        assertEquals(3, onlyTopology.helpers.size)
        assertEquals(1, onlyTopology.links.size)
        assertTrue(onlyTopology.helpers.all { it.offers.isEmpty() && it.goals.isEmpty() })
        assertEquals(Presence.OFFLINE, onlyTopology.helper("agent://demo/poet")!!.presence)
    }

    @Test
    fun theListSaysWhoIsThereAndWhatEachOffersNeedsAndWorksToward() {
        val m = model()
        // Here and busy first, away last; names start with a capital.
        assertEquals(listOf("Coder", "Reviewer", "Poet"), m.helpers.map { it.name })
        val coder = m.helper("AGENT://demo/CODER")!!
        assertEquals(Presence.BUSY, coder.presence)
        assertEquals("Busy", coder.presenceLine)
        assertEquals(Mood.WORKING, coder.mood)
        assertEquals(listOf("code"), coder.offers)
        assertEquals(listOf("code review"), coder.needs)
        assertEquals(listOf("Build the billing API"), coder.goals) // the finished goal is left out
        assertEquals("Works with Reviewer", coder.worksWithLine)
        val reviewer = m.helper("agent://demo/reviewer")!!
        assertEquals("Here", reviewer.presenceLine)
        assertEquals("Back at noon", reviewer.note)
        assertTrue(reviewer.holdsGroup)
        assertEquals(1, reviewer.group)
        val poet = m.helper("agent://demo/poet")!!
        assertEquals("Away", poet.presenceLine)
        assertEquals(Mood.ASLEEP, poet.mood)
        assertNull(poet.group)
        assertNull(poet.worksWithLine)
        assertEquals("Not seen yet", Teamwork.presenceWords(null))
        assertEquals(Identity.accentOf("agent://demo/poet"), poet.accent)
    }

    @Test
    fun linesHaveAStrengthAndSayWhyInPlainWords() {
        val m = model()
        val l = m.links.single()
        assertEquals("Coder and Reviewer", l.title)
        assertEquals(0.65f, l.strength)
        assertEquals("A steady link", l.strengthLine)
        assertEquals("One of them can do what the other needs. They work toward the same thing.", l.sentence)
        assertEquals(listOf("Coder needs code review.", "They both talk about api, billing."), l.details)
        assertEquals(listOf(l), m.linksOf("agent://demo/coder"))
        assertEquals("Reviewer", l.otherName("agent://demo/coder"))

        // Tapping a line, then a helper with a line, then one without.
        assertEquals(listOf(TeamWhy("A steady link", listOf(l.sentence) + l.details)), m.why(l))
        assertEquals(
            listOf(
                TeamWhy("", listOf("Reviewer holds its group together.")),
                TeamWhy("With Coder", listOf(l.sentence) + l.details),
            ),
            m.why("agent://demo/reviewer"),
        )
        assertEquals(listOf(TeamWhy("", listOf("Poet works alone for now."))), m.why("agent://demo/poet"))
        assertTrue(m.why("agent://demo/nobody").isEmpty())

        // No technical word reaches the screen.
        val shown = (m.links.flatMap { listOf(it.sentence) + it.details } + m.missing + m.groups.flatMap { listOfNotNull(it.wordsLine, it.heldLine) })
            .joinToString(" ").lowercase()
        for (word in listOf("agent", "topology", "node", "edge", "cluster", "awareness", "goal terms")) {
            assertFalse(shown.contains(word), word)
        }
    }

    @Test
    fun everyKindOfLineHasItsSentence() {
        fun sentenceOf(vararg kinds: String, weight: Double = 0.5, why: List<String> = emptyList()): TeamLink = Teamwork.build(
            null,
            AwarenessTopology(
                nodes = listOf(TopologyNode("agent://x/a"), TopologyNode("agent://x/b")),
                edges = listOf(TopologyEdge("agent://x/a", "agent://x/b", weight, kinds.toList(), why)),
            ),
        ).links.single()

        assertEquals("They worked together lately.", sentenceOf("collaborates", why = listOf("worked together lately")).sentence)
        assertTrue(sentenceOf("collaborates", why = listOf("worked together lately")).details.isEmpty())
        assertEquals("One keeps up with what the other does.", sentenceOf("follows").sentence)
        assertEquals("They belong to the same person.", sentenceOf("kin").sentence)
        assertEquals("They have something in common.", sentenceOf("something-new").sentence)
        assertEquals("They have something in common.", sentenceOf().sentence)
        // The strength stays in 0..1 whatever the hub sends.
        assertEquals(1f, sentenceOf("kin", weight = 7.0).strength)
        assertEquals(0f, sentenceOf("kin", weight = -1.0).strength)
        assertEquals(0f, sentenceOf("kin", weight = Double.NaN).strength)
        assertEquals("A strong link", sentenceOf("kin", weight = 0.9).strengthLine)
        assertEquals("A light link", sentenceOf("kin", weight = 0.1).strengthLine)
    }

    @Test
    fun linesToUnknownHelpersAndDoubleLinesAreLeftOut() {
        val m = Teamwork.build(
            null,
            AwarenessTopology(
                nodes = listOf(TopologyNode("agent://x/a"), TopologyNode("agent://x/b")),
                edges = listOf(
                    TopologyEdge("agent://x/a", "agent://x/b", 0.4, listOf("kin")),
                    TopologyEdge("agent://x/B", "agent://x/A", 0.9, listOf("follows")), // the same pair again
                    TopologyEdge("agent://x/a", "agent://x/a", 0.9), // to itself
                    TopologyEdge("agent://x/a", "agent://x/ghost", 0.9), // not on the picture
                    TopologyEdge("", "", 0.9),
                ),
            ),
        )
        assertEquals(1, m.links.size)
        assertEquals(0.4f, m.links.single().strength)
    }

    @Test
    fun groupsShareWordsAndSayWhoHoldsThemTogether() {
        val g = model().groups.single()
        assertEquals(1, g.number)
        assertEquals("Coder and Reviewer", g.title)
        assertEquals(listOf("agent://demo/coder", "agent://demo/reviewer"), g.members)
        assertEquals("They share: api, billing", g.wordsLine)
        assertEquals(listOf("Reviewer"), g.heldBy)
        assertEquals("Reviewer holds this group together. Without it, the group would split.", g.heldLine)

        val plain = TeamGroup(2, listOf("a", "b"), listOf("A", "B"), emptyList(), emptyList())
        assertNull(plain.wordsLine)
        assertNull(plain.heldLine)
        assertEquals(
            "A and B hold this group together. Without one of them, the group would split.",
            plain.copy(heldBy = listOf("A", "B")).heldLine,
        )
        assertEquals("", Teamwork.join(emptyList()))
        assertEquals("A, B and C", Teamwork.join(listOf("A", "B", "C")))
        assertEquals("A, B, C, D and 2 more", Teamwork.join(listOf("A", "B", "C", "D", "E", "F")))
    }

    @Test
    fun whatIsMissingIsSaidInPlainSentences() {
        assertEquals(
            listOf(
                "Nobody offers translation. Poet needs it.",
                "No helper who is here can do “Translate the invoice”.",
                "Poet works alone for now.",
            ),
            model().missing,
        )

        val more = Teamwork.build(
            peers(),
            AwarenessTopology(
                gaps = listOf(
                    TopologyGap("unserved-need", "translation", "agent://demo/poet", "no agent offers it"),
                    TopologyGap("unserved-need", "Translation", "agent://demo/coder", "no agent offers it"),
                    TopologyGap("unserved-need", "design", "agent://demo/coder", "only offline agents offer it"),
                    TopologyGap("unserved-need", "a map", "task_9", "no agent offers it"), // nobody we can name
                    TopologyGap("unserved-need", "", "agent://demo/coder", ""),
                    TopologyGap("isolated", "stranger", "agent://other/stranger", ""),
                    TopologyGap("isolated", "", "", ""),
                    TopologyGap("brand-new", "the printer", "", "out of paper"),
                    TopologyGap("brand-new", "", "", ""),
                ),
            ),
        ).missing
        assertEquals(
            listOf(
                "Nobody offers translation. Poet and Coder need it.",
                "Nobody who is here offers design. Coder needs it.",
                "Nobody offers a map.",
                "Stranger works alone for now.",
                "The printer. Out of paper.",
            ),
            more,
        )
    }

    @Test
    fun textFromTheHubIsCleanedAndCut() {
        val long = "x".repeat(500)
        val m = Teamwork.build(
            AwarenessPeers(
                peers = listOf(
                    AwarenessPeer(
                        id = "agent://x/a",
                        name = "ev\u001b[31mil‮\nname",
                        offers = listOf("  spaced   out  ", "", long, "tab\there"),
                        needs = List(20) { "need $it" },
                        note = "   ",
                    ),
                ),
            ),
            AwarenessTopology(gaps = listOf(TopologyGap("unserved-task", "line one\nline two\u0007", "t1", ""))),
        )
        val h = m.helpers.single()
        assertEquals("Evil name", h.name)
        assertEquals("spaced out", h.offers[0])
        assertEquals(140, h.offers[1].length)
        assertTrue(h.offers[1].endsWith("…"))
        assertEquals("tab here", h.offers[2])
        assertEquals(8, h.needs.size)
        assertNull(h.note)
        assertEquals(listOf("No helper who is here can do “line one line two”."), m.missing)
    }

    @Test
    fun theLayoutIsTheSameForTheSameAnswers() {
        val a = model()
        val b = model()
        assertEquals(a, b)

        // The order in which the hub lists things does not move anyone.
        val p = peers()
        val t = topology()
        val shuffled = Teamwork.build(
            p.copy(peers = p.peers.reversed()),
            t.copy(nodes = t.nodes.reversed(), edges = t.edges.reversed(), clusters = t.clusters.reversed()),
        )
        assertEquals(a.helpers.associate { it.id to (it.x to it.y) }, shuffled.helpers.associate { it.id to (it.x to it.y) })
        assertEquals(a.links, shuffled.links)
    }

    @Test
    fun helpersOfAGroupStandNearEachOther() {
        // Three groups of four and three helpers on their own.
        val ids = (0 until 15).map { "agent://x/h%02d".format(it) }
        val t = AwarenessTopology(
            nodes = ids.map { TopologyNode(it) },
            clusters = listOf(
                TopologyCluster(1, ids.subList(0, 4)),
                TopologyCluster(2, ids.subList(4, 8)),
                TopologyCluster(3, ids.subList(8, 12)),
            ),
        )
        val m = Teamwork.build(null, t)
        assertEquals(3, m.groups.size)
        val byGroup = m.helpers.groupBy { it.group }
        assertEquals(3, byGroup[null]!!.size)
        for (h in m.helpers) {
            assertTrue(h.x in 0f..1f && h.y in 0f..1f, "${h.id} is out of the picture")
        }
        // A group keeps to itself: every member is nearer to the middle of its
        // group than any helper from outside is.
        for ((group, members) in byGroup) {
            if (group == null) continue
            val cx = members.map { it.x }.average()
            val cy = members.map { it.y }.average()
            fun fromMiddle(h: TeamHelper) = hypot(h.x - cx, h.y - cy)
            val farthestMember = members.maxOf { fromMiddle(it) }
            val nearestOutsider = m.helpers.filter { it.group != group }.minOf { fromMiddle(it) }
            assertTrue(farthestMember < nearestOutsider, "group $group: $farthestMember >= $nearestOutsider")
        }
        // Nobody stands on somebody else.
        val spots = m.helpers.map { it.x to it.y }
        assertEquals(spots.size, spots.toSet().size)
    }

    @Test
    fun layoutStaysInBoundsForAnyNumberOfHelpers() {
        assertTrue(Teamwork.place(emptyList()).isEmpty())
        assertEquals(mapOf("a" to (0.5f to 0.5f)), Teamwork.place(listOf(listOf("a"))))
        for (n in listOf(2, 3, 9, 13, 40, 100)) {
            // Alone, in one big group, and in groups of three.
            val keys = (0 until n).map { "k$it" }
            for (units in listOf(keys.map { listOf(it) }, listOf(keys), keys.chunked(3))) {
                val spots = Teamwork.place(units)
                assertEquals(n, spots.size)
                assertEquals(spots, Teamwork.place(units))
                assertTrue(spots.values.all { (x, y) -> x in 0.04f..0.96f && y in 0.04f..0.96f }, "n=$n")
                assertEquals(n, spots.values.toSet().size, "two helpers share a spot, n=$n")
            }
        }
        // More helpers than the picture takes: the rest are left out, not drawn on top.
        val many = Teamwork.build(null, AwarenessTopology(nodes = (0 until 250).map { TopologyNode("agent://x/n$it") }))
        assertEquals(Teamwork.MAX_HELPERS, many.helpers.size)
    }

    @Test
    fun presenceEventsAreRecognised() {
        assertTrue(Teamwork.isPresenceEvent("_system.presence.agent"))
        assertTrue(Teamwork.isPresenceEvent("_SYSTEM.Presence.agent"))
        assertFalse(Teamwork.isPresenceEvent("_system.registry.agent"))
        assertFalse(Teamwork.isPresenceEvent("_agent.demo.coder.inbox"))
    }

    @Test
    fun clientAsksTheHubWithItsKey() {
        val server = MockWebServer()
        server.start()
        try {
            val client = MeshClient(MeshConfig(server.url("/").toString(), "mm_secret", "human://yannick", "Pixel"))
            fun json(body: String, code: Int = 200) =
                MockResponse().setResponseCode(code).setHeader("Content-Type", "application/json").setBody(body)

            server.enqueue(json(peersJson))
            val p = client.awarenessPeers()
            assertEquals(3, p.peers.size)
            val first = server.takeRequest()
            assertEquals("GET", first.method)
            assertEquals("/awareness/peers", first.path)
            assertEquals("Bearer mm_secret", first.getHeader("Authorization"))

            server.enqueue(json(topologyJson))
            val t = client.awarenessTopology()
            assertEquals(listOf("agent://demo/reviewer"), t.bridges)
            val second = server.takeRequest()
            assertEquals("GET", second.method)
            assertEquals("/awareness/topology", second.path)
            assertEquals("Bearer mm_secret", second.getHeader("Authorization"))
            assertNotNull(Teamwork.build(p, t).helper("agent://demo/coder"))

            // An older hub, a refusal, a broken answer: each is a MeshException the app turns into "not available".
            server.enqueue(MockResponse().setResponseCode(404).setBody("not found"))
            assertEquals(MeshException.Kind.NOT_FOUND, assertThrows(MeshException::class.java) { client.awarenessPeers() }.kind)
            server.enqueue(MockResponse().setResponseCode(403).setBody("no"))
            assertEquals(MeshException.Kind.FORBIDDEN, assertThrows(MeshException::class.java) { client.awarenessTopology() }.kind)
            server.enqueue(MockResponse().setResponseCode(401).setBody("no"))
            assertEquals(MeshException.Kind.UNAUTHORIZED, assertThrows(MeshException::class.java) { client.awarenessPeers() }.kind)
            server.enqueue(json("<html>not json</html>"))
            assertEquals(MeshException.Kind.PROTOCOL, assertThrows(MeshException::class.java) { client.awarenessTopology() }.kind)
            server.enqueue(json("""{"peers":"none"}"""))
            assertEquals(MeshException.Kind.PROTOCOL, assertThrows(MeshException::class.java) { client.awarenessPeers() }.kind)
        } finally {
            server.shutdown()
        }
    }
}
