using MellowMesh.App.Controls;
using MellowMesh.App.Services;
using MellowMesh.Core;
using MellowMesh.Core.Api;
using MellowMesh.Core.Awareness;
using MellowMesh.Core.Home;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Navigation;
using Microsoft.UI.Xaml.Shapes;
using Windows.UI;

namespace MellowMesh.App.Views;

/// <summary>
/// Teamwork: how your helpers work together. Top to bottom: the picture
/// (helpers, the lines between them, why), what is missing, the groups and
/// who holds them together, and every helper with what it offers, needs and
/// works toward. Read-only; refreshed when the page opens, about every 30
/// seconds while it is open, and when the hub says a helper came or left.
/// Everything the hub sends here is shown as plain text.
/// </summary>
public sealed partial class TeamworkPage : Page
{
    private static readonly TimeSpan RefreshEvery = TimeSpan.FromSeconds(30);
    private static readonly TimeSpan RefreshSoon = TimeSpan.FromSeconds(1);

    private readonly AppState _state = AppState.Instance;
    private readonly StackPanel _content = new() { Spacing = 20 };
    private readonly StackPanel _why = new() { Spacing = 6 };
    private readonly TeamworkGraphView _graph = new();
    private readonly Border _picture;
    private readonly DispatcherQueueTimer _every;
    private readonly DispatcherQueueTimer _soon;
    private TeamworkModel? _model;
    private bool _open;
    private bool _loading;
    private bool _again;

    public TeamworkPage()
    {
        InitializeComponent();
        Body.Children.Add(Ui.Headline("Teamwork", 34));
        Body.Children.Add(Ui.Text("How your helpers work together. A line joins two helpers who can help each other; a thicker line means they are closer.", 16, Ui.Ink2));
        Body.Children.Add(_content);
        _content.Children.Add(Ui.Caption("Looking at your helpers…"));
        // The picture card is built once and put back on every refresh, so
        // what was picked stays picked.
        _picture = Ui.Card(Ui.Column(12,
            Legend(),
            _graph,
            new Rectangle { Height = 1, Fill = Ui.Brush(Ui.Hairline) },
            _why));
        _graph.SelectionChanged += (_, _) => RenderWhy();

        _every = DispatcherQueue.CreateTimer();
        _every.Interval = RefreshEvery;
        _every.IsRepeating = true;
        _every.Tick += async (_, _) => await LoadAsync();
        _soon = DispatcherQueue.CreateTimer();
        _soon.Interval = RefreshSoon;
        _soon.IsRepeating = false;
        _soon.Tick += async (_, _) => await LoadAsync();
    }

    protected override async void OnNavigatedTo(NavigationEventArgs e)
    {
        base.OnNavigatedTo(e);
        _open = true;
        _state.Live += OnLive;
        _state.ConnectionChanged += OnConnectionChanged;
        _every.Start();
        await LoadAsync();
    }

    protected override void OnNavigatedFrom(NavigationEventArgs e)
    {
        base.OnNavigatedFrom(e);
        _open = false;
        _state.Live -= OnLive;
        _state.ConnectionChanged -= OnConnectionChanged;
        _every.Stop();
        _soon.Stop();
    }

    /// <summary>A helper came, left or changed pace: look again in a moment (several at once count once).</summary>
    private void OnLive(object? sender, MeshEvent ev)
    {
        if (ev is HelperPresenceEvent or AgentStatusEvent { Leaf: "status" })
        {
            LoadSoon();
        }
    }

    private void OnConnectionChanged(object? sender, EventArgs e)
    {
        if (_state.LiveConnected)
        {
            LoadSoon(); // catch up after a reconnect
        }
    }

    private void LoadSoon()
    {
        _soon.Stop();
        _soon.Start();
    }

