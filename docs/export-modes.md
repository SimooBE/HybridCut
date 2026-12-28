# Export modes

HybridCut can export a clip in three ways. They differ in speed, in quality, and in how exact the cut is.

**On this page:** [Which one to use](#which-one-to-use) · [Keyframes](#why-keyframes-matter) · [Lossless](#lossless) · [Smart](#smart) · [Full re-encode](#full-re-encode) · [More than one clip](#more-than-one-clip) · [Common questions](#common-questions)

## Which one to use

| You want to | Use |
| :--- | :--- |
| Trim quickly, and a little extra at the start is fine | **Lossless** |
| Cut on the exact frame and keep the quality | **Smart** |
| Crop, zoom, blur, flip, add text or images, or change colors or speed | **Full re-encode** |
| Get a smaller file or a certain file size | **Full re-encode** |

![Choosing a cutting mode, with the recommended mode below](images/export-cutting-mode.png)

Not sure? Look for **Recommended** in the export window. HybridCut checks your video and your cuts, tells you why it suggests a mode, and lets you switch with one click.

## Why keyframes matter

A video doesn't store every frame as a full picture. It stores a full picture now and then, called a **keyframe**. The frames after it only store what changed.

A player can't start in the middle of those changes. It needs a keyframe first. That is why copying a video without re-encoding can only start at a keyframe, and why the modes below behave differently.

To see the keyframes of your video on the timeline, choose **Tools > Show Keyframes**.

## Lossless

Copies the video as it is. Nothing is re-encoded, so it is very fast and the quality stays the same.

**The cut:** the clip starts at the last keyframe before your In point. You may get some extra video at the start, often up to a few seconds. The part you selected is always there.

**Exact start without re-encoding:** put In on a keyframe.

## Smart

Re-encodes only the frames at the start and end of the clip, and copies everything in between. You get an exact cut, and almost all of the video keeps its original quality.

**The cut:** starts and ends on the exact frames you chose.

**Works best with:** H.264 and HEVC videos with a constant frame rate, in MP4 or MOV. If your video can't use Smart, HybridCut tells you and uses Full re-encode.

**Edge quality** sets the quality of the re-encoded frames. **Normal** is a good choice for most videos.

> [!NOTE]
> iPhone HEVC and HDR videos have not been tested in Smart mode yet. If the result doesn't play correctly, use Full re-encode.

## Full re-encode

Encodes the whole clip again. It is the slowest mode, but it gives you the most control.

**The cut:** starts and ends on the exact frames you chose.

| Option | What it does |
| :--- | :--- |
| **Video Encoder** | H.264 plays almost everywhere. H.265 makes smaller files, but takes longer and plays on fewer devices. |
| **Encoder Speed** | Slower settings make a smaller file with the same quality. |
| **Quality (CRF)** | Keeps the same quality all through the video. A lower number means better quality and a bigger file. |
| **Target Size (MB)** | Aims for the file size you enter. With separate files, that is the size of each one. |

**Some changes always need this mode:**
- Crop, flip, color grading, clip speed, zoom, blur and overlays
- Videos with a variable frame rate, such as many phone and screen recordings
- Rotated videos saved as MKV, WebM or TS

When one of these applies, HybridCut switches to Full re-encode and shows the reason.

## More than one clip

If your project has several clips, choose what to make under **Multi-Cut Output**:

| Choice | Result |
| :--- | :--- |
| **Separate files** | One file per clip, with its start and end time in the name |
| **Merge into one file** | All clips joined, in the order of the Clips list |
| **Separate files + merged file** | Both |
| **Clips to chapters (no cutting)** | The full video, with your clips as chapters |

For separate files, you can also use the clip names as file names and save them in their own folder.

## Common questions

**My clip starts too early.**
You used Lossless and In was not on a keyframe. Use Smart, or move In to a keyframe.

**Which file type do I get?**
The same as your original, unless you pick another **Output Container** in the export window.

**WebM doesn't work.**
WebM only accepts VP8, VP9 or AV1 video, with Opus or Vorbis audio. Choose MP4 or MKV instead.

**Lossless or Smart is gray.**
Something in your project needs Full re-encode, such as a crop or a flip. The export window shows what it is.

---

**Next:** [Working with clips](working-with-clips.md) · **Back to:** [Getting started](getting-started.md) · [All pages](README.md)
