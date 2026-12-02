param([string]$InPath, [string]$OutPath)
Add-Type -AssemblyName PresentationCore, WindowsBase
$code = @'
using System;
using System.IO;
using System.Windows.Media;
using System.Windows.Media.Imaging;
public static class JxrDump {
    public static string Run(string inPath, string outPath) {
        using (var fs = File.OpenRead(inPath)) {
            var dec = new WmpBitmapDecoder(fs, BitmapCreateOptions.PreservePixelFormat, BitmapCacheOption.OnLoad);
            BitmapSource f = dec.Frames[0];
            string srcFmt = f.Format.ToString();
            BitmapSource c = f.Format == PixelFormats.Rgba128Float ? f : new FormatConvertedBitmap(f, PixelFormats.Rgba128Float, null, 0);
            int w = c.PixelWidth, h = c.PixelHeight;
            var px = new float[w * h * 4];
            c.CopyPixels(px, w * 16, 0);
            using (var o = new BinaryWriter(File.Create(outPath))) {
                o.Write(w); o.Write(h);
                for (int i = 0; i < w * h; i++) {
                    o.Write(px[i*4] * 80f); o.Write(px[i*4+1] * 80f); o.Write(px[i*4+2] * 80f);
                }
            }
            return srcFmt + " " + w + "x" + h;
        }
    }
}
'@
Add-Type -TypeDefinition $code -ReferencedAssemblies PresentationCore, WindowsBase, System.Xaml
[JxrDump]::Run($InPath, $OutPath)