    private async Task LoadAsync()
    {
        if (_loading)
        {
            _again = true;
            return;
        }
        _loading = true;
        try
        {
            do
            {
                _again = false;
                var client = _state.Client;
                var model = TeamworkModel.Unavailable;
                if (client is not null)
                {
                    try
                    {
                        model = await TeamworkModel.LoadAsync(client);
                    }
                    catch (Exception)
                    {
                        // The connection was closed meanwhile: nothing to show from it.
                    }
                }
                if (!_open)
                {
                    return;
                }
                if (!ReferenceEquals(client, _state.Client))
                {
                    _again = true; // another hub now: ask that one
                    continue;
                }
                Show(model);
            }
            while (_again);
        }
        finally
        {
            _loading = false;
        }
    }

    private void Show(TeamworkModel model)
    {
        // The hub is out of reach for a moment: keep the last picture, quietly.
        if (model.State == TeamworkState.Unavailable && _model is { State: TeamworkState.Ready } && !_state.LiveConnected)
        {
            return;
        }
        if (_model is not null && _model.Fingerprint == model.Fingerprint)
        {
            return;
        }
        _model = model;
        Render();
    }

    // ---- drawing -----------------------------------------------------------

    private void Render()
    {
        _content.Children.Clear();
        var model = _model;
        if (model is null)
        {
            return;
        }
        switch (model.State)
        {
            case TeamworkState.Unavailable:
                _content.Children.Add(Ui.Card(Ui.Column(6,
                    Ui.Title("Not available on this hub", 18),
                    Ui.Text("Your hub cannot show how helpers work together. It may need an update, or this key may not be allowed to see it.", 15, Ui.Ink2))));
                return;
            case TeamworkState.NoHelpers:
                _content.Children.Add(Ui.Card(Ui.Column(6,
                    Ui.Title("No helpers yet", 18),
                    Ui.Text("When helpers join your network, you will see here who works with whom, and why.", 15, Ui.Ink2))));
                return;
        }

        // 1. The picture, and why.
        _graph.Height = model.Helpers.Count > 30 ? 600 : model.Helpers.Count > 6 ? 480 : 360;
        _graph.SetModel(model); // also fills "why" under the picture
        _content.Children.Add(_picture);

        // 2. What is missing.
        var missing = Ui.Column(8, Ui.Title("What is missing"));
        if (model.Missing.Count == 0)
        {
            missing.Children.Add(Ui.Text("Nothing is missing right now.", 15, Ui.Ink3));
        }
        foreach (var gap in model.Missing)
        {
            missing.Children.Add(Bullet(gap.Sentence, Ui.Amber, 15, Ui.Ink));
        }
        _content.Children.Add(Ui.Card(missing));

        // 3. Groups, and who holds them together.
        // (Titled "Who works together": "Groups" is already the place for group chats.)
        var groups = Ui.Column(12, Ui.Column(4,
            Ui.Title("Who works together"),
            Ui.Text("Helpers form a group on their own when they help each other or work toward the same thing.", 14, Ui.Ink3)));
        if (model.Groups.Count == 0)
        {
            groups.Children.Add(Ui.Text("No group has formed yet.", 15, Ui.Ink3));
        }
        foreach (var g in model.Groups)
        {
            groups.Children.Add(GroupCard(model, g));
        }
        _content.Children.Add(Ui.Card(groups));

        // 4. Every helper.
        _content.Children.Add(Ui.Title("Helpers"));
        var roster = new GridView { SelectionMode = ListViewSelectionMode.None, IsItemClickEnabled = false };
        foreach (var h in model.Helpers)
        {
            roster.Items.Add(HelperCard(h));
        }
        _content.Children.Add(roster);
    }

