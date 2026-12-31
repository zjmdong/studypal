using Microsoft.UI.Xaml.Media.Imaging;
using Windows.ApplicationModel.DataTransfer;
using Windows.Graphics.Imaging;
using Windows.Storage;
using Windows.Storage.Streams;

namespace StudyPal;

/// Pictures between files, the clipboard, the backend and the screen.
static class Pictures
{
    private const int Largest = 2000;

    /// Small pictures stay as they are. Others become at most 2000 pixels wide or high, on white.
    public static Task<string?> Address(byte[] data) => Task.Run(async () =>
    {
        try
        {
            using var stream = new MemoryStream(data);
            var decoder = await BitmapDecoder.CreateAsync(stream.AsRandomAccessStream());
            var type = decoder.DecoderInformation.CodecId switch
            {
                var id when id == BitmapDecoder.PngDecoderId => "image/png",
                var id when id == BitmapDecoder.JpegDecoderId => "image/jpeg",
                var id when id == BitmapDecoder.WebpDecoderId => "image/webp",
                _ => null,
            };
            var longest = Math.Max(decoder.PixelWidth, decoder.PixelHeight);
            if (longest <= Largest && data.Length < 1_500_000 && type is not null) return $"data:{type};base64,{Convert.ToBase64String(data)}";
            var scale = Math.Min(1.0, (double)Largest / longest);
            BitmapTransform smaller = new()
            {
                ScaledWidth = (uint)Math.Max(1, Math.Round(decoder.PixelWidth * scale)), ScaledHeight = (uint)Math.Max(1, Math.Round(decoder.PixelHeight * scale)),
                InterpolationMode = BitmapInterpolationMode.Fant,
            };
            var frame = await decoder.GetPixelDataAsync(BitmapPixelFormat.Bgra8, BitmapAlphaMode.Premultiplied, smaller, ExifOrientationMode.RespectExifOrientation, ColorManagementMode.ColorManageToSRgb);
            var pixels = frame.DetachPixelData();
            for (var i = 0; i < pixels.Length; i += 4)
            {
                var white = (byte)(255 - pixels[i + 3]);
                if (white == 0) continue;
                for (var c = 0; c < 4; c++) pixels[i + c] = (byte)Math.Min(255, pixels[i + c] + white);
            }
            // A photo that was taken upright has its sides the other way round now.
            var turned = decoder.OrientedPixelWidth != decoder.PixelWidth;
            var (width, height) = turned ? (smaller.ScaledHeight, smaller.ScaledWidth) : (smaller.ScaledWidth, smaller.ScaledHeight);
            return "data:image/jpeg;base64," + Convert.ToBase64String(await Encode(BitmapEncoder.JpegEncoderId, pixels, width, height, 0.9f));
        }
        catch (Exception) { return null; }
    });
    public static async Task<byte[]> Encode(Guid kind, byte[] pixels, uint width, uint height, float? quality = null)
    {
        using var result = new MemoryStream();
        var options = new BitmapPropertySet();
        if (quality is { } wanted) options.Add("ImageQuality", new(wanted, Windows.Foundation.PropertyType.Single));
        var encoder = await BitmapEncoder.CreateAsync(kind, result.AsRandomAccessStream(), options);
        encoder.SetPixelData(BitmapPixelFormat.Bgra8, quality is null ? BitmapAlphaMode.Premultiplied : BitmapAlphaMode.Ignore, width, height, 96, 96, pixels);
        await encoder.FlushAsync();
        return result.ToArray();
    }

    /// The mark of StudyPal.
    /// Its height for a width of one.
    public const double LoopShape = 0.84;
    public static Microsoft.UI.Xaml.Controls.Image Loop(int width) => new()
    {
        Source = new BitmapImage(new(Path.Combine(AppContext.BaseDirectory, "Assets", "ink-loop.png"))) { DecodePixelType = DecodePixelType.Logical, DecodePixelWidth = width }, Width = width, Height = width * LoopShape,
    };
    public static BitmapImage? Show(string address, int width = 0)
    {
        var comma = address.IndexOf(',');
        byte[] data;
        try { data = Convert.FromBase64String(address[(comma + 1)..]); } catch (FormatException) { return null; }
        var picture = new BitmapImage();
        if (width > 0) (picture.DecodePixelType, picture.DecodePixelWidth) = (DecodePixelType.Logical, width);
        _ = Load();
        return picture;

        async Task Load()
        {
            using var stream = new MemoryStream(data);
            try { await picture.SetSourceAsync(stream.AsRandomAccessStream()); } catch (Exception) { /* It stays empty. */ }
        }
    }

    /// Files or a picture that are on the clipboard or are being dragged. Text is left to the text field.
    public static bool Has(DataPackageView data) => data.Contains(StandardDataFormats.StorageItems) || data.Contains(StandardDataFormats.Bitmap) && !data.Contains(StandardDataFormats.Text);
    public static async Task<List<DraftSource>> Sources(DataPackageView data)
    {
        if (data.Contains(StandardDataFormats.StorageItems)) return [.. (await data.GetStorageItemsAsync()).OfType<StorageFile>().Where(file => file.Path.Length > 0).Select(file => new DraftSource(file.Path))];
        if (!data.Contains(StandardDataFormats.Bitmap)) return [];
        using var stream = await (await data.GetBitmapAsync()).OpenReadAsync();
        var decoder = await BitmapDecoder.CreateAsync(stream);
        var pixels = (await decoder.GetPixelDataAsync(BitmapPixelFormat.Bgra8, BitmapAlphaMode.Premultiplied, new(), ExifOrientationMode.IgnoreExifOrientation, ColorManagementMode.DoNotColorManage)).DetachPixelData();
        return [new(await Encode(BitmapEncoder.PngEncoderId, pixels, decoder.PixelWidth, decoder.PixelHeight), "image.png")];
    }
    public static async Task<List<DraftSource>> Pick(params string[] kinds)
    {
        var picker = new Windows.Storage.Pickers.FileOpenPicker();
        WinRT.Interop.InitializeWithWindow.Initialize(picker, Microsoft.UI.Win32Interop.GetWindowFromWindowId(App.Window.AppWindow.Id));
        foreach (var kind in kinds) picker.FileTypeFilter.Add(kind);
        return [.. (await picker.PickMultipleFilesAsync()).Select(file => new DraftSource(file.Path))];
    }
}