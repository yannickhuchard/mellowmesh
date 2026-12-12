using System.Net;
using System.Text.Json;
using MellowMesh.Core.Api;
using MellowMesh.Core.Awareness;
using MellowMesh.Core.Home;
using MellowMesh.Core.Models;

namespace MellowMesh.Core.Tests;

public class TeamworkTests
{
    private const string Token = "mm_secret_token_123";

    private const string PeersJson = """
    { "protocol": "awareness/1", "revision": 16,
      "peers": [
        { "id": "agent://demo/reviewer", "name": "reviewer", "owner": "human://demo", "mode": "autonomous",
          "presence": "online", "offers": ["code.review"], "needs": ["billing test data"],
          "goals": [ { "text": "Review the billing API", "priority": "medium", "status": "active" } ],
          "focus": [], "note": "Back at two", "awareness": 0.0, "reasons": ["same owner"], "met": false },
        { "id": "agent://demo/coder", "name": "coder", "owner": "human://demo", "mode": "human-piloted",
          "presence": "busy", "offers": ["rust"], "needs": ["code review"],
          "goals": [ { "text": "Ship the billing API", "priority": "high", "status": "active" },
                     { "text": "Set up the project", "priority": "low", "status": "done" } ],
          "awareness": 0.4, "met": true },
        { "id": "agent://demo/tester", "name": "tester", "owner": "human://demo", "presence": "idle",
          "offers": ["billing test data"], "needs": [], "goals": [] },
        { "id": "agent://demo/poet", "name": "poet", "owner": "human://alice", "presence": "offline",
          "offers": ["poems"], "needs": ["translation"], "goals": [] },
        { "id": "agent://demo/newcomer", "name": "new-comer", "presence": "unknown" } ] }
    """;

    private const string TopologyJson = """
    { "protocol": "awareness/1", "generated_at": "2026-12-12T10:00:00.123456789Z",
      "nodes": [
        { "id": "agent://demo/coder", "name": "coder", "presence": "online", "offers": 1, "goals": 1, "degree": 2 },
        { "id": "agent://demo/reviewer", "name": "reviewer", "presence": "online", "offers": 1, "goals": 1, "degree": 2 },
        { "id": "agent://demo/tester", "name": "tester", "presence": "idle", "offers": 1, "goals": 0, "degree": 1 },
        { "id": "agent://demo/poet", "name": "poet", "presence": "offline", "offers": 1, "goals": 0, "degree": 0 },
        { "id": "agent://demo/newcomer", "name": "new-comer", "presence": "unknown", "offers": 0, "goals": 0, "degree": 0 } ],
      "edges": [
        { "a": "agent://demo/reviewer", "b": "agent://demo/coder", "weight": 0.65,
          "kinds": ["complements", "shares-goal"],
          "why": ["coder needs code review", "goal terms: api, billing"] },
        { "a": "agent://demo/tester", "b": "agent://demo/reviewer", "weight": 0.2,
          "kinds": ["collaborates"], "why": ["worked together lately"] },
        { "a": "agent://demo/coder", "b": "agent://demo/ghost", "weight": 0.9, "kinds": ["kin"] } ],
      "clusters": [ { "id": 1, "members": ["agent://demo/coder", "agent://demo/reviewer", "agent://demo/tester"], "terms": ["api", "billing"] } ],
      "bridges": ["agent://demo/reviewer"],
      "gaps": [
        { "kind": "unserved-need", "subject": "translation", "about": "agent://demo/poet", "detail": "no agent offers it" },
        { "kind": "unserved-need", "subject": "poems", "about": "agent://demo/coder", "detail": "only offline agents offer it" },
        { "kind": "unserved-task", "subject": "Translate the manual", "about": "t1", "detail": "no agent online offers: translation" },
        { "kind": "isolated", "subject": "new-comer", "about": "agent://demo/newcomer", "detail": "no tie of awareness with any other agent" },
        { "kind": "something-new", "subject": "x", "about": "y", "detail": "z" } ] }
    """;

    private static (MeshClient Client, FakeHandler Handler) Make()
    {
        var handler = new FakeHandler();
        return (new MeshClient("http://127.0.0.1:40000/", Token, handler, "DARKSEID"), handler);
    }

    private static TeamworkModel Sample() => TeamworkModel.Build(
        MeshJson.Deserialize<AwarenessPeers>(PeersJson),
        MeshJson.Deserialize<AwarenessTopology>(TopologyJson));

