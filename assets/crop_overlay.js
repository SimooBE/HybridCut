// HybridCut Crop & Social Reframe Overlay
// Crop / reframe overlay and magnifier loupe controller
(function () {
    const cropController = {
        mode: 'original',
        customCrop: { x: 0.1, y: 0.1, width: 0.8, height: 0.8 },
        cropPosition: 50,
        rotation: 0,
        flip: 'none',
        blackBorderCrop: null,
        isDetecting: false,
        isNoBorders: false,
        videoWidth: 1920,
        videoHeight: 1080,
        _initialized: false,
        _overlayEl: null,
        _drag: null,
        _magnifier: null,

        init() {
            if (this._initialized) return;
            this._initialized = true;
            this.ensureOverlay();
            window.addEventListener('resize', () => this.updateLayout());
        },

        ensureOverlay() {
            const container = document.getElementById('hybridcut-canvas-container');
            if (!container) return;
            let overlay = document.getElementById('hybridcut-crop-overlay');
            if (!overlay) {
                overlay = document.createElement('div');
                overlay.id = 'hybridcut-crop-overlay';
                overlay.className = 'absolute inset-0 select-none z-30 overflow-hidden';
                overlay.style.display = 'none';
                overlay.innerHTML = `
                    <!-- 4-Quadrant Dimmed Letterbox Masks -->
                    <div id="crop-mask-left" class="absolute bg-black/75 backdrop-blur-[1px] pointer-events-none"></div>
                    <div id="crop-mask-right" class="absolute bg-black/75 backdrop-blur-[1px] pointer-events-none"></div>
                    <div id="crop-mask-top" class="absolute bg-black/75 backdrop-blur-[1px] pointer-events-none"></div>
                    <div id="crop-mask-bottom" class="absolute bg-black/75 backdrop-blur-[1px] pointer-events-none"></div>

                    <!-- Active Crop Box Viewport -->
                    <div id="crop-box" class="absolute border-2 border-teal-400 shadow-[0_0_20px_rgba(20,184,166,0.35)]">
                        <!-- Rule of Thirds Grid Lines -->
                        <div id="crop-grid-lines" class="absolute inset-0 pointer-events-none opacity-20">
                            <div class="absolute left-1/3 inset-y-0 w-px bg-white"></div>
                            <div class="absolute left-2/3 inset-y-0 w-px bg-white"></div>
                            <div class="absolute top-1/3 inset-x-0 h-px bg-white"></div>
                            <div class="absolute top-2/3 inset-x-0 h-px bg-white"></div>
                        </div>

                        <!-- 4 Draggable Edge Bars (Top, Bottom, Left, Right) -->
                        <div id="crop-edge-bars" class="absolute inset-0 pointer-events-none"></div>

                        <!-- 8 Circular Resize Handles -->
                        <div id="crop-handles" class="absolute inset-0 pointer-events-none"></div>
                    </div>

                    <!-- Magnifier / Zoom Loupe Box -->
                    <div id="crop-magnifier" class="absolute top-4 right-4 z-40 w-44 overflow-hidden rounded-lg border-2 border-teal-400 bg-black shadow-2xl pointer-events-none" style="display: none;">
                        <canvas id="crop-magnifier-canvas" width="176" height="132" class="block h-32 w-44"></canvas>
                        <div id="crop-magnifier-label" class="border-t border-teal-400/60 px-2 py-1 text-center text-[10px] font-medium text-teal-200">Edge detail</div>
                    </div>

                    <!-- Floating Close Button (Top Right) -->
                    <div id="crop-toolbar" class="absolute top-3 right-3 flex items-center bg-zinc-950/85 backdrop-blur-md p-1.5 rounded-xl border border-zinc-700 shadow-xl pointer-events-auto z-30">
                        <button id="crop-btn-exit" type="button" title="Exit Crop" class="p-1 text-zinc-400 hover:text-red-400 hover:bg-zinc-800 rounded-lg transition cursor-pointer">
                            <svg class="w-3.5 h-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
                                <path d="M18 6 6 18"/>
                                <path d="m6 6 12 12"/>
                            </svg>
                        </button>
                    </div>
                `;
                container.appendChild(overlay);
                this._overlayEl = overlay;
                this.setupDragEvents(overlay);
                this.setupToolbarEvents(overlay);
                if (window.ResizeObserver && !this._hasResizeObserver) {
                    this._hasResizeObserver = true;
                    const ro = new ResizeObserver(() => this.updateLayout());
                    ro.observe(container);
                }
            }
            this._overlayEl = overlay;
        },

        setupToolbarEvents(overlay) {
            const btnExit = overlay.querySelector('#crop-btn-exit');

            if (btnExit) {
                btnExit.addEventListener('click', (e) => {
                    e.stopPropagation();
                    this.mode = 'original';
                    this.updateLayout();
                    if (window.__sendCropMode) {
                        window.__sendCropMode('original');
                    }
                });
            }
        },

        setCropState(state) {
            this.ensureOverlay();
            if (this._drag) return;
            if (state.mode !== undefined) this.mode = state.mode;
            if (state.customCrop !== undefined && state.customCrop) this.customCrop = state.customCrop;
            if (state.cropPosition !== undefined) this.cropPosition = state.cropPosition;
            if (state.blackBorderCrop !== undefined) this.blackBorderCrop = state.blackBorderCrop;
            if (state.isDetecting !== undefined) this.isDetecting = state.isDetecting;
            if (state.isNoBorders !== undefined) this.isNoBorders = state.isNoBorders;
            if (state.videoWidth !== undefined && state.videoWidth > 0) this.videoWidth = state.videoWidth;
            if (state.videoHeight !== undefined && state.videoHeight > 0) this.videoHeight = state.videoHeight;
            if (state.rotation !== undefined) this.rotation = state.rotation;
            if (state.flip !== undefined) this.flip = state.flip;
            this.updateLayout();
        },

        // Size of the picture as it is shown, after turning it.
        shownSize() {
            const video = document.getElementById('hybridcut-video');
            const fc = document.getElementById('hybridcut-freeze-canvas');
            const fcVisible = Boolean(fc && fc.style.display === 'block' && fc.width > 0 && fc.height > 0);
            const w = (video && video.videoWidth > 0) ? video.videoWidth : (fcVisible ? fc.width : this.videoWidth);
            const h = (video && video.videoHeight > 0) ? video.videoHeight : (fcVisible ? fc.height : this.videoHeight);
            return (this.rotation % 180 !== 0) ? { w: h, h: w } : { w, h };
        },

        getTargetMagnifierPoint(corner, crop, cursor) {
            switch (corner) {
                case 'w':
                    return { x: crop.x, y: Math.max(crop.y, Math.min(crop.y + crop.height, cursor.y)) };
                case 'e':
                    return { x: crop.x + crop.width, y: Math.max(crop.y, Math.min(crop.y + crop.height, cursor.y)) };
                case 'n':
                    return { x: Math.max(crop.x, Math.min(crop.x + crop.width, cursor.x)), y: crop.y };
                case 's':
                    return { x: Math.max(crop.x, Math.min(crop.x + crop.width, cursor.x)), y: crop.y + crop.height };
                case 'nw':
                    return { x: crop.x, y: crop.y };
                case 'ne':
                    return { x: crop.x + crop.width, y: crop.y };
                case 'sw':
                    return { x: crop.x, y: crop.y + crop.height };
                case 'se':
                    return { x: crop.x + crop.width, y: crop.y + crop.height };
                default:
                    return cursor;
            }
        },

        drawMagnifier(magPoint, corner) {
            const magEl = document.getElementById('crop-magnifier');
            const canvas = document.getElementById('crop-magnifier-canvas');
            const label = document.getElementById('crop-magnifier-label');
            const video = document.getElementById('hybridcut-video');
            if (!magEl || !canvas || !magPoint) {
                if (magEl) magEl.style.display = 'none';
                return;
            }
            magEl.style.display = 'block';
            if (label) {
                label.textContent = (corner && ['n', 's', 'e', 'w'].includes(corner)) ? 'Edge detail' : 'Corner detail';
            }
            const ctx = canvas.getContext('2d');
            if (!ctx) return;

            const fc = document.getElementById('hybridcut-freeze-canvas');
            const fcVisible = Boolean(fc && fc.style.display === 'block' && fc.width > 0 && fc.height > 0);
            const source = fcVisible ? fc : (video && video.readyState >= 2 ? video : null);
            const zoom = 3;
            const shown = this.shownSize();
            const shownW = shown.w * zoom;
            const shownH = shown.h * zoom;

            ctx.imageSmoothingEnabled = false;
            ctx.fillStyle = '#000000';
            ctx.fillRect(0, 0, canvas.width, canvas.height);
            if (source) {
                const sideways = this.rotation % 180 !== 0;
                const drawW = sideways ? shownH : shownW;
                const drawH = sideways ? shownW : shownH;
                ctx.save();
                // Center of the picture, so that the chosen point is in the middle of the magnifier.
                ctx.translate(
                    Math.round(canvas.width / 2 - magPoint.x * shownW) + shownW / 2,
                    Math.round(canvas.height / 2 - magPoint.y * shownH) + shownH / 2
                );
                if (this.flip === 'horizontal' || this.flip === 'hflip') ctx.scale(-1, 1);
                if (this.flip === 'vertical' || this.flip === 'vflip') ctx.scale(1, -1);
                ctx.rotate(this.rotation * Math.PI / 180);
                try {
                    ctx.drawImage(source, -drawW / 2, -drawH / 2, drawW, drawH);
                } catch (e) {}
                ctx.restore();
            }
            // Teal crosshair right through center
            ctx.strokeStyle = '#2dd4bf';
            ctx.lineWidth = 1;
            ctx.beginPath();
            ctx.moveTo(canvas.width / 2, 0);
            ctx.lineTo(canvas.width / 2, canvas.height);
            ctx.moveTo(0, canvas.height / 2);
            ctx.lineTo(canvas.width, canvas.height / 2);
            ctx.stroke();
        },

        updateLayout() {
            if (!this._overlayEl) return;
            if (this.mode === 'original' || !this.mode) {
                this._overlayEl.style.display = 'none';
                const magEl = document.getElementById('crop-magnifier');
                if (magEl) magEl.style.display = 'none';
                return;
            }

            // In black-borders mode: while detecting or if no borders exist, keep overlay hidden
            if (this.mode === 'black-borders') {
                if (this.isDetecting || this.isNoBorders || !this.blackBorderCrop) {
                    this._overlayEl.style.display = 'none';
                    const magEl = document.getElementById('crop-magnifier');
                    if (magEl) magEl.style.display = 'none';
                    return;
                }
            }

            this._overlayEl.style.display = 'block';
            this._overlayEl.style.cursor = (this.mode === 'custom') ? 'crosshair' : 'default';

            const container = document.getElementById('hybridcut-canvas-container');
            if (!container) return;

            const cW = container.clientWidth;
            const cH = container.clientHeight;
            if (cW <= 0 || cH <= 0) return;

            const { w: natW, h: natH } = this.shownSize();
            const cAspect = cW / cH;
            const vAspect = (natW > 0 && natH > 0) ? natW / natH : 16 / 9;

            let renderedW, renderedH, offsetX, offsetY;
            if (cAspect > vAspect) {
                renderedH = cH;
                renderedW = cH * vAspect;
                offsetX = (cW - renderedW) / 2;
                offsetY = 0;
            } else {
                renderedW = cW;
                renderedH = cW / vAspect;
                offsetX = 0;
                offsetY = (cH - renderedH) / 2;
            }

            let cropBoxX, cropBoxY, cropBoxW, cropBoxH;
            const isLocked = this.mode === 'black-borders';

            if (this.mode === 'black-borders') {
                const rect = this.blackBorderCrop || { x: 0, y: 0, width: 1, height: 1 };
                cropBoxX = offsetX + rect.x * renderedW;
                cropBoxY = offsetY + rect.y * renderedH;
                cropBoxW = rect.width * renderedW;
                cropBoxH = rect.height * renderedH;
            } else if (this.mode === 'custom') {
                const rect = this.customCrop || { x: 0.1, y: 0.1, width: 0.8, height: 0.8 };
                cropBoxX = offsetX + rect.x * renderedW;
                cropBoxY = offsetY + rect.y * renderedH;
                cropBoxW = rect.width * renderedW;
                cropBoxH = rect.height * renderedH;
            } else {
                // Fixed ratios: 9:16, 1:1, 4:5
                let targetRatio = 9 / 16;
                if (this.mode === '1:1') targetRatio = 1.0;
                else if (this.mode === '4:5') targetRatio = 4 / 5;

                if (vAspect > targetRatio) {
                    cropBoxH = renderedH;
                    cropBoxW = renderedH * targetRatio;
                    const slackX = Math.max(0, renderedW - cropBoxW);
                    const currentX = slackX * (this.cropPosition / 100);
                    cropBoxX = offsetX + currentX;
                    cropBoxY = offsetY;
                } else {
                    cropBoxW = renderedW;
                    cropBoxH = renderedW / targetRatio;
                    const slackY = Math.max(0, renderedH - cropBoxH);
                    cropBoxX = offsetX;
                    cropBoxY = offsetY + slackY * 0.5;
                }
            }

            cropBoxX = Math.max(0, cropBoxX);
            cropBoxY = Math.max(0, cropBoxY);
            cropBoxW = Math.max(10, Math.min(cW - cropBoxX, cropBoxW));
            cropBoxH = Math.max(10, Math.min(cH - cropBoxY, cropBoxH));

            const leftMask = document.getElementById('crop-mask-left');
            const rightMask = document.getElementById('crop-mask-right');
            const topMask = document.getElementById('crop-mask-top');
            const bottomMask = document.getElementById('crop-mask-bottom');
            const cropBox = document.getElementById('crop-box');
            const gridLines = document.getElementById('crop-grid-lines');
            const edgeBars = document.getElementById('crop-edge-bars');
            const handles = document.getElementById('crop-handles');
            const toolbar = document.getElementById('crop-toolbar');

            if (leftMask) {
                leftMask.style.left = '0px';
                leftMask.style.top = '0px';
                leftMask.style.width = Math.max(0, cropBoxX) + 'px';
                leftMask.style.height = '100%';
            }
            if (rightMask) {
                rightMask.style.left = (cropBoxX + cropBoxW) + 'px';
                rightMask.style.top = '0px';
                rightMask.style.right = '0px';
                rightMask.style.height = '100%';
            }
            if (topMask) {
                topMask.style.left = cropBoxX + 'px';
                topMask.style.top = '0px';
                topMask.style.width = cropBoxW + 'px';
                topMask.style.height = Math.max(0, cropBoxY) + 'px';
            }
            if (bottomMask) {
                bottomMask.style.left = cropBoxX + 'px';
                bottomMask.style.top = (cropBoxY + cropBoxH) + 'px';
                bottomMask.style.width = cropBoxW + 'px';
                bottomMask.style.bottom = '0px';
            }

            if (cropBox) {
                cropBox.style.left = cropBoxX + 'px';
                cropBox.style.top = cropBoxY + 'px';
                cropBox.style.width = cropBoxW + 'px';
                cropBox.style.height = cropBoxH + 'px';
                const nextClass = isLocked
                    ? 'absolute border-2 border-teal-400 shadow-[0_0_20px_rgba(20,184,166,0.35)] pointer-events-none'
                    : (this.mode === 'custom'
                        ? 'absolute border-2 border-teal-400 shadow-[0_0_20px_rgba(20,184,166,0.35)] pointer-events-auto cursor-move'
                        : 'absolute border-2 border-teal-400/90 shadow-[0_0_20px_rgba(20,184,166,0.35)] pointer-events-auto cursor-grab active:cursor-grabbing');
                if (cropBox.className !== nextClass) {
                    cropBox.className = nextClass;
                }
            }

            // Only show rule of thirds grid lines for preset ratios (9:16, 1:1, 4:5), not custom or black-borders
            if (gridLines) {
                gridLines.style.display = (this.mode === 'custom' || this.mode === 'black-borders') ? 'none' : 'block';
            }

            // Edge bars and handles for Custom mode
            const shouldHaveHandles = (this.mode === 'custom' && !isLocked);
            if (this._hasHandles !== shouldHaveHandles) {
                this._hasHandles = shouldHaveHandles;
                if (edgeBars) {
                    if (shouldHaveHandles) {
                        edgeBars.innerHTML = `
                            <div data-handle="n" style="top: -6px; left: 8px; right: 8px; height: 12px;" class="absolute cursor-ns-resize pointer-events-auto" title="Drag top border"></div>
                            <div data-handle="s" style="bottom: -6px; left: 8px; right: 8px; height: 12px;" class="absolute cursor-ns-resize pointer-events-auto" title="Drag bottom border"></div>
                            <div data-handle="w" style="left: -6px; top: 8px; bottom: 8px; width: 12px;" class="absolute cursor-ew-resize pointer-events-auto" title="Drag left border"></div>
                            <div data-handle="e" style="right: -6px; top: 8px; bottom: 8px; width: 12px;" class="absolute cursor-ew-resize pointer-events-auto" title="Drag right border"></div>
                        `;
                    } else {
                        edgeBars.innerHTML = '';
                    }
                }

                if (handles) {
                    if (shouldHaveHandles) {
                        handles.innerHTML = `
                            <div data-handle="nw" style="left: -6px; top: -6px;" class="absolute w-3 h-3 rounded-full bg-teal-400 border-2 border-white cursor-nwse-resize pointer-events-auto hover:scale-125 transition-transform shadow-md z-10"></div>
                            <div data-handle="ne" style="right: -6px; top: -6px;" class="absolute w-3 h-3 rounded-full bg-teal-400 border-2 border-white cursor-nesw-resize pointer-events-auto hover:scale-125 transition-transform shadow-md z-10"></div>
                            <div data-handle="sw" style="left: -6px; bottom: -6px;" class="absolute w-3 h-3 rounded-full bg-teal-400 border-2 border-white cursor-nesw-resize pointer-events-auto hover:scale-125 transition-transform shadow-md z-10"></div>
                            <div data-handle="se" style="right: -6px; bottom: -6px;" class="absolute w-3 h-3 rounded-full bg-teal-400 border-2 border-white cursor-nwse-resize pointer-events-auto hover:scale-125 transition-transform shadow-md z-10"></div>
                            <div data-handle="n" style="left: 50%; top: -6px; transform: translateX(-50%);" class="absolute w-3 h-3 rounded-full bg-teal-400 border-2 border-white cursor-ns-resize pointer-events-auto hover:scale-125 transition-transform shadow-md z-10"></div>
                            <div data-handle="s" style="left: 50%; bottom: -6px; transform: translateX(-50%);" class="absolute w-3 h-3 rounded-full bg-teal-400 border-2 border-white cursor-ns-resize pointer-events-auto hover:scale-125 transition-transform shadow-md z-10"></div>
                            <div data-handle="w" style="left: -6px; top: 50%; transform: translateY(-50%);" class="absolute w-3 h-3 rounded-full bg-teal-400 border-2 border-white cursor-ew-resize pointer-events-auto hover:scale-125 transition-transform shadow-md z-10"></div>
                            <div data-handle="e" style="right: -6px; top: 50%; transform: translateY(-50%);" class="absolute w-3 h-3 rounded-full bg-teal-400 border-2 border-white cursor-ew-resize pointer-events-auto hover:scale-125 transition-transform shadow-md z-10"></div>
                        `;
                    } else {
                        handles.innerHTML = '';
                    }
                }
            }

            if (toolbar) {
                toolbar.style.display = 'flex';
            }
        },

        setupDragEvents(overlay) {
            overlay.addEventListener('click', (e) => e.stopPropagation());
            overlay.addEventListener('dblclick', (e) => e.stopPropagation());

            overlay.addEventListener('pointerdown', (e) => {
                if (this.mode === 'original' || this.mode === 'black-borders') return;
                const handle = e.target.closest('[data-handle]');
                const cropBox = e.target.closest('#crop-box');
                const toolbar = e.target.closest('#crop-toolbar');
                if (toolbar) return; // Allow toolbar button clicks without starting crop drag

                const container = document.getElementById('hybridcut-canvas-container');
                if (!container) return;

                const cW = container.clientWidth;
                const cH = container.clientHeight;
                const { w: natW, h: natH } = this.shownSize();
                const cAspect = cW / cH;
                const vAspect = (natW > 0 && natH > 0) ? natW / natH : 16 / 9;

                let renderedW, renderedH, offsetX, offsetY;
                if (cAspect > vAspect) {
                    renderedH = cH;
                    renderedW = cH * vAspect;
                    offsetX = (cW - renderedW) / 2;
                    offsetY = 0;
                } else {
                    renderedW = cW;
                    renderedH = cW / vAspect;
                    offsetX = 0;
                    offsetY = (cH - renderedH) / 2;
                }

                const rect = (this.mode === 'custom')
                    ? Object.assign({}, this.customCrop)
                    : { x: 0, y: 0, width: 1, height: 1 };

                const pt = {
                    x: Math.max(0, Math.min(1, (e.clientX - container.getBoundingClientRect().left - offsetX) / renderedW)),
                    y: Math.max(0, Math.min(1, (e.clientY - container.getBoundingClientRect().top - offsetY) / renderedH))
                };

                e.preventDefault();
                e.stopPropagation();

                if (handle) {
                    const corner = handle.getAttribute('data-handle');
                    this._drag = { mode: 'resize', corner, startPt: pt, rect, renderedW, renderedH, offsetX, offsetY };
                    const magPoint = this.getTargetMagnifierPoint(corner, rect, pt);
                    this.drawMagnifier(magPoint, corner);
                } else if (cropBox) {
                    if (this.mode === 'custom') {
                        this._drag = { mode: 'move', startPt: pt, rect, renderedW, renderedH, offsetX, offsetY };
                    } else {
                        this._drag = { mode: 'pan', startX: e.clientX, startPos: this.cropPosition, renderedW, renderedH };
                    }
                } else if (this.mode === 'custom') {
                    this._drag = { mode: 'draw', startPt: pt, rect: { x: pt.x, y: pt.y, width: 0.01, height: 0.01 }, renderedW, renderedH, offsetX, offsetY };
                }

                if (this._drag) {
                    overlay.setPointerCapture(e.pointerId);
                }
            });

            overlay.addEventListener('pointermove', (e) => {
                if (!this._drag) return;
                const container = document.getElementById('hybridcut-canvas-container');
                if (!container) return;

                const drag = this._drag;
                if (drag.mode === 'pan') {
                    let targetRatio = 9 / 16;
                    if (this.mode === '1:1') targetRatio = 1.0;
                    else if (this.mode === '4:5') targetRatio = 4 / 5;
                    const cropBoxW = drag.renderedH * targetRatio;
                    const slackX = Math.max(1, drag.renderedW - cropBoxW);
                    const deltaX = e.clientX - drag.startX;
                    const deltaPct = (deltaX / slackX) * 100;
                    this.cropPosition = Math.max(0, Math.min(100, Math.round(drag.startPos + deltaPct)));
                    this.updateLayout();
                    return;
                }

                const cur = {
                    x: Math.max(0, Math.min(1, (e.clientX - container.getBoundingClientRect().left - drag.offsetX) / drag.renderedW)),
                    y: Math.max(0, Math.min(1, (e.clientY - container.getBoundingClientRect().top - drag.offsetY) / drag.renderedH))
                };

                let next = Object.assign({}, drag.rect);
                if (drag.mode === 'draw') {
                    const x1 = Math.min(drag.startPt.x, cur.x);
                    const y1 = Math.min(drag.startPt.y, cur.y);
                    const w = Math.abs(cur.x - drag.startPt.x);
                    const h = Math.abs(cur.y - drag.startPt.y);
                    next = {
                        x: Math.max(0, Math.min(1, x1)),
                        y: Math.max(0, Math.min(1, y1)),
                        width: Math.min(1 - x1, w),
                        height: Math.min(1 - y1, h)
                    };
                } else if (drag.mode === 'move') {
                    const dx = cur.x - drag.startPt.x;
                    const dy = cur.y - drag.startPt.y;
                    next = {
                        ...drag.rect,
                        x: Math.max(0, Math.min(1 - drag.rect.width, drag.rect.x + dx)),
                        y: Math.max(0, Math.min(1 - drag.rect.height, drag.rect.y + dy))
                    };
                } else if (drag.mode === 'resize') {
                    const left = drag.corner?.includes('w') ? Math.min(cur.x, drag.rect.x + drag.rect.width - 0.01) : drag.rect.x;
                    const right = drag.corner?.includes('e') ? Math.max(cur.x, drag.rect.x + 0.01) : drag.rect.x + drag.rect.width;
                    const top = drag.corner?.includes('n') ? Math.min(cur.y, drag.rect.y + drag.rect.height - 0.01) : drag.rect.y;
                    const bottom = drag.corner?.includes('s') ? Math.max(cur.y, drag.rect.y + 0.01) : drag.rect.y + drag.rect.height;
                    const clampedLeft = Math.max(0, Math.min(1, left));
                    const clampedTop = Math.max(0, Math.min(1, top));
                    const clampedRight = Math.max(clampedLeft + 0.01, Math.min(1, right));
                    const clampedBottom = Math.max(clampedTop + 0.01, Math.min(1, bottom));
                    next = {
                        x: clampedLeft,
                        y: clampedTop,
                        width: Math.min(1 - clampedLeft, clampedRight - clampedLeft),
                        height: Math.min(1 - clampedTop, clampedBottom - clampedTop)
                    };

                    const magPoint = this.getTargetMagnifierPoint(drag.corner, next, cur);
                    this.drawMagnifier(magPoint, drag.corner);
                }

                this.customCrop = next;
                this.updateLayout();
            });

            const onPointerEnd = () => {
                if (!this._drag) return;
                const drag = this._drag;
                this._drag = null;

                const magEl = document.getElementById('crop-magnifier');
                if (magEl) magEl.style.display = 'none';

                if (drag.mode === 'pan') {
                    if (window.__sendCropPosition) {
                        window.__sendCropPosition(this.cropPosition);
                    }
                } else if (this.mode === 'custom') {
                    if (drag.mode === 'draw' && (this.customCrop.width < 0.02 || this.customCrop.height < 0.02)) {
                        // Accidental click without drag - preserve draft
                    } else if (window.__sendCustomCrop && this.customCrop) {
                        window.__sendCustomCrop(this.customCrop);
                    }
                }
            };

            overlay.addEventListener('pointerup', onPointerEnd);
            overlay.addEventListener('pointercancel', onPointerEnd);
        }
    };

    window.__hybridcutCrop = cropController;
})();
