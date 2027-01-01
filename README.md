# ViewR

ViewR opens pictures on Windows. Dark, flat and quiet, so that only the photo has color. Small, fast and Rust(y).

![A photo in ViewR's dark window, with the name of the file and a few buttons above it](docs/pictures/viewer.png)

## What it does

- **Opens almost everything.** JPEG, PNG, WebP, GIF, BMP, TIFF and icons. Also **HEIC and AVIF without an extension from the Microsoft Store**. JPEG XL if Windows has the decoder. Photos in camera RAW show the picture that the camera put inside.
- **One file, no installation needed.** Start it from any folder or a USB stick. If you like it, it installs itself from its settings.
- **Shows the whole folder** as tiles, and moves through it with the arrow keys.
- **Edits lightly.** Crop, straighten, turn, mirror, make smaller, change brightness, contrast, warmth and color strength. A copy comes first, and the original is only replaced when you say so.
- **Turns JPEG photos without loss.** Only a note in the file changes, not the picture.
- **Undo** for deleting and renaming.
- **Private.** Nothing is sent over the internet.
- **English and Spanish.** It follows the display language of Windows.

![The editor: a photo with a crop frame, and sliders at the right](docs/pictures/editor.png)

## Speed and size

One JPEG photo with 12 megapixels, opened on one PC (Snapdragon X, 16 GB, Windows 11):

| | Photo on screen | Memory | Size on disk |
|---|---|---|---|
| **ViewR** | **139 ms** | **114 MB** | **4.9 MB** |
| [ViewRS](https://github.com/pandaJS404/ViewRS), built for ARM64 | 162 ms | 373 MB | 18.4 MB |
| [ImageGlass](https://github.com/d2phap/ImageGlass) 10.1, ARM64 | 293 ms | 191 MB | 109 MB, download 44 MB |

The time is from starting the program until the photo can be seen, the median of five starts. ImageGlass opens over 90 formats and has printing, themes and plugins, which is a part of its size. Measured in January 2027 with [`tools/measure.ps1`](tools/measure.ps1). Other PCs and photos give other numbers.

## Get it

ViewR is made for Windows 11 on ARM64, for example PCs with a Snapdragon. Other PCs have to wait: the x64 version is built and tested with each change, but not published yet.

1. Get `ViewR-arm64.exe` from the [releases](https://github.com/t0ma5/ViewR/releases).
2. Start it. That's all. The program is not signed, so Windows may warn before it starts.

**This is a first test version.** Keep copies of photos you can't replace.

### Make it your picture viewer

1. Open the menu (three dots), then **Settings**, then **Install ViewR**. It needs no admin rights and is only for you.
2. Windows opens its page for default apps. Choose ViewR there for the file types you want.

No app can do the second step for you: Windows wants you to make this choice yourself.

To remove ViewR, use its settings or the list of installed apps in Windows. Your pictures stay.

![A folder as tiles, edge to edge](docs/pictures/grid.png)

## Keys

| Key | Does |
|---|---|
| Right, Left, side buttons of the mouse | Next, previous photo |
| Home, End | First, last photo |
| Mouse wheel, + and - | Zoom |
| Double click | Real size, and back |
| 0, 1 | Fit to window, real size |
| Arrow keys while zoomed in | Move the photo |
| F11, Enter | Full screen |
| Space | Slideshow |
| G | The folder as tiles |
| E | Edit |
| R, Shift+R | Turn right, left |
| I | Details: date, camera, exposure, place |
| F2 | Rename |
| Delete, Ctrl+Z | To the recycle bin, undo |
| Ctrl+C, Ctrl+Shift+C | Copy the picture, copy its path |
| Ctrl+O | Open a picture |
| Tab | Go through the buttons |
| Esc | One step back, then close |

In the tiles, Ctrl and Shift with a click select several. Ctrl+A selects all, Ctrl+C copies the files, and Ctrl with the mouse wheel changes the size of the tiles.

## Good to know

- Where there is no recycle bin, for example on many network drives, ViewR deletes nothing and says so.
- The portable version keeps its settings in `ViewR-settings.txt` next to the program.
- Edited photos are saved with the usual colors (sRGB), as JPEG or PNG. The date, camera and place come along, except from TIFF and RAW.
- PNG, HEIC and other kinds are turned on the screen only. To keep it, save it in the editor.
- HDR photos are shown as normal ones.
- Screen readers can't read the window yet.

## Building

With [Rust](https://rustup.rs) and the C++ build tools of Visual Studio:

```
cargo test
cargo build --release
```

GitHub does the same for each change, then uses the program, takes pictures of its pages, installs it, updates it and removes it.

## License

[AGPL-3.0](LICENSE). The work of others in it is listed in [THIRD-PARTY.md](THIRD-PARTY.md).