    // ---- the two calls -----------------------------------------------------------

    [Fact]
    public async Task Client_ReadsPeersAndTopologyWithTheBearer()
    {
        var (c, h) = Make();
        h.On("GET", "/awareness/peers", PeersJson);
        h.On("GET", "/awareness/topology", TopologyJson);

        var peers = await c.GetAwarenessPeersAsync();
        Assert.Equal("awareness/1", peers.Protocol);
        Assert.Equal(16L, peers.Revision);
        Assert.Equal(5, peers.Peers!.Count);
        var reviewer = peers.Peers[0];
        Assert.Equal("agent://demo/reviewer", reviewer.Id);
        Assert.Equal("online", reviewer.Presence);
        Assert.Equal(new[] { "code.review" }, reviewer.Offers);
        Assert.Equal("Review the billing API", reviewer.Goals![0].Text);
        Assert.Equal("Back at two", reviewer.Note);
        Assert.False(reviewer.Met);
        Assert.Null(peers.Peers[4].Offers);

        var topology = await c.GetAwarenessTopologyAsync();
        Assert.Equal(new DateTimeOffset(2026, 12, 12, 10, 0, 0, TimeSpan.Zero).AddTicks(1234567), topology.GeneratedAt);
        Assert.Equal(5, topology.Nodes!.Count);
        Assert.Equal(2, topology.Nodes[0].Degree);
        Assert.Equal(0.65, topology.Edges![0].Weight);
        Assert.Equal(new[] { "complements", "shares-goal" }, topology.Edges[0].Kinds);
        Assert.Equal(new[] { "api", "billing" }, topology.Clusters![0].Terms);
        Assert.Equal(new[] { "agent://demo/reviewer" }, topology.Bridges);
        Assert.Equal("unserved-need", topology.Gaps![0].Kind);

        Assert.Equal(new[] { "/awareness/peers", "/awareness/topology" }, h.Requests.Select(r => r.PathAndQuery));
        Assert.All(h.Requests, r =>
        {
            Assert.Equal(HttpMethod.Get, r.Method);
            Assert.Equal("Bearer " + Token, r.Authorization);
            Assert.Null(r.Body);
        });
    }

    [Theory]
    [InlineData(HttpStatusCode.NotFound)]
    [InlineData(HttpStatusCode.Unauthorized)]
    [InlineData(HttpStatusCode.Forbidden)]
    [InlineData(HttpStatusCode.InternalServerError)]
    public async Task Client_FailureIsAnApiException_AndTheModelSaysNotAvailable(HttpStatusCode status)
    {
        var (c, h) = Make();
        h.On("GET", "/awareness/peers", """{"error":"no"}""", status);
        h.On("GET", "/awareness/topology", """{"error":"no"}""", status);
        var e = await Assert.ThrowsAsync<MeshApiException>(() => c.GetAwarenessPeersAsync());
        Assert.Equal(status, e.Status);
        await Assert.ThrowsAsync<MeshApiException>(() => c.GetAwarenessTopologyAsync());

        var model = await TeamworkModel.LoadAsync(c);
        Assert.Equal(TeamworkState.Unavailable, model.State);
        Assert.Empty(model.Helpers);
        Assert.Empty(model.Links);
        Assert.Empty(model.Groups);
        Assert.Empty(model.Missing);
    }

    [Fact]
    public async Task Load_OldHubWithoutTheRoutes_IsNotAvailable()
    {
        var (c, h) = Make(); // no route at all: the fake answers 404 in plain text
        var model = await TeamworkModel.LoadAsync(c);
        Assert.Same(TeamworkModel.Unavailable, model);
        Assert.Equal(2, h.Requests.Count);
    }

    [Fact]
    public async Task Load_AnswersThatMakeNoSense_AreNotAvailable()
    {
        var (c, h) = Make();
        h.On("GET", "/awareness/peers", "<html>not json</html>");
        h.On("GET", "/awareness/topology", """{"nodes":"many"}""");
        Assert.Equal(TeamworkState.Unavailable, (await TeamworkModel.LoadAsync(c)).State);
    }