    private static UIElement Legend()
    {
        static UIElement Dot(Color color, string text) => Ui.Row(6,
            new Ellipse { Width = 10, Height = 10, Fill = Ui.Brush(color), VerticalAlignment = VerticalAlignment.Center },
            Ui.Text(text, 13, Ui.Ink2, wrap: false));
        var ring = Ui.Row(6,
            new Ellipse { Width = 12, Height = 12, Stroke = Ui.Brush(Ui.Ink), StrokeThickness = 1.5, VerticalAlignment = VerticalAlignment.Center },
            Ui.Text("Holds a group together", 13, Ui.Ink2, wrap: false));
        var row = Ui.Row(16,
            Dot(TeamworkGraphView.PresenceColor(Presence.Online), PresenceRules.Describe(Presence.Online)),
            Dot(TeamworkGraphView.PresenceColor(Presence.Busy), PresenceRules.Describe(Presence.Busy)),
            Dot(TeamworkGraphView.PresenceColor(Presence.Idle), PresenceRules.Describe(Presence.Idle)),
            Dot(TeamworkGraphView.PresenceColor(Presence.Offline), PresenceRules.Describe(Presence.Offline)),
            ring);
        return new ScrollViewer
        {
            Content = row,
            HorizontalScrollBarVisibility = ScrollBarVisibility.Auto,
            HorizontalScrollMode = ScrollMode.Auto,
            VerticalScrollBarVisibility = ScrollBarVisibility.Disabled,
        };
    }

    /// <summary>Under the picture: why the picked helper or line is linked.</summary>
    private void RenderWhy()
    {
        _why.Children.Clear();
        var model = _model;
        if (model is null || model.State != TeamworkState.Ready)
        {
            return;
        }
        if (_graph.SelectedLink is { } link)
        {
            _why.Children.Add(Ui.Text(link.Sentence, 15, Ui.Ink, bold: true));
            foreach (var reason in link.Why)
            {
                _why.Children.Add(Bullet(reason, Ui.Ink3, 14, Ui.Ink2));
            }
            return;
        }
        if (_graph.SelectedHelper is { } helper)
        {
            _why.Children.Add(Ui.Row(10, Blob(helper, 32), Ui.NameWithTag(helper.Id, helper.Name, 16), PresenceChip(helper)));
            if (helper.HoldsGroupTogether)
            {
                _why.Children.Add(Ui.Text($"{helper.Name} holds a group together.", 14, Ui.Ink2));
            }
            var links = model.LinksOf(helper.Id);
            if (links.Count == 0)
            {
                _why.Children.Add(Ui.Text($"{helper.Name} is not linked to another helper yet.", 14, Ui.Ink2));
            }
            foreach (var l in links.Take(8))
            {
                _why.Children.Add(Ui.Text(l.Sentence, 14, Ui.Ink));
                foreach (var reason in l.Why)
                {
                    _why.Children.Add(Bullet(reason, Ui.Ink3, 13, Ui.Ink2));
                }
            }
            if (links.Count > 8)
            {
                _why.Children.Add(Ui.Caption($"And {links.Count - 8} more."));
            }
            return;
        }
        _why.Children.Add(Ui.Text(
            model.Links.Count == 0
                ? "No lines yet: your helpers have nothing in common so far. Pick a helper to see more."
                : "Pick a helper or a line to see why they work together.",
            14, Ui.Ink3));
    }

    private FrameworkElement GroupCard(TeamworkModel model, TeamworkGroup group)
    {
        var col = new StackPanel { Spacing = 8 };
        col.Children.Add(Ui.Text(group.Title, 16, Ui.Ink, bold: true));
        if (group.Words.Count > 0)
        {
            var words = Ui.Row(6, Ui.Text("They share:", 13, Ui.Ink3, wrap: false));
            foreach (var w in group.Words)
            {
                words.Children.Add(Ui.Chip(w, Ui.Ink2, Ui.CardColor));
            }
            col.Children.Add(Scroll(words));
        }
        var members = Ui.Row(14);
        foreach (var id in group.Members)
        {
            if (model.Helper(id) is { } h)
            {
                members.Children.Add(Ui.Row(6, Blob(h, 28), Ui.Text(h.Name, 14, Ui.Ink, bold: true, wrap: false)));
            }
        }
        col.Children.Add(Scroll(members));
        if (group.Sentence.Length > 0)
        {
            col.Children.Add(Ui.Text(group.Sentence, 14, Ui.Ink2));
        }
        return Ui.Card(col, background: Ui.Paper, padding: 14);
    }

