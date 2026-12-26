// Windows (modals, tools, menus) close when their dark background is clicked. A click that
// started inside the window (selecting text in a field, dragging a slider) and was released over
// the background also counts as a click on the background, so the window closed by accident.
// Only a click that also started on the background may close it.
(function () {
    let downTarget = null;
    window.addEventListener('mousedown', function (e) { downTarget = e.target; }, true);
    window.addEventListener('click', function (e) {
        const t = e.target;
        const isBackdrop = t && t.classList && t.classList.contains('fixed') && t.classList.contains('inset-0');
        if (isBackdrop && downTarget && downTarget !== t) {
            e.stopImmediatePropagation();
            e.stopPropagation();
            e.preventDefault();
        }
        downTarget = null;
    }, true);
})();

// Dioxus Windows WebView2 drag-drop bridge fix: map physical coordinates to CSS DIPs & safe null fallback
(function () {
    function patch(interp) {
        if (!interp || interp.__dxDragPatched) return;
        interp.__dxDragPatched = true;
        interp.handleWindowsDragOver = function (x, y) {
            try {
                const dpr = window.devicePixelRatio || 1;
                let el = document.elementFromPoint(x / dpr, y / dpr) || document.elementFromPoint(x, y) || document.body;
                if (el && el !== window.dxDragLastElement) {
                    // Moving between elements inside the window is NOT leaving: sending "dragleave"
                    // here hid the drop overlay and the next "dragover" showed it again -> flicker.
                    // A real leave comes from handleWindowsDragLeave (or the drop itself).
                    try { el.dispatchEvent(new DragEvent("dragover", { bubbles: true, cancelable: true })); } catch (e) {}
                    window.dxDragLastElement = el;
                }
            } catch (e) {}
        };
        interp.handleWindowsDragDrop = function () {
            try {
                let el = window.dxDragLastElement || document.body;
                if (window.dxDragLastElement) {
                    try { window.dxDragLastElement.dispatchEvent(new DragEvent("dragleave", { bubbles: true, cancelable: true })); } catch (e) {}
                }
                if (el) {
                    let dt = new DataTransfer();
                    try { dt.items.add(new File([""], "file")); } catch (e) {}
                    try { el.dispatchEvent(new DragEvent("drop", { bubbles: true, cancelable: true, dataTransfer: dt })); } catch (e) {}
                }
                window.dxDragLastElement = null;
            } catch (e) {}
        };
        interp.handleWindowsDragLeave = function () {
            try {
                if (window.dxDragLastElement) {
                    try { window.dxDragLastElement.dispatchEvent(new DragEvent("dragleave", { bubbles: true, cancelable: true })); } catch (e) {}
                    window.dxDragLastElement = null;
                }
            } catch (e) {}
        };
    }
    if (window.interpreter) {
        patch(window.interpreter);
    } else {
        let _interp = undefined;
        try {
            Object.defineProperty(window, 'interpreter', {
                configurable: true,
                enumerable: true,
                get: () => _interp,
                set: (v) => { _interp = v; if (v) patch(v); }
            });
        } catch (e) {}
    }
})();