    [Fact]
    public async Task Load_OneAnswerIsEnough()
    {
        var (c, h) = Make();
        h.On("GET", "/awareness/peers", PeersJson);
        h.On("GET", "/awareness/topology", "{}", HttpStatusCode.Forbidden);
        var rosterOnly = await TeamworkModel.LoadAsync(c);
        Assert.Equal(TeamworkState.Ready, rosterOnly.State);
        Assert.Equal(5, rosterOnly.Helpers.Count);
        Assert.Empty(rosterOnly.Links);
        Assert.Empty(rosterOnly.Groups);
        Assert.Empty(rosterOnly.Missing);

        var (c2, h2) = Make();
        h2.On("GET", "/awareness/topology", TopologyJson);
        var pictureOnly = await TeamworkModel.LoadAsync(c2);
        Assert.Equal(TeamworkState.Ready, pictureOnly.State);
        Assert.Equal(5, pictureOnly.Helpers.Count);
        Assert.Equal(2, pictureOnly.Links.Count);
        Assert.Empty(pictureOnly.Helper("agent://demo/coder")!.Offers);
        Assert.Equal("", pictureOnly.Helper("agent://demo/coder")!.Owner);
    }

    [Fact]
    public async Task Load_BothAnswers_GivesTheWholePage()
    {
        var (c, h) = Make();
        h.On("GET", "/awareness/peers", PeersJson);
        h.On("GET", "/awareness/topology", TopologyJson);
        var model = await TeamworkModel.LoadAsync(c);
        Assert.Equal(TeamworkState.Ready, model.State);
        Assert.Equal(Sample().Fingerprint, model.Fingerprint);
    }

    // ---- parsing -------------------------------------------------------------------

    [Fact]
    public void Parsing_MissingNullAndUnknownFieldsDoNotBreak()
    {
        var peers = MeshJson.Deserialize<AwarenessPeers>("""
        { "future_field": { "x": [1, 2] },
          "peers": [
            { "id": "agent://demo/a" },
            { "name": "no id at all" },
            null,
            { "id": "agent://demo/b", "name": null, "offers": null, "needs": null, "goals": [ {}, null, { "text": "Keep going", "weird": 1 } ],
              "presence": "dancing", "awareness": null, "met": null, "brand_new": true },
            { "id": "agent://demo/a", "name": "twice" } ] }
        """);
        var topology = MeshJson.Deserialize<AwarenessTopology>("""
        { "nodes": [ { "id": "agent://demo/c", "degree": null }, {} ],
          "edges": [ { "a": "agent://demo/a" }, { "a": "agent://demo/a", "b": "agent://demo/b" }, null,
                     { "a": "agent://demo/a", "b": "agent://demo/a", "weight": 1 } ],
          "clusters": [ { "members": null }, { "id": 7, "members": ["agent://demo/a", "agent://demo/nobody"] }, null ],
          "bridges": [ null, "agent://demo/zzz" ],
          "gaps": [ {}, null, { "kind": "isolated" }, { "kind": "unserved-need" }, { "kind": "unserved-task", "subject": "  " } ] }
        """);
        var model = TeamworkModel.Build(peers, topology);

        Assert.Equal(TeamworkState.Ready, model.State);
        Assert.Equal(new[] { "A", "B", "C" }, model.Helpers.Select(h => h.Name));
        var b = model.Helper("AGENT://demo/B")!;
        Assert.Null(b.Presence);
        Assert.Equal("Not seen yet", b.PresenceLabel);
        Assert.Empty(b.Offers);
        Assert.Equal("Keep going", Assert.Single(b.Goals).Text);
        var link = Assert.Single(model.Links);
        Assert.Equal(0, link.Weight);
        Assert.Equal("A and B are loosely linked.", link.Sentence);
        Assert.Empty(link.Why);
        Assert.Empty(model.Groups); // a group of one helper we know is not a group
        Assert.Empty(model.Missing);
        Assert.All(model.Helpers, h => Assert.False(h.HoldsGroupTogether));

        // Empty answers: the hub is there, nobody else is.
        Assert.Equal(TeamworkState.NoHelpers, TeamworkModel.Build(MeshJson.Deserialize<AwarenessPeers>("{}"), null).State);
        Assert.Equal(TeamworkState.NoHelpers, TeamworkModel.Build(null, MeshJson.Deserialize<AwarenessTopology>("""{"nodes":[],"gaps":[{"kind":"unserved-task","subject":"x"}]}""")).State);
        Assert.Equal(TeamworkState.NoHelpers, TeamworkModel.Build(new AwarenessPeers(), new AwarenessTopology()).State);
        Assert.Equal(TeamworkState.Unavailable, TeamworkModel.Build(null, null).State);
    }