    private FrameworkElement HelperCard(TeamworkHelper h)
    {
        var col = new StackPanel { Spacing = 8, Width = 280 };
        var owner = h.Owner.Length == 0 ? "" : Identity.Same(h.Owner, _state.Me) ? "Yours" : "Run by " + _state.NameOf(h.Owner);
        var name = Ui.Column(2, Ui.NameWithTag(h.Id, h.Name, 16));
        if (owner.Length > 0)
        {
            name.Children.Add(Ui.Caption(owner));
        }
        col.Children.Add(Ui.Row(10, Blob(h, 44), name));

        var chips = Ui.Row(6, PresenceChip(h));
        if (h.ModeLabel.Length > 0)
        {
            chips.Children.Add(Ui.Chip(h.ModeLabel, Ui.Ink2, Ui.Paper));
        }
        col.Children.Add(chips);
        if (h.HoldsGroupTogether)
        {
            col.Children.Add(Ui.Row(6, Ui.Chip("Holds a group together", Ui.Ink, Ui.Paper)));
        }

        col.Children.Add(Ui.Text(h.Offers.Count > 0 ? "Offers: " + string.Join(", ", h.Offers) : "Offers nothing yet.", 13, h.Offers.Count > 0 ? Ui.Ink2 : Ui.Ink3));
        if (h.Needs.Count > 0)
        {
            col.Children.Add(Ui.Text("Needs: " + string.Join(", ", h.Needs), 13, Ui.Ink2));
        }
        if (h.Goals.Count > 0)
        {
            col.Children.Add(Ui.Text("Works toward:", 13, Ui.Ink3));
            foreach (var g in h.Goals)
            {
                col.Children.Add(g.Done
                    ? Bullet(g.Text + " (done)", Ui.Green, 13, Ui.Ink3)
                    : Bullet(g.Text, g.Important ? Ui.Indigo : Ui.Ink3, 13, Ui.Ink2));
            }
        }
        if (h.Note is { } note)
        {
            col.Children.Add(Ui.Text("Says: " + note, 13, Ui.Ink3));
        }
        var picture = new HyperlinkButton { Content = "Show on the picture", Padding = new Thickness(0) };
        var id = h.Id;
        picture.Click += (_, _) =>
        {
            _graph.SelectHelper(id);
            _graph.StartBringIntoView();
        };
        col.Children.Add(picture);

        var card = Ui.Card(col, padding: 18);
        card.Margin = new Thickness(0, 0, 12, 12);
        return card;
    }

    private static HelperBlob Blob(TeamworkHelper h, double size) => new()
    {
        Width = size,
        Height = size,
        BlobColor = Ui.AccentColor(Identity.AccentOf(h.Id)),
        Mood = h.Presence is null or Presence.Offline ? HelperMood.Asleep : HelperMood.Idle,
    };

    private static UIElement PresenceChip(TeamworkHelper h)
    {
        var here = h.Presence is Presence.Online or Presence.Busy or Presence.Idle;
        return Ui.Chip(h.PresenceLabel, here ? Ui.Green : Ui.Ink3, here ? Ui.GreenTint : Ui.Paper);
    }

    /// <summary>A small dot and a line of plain text.</summary>
    private static UIElement Bullet(string text, Color dot, double size, Color color)
    {
        var grid = new Grid { ColumnSpacing = 8 };
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        grid.Children.Add(new Ellipse { Width = 6, Height = 6, Fill = Ui.Brush(dot), VerticalAlignment = VerticalAlignment.Top, Margin = new Thickness(0, size * 0.55, 0, 0) });
        var line = Ui.Text(text, size, color);
        Grid.SetColumn(line, 1);
        grid.Children.Add(line);
        return grid;
    }

    private static ScrollViewer Scroll(UIElement content) => new()
    {
        Content = content,
        HorizontalScrollBarVisibility = ScrollBarVisibility.Auto,
        HorizontalScrollMode = ScrollMode.Auto,
        VerticalScrollBarVisibility = ScrollBarVisibility.Disabled,
    };
}
