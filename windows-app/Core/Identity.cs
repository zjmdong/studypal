using System.Reflection;

namespace StudyPal;

/// Which StudyPal this is. A development build has its own data, its own credential entries (see
/// `STUDYPAL_KEYCHAIN` in build.ps1) and never looks for updates, so it cannot touch an installed one.
public static class Identity
{
#if STUDYPAL_OFFICIAL
    public static bool Official => true;
    public const string Id = "com.studypal.tutor";
#elif STUDYPAL_TRIAL
    /// Made only to try installing and updating: its backend takes updates from a source on this computer.
    public static bool Official => false;
    public const string Id = "com.studypal.trial";
#elif TOUR && !DEBUG
    /// Compiled only for the tour, with data that is deleted afterwards.
    public static bool Official => false;
    public const string Id = "com.studypal.tour";
#else
    public static bool Official => false;
    public const string Id = "com.studypal.windows";
#endif
    public static string Version { get; } =
        typeof(Identity).Assembly.GetCustomAttribute<AssemblyInformationalVersionAttribute>()!.InformationalVersion.Split('+')[0];

    /// A test run keeps its data in this folder, away from the person's own. Release builds have no
    /// such runs, and neither has their backend.
#if DEBUG
    public static string? TestFolder { get; } = Environment.GetEnvironmentVariable("STUDYPAL_TEST_DATA_DIR") is { Length: > 0 } folder ? folder : null;
#else
    public static string? TestFolder => null;
#endif
    public static bool Throwaway => TestFolder is not null || Id == "com.studypal.tour";
    /// Where the web interface of the same app kept its settings.
    public static string OldBrowser => Path.Combine(TestFolder ?? Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), Id), "EBWebView");
    public static string DataFolder => TestFolder ?? Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), Id);
}