    [Fact]
    public void TextFromTheHub_IsCleanedAndCapped()
    {
        var peers = new AwarenessPeers
        {
            Peers =
            [
                new AwarenessPeer
                {
                    Id = "agent://demo/odd",
                    Name = "odd\u001b[31m\nname‮",
                    Note = "line one\r\nline two\t<a href=\"x\">click</a> " + new string('n', 500),
                    Offers = ["  spaced   out  ", "", "\u0007", new string('o', 200), "Spaced Out"],
                    Goals = [new AwarenessGoal { Text = "[link](http://x)\nsecond line", Priority = "HIGH", Status = "Done" }],
                },
            ],
        };
        var h = Assert.Single(TeamworkModel.Build(peers, null).Helpers);
        Assert.Equal("Odd name", h.Name);
        Assert.DoesNotContain('\n', h.Note!);
        Assert.DoesNotContain('\t', h.Note!);
        Assert.True(h.Note!.Length <= 241);
        Assert.StartsWith("line one line two <a href=\"x\">click</a>", h.Note); // kept as plain characters
        Assert.Equal(2, h.Offers.Count); // empty ones and the same one twice are dropped
        Assert.Equal("spaced out", h.Offers[0]);
        Assert.Equal(61, h.Offers[1].Length);
        var goal = Assert.Single(h.Goals);
        Assert.Equal("[link](http://x) second line", goal.Text);
        Assert.True(goal.Done);
        Assert.True(goal.Important);
    }

    // ---- words ---------------------------------------------------------------------

    [Fact]
    public void Roster_PresenceOffersNeedsGoals()
    {
        var model = Sample();
        // Who is here first (ready, working, resting), then not seen yet, then asleep.
        Assert.Equal(new[] { "Reviewer", "Coder", "Tester", "New comer", "Poet" }, model.Helpers.Select(h => h.Name));
        Assert.Equal(new[] { "Ready", "Working", "Resting", "Not seen yet", "Asleep" }, model.Helpers.Select(h => h.PresenceLabel));
        Assert.Equal(new Presence?[] { Presence.Online, Presence.Busy, Presence.Idle, null, Presence.Offline }, model.Helpers.Select(h => h.Presence));

        var coder = model.Helper("agent://demo/coder")!;
        Assert.Equal("human://demo", coder.Owner);
        Assert.Equal("Works when you ask", coder.ModeLabel);
        Assert.Equal(new[] { "rust" }, coder.Offers);
        Assert.Equal(new[] { "code review" }, coder.Needs);
        Assert.Equal(new[] { "Ship the billing API", "Set up the project" }, coder.Goals.Select(g => g.Text));
        Assert.True(coder.Goals[0].Important);
        Assert.False(coder.Goals[0].Done);
        Assert.True(coder.Goals[1].Done);
        Assert.Null(coder.Note);

        var reviewer = model.Helper("agent://demo/reviewer")!;
        Assert.Equal("Works on its own", reviewer.ModeLabel);
        Assert.Equal("Back at two", reviewer.Note);
        Assert.Equal("", model.Helper("agent://demo/newcomer")!.ModeLabel);
        Assert.Null(model.Helper("agent://demo/ghost"));
        Assert.Null(model.Helper(null));
    }

