# Batch and queue

Two features save you time when you have a lot to do:

- **Batch Process Files** makes the same change to many videos.
- The **Batch Queue** runs your exports one after another, so you can keep working.

## Change many videos at once

1. Choose **Tools > Batch Process Files**.
2. Click **Add Files** and pick your videos.
3. Under **Changes**, choose what to do. You can choose more than one.
4. Choose where to save, and click **Start**.

| Change | What it does | Speed |
| :--- | :--- | :--- |
| **Cut the start and end** | Removes the same intro or outro from every video | Fast. A little slower with **Exact**. |
| **Rotate** | Turns every video | Fast |
| **Flip** | Mirrors every video | Slower, because it re-encodes |
| **Format** | For example MKV to MP4 | Fast |
| **Remove silence** | Cuts the quiet parts out of every video and joins the rest | Slower, because it re-encodes at the cuts |
| **Normalize loudness** | Makes all videos equally loud | Measures the sound first. The picture is not re-encoded. |
| **Remove the sound** | Saves every video without sound | Fast |

Your originals stay as they are. The new files get `_edited` at the end of their name, unless you choose another one.

If a video can't be used, the others continue. The window stays open and shows it under **Skipped**, with the reason.

> [!TIP]
> Try your changes on one video first. When it looks right, add the rest.

## The queue

Every export goes through the queue, and it opens by itself when you start one. You can also open it with <kbd>Ctrl</kbd> + <kbd>J</kbd>.

**To line up several exports:** in the export window, click **Add to queue** instead of **Export**. Open the next video and do the same. When everything is ready, open the queue and click **Start**.

### Each job

| Button | When you see it |
| :--- | :--- |
| Play video, Show in folder | The export is done |
| Show full error, Copy error, Retry | The export failed |
| Cancel | The export is running |
| Remove | Takes the job out of the list. A finished file is not deleted. |

### The whole queue

- **Pause** stops for now, and **Resume** continues.
- **When done** can sleep, shut down or lock your PC, or close HybridCut, after the last export. Handy at night.
- **Options** lets you retry or clear jobs, and save the queue to a file.
- **Tick several jobs** to retry or remove them together.

> [!IMPORTANT]
> The queue is not kept when you close HybridCut. If you want to finish it another day, use **Options > Export queue**, and **Import queue** when you come back.

---

**Next:** [Projects and autosave](projects-and-autosave.md) · **Back to:** [Tools](tools.md) · [All pages](README.md)
