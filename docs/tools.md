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
| Too quiet or too loud | [Normalize Loudness](#normalize-loudness) |
| I need another soundtrack | [Replace Audio](#replace-audio) |
| I only need the sound | [Extract Audio](#extract-audio) |
| I want a GIF | [Export as GIF/WebP](#export-as-gifwebp) |
| Wrong file type, or several files | [Remux & Merge](#remux--merge) |
| The file is too big | [Compress Video](#compress-video) |
| Add subtitles or chapters | [Combine Tracks](#combine-tracks) |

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
> These tools replace your current clips. Press <kbd>Ctrl</kbd> + <kbd>Z</kbd> to get them back.

### Remove Silence

Finds the quiet parts and makes clips of everything else.

| Setting | What it means |
| :--- | :--- |
| **Silent below** | Anything quieter than this counts as silence |
| **Shortest pause** | Shorter pauses stay in the video |
| **Extra time** | Keeps a little extra around each clip, so no word is cut off |

You can move the sliders after the scan, and the list changes right away. Not finding enough? Move **Silent below** to the right, or choose a shorter pause.

### Scene Detection

Finds the moments where the picture changes completely, and makes a clip of each scene. After the scan, move the **Sensitivity** slider: a lower number finds more scenes, a higher number fewer. The list changes right away.

### Detect Black & Freeze Frames

Finds black gaps and moments where the picture stands still. Untick the ones that are fine, then choose what to make clips of:

- **Everything else** leaves those parts out.
- **Only these parts** does the opposite.

Parts are missed because the video has noise? Set **Tolerance** to **High**.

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

Turns the video in steps of 90°, or mirrors it. To only turn it, click the rotate button under the video. A right-click turns it the other way.

If you also crop, the crop box stays on the same part of the picture.

> [!NOTE]
> Crop, color and flip need [Full re-encode](export-modes.md#full-re-encode). Turning an MP4 or MOV doesn't.

## Sound

### Fix Audio / Video Sync

Play the video and change the number until the sound matches the picture. The video keeps playing, and you hear each change after about a second.

- The sound comes **before** the picture: go up, for example 0.3.
- The sound comes **after** the picture: go down, for example -0.3.

**Save Video** saves a corrected copy. The picture is not re-encoded.

### Repair Stereo Channel

For recordings where you hear sound in one ear only. HybridCut checks both sides, then you choose to copy one side to the other or to blend them.

### Normalize Loudness

Makes a quiet or loud video as loud as others. HybridCut measures it first, then saves a copy and shows the loudness before and after. The picture is not re-encoded.

| Target | For |
| :--- | :--- |
| **−14 LUFS** | Online videos |
| **−16 LUFS** | Speech |
| **−23 / −24 LUFS** | TV in Europe / the US |

Voices too quiet, but music and effects too loud? Set **Quiet and loud parts** to **Even out**.

### Replace Audio

Puts other audio into your video: a sound file, or the sound of another video. It can replace the original audio, or be a second track next to it. The picture is not re-encoded, and the file type stays the same.

Does the new audio start too early or too late? Change the **Delay**.

### Extract Audio

Saves the sound as its own file, from the entire video or the selected clip. **Original** keeps the sound exactly as it is. **MP3** plays everywhere.

## Files

### Export as GIF/WebP

Turns the selected clip into a moving picture without sound. WebP looks better and makes much smaller files. Use GIF where WebP isn't accepted. Crop, rotation, flip and color changes are included.

For the smoothest result, choose WebP and 60 frames per second. GIF stops at 50. If the video has fewer frames, **Smooth motion** draws the missing ones.

Short clips work best. If the file is too big, choose a smaller width, fewer frames per second or a lower quality.

### Remux & Merge

**One file:** changes the file type, for example MKV to MP4, without re-encoding.

**Several files:** choose what to do under **Mode**:

- **Remux each video** saves a separate copy of each one. They don't have to match.
- **Merge into one video** joins them, in the order of the list. They need the same codec, size and frame rate. If they don't match, use **File > Append Video**, which can re-encode them.

### Compress Video

Makes smaller copies of one or many videos. Click **Add Files**, choose a format, and click **Compress**. The list shows the old and the new size.

| Format | What you get |
| :--- | :--- |
| **H.264** | Best compatibility. Works on almost any device |
| **H.265** | Smaller file. Older devices may not play it |
| **AV1** | Smallest file. Only newer devices can play it |

HybridCut picks the quality from the size of the picture, and uses your graphics card if it can. The new file is an MP4 with all sound tracks. Text subtitles are kept, picture subtitles are left out.

Some videos hardly get smaller because they are already well compressed. HybridCut tells you, so you can keep the original.

### Combine Tracks

Builds one MKV file from separate parts: video, extra audio, subtitles, chapters, fonts and a cover image. Nothing is re-encoded.

1. Click **Add Files**. Each file goes into its group: video, audio, subtitles or others.
2. Untick what you don't want. You can give each track a name and a language.
3. **Default** is the track a player starts with. **Forced** subtitles are shown even when subtitles are off.
4. Click **Create MKV**.

Your language is not in the list? Choose **Add a language...** and type its name or code. HybridCut remembers it.

### Extract Tracks

The opposite: saves parts of your video as separate files. Tick what you want: video, sound, subtitles, cover, fonts or chapters. Nothing is re-encoded.

Only need the sound, or want it as MP3? Use [Extract Audio](#extract-audio).

## More

- **Show Keyframes** marks the keyframes on the timeline. Choose it again to hide them. [Why that helps](export-modes.md#why-keyframes-matter).
- **Snapshot**, the last button under the video, saves the current frame as a picture next to your video.
- **Batch Process Files** and **Batch Queue Manager** work through many videos, one after another. [Read more](batch-and-queue.md).

---

**Next:** [Batch and queue](batch-and-queue.md) · **Back to:** [Working with clips](working-with-clips.md) · [All pages](README.md)