    [Fact]
    public void Lines_StrengthAndWhyInPlainWords()
    {
        var model = Sample();
        // The line to a helper nobody knows is dropped; strongest first.
        Assert.Equal(2, model.Links.Count);
        var strong = model.Links[0];
        Assert.Equal("agent://demo/coder", strong.A);
        Assert.Equal("agent://demo/reviewer", strong.B);
        Assert.Equal(0.65, strong.Weight);
        Assert.Equal("Coder and Reviewer work closely together: one can do what the other needs and they work toward the same thing.", strong.Sentence);
        Assert.Equal(new[] { "Coder needs code review", "Both work on: api, billing" }, strong.Why);

        var weak = model.Links[1];
        Assert.Equal(0.2, weak.Weight);
        Assert.Equal("Reviewer and Tester are loosely linked: they worked together lately.", weak.Sentence);
        Assert.Equal(new[] { "They worked together lately" }, weak.Why);

        Assert.Equal(2, model.LinksOf("agent://demo/reviewer").Count);
        Assert.Equal("agent://demo/reviewer", Assert.Single(model.LinksOf("AGENT://DEMO/TESTER")).Other("agent://demo/tester"));
        Assert.Empty(model.LinksOf("agent://demo/poet"));

        Assert.Equal("A and B work together: one follows what the other does.", TeamworkModel.LinkSentence("A", "B", 0.3, new[] { "FOLLOWS", "mystery" }));
        Assert.Equal("A and B work together: they belong to the same person.", TeamworkModel.LinkSentence("A", "B", 0.45, new[] { "kin" }));
        Assert.Equal(
            "A and B work closely together: one can do what the other needs, they work toward the same thing and they worked together lately.",
            TeamworkModel.LinkSentence("A", "B", 1, new[] { "collaborates", "shares-goal", "complements" }));
        Assert.Equal("A and B are loosely linked.", TeamworkModel.LinkSentence("A", "B", 0.1, null));
    }

    [Fact]
    public void Lines_TheSamePairTwice_KeepsTheStrongest_AndClampsStrength()
    {
        var topology = MeshJson.Deserialize<AwarenessTopology>("""
        { "nodes": [ { "id": "agent://d/a", "name": "a" }, { "id": "agent://d/b", "name": "b" }, { "id": "agent://d/c", "name": "c" } ],
          "edges": [ { "a": "agent://d/a", "b": "agent://d/b", "weight": 0.2, "kinds": ["kin"] },
                     { "a": "agent://d/b", "b": "agent://d/a", "weight": "0.7", "kinds": ["complements"] },
                     { "a": "agent://d/c", "b": "agent://d/a", "weight": 7 },
                     { "a": "agent://d/c", "b": "agent://d/b", "weight": -3 } ] }
        """);
        var model = TeamworkModel.Build(null, topology);
        Assert.Equal(3, model.Links.Count);
        Assert.Equal(new[] { 1.0, 0.7, 0.0 }, model.Links.Select(l => l.Weight));
        Assert.Equal("A and B work closely together: one can do what the other needs.", model.Links[1].Sentence);
        Assert.All(model.Links, l => Assert.InRange(l.Weight, 0, 1));
    }

    [Fact]
    public void Missing_PlainSentences()
    {
        var model = Sample();
        Assert.Equal(new[]
        {
            "Nobody offers translation. Poet needs it.",
            "The helpers who offer poems are asleep. Coder needs it.",
            "No helper who is here can do “Translate the manual”.",
            "New comer works alone for now.",
        }, model.Missing.Select(g => g.Sentence));
        Assert.Equal(new[] { "unserved-need", "unserved-need", "unserved-task", "isolated" }, model.Missing.Select(g => g.Kind));
        Assert.Equal(new[] { "agent://demo/poet", "agent://demo/coder", null, "agent://demo/newcomer" }, model.Missing.Select(g => g.HelperId));

        // A helper the roster does not know still gets a name; a gap said twice is said once.
        var topology = MeshJson.Deserialize<AwarenessTopology>("""
        { "nodes": [ { "id": "agent://d/a", "name": "a" } ],
          "gaps": [ { "kind": "unserved-need", "subject": "maps", "about": "agent://far/away_scout" },
                    { "kind": "UNSERVED-NEED", "subject": "maps", "about": "agent://far/away_scout", "detail": "no agent offers it" },
                    { "kind": "unserved-need", "subject": "tea", "about": "t9" },
                    { "kind": "isolated", "subject": "lone-wolf", "about": "agent://gone/wolf" } ] }
        """);
        Assert.Equal(new[]
        {
            "Nobody offers maps. Away scout needs it.",
            "Nobody offers tea.",
            "Lone wolf works alone for now.",
        }, TeamworkModel.Build(null, topology).Missing.Select(g => g.Sentence));
    }

