<div align="center">

<img src="assets/icon.png" width="96" alt="HybridCut logo">

# HybridCut

**A fast, frame-accurate video cutter that keeps your quality.**

Trim, split and join videos without re-encoding them. When you need an exact cut,<br>
HybridCut re-encodes only the frames around it and copies the rest untouched.<br>
It also finds silence and scene changes, fixes audio, crops, rotates and exports in batches.

Available for Windows and Linux. A macOS version is planned.

[![Release](https://img.shields.io/github/v/release/SimooBE/HybridCut?style=flat-square&label=release&color=65a30d)](https://github.com/SimooBE/HybridCut/releases/latest)
[![Windows and Linux](https://img.shields.io/badge/platform-Windows%20%7C%20Linux-3f3f46?style=flat-square)](#install)
[![License: GPL v3](https://img.shields.io/badge/license-GPL%20v3-3f3f46?style=flat-square)](LICENSE)

[**Download**](#install) &nbsp;·&nbsp;
[Guide](docs/README.md) &nbsp;·&nbsp;
[Features](#features) &nbsp;·&nbsp;
[Export modes](#export-modes) &nbsp;·&nbsp;
[Shortcuts](#keyboard-shortcuts) &nbsp;·&nbsp;
[Report a problem](https://github.com/SimooBE/HybridCut/issues)

<br>

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/images/screenshot-light.jpg">
  <img src="docs/images/screenshot-dark.jpg" alt="HybridCut with a video open and eight clips on the timeline">
</picture>

</div>

## Why HybridCut

Cutting a video usually means a compromise. Copy it, and the clip starts at an earlier keyframe instead of where you cut. Re-encode it, and you wait longer and lose some quality.

HybridCut can do either, or combine them. **Smart** mode re-encodes only the start and end of each clip and copies everything in between, so the cut is exact and the rest of the video stays untouched.

## Export modes

| | Lossless | Smart | Full re-encode |
| :--- | :---: | :---: | :---: |
| **Speed** | Fastest | Fast | Slowest |
| **Cut starts at** | Keyframe before In | Exact frame | Exact frame |
| **Quality** | Original | Original, except at the cut edges | Re-encoded |
| **Best for** | Quick trims | Exact cuts | Any format, size limits, effects |

HybridCut checks your video and recommends a mode. You make the final choice. [Read more about the modes](docs/export-modes.md).

> [!NOTE]
> Smart mode works best with constant frame rate H.264 and HEVC videos in MP4 or MOV.

## Features

<table>
<tr>
<td width="50%" valign="top">

**Cutting**
- In and Out are the first and last frame you export
- Split, combine, reorder, loop and name clips
- Make a clip faster or slower
- Zoom in on a part of the picture
- Blur a face, a number plate or any other area
- Put text, a logo, a watermark or your webcam on the video
- Preview only the parts you are keeping
- Save clips as separate files, one merged file, or chapters

</td>
<td width="50%" valign="top">

**Finding the right parts**
- Remove silence automatically
- Detect scene changes
- Detect black gaps and frozen frames
- Show keyframes on the timeline

</td>
</tr>
<tr>
<td width="50%" valign="top">

**Picture**
- Crop, rotate and flip
- Color grading
- GIF and animated WebP export
- Snapshots of any frame

</td>
<td width="50%" valign="top">

**Sound**
- Fix audio that is out of sync
- Repair sound that plays on one side only
- Normalize loudness
- Replace, add or extract audio tracks

</td>
</tr>
<tr>
<td width="50%" valign="top">

**Bigger jobs**
- Batch process many files
- Make videos smaller
- Export queue
- Join videos without re-encoding when they match
- Export to a target file size

</td>
<td width="50%" valign="top">

**Everyday use**
- Autosaved projects that reopen where you left off
- Custom keyboard shortcuts
- Dark and light mode
- See, edit and rerun the FFmpeg commands it used

</td>
</tr>
</table>

Your videos stay on your PC. Nothing is uploaded.

## Install

### Windows

1. Download the version for your PC:

   | Your PC | Download |
   | :--- | :--- |
   | Intel or AMD (most PCs) | [HybridCut-windows-x64.zip](https://github.com/SimooBE/HybridCut/releases/latest/download/HybridCut-windows-x64.zip) |
   | ARM, such as Snapdragon laptops | [HybridCut-windows-arm64.zip](https://github.com/SimooBE/HybridCut/releases/latest/download/HybridCut-windows-arm64.zip) |

2. Extract the zip anywhere.
3. Run `hybridcut.exe`. Keep the `resources` folder next to it.

FFmpeg is included. You need 64-bit Windows 10 or 11, or Windows 11 on ARM, with the [WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/), which Windows 11 already has.

> [!TIP]
> Windows may warn about an unknown publisher, because the app is not signed. Click **More info**, then **Run anyway**.

### Linux

For 64-bit Intel and AMD PCs.

| Your system | Download |
| :--- | :--- |
| Ubuntu 22.04, Linux Mint 21, Debian 12, or newer | [HybridCut-linux-x64.deb](https://github.com/SimooBE/HybridCut/releases/latest/download/HybridCut-linux-x64.deb) |
| Other distributions | [HybridCut-linux-x64.tar.gz](https://github.com/SimooBE/HybridCut/releases/latest/download/HybridCut-linux-x64.tar.gz) |

**The .deb file:** open it with your software installer, or run this in the folder you saved it in:

```
sudo apt install ./HybridCut-linux-x64.deb
```

**The .tar.gz file:** extract it and run `hybridcut`. Install WebKitGTK 4.1, GTK 3, libxdo and the GStreamer plugins (base, good and libav) from your distribution first.

FFmpeg is included in both.

## Your first cut

1. Drop a video into the window, or press <kbd>Ctrl</kbd> + <kbd>O</kbd>.
2. Move to the first frame you want and press <kbd>I</kbd>.
3. Move to the last frame you want and press <kbd>O</kbd>.
4. Press <kbd>Ctrl</kbd> + <kbd>E</kbd>, choose a mode and export.

## Keyboard shortcuts

| Key | Action |
| :--- | :--- |
| <kbd>Space</kbd> | Play or pause |
| <kbd>I</kbd> / <kbd>O</kbd> | Set In / Out |
| <kbd>Shift</kbd> + <kbd>I</kbd> / <kbd>O</kbd> | Go to In / Out |
| <kbd>,</kbd> / <kbd>.</kbd> | One frame back / forward |
| <kbd>←</kbd> / <kbd>→</kbd> | Seek back / forward |
| <kbd>Ctrl</kbd> + <kbd>K</kbd> | Split at the playhead |
| <kbd>Ctrl</kbd> + <kbd>Z</kbd> / <kbd>Y</kbd> | Undo / redo |
| <kbd>Ctrl</kbd> + <kbd>E</kbd> | Export |

Change most of them in **Settings > Shortcuts**. [See all shortcuts](docs/keyboard-shortcuts.md).

## Known limits

- iPhone HEVC and HDR videos have not been tested in Smart mode yet. If an export doesn't play correctly, use Full re-encode.
- The ARM version is new and has not been tested on a real ARM PC yet. It has no VP9 encoder and no NVIDIA or Intel graphics card encoding.
- The Linux version is new. It has been tested on Ubuntu 24.04. It does not update itself: **Help > Check for Updates** opens the download page.
- There is no macOS version yet. It is planned.

Found a bug? In the app, choose **Report a Problem**, or [open an issue](https://github.com/SimooBE/HybridCut/issues).

<details>
<summary><b>Build from source</b></summary>

<br>

1. Install [Rust](https://rustup.rs).
2. Get an FFmpeg 8 build for Windows (64-bit, GPL, shared), for example from [FFmpeg-Builds](https://github.com/BtbN/FFmpeg-Builds/releases). Copy `ffmpeg.exe`, `ffprobe.exe` and all the `.dll` files from its `bin` folder into `resources`.
3. Run `run.bat` to start the app, or `package.bat` to make a release zip.

For the ARM version, `package.bat` also needs the ARM64 build tools of Visual Studio 2022, [LLVM](https://llvm.org), and the ARM64 build of FFmpeg in `resources-arm64`. Without them, only the x64 zip is made.

On Linux, install Rust and these packages, then run `./package-linux.sh`. It downloads FFmpeg and makes the .deb and .tar.gz files:

```
sudo apt install build-essential curl patchelf libwebkit2gtk-4.1-dev libgtk-3-dev libxdo-dev
```

Built with [Rust](https://www.rust-lang.org) and [Dioxus](https://dioxuslabs.com).

</details>

## Special thanks

HybridCut would not exist without **[FFmpeg](https://github.com/FFmpeg/FFmpeg)**. Every cut, export and scan in this app runs on their work.

Thank you to everyone who has built and maintained FFmpeg over the years, and shared it with the world for free.

## License

Copyright (C) 2026 SimooBE

HybridCut is free software under the [GNU General Public License, version 3 or later](LICENSE).

FFmpeg runs as a separate program, under its own GPL license, version 3 or later. See the [FFmpeg notice](resources/FFMPEG-NOTICE.txt).
