# Problems and fixes

Find what you see, and try the fix below it. If nothing helps, [report it](#report-a-problem).

## Starting HybridCut

**Windows says it protected my PC, or the publisher is unknown.**
The app is not signed, so Windows doesn't know it yet. If you downloaded it from the [official releases page](https://github.com/SimooBE/HybridCut/releases), click **More info**, then **Run anyway**.

**Nothing opens, or the window stays empty.**
HybridCut needs the [WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/). Windows 11 already has it. On Windows 10 you may have to install it.

**It opens, but videos don't load or export.**
Extract the whole zip first, and keep the `resources` folder next to `hybridcut.exe`. FFmpeg is in there.

## Playing a video

**Linux: the picture stays black, or videos don't play.**
The video plugins are missing. On Ubuntu, Mint and Debian, run `sudo apt install gstreamer1.0-libav gstreamer1.0-plugins-good gstreamer1.0-plugins-bad`, then start HybridCut again.

**The picture is black, green, or doesn't move.**
This can happen with HEVC (H.265) videos. Go to **Settings > General > Playback**, turn off **Play HEVC (H.265) with the system decoder**, and open the video again.

**I hear sound on one side only.**
Use **Tools > Repair Stereo Channel**.

**Sound and picture don't match.**
Use **Tools > Fix Audio / Video Sync**.

## Exporting

**My clip starts earlier than I cut it.**
That is how **Lossless** works. Use **Smart** for an exact start. [Read why](export-modes.md#why-keyframes-matter).

**I can't choose Lossless or Smart.**
Your project has a change that needs Full re-encode, such as a crop. The export window shows which one.

**The export button is off, with a message about WebM.**
WebM can't hold every kind of video. Choose MP4 or MKV as the **Output Container**.

**My iPhone video looks wrong after a Smart export.**
iPhone HEVC and HDR videos have not been tested in Smart mode yet. Use **Full re-encode**, and please [tell us](#report-a-problem) what happened.

**The export failed.**
Open the queue with <kbd>Ctrl</kbd> + <kbd>J</kbd> and click **Show full error**. Check that the disk isn't full and that you can save in that folder. If the message doesn't help, try **Full re-encode**.

**Where is my file?**
Click **Show in folder** next to the job in the queue.

## Projects

**HybridCut can't find my video.**
It was moved, renamed or deleted. Click **Locate video** and choose it.

**My old cuts came back.**
Autosave kept them for you. Click **Start fresh** to begin again. [More about autosave](projects-and-autosave.md).

**My clips are gone after I used a tool.**
Some tools replace your clips. Press <kbd>Ctrl</kbd> + <kbd>Z</kbd>.

## Shortcuts

**A key does the wrong thing, or nothing.**
Go to **Settings > Shortcuts** and look for a warning about a shared key. **Reset All** brings back the original keys.

## Report a problem

1. In HybridCut, choose **Help > Report a Problem**.
2. Click **Copy report**.
3. Read it before you post it. It can contain file and folder names from your PC, so remove what you don't want to share.
4. [Open an issue](https://github.com/SimooBE/HybridCut/issues) and paste it. Add what you did, what you expected, and what happened instead.

A short video or a screenshot helps a lot.

---

**Back to:** [FAQ](faq.md) · [All pages](README.md)
