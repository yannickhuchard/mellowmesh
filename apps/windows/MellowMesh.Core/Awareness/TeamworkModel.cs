using System.Globalization;
using System.Text;
using MellowMesh.Core.Api;
using MellowMesh.Core.Home;
using MellowMesh.Core.Models;

namespace MellowMesh.Core.Awareness;

/// <summary>What the Teamwork page can show.</summary>
public enum TeamworkState
{
    /// <summary>There are helpers to draw.</summary>
    Ready,
    /// <summary>The hub answered, and nobody is there yet.</summary>
    NoHelpers,
    /// <summary>The hub cannot (or may not) tell: older hub, key without the right, no answer.</summary>
    Unavailable,
}

/// <summary>One thing a helper works toward.</summary>
public sealed record TeamworkGoal(string Text, bool Done, bool Important);

/// <summary>
/// One helper: where it stands on the picture (<see cref="X"/>, <see cref="Y"/>
/// in 0..1) and what the roster says about it. <see cref="Presence"/> is null
/// when the hub has not seen it yet.
/// </summary>
public sealed record TeamworkHelper(
    string Id,
    string Name,
    string Owner,
    string ModeLabel,
    Presence? Presence,
    string PresenceLabel,
    double X,
    double Y,
    int? Group,
    bool HoldsGroupTogether,
    IReadOnlyList<string> Offers,
    IReadOnlyList<string> Needs,
    IReadOnlyList<TeamworkGoal> Goals,
    string? Note);

/// <summary>A line between two helpers: how strong (0..1) and why, in plain words.</summary>
public sealed record TeamworkLink(
    string A,
    string B,
    string NameA,
    string NameB,
    double Weight,
    string Sentence,
    IReadOnlyList<string> Why)
{
    public bool Touches(string helperId) => Identity.Same(A, helperId) || Identity.Same(B, helperId);

    /// <summary>The helper at the other end, seen from <paramref name="helperId"/>.</summary>
    public string Other(string helperId) => Identity.Same(A, helperId) ? B : A;
}

/// <summary>
/// Helpers that belong together. <see cref="X"/>, <see cref="Y"/> and
/// <see cref="Radius"/> (0..1) circle them on the picture.
/// </summary>
public sealed record TeamworkGroup(
    int Number,
    string Title,
    IReadOnlyList<string> Members,
    IReadOnlyList<string> MemberNames,
    IReadOnlyList<string> Words,
    IReadOnlyList<string> HeldTogetherBy,
    string Sentence,
    double X,
    double Y,
    double Radius);

/// <summary>Something nobody covers, as one plain sentence.</summary>
public sealed record TeamworkGap(string Kind, string Sentence, string? HelperId);

/// <summary>
/// The Teamwork page, ready to draw: helpers placed on a picture (the same
/// answer always gives the same picture), the lines between them, the groups
/// they form, who holds a group together, what is missing, and the roster.
/// Built from <c>GET /awareness/peers</c> and <c>GET /awareness/topology</c>;
/// every string is sanitized and meant to be shown as plain text only.
/// </summary>
public sealed class TeamworkModel
{
    public const int MaxHelpers = 200;
    public const int MaxLinks = 400;
    public const int MaxGaps = 30;
    /// <summary>Helpers stay inside this margin of the picture.</summary>
    public const double Margin = 0.04;

    private static readonly IReadOnlyList<TeamworkHelper> NoHelperList = Array.Empty<TeamworkHelper>();
    private Dictionary<string, TeamworkHelper>? _byId;

    private TeamworkModel()
    {
    }

    /// <summary>The hub cannot tell (older hub, key without the right, no answer).</summary>
    public static TeamworkModel Unavailable { get; } = new() { State = TeamworkState.Unavailable, Fingerprint = "unavailable" };

    public TeamworkState State { get; private init; }

    /// <summary>The roster: helpers who are here first, then by name.</summary>
    public IReadOnlyList<TeamworkHelper> Helpers { get; private init; } = NoHelperList;

    /// <summary>Strongest first.</summary>
    public IReadOnlyList<TeamworkLink> Links { get; private init; } = Array.Empty<TeamworkLink>();

    public IReadOnlyList<TeamworkGroup> Groups { get; private init; } = Array.Empty<TeamworkGroup>();

