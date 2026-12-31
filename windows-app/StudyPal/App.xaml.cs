using Microsoft.UI.Xaml;

namespace StudyPal;

public partial class App : Application
{
    // Everything that lives as long as the app.
    public static Backend Backend { get; } = new(new NativeTransport());
    public static Store Store { get; } = new(Identity.DataFolder);
    /// Before anything reads the settings, those of the web interface are taken over.
    private static Upgrade Upgrade { get; } = new(Store, Identity.OldBrowser);
    public static Settings Settings { get; } = new(Store);
    public static Library Library { get; } = new(Backend, Store) { Prepare = RichText.Prepare };
    public static Tutor Tutor { get; } = new(Library, Backend, Settings, new WaveSpeaker()) { Space = { Ask = Dialogs.Clean } };
    public static SettingsDraft Dialog { get; } = new(Settings, Backend, Tutor.Space, new WaveSpeaker()) { Ask = Dialogs.Ask };
    public static Memories Memories { get; } = new(Library, Backend) { Ask = Dialogs.Ask };
    public static FileShelf Shelf { get; } = new(Library, Backend, Tutor.Space) { Ask = Dialogs.Ask, Show = Dialogs.Show, ShowPhotos = Dialogs.Show };
    public static Developer Developer { get; } = new(Library, Backend);
    public static Updates Updates { get; } = new(Settings, Store, Backend, Tutor.Study) { Leave = () => Window!.Quit() };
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
        if (Upgrade.Failed) Library.Say("没能读取旧版的设置，先用默认设置。旧数据还在，下次打开时会再试。");
        Library.Report(Library.Work.Add(() => Upgrade.History(Backend)));
        Library.Load();
        Settings.Load(Backend);
        Store.Failed += TellUnsaved;
        if (Store.Unsaved) TellUnsaved();
        Dialog.Unsaved += reason => Library.Say(Language.Tr("有一项设置没有保存：{reason}", ("reason", reason)));
        // A new key may bring other models.
        Dialog.Stored += (before, newKeys) =>
        {
            if (newKeys) Tutor.Models.Load();
            Tutor.Study.SettingsChanged(before, newKeys, Dialog.Page is not null);
        };
        Dialog.Closed += Tutor.Study.SettingsClosed;
        Dialog.PauseStudy = Tutor.Study.Pause;
        Tutor.Opened();
        _ = Tutor.Space.Load();
        Developer.Start();
        Updates.Changed += () => _ = Dialogs.Update();
        Updates.Start(TimeSpan.FromSeconds(10));
#if TOUR
        Tour.RunIfAsked();
#endif
    }
    private static void TellUnsaved() => Library.Say(Language.Tr("有一项设置没有保存：{reason}", ("reason", Language.Tr("无法读写设置文件，请检查磁盘空间。"))));
}
