using Microsoft.UI.Xaml.Controls;

namespace StudyPal;

static class Menus
{
    public static MenuFlyoutItem Item(string text, string glyph, Action run, string shortcut = "", bool enabled = true)
    {
        var item = new MenuFlyoutItem { Text = text, Icon = new FontIcon { Glyph = glyph }, KeyboardAcceleratorTextOverride = shortcut, IsEnabled = enabled };
        item.Click += (_, _) => run();
        return item;
    }
}
