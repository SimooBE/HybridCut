# Tools

HybridCut can do more than cut. This page helps you find the right tool, and tells you what each one does to your video.

<img align="right" src="images/tools-menu.png" width="215" alt="The Tools menu">

| Your problem | Use |
| :--- | :--- |
| Long silent pauses | [Remove Silence](#remove-silence) |
| I want a clip for every scene | [Scene Detection](#scene-detection) |
| Black gaps or a frozen picture | [Detect Black & Freeze Frames](#detect-black--freeze-frames) |
| The video is sideways | [Rotate & Flip](#rotate--flip) |
| Black bars, or the wrong shape | [Crop](#crop) |
| Too dark or dull | [Color](#color) |
| Sound and lips don't match | [Fix Audio / Video Sync](#fix-audio--video-sync) |
| Sound on one side only | [Repair Stereo Channel](#repair-stereo-channel) |
| Too quiet or too loud | [Normalize Audio Loudness](#normalize-audio-loudness) |
| I need another soundtrack | [Audio Track Editor](#audio-track-editor) |
| I only need the sound | [Extract Audio](#extract-audio) |
| I want a GIF | [Export as GIF/WebP](#export-as-gifwebp) |
| Wrong file type, or several files | [Remux & Merge](#remux--merge) |
| Add subtitles or chapters | [Track Multiplexer](#track-multiplexer) |

<br clear="right">

## Good to know first

Not every tool works the same way. There are three kinds:

| Kind | Tools | When you see the result |
| :--- | :--- | :--- |
| **Makes clips** | Remove Silence, Scene Detection, Detect Black & Freeze Frames | In your Clips list |
| **Changes the picture or sound** | Crop, Color, Rotate & Flip, Repair Stereo Channel | In the preview now, and in your next export |
| **Makes a new file** | All the others | As a separate file, right away |

Your original video is never changed.

## Tools that make clips

> [!NOTE]
> These tools replace your current clips. Press <kbd>Ctrl</kbd> + <kbd>Z</kbd> to get them back. To add to your clips instead, choose **Append** in Remove Silence or **Add to cuts** in Scene Detection.

### Remove Silence

Finds the quiet parts and makes clips of everything else.

| Setting | What it means |
| :--- | :--- |
| **Silence threshold** | Anything quieter than this counts as silence |
| **Minimum pause** | Shorter pauses are left alone |
| **Speech padding** | Keeps a little extra around each sentence, so words are not cut off |

Not finding enough? Raise the threshold or lower the minimum pause.

### Scene Detection

Finds the moments where the picture changes completely, and makes a clip of each scene. Start with **Balanced**. If it misses scenes, try **Sensitive**. If it finds too many, try **Strict**.

### Detect Black & Freeze Frames

Finds black gaps and moments where the picture stands still. Click a result to look at it, and untick the ones that are fine. Then choose:

- **Remove detected scenes** makes clips of everything except those parts.
- **Keep only detected scenes** does the opposite.

## Picture

### Crop

<img align="right" src="images/crop-menu.png" width="250" alt="The crop menu">

Click the crop button under the video:

- **Custom** lets you drag the area you want.
- **Remove Black Borders** finds the bars and cuts them off for you.
- **9:16, 1:1 and 4:5** are shapes for phones and social media.

<br clear="right">

### Color

Click the sliders button under the video.

<img src="images/color-panel.png" width="640" alt="The color panel">

Pick a preset, or move the sliders for light and color. The buttons at the top, from left to right:

1. **Auto** sets the brightness, contrast and white balance from the current frame.
2. **Before / After** shows the original and your version side by side.
3. **On / Off** turns your changes off without losing them.
4. **Reset** puts everything back.

### Rotate & Flip

Turns the video in steps of 90°, or mirrors it.

> [!NOTE]
> Crop, color and flip need [Full re-encode](export-modes.md#full-re-encode). Turning an MP4 or MOV doesn't.

## Sound

### Fix Audio / Video Sync

Play the video and change the offset until the sound matches the picture. You hear the change right away.

- The sound comes **too early**: move it later (+).
- The sound comes **too late**: move it earlier (−).

**Apply** saves a corrected copy next to your video. The picture is not re-encoded.

### Repair Stereo Channel

For recordings where you hear sound in one ear only. HybridCut checks both sides, then you choose to copy one side to the other or to blend them.

### Normalize Audio Loudness

Brings the sound to a standard level and saves a copy next to your video.

| Target | For |
| :--- | :--- |
| **−14 LUFS** | YouTube and other websites |
| **−16 LUFS** | Podcasts and speech |
| **−23 / −24 LUFS** | TV in Europe / the US |

### Audio Track Editor

Adds a sound file to your video. It can replace the original sound, or be a second track next to it. The picture is not re-encoded.

### Extract Audio

Saves the sound as its own file, from the entire video, the active clip or a part you choose. **Original Codec** keeps the sound exactly as it is. **MP3** plays everywhere.

## Files

### Export as GIF/WebP

Turns the active clip into a moving image. WebP looks better and makes smaller files. Use GIF where WebP isn't accepted.

Short clips work best. If the file is too big, lower the width or the frame rate.

### Remux & Merge

**One file:** changes the file type, for example MKV to MP4, without re-encoding.

**Several files:** choose what to do under **Mode**:

- **Remux each video** saves a separate copy of each one. They don't have to match.
- **Merge into one video** joins them, in the order of the list. They need the same codec, size and frame rate. If they don't match, use **File > Append Video**, which can re-encode them.

### Track Multiplexer

Builds one MKV file from separate parts: video, extra audio, subtitles, chapters, fonts and a cover image. Nothing is re-encoded.

### Extract All Tracks

The opposite: saves every track in your video as its own file.

## More

- **Quick Actions** does several things in one export. For example: leave out the silent parts, normalize the sound and rotate the video.
- **Scan Keyframes** marks the keyframes on the timeline. [Why that helps](export-modes.md#why-keyframes-matter).
- **Snapshot**, the last button under the video, saves the current frame as a picture next to your video.
- **Batch Process Files** and **Batch Queue Manager** work through many videos, one after another. [Read more](batch-and-queue.md).

---

**Next:** [Batch and queue](batch-and-queue.md) · **Back to:** [Working with clips](working-with-clips.md) · [All pages](README.md)
