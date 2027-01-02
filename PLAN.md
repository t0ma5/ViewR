# Plan: image viewer for Windows

A small, fast, dark image viewer for Windows 11 on ARM64. Opens a photo, moves through its folder, edits lightly.
Images only, no videos. It can be set as the default app for pictures.

Status (2027-01-02): all steps are built, tested on GitHub and audited. First test release: v0.1.0-test1. Next idea: printing. Tested since then: HEIC photos from an iPhone, and a folder with 20,000 photos. The features for the second test version are built, audited and tested, but not released.

## Decided by the owner

| Topic | Choice |
|---|---|
| Scope of version 1 | Viewer, folder grid and editor |
| Window | Normal dark window with our own flat top bar. The bars fade away over the photo |
| Mouse wheel | Zooms at the pointer. Arrow keys and side buttons change the photo |
| Language | Rust, with the toolchain in `D:\SOFTWARE\rust` |
| Look | `minimalist-dark-design` |
| Name | ViewR. Kept although [ViewRS](https://github.com/pandaJS404/ViewRS) exists |
| Languages | English and Spanish. The display language of Windows decides, there is no setting |
| Building | Only on GitHub, never on this PC |
| First release | Portable, ARM64. The same file can install itself |

## Own code, not a fork

Measured on this PC with `tools/measure.ps1`, a 12 megapixel JPEG, from start to photo on the screen:

| | Time | Memory | Program |
|---|---|---|---|
| ImageGlass 10.0 | 363 ms | 242 MB | 37.9 MB, with its libraries more |
| ImageGlass 10.1 | 293 ms | 191 MB | 50.7 MB, 109 MB with its libraries |
| ViewR 0.1.0 | 146 ms | 115 MB | 4.9 MB |
| ViewRS, built for ARM64 | 162 ms | 373 MB | 18.4 MB |

ViewRS is fast but large, and can't open HEIC.

[rust-image-viewer](https://github.com/cosmokud/rust-image-viewer) (MIT) is for ideas and single parts only:

- It has about 163,000 lines, much of them for video, long strips and its own file organizer.
- It is built for x64 processors only and needs GStreamer.
- It can't open HEIC, AVIF or JPEG XL.

| From | What we take |
|---|---|
| FindR (own code) | Settings page, question box, messages, font, icon and version without extra tools, setup, GitHub workflow |
| rust-image-viewer (MIT) | Ideas for zoom, loading ahead and memory limits, previews inside RAW files |
| ViewRS (MIT) | Ideas only |
| ImageGlass (GPL-3.0) | Which entries Windows needs for a picture viewer, and trying again when a file is held while saving |
| Gallery for Android | What the editor does and its words |

No code was copied from the projects of others, see `THIRD-PARTY.md`. Our own licence: AGPL-3.0, like Gallery and FindR.

## What was tested on this PC

Snapdragon X, 16 GB, 1920 x 1200 at 120 Hz, Windows 11 LTSC 2024.

| Test | Result |
|---|---|
| Native ARM64 build, no Visual Studio | Works, also with outside libraries |
| JPEG, 3840 x 2401, decoder of Windows | 38 ms |
| HEIC, same size, decoder of Windows | **Fails**, the extension is missing |
| HEIC, same size, library `heifer` | 31 to 36 ms |
| AVIF, small test picture | Windows **fails**, `heifer` 9 ms |

The HEIC file was made by `heifer` itself. Real iPhone and Samsung photos are still to be tested.

## Main decisions

| Topic | Choice | Reason |
|---|---|---|
| Drawing | Direct2D and DirectWrite | Zoom at 120 Hz and live colors in the editor need the graphics chip. GDI, as in FindR, is too slow for that. It costs memory, so step 0 measures it |
| Windows calls | Microsoft's `windows` crate | Direct2D by hand, as FindR does for simpler calls, would be long and easy to get wrong |
| JPEG, PNG, GIF, BMP, TIFF, ICO, WebP | Decoders of Windows | Nothing to ship |
| HEIC, AVIF | `heifer`, reading only | Pure Rust, MIT or Apache-2.0, needs no Microsoft extension |
| JPEG XL, camera RAW | Decoders of Windows | Both are installed here. On a PC without them, RAW shows the preview inside the file |
| Background process | None | Closed means closed: no memory used, nothing at Windows start |
| Second photo opened | Uses the open window | A setting opens a new window instead |
| Internet | None | "Check for updates" opens the release page in the browser |

Left out of version 1: video, SVG, PSD, tags, albums, cloud, reading text in pictures, printing.

## Targets

Goals, not measurements. Step 0 checks the first three.

| What | Target |
|---|---|
| Double click to photo on screen, 12 megapixel JPEG | under 200 ms |
| Next photo, already loaded | under 16 ms |
| Memory with one 12 megapixel photo | under 120 MB |
| Zoom and move | 120 pictures a second |
| Program file | under 6 MB |

How: decoding starts before the window is ready. A small version is shown first, the sharp one replaces it without a flash. The next and
previous photo are loaded ahead, within a memory limit. Very large pictures are drawn in tiles.

## What it does

**Viewer.** Fit, 100%, zoom at the pointer, move, next and previous in the order of Explorer, full screen, animated GIF and WebP, turn, rename,
recycle bin with undo, copy picture or path, show in folder, open with, details, slideshow, drag and drop, dark and light.

**Folder grid.** Thumbnails of the current folder, edge to edge with a gap of 1 pixel. They come from the thumbnail store of Windows, and we make the
missing ones. Only what is on screen is loaded. Select several to copy or delete.

**Editor.** Crop, straighten, turn, mirror, resize, brightness, contrast, warmth and saturation, with undo. "Save copy" comes first,
"Replace original" asks. HEIC, AVIF, JPEG XL and RAW are saved as a JPEG copy. Pixels are saved as sRGB. Black boxes hide faces and text, painted into the photo before everything else. Later: sharpen, filters, drawing and text.

| Key | Does |
|---|---|
| Right, Left, mouse side buttons | Next, previous photo |
| Wheel, + and - | Zoom |
| Double click, 0, 1 | Fit or 100%, fit, 100% |
| F11, Enter | Full screen |
| G | Folder grid |
| E | Edit |
| P | Pick |
| C | Compare |
| R, Shift+R | Turn right, left |
| I | Details |
| F2 | Rename |
| Delete, Ctrl+Z | Recycle bin, undo |
| Ctrl+C, Ctrl+Shift+C | Copy picture, copy path |
| Space | Slideshow |
| Esc | One step back, then close |

## Install and default app

The program is its own setup, as in FindR, but **without admin rights**: it goes to `%LOCALAPPDATA%\Programs` for this user only.
It registers its file types, a start menu entry and an entry in the list of installed apps, and it can remove all of that.

**No app can make itself the default on Windows 11.** Windows protects that choice and wants the user to make it. So the last step
of the setup, and a row in the settings, open the right page of the Windows settings. There the file types are set to our app.
Today most types on this PC belong to ImageGlass. We don't work around the protection: that is unreliable and can break the defaults.

The program is not signed, so Windows may warn when it is downloaded.

## Steps

A step is done when its check is passed.

0. **Proof.** Window, one photo, zoom with Direct2D. *Check: start time, memory and smooth zoom reach the targets. If not, the way of drawing is
   decided again before anything else is built.*
1. **Viewer.** All formats, next and previous, loading ahead, zoom, full screen, bars. *Check: a test folder with every format, broken files
   and a 200 megapixel picture, without a crash.*
2. **File actions and settings.** Turn, rename, recycle bin with undo, copy, details, slideshow, settings page.
   *Check: nothing is lost when a file is locked, read-only or changed by another app.*
3. **Setup and default app.** *Check: installed, set as default, updated and removed cleanly.* **From here it can replace ImageGlass.**
4. **Folder grid.** *Check: smooth in a folder with 20,000 photos.*
5. **Editor.** *Check: saved photos keep date, camera and color profile, and the original is never damaged when saving fails.*
6. **Release.** README with pictures, tests and builds on GitHub. ARM64 first, x64 from the second test version on.

The editor comes after the setup on purpose: the viewer is useful each day without it, and daily use shows what is wrong with the base.

## After the first test version

Done: compare two photos, pick and copy or move, black boxes, save without place and camera, slow work in the background, x64.

Skipped: **SVG.** With the library `resvg` the ARM64 program grows from 4.9 to 6.3 MB. The owner decided against it. Print waits.

Known and left as it is: closing waits for files that are still being written, also when a network drive hangs. When a photo with
black boxes is saved, its date, camera and place stay, and all known places of small pictures are cleared. An unknown place of another
program could be missed. Who wants to be sure turns on "Without place and camera", which drops everything.

## Risks

- **Direct2D and memory.** The graphics driver may take more than planned. Step 0 finds out.
- **`heifer` is young.** It sits behind one small interface, so it can be replaced. Needs real photos from phones.
- **Colors.** Photos with wide colors look wrong if their profile is ignored, so profiles are converted from step 1 on. HDR is shown as normal.
- **Installing from Claude.** What Claude installs to AppData or writes to the user's registry may only be visible to Claude's own app. So the setup
  is started by the owner or in the Terminal panel.
