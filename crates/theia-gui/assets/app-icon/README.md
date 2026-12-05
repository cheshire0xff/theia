The app's icon, Peak pixel: one pixel brighter than white, blooming into its
darker neighbors, with a thin horizontal flare. Drawn on a 256 px grid in the
UI's tones: a near-black tile and Windows' accent blue.

| File | Use |
| --- | --- |
| `theia.svg` | The master, for every size from 40 px up |
| `theia-32.svg` | 32 px, hand-tuned: the grid's seams on whole pixels |
| `theia-16.svg` | 16 px, hand-tuned: the grid left out, so the pixel stays crisp |
| `theia.ico` | Windows: 16, 20, 24, 32, 40, 48, 64 and 256 px, for the executable's resource |
| `theia-256.png` | The README and anything else that wants a bitmap |
| `theia-32.rgba`, `theia-64.rgba` | The window's icons (src/app_icon.rs): straight RGBA, 8 bits a channel |

Each size comes from the SVG drawn for it: 16 and 32 px from their own files,
the others from the master. To make the bitmaps again, with librsvg and
ImageMagick 6:

```sh
rsvg-convert theia-16.svg -o 16.png
rsvg-convert theia-32.svg -o 32.png
for s in 20 24 40 48 64 256; do rsvg-convert -w $s -h $s theia.svg -o $s.png; done
convert 16.png 20.png 24.png 32.png 40.png 48.png 64.png 256.png theia.ico
cp 256.png theia-256.png
convert 32.png -depth 8 rgba:theia-32.rgba
convert 64.png -depth 8 rgba:theia-64.rgba
```
