using System.Security;
using Microsoft.Win32;

namespace StudyPal;

/// The privacy settings of Windows for the camera and the microphone. A desktop app is not asked and
/// not told: the device just does not open.
public static class Privacy
{
    private const string Consent = @"SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\";

    /// Switched off for this computer, for this person, or for all desktop apps.
    public static bool Denies(Device device)
    {
        if (!OperatingSystem.IsWindows()) return false;
        var name = device == Device.Camera ? "webcam" : "microphone";
        try
        {
            foreach (var (hive, path) in new[] { (Registry.LocalMachine, name), (Registry.CurrentUser, name), (Registry.CurrentUser, name + @"\NonPackaged") })
            {
                using var key = hive.OpenSubKey(Consent + path);
                if (key?.GetValue("Value") is "Deny") return true;
            }
        }
        catch (Exception e) when (e is SecurityException or UnauthorizedAccessException or IOException) { /* Then nobody knows. */ }
        return false;
    }
    /// The page of the Windows settings where it can be allowed.
    public static Uri Page(Device device) => new(device == Device.Camera ? "ms-settings:privacy-webcam" : "ms-settings:privacy-microphone");
}