    /// <summary>"What is missing", one sentence each.</summary>
    public IReadOnlyList<TeamworkGap> Missing { get; private init; } = Array.Empty<TeamworkGap>();

    /// <summary>Equal for two models that draw the same: lets the page skip a redraw.</summary>
    public string Fingerprint { get; private init; } = "";

    public TeamworkHelper? Helper(string? id)
    {
        if (string.IsNullOrWhiteSpace(id))
        {
            return null;
        }
        _byId ??= Helpers.ToDictionary(h => h.Id, StringComparer.OrdinalIgnoreCase);
        return _byId.TryGetValue(id.Trim(), out var h) ? h : null;
    }

    /// <summary>The lines of one helper, strongest first.</summary>
    public IReadOnlyList<TeamworkLink> LinksOf(string helperId) => Links.Where(l => l.Touches(helperId)).ToList();

    // ---- loading -----------------------------------------------------------

    /// <summary>
    /// Ask the hub for both answers. Any failure (an older hub's 404, a 401
    /// or 403, no answer, an answer that makes no sense) counts as "not
    /// available": when both fail the result is <see cref="Unavailable"/>,
    /// when one fails the page shows what the other gives.
    /// </summary>
    public static async Task<TeamworkModel> LoadAsync(MeshClient client, CancellationToken ct = default)
    {
        var peers = OrNullAsync(() => client.GetAwarenessPeersAsync(ct));
        var topology = OrNullAsync(() => client.GetAwarenessTopologyAsync(ct));
        await Task.WhenAll(peers, topology).ConfigureAwait(false);
        return Build(peers.Result, topology.Result);
    }

    private static async Task<T?> OrNullAsync<T>(Func<Task<T>> call) where T : class
    {
        try
        {
            return await call().ConfigureAwait(false);
        }
        catch (MeshApiException)
        {
            return null;
        }
    }

    // ---- building ----------------------------------------------------------

    private sealed class Draft
    {
        public string Id = "";
        public string RawName = "";
        public string Name = "";
        public string Owner = "";
        public string ModeLabel = "";
        public Presence? Presence;
        public IReadOnlyList<string> Offers = Array.Empty<string>();
        public IReadOnlyList<string> Needs = Array.Empty<string>();
        public IReadOnlyList<TeamworkGoal> Goals = Array.Empty<TeamworkGoal>();
        public string? Note;
        public int? Group;
        public bool Bridge;
        public double X = 0.5;
        public double Y = 0.5;
    }

