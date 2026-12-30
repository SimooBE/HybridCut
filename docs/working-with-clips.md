# Working with clips

A clip is a part of the video you want to keep. This page shows what you can do with your clips before you export them.

**I want to:** [Edit one clip](#edit-one-clip) · [Select several clips](#select-several-clips) · [Change the order](#change-the-order) · [Cut a long video into pieces](#cut-a-long-video-into-pieces) · [Keep what I left out](#keep-what-i-left-out) · [Repeat a clip](#repeat-a-clip) · [Make a clip faster or slower](#make-a-clip-faster-or-slower) · [Add clips from a list of times](#add-clips-from-a-list-of-times) · [Check the result](#check-the-result)

## Edit one clip

Click a clip to work on it. The playhead jumps to its first frame. Double-click a clip to play it.

<img src="images/clip-card.png" width="526" alt="A clip card with numbered controls">

| | Control | What it does |
| :---: | :--- | :--- |
| **1** | Handle | Drag onto another clip to swap the two |
| **2** | Color | Click to pick another color |
| **3** | Name | Click to rename the clip. Export can use these names for your files. |
| **4** | Arrows | Move the clip one place up or down |
| **5** | Loop | [Repeat the clip](#repeat-a-clip) |
| **6** | Jump | Go to the start of the clip |
| **7** | Sound | Mute only this clip |
| **8** | Speed | [Make the clip faster or slower](#make-a-clip-faster-or-slower) |
| **9** | Zoom | [Zoom in on a part of the picture](#zoom-in-on-a-part-of-the-picture) |
| **10** | Delete | Remove the clip from the list. Your video file is not touched. |

Below the controls you see the clip's first frame (In), last frame (Out), length and number of frames.

## Select several clips

- <kbd>Ctrl</kbd> + click adds or removes one clip.
- <kbd>Shift</kbd> + click selects everything in between.
- <kbd>Ctrl</kbd> + <kbd>A</kbd> selects all clips.

With several clips selected, you can:

| Action | How |
| :--- | :--- |
| Make copies | <kbd>Ctrl</kbd> + <kbd>D</kbd> |
| Join them into one clip | **Clips > Combine Selected Clips** |
| Remove them | <kbd>Delete</kbd>, then confirm |

> [!NOTE]
> Combining makes one clip from the start of the earliest to the end of the latest. Anything between them is included too.

## Change the order

Drag a clip by its handle onto another clip, and the two swap places. The arrows swap a clip with the one above or below. Only the positions change, not the In and Out. The timeline shows the new order, and playback follows it too. The empty parts between your clips stay where they are.

The order matters when you export with **Merge into one file**: the clips are joined from top to bottom, and each clip brings its own sound with it.

**Clips > Sort Clips by Time** puts them back in the order of the video. **Shuffle Clips Order** mixes them at random.

## Cut a long video into pieces

Choose **Clips > Create Clips** and pick a way to divide the video:

| Tab | Example |
| :--- | :--- |
| **Duration** | A new clip every 60 seconds |
| **File Size** | Pieces that fit a file size limit, for chat apps or email |
| **Number of Clips** | 4 clips of equal length |
| **Random** | 10 short clips from anywhere in the video |

The first three can divide the entire video or only the active clip.

> [!IMPORTANT]
> Dividing the entire video, or making random clips, replaces the clips you already have. Press <kbd>Ctrl</kbd> + <kbd>Z</kbd> to get them back.

File Size estimates the length from the average size of your video, so a busy scene can end up a little over the limit.

## Keep what I left out

Sometimes it is easier to mark what you *don't* want, such as the ads in a recording. Make a clip for each of those parts, then choose **Clips > Invert All Clips on Timeline**. Your clips now cover everything else.

## Repeat a clip

1. Click the loop icon on the clip.
2. Enter an amount, and choose **times** or a length of time.
3. Click **Apply**.

**3 times** means the clip plays three times in total. If you choose a length instead, the clip keeps repeating until that much time is added.

## Make a clip faster or slower

1. Click the speed icon on the clip, next to the sound icon.
2. Pick a speed, or type your own from 0.1 to 10, and click **Apply**.

The card then shows the speed and the new length. Voices keep their normal pitch, and the player plays the clip at its new speed. Pick **Normal** to undo it.

Tick **Smooth motion** if the movement should look more fluid. For slow motion, HybridCut creates new pictures between the real ones. For fast clips, it blends pictures together. You see it in the exported file, not in the player, and the export takes longer. Very fast movement can look a little smeared.

Switch on **Apply to all clips** to give every clip the same speed.

> [!NOTE]
> A clip with another speed needs [Full re-encode](export-modes.md#full-re-encode). HybridCut chooses it for you.

## Zoom in on a part of the picture

1. Click the zoom icon on the clip, the magnifier next to the speed icon.
2. Move the slider, or scroll on the video, to zoom in.
3. Drag the video until you see the part you want.
4. If other clips should get the same zoom, open the **Same zoom for** list and tick them.
5. Click **Apply**.

What you see in the player is what you get. Clips you did not tick stay as they are, and the exported video keeps its full size. To undo it, open Zoom again and click **Remove zoom**.

To zoom in on one moment only, make that moment its own clip first.

> [!NOTE]
> Zooming enlarges the pixels, so a strong zoom looks softer. It needs [Full re-encode](export-modes.md#full-re-encode) for all clips you export together. HybridCut chooses it for you.

## Blur an area

1. Click the clip, then click the drop icon under the video, next to Crop.
2. Draw a box on the video around what you want to hide. You can draw several.
3. Drag a box to move it, or pull its edges to resize it. The small X removes it.
4. Move the **Strength** slider until nobody can recognize what is behind it.
5. If other clips should get the same blur, open the **Same blur for** list and tick them.
6. Click **Apply**.

Everything inside the box is fully blurred, and the blur fades out softly around it. To undo it, open Blur again and click **Remove blur**.

> [!IMPORTANT]
> The box stays in one place and does not follow movement. If a face or a car moves, make the box big enough for the whole way, or split the clip and place the box again in each part. Play the exported file before you share it.

> [!NOTE]
> Blur needs [Full re-encode](export-modes.md#full-re-encode). HybridCut chooses it for you. Snapshots and GIF/WebP files do not include the blur.

## Put text, images or a second video on the video

1. Click the clip, then click the Overlay icon under the video, next to Blur. A panel opens on the right.
2. Click one of the three icons at the top of the panel: text, image (PNG, JPG or WebP) or video, for example your webcam. You can add as many as you want.
3. Drag it to its place, and pull a corner to resize it. The small X removes it.
4. Choose the font, style and color of a text. **Opacity** makes anything see-through, for example for a watermark.
5. If other clips should get the same, open the **Same overlay for** list and tick them.
6. Click **Apply**.

Need more room for the video? Click the small handle on the edge of the panel to hide it. You can still move and resize everything, and the handle brings the panel back.

The exported video shows everything exactly where you placed it. An overlay stays on the clip from start to end. To show it for a shorter time, split the clip and add it to one part only.

### Webcam or another video

Click the video icon and choose the file. It begins where the clip begins. Two settings belong to it:

- **Start at** is the time in the main video when the added video begins. Type a time or use the arrows to move it one frame. If the added video began before the main one, type a time with a minus, like `-00:00:02.500`.
- **Sound** keeps the sound of the added video or mutes it. To hear only the added video, keep its sound and mute the clip.

If you cut the main video into more clips, use **Same overlay for** and keep the same **Start at**. The added video then stays in time in every clip. A clip with a changed speed changes the added video too.

### Good to know

With zoom, crop, rotate or flip, everything is placed on the finished picture, so they are never turned, mirrored or cut off by the crop.

> [!NOTE]
> A project remembers where your images and videos are. If you move or delete one, HybridCut tells you when you export. Overlays need [Full re-encode](export-modes.md#full-re-encode). HybridCut chooses it for you.

## Add clips from a list of times

Do you have the times in a note or a spreadsheet? Copy them, click the clipboard icon at the top of the Clips list, and choose how they are written. Put one clip on each line, first the start and then the end:

```
00:01:15 00:01:42
00:03:00 00:03:20
```

Frame numbers work too.

To go the other way, choose **Clips > Copy Clip List**. It turns your clips into a list of times, chapters or a spreadsheet file.

## Check the result

Click **Play Cuts Only**, the first button on the right under the video. HybridCut then skips everything outside your clips, so you see what stays before you export.

If you changed the order of the clips, it plays them in your order.

---

**Next:** [Tools](tools.md) · **Back to:** [Export modes](export-modes.md) · [All pages](README.md)