    [Fact]
    public void Groups_SharedWordsAndWhoHoldsThemTogether()
    {
        var model = Sample();
        var group = Assert.Single(model.Groups);
        Assert.Equal(1, group.Number);
        Assert.Equal("Group 1", group.Title);
        Assert.Equal(new[] { "agent://demo/coder", "agent://demo/reviewer", "agent://demo/tester" }, group.Members);
        Assert.Equal(new[] { "Coder", "Reviewer", "Tester" }, group.MemberNames);
        Assert.Equal(new[] { "api", "billing" }, group.Words);
        Assert.Equal(new[] { "Reviewer" }, group.HeldTogetherBy);
        Assert.Equal("Reviewer holds this group together. Without Reviewer, it would split.", group.Sentence);

        Assert.True(model.Helper("agent://demo/reviewer")!.HoldsGroupTogether);
        Assert.False(model.Helper("agent://demo/coder")!.HoldsGroupTogether);
        Assert.Equal(1, model.Helper("agent://demo/tester")!.Group);
        Assert.Null(model.Helper("agent://demo/poet")!.Group);

        Assert.Equal("", TeamworkModel.HoldsSentence(Array.Empty<string>()));
        Assert.Equal("Ada, Bo and Cy hold this group together. Without one of them, it would split.", TeamworkModel.HoldsSentence(new[] { "Ada", "Bo", "Cy" }));
    }

    // ---- the picture ---------------------------------------------------------------

    private static (AwarenessPeers Peers, AwarenessTopology Topology) Crowd(int helpers, int groups, int perGroup, int seed)
    {
        var ids = Enumerable.Range(0, helpers).Select(i => $"agent://crowd/h{i:D3}").ToList();
        var clusters = Enumerable.Range(0, groups)
            .Select(g => new AwarenessCluster { Id = g + 1, Members = ids.Skip(g * perGroup).Take(perGroup).ToList(), Terms = ["t" + g] })
            .ToList();
        var edges = new List<AwarenessEdge>();
        foreach (var c in clusters)
        {
            for (var i = 1; i < c.Members!.Count; i++)
            {
                edges.Add(new AwarenessEdge { A = c.Members[i - 1], B = c.Members[i], Weight = 0.5, Kinds = ["shares-goal"] });
            }
        }
        // The same answer in another order (a fixed shuffle: tests stay repeatable).
        var rng = new Random(seed);
        List<T> Mix<T>(IEnumerable<T> items) => seed == 0 ? items.ToList() : items.OrderBy(_ => rng.Next()).ToList();
        foreach (var c in clusters)
        {
            c.Members = Mix(c.Members!);
        }
        return (
            new AwarenessPeers { Peers = Mix(ids.Select(id => new AwarenessPeer { Id = id, Name = Identity.ShortName(id), Presence = "online" })) },
            new AwarenessTopology
            {
                Nodes = Mix(ids.Select(id => new AwarenessNode { Id = id })),
                Edges = Mix(edges),
                Clusters = Mix(clusters),
            });
    }

    [Theory]
    [InlineData(1, 0, 0)]
    [InlineData(2, 0, 0)]
    [InlineData(2, 1, 2)]
    [InlineData(7, 1, 7)]
    [InlineData(9, 2, 3)]
    [InlineData(40, 5, 6)]
    [InlineData(120, 3, 30)]
    [InlineData(200, 0, 0)]
    public void Picture_SameAnswerSamePlaces_InsideThePicture(int helpers, int groups, int perGroup)
    {
        var (peers, topology) = Crowd(helpers, groups, perGroup, seed: 0);
        var first = TeamworkModel.Build(peers, topology);
        var again = TeamworkModel.Build(peers, topology);
        var (peersMixed, topologyMixed) = Crowd(helpers, groups, perGroup, seed: 42);
        var mixed = TeamworkModel.Build(peersMixed, topologyMixed);

        Assert.Equal(helpers, first.Helpers.Count);
        Assert.Equal(groups, first.Groups.Count);
        Assert.Equal(first.Fingerprint, again.Fingerprint);
        Assert.Equal(first.Fingerprint, mixed.Fingerprint);
        foreach (var h in first.Helpers)
        {
            Assert.InRange(h.X, TeamworkModel.Margin, 1 - TeamworkModel.Margin);
            Assert.InRange(h.Y, TeamworkModel.Margin, 1 - TeamworkModel.Margin);
            var twin = mixed.Helper(h.Id)!;
            Assert.Equal(h.X, twin.X);
            Assert.Equal(h.Y, twin.Y);
            Assert.Equal(h.Group, twin.Group);
        }
        foreach (var g in first.Groups)
        {
            Assert.InRange(g.X, 0, 1);
            Assert.InRange(g.Y, 0, 1);
            Assert.InRange(g.Radius, 0.01, 0.5);
        }
        // A helper without a group stands outside every group's circle.
        foreach (var h in first.Helpers.Where(h => h.Group is null))
        {
            Assert.All(first.Groups, g => Assert.True(
                Math.Sqrt((h.X - g.X) * (h.X - g.X) + (h.Y - g.Y) * (h.Y - g.Y)) > g.Radius,
                $"{h.Id} stands inside group {g.Number}"));
        }
        // Nobody stands on somebody else.
        var places = first.Helpers.Select(h => (Math.Round(h.X, 6), Math.Round(h.Y, 6))).ToList();
        Assert.Equal(places.Count, places.Distinct().Count());
    }