// HybridCut Timeline Controller (High-performance 60FPS client-side controller)
(function () {
    const timeline = {
        duration: 1,
        fps: 30,
        zoom: 1,
        currentTime: 0,
        isDragging: false,
        _pendingDrag: false,
        _dragMoved: false,
        _nativeSeekTarget: null,
        _kfFrameLoading: false,
        _kfNextTarget: null,
        _dragAccurateTimer: null,
        _lastAccurateTime: null,
        _dragStartPos: null,
        isPanning: false,
        panStart: null,
        lastMouseX: 0,
        _initialized: false,
        _pendingSeek: null,
        _scrubSeq: 0,
        _minValidScrubSeq: 0,
        _lastPaintedSeq: 0,
        _streamLoadToken: 0,
        _nativeSeekBridgeTimer: null,
        _nativePlayWatchdog: null,
        _pausedSince: 0,
        _playbackRate: 1.0,
        _streamRate: 1.0,
        _lastAutoResumeTime: 0,
        _lastAutoResumePos: 0,
        activeSegmentId: null,

        // SmoothSeek queueing mechanism
        _seekTo: undefined,
        _seekWatchdog: null,
        _streamOffset: 0,
        _streamReloadTimer: null,
        _streamReloading: false,
        _streamReady: true,
        _lastStreamReloadTime: 0,
        _lastScrubTarget: null,
        _wasPlayingBeforeDrag: false,
        _lastNativeScrubRequest: 0,
        _frameLoading: false,
        _nextFrameTarget: null,
        _nextFrameAccurate: false,
        _lastRenderedFrameTime: null,
        _clickStreamTimer: null,

        // Continuous arrow key scrubbing state
        isHoldingArrow: null,
        arrowShift: false,
        arrowRafId: null,
        lastScrubTick: 0,
        lastUiUpdate: 0,
        isScrubbing: false,
        holdStartTimer: null,
        _lastIpcTime: 0,

        // Audio track picked in the player (0 = first). Live stream: picture and sound come from one
        // ffmpeg stream, so it restarts at the playhead with the new track. Native file: a track other
        // than the first plays through the audio sidecar (the player sets data-audio-sidecar).
        setAudioTrack(n) {
            const v = document.getElementById('hybridcut-video');
            if (!v) return;
            const track = Math.max(0, parseInt(n, 10) || 0);
            const prev = typeof v._audioTrackApplied === 'number' ? v._audioTrackApplied : 0;
            v._audioTrackApplied = track;
            if (prev === track) return;
            const src = v.getAttribute('src') || v.src || '';
            if (src.indexOf('/stream?') !== -1) {
                v._shouldAutoPlay = !v.paused && !v.ended;
                this.reloadStreamAt(this.getCurrentTime(), true);
                return;
            }
            if (v.dataset && v.dataset.audioSidecar === '1') {
                if (typeof v._sidecarVolume !== 'number') v._sidecarVolume = v.volume;
                if (typeof v._sidecarMuted !== 'boolean') v._sidecarMuted = v.muted;
                v.muted = true;
                if (!v.paused && typeof v._startAudioSidecar === 'function') v._startAudioSidecar();
            } else {
                if (typeof v._stopAudioSidecar === 'function') v._stopAudioSidecar();
                if (typeof v._sidecarMuted === 'boolean') v.muted = v._sidecarMuted;
                if (typeof v._sidecarVolume === 'number') v.volume = v._sidecarVolume;
            }
        },

        // Subtitle track shown over the player: WebVTT from the local server (null = off). Drawn
        // in #hybridcut-subs from the playhead time, so it works for native files and the live stream.
        setSubtitleUrl(url) {
            const self = this;
            self._subsToken = (self._subsToken || 0) + 1;
            const token = self._subsToken;
            self._subCues = [];
            self._subShown = '';
            const box = document.getElementById('hybridcut-subs');
            if (box) box.textContent = '';
            if (!url) return;
            const toSec = (ts) => {
                const p = ts.trim().split(':');
                let sec = 0;
                for (let i = 0; i < p.length; i++) sec = sec * 60 + parseFloat(p[i].replace(',', '.'));
                return sec;
            };
            const clean = (t) => t
                .replace(/<[^>]+>/g, '')
                .replace(/&lt;/g, '<').replace(/&gt;/g, '>').replace(/&nbsp;/g, ' ').replace(/&amp;/g, '&');
            fetch(url).then(r => (r.ok ? r.text() : '')).then(text => {
                if (token !== self._subsToken || !text) return;
                const cues = [];
                for (const block of text.replace(/\r/g, '').split(/\n\n+/)) {
                    const lines = block.split('\n');
                    const i = lines.findIndex(l => l.indexOf('-->') !== -1);
                    if (i === -1) continue;
                    const [a, b] = lines[i].split('-->');
                    const start = toSec(a);
                    const end = toSec(b.trim().split(/\s+/)[0]);
                    const body = clean(lines.slice(i + 1).join('\n')).trim();
                    if (body && end > start) cues.push({ start, end, text: body });
                }
                cues.sort((x, y) => x.start - y.start);
                self._subCues = cues;
                if (!self._subLoop) {
                    self._subLoop = true;
                    const tick = () => {
                        const list = self._subCues || [];
                        const el = document.getElementById('hybridcut-subs');
                        if (el && list.length) {
                            const t = self.getCurrentTime();
                            const shown = list.filter(c => t >= c.start && t < c.end).map(c => c.text).join('\n');
                            if (shown !== self._subShown) {
                                self._subShown = shown;
                                el.textContent = shown;
                            }
                        }
                        requestAnimationFrame(tick);
                    };
                    requestAnimationFrame(tick);
                }
            }).catch(() => {});
        },

        onPlaybackRateChanged(rate) {
            const safeRate = (typeof rate === 'number' && isFinite(rate) && rate > 0) ? rate : 1.0;
            this._playbackRate = safeRate;
            const v = document.getElementById('hybridcut-video');
            if (!v) return;
            try {
                v.defaultPlaybackRate = safeRate;
                v.playbackRate = safeRate;
            } catch (e) {}
            const src = v.getAttribute('src') || v.src || '';
            if (src.indexOf('/stream?') !== -1 && !v.paused && !v.ended && safeRate > (this._streamRate || 1.0) + 0.05) {
                const cur = this.getCurrentTime();
                v._shouldAutoPlay = true;
                this.reloadStreamAt(cur, true);
                v.play().catch(() => {});
            }
        },

        hideInitialPoster() {
            // Keep the opening picture until the black-frame check has looked at the native player.
            const pv = document.getElementById('hybridcut-video');
            if (pv && pv._blackCheckPending) return;
            const ip = document.getElementById('hybridcut-initial-poster');
            if (ip && ip.style.display !== 'none') {
                ip.style.display = 'none';
            }
        },

        hideFreezeCanvas() {
            const fc = document.getElementById('hybridcut-freeze-canvas');
            if (fc && fc.style.display !== 'none') {
                fc.style.display = 'none';
                if (window.__hybridcutColor && window.__hybridcutColor.isGradeActive && window.__hybridcutColor.isGradeActive()) {
                    window.__hybridcutColor._dirty = true;
                    window.__hybridcutColor.renderFrame();
                }
            }
        },

        captureVideoToFreezeCanvas(v) {
            const freezeCanvas = document.getElementById('hybridcut-freeze-canvas');
            if (!freezeCanvas) return;
            // If freezeCanvas is already visible (e.g. showing a live scrub frame), do NOT overwrite it with the stale video element frame
            if (freezeCanvas.style.display === 'block' && freezeCanvas.width > 0 && freezeCanvas.height > 0) {
                return;
            }
            if (v && v.videoWidth > 0 && v.videoHeight > 0 && v.readyState >= 2) {
                try {
                    freezeCanvas.width = v.videoWidth;
                    freezeCanvas.height = v.videoHeight;
                    const ctx = freezeCanvas.getContext('2d');
                    if (ctx) {
                        ctx.drawImage(v, 0, 0, v.videoWidth, v.videoHeight);
                        freezeCanvas.style.display = 'block';
                    }
                } catch (e) {}
            }
        },

        _requestPreviewFrame(video, targetSec, forceAccurate = false) {
            if (!video) return;
            if (video.dataset && video.dataset.hasVideo === 'false') {
                return;
            }
            // Do not paint static preview frames over active, non-reloading playback
            if (!video.paused && !video.ended && !this._streamReloading && !this.isDragging && !this.isScrubbing && !video._shouldAutoPlay) {
                return;
            }
            const filePath = (video.dataset && video.dataset.filePath) ? video.dataset.filePath : '';
            const port = (video.dataset && video.dataset.port) ? video.dataset.port : '41789';
            if (!filePath) return;

            this.captureVideoToFreezeCanvas(video);

            if (this._frameLoading) {
                this._nextFrameTarget = targetSec;
                this._nextFrameAccurate = Boolean(this._nextFrameAccurate || forceAccurate);
                return;
            }

            this._frameLoading = true;
            this._nextFrameTarget = null;
            this._nextFrameAccurate = false;

            // Fast reference-frame scrub (mode 2) during drag; exact frame extraction on click/step/release
            const fastMode = forceAccurate ? 'exact' : '2';

            const url = 'http://127.0.0.1:' + port + '/frame?path=' + encodeURIComponent(filePath) +
                '&time=' + Math.max(0, targetSec).toFixed(4) + '&fast=' + fastMode;

            const self = this;
            const reqSeq = ++this._scrubSeq;
            const img = new Image();
            img.crossOrigin = 'anonymous';

            const finish = () => {
                self._frameLoading = false;
                if (self._nextFrameTarget !== null) {
                    const nextT = self._nextFrameTarget;
                    const nextAcc = self._nextFrameAccurate;
                    self._nextFrameTarget = null;
                    self._nextFrameAccurate = false;
                    const activelyPlaying = !video.paused && !video.ended && !self._streamReloading && !self.isDragging && !self.isScrubbing;
                    if (!activelyPlaying) {
                        self._requestPreviewFrame(video, nextT, nextAcc);
                    }
                }
            };

            img.onload = () => {
                const activelyPlaying = !video.paused && !video.ended && !self._streamReloading && !self.isDragging && !self.isScrubbing;
                const forCurrentSpot = Math.abs(targetSec - self.currentTime) < 0.5;
                if (reqSeq < self._minValidScrubSeq || (reqSeq < self._lastPaintedSeq && !forCurrentSpot) || activelyPlaying) {
                    finish();
                    return;
                }
                self._lastPaintedSeq = Math.max(self._lastPaintedSeq, reqSeq);
                self._lastAccurateTime = targetSec;
                self._lastRenderedFrameTime = targetSec;
                const freezeCanvas = document.getElementById('hybridcut-freeze-canvas');
                if (freezeCanvas && img.naturalWidth > 0 && img.naturalHeight > 0) {
                    try {
                        freezeCanvas.width = img.naturalWidth;
                        freezeCanvas.height = img.naturalHeight;
                        const ctx = freezeCanvas.getContext('2d');
                        if (ctx) {
                            ctx.drawImage(img, 0, 0, img.naturalWidth, img.naturalHeight);
                            freezeCanvas.style.display = 'block';
                            self.hideInitialPoster();
                            if (window.__hybridcutColor && window.__hybridcutColor.isGradeActive && window.__hybridcutColor.isGradeActive()) {
                                window.__hybridcutColor._dirty = true;
                                window.__hybridcutColor.renderFrame();
                            }
                        }
                    } catch (e) {}
                }
                finish();
            };

            img.onerror = () => {
                finish();
            };

            img.src = url;
        },

        _requestScrubFrame(video, targetSec, forceAccurate = false) {
            this._requestPreviewFrame(video, targetSec, forceAccurate);
        },

        // Live-stream (MKV etc.) mouse drag: nearest keyframe via ffmpeg, ~5-7x faster than decoding
        // to the exact frame, so the picture keeps up with the mouse. Exact frames still arrive
        // through _requestPreviewFrame and always win near where the mouse is.
        _requestDragKeyframe(video, targetSec) {
            if (!video || (video.dataset && video.dataset.hasVideo === 'false')) return;
            const filePath = (video.dataset && video.dataset.filePath) ? video.dataset.filePath : '';
            const port = (video.dataset && video.dataset.port) ? video.dataset.port : '41789';
            if (!filePath) return;

            this.captureVideoToFreezeCanvas(video);

            if (this._kfFrameLoading) {
                this._kfNextTarget = targetSec;
                return;
            }
            this._kfFrameLoading = true;
            this._kfNextTarget = null;

            const url = 'http://127.0.0.1:' + port + '/frame?path=' + encodeURIComponent(filePath) +
                '&time=' + Math.max(0, targetSec).toFixed(3) + '&fast=kf';
            const self = this;
            const reqSeq = ++this._scrubSeq;
            const img = new Image();
            img.crossOrigin = 'anonymous';

            const finish = () => {
                self._kfFrameLoading = false;
                if (self._kfNextTarget !== null) {
                    const nextT = self._kfNextTarget;
                    self._kfNextTarget = null;
                    if (self.isDragging) {
                        self._requestDragKeyframe(video, nextT);
                    }
                }
            };

            img.onload = () => {
                // Don't cover an exact frame with a keyframe while the mouse is still near it.
                const nearExact = self._lastAccurateTime !== null && Math.abs(targetSec - self._lastAccurateTime) < 1.0;
                if (!self.isDragging || nearExact || reqSeq < self._minValidScrubSeq || reqSeq < self._lastPaintedSeq) {
                    finish();
                    return;
                }
                const freezeCanvas = document.getElementById('hybridcut-freeze-canvas');
                if (freezeCanvas && img.naturalWidth > 0 && img.naturalHeight > 0) {
                    try {
                        freezeCanvas.width = img.naturalWidth;
                        freezeCanvas.height = img.naturalHeight;
                        const ctx = freezeCanvas.getContext('2d');
                        if (ctx) {
                            ctx.drawImage(img, 0, 0, img.naturalWidth, img.naturalHeight);
                            freezeCanvas.style.display = 'block';
                            self._lastPaintedSeq = reqSeq;
                            self.hideInitialPoster();
                            if (window.__hybridcutColor && window.__hybridcutColor.isGradeActive && window.__hybridcutColor.isGradeActive()) {
                                window.__hybridcutColor._dirty = true;
                                window.__hybridcutColor.renderFrame();
                            }
                        }
                    } catch (e) {}
                }
                finish();
            };
            img.onerror = () => {
                finish();
            };
            img.src = url;
        },

        _clearPlayWatchdog() {
            if (this._nativePlayWatchdog) {
                clearTimeout(this._nativePlayWatchdog);
                this._nativePlayWatchdog = null;
            }
        },

        resetForNewMedia() {
            this._minValidScrubSeq = (this._scrubSeq || 0) + 1;
            this._lastPaintedSeq = 0;
            this._clearPlayWatchdog();
            this._clearSeekQueue(true);
            this._streamOffset = 0;
            this._streamReloading = false;
            this._streamReady = true;
            this._lastStreamReloadTime = 0;
            this._pausedSince = Date.now();
            this._lastAutoResumeTime = 0;
            this._lastAutoResumePos = 0;
            this._lastScrubTarget = null;
            this._lastNativeScrubRequest = 0;
            this._frameLoading = false;
            this._nextFrameTarget = null;
            this._nextFrameAccurate = false;
            this._lastRenderedFrameTime = null;
            this._lastAccurateTime = null;
            this._kfFrameLoading = false;
            this._kfNextTarget = null;
            this._pendingSeek = null;
            this._pendingDrag = false;
            this.isDragging = false;
            this.isPanning = false;
            this.panStart = null;
            this._dragStartPos = null;
            this._wasPlayingBeforeDrag = false;
            this.activePlaySegment = null;
            if (this.segmentRafId) {
                cancelAnimationFrame(this.segmentRafId);
                this.segmentRafId = null;
            }
            this.currentTime = 0;
            const v = document.getElementById('hybridcut-video');
            if (v) {
                v._fellBackToStream = false;
                v._shouldAutoPlay = false;
            }
            const sc = document.getElementById('hybridcut-audio-sidecar');
            if (sc && sc.getAttribute('src')) {
                sc.pause();
                sc.removeAttribute('src');
                try { sc.load(); } catch (e) {}
            }
            this.hideFreezeCanvas();
        },

        endDrag() {
            if (this._dragAccurateTimer) {
                clearTimeout(this._dragAccurateTimer);
                this._dragAccurateTimer = null;
            }
            this._kfNextTarget = null;
            if (this._clickStreamTimer) {
                clearTimeout(this._clickStreamTimer);
                this._clickStreamTimer = null;
            }
            if (this.isDragging || this._pendingDrag) {
                this.isDragging = false;
                this._pendingDrag = false;
                const finalTime = this.currentTime;
                const video = document.getElementById('hybridcut-video');
                const endSrc = video ? (video.getAttribute('src') || video.src || '') : '';
                const endFramePreviews = endSrc.indexOf('/stream?') !== -1 ||
                    Boolean(video && video.dataset && video.dataset.scrubFrames === '1');
                if (this._dragMoved && endFramePreviews) {
                    // Frames still decoding for earlier drag positions would flash one after another
                    // on release. Drop them and fetch the release frame immediately instead of
                    // queueing it behind them.
                    this._minValidScrubSeq = (this._scrubSeq || 0) + 1;
                    this._frameLoading = false;
                    this._nextFrameTarget = null;
                    this._nextFrameAccurate = false;
                }
                const shouldResume = this._wasPlayingBeforeDrag;
                this._wasPlayingBeforeDrag = false;
                if (shouldResume && video) {
                    video._shouldAutoPlay = true;
                }
                this.smoothSeek(finalTime, true, true);
                if (shouldResume && video && video.paused && video.readyState >= 3 && !this._streamReloading) {
                    video._shouldAutoPlay = false;
                    video.play().catch(() => {});
                }
                if (video) video._pausedForScrub = false;
            }
            this.isPanning = false;
            this.panStart = null;
        },

        _clearSeekQueue(cancelFramePreview = false) {
            if (cancelFramePreview) {
                this._scrubSeq = (this._scrubSeq || 0) + 1;
                this._minValidScrubSeq = this._scrubSeq + 1;
                this._frameLoading = false;
                this._nextFrameTarget = null;
                this._nextFrameAccurate = false;
            }
            if (this._seekWatchdog) {
                clearTimeout(this._seekWatchdog);
                this._seekWatchdog = null;
            }
            if (this._nativeSeekBridgeTimer) {
                clearTimeout(this._nativeSeekBridgeTimer);
                this._nativeSeekBridgeTimer = null;
            }
            if (this._clickStreamTimer) {
                clearTimeout(this._clickStreamTimer);
                this._clickStreamTimer = null;
            }
            this._seekTo = undefined;
            this._lastScrubTarget = null;
            if (this._streamReloadTimer) {
                clearTimeout(this._streamReloadTimer);
                this._streamReloadTimer = null;
            }
        },

        togglePlay() {
            this.bindVideo();
            const v = document.getElementById('hybridcut-video');
            if (!v) return;
            this.activePlaySegment = null;
            if (this.segmentRafId) {
                cancelAnimationFrame(this.segmentRafId);
                this.segmentRafId = null;
            }
            if (v._audioCtx && v._audioCtx.state === 'suspended') {
                v._audioCtx.resume().catch(() => {});
            }

            const hadPendingStreamReload = Boolean(this._streamReloadTimer);
            this._clearPlayWatchdog();
            this._clearSeekQueue(false);

            const isActivelyPlaying = (!v.paused && !v.ended) || Boolean(v._shouldAutoPlay);
            if (!isActivelyPlaying) {
                const dur = this.getDuration();
                const src = v.getAttribute('src') || v.src || '';
                const isLiveStream = src.indexOf('/stream?') !== -1;
                let target = this.getCurrentTime();

                // Only wrap back to Frame 1 when the playhead is genuinely at the end of the timeline
                // (never when v.ended fired prematurely mid-stream).
                const atEndOfMedia = (dur > 0) ? (target >= dur - 0.15) : Boolean(v.ended);
                if (atEndOfMedia) {
                    target = 0;
                    this.currentTime = 0;
                    this.updateUiPlayhead(0, true);
                    if (window.__sendTimelineTimeUpdate) {
                        window.__sendTimelineTimeUpdate(0);
                    }
                }

                // Play Cuts Only: if starting playback inside an excluded gap (or after the last clip),
                // jump straight to the next kept clip (or wrap to the first kept clip).
                if (this._skipGapsEnabled && this._cutRanges && this._cutRanges.length > 0) {
                    const jumpTarget = this._resolveSkipGapsStart(target);
                    if (jumpTarget !== null) {
                        target = jumpTarget;
                        this.currentTime = jumpTarget;
                        this._lastGapJumpAt = Date.now();
                        this.updateUiPlayhead(jumpTarget, true);
                        this.checkPlayheadAutoScroll(jumpTarget);
                        if (window.__sendTimelineTimeUpdate) {
                            window.__sendTimelineTimeUpdate(jumpTarget);
                        }
                    }
                }

                if (isLiveStream) {
                    const streamPos = (this._streamOffset || 0) + (v.currentTime || 0);
                    const needsReload = hadPendingStreamReload ||
                        Boolean(v.error) ||
                        Boolean(v.ended) ||
                        Math.abs(streamPos - target) > 0.12;
                    this._pausedSince = 0;
                    if (needsReload) {
                        v._shouldAutoPlay = true;
                        if (window.__sendTimelinePlayback) {
                            window.__sendTimelinePlayback(true);
                        }
                        this.reloadStreamAt(target, true);
                        v.play().catch(() => {});
                    } else if (this._streamReloading || v.readyState < 2) {
                        v._shouldAutoPlay = true;
                        if (window.__sendTimelinePlayback) {
                            window.__sendTimelinePlayback(true);
                        }
                        v.play().catch(() => {});
                    } else {
                        v._shouldAutoPlay = false;
                        v.play().catch(() => {});
                    }
                } else {
                    if (typeof this._pendingSeek === 'number' && v.readyState >= 1) {
                        const ps = this._pendingSeek;
                        this._pendingSeek = null;
                        try { v.currentTime = ps; } catch (e) {}
                    } else if (v.readyState >= 1 && Math.abs((v.currentTime || 0) - target) > 0.15) {
                        try { v.currentTime = target; } catch (e) {}
                    }
                    const self = this;
                    this._nativePlayWatchdog = setTimeout(() => {
                        self._nativePlayWatchdog = null;
                        const curSrc = v.getAttribute('src') || v.src || '';
                        if (curSrc.indexOf('/file?') !== -1 && (!v.paused || v._shouldAutoPlay) && (v.readyState < 3 || v.seeking)) {
                            if (v._fallbackToLiveStream) {
                                v._shouldAutoPlay = true;
                                v._fallbackToLiveStream('native play() stalled >4s');
                            }
                        }
                    }, 4000);
                    if (v.readyState < 3) {
                        v._shouldAutoPlay = true;
                    }
                    this._pausedSince = 0;
                    v.play().catch(() => {});
                }
            } else {
                v._shouldAutoPlay = false;
                this._pausedSince = Date.now();
                v.pause();
                if (window.__sendTimelinePlayback) {
                    window.__sendTimelinePlayback(false);
                }
            }
        },

        setInitialSeek(targetTime) {
            const safeTime = Math.max(0, Number(targetTime) || 0);
            this.currentTime = safeTime;
            this._pendingSeek = safeTime;
            this.updateUiPlayhead(safeTime);
            this.checkPlayheadAutoScroll(safeTime);

            const video = document.getElementById('hybridcut-video');
            if (video) {
                const src = video.getAttribute('src') || video.src || '';
                if (video.readyState >= 1 || src.indexOf('/stream?') !== -1) {
                    this._performVideoSeek(video, safeTime, true);
                    this._pendingSeek = null;
                } else {
                    if (safeTime > 0) {
                        this._requestPreviewFrame(video, safeTime, true);
                    }
                    const onReady = () => {
                        if (this._pendingSeek === safeTime) {
                            this._performVideoSeek(video, safeTime, true);
                            this._pendingSeek = null;
                            this.updateUiPlayhead(safeTime);
                            this.checkPlayheadAutoScroll(safeTime);
                        }
                        video.removeEventListener('loadedmetadata', onReady);
                        video.removeEventListener('canplay', onReady);
                    };
                    video.addEventListener('loadedmetadata', onReady);
                    video.addEventListener('canplay', onReady);
                }
            }
        },

        init() {
            if (this._initialized) return;
            this._initialized = true;

            if (typeof window.__pendingProjectSeek === 'number') {
                this.setInitialSeek(window.__pendingProjectSeek);
            }

            // Global mouse move listener for dragging playhead & panning
            window.addEventListener('mousemove', (e) => {
                this.lastMouseX = e.clientX;

                // Safety guard: If mouse buttons are released, terminate any active or pending drag immediately!
                if ((this.isDragging || this._pendingDrag) && typeof e.buttons === 'number' && (e.buttons & 1) === 0) {
                    this.endDrag();
                    return;
                }

                if (this.isPanning) {
                    if (typeof e.buttons === 'number' && (e.buttons & 4) === 0 && (e.buttons & 1) === 0) {
                        this.isPanning = false;
                        this.panStart = null;
                        return;
                    }
                    if (this.panStart) {
                        const scrollContainer = document.getElementById('timeline-scroll-container');
                        if (scrollContainer) {
                            const dx = e.clientX - this.panStart.x;
                            scrollContainer.scrollLeft = this.panStart.scrollLeft - dx;
                        }
                    }
                    return;
                }

                if (this.isDragging) {
                    const time = this.getTimeFromClientX(e.clientX);
                    if (Math.abs(time - this.currentTime) > 1e-6) {
                        this._dragMoved = true;
                    }
                    this.smoothSeek(time, false, false);
                    this.checkEdgeAutoScroll(e.clientX);

                    const now = performance.now();
                    if (now - this._lastIpcTime > 200) {
                        this._lastIpcTime = now;
                        if (window.__sendTimelineTimeUpdate) {
                            window.__sendTimelineTimeUpdate(time);
                        }
                    }
                }
            }, { passive: false });

            // Global mouse up listeners on both window and document
            const onMouseUp = () => this.endDrag();
            window.addEventListener('mouseup', onMouseUp);
            document.addEventListener('mouseup', onMouseUp);
            window.addEventListener('pointerup', onMouseUp);
            document.addEventListener('pointercancel', onMouseUp);
            document.addEventListener('contextmenu', () => {
                if (this.isDragging || this._pendingDrag || this.isPanning) {
                    this.endDrag();
                }
            });

            // Delegate track mousedown (scrubbing & selecting)
            document.addEventListener('mousedown', (e) => {
                const track = e.target.closest('#timeline-track-container');
                if (!track) return;

                // Don't drag playhead if clicking interactive input or button
                if (e.target.closest('input, button')) {
                    return;
                }

                this.bindVideo();

                // Middle click or Alt+click: Pan timeline
                if (e.button === 1 || (e.button === 0 && e.altKey)) {
                    e.preventDefault();
                    this.isPanning = true;
                    const scrollContainer = document.getElementById('timeline-scroll-container');
                    this.panStart = {
                        x: e.clientX,
                        scrollLeft: scrollContainer ? scrollContainer.scrollLeft : 0
                    };
                    return;
                }

                // Primary click: start scrubbing immediately, and perform final seek on mouseup
                if (e.button === 0) {
                    e.preventDefault();
                    const video = document.getElementById('hybridcut-video');
                    const isPlaying = Boolean(video && !video.paused && !video.ended);
                    this._wasPlayingBeforeDrag = isPlaying;
                    if (isPlaying && video) {
                        // Temporary pause while the playhead is dragged; playback resumes on release,
                        // so the play button must keep showing "playing".
                        video._pausedForScrub = true;
                        video.pause();
                    }
                    this.isDragging = true;
                    this._dragMoved = false;
                    this._pendingDrag = false;
                    this._dragStartPos = { x: e.clientX, y: e.clientY };
                    this.lastMouseX = e.clientX;

                    const time = this.getTimeFromClientX(e.clientX);
                    this.smoothSeek(time, false, false);

                    // Check if clicked directly on a cut segment
                    const segEl = e.target.closest('[id^="segment-"]');
                    if (segEl) {
                        const segId = segEl.id.replace('segment-', '');
                        if (segId && segId !== this.activeSegmentId && window.__sendTimelineSelectSegment) {
                            this.activeSegmentId = segId;
                            if (window.__sendTimelineTimeUpdate) {
                                window.__sendTimelineTimeUpdate(time);
                            }
                            window.__sendTimelineSelectSegment(segId);
                        }
                    }
                }
            });

            // Double click on segment to play it in-to-out
            document.addEventListener('dblclick', (e) => {
                const segEl = e.target.closest('[id^="segment-"]');
                if (segEl && window.__sendTimelinePlaySegment) {
                    const segId = segEl.id.replace('segment-', '');
                    if (segId) {
                        window.__sendTimelinePlaySegment(segId);
                    }
                }
            });

            // Mouse wheel listener with playhead-centered zoom
            document.addEventListener('wheel', (e) => {
                const scrollContainer = e.target.closest('#timeline-scroll-container');
                if (!scrollContainer) return;

                if (e.ctrlKey) {
                    e.preventDefault();
                    const delta = e.deltaY < 0 ? 1 : -1;
                    const oldZoom = this.zoom;
                    const newZoom = Math.max(1, Math.min(20, Math.round(oldZoom + delta)));
                    if (newZoom !== oldZoom) {
                        this.setZoom(newZoom);
                        if (window.__sendTimelineZoom) {
                            window.__sendTimelineZoom(newZoom);
                        }
                    }
                } else {
                    const delta = Math.abs(e.deltaX) > Math.abs(e.deltaY) ? e.deltaX : e.deltaY;
                    scrollContainer.scrollLeft += delta;
                }
            }, { passive: false });

            window.addEventListener('keydown', (e) => {
                const tag = (document.activeElement && document.activeElement.tagName) || '';
                if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT') {
                    return; // Ignore shortcuts while editing inputs
                }
                // Nothing may change behind an open window.
                const app = document.getElementById('hc-app');
                if (app && app.dataset.windowOpen === '1') return;
                const key = e.key;
                // Ctrl/Alt combinations belong to the app (Ctrl+O opens a file, it doesn't set Out).
                if ((e.ctrlKey || e.metaKey || e.altKey) && !key.startsWith('Arrow')) {
                    return;
                }

                if (key === ' ' || key === 'k' || key === 'K') {
                    e.preventDefault();
                    this.togglePlay();
                } else if (key === 'ArrowLeft') {
                    e.preventDefault();
                    this.arrowShift = e.shiftKey;
                    if (!e.repeat) {
                        this.stopArrowScrub();
                        const dur = this.getDuration();
                        const baseStep = dur <= 30 ? 2 : 5;
                        const jumpSec = e.shiftKey ? baseStep * 2 : baseStep;
                        const nextTime = Math.max(0, this.currentTime - jumpSec);
                        this.smoothSeek(nextTime, true, true);
                        this.isHoldingArrow = e.key;
                        this.holdStartTimer = setTimeout(() => {
                            if (this.isHoldingArrow === e.key) {
                                this.startArrowScrubLoop();
                            }
                        }, 180);
                    } else {
                        this.isHoldingArrow = e.key;
                        if (!this.isScrubbing) this.startArrowScrubLoop();
                    }
                } else if (key === 'ArrowRight') {
                    e.preventDefault();
                    this.arrowShift = e.shiftKey;
                    if (!e.repeat) {
                        this.stopArrowScrub();
                        const dur = this.getDuration();
                        const baseStep = dur <= 30 ? 2 : 5;
                        const jumpSec = e.shiftKey ? baseStep * 2 : baseStep;
                        const nextTime = Math.min(this.getDuration(), this.currentTime + jumpSec);
                        this.smoothSeek(nextTime, true, true);
                        this.isHoldingArrow = e.key;
                        this.holdStartTimer = setTimeout(() => {
                            if (this.isHoldingArrow === e.key) {
                                this.startArrowScrubLoop();
                            }
                        }, 180);
                    } else {
                        this.isHoldingArrow = e.key;
                        if (!this.isScrubbing) this.startArrowScrubLoop();
                    }
                } else if (key === 'i' || key === 'I') {
                    e.preventDefault();
                    if (e.shiftKey) {
                        if (window.__sendTimelineJumpIn) window.__sendTimelineJumpIn();
                    } else {
                        if (window.__sendTimelineSetIn) window.__sendTimelineSetIn();
                    }
                } else if (key === 'o' || key === 'O') {
                    e.preventDefault();
                    if (e.shiftKey) {
                        if (window.__sendTimelineJumpOut) window.__sendTimelineJumpOut();
                    } else {
                        if (window.__sendTimelineSetOut) window.__sendTimelineSetOut();
                    }
                } else if (key === ',') {
                    e.preventDefault();
                    if (window.__sendTimelineStepFrame) window.__sendTimelineStepFrame(-1);
                } else if (key === '.') {
                    e.preventDefault();
                    if (window.__sendTimelineStepFrame) window.__sendTimelineStepFrame(1);
                } else if (key === 'j' || key === 'J') {
                    e.preventDefault();
                    if (window.__sendTimelineSeekRelative) window.__sendTimelineSeekRelative(-5.0);
                } else if (key === 'l' || key === 'L') {
                    e.preventDefault();
                    if (window.__sendTimelineSeekRelative) window.__sendTimelineSeekRelative(5.0);
                } else if (!e.ctrlKey && !e.metaKey && (key === '=' || key === '+')) {
                    e.preventDefault();
                    const z = timeline.zoom;
                    const next_z = Math.min(20, Math.round(z + 1));
                    timeline.setZoom(next_z);
                    if (window.__sendTimelineZoom) window.__sendTimelineZoom(next_z);
                } else if (!e.ctrlKey && !e.metaKey && (key === '-' || key === '_')) {
                    e.preventDefault();
                    const z = timeline.zoom;
                    const next_z = Math.max(1, Math.round(z - 1));
                    timeline.setZoom(next_z);
                    if (window.__sendTimelineZoom) window.__sendTimelineZoom(next_z);
                }
            });

            window.addEventListener('keyup', (e) => {
                if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') {
                    if (this.isHoldingArrow === e.key) {
                        this.stopArrowScrub();
                    }
                }
            });

            window.addEventListener('blur', () => {
                this.endDrag();
                this.stopArrowScrub();
            });

            // Watch for video element mount & canvas container (debounced & short-circuited when already bound)
            let bindRaf = null;
            const observer = new MutationObserver(() => {
                const v = document.getElementById('hybridcut-video');
                const c = document.getElementById('hybridcut-canvas-container');
                if (v && v._timelineBound && c && c._hasObserver) {
                    return;
                }
                if (bindRaf) return;
                bindRaf = requestAnimationFrame(() => {
                    bindRaf = null;
                    this.bindVideo();
                    this.bindVideoOrientation();
                });
            });
            if (document.body) {
                observer.observe(document.body, { childList: true, subtree: true });
            }

            this.bindVideo();
            this.bindVideoOrientation();
        },

        // Continuous arrow scrub loop running at ~28 updates/sec
        startArrowScrubLoop() {
            if (this.arrowRafId !== null) return;
            this.isScrubbing = true;
            this.lastScrubTick = performance.now();
            this.lastUiUpdate = performance.now();

            const self = this;
            const scrubStep = (now) => {
                const heldKey = self.isHoldingArrow;
                const video = document.getElementById('hybridcut-video');
                if (!heldKey || !video) {
                    self.stopArrowScrub();
                    return;
                }

                const dir = heldKey === 'ArrowRight' ? 1 : -1;
                const isShift = self.arrowShift;
                const dur = self.getDuration();
                const cur = self.currentTime;
                const minInterval = 35; // ~28 updates/sec

                if (now - self.lastScrubTick >= minInterval) {
                    self.lastScrubTick = now;

                    if (!video.seeking) {
                        const stepSeconds = isShift ? 0.4 : 0.15;
                        const nextTime = Math.max(0, Math.min(dur, cur + dir * stepSeconds));
                        self.currentTime = nextTime;
                        self.smoothSeek(nextTime, false, false);

                        if (now - self.lastUiUpdate > 40) {
                            self.lastUiUpdate = now;
                            self.updateUiPlayhead(nextTime);
                            self.throttleSendTime(nextTime);
                        }
                    }
                }

                self.arrowRafId = requestAnimationFrame(scrubStep);
            };

            this.arrowRafId = requestAnimationFrame(scrubStep);
        },

        stopArrowScrub() {
            if (this.isHoldingArrow !== null || this.isScrubbing) {
                this.activePlaySegment = null;
            }
            if (this.holdStartTimer) {
                clearTimeout(this.holdStartTimer);
                this.holdStartTimer = null;
            }
            if (this.arrowRafId !== null) {
                cancelAnimationFrame(this.arrowRafId);
                this.arrowRafId = null;
            }
            this.isHoldingArrow = null;

            if (this.isScrubbing) {
                this.isScrubbing = false;
                const rawTime = this.currentTime;
                const dur = this.getDuration();
                const fps = this.getFps ? this.getFps() : (this.fps || 30);
                const frameSec = 1 / fps;
                const snapped = Math.max(0, Math.min(dur, Math.round(rawTime / frameSec) * frameSec));
                this.currentTime = snapped;
                this.smoothSeek(snapped, true, true);
                this.updateUiPlayhead(snapped);
                this.throttleSendTime(snapped);
            }
        },

        bindVideoOrientation() {
            const c = document.getElementById('hybridcut-canvas-container');
            if (!c || c._hasObserver) return;
            c._hasObserver = true;

            const update = () => {
                const w = c.clientWidth;
                const h = c.clientHeight;
                if (w > 0 && h > 0) {
                    c.style.setProperty('--container-w', w + 'px');
                    c.style.setProperty('--container-h', h + 'px');
                }
            };

            update();

            if (window.ResizeObserver) {
                const ro = new ResizeObserver((entries) => {
                    for (let i = 0; i < entries.length; i++) {
                        const cr = entries[i].contentRect;
                        if (cr.width > 0 && cr.height > 0) {
                            c.style.setProperty('--container-w', cr.width + 'px');
                            c.style.setProperty('--container-h', cr.height + 'px');
                        }
                    }
                });
                ro.observe(c);
            }
            window.addEventListener('resize', update);
        },

        activePlaySegment: null,
        segmentRafId: null,
        _skipGapsEnabled: false,
        _cutRanges: [],
        _lastGapJumpAt: 0,

        _normalizeCutRanges(rawRanges) {
            if (!Array.isArray(rawRanges) || rawRanges.length === 0) return [];
            const valid = [];
            for (let i = 0; i < rawRanges.length; i++) {
                const pair = rawRanges[i];
                if (!pair || pair.length < 2) continue;
                const s = Number(pair[0]);
                const e = Number(pair[1]);
                if (Number.isFinite(s) && Number.isFinite(e) && e > s + 0.01) {
                    valid.push({ start: Math.max(0, s), end: e });
                }
            }
            if (valid.length === 0) return [];
            valid.sort((a, b) => a.start - b.start);
            const merged = [valid[0]];
            for (let i = 1; i < valid.length; i++) {
                const prev = merged[merged.length - 1];
                const cur = valid[i];
                if (cur.start <= prev.end + 0.04) {
                    if (cur.end > prev.end) prev.end = cur.end;
                } else {
                    merged.push(cur);
                }
            }
            return merged;
        },

        setSkipGaps(enabled, rawRanges) {
            this._skipGapsEnabled = Boolean(enabled);
            this._cutRanges = this._normalizeCutRanges(rawRanges);
        },

        _resolveSkipGapsStart(t) {
            const ranges = this._cutRanges;
            if (!this._skipGapsEnabled || !ranges || ranges.length === 0) return null;
            for (let i = 0; i < ranges.length; i++) {
                const r = ranges[i];
                if (t >= r.start - 0.04 && t < r.end - 0.04) {
                    return null;
                }
            }
            for (let i = 0; i < ranges.length; i++) {
                if (ranges[i].start >= t - 0.04) {
                    return ranges[i].start;
                }
            }
            return ranges[0].start;
        },

        _handleSkipGapsPlayback(video, t) {
            const ranges = this._cutRanges;
            if (!this._skipGapsEnabled || !ranges || ranges.length === 0) return false;
            if (this.activePlaySegment || video.paused || video.ended) return false;
            const now = Date.now();
            if (now - (this._lastGapJumpAt || 0) < 180) return false;

            for (let i = 0; i < ranges.length; i++) {
                const r = ranges[i];
                if (t >= r.start - 0.06 && t < r.end - 0.025) {
                    return false;
                }
            }

            let nextRange = null;
            for (let i = 0; i < ranges.length; i++) {
                if (ranges[i].start > t - 0.025) {
                    nextRange = ranges[i];
                    break;
                }
            }

            this._lastGapJumpAt = now;
            if (nextRange) {
                this.currentTime = nextRange.start;
                video._shouldAutoPlay = true;
                this._performVideoSeek(video, nextRange.start, true);
                this.updateUiPlayhead(nextRange.start, true);
                this.checkPlayheadAutoScroll(nextRange.start);
                this.throttleSendTime(nextRange.start);
                if (video.paused) {
                    video.play().catch(() => {});
                }
                return true;
            }

            // Reached the end of the final kept clip: pause cleanly at its Out point.
            const lastEnd = ranges[ranges.length - 1].end;
            video._shouldAutoPlay = false;
            video.pause();
            this.currentTime = lastEnd;
            this._performVideoSeek(video, lastEnd, true);
            this.updateUiPlayhead(lastEnd, true);
            this.checkPlayheadAutoScroll(lastEnd);
            this.throttleSendTime(lastEnd);
            if (window.__sendTimelinePlayback) {
                window.__sendTimelinePlayback(false);
            }
            return true;
        },

        playClipSegment(start, end, segmentId) {
            this.bindVideo();
            const video = document.getElementById('hybridcut-video');
            if (!video) return;

            const token = Date.now();
            const segStart = Number(start);
            const segEnd = Number(end);
            this.activePlaySegment = { start: segStart, end: segEnd, segmentId: String(segmentId), token: token };

            if (this.segmentRafId) {
                cancelAnimationFrame(this.segmentRafId);
                this.segmentRafId = null;
            }

            this._clearPlayWatchdog();
            this._clearSeekQueue(false);
            this.currentTime = segStart;
            video._shouldAutoPlay = true;
            this._performVideoSeek(video, segStart, true);
            this.updateUiPlayhead(segStart, true);
            this.checkPlayheadAutoScroll(segStart);
            this.throttleSendTime(segStart);

            const self = this;
            const curSrc = video.getAttribute('src') || video.src || '';
            if (curSrc.indexOf('/file?') !== -1) {
                this._nativePlayWatchdog = setTimeout(() => {
                    self._nativePlayWatchdog = null;
                    const s = video.getAttribute('src') || video.src || '';
                    if (s.indexOf('/file?') !== -1 && (!video.paused || video._shouldAutoPlay) && (video.readyState < 3 || video.seeking)) {
                        if (video._fallbackToLiveStream) {
                            video._shouldAutoPlay = true;
                            video._fallbackToLiveStream('segment play() stalled >4s');
                        }
                    }
                }, 4000);
            }

            const stopAtEnd = () => {
                if (!video || !self.activePlaySegment || self.activePlaySegment.token !== token) return false;
                const curTime = (self._streamOffset || 0) + video.currentTime;
                if (curTime >= self.activePlaySegment.end) {
                    const endTime = self.activePlaySegment.end;
                    self.activePlaySegment = null;
                    if (self.segmentRafId) {
                        cancelAnimationFrame(self.segmentRafId);
                        self.segmentRafId = null;
                    }
                    video._shouldAutoPlay = false;
                    video.pause();
                    self._performVideoSeek(video, endTime, true);
                    self.updateUiPlayhead(endTime, true);
                    self.checkPlayheadAutoScroll(endTime);
                    self.throttleSendTime(endTime);
                    if (window.__sendTimelinePlayback) {
                        window.__sendTimelinePlayback(false);
                    }
                    return true;
                }
                return false;
            };

            const loop = () => {
                if (stopAtEnd()) return;
                if (!video.paused) {
                    self.segmentRafId = requestAnimationFrame(loop);
                }
            };
            this._checkSegmentEnd = loop;

            self.segmentRafId = requestAnimationFrame(loop);

            const playPromise = video.play();
            if (playPromise && typeof playPromise.then === 'function') {
                playPromise.then(() => {
                    if (window.__sendTimelinePlayback) {
                        window.__sendTimelinePlayback(true);
                    }
                    if (self.activePlaySegment && self.activePlaySegment.token === token) {
                        if (!self.segmentRafId) {
                            self.segmentRafId = requestAnimationFrame(loop);
                        }
                    }
                }).catch(() => {
                    if (video._shouldAutoPlay && self._streamReloading) {
                        return;
                    }
                    if (self.activePlaySegment && self.activePlaySegment.token === token) {
                        self.activePlaySegment = null;
                    }
                    if (window.__sendTimelinePlayback) {
                        window.__sendTimelinePlayback(false);
                    }
                });
            }
        },

        getDuration() {
            const track = document.getElementById('timeline-track-container');
            if (track && track.dataset && track.dataset.duration) {
                const trackDur = parseFloat(track.dataset.duration);
                if (!isNaN(trackDur) && trackDur > 0) {
                    this.duration = trackDur;
                    return trackDur;
                }
            }

            if (typeof this.duration === 'number' && !isNaN(this.duration) && this.duration > 0) {
                return this.duration;
            }

            const video = document.getElementById('hybridcut-video');
            if (video && typeof video.duration === 'number' && !isNaN(video.duration) && isFinite(video.duration) && video.duration > 0) {
                this.duration = video.duration;
                return video.duration;
            }

            return 1;
        },

        getFps() {
            const track = document.getElementById('timeline-track-container');
            if (track && track.dataset && track.dataset.fps) {
                const trackFps = parseFloat(track.dataset.fps);
                if (!isNaN(trackFps) && trackFps > 0) {
                    this.fps = trackFps;
                    return trackFps;
                }
            }
            return (typeof this.fps === 'number' && this.fps > 0) ? this.fps : 30;
        },

        bindVideo() {
            const video = document.getElementById('hybridcut-video');
            if (!video) return;

            const self = this;
            const updateDuration = () => {
                const track = document.getElementById('timeline-track-container');
                if (track && track.dataset && track.dataset.duration) {
                    const trackDur = parseFloat(track.dataset.duration);
                    if (!isNaN(trackDur) && trackDur > 0) {
                        self.duration = trackDur;
                        return;
                    }
                }
                if (typeof self.duration === 'number' && !isNaN(self.duration) && self.duration > 0) {
                    return;
                }
                if (video && typeof video.duration === 'number' && !isNaN(video.duration) && isFinite(video.duration) && video.duration > 0) {
                    self.duration = video.duration;
                }
            };
            updateDuration();

            if (video._timelineBound) return;
            video._timelineBound = true;
            if (video.paused) {
                self._pausedSince = Date.now();
            }

            const currentSrc = video.getAttribute('src') || video.src || '';
            if (currentSrc.indexOf('/stream?') === -1) {
                self._streamOffset = 0;
            } else {
                self._streamRate = self._playbackRate || video.playbackRate || 1.0;
            }

            // opts.noCapture: don't snapshot the current native frame to cover the switch (used when
            // that frame is the problem, e.g. black), show the exact ffmpeg frame instead.
            const fallbackToLiveStream = (reason, opts) => {
                if (!video || video._fellBackToStream) return false;
                const src = video.getAttribute('src') || video.src || '';
                if (src.indexOf('/file?') === -1 && !src.startsWith('file:')) return false;
                const filePath = video.dataset ? video.dataset.filePath : '';
                const port = (video.dataset && video.dataset.port) ? video.dataset.port : '41789';
                const hasAudio = (video.dataset && video.dataset.hasAudio) ? video.dataset.hasAudio : '1';
                if (!filePath) return false;

                const wasPlaying = (!video.paused && !video.ended) || Boolean(video._shouldAutoPlay);
                self._clearPlayWatchdog();
                self._clearSeekQueue(false);
                const noCapture = Boolean(opts && opts.noCapture);
                if (noCapture) {
                    self.hideFreezeCanvas();
                } else {
                    self.captureVideoToFreezeCanvas(video);
                }

                video._fellBackToStream = true;
                if (video.dataset && video.dataset.audioSidecar === '1') {
                    if (video._stopAudioSidecar) video._stopAudioSidecar();
                    video.dataset.audioSidecar = '0';
                    video.muted = Boolean(video._sidecarMuted);
                    if (typeof video._sidecarVolume === 'number') video.volume = video._sidecarVolume;
                }
                if (wasPlaying) {
                    video._shouldAutoPlay = true;
                    self._pausedSince = 0;
                } else {
                    self._pausedSince = Date.now();
                }
                console.warn('[HybridCut Player] Switching from /file to /stream (' + reason + ')');
                const savedTime = self.currentTime || 0;
                self._streamOffset = savedTime > 0.05 ? savedTime : 0;
                const token = ++self._streamLoadToken;
                video._activeStreamToken = token;
                self._streamReady = false;
                self._streamReloading = true;

                const rate = self._playbackRate || video.playbackRate || 1.0;
                self._streamRate = rate;
                const hasVideo = (video.dataset && video.dataset.hasVideo === 'false') ? '0' : '1';
                let streamUrl = 'http://127.0.0.1:' + port + '/stream?path=' + encodeURIComponent(filePath) + '&video=' + hasVideo + '&audio=' + hasAudio + '&rate=' + rate.toFixed(2);
                const fbTrack = parseInt((video.dataset && video.dataset.audioTrack) || '0', 10) || 0;
                if (fbTrack > 0) streamUrl += '&atrack=' + fbTrack;
                if (self._streamOffset > 0) {
                    streamUrl += '&start=' + self._streamOffset.toFixed(3);
                }
                video.src = streamUrl;
                video.load();
                try {
                    video.defaultPlaybackRate = rate;
                    video.playbackRate = rate;
                } catch (e) {}
                if (wasPlaying) {
                    video.play().catch(() => {});
                } else if (self._streamOffset > 0 || noCapture) {
                    self._requestPreviewFrame(video, savedTime, true);
                }
                return true;
            };
            video._fallbackToLiveStream = fallbackToLiveStream;

            // Some files decode to black frames in the native player without raising an error. Once
            // per file, compare the first native frame with the opening picture ffmpeg made (taken at
            // the start): picture there but pure black natively -> play this file through the stream.
            const nativeFrameMean = (el, w, h) => {
                const c = document.createElement('canvas');
                c.width = 32;
                c.height = 18;
                const ctx = c.getContext('2d');
                ctx.drawImage(el, 0, 0, 32, 18);
                const d = ctx.getImageData(0, 0, 32, 18).data;
                let sum = 0;
                for (let i = 0; i < d.length; i += 4) sum += d[i] + d[i + 1] + d[i + 2];
                return sum / (32 * 18 * 3);
            };
            const finishBlackCheck = (revealNative) => {
                video._blackCheckPending = false;
                if (revealNative && canRevealLoadedVideo()) {
                    self.hideInitialPoster();
                }
            };
            const checkNativeBlack = () => {
                if (video._blackChecked) return;
                const src = video.getAttribute('src') || video.src || '';
                if (src.indexOf('/file?') === -1 || !(video.dataset && video.dataset.hasVideo === 'true')) {
                    video._blackChecked = true;
                    finishBlackCheck(false);
                    return;
                }
                if (!video.videoWidth || video.readyState < 2) return; // not decoded yet, checked again later
                const poster = document.getElementById('hybridcut-initial-poster');
                // Only at the start, where the opening picture was taken.
                const atStart = (video.currentTime || 0) <= 0.5 && (self.currentTime || 0) <= 0.5 &&
                    typeof self._pendingSeek !== 'number' && typeof window.__pendingProjectSeek !== 'number';
                if (!atStart || !poster || !poster.complete || !poster.naturalWidth) {
                    video._blackChecked = true;
                    finishBlackCheck(true);
                    return;
                }
                video._blackChecked = true;
                try {
                    const posterMean = nativeFrameMean(poster);
                    const videoMean = nativeFrameMean(video);
                    if (posterMean > 20 && videoMean < 2) {
                        console.warn('[HybridCut Player] Native frames are black (' + videoMean.toFixed(1) + ' vs ' + posterMean.toFixed(1) + ')');
                        // The opening picture stays up until the exact ffmpeg frame replaces it.
                        video._blackCheckPending = false;
                        fallbackToLiveStream('native frames are black', { noCapture: true });
                        return;
                    }
                } catch (e) {}
                finishBlackCheck(true);
            };
            const scheduleNativeBlackCheck = () => {
                if (video._blackChecked) return;
                // Wait for a frame the native player actually presented.
                if (typeof video.requestVideoFrameCallback === 'function') {
                    video.requestVideoFrameCallback(() => checkNativeBlack());
                    setTimeout(checkNativeBlack, 1500);
                } else {
                    setTimeout(checkNativeBlack, 300);
                }
            };
            video.addEventListener('loadeddata', scheduleNativeBlackCheck);
            video.addEventListener('playing', scheduleNativeBlackCheck);
            {
                const src0 = video.getAttribute('src') || video.src || '';
                video._blackCheckPending = src0.indexOf('/file?') !== -1 &&
                    Boolean(video.dataset && video.dataset.hasVideo === 'true') &&
                    Boolean(document.getElementById('hybridcut-initial-poster'));
                if (video._blackCheckPending) {
                    // Never hold the opening picture for long if the check can't run.
                    setTimeout(() => {
                        if (video._blackCheckPending) {
                            checkNativeBlack();
                            if (video._blackCheckPending) {
                                video._blackChecked = true;
                                finishBlackCheck(true);
                            }
                        }
                    }, 3000);
                }
            }

            // Audio sidecar: the picture plays natively from the file, but its
            // audio codec (AC3 / E-AC3 / DTS...) isn't supported, so ffmpeg streams just the audio
            // into a hidden <audio> element kept in sync with the video while playing.
            const sidecarActive = () => video.dataset && video.dataset.audioSidecar === '1' &&
                (video.getAttribute('src') || video.src || '').indexOf('/file?') !== -1;
            const getSidecar = () => {
                let a = document.getElementById('hybridcut-audio-sidecar');
                if (!a) {
                    a = document.createElement('audio');
                    a.id = 'hybridcut-audio-sidecar';
                    a.crossOrigin = 'anonymous';
                    a.preload = 'auto';
                    a.style.display = 'none';
                    document.body.appendChild(a);
                    // Route it through the player's stereo repair if one is active.
                    if (window.__hcApplyAudioRepair) window.__hcApplyAudioRepair();
                }
                return a;
            };
            const stopSidecar = () => {
                const a = document.getElementById('hybridcut-audio-sidecar');
                if (a && a._owner && a._owner !== video) return; // belongs to a newer file
                if (a) {
                    if (a._startTimer) { clearTimeout(a._startTimer); a._startTimer = null; }
                    a.oncanplay = null;
                }
                if (a && a.getAttribute('src')) {
                    a.pause();
                    a.removeAttribute('src');
                    try { a.load(); } catch (e) {}
                }
            };
            // ffmpeg needs a moment before audio flows, so the stream starts a little *ahead* of the
            // picture and is held until the video reaches that point -> audio and picture start together.
            let sidecarLead = 0.6;
            const startSidecar = () => {
                if (!sidecarActive()) return;
                const filePath = video.dataset.filePath || '';
                const port = video.dataset.port || '41789';
                if (!filePath) return;
                const a = getSidecar();
                const rate = video.playbackRate || 1.0;
                const t = (video.currentTime || 0) + sidecarLead * rate;
                a.pause();
                if (a._startTimer) { clearTimeout(a._startTimer); a._startTimer = null; }
                a._offset = t;
                a._owner = video;
                a.src = 'http://127.0.0.1:' + port + '/stream?path=' + encodeURIComponent(filePath) +
                    '&video=0&audio=1&rate=' + rate.toFixed(2) + '&start=' + t.toFixed(3) +
                    '&atrack=' + (parseInt((video.dataset && video.dataset.audioTrack) || '0', 10) || 0) + '&_t=' + Date.now();
                a.volume = (typeof video._sidecarVolume === 'number') ? video._sidecarVolume : 1.0;
                a.muted = Boolean(video._sidecarMuted);
                a.defaultPlaybackRate = rate;
                a.playbackRate = rate;
                a.oncanplay = () => {
                    a.oncanplay = null;
                    if (a._owner !== video || video.paused || video.seeking) return;
                    const waitSec = (a._offset - video.currentTime) / (video.playbackRate || 1.0);
                    if (waitSec >= 0) {
                        a._startTimer = setTimeout(() => {
                            a._startTimer = null;
                            if (a._owner === video && !video.paused && !video.seeking) a.play().catch(() => {});
                        }, waitSec * 1000);
                    } else if (waitSec > -0.25) {
                        a.play().catch(() => {}); // slightly late: drift correction catches up
                    } else {
                        sidecarLead = Math.min(3.0, sidecarLead + 0.6); // ffmpeg slower here: start further ahead
                        startSidecar();
                    }
                };
            };
            video._stopAudioSidecar = stopSidecar;
            video._startAudioSidecar = startSidecar;
            video.addEventListener('playing', () => {
                if (!sidecarActive()) return;
                video.muted = true;
                startSidecar();
            });
            video.addEventListener('pause', stopSidecar);
            video.addEventListener('ended', stopSidecar);
            video.addEventListener('seeking', stopSidecar);
            video.addEventListener('ratechange', () => {
                const a = document.getElementById('hybridcut-audio-sidecar');
                if (a && a.getAttribute('src') && !video.paused) startSidecar();
            });
            // Keep audio locked to the picture: small drift is corrected by nudging the audio speed,
            // large drift restarts it at the video position.
            const sidecarSync = setInterval(() => {
                if (!video.isConnected || document.getElementById('hybridcut-video') !== video) {
                    clearInterval(sidecarSync); // this <video> was replaced by a new file
                    return;
                }
                const a = document.getElementById('hybridcut-audio-sidecar');
                if (!a || !a.getAttribute('src') || a._owner !== video || !sidecarActive()) return;
                if (video.paused || video.ended || video.seeking) {
                    stopSidecar();
                    return;
                }
                if (a.paused || a.readyState < 3) return; // waiting for its start point
                const base = video.playbackRate || 1.0;
                const drift = (a._offset + a.currentTime) - video.currentTime; // + = audio ahead
                if (Math.abs(drift) > 1.0) {
                    startSidecar();
                } else if (drift < -0.05) {
                    a.playbackRate = base * 1.08;
                } else if (drift > 0.05) {
                    a.playbackRate = base * 0.93;
                } else if (a.playbackRate !== base) {
                    a.playbackRate = base;
                }
            }, 150);

            const canRevealLoadedVideo = () => {
                if (self.isDragging || self.isScrubbing || self._streamReloadTimer) return false;
                if (typeof self._pendingSeek === 'number' || typeof window.__pendingProjectSeek === 'number') return false;
                if (video.readyState < 2) return false;
                const hasVideoTrack = !(video.dataset && video.dataset.hasVideo === 'false');
                if (hasVideoTrack && video.videoWidth === 0) return false;
                const src = video.getAttribute('src') || video.src || '';
                if (src.indexOf('/stream?') !== -1) {
                    if (typeof video._activeStreamToken === 'number' && video._activeStreamToken !== self._streamLoadToken) {
                        return false;
                    }
                    const pos = (self._streamOffset || 0) + (video.currentTime || 0);
                    if (video.paused && Math.abs(pos - (self.currentTime || 0)) > 0.08) {
                        return false;
                    }
                    // Paused: keep the sharp exact frame on screen. The re-encoded stream is lower
                    // quality, so it only takes over when playback starts ('playing' hides the canvas).
                    const fc = document.getElementById('hybridcut-freeze-canvas');
                    if (video.paused && !video._shouldAutoPlay && fc && fc.style.display === 'block') {
                        return false;
                    }
                } else if (video.seeking) {
                    return false;
                }
                return true;
            };

            const applyInitialSeek = () => {
                let target = null;
                if (typeof self._pendingSeek === 'number') {
                    target = self._pendingSeek;
                    self._pendingSeek = null;
                } else if (typeof window.__pendingProjectSeek === 'number') {
                    target = window.__pendingProjectSeek;
                    window.__pendingProjectSeek = null;
                }
                if (target !== null && target >= 0) {
                    self._performVideoSeek(video, target, true);
                    self.updateUiPlayhead(target, true);
                    self.checkPlayheadAutoScroll(target);
                }
            };

            video.addEventListener('loadeddata', () => {
                if (typeof video._activeStreamToken !== 'number' || video._activeStreamToken === self._streamLoadToken) {
                    self._streamReady = true;
                    self._streamReloading = false;
                }
                if (canRevealLoadedVideo()) {
                    self.hideFreezeCanvas();
                    self.hideInitialPoster();
                }
                self.handleSeeked();
            });

            video.addEventListener('canplay', () => {
                if (typeof video._activeStreamToken !== 'number' || video._activeStreamToken === self._streamLoadToken) {
                    self._streamReady = true;
                    self._streamReloading = false;
                }
                updateDuration();
                applyInitialSeek();

                if (canRevealLoadedVideo()) {
                    self.hideFreezeCanvas();
                    self.hideInitialPoster();
                }

                if (video._shouldAutoPlay && !self.isDragging) {
                    video._shouldAutoPlay = false;
                    video.play().catch(() => {});
                }
                self.handleSeeked();
            });
            video.addEventListener('playing', () => {
                self._pausedSince = 0;
                self._clearPlayWatchdog();
                self._minValidScrubSeq = (self._scrubSeq || 0) + 1;
                self._nextFrameTarget = null;
                if (self._playbackRate && Math.abs((video.playbackRate || 1.0) - self._playbackRate) > 0.01) {
                    try { video.playbackRate = self._playbackRate; } catch (e) {}
                }
                if (!self.isDragging && !self.isScrubbing) {
                    self._streamReady = true;
                    self._streamReloading = false;
                    self.hideFreezeCanvas();
                    self.hideInitialPoster();
                }
                self.handleSeeked();
            });
            video.addEventListener('loadedmetadata', () => {
                if (video.dataset && video.dataset.hasVideo === 'true' && video.videoWidth === 0) {
                    if (fallbackToLiveStream('video track not decoded natively (videoWidth=0)')) {
                        return;
                    }
                }
                updateDuration();
                applyInitialSeek();
            });
            video.addEventListener('error', () => {
                if (!self.isDragging && !self.isScrubbing && !self._streamReloading) {
                    self.hideFreezeCanvas();
                }
                fallbackToLiveStream('HTMLMediaElement decode error');
            });
            video.addEventListener('durationchange', updateDuration);
            if (video.readyState >= 1) {
                updateDuration();
                applyInitialSeek();
            }

            // Hook up SmoothSeek seeked callback
            video.addEventListener('seeked', () => {
                if (self._nativeSeekBridgeTimer) {
                    clearTimeout(self._nativeSeekBridgeTimer);
                    self._nativeSeekBridgeTimer = null;
                }
                const src = video.getAttribute('src') || video.src || '';
                if (src.indexOf('/stream?') === -1) {
                    if (!video.seeking) self._nativeSeekTarget = null;
                    if (!video.seeking && video.readyState >= 2) {
                        self._minValidScrubSeq = (self._scrubSeq || 0) + 1;
                        self._nextFrameTarget = null;
                        self.hideFreezeCanvas();
                        self.hideInitialPoster();
                    }
                } else if (canRevealLoadedVideo()) {
                    self.hideFreezeCanvas();
                    self.hideInitialPoster();
                }
                self.handleSeeked();
            });

            video.addEventListener('timeupdate', () => {
                if (this.isDragging || this.isScrubbing) return;
                if (video.seeking) return;
                if (this._seekTo !== undefined) return;
                if (this._streamReloading || this._streamReloadTimer || this._nativeSeekBridgeTimer) return;
                if (typeof this._pendingSeek === 'number' || typeof window.__pendingProjectSeek === 'number') {
                    return;
                }
                if (!video.paused && !video.ended && video.readyState >= 2) {
                    this.hideFreezeCanvas();
                    this.hideInitialPoster();
                }

                // During active playback, the 60fps requestAnimationFrame loop drives the playhead smoothly
                if (!video.paused && !video.ended) return;

                const t = (this._streamOffset || 0) + video.currentTime;
                if (this.currentTime > 0.05 && video.currentTime === 0 && !video.ended && (this._streamOffset || 0) === 0) {
                    return;
                }
                // While paused (and not at EOF), timeline.currentTime is authoritative; ignore stale element timestamps
                if (video.paused && !video.ended && Math.abs(t - this.currentTime) > 0.05) {
                    return;
                }
                // Paused on the tiny frame-exact nudge (_nativeSeekTime): keep the exact frame time.
                if (video.paused && !video.ended && Math.abs(t - this.currentTime) < 0.0025) {
                    return;
                }

                if (this.activePlaySegment && t >= this.activePlaySegment.end) {
                    const endTime = this.activePlaySegment.end;
                    this.activePlaySegment = null;
                    if (this.segmentRafId) {
                        cancelAnimationFrame(this.segmentRafId);
                        this.segmentRafId = null;
                    }
                    video._shouldAutoPlay = false;
                    video.pause();
                    this._performVideoSeek(video, endTime, true);
                    this.updateUiPlayhead(endTime, true);
                    this.checkPlayheadAutoScroll(endTime);
                    this.throttleSendTime(endTime);
                    if (window.__sendTimelinePlayback) {
                        window.__sendTimelinePlayback(false);
                    }
                    return;
                }

                if (this._handleSkipGapsPlayback(video, t)) {
                    return;
                }

                this.updateUiPlayhead(t);
                this.checkPlayheadAutoScroll(t);
                this.throttleSendTime(t);
            });

            let playbackRafId = null;
            const updatePlaybackPlayhead = () => {
                if (!video.paused && !video.ended) {
                    if (!self.isDragging && !self.isScrubbing && !video.seeking && !self._streamReloading && !self._streamReloadTimer && self._seekTo === undefined) {
                        const t = (self._streamOffset || 0) + video.currentTime;
                        if (!(self.currentTime > 0.05 && video.currentTime === 0 && !video.ended && (self._streamOffset || 0) === 0)) {
                            // Monotonic guard: ensure playhead advances smoothly without backward micro-jitter
                            if (t >= self.currentTime || (self.currentTime - t) > 0.5) {
                                if (self.activePlaySegment && t >= self.activePlaySegment.end) {
                                    const endTime = self.activePlaySegment.end;
                                    self.activePlaySegment = null;
                                    if (self.segmentRafId) {
                                        cancelAnimationFrame(self.segmentRafId);
                                        self.segmentRafId = null;
                                    }
                                    video._shouldAutoPlay = false;
                                    video.pause();
                                    self._performVideoSeek(video, endTime, true);
                                    self.updateUiPlayhead(endTime, true);
                                    self.checkPlayheadAutoScroll(endTime);
                                    self.throttleSendTime(endTime);
                                    if (window.__sendTimelinePlayback) {
                                        window.__sendTimelinePlayback(false);
                                    }
                                    playbackRafId = null;
                                    return;
                                }

                                if (self._handleSkipGapsPlayback(video, t)) {
                                    playbackRafId = requestAnimationFrame(updatePlaybackPlayhead);
                                    return;
                                }

                                self.updateUiPlayhead(t);
                                self.checkPlayheadAutoScroll(t);
                                self.throttleSendTime(t);
                            }
                        }
                    }
                    playbackRafId = requestAnimationFrame(updatePlaybackPlayhead);
                } else {
                    playbackRafId = null;
                }
            };

            video.addEventListener('ended', () => {
                this._clearPlayWatchdog();
                if (playbackRafId) {
                    cancelAnimationFrame(playbackRafId);
                    playbackRafId = null;
                }
                const endedTime = this.getCurrentTime();
                const dur = this.getDuration();
                const src = video.getAttribute('src') || video.src || '';
                const isLiveStream = src.indexOf('/stream?') !== -1;
                const stopBoundary = (this.activePlaySegment && typeof this.activePlaySegment.end === 'number')
                    ? Math.min(dur, this.activePlaySegment.end)
                    : dur;

                // Safety net: if a live fMP4 stream connection ever closes early before reaching
                // the real end of media (or clip segment end), seamlessly continue from endedTime.
                if (isLiveStream &&
                    !this.isDragging &&
                    !this.isScrubbing &&
                    stopBoundary > 1.0 &&
                    (stopBoundary - endedTime) > 0.75) {
                    const now = Date.now();
                    if (!this._lastAutoResumeTime ||
                        (now - this._lastAutoResumeTime) > 1500 ||
                        Math.abs(endedTime - (this._lastAutoResumePos || 0)) > 0.5) {
                        this._lastAutoResumeTime = now;
                        this._lastAutoResumePos = endedTime;
                        video._shouldAutoPlay = true;
                        this.reloadStreamAt(endedTime, true);
                        video.play().catch(() => {});
                        return;
                    }
                }

                this._pausedSince = Date.now();
                this.activePlaySegment = null;
                if (this.segmentRafId) {
                    cancelAnimationFrame(this.segmentRafId);
                    this.segmentRafId = null;
                }
                this.lastSentTime = endedTime;
                this.lastSentTimestamp = Date.now();
                if (window.__sendTimelineTimeUpdate) {
                    window.__sendTimelineTimeUpdate(endedTime);
                }
                if (window.__sendTimelinePlayback) {
                    window.__sendTimelinePlayback(false);
                }
            });

            video.addEventListener('pause', () => {
                if (video._shouldAutoPlay || video._pausedForScrub) {
                    return; // Transient pause (stream reload, or playhead drag that resumes on release)
                }
                this._pausedSince = Date.now();
                this._clearPlayWatchdog();
                if (playbackRafId) {
                    cancelAnimationFrame(playbackRafId);
                    playbackRafId = null;
                }
                if (this.segmentRafId) {
                    cancelAnimationFrame(this.segmentRafId);
                    this.segmentRafId = null;
                }
                const pausedTime = this.getCurrentTime();
                // WebKitGTK stops a frame or two after the time it reports: go back to the frame that
                // the playhead shows.
                if (/Linux/.test(navigator.userAgent) && (video.getAttribute('src') || '').indexOf('/file?') !== -1) {
                    const fps = this.getFps();
                    const shown = Math.round(pausedTime * fps) / fps;
                    try {
                        this._nativeSeekTarget = shown;
                        video.currentTime = this._nativeSeekTime(shown);
                    } catch (e) {}
                }
                this.lastSentTime = pausedTime;
                this.lastSentTimestamp = Date.now();
                if (window.__sendTimelineTimeUpdate) {
                    window.__sendTimelineTimeUpdate(pausedTime);
                }
                if (window.__sendTimelinePlayback) {
                    window.__sendTimelinePlayback(false);
                }
            });

            video.addEventListener('play', () => {
                this._pausedSince = 0;
                this._clearSeekQueue(false);
                if (window.__sendTimelinePlayback) {
                    window.__sendTimelinePlayback(true);
                }
                if (playbackRafId) cancelAnimationFrame(playbackRafId);
                playbackRafId = requestAnimationFrame(updatePlaybackPlayhead);
                if (this.activePlaySegment && this._checkSegmentEnd) {
                    if (this.segmentRafId) cancelAnimationFrame(this.segmentRafId);
                    this.segmentRafId = requestAnimationFrame(this._checkSegmentEnd);
                }
            });
        },

        getTimeFromClientX(clientX) {
            const container = document.getElementById('timeline-track-container');
            if (!container) return 0;
            const rect = container.getBoundingClientRect();
            const x = Math.max(0, Math.min(rect.width, clientX - rect.left));
            const pct = rect.width > 0 ? (x / rect.width) : 0;
            const dur = this.getDuration();
            let time = pct * dur;

            const fps = this.getFps();
            const frameSec = 1 / fps;
            time = Math.round(time / frameSec) * frameSec;
            return Math.max(0, Math.min(dur, time));
        },

        reloadStreamAt(targetSec, forceReload = false) {
            const v = document.getElementById('hybridcut-video');
            if (!v) return;
            const curSrc = v.getAttribute('src') || v.src || '';
            if (curSrc.indexOf('/stream?') === -1) return;

            const dur = this.getDuration();
            let targetOffset = targetSec > 0.05 ? targetSec : 0;
            if (dur > 0.1 && targetOffset >= dur) {
                targetOffset = Math.max(0, dur - 0.05);
            }

            // Avoid restarting the exact same stream if it is already actively loading
            if (!forceReload && this._streamReloading && Math.abs(targetOffset - (this._streamOffset || 0)) < 0.02) {
                return;
            }

            // Clear pending seek timers without aborting in-flight freezeCanvas preview frames
            this._clearSeekQueue(false);

            // Preserve current frame on overlay canvas so player smoothly transitions without black flashes
            this.captureVideoToFreezeCanvas(v);

            const token = ++this._streamLoadToken;
            v._activeStreamToken = token;
            this._streamReady = false;
            this._streamReloading = true;
            const wasPlaying = (!v.paused && !v.ended) || this._wasPlayingBeforeDrag || Boolean(v._shouldAutoPlay);
            if (wasPlaying && !this.isDragging) {
                this._pausedSince = 0;
                v._shouldAutoPlay = true;
            } else {
                this._pausedSince = Date.now();
            }
            this._streamOffset = targetOffset;
            const rate = this._playbackRate || v.playbackRate || 1.0;
            this._streamRate = rate;
            const baseSrc = curSrc.replace(/([?&])(start|_t|rate|atrack)=[^&]*/g, '').replace(/[?&]+$/, '');
            const sep = baseSrc.indexOf('?') === -1 ? '?' : '&';
            const aTrack = parseInt((v.dataset && v.dataset.audioTrack) || '0', 10) || 0;
            const nextSrc = baseSrc
                + sep + 'rate=' + rate.toFixed(2)
                + (this._streamOffset > 0 ? ('&start=' + this._streamOffset.toFixed(3)) : '')
                + (aTrack > 0 ? ('&atrack=' + aTrack) : '')
                + '&_t=' + Date.now();
            v.src = nextSrc;
            v.load();
            try {
                v.defaultPlaybackRate = rate;
                v.playbackRate = rate;
            } catch (e) {}
        },

        _performVideoSeek(video, clamped, immediate = false) {
            if (!video) return false;
            const src = video.getAttribute('src') || video.src || '';
            const isLiveStream = src.indexOf('/stream?') !== -1;

            if (!isLiveStream) {
                this._streamOffset = 0;
                if (this._nativeSeekBridgeTimer) {
                    clearTimeout(this._nativeSeekBridgeTimer);
                    this._nativeSeekBridgeTimer = null;
                }
                if (video.readyState < 1) {
                    this._pendingSeek = clamped;
                    this._requestPreviewFrame(video, clamped, Boolean(immediate));
                    return true;
                }
                if (Math.abs((video.currentTime || 0) - this._nativeSeekTime(clamped)) < 0.0005 && !video.seeking && video.readyState >= 2) {
                    this.hideFreezeCanvas();
                    this.hideInitialPoster();
                    return false;
                }
                // Releasing after a click re-seeks to the frame that's already being decoded;
                // assigning currentTime again would restart that seek from scratch.
                const alreadySeekingThere = video.seeking && this._nativeSeekTarget !== null &&
                    Math.abs(this._nativeSeekTarget - clamped) < 1e-6;
                if (!alreadySeekingThere) {
                    try {
                        video.currentTime = this._nativeSeekTime(clamped);
                        this._nativeSeekTarget = clamped;
                    } catch (e) {
                        this._pendingSeek = clamped;
                        this._requestPreviewFrame(video, clamped, Boolean(immediate));
                        return false;
                    }
                }
                if (video.paused && !video._shouldAutoPlay && (video.seeking || video.readyState < 2)) {
                    // Only if the native player is truly stuck, switch this file to the ffmpeg stream.
                    const self = this;
                    this._nativeSeekBridgeTimer = setTimeout(() => {
                        self._nativeSeekBridgeTimer = null;
                        const s2 = video.getAttribute('src') || video.src || '';
                        if (s2.indexOf('/file?') !== -1 && video.seeking && !self.isDragging && !self.isScrubbing && video._fallbackToLiveStream) {
                            video._fallbackToLiveStream('native paused seek timed out');
                        }
                    }, 5000);
                } else if (!video.seeking && video.readyState >= 2) {
                    this.hideFreezeCanvas();
                }
                return true;
            }

            if (this._streamReloadTimer) {
                clearTimeout(this._streamReloadTimer);
                this._streamReloadTimer = null;
            }

            const wasPlaying = (!video.paused && !video.ended) || this._wasPlayingBeforeDrag || Boolean(video._shouldAutoPlay);
            if (!wasPlaying) {
                this._requestPreviewFrame(video, clamped, true);
                const self = this;
                this._streamReloadTimer = setTimeout(() => {
                    self._streamReloadTimer = null;
                    if (!self.isDragging && !self.isScrubbing) {
                        self.reloadStreamAt(clamped);
                    }
                }, 50);
            } else {
                this.reloadStreamAt(clamped);
            }
            return true;
        },

        // Native <video> shows the frame whose [pts, pts + duration) contains currentTime. Timeline
        // times are k/fps and can round just below frame k (0.0333 < 1/30), showing frame k-1.
        // A tiny forward nudge always selects frame k.
        _nativeSeekTime(t) {
            const fps = this.getFps();
            return t + Math.min(0.001, 0.25 / fps);
        },

        // Coalesce native seeks during dragging to one in-flight seek so hardware decode
        // presents frames smoothly without queueing stale requests.
        _seekNativeDuringScrub(video, target) {
            if (!video) return;
            if (video.readyState < 1) {
                this._pendingSeek = target;
                this._requestPreviewFrame(video, target, false);
                return;
            }
            if (video.seeking) {
                this._seekTo = target;
                this._armSeekWatchdog(250);
                return;
            }

            const now = performance.now();
            if (now - this._lastNativeScrubRequest < 33) {
                this._seekTo = target;
                this._armSeekWatchdog(40);
                return;
            }
            this._lastNativeScrubRequest = now;

            try {
                video.currentTime = this._nativeSeekTime(target);
                this._nativeSeekTarget = target;
                this._armSeekWatchdog(250);
            } catch (e) {
                this._seekTo = target;
            }
        },

        // SmoothSeek queueing mechanism
        smoothSeek(targetTime, notifyRust = true, immediateOverride = null) {
            this._pendingSeek = null;
            if (typeof window.__pendingProjectSeek !== 'undefined') {
                window.__pendingProjectSeek = null;
            }
            if (this.activePlaySegment) {
                this.activePlaySegment = null;
                if (this.segmentRafId) {
                    cancelAnimationFrame(this.segmentRafId);
                    this.segmentRafId = null;
                }
            }
            const dur = this.getDuration();
            const clamped = Math.max(0, Math.min(dur, targetTime));
            this.currentTime = clamped;
            this.updateUiPlayhead(clamped, true);

            const isImmediate = (immediateOverride !== null)
                ? Boolean(immediateOverride)
                : (!this.isDragging && !this.isScrubbing);

            const video = document.getElementById('hybridcut-video');
            if (video) {
                const src = video.getAttribute('src') || video.src || '';
                const isLiveStream = src.indexOf('/stream?') !== -1;
                // MP4/MOV play natively but keep the ffmpeg drag previews they always had.
                const framePreviews = isLiveStream || Boolean(video.dataset && video.dataset.scrubFrames === '1');

                if (isImmediate) {
                    this._clearSeekQueue(false);
                    const started = this._performVideoSeek(video, clamped, true);
                    if (started && (video.seeking || isLiveStream)) {
                        this._armSeekWatchdog(300);
                    }
                } else {
                    // Always render live decoded scrub frames onto freezeCanvas via /frame during drag.
                    // A plain click (mouse not moved yet) gets the exact frame right away.
                    if (framePreviews && this.isDragging && this._dragMoved) {
                        // Mouse drag on a live-stream file: fast keyframe previews follow the mouse,
                        // plus an accurate frame for wherever the mouse is every ~200ms.
                        this._requestDragKeyframe(video, clamped);
                        if (!this._dragAccurateTimer) {
                            const self = this;
                            this._dragAccurateTimer = setTimeout(() => {
                                self._dragAccurateTimer = null;
                                if (self.isDragging) {
                                    self._requestScrubFrame(video, self.currentTime, false);
                                }
                            }, 200);
                        }
                    } else if (framePreviews) {
                        this._requestScrubFrame(video, clamped, !(this._dragMoved || this.isScrubbing));
                    }
                    if (!framePreviews) {
                        // Native file: one seek in flight, always to the latest position.
                        this._seekNativeDuringScrub(video, clamped);
                    }
                }
            }

            if (notifyRust) {
                if (window.__sendTimelineTimeUpdate) {
                    window.__sendTimelineTimeUpdate(clamped);
                } else if (window.__sendTimelineSeek) {
                    window.__sendTimelineSeek(clamped, this.isDragging);
                }
            }
        },

        _armSeekWatchdog(timeoutMs = 300) {
            if (this._seekWatchdog) {
                clearTimeout(this._seekWatchdog);
            }
            this._seekWatchdog = setTimeout(() => {
                this._seekWatchdog = null;
                this.handleSeeked();
            }, timeoutMs);
        },

        handleSeeked() {
            if (this._seekWatchdog) {
                clearTimeout(this._seekWatchdog);
                this._seekWatchdog = null;
            }
            if (this._seekTo !== undefined) {
                const next = this._seekTo;
                this._seekTo = undefined;
                this.smoothSeek(next, false);
            }
        },

        updateUiPlayhead(time, force = false) {
            // While dragging with mouse or keyboard scrubbing, only internal scrub updates can move playhead
            if ((this.isDragging || this.isScrubbing) && !force) return;

            this.currentTime = time;
            const dur = this.getDuration();
            const pct = dur > 0 ? Math.max(0, Math.min(100, (time / dur) * 100)) : 0;

            const playhead = document.getElementById('timeline-playhead');
            if (playhead) {
                playhead.style.left = pct + '%';
            }

            const formattedTime = this.formatTimecode(time);
            const fps = this.getFps();

            const timeInput = document.getElementById('timeline-hud-timecode');
            if (timeInput && document.activeElement !== timeInput && timeInput.value !== formattedTime) {
                timeInput.value = formattedTime;
            }

            const frameInput = document.getElementById('timeline-hud-frame');
            if (frameInput && document.activeElement !== frameInput) {
                const totalFrames = Math.max(1, Math.round(dur * fps));
                const frame = Math.min(totalFrames, Math.max(0, Math.round(time * fps)));
                const frameStr = String(frame);
                if (frameInput.value !== frameStr) {
                    frameInput.value = frameStr;
                }
            }

            const videoHudTime = document.getElementById('video-hud-timecode');
            if (videoHudTime && videoHudTime.textContent !== formattedTime) {
                videoHudTime.textContent = formattedTime;
            }

            const videoHudFrames = document.getElementById('video-hud-frames');
            if (videoHudFrames) {
                const curFrameFloor = Math.max(0, Math.floor(time * fps));
                const framesText = '(' + curFrameFloor + 'f @ ' + Math.round(fps) + 'fps)';
                if (videoHudFrames.textContent !== framesText) {
                    videoHudFrames.textContent = framesText;
                }
            }
        },

        formatTimecode(seconds) {
            const safe = Math.max(0, isNaN(seconds) ? 0 : seconds);
            const totalSec = Math.floor(safe);
            const h = Math.floor(totalSec / 3600);
            const m = Math.floor((totalSec % 3600) / 60);
            const s = totalSec % 60;
            const ms = Math.floor((safe - totalSec) * 1000);
            return String(h).padStart(2, '0') + ':' +
                   String(m).padStart(2, '0') + ':' +
                   String(s).padStart(2, '0') + '.' +
                   String(ms).padStart(3, '0');
        },

        getCurrentTime() {
            if (typeof this.currentTime === 'number' && !isNaN(this.currentTime) && this.currentTime >= 0) {
                return this.currentTime;
            }
            const video = document.getElementById('hybridcut-video');
            if (video && typeof video.currentTime === 'number' && !isNaN(video.currentTime) && video.currentTime >= 0) {
                return (this._streamOffset || 0) + video.currentTime;
            }
            return 0;
        },

        centerOnPlayhead(targetTime) {
            const scrollContainer = document.getElementById('timeline-scroll-container');
            const track = document.getElementById('timeline-track-container');
            if (!scrollContainer || !track) return;

            const t = (typeof targetTime === 'number' && !isNaN(targetTime) && targetTime >= 0) ? targetTime : this.getCurrentTime();
            const dur = this.getDuration();
            if (dur <= 0) return;
            const safeTime = Math.max(0, Math.min(dur, t));

            const containerWidth = scrollContainer.clientWidth;
            if (containerWidth <= 0) return;

            const paddingLeft = parseFloat(window.getComputedStyle(scrollContainer).paddingLeft) || track.offsetLeft || 12;
            const trackWidth = track.clientWidth || track.offsetWidth || track.scrollWidth;
            const playheadRatio = safeTime / dur;
            const playheadScrollX = paddingLeft + (playheadRatio * trackWidth);

            const targetScrollLeft = Math.max(0, Math.round(playheadScrollX - (containerWidth / 2)));
            scrollContainer.scrollLeft = targetScrollLeft;
        },

        setZoom(z, targetTime) {
            const roundedZ = Math.max(1, Math.min(20, Math.round(z)));
            if (this.zoom === roundedZ) {
                return;
            }
            this.zoom = roundedZ;
            const track = document.getElementById('timeline-track-container');
            const scrollContainer = document.getElementById('timeline-scroll-container');
            if (track) {
                track.style.width = (roundedZ * 100) + '%';
            }
            if (scrollContainer) {
                if (roundedZ > 1) {
                    scrollContainer.classList.add('is-zoomed');
                    scrollContainer.style.paddingBottom = '0px';
                } else {
                    scrollContainer.classList.remove('is-zoomed');
                    scrollContainer.style.paddingBottom = '8px';
                }
            }

            const zoomSelect = document.getElementById('timeline-zoom-select');
            if (zoomSelect && zoomSelect.value !== String(roundedZ)) {
                zoomSelect.value = String(roundedZ);
            }
            const zoomLabel = document.getElementById('timeline-zoom-label');
            if (zoomLabel) {
                zoomLabel.textContent = roundedZ + 'x';
            }

            const t = (typeof targetTime === 'number' && !isNaN(targetTime) && targetTime >= 0) ? targetTime : this.getCurrentTime();
            this.currentTime = t;

            if (roundedZ <= 1.0) {
                if (scrollContainer) scrollContainer.scrollLeft = 0;
                return;
            }

            this.centerOnPlayhead(t);
            requestAnimationFrame(() => {
                this.centerOnPlayhead(t);
            });
            setTimeout(() => {
                this.centerOnPlayhead(t);
            }, 50);
        },

        checkEdgeAutoScroll(mouseX) {
            const container = document.getElementById('timeline-scroll-container');
            if (!container || !this.isDragging || container.scrollWidth <= container.clientWidth) return;

            const rect = container.getBoundingClientRect();
            const edgeMargin = 45;

            if (mouseX < rect.left + edgeMargin && container.scrollLeft > 0) {
                const speed = Math.min(25, Math.max(5, Math.round((rect.left + edgeMargin - mouseX) / 2)));
                container.scrollLeft = Math.max(0, container.scrollLeft - speed);
            } else if (mouseX > rect.right - edgeMargin && container.scrollLeft < container.scrollWidth - container.clientWidth) {
                const speed = Math.min(25, Math.max(5, Math.round((mouseX - (rect.right - edgeMargin)) / 2)));
                container.scrollLeft = Math.min(container.scrollWidth - container.clientWidth, container.scrollLeft + speed);
            }
        },

        checkPlayheadAutoScroll(time) {
            if (this.zoom <= 1 || this.isDragging || this.isPanning || this.isScrubbing) return;
            const container = document.getElementById('timeline-scroll-container');
            const track = document.getElementById('timeline-track-container');
            if (!container) return;

            const dur = this.getDuration();
            if (dur <= 0) return;
            const safeTime = Math.max(0, Math.min(dur, time));
            const paddingLeft = track ? (track.offsetLeft || 12) : 12;
            const trackWidth = track ? (track.offsetWidth || track.scrollWidth) : container.scrollWidth;
            const playheadPx = paddingLeft + (safeTime / dur) * trackWidth;
            const viewLeft = container.scrollLeft;
            const viewWidth = container.clientWidth;
            const viewRight = viewLeft + viewWidth;

            if (playheadPx < viewLeft + 20 || playheadPx > viewRight - 40) {
                container.scrollTo({
                    left: Math.max(0, Math.round(playheadPx - viewWidth / 2)),
                    behavior: 'auto'
                });
            }
        },

        lastSentTime: -1,
        lastSentTimestamp: 0,
        throttleSendTime(t) {
            const now = Date.now();
            // Rust state changes re-render the full desktop UI. The timeline itself
            // already follows every presented frame, so syncing the app state twice
            // a second keeps commands accurate without interrupting decode.
            if (now - this.lastSentTimestamp > 500 || Math.abs(t - this.lastSentTime) > 1.0) {
                this.lastSentTimestamp = now;
                this.lastSentTime = t;
                if (window.__sendTimelineTimeUpdate) {
                    window.__sendTimelineTimeUpdate(t);
                }
            }
        }
    };

    window.__hybridcutTimeline = timeline;
    window.__playClipSegment = function(start, end, segmentId) {
        if (window.__hybridcutTimeline && window.__hybridcutTimeline.playClipSegment) {
            window.__hybridcutTimeline.playClipSegment(start, end, segmentId);
        } else {
            var v = document.getElementById('hybridcut-video');
            if (v) {
                v.currentTime = start;
                v.play().catch(function() {});
            }
        }
    };

    if (document.readyState === 'loading') {
        document.addEventListener('DOMContentLoaded', () => timeline.init());
    } else {
        timeline.init();
    }
})();