    /// <summary>Null = that call failed. Both null = <see cref="Unavailable"/>.</summary>
    public static TeamworkModel Build(AwarenessPeers? peers, AwarenessTopology? topology)
    {
        if (peers is null && topology is null)
        {
            return Unavailable;
        }

        // 1. Who is there: the roster first, then anyone only the picture knows.
        var drafts = new Dictionary<string, Draft>(StringComparer.OrdinalIgnoreCase);
        foreach (var p in peers?.Peers ?? [])
        {
            var id = CleanId(p?.Id);
            if (p is null || id is null || drafts.ContainsKey(id) || drafts.Count >= MaxHelpers)
            {
                continue;
            }
            drafts[id] = new Draft
            {
                Id = id,
                RawName = SafeText.Preview(p.Name, 60),
                Name = DisplayName(p.Name, id),
                Owner = SafeText.Preview(p.Owner, 256),
                ModeLabel = ModeLabel(p.Mode),
                Presence = PresenceRules.FromStatus(p.Presence),
                Offers = Lines(p.Offers, 12, 60),
                Needs = Lines(p.Needs, 12, 60),
                Goals = Goals(p.Goals),
                Note = NullIfEmpty(SafeText.Preview(p.Note, 240)),
            };
        }
        foreach (var n in topology?.Nodes ?? [])
        {
            var id = CleanId(n?.Id);
            if (n is null || id is null)
            {
                continue;
            }
            if (drafts.TryGetValue(id, out var known))
            {
                known.Presence ??= PresenceRules.FromStatus(n.Presence);
                continue;
            }
            if (drafts.Count >= MaxHelpers)
            {
                continue;
            }
            drafts[id] = new Draft
            {
                Id = id,
                RawName = SafeText.Preview(n.Name, 60),
                Name = DisplayName(n.Name, id),
                Presence = PresenceRules.FromStatus(n.Presence),
            };
        }
        if (drafts.Count == 0)
        {
            return new TeamworkModel { State = TeamworkState.NoHelpers, Fingerprint = "nobody" };
        }

        // 2. Groups: the hub's, kept to helpers we know, at least two each.
        var memberLists = new List<List<Draft>>();
        var words = new List<IReadOnlyList<string>>();
        var taken = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        foreach (var c in topology?.Clusters ?? [])
        {
            var members = (c?.Members ?? [])
                .Select(CleanId)
                .Where(id => id is not null && drafts.ContainsKey(id) && !taken.Contains(id))
                .Select(id => drafts[id!])
                .DistinctBy(d => d.Id, StringComparer.OrdinalIgnoreCase)
                .OrderBy(d => d.Id, StringComparer.OrdinalIgnoreCase)
                .ToList();
            if (members.Count < 2)
            {
                continue;
            }
            foreach (var m in members)
            {
                taken.Add(m.Id);
            }
            memberLists.Add(members);
            words.Add(Lines(c!.Terms, 6, 40));
        }
        // Numbered by their first member, so a hub that renumbers moves nothing.
        var order = Enumerable.Range(0, memberLists.Count)
            .OrderBy(i => memberLists[i][0].Id, StringComparer.OrdinalIgnoreCase)
            .ToList();
        memberLists = order.Select(i => memberLists[i]).ToList();
        words = order.Select(i => words[i]).ToList();
        for (var g = 0; g < memberLists.Count; g++)
        {
            foreach (var m in memberLists[g])
            {
                m.Group = g + 1;
            }
        }
        foreach (var b in topology?.Bridges ?? [])
        {
            var id = CleanId(b);
            if (id is not null && drafts.TryGetValue(id, out var d))
            {
                d.Bridge = true;
            }
        }

        // 3. Where everybody stands.
        var circles = Place(drafts.Values, memberLists);

        // 4. Lines.
        var links = new Dictionary<string, TeamworkLink>(StringComparer.OrdinalIgnoreCase);
        foreach (var e in topology?.Edges ?? [])
        {
            var a = CleanId(e?.A);
            var b = CleanId(e?.B);
            if (e is null || a is null || b is null || Identity.Same(a, b)
                || !drafts.TryGetValue(a, out var da) || !drafts.TryGetValue(b, out var db))
            {
                continue;
            }
            if (string.Compare(da.Id, db.Id, StringComparison.OrdinalIgnoreCase) > 0)
            {
                (da, db) = (db, da);
            }
            var weight = e.Weight is { } w && !double.IsNaN(w) ? Math.Clamp(w, 0, 1) : 0;
            var key = da.Id + "\n" + db.Id;
            if (links.TryGetValue(key, out var seen) && seen.Weight >= weight)
            {
                continue;
            }
            var why = (e.Why ?? [])
                .Select(line => PlainReason(line, da, db))
                .Where(line => line.Length > 0)
                .Distinct(StringComparer.Ordinal)
                .Take(6)
                .ToList();
            links[key] = new TeamworkLink(da.Id, db.Id, da.Name, db.Name, weight, LinkSentence(da.Name, db.Name, weight, e.Kinds), why);
        }
        var linkList = links.Values
            .OrderByDescending(l => l.Weight)
            .ThenBy(l => l.A, StringComparer.OrdinalIgnoreCase)
            .ThenBy(l => l.B, StringComparer.OrdinalIgnoreCase)
            .Take(MaxLinks)
            .ToList();

        // 5. Groups, in words.
        var groups = new List<TeamworkGroup>();
        for (var g = 0; g < memberLists.Count; g++)
        {
            var members = memberLists[g];
            var holders = members.Where(m => m.Bridge).Select(m => m.Name).ToList();
            var (cx, cy, radius) = circles[g];
            groups.Add(new TeamworkGroup(
                g + 1,
                "Group " + (g + 1).ToString(CultureInfo.InvariantCulture),
                members.Select(m => m.Id).ToList(),
                members.Select(m => m.Name).ToList(),
                words[g],
                holders,
                HoldsSentence(holders),
                cx, cy, radius));
        }

        // 6. What is missing.
        var gaps = new List<TeamworkGap>();
        var said = new HashSet<string>(StringComparer.Ordinal);
        foreach (var gap in topology?.Gaps ?? [])
        {
            if (gap is null || gaps.Count >= MaxGaps)
            {
                continue;
            }
            var about = CleanId(gap.About);
            var helper = about is not null && drafts.TryGetValue(about, out var d) ? d : null;
            var sentence = GapSentence(gap, helper, about);
            if (sentence is not null && said.Add(sentence))
            {
                gaps.Add(new TeamworkGap((gap.Kind ?? "").Trim().ToLowerInvariant(), sentence, helper?.Id));
            }
        }

        // 7. The roster: who is here first, then by name.
        var helpers = drafts.Values
            .OrderBy(d => PresenceRank(d.Presence))
            .ThenBy(d => d.Name, StringComparer.OrdinalIgnoreCase)
            .ThenBy(d => d.Id, StringComparer.OrdinalIgnoreCase)
            .Select(d => new TeamworkHelper(
                d.Id, d.Name, d.Owner, d.ModeLabel, d.Presence, DescribePresence(d.Presence),
                d.X, d.Y, d.Group, d.Bridge, d.Offers, d.Needs, d.Goals, d.Note))
            .ToList();

        return new TeamworkModel
        {
            State = TeamworkState.Ready,
            Helpers = helpers,
            Links = linkList,
            Groups = groups,
            Missing = gaps,
            Fingerprint = Print(helpers, linkList, groups, gaps),
        };
    }