    [Fact]
    public void Picture_HelpersOfAGroupStandTogether()
    {
        var (peers, topology) = Crowd(helpers: 14, groups: 3, perGroup: 4, seed: 0);
        var model = TeamworkModel.Build(peers, topology);
        Assert.Equal(3, model.Groups.Count);
        static double Distance(double x1, double y1, double x2, double y2) => Math.Sqrt((x1 - x2) * (x1 - x2) + (y1 - y2) * (y1 - y2));
        foreach (var g in model.Groups)
        {
            foreach (var id in g.Members)
            {
                var h = model.Helper(id)!;
                Assert.Equal(g.Number, h.Group);
                var own = Distance(h.X, h.Y, g.X, g.Y);
                Assert.True(own <= g.Radius, $"{id} stands outside its group's circle");
                foreach (var other in model.Groups.Where(o => o.Number != g.Number))
                {
                    Assert.True(own < Distance(h.X, h.Y, other.X, other.Y), $"{id} stands closer to group {other.Number}");
                }
            }
        }
        // The two helpers without a group stand outside every circle.
        var alone = model.Helpers.Where(h => h.Group is null).ToList();
        Assert.Equal(2, alone.Count);
        Assert.All(alone, h => Assert.All(model.Groups, g => Assert.True(Distance(h.X, h.Y, g.X, g.Y) > g.Radius)));
    }

    [Fact]
    public void Picture_OneHelperStandsInTheMiddle_AndTheSampleIsStable()
    {
        var one = TeamworkModel.Build(new AwarenessPeers { Peers = [new AwarenessPeer { Id = "agent://d/solo" }] }, null);
        var solo = Assert.Single(one.Helpers);
        Assert.Equal(0.5, solo.X);
        Assert.Equal(0.5, solo.Y);

        Assert.Equal(Sample().Fingerprint, Sample().Fingerprint);
        Assert.NotEqual(Sample().Fingerprint, one.Fingerprint);
        Assert.NotEqual(TeamworkModel.Unavailable.Fingerprint, TeamworkModel.Build(new AwarenessPeers(), null).Fingerprint);
    }

    // ---- live ----------------------------------------------------------------------

    [Fact]
    public void Live_PresenceOfAHelper_IsAnEvent()
    {
        static JsonElement Json(string s) => JsonDocument.Parse(s).RootElement;

        var ev = Assert.IsType<HelperPresenceEvent>(LiveEvents.Map(new Message
        {
            Topic = "_system.presence.agent",
            From = "node://hub",
            Body = "agent://demo/coder is online",
            Payload = Json("""{"agent_id":"agent://demo/coder","status":"online"}"""),
        }));
        Assert.Equal("agent://demo/coder", ev.AgentId);
        Assert.Equal("online", ev.Status);

        var noStatus = Assert.IsType<HelperPresenceEvent>(LiveEvents.Map(new Message
        {
            Topic = "_SYSTEM.Presence.agent",
            Payload = Json("""{"agent_id":"agent://demo/coder","status":7}"""),
        }));
        Assert.Null(noStatus.Status);

        // Nothing usable, or another system topic: no event.
        Assert.Null(LiveEvents.Map(new Message { Topic = "_system.presence.agent" }));
        Assert.Null(LiveEvents.Map(new Message { Topic = "_system.presence.agent", Payload = Json("""{"status":"online"}""") }));
        Assert.Null(LiveEvents.Map(new Message { Topic = "_system.presence.agent", Payload = Json("""["agent://demo/coder"]""") }));
        Assert.Null(LiveEvents.Map(new Message { Topic = "_system.registry.agent", Payload = Json("""{"agent_id":"agent://demo/coder"}""") }));
    }
}
