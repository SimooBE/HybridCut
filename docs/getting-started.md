# Getting started

This page takes you from opening a video to your first exported clip.

**On this page:** [Open a video](#open-a-video) · [The window](#the-window) · [Cut one part](#cut-one-part) · [Remove a part from the middle](#remove-a-part-from-the-middle) · [Export](#export) · [Your work is saved](#your-work-is-saved)

> Not installed yet? See [Install](../README.md#install).

## Open a video

Drag a video into the window, or press <kbd>Ctrl</kbd> + <kbd>O</kbd>.

HybridCut never changes your original file. Every export is a new file.

## The window

![The HybridCut window with numbered parts](images/window-guide.jpg)

| | Part | What it is for |
| :---: | :--- | :--- |
| **1** | Clips | The parts of the video you are keeping. The highlighted clip is the one you are editing. |
| **2** | Preview | Shows the current frame. |
| **3** | Playback controls | Play, move frame by frame, and set or jump to In and Out. |
| **4** | In and Out | The first and last frame of the highlighted clip. You can type a time or a frame number. |
| **5** | Timeline | Your clips on the video, in their own colors. |
| **6** | Export | Opens the export window, with all the options. |
| **7** | Quick Export | Exports without opening the export window. |

## Cut one part

When you open a video, HybridCut makes one clip that covers all of it. To keep only one part, move the start and the end of that clip:

1. Go to the first frame you want to keep and press <kbd>I</kbd> to set **In**.
2. Go to the last frame you want to keep and press <kbd>O</kbd> to set **Out**.
3. [Export](#export).

The frame you see when you press <kbd>O</kbd> is the last frame of your clip. It is included.

**To find the exact frame:**

| Key | Moves |
| :--- | :--- |
| <kbd>←</kbd> / <kbd>→</kbd> | A few seconds back or forward. Hold to keep moving. |
| <kbd>,</kbd> / <kbd>.</kbd> | One frame back or forward |
| <kbd>Shift</kbd> + <kbd>I</kbd> / <kbd>O</kbd> | To the In or Out point |

To keep another part of the video as well, click **+** at the top of the Clips list. The button is gray while your clips already cover the whole video.

## Remove a part from the middle

Split the clip on both sides of the part you don't want, then delete it:

1. Go to the first frame you don't want and press <kbd>Ctrl</kbd> + <kbd>K</kbd> to split.
2. Go to the first frame you want to keep again and press <kbd>Ctrl</kbd> + <kbd>K</kbd> once more.
3. In the Clips list, click the red trash icon on the middle clip.

To get the rest back as one video, choose **Merge into one file** when you export.

Made a mistake? Press <kbd>Ctrl</kbd> + <kbd>Z</kbd> to undo.

## Export

1. Click **Export**, or press <kbd>Ctrl</kbd> + <kbd>E</kbd>.
2. Choose a **Cutting Mode**. HybridCut recommends one for your video. [Export modes](export-modes.md) explains the difference.
3. If you have more than one clip, choose what to make under **Multi-Cut Output**: separate files, one merged file, or both.
4. Check the name and folder at the bottom, then click **Export**.

The Batch Queue opens and shows the progress. When the export is done, use the icons next to it to play the video or show it in its folder.

If a file with the same name already exists, HybridCut keeps it and adds a number to the new one, like `holiday (2).mp4`.

## Your work is saved

HybridCut saves your clips automatically in a small `.hcut` project file next to the video. Open the same video later and your clips come back. To begin again, click **Start fresh** in the message that appears.

In **Settings**, you can turn autosave off or keep project files in another folder.

---

**Next:** [Export modes](export-modes.md) · [All pages](README.md)