    // ---- the picture ---------------------------------------------------------

    /// <summary>
    /// Groups stand around a circle and their members around each group's
    /// centre; a helper without a group takes one place on the circle. No
    /// randomness and no dependence on the order of the answer: helpers are
    /// taken by id. Returns each group's circle (x, y, radius).
    /// </summary>
    private static List<(double X, double Y, double Radius)> Place(IEnumerable<Draft> all, List<List<Draft>> groups)
    {
        var units = groups.Select((members, index) => (Members: members, Group: index)).ToList();
        units.AddRange(all.Where(d => d.Group is null).Select(d => (Members: new List<Draft> { d }, Group: -1)));
        units = units.OrderBy(u => u.Members[0].Id, StringComparer.OrdinalIgnoreCase).ToList();
        var circles = groups.Select(_ => (X: 0.5, Y: 0.5, Radius: 0.0)).ToList();

        if (units.Count == 1)
        {
            var only = units[0];
            var n = only.Members.Count;
            var r = n == 1 ? 0 : 0.2 + Math.Min(0.14, 0.02 * n);
            Ring(only.Members, 0.5, 0.5, r, -Math.PI / 2);
            if (only.Group >= 0)
            {
                circles[only.Group] = (0.5, 0.5, Math.Min(0.46, r + 0.07));
            }
            return circles;
        }

        const double ringRadius = 0.30;
        const double maxGroupRadius = 0.16;
        static double WeightOf(int members) => members == 1 ? 1.0 : 1.0 + 0.75 * members;
        var total = units.Sum(u => WeightOf(u.Members.Count));
        var cursor = 0.0;
        foreach (var unit in units)
        {
            var weight = WeightOf(unit.Members.Count);
            var angle = -Math.PI / 2 + 2 * Math.PI * (cursor + weight / 2) / total;
            cursor += weight;
            var cx = 0.5 + ringRadius * Math.Cos(angle);
            var cy = 0.5 + ringRadius * Math.Sin(angle);
            // Room on the circle for this unit: half of its share of the ring.
            var half = Math.Min(Math.PI / 2, Math.PI * weight / total);
            var r = unit.Members.Count == 1 ? 0 : Math.Min(maxGroupRadius, 0.62 * ringRadius * Math.Sin(half));
            Ring(unit.Members, cx, cy, r, angle);
            if (unit.Group >= 0)
            {
                // A little air around the members, less when the ring is crowded,
                // so a neighbour without a group stays outside the circle.
                circles[unit.Group] = (cx, cy, r + Math.Min(0.03, 0.35 * r));
            }
        }
        return circles;
    }

