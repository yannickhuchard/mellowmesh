using MellowMesh.Core;
using MellowMesh.Core.Awareness;
using MellowMesh.Core.Home;
using Microsoft.UI;
using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Shapes;
using Windows.UI;

namespace MellowMesh.App.Controls;

/// <summary>
/// How helpers work together, as a picture: every helper is a clay blob with
/// a dot for its presence, helpers of one group stand in the same circle, and
/// a line joins two helpers who can help each other (thicker = closer). Pick
/// a helper or a line to learn why. Places come from <see cref="TeamworkModel"/>;
/// names and reasons are drawn as plain text only.
/// </summary>
public sealed class TeamworkGraphView : UserControl
{
    /// <summary>Above this many helpers the picture draws plain dots (lighter, still readable).</summary>
    private const int MaxBlobs = 60;
    /// <summary>Above this many helpers only the picked helper and its neighbours carry a name.</summary>
    private const int MaxNames = 40;
    private const double PadX = 60;
    private const double PadTop = 24;
    private const double PadBottom = 40;

    private readonly Canvas _canvas = new() { Background = new SolidColorBrush(Colors.Transparent) };
    private TeamworkModel? _model;
    private string? _helperId;
    private (string A, string B)? _link;

    public TeamworkGraphView()
    {
        IsTabStop = false;
        Content = _canvas;
        SizeChanged += (_, _) => Redraw();
        // A click on the empty picture puts the selection down.
        _canvas.Tapped += (_, _) => Select(null, null);
    }

    /// <summary>A helper or a line was picked, or the selection was put down.</summary>
    public event EventHandler? SelectionChanged;

    public TeamworkHelper? SelectedHelper => _model?.Helper(_helperId);

    public TeamworkLink? SelectedLink => _link is { } pick
        ? _model?.Links.FirstOrDefault(l => Identity.Same(l.A, pick.A) && Identity.Same(l.B, pick.B))
        : null;

    /// <summary>Show a model; what was picked stays picked while it still exists.</summary>
    public void SetModel(TeamworkModel model)
    {
        _model = model;
        if (SelectedHelper is null)
        {
            _helperId = null;
        }
        if (SelectedLink is null)
        {
            _link = null;
        }
        Redraw();
        SelectionChanged?.Invoke(this, EventArgs.Empty);
    }

    public void SelectHelper(string helperId) => Select(helperId, null);

    private void Select(string? helperId, (string A, string B)? link)
    {
        if (helperId == _helperId && link == _link)
        {
            return;
        }
        _helperId = helperId;
        _link = link;
        Redraw();
        SelectionChanged?.Invoke(this, EventArgs.Empty);
    }

    public static Color PresenceColor(Presence? presence) => presence switch
    {
        Presence.Online => Ui.Green,
        Presence.Busy => Ui.Indigo,
        Presence.Idle => Ui.Sky,
        _ => Ui.Asleep,
    };

    private void Redraw()
    {
        _canvas.Children.Clear();
        var w = ActualWidth;
        var h = ActualHeight;
        var model = _model;
        if (model is null || model.Helpers.Count == 0 || w < 2 * PadX + 20 || h < PadTop + PadBottom + 20)
        {
            return;
        }
        _canvas.Width = w;
        _canvas.Height = h;
        var innerW = w - 2 * PadX;
        var innerH = h - PadTop - PadBottom;
        double X(double x) => PadX + x * innerW;
        double Y(double y) => PadTop + y * innerH;

        var count = model.Helpers.Count;
        var size = count <= 12 ? 48.0 : count <= 30 ? 40.0 : count <= MaxBlobs ? 32.0 : 16.0;
        var picked = SelectedHelper;
        var pickedLink = SelectedLink;
        var lit = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        if (picked is not null)
        {
            lit.Add(picked.Id);
            foreach (var l in model.LinksOf(picked.Id))
            {
                lit.Add(l.Other(picked.Id));
            }
        }
        else if (pickedLink is not null)
        {
            lit.Add(pickedLink.A);
            lit.Add(pickedLink.B);
        }
        var anyPick = lit.Count > 0;

        // Groups: one soft circle each, under everything.
        foreach (var g in model.Groups)
        {
            var rx = g.Radius * innerW + size * 0.5;
            var ry = g.Radius * innerH + size * 0.5 + 10;
            var circle = new Ellipse
            {
                Width = rx * 2,
                Height = ry * 2,
                Fill = Ui.Brush(Ui.Paper),
                Stroke = Ui.Brush(Ui.Hairline),
                StrokeThickness = 1,
                IsHitTestVisible = false,
            };
            _canvas.Children.Add(At(circle, X(g.X) - rx, Y(g.Y) - ry));
            var caption = Ui.Caption(g.Title);
            caption.IsHitTestVisible = false;
            caption.Width = 80;
            caption.TextAlignment = TextAlignment.Center;
            _canvas.Children.Add(At(caption, X(g.X) - 40, Math.Max(2, Y(g.Y) - ry - 18)));
        }

        // Lines: weakest first, so the strong ones stay on top.
        foreach (var l in model.Links.Reverse())
        {
            var a = model.Helper(l.A);
            var b = model.Helper(l.B);
            if (a is null || b is null)
            {
                continue;
            }
            var isPicked = pickedLink is not null && ReferenceEquals(pickedLink, l);
            var ofPicked = picked is not null && l.Touches(picked.Id);
            var thickness = 1.5 + 6.5 * l.Weight;
            var color = isPicked || ofPicked
                ? Ui.Indigo
                : anyPick ? Ui.Mix(Ui.Ink3, Colors.White, 0.75) : Ui.Mix(Ui.Ink3, Colors.White, 0.35);
            _canvas.Children.Add(new Line
            {
                X1 = X(a.X), Y1 = Y(a.Y), X2 = X(b.X), Y2 = Y(b.Y),
                Stroke = Ui.Brush(color),
                StrokeThickness = thickness,
                StrokeStartLineCap = PenLineCap.Round,
                StrokeEndLineCap = PenLineCap.Round,
                IsHitTestVisible = false,
            });
            // A wider, invisible line to click on.
            var hit = new Line
            {
                X1 = X(a.X), Y1 = Y(a.Y), X2 = X(b.X), Y2 = Y(b.Y),
                Stroke = new SolidColorBrush(Colors.Transparent),
                StrokeThickness = Math.Max(14, thickness + 8),
            };
            var pair = (l.A, l.B);
            hit.Tapped += (_, e) =>
            {
                e.Handled = true;
                Select(null, pair);
            };
            ToolTipService.SetToolTip(hit, new ToolTip { Content = PlainTip(l.Sentence) });
            AutomationProperties.SetName(hit, l.Sentence);
            _canvas.Children.Add(hit);
        }

        // Helpers, on top of the lines.
        var names = count <= MaxNames;
        foreach (var helper in model.Helpers)
        {
            var isPicked = picked is not null && Identity.Same(picked.Id, helper.Id);
            var node = Node(helper, size, isPicked);
            node.Opacity = anyPick && !lit.Contains(helper.Id) ? 0.4 : 1;
            _canvas.Children.Add(At(node, X(helper.X) - node.Width / 2, Y(helper.Y) - node.Height / 2));
            if (names || lit.Contains(helper.Id))
            {
                var label = new TextBlock
                {
                    Text = helper.Name,
                    FontSize = 12,
                    FontWeight = isPicked ? FontWeights.Bold : FontWeights.SemiBold,
                    Foreground = Ui.Brush(Ui.Ink),
                    Width = 116,
                    TextAlignment = TextAlignment.Center,
                    TextTrimming = TextTrimming.CharacterEllipsis,
                    TextWrapping = TextWrapping.NoWrap,
                    IsHitTestVisible = false,
                    Opacity = node.Opacity,
                };
                _canvas.Children.Add(At(label, X(helper.X) - 58, Y(helper.Y) + size / 2 + RingRoom));
            }
        }
    }

