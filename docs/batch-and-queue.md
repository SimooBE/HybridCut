# Batch and queue

Two features save you time when you have a lot to do:

- **Batch Process Files** makes the same change to many videos.
- The **Batch Queue** runs your exports one after another, so you can keep working.

## Change many videos at once

1. Choose **Tools > Batch Process Files**.
2. Click **Add files** and pick your videos.
3. Click **Add a change** and choose what to do. You can add more than one.
4. Choose where to save, and click **Start**.

| Change | What it does | Speed |
| :--- | :--- | :--- |
| **Cut the start / end** | Removes the same intro or outro from every video | Fast. A little slower with **Frame-exact**. |
| **Rotate / flip** | Turns or mirrors every video | Rotating is fast. Flipping re-encodes. |
| **Remove the audio** | Saves every video without sound | Fast |
| **Change the format** | For example MKV to MP4 | Fast |

Your originals stay as they are. The new files get `_edited` at the end of their name, unless you choose another one.

If a video can't be used, it is listed under **Skipped** and the others continue.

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

> [!IMPORTANT]
> The queue is not kept when you close HybridCut. If you want to finish it another day, use **Options > Export queue**, and **Import queue** when you come back.

---

**Next:** [Projects and autosave](projects-and-autosave.md) · **Back to:** [Tools](tools.md) · [All pages](README.md)