// Accent Color, Theme & Zoom runtime controllers
(function () {
    function hexToRgb(hex) {
        let clean = hex.replace('#', '');
        if (clean.length === 3) {
            clean = clean.split('').map(function(c) { return c + c; }).join('');
        }
        const r = parseInt(clean.slice(0, 2), 16) || 0;
        const g = parseInt(clean.slice(2, 4), 16) || 0;
        const b = parseInt(clean.slice(4, 6), 16) || 0;
        return [r, g, b];
    }

    function hexToHsl(hex) {
        let r = parseInt(hex.slice(1, 3), 16) / 255;
        let g = parseInt(hex.slice(3, 5), 16) / 255;
        let b = parseInt(hex.slice(5, 7), 16) / 255;

        const max = Math.max(r, g, b);
        const min = Math.min(r, g, b);
        let h = 0;
        let s = 0;
        const l = (max + min) / 2;

        if (max !== min) {
            const d = max - min;
            s = l > 0.5 ? d / (2 - max - min) : d / (max + min);
            switch (max) {
                case r: h = ((g - b) / d + (g < b ? 6 : 0)) / 6; break;
                case g: h = ((b - r) / d + 2) / 6; break;
                case b: h = ((r - g) / d + 4) / 6; break;
            }
        }
        return [h * 360, s * 100, l * 100];
    }

    function hslToHex(h, s, l) {
        s /= 100;
        l /= 100;
        const a = s * Math.min(l, 1 - l);
        const f = function(n) {
            const k = (n + h / 30) % 12;
            const color = l - a * Math.max(Math.min(k - 3, 9 - k, 1), -1);
            return Math.round(255 * Math.max(0, Math.min(1, color)))
                .toString(16)
                .padStart(2, '0');
        };
        return '#' + f(0) + f(8) + f(4);
    }

    const SHADE_MAP = [
        ['50', 96],
        ['100', 92],
        ['200', 84],
        ['300', 72],
        ['400', 58],
        ['500', 45],
        ['600', 24],
        ['700', 20],
        ['800', 16],
        ['900', 13],
        ['950', 10],
    ];

    function generateAccentPalette(hex) {
        const hsl = hexToHsl(hex);
        const h = hsl[0];
        const s = hsl[1];
        const palette = {};

        for (let i = 0; i < SHADE_MAP.length; i++) {
            const shade = SHADE_MAP[i][0];
            const lightness = SHADE_MAP[i][1];
            const satAdjust = lightness > 70 ? s * 0.85 : lightness > 50 ? s * 0.95 : s;
            palette[shade] = shade === '500'
                ? hex.toUpperCase()
                : hslToHex(h, Math.min(100, satAdjust), lightness);
        }

        return palette;
    }

    // Accent colors must stay visible on the dark interface: below 3:1 contrast with the dark
    // background (#18191d), lightness is raised (same hue) until 3:1. Mirrors ensure_visible_accent in state.rs.
    function ensureVisibleAccent(hex) {
        const v = parseInt(hex.slice(1), 16);
        let r = ((v >> 16) & 255) / 255, g = ((v >> 8) & 255) / 255, b = (v & 255) / 255;
        const lin = function (c) { return c <= 0.03928 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4); };
        const lum = function (c) { return 0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2]); };
        const bgLum = lum([0x18 / 255, 0x19 / 255, 0x1d / 255]);
        const contrast = function (c) { const l = lum(c); return (Math.max(l, bgLum) + 0.05) / (Math.min(l, bgLum) + 0.05); };
        if (contrast([r, g, b]) >= 3) return hex;
        const max = Math.max(r, g, b), min = Math.min(r, g, b), d = max - min;
        let l = (max + min) / 2, hue = 0, sat = 0;
        if (d > 1e-9) {
            sat = l > 0.5 ? d / (2 - max - min) : d / (max + min);
            let hh = max === r ? (((g - b) / d) % 6 + 6) % 6 : max === g ? (b - r) / d + 2 : (r - g) / d + 4;
            hue = hh * 60;
        }
        const toRgb = function (L) {
            const c = (1 - Math.abs(2 * L - 1)) * sat;
            const x = c * (1 - Math.abs(((hue / 60) % 2 + 2) % 2 - 1));
            const m = L - c / 2;
            const seg = Math.floor(hue / 60);
            const t = seg === 0 ? [c, x, 0] : seg === 1 ? [x, c, 0] : seg === 2 ? [0, c, x] : seg === 3 ? [0, x, c] : seg === 4 ? [x, 0, c] : [c, 0, x];
            return [t[0] + m, t[1] + m, t[2] + m];
        };
        let out = [r, g, b];
        while (l < 1) {
            l = Math.min(1, l + 0.01);
            out = toRgb(l);
            if (contrast(out) >= 3) break;
        }
        return '#' + out.map(function (c) { return Math.round(Math.max(0, Math.min(1, c)) * 255).toString(16).padStart(2, '0'); }).join('');
    }

    // Light mode only: a darker shade of the same accent (same hue), dark enough to read on the
    // light gray panels (4.5:1 contrast with #dee1e6). Dark mode keeps the color as chosen.
    function lightModeAccent(hex) {
        const lumOf = function (h) {
            const c = hexToRgb(h).map(function (v) { v = v / 255; return v <= 0.03928 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4); });
            return 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        };
        const bg = lumOf('#dee1e6');
        const contrast = function (h) { const l = lumOf(h); return (Math.max(l, bg) + 0.05) / (Math.min(l, bg) + 0.05); };
        if (lumOf(hex) < bg && contrast(hex) >= 4.5) return hex;
        const hsl = hexToHsl(hex);
        let l = hsl[2];
        let out = hex;
        while (l > 0 && (lumOf(out) >= bg || contrast(out) < 4.5)) {
            l -= 1;
            out = hslToHex(hsl[0], hsl[1], l);
        }
        return out;
    }

    window.__applyAccentColor = function (hex) {
        if (!hex || !/^#[0-9a-fA-F]{6}$/.test(hex)) return;
        // Remembered so switching between dark and light mode can apply the right shade.
        window.__accentChoice = hex;
        const isLight = document.documentElement.classList.contains('light');
        hex = isLight ? lightModeAccent(hex) : ensureVisibleAccent(hex);
        const palette = generateAccentPalette(hex);
        if (isLight) {
            // Text and thin marks use 300/400 too: same readable shade in light mode.
            const hsl = hexToHsl(hex);
            palette['300'] = hex.toUpperCase();
            palette['400'] = hex.toUpperCase();
            palette['600'] = hslToHex(hsl[0], hsl[1], Math.max(0, hsl[2] - 8));
        }
        const root = document.documentElement;

        for (const shade in palette) {
            const color = palette[shade];
            root.style.setProperty('--accent-' + shade, color);
            const rgb = hexToRgb(color);
            root.style.setProperty('--accent-' + shade + '-rgb', rgb[0] + ', ' + rgb[1] + ', ' + rgb[2]);
        }
        const baseRgb = hexToRgb(hex);
        // Text on accent-colored buttons: black or white, whichever contrasts more with the accent.
        const lin = function (c) { c = c / 255; return c <= 0.03928 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4); };
        const lum = 0.2126 * lin(baseRgb[0]) + 0.7152 * lin(baseRgb[1]) + 0.0722 * lin(baseRgb[2]);
        root.style.setProperty('--accent-fg', lum > 0.179 ? '#000000' : '#ffffff');
        root.style.setProperty('--accent-raw', hex);
        root.style.setProperty('--accent-raw-rgb', baseRgb[0] + ', ' + baseRgb[1] + ', ' + baseRgb[2]);
    };

    window.__setZoom = function (factor) {
        if (typeof factor === 'number' && factor > 0) {
            document.documentElement.style.zoom = factor;
        }
    };

    window.__setTheme = function (theme) {
        var isDark = theme !== 'light';
        if (isDark) {
            document.documentElement.classList.remove('light');
            document.documentElement.classList.add('dark');
            document.documentElement.style.colorScheme = 'dark';
        } else {
            document.documentElement.classList.remove('dark');
            document.documentElement.classList.add('light');
            document.documentElement.style.colorScheme = 'light';
        }
        var meta = document.querySelector('meta[name="color-scheme"]');
        if (meta) {
            meta.setAttribute('content', isDark ? 'dark' : 'light');
        }
        // The accent shade depends on the mode.
        if (window.__accentChoice && window.__applyAccentColor) {
            window.__applyAccentColor(window.__accentChoice);
        }
    };
})();

