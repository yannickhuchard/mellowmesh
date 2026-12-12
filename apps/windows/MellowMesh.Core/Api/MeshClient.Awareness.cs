using MellowMesh.Core.Models;

namespace MellowMesh.Core.Api;

public sealed partial class MeshClient
{
    /// <summary>
    /// <c>GET /awareness/peers</c>: the helpers around, with what each
    /// offers, needs and works toward. An older hub answers 404 and a key
    /// without the right answers 401/403; callers treat any failure as "not
    /// available on this hub", never as an error worth words.
    /// </summary>
    public Task<AwarenessPeers> GetAwarenessPeersAsync(CancellationToken ct = default) =>
        GetJsonAsync<AwarenessPeers>("/awareness/peers", ct);

    /// <summary>
    /// <c>GET /awareness/topology</c>: the ties between helpers, the groups
    /// they form, who holds a group together and what nobody covers. Fails
    /// like <see cref="GetAwarenessPeersAsync"/>.
    /// </summary>
    public Task<AwarenessTopology> GetAwarenessTopologyAsync(CancellationToken ct = default) =>
        GetJsonAsync<AwarenessTopology>("/awareness/topology", ct);
}
