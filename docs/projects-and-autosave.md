# Projects and autosave

A project remembers your work on a video, so you can stop and continue later.

## You don't have to save

Autosave is on from the start. One second after every change, HybridCut saves your project in a small file next to the video:

```
holiday.mp4     your video
holiday.hcut    your project
```

Open `holiday.mp4` again and your clips are back. HybridCut tells you with a short message. Click **Start fresh** there if you would rather begin again.

## What is saved

| In the project | Not in the project |
| :--- | :--- |
| Your clips, with names, colors and loops | The video itself |
| Crop, rotation, flip and color | Files you already exported |
| Your export settings | The export queue |

A project file is tiny, because it only points to your video. **Keep the video.** Without it, the project has nothing to show.

## Moved or renamed the video?

Open the project with **File > Open Project**. HybridCut says it can't find the video. Click **Locate video** and choose it in its new place. The project remembers the new location.

## More than one version

Use **File > Save Project As** (<kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>S</kbd>) to save a second project under another name, for example a short and a long cut of the same video.

## Change how it works

In **Settings > General**:

| Setting | What it does |
| :--- | :--- |
| **Autosave** | Turn it off to save by hand with <kbd>Ctrl</kbd> + <kbd>S</kbd> |
| **Project files** | Keep the `.hcut` files next to each video, or all in one folder |
| **Ask before closing** | With autosave off, warns you when there are unsaved changes |

> [!TIP]
> Don't like the extra files next to your videos? Set **Project files** to **Custom folder**.

---

**Next:** [Keyboard shortcuts](keyboard-shortcuts.md) · **Back to:** [Batch and queue](batch-and-queue.md) · [All pages](README.md)
