# FAQ

Short answers to common questions. Something not working? See [Problems and fixes](problems-and-fixes.md).

## About HybridCut

**Is it free?**
Yes. HybridCut is free software under the [GPL license](../LICENSE).

**Are my videos uploaded anywhere?**
No. Everything happens on your PC. HybridCut only goes online to check for updates, or when you open a video from a web address.

**Does it change my original video?**
No. Every export is a new file.

**Which systems does it run on?**
Windows 10 and 11, and Linux. See [Install](../README.md#install) to choose the right download. A macOS version is planned.

## Cutting

**How do I make my first cut?**
Follow [Getting started](getting-started.md). It takes you from opening a video to your first export.

**Which export mode should I use?**
**Smart** is a good first choice: the cut is exact, and almost all of the video keeps its original quality. [Compare the modes](export-modes.md).

**Why does my clip start earlier than I cut it?**
You used **Lossless**, which can only start at certain frames. Use **Smart** for an exact start. [Read why](export-modes.md#why-keyframes-matter).

**Can I save each clip as its own file?**
Yes. In the export window, set **Multi-Cut Output** to **Separate files**. You can also use your clip names as file names, and put the clips in their own folder.

**How do I join videos?**
Clips of the same video: choose **Merge into one file** when you export. Different videos: use **File > Append Video**, or [Remux & Merge](tools.md#remux--merge) if they have the same format.

**Can I work on many videos at once?**
Yes. See [Batch and queue](batch-and-queue.md).

## Your files

**Where is my exported video?**
Open the queue with <kbd>Ctrl</kbd> + <kbd>J</kbd> and click **Show in folder** next to the job.

**Is my work saved if I close HybridCut?**
Yes, autosave keeps your cuts. [How it works](projects-and-autosave.md).

**How do I update?**
Choose **Help > Check for Updates**.

**How do I remove HybridCut?**
On Windows, delete its folder. If you installed the .deb file on Linux, run `sudo apt remove hybridcut`.

---

**Next:** [Problems and fixes](problems-and-fixes.md) · **Back to:** [Keyboard shortcuts](keyboard-shortcuts.md) · [All pages](README.md)
