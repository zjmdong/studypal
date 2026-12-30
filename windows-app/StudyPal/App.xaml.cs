using Microsoft.UI.Xaml;

namespace StudyPal;

public partial class App : Application
{
    // Everything that lives as long as the app.
    public static Backend Backend { get; } = new(new NativeTransport());
    public static Store Store { get; } = new(Identity.DataFolder);
    public static Settings Settings { get; } = new(Store);
    public static Library Library { get; } = new(Backend, Store) { Prepare = RichText.Prepare };
    public static Tutor Tutor { get; } = new(Library, Backend, Settings, new WaveSpeaker()) { Space = { Ask = Dialogs.Clean } };
    public static MainWindow Window { get; private set; } = null!;

    public App()
    {
        UnhandledException += (_, e) => Console.Error.WriteLine(e.Message + "\n" + e.Exception);
        // The words of the system's own controls, such as the menu of a text box.
        Microsoft.Windows.Globalization.ApplicationLanguages.PrimaryLanguageOverride = Settings.Language == "en" ? "en-US" : "zh-CN";
        InitializeComponent();
    }

    protected override void OnLaunched(LaunchActivatedEventArgs args)
    {
        Palette.Register(Resources);
        Draft.Picture = Pictures.Address;
        Window = new MainWindow();
        Window.Activate();
        Backend.Start(Identity.Id, Identity.Version);
        Library.Load();
        Settings.Load(Backend);
        Tutor.Opened();
        _ = Tutor.Space.Load();
#if TOUR
        Tour.RunIfAsked();
#endif
    }
}