    /// <summary>Room around a blob for the ring of a picked helper.</summary>
    private const double RingRoom = 6;

    private FrameworkElement Node(TeamworkHelper helper, double size, bool isPicked)
    {
        var outer = size + 2 * RingRoom;
        // The whole square answers to the pointer.
        var grid = new Grid { Width = outer, Height = outer, Background = new SolidColorBrush(Colors.Transparent) };
        var presence = PresenceColor(helper.Presence);
        if (size >= 24)
        {
            grid.Children.Add(new HelperBlob
            {
                Width = size,
                Height = size,
                BlobColor = Ui.AccentColor(Identity.AccentOf(helper.Id)),
                // Still poses: nothing moves while someone reads the picture.
                Mood = helper.Presence is null or Presence.Offline ? HelperMood.Asleep : HelperMood.Idle,
                IsHitTestVisible = false,
            });
            var dot = size * 0.28;
            grid.Children.Add(new Ellipse
            {
                Width = dot,
                Height = dot,
                Margin = new Thickness(0, 0, RingRoom, RingRoom),
                Fill = Ui.Brush(presence),
                Stroke = Ui.Brush(Colors.White),
                StrokeThickness = 2,
                HorizontalAlignment = HorizontalAlignment.Right,
                VerticalAlignment = VerticalAlignment.Bottom,
                IsHitTestVisible = false,
            });
        }
        else
        {
            grid.Children.Add(new Ellipse { Width = size, Height = size, Fill = Ui.Brush(presence), Stroke = Ui.Brush(Colors.White), StrokeThickness = 2, IsHitTestVisible = false });
        }
        if (isPicked || helper.HoldsGroupTogether)
        {
            // Indigo ring = picked; ink ring = holds a group together.
            grid.Children.Add(new Ellipse
            {
                Width = outer - 2,
                Height = outer - 2,
                Stroke = Ui.Brush(isPicked ? Ui.Indigo : Ui.Ink),
                StrokeThickness = isPicked ? 3 : 1.5,
                IsHitTestVisible = false,
            });
        }

        var id = helper.Id;
        var control = new ContentControl
        {
            Content = grid,
            Width = outer,
            Height = outer,
            IsTabStop = true,
            UseSystemFocusVisuals = true,
        };
        control.Tapped += (_, e) =>
        {
            e.Handled = true;
            Select(id, null);
        };
        control.KeyDown += (_, e) =>
        {
            if (e.Key is Windows.System.VirtualKey.Enter or Windows.System.VirtualKey.Space)
            {
                e.Handled = true;
                Select(id, null);
            }
        };
        var summary = helper.HoldsGroupTogether
            ? $"{helper.Name} · {helper.PresenceLabel} · Holds a group together"
            : $"{helper.Name} · {helper.PresenceLabel}";
        ToolTipService.SetToolTip(control, new ToolTip { Content = PlainTip(summary) });
        AutomationProperties.SetName(control, summary);
        return control;
    }

    /// <summary>Tooltip text as a plain text block (never parsed as anything else).</summary>
    private static TextBlock PlainTip(string text) => new()
    {
        Text = text,
        TextWrapping = TextWrapping.Wrap,
        MaxWidth = 320,
    };

    private static T At<T>(T element, double x, double y) where T : UIElement
    {
        Canvas.SetLeft(element, x);
        Canvas.SetTop(element, y);
        return element;
    }
}