    private static void Ring(List<Draft> members, double cx, double cy, double radius, double startAngle)
    {
        var n = members.Count;
        for (var k = 0; k < n; k++)
        {
            // A crowded ring alternates between two radii so neighbours do not overlap.
            var r = n > 10 && k % 2 == 1 ? radius * 0.6 : radius;
            var a = startAngle + 2 * Math.PI * k / n;
            members[k].X = Math.Clamp(cx + r * Math.Cos(a), Margin, 1 - Margin);
            members[k].Y = Math.Clamp(cy + r * Math.Sin(a), Margin, 1 - Margin);
        }
    }

    // ---- words -----------------------------------------------------------------

    /// <summary>"Coder and Reviewer work closely together: one can do what the other needs."</summary>
    internal static string LinkSentence(string nameA, string nameB, double weight, IEnumerable<string>? kinds)
    {
        var lead = weight >= 0.6 ? "work closely together" : weight >= 0.3 ? "work together" : "are loosely linked";
        var set = new HashSet<string>((kinds ?? []).Where(k => k is not null).Select(k => k.Trim().ToLowerInvariant()), StringComparer.Ordinal);
        var reasons = new List<string>();
        if (set.Contains("complements"))
        {
            reasons.Add("one can do what the other needs");
        }
        if (set.Contains("shares-goal"))
        {
            reasons.Add("they work toward the same thing");
        }
        if (set.Contains("collaborates"))
        {
            reasons.Add("they worked together lately");
        }
        if (set.Contains("follows"))
        {
            reasons.Add("one follows what the other does");
        }
        if (set.Contains("kin"))
        {
            reasons.Add("they belong to the same person");
        }
        return reasons.Count == 0
            ? $"{nameA} and {nameB} {lead}."
            : $"{nameA} and {nameB} {lead}: {JoinAnd(reasons)}.";
    }

    /// <summary>One of the hub's reasons, in the app's words where the shape is known; otherwise as written.</summary>
    private static string PlainReason(string? line, Draft a, Draft b)
    {
        var text = SafeText.Preview(line, 160);
        if (text.Length == 0)
        {
            return "";
        }
        const string terms = "goal terms:";
        if (text.StartsWith(terms, StringComparison.OrdinalIgnoreCase))
        {
            var rest = text[terms.Length..].Trim();
            return rest.Length == 0 ? "" : "Both work on: " + rest;
        }
        if (text.Equals("worked together lately", StringComparison.OrdinalIgnoreCase))
        {
            return "They worked together lately";
        }
        foreach (var d in new[] { a, b })
        {
            if (d.RawName.Length > 0 && text.StartsWith(d.RawName + " needs ", StringComparison.Ordinal))
            {
                return d.Name + text[d.RawName.Length..];
            }
        }
        return text;
    }

    internal static string HoldsSentence(IReadOnlyList<string> holders) => holders.Count switch
    {
        0 => "",
        1 => $"{holders[0]} holds this group together. Without {holders[0]}, it would split.",
        _ => $"{JoinAnd(holders)} hold this group together. Without one of them, it would split.",
    };

    private static string? GapSentence(AwarenessGap gap, Draft? helper, string? about)
    {
        var subject = SafeText.Preview(gap.Subject, 120);
        switch ((gap.Kind ?? "").Trim().ToLowerInvariant())
        {
            case "unserved-need":
            {
                if (subject.Length == 0)
                {
                    return null;
                }
                var who = helper?.Name ?? (Identity.IsHelper(about) ? Identity.Pretty(Identity.ShortName(about)) : "");
                var asleep = (gap.Detail ?? "").Contains("offline", StringComparison.OrdinalIgnoreCase);
                var first = asleep
                    ? $"The helpers who offer {subject} are asleep."
                    : $"Nobody offers {subject}.";
                return who.Length == 0 ? first : $"{first} {who} needs it.";
            }
            case "unserved-task":
                return subject.Length == 0 ? null : $"No helper who is here can do “{subject}”.";
            case "isolated":
            {
                var who = helper?.Name ?? Identity.Pretty(subject);
                return who.Length == 0 ? null : $"{who} works alone for now.";
            }
            default:
                // A kind this app has no plain words for yet: say nothing rather than jargon.
                return null;
        }
    }

