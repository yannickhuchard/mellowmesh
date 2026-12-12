using System.Text.Json.Serialization;

namespace MellowMesh.Core.Models;

// What the hub knows about the helpers around and how they relate
// (GET /awareness/peers and GET /awareness/topology). Every field is
// optional on the wire: an older or newer hub may leave some out or add
// others, and neither must break the page. Every string in these answers
// was written by other parties: sanitize before showing, plain text only.

/// <summary>One thing a helper works toward.</summary>
public sealed class AwarenessGoal
{
    [JsonPropertyName("text")] public string? Text { get; set; }
    /// <summary><c>low</c> | <c>medium</c> | <c>high</c>…</summary>
    [JsonPropertyName("priority")] public string? Priority { get; set; }
    /// <summary><c>active</c> | <c>done</c>…</summary>
    [JsonPropertyName("status")] public string? Status { get; set; }
}

/// <summary>One helper as the hub describes it.</summary>
public sealed class AwarenessPeer
{
    [JsonPropertyName("id")] public string? Id { get; set; }
    [JsonPropertyName("name")] public string? Name { get; set; }
    [JsonPropertyName("owner")] public string? Owner { get; set; }
    [JsonPropertyName("mode")] public string? Mode { get; set; }
    /// <summary><c>online</c> | <c>busy</c> | <c>idle</c> | <c>offline</c> | <c>unknown</c>.</summary>
    [JsonPropertyName("presence")] public string? Presence { get; set; }
    [JsonPropertyName("offers")] public List<string>? Offers { get; set; }
    [JsonPropertyName("needs")] public List<string>? Needs { get; set; }
    [JsonPropertyName("goals")] public List<AwarenessGoal>? Goals { get; set; }
    [JsonPropertyName("focus")] public List<string>? Focus { get; set; }
    [JsonPropertyName("note")] public string? Note { get; set; }
    /// <summary>How relevant this helper is to the caller (0..1). Not shown.</summary>
    [JsonPropertyName("awareness")] public double? Awareness { get; set; }
    [JsonPropertyName("reasons")] public List<string>? Reasons { get; set; }
    [JsonPropertyName("met")] public bool? Met { get; set; }
}

/// <summary><c>GET /awareness/peers</c> response.</summary>
public sealed class AwarenessPeers
{
    [JsonPropertyName("protocol")] public string? Protocol { get; set; }
    [JsonPropertyName("revision")] public long? Revision { get; set; }
    [JsonPropertyName("peers")] public List<AwarenessPeer>? Peers { get; set; }
}

/// <summary>One helper on the map of ties.</summary>
public sealed class AwarenessNode
{
    [JsonPropertyName("id")] public string? Id { get; set; }
    [JsonPropertyName("name")] public string? Name { get; set; }
    [JsonPropertyName("presence")] public string? Presence { get; set; }
    /// <summary>How many things it offers (a count here, not the list).</summary>
    [JsonPropertyName("offers")] public int? Offers { get; set; }
    [JsonPropertyName("goals")] public int? Goals { get; set; }
    /// <summary>How many other helpers it is tied to.</summary>
    [JsonPropertyName("degree")] public int? Degree { get; set; }
}

/// <summary>A tie between two helpers.</summary>
public sealed class AwarenessEdge
{
    [JsonPropertyName("a")] public string? A { get; set; }
    [JsonPropertyName("b")] public string? B { get; set; }
    /// <summary>Strength, 0..1.</summary>
    [JsonPropertyName("weight")] public double? Weight { get; set; }
    /// <summary><c>complements</c> | <c>shares-goal</c> | <c>collaborates</c> | <c>follows</c> | <c>kin</c>.</summary>
    [JsonPropertyName("kinds")] public List<string>? Kinds { get; set; }
    [JsonPropertyName("why")] public List<string>? Why { get; set; }
}

/// <summary>Helpers that belong together, and the words they share.</summary>
public sealed class AwarenessCluster
{
    [JsonPropertyName("id")] public int? Id { get; set; }
    [JsonPropertyName("members")] public List<string>? Members { get; set; }
    [JsonPropertyName("terms")] public List<string>? Terms { get; set; }
}

/// <summary>Something nobody covers.</summary>
public sealed class AwarenessGap
{
    /// <summary><c>unserved-need</c> | <c>unserved-task</c> | <c>isolated</c>.</summary>
    [JsonPropertyName("kind")] public string? Kind { get; set; }
    [JsonPropertyName("subject")] public string? Subject { get; set; }
    /// <summary>The helper (or task) the gap is about.</summary>
    [JsonPropertyName("about")] public string? About { get; set; }
    [JsonPropertyName("detail")] public string? Detail { get; set; }
}

/// <summary><c>GET /awareness/topology</c> response.</summary>
public sealed class AwarenessTopology
{
    [JsonPropertyName("protocol")] public string? Protocol { get; set; }
    [JsonPropertyName("generated_at")] public DateTimeOffset? GeneratedAt { get; set; }
    [JsonPropertyName("nodes")] public List<AwarenessNode>? Nodes { get; set; }
    [JsonPropertyName("edges")] public List<AwarenessEdge>? Edges { get; set; }
    [JsonPropertyName("clusters")] public List<AwarenessCluster>? Clusters { get; set; }
    /// <summary>Helpers whose absence would split a group.</summary>
    [JsonPropertyName("bridges")] public List<string>? Bridges { get; set; }
    [JsonPropertyName("gaps")] public List<AwarenessGap>? Gaps { get; set; }
}