    /// <summary>"a", "a and b", "a, b and c".</summary>
    internal static string JoinAnd(IReadOnlyList<string> items) => items.Count switch
    {
        0 => "",
        1 => items[0],
        _ => string.Join(", ", items.Take(items.Count - 1)) + " and " + items[^1],
    };

    public static string DescribePresence(Presence? presence) =>
        presence is { } p ? PresenceRules.Describe(p) : "Not seen yet";

    private static int PresenceRank(Presence? p) => p switch
    {
        Presence.Online => 0,
        Presence.Busy => 1,
        Presence.Idle => 2,
        null => 3,
        _ => 4,
    };

    private static string ModeLabel(string? mode) => (mode ?? "").Trim().ToLowerInvariant() switch
    {
        "autonomous" => "Works on its own",
        "human-piloted" => "Works when you ask",
        "" => "",
        _ => SafeText.Preview(mode, 40),
    };

    private static string DisplayName(string? name, string id)
    {
        var given = Identity.Pretty(SafeText.Preview(name, 60));
        return given.Length > 0 ? given : Identity.Pretty(SafeText.Preview(Identity.ShortName(id), 60));
    }

    private static string? CleanId(string? id)
    {
        var t = SafeText.SanitizeLine(id);
        return t.Length is 0 or > 256 ? null : t;
    }

    private static string? NullIfEmpty(string s) => s.Length == 0 ? null : s;

    private static IReadOnlyList<string> Lines(IEnumerable<string>? items, int max, int maxChars) =>
        (items ?? [])
            .Select(i => SafeText.Preview(i, maxChars))
            .Where(i => i.Length > 0)
            .Distinct(StringComparer.OrdinalIgnoreCase)
            .Take(max)
            .ToList();

    private static IReadOnlyList<TeamworkGoal> Goals(IEnumerable<AwarenessGoal>? goals) =>
        (goals ?? [])
            .Where(g => g is not null)
            .Select(g => new TeamworkGoal(
                SafeText.Preview(g.Text, 160),
                (g.Status ?? "").Trim().ToLowerInvariant() is "done" or "completed" or "achieved" or "closed",
                (g.Priority ?? "").Trim().ToLowerInvariant() is "high" or "urgent" or "critical"))
            .Where(g => g.Text.Length > 0)
            .Take(8)
            .ToList();

    private static string Print(
        IReadOnlyList<TeamworkHelper> helpers,
        IReadOnlyList<TeamworkLink> links,
        IReadOnlyList<TeamworkGroup> groups,
        IReadOnlyList<TeamworkGap> gaps)
    {
        static string N(double v) => v.ToString("F4", CultureInfo.InvariantCulture);
        var sb = new StringBuilder();
        foreach (var h in helpers)
        {
            sb.Append(h.Id).Append('|').Append(h.Name).Append('|').Append(h.Owner).Append('|').Append(h.ModeLabel)
                .Append('|').Append(h.PresenceLabel).Append('|').Append(N(h.X)).Append('|').Append(N(h.Y))
                .Append('|').Append(h.Group).Append('|').Append(h.HoldsGroupTogether)
                .Append('|').AppendJoin(',', h.Offers).Append('|').AppendJoin(',', h.Needs)
                .Append('|').AppendJoin(',', h.Goals.Select(g => g.Text + (g.Done ? "+" : "-") + (g.Important ? "!" : "")))
                .Append('|').Append(h.Note).Append('\n');
        }
        foreach (var l in links)
        {
            sb.Append(l.A).Append('~').Append(l.B).Append('|').Append(N(l.Weight)).Append('|').Append(l.Sentence)
                .Append('|').AppendJoin(';', l.Why).Append('\n');
        }
        foreach (var g in groups)
        {
            sb.Append(g.Number).Append('|').AppendJoin(',', g.Members).Append('|').AppendJoin(',', g.Words)
                .Append('|').Append(g.Sentence).Append('|').Append(N(g.X)).Append('|').Append(N(g.Y)).Append('|').Append(N(g.Radius)).Append('\n');
        }
        foreach (var gap in gaps)
        {
            sb.Append(gap.Sentence).Append('\n');
        }
        return sb.ToString();
    }
}
