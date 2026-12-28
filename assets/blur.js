(function () {
    const FADE = 0.35;
    const LEAST_FADE = 0.01;
    const MOST_FADE = 0.12;
    const STRONGEST = 0.06;
    const SMALLEST = 0.01;
    const EDGE = 48;
    const limit = (v, low, high) => Math.max(low, Math.min(high, v));
    const GRIPS = [['nw', 0, 0], ['n', 0.5, 0], ['ne', 1, 0], ['e', 1, 0.5], ['se', 1, 1], ['s', 0.5, 1], ['sw', 0, 1], ['w', 0, 0.5]];
    const CURSORS = ['ew-resize', 'nwse-resize', 'ns-resize', 'nesw-resize'];

    const DRAWS_ITSELF = !/Chrome\//.test(navigator.userAgent);

    let softEdge = '';
    function softEdgeImage() {
        if (softEdge) return softEdge;
        const size = EDGE * 2 + 2;
        const canvas = document.createElement('canvas');
        canvas.width = canvas.height = size;
        const ctx = canvas.getContext('2d');
        const image = ctx.createImageData(size, size);
        const outside = (v) => Math.max(0, EDGE - v, v - (size - EDGE)) / EDGE;
        for (let y = 0; y < size; y++) {
            for (let x = 0; x < size; x++) {
                const d = Math.min(1, Math.hypot(outside(x + 0.5), outside(y + 0.5)));
                image.data[(y * size + x) * 4 + 3] = Math.round(255 * (1 - d * d * (3 - 2 * d)));
            }
        }
        ctx.putImageData(image, 0, 0);
        softEdge = canvas.toDataURL();
        return softEdge;
    }

    const blur = {
        clips: [],
        edit: null,
        _running: false,
        _shown: '',

        setClips(clips) {
            this.clips = clips || [];
            this._start();
        },

        open(clip, value, onChange) {
            this.close();
            const layer = document.getElementById('hybridcut-zoom-layer');
            if (!layer) return;
            const picture = document.createElement('div');
            picture.className = 'select-none pointer-events-auto cursor-crosshair';
            picture.style.cssText = 'position: absolute; z-index: 40; touch-action: none;';
            const corners = [[0, 0], [100, 0], [0, 100]].map(([x, y]) => {
                const mark = document.createElement('span');
                mark.style.cssText = `position: absolute; left: ${x}%; top: ${y}%; width: 0; height: 0;`;
                picture.appendChild(mark);
                return mark;
            });
            const boxes = document.createElement('div');
            boxes.style.cssText = 'position: absolute; inset: 0;';
            picture.appendChild(boxes);
            layer.appendChild(picture);
            this.edit = { clip, value, onChange, picture, corners, boxes, picked: value.areas.length - 1, drag: null, scale: 1, opened: performance.now() };
            this._listen(picture);
            const crop = document.getElementById('hybridcut-crop-overlay');
            if (crop) crop.style.visibility = 'hidden';
            this._show();
            this._drawBoxes();
            this._start();
        },

        setValue(value) {
            const edit = this.edit;
            if (!edit) return;
            const same = JSON.stringify(edit.value.areas) === JSON.stringify(value.areas);
            edit.value = same ? { ...edit.value, strength: value.strength } : value;
            if (same) return;
            edit.drag = null;
            edit.picked = value.areas.length - 1;
            this._drawBoxes();
        },

        close() {
            if (!this.edit) return;
            this.edit.picture.remove();
            this.edit = null;
            const crop = document.getElementById('hybridcut-crop-overlay');
            if (crop) crop.style.visibility = '';
        },

        _start() {
            if (this._running) return;
            this._running = true;
            const step = () => {
                if (this.edit && !document.getElementById('clip-blur-bar') && performance.now() - this.edit.opened > 1000) this.close();
                this._show();
                if (this.clips.length || this.edit) {
                    requestAnimationFrame(step);
                } else {
                    this._running = false;
                }
            };
            step();
        },

        _valueNow() {
            const timeline = window.__hybridcutTimeline;
            if (!timeline || (!this.clips.length && !this.edit)) return null;
            const t = timeline.getCurrentTime() || 0;
            const holds = (c) => t >= c.start - 0.001 && t < c.end - 0.001;
            const order = timeline._order || [];
            const now = order[timeline._orderIndex];
            const playing = now && now.id && holds(now) ? now : order.find((c) => c.id && holds(c));
            const isNow = (c) => (playing ? c.id === playing.id : holds(c));
            if (this.edit && isNow(this.edit.clip)) return this.edit.value;
            return this.clips.find((c) => c.id !== this.edit?.clip.id && isNow(c))?.blur || null;
        },

        _pictureRect(el) {
            const video = document.getElementById('hybridcut-video');
            const frozen = document.getElementById('hybridcut-freeze-canvas');
            const fromVideo = video && video.videoWidth > 0;
            const w = fromVideo ? video.videoWidth : ((frozen && frozen.width) || 16);
            const h = fromVideo ? video.videoHeight : ((frozen && frozen.height) || 9);
            const scale = Math.min(el.clientWidth / w, el.clientHeight / h);
            const width = w * scale;
            const height = h * scale;
            return { left: (el.clientWidth - width) / 2, top: (el.clientHeight - height) / 2, width, height };
        },

        _place(el, rect) {
            el.style.left = `${rect.left.toFixed(2)}px`;
            el.style.top = `${rect.top.toFixed(2)}px`;
            el.style.width = `${rect.width.toFixed(2)}px`;
            el.style.height = `${rect.height.toFixed(2)}px`;
        },

        _show() {
            const layer = document.getElementById('hybridcut-zoom-layer');
            const holder = document.getElementById('hybridcut-blur-layer');
            if (!layer || !holder) return;
            const value = this._valueNow();
            const rect = this._pictureRect(layer);
            const edit = this.edit;
            if (edit) {
                const seen = value === edit.value;
                edit.picture.style.display = seen ? '' : 'none';
                this._place(edit.picture, rect);
                const zoomed = layer.style.transform ? new DOMMatrix(getComputedStyle(layer).transform).a || 1 : 1;
                const turned = Math.round(this._angle(0, 1) / 45);
                if (zoomed !== edit.scale || turned !== edit.turned) {
                    edit.scale = zoomed;
                    edit.turned = turned;
                    this._drawBoxes();
                }
            }
            const areas = value ? value.areas : [];
            const wanted = areas.length ? JSON.stringify([rect, value.strength, areas]) : '';
            if (this._shown === wanted && holder.childElementCount === areas.length) {
                if (DRAWS_ITSELF && areas.length) this._drawParts(holder, areas, rect, value.strength);
                return;
            }
            this._shown = wanted;
            while (holder.childElementCount > areas.length) holder.lastElementChild.remove();
            while (holder.childElementCount < areas.length) {
                const part = document.createElement(DRAWS_ITSELF ? 'canvas' : 'div');
                part.style.cssText = `position: absolute; -webkit-mask-box-image-source: url(${softEdgeImage()}); -webkit-mask-box-image-slice: ${EDGE} fill; -webkit-mask-box-image-repeat: stretch;`;
                holder.appendChild(part);
            }
            this._place(holder, rect);
            areas.forEach((area, i) => this._blurPart(holder.children[i], area, rect, value.strength));
            if (DRAWS_ITSELF && areas.length) this._drawParts(holder, areas, rect, value.strength);
        },

        _drawParts(holder, areas, rect, strength) {
            const isShown = (el) => el && el.width > 0 && el.style.display !== 'none';
            const graded = document.getElementById('hybridcut-color-canvas');
            const frozen = document.getElementById('hybridcut-freeze-canvas');
            const video = document.getElementById('hybridcut-video');
            const source = isShown(graded) ? graded : (isShown(frozen) ? frozen : video);
            const width = source.videoWidth || source.width;
            const height = source.videoHeight || source.height;
            if (!width || !height) return;
            const amount = Math.max(1, Math.min(rect.width, rect.height) * STRONGEST * strength / 100);
            areas.forEach((_, i) => this._drawPart(holder.children[i], source, width / rect.width, height / rect.height, amount));
        },

        _drawPart(part, source, scaleX, scaleY, amount) {
            const [x, y, w, h] = [part.style.left, part.style.top, part.style.width, part.style.height].map(parseFloat);
            if (!(w > 0 && h > 0)) return;
            const small = this._small || (this._small = [document.createElement('canvas'), document.createElement('canvas')]);
            const paint = (canvas, from, [sx, sy, sw, sh], pixel) => {
                canvas.width = Math.max(1, Math.round(w / pixel));
                canvas.height = Math.max(1, Math.round(h / pixel));
                const ctx = canvas.getContext('2d', { willReadFrequently: true });
                ctx.imageSmoothingEnabled = true;
                ctx.drawImage(from, sx, sy, sw, sh, 0, 0, canvas.width, canvas.height);
                return canvas;
            };
            const smallest = Math.max(2, amount / 3);
            try {
                let pixel = 1;
                let turn = 0;
                let now = paint(small[0], source, [x * scaleX, y * scaleY, w * scaleX, h * scaleY], pixel);
                while (pixel < smallest) {
                    pixel = Math.min(pixel * 2, smallest);
                    turn = 1 - turn;
                    now = paint(small[turn], now, [0, 0, now.width, now.height], pixel);
                }
                const image = now.getContext('2d').getImageData(0, 0, now.width, now.height);
                this._soften(image, amount / pixel);
                part.width = image.width;
                part.height = image.height;
                part.getContext('2d').putImageData(image, 0, 0);
            } catch (_) {}
        },

        _soften(image, amount) {
            const { width, height, data } = image;
            const reach = Math.ceil(amount * 3);
            const weights = Array.from({ length: reach * 2 + 1 }, (_, i) => Math.exp(-((i - reach) ** 2) / (2 * amount * amount)));
            const total = weights.reduce((sum, v) => sum + v, 0);
            const across = new Float32Array(data.length);
            const pass = (from, to, length, lines, along, between) => {
                for (let line = 0; line < lines; line++) {
                    for (let at = 0; at < length; at++) {
                        const target = line * between + at * along;
                        for (let color = 0; color < 3; color++) {
                            let sum = 0;
                            for (let i = -reach; i <= reach; i++) {
                                sum += weights[i + reach] * from[line * between + limit(at + i, 0, length - 1) * along + color];
                            }
                            to[target + color] = sum / total;
                        }
                    }
                }
            };
            pass(data, across, width, height, 4, width * 4);
            pass(across, data, height, width, width * 4, 4);
        },

        _blurPart(part, area, rect, strength) {
            const short = Math.min(rect.width, rect.height);
            const x = area.x * rect.width;
            const y = area.y * rect.height;
            const w = area.width * rect.width;
            const h = area.height * rect.height;
            const fade = limit(FADE * Math.min(w, h), LEAST_FADE * short, MOST_FADE * short);
            const left = Math.min(fade, x);
            const top = Math.min(fade, y);
            const right = Math.min(fade, rect.width - x - w);
            const bottom = Math.min(fade, rect.height - y - h);
            this._place(part, { left: x - left, top: y - top, width: w + left + right, height: h + top + bottom });
            const sides = [top, right, bottom, left].map((v) => `${Math.max(0, v).toFixed(2)}px`).join(' ');
            part.style.webkitMaskBoxImageWidth = sides;
            if (DRAWS_ITSELF) return;
            const amount = `blur(${(short * STRONGEST * strength / 100).toFixed(2)}px)`;
            part.style.webkitBackdropFilter = amount;
            part.style.backdropFilter = amount;
        },

        _corners() {
            const at = this.edit.corners.map((mark) => mark.getBoundingClientRect());
            return {
                x: at[0].left,
                y: at[0].top,
                ax: at[1].left - at[0].left,
                ay: at[1].top - at[0].top,
                bx: at[2].left - at[0].left,
                by: at[2].top - at[0].top,
            };
        },

        _at(e) {
            const c = this._corners();
            const size = c.ax * c.by - c.bx * c.ay || 1;
            const dx = e.clientX - c.x;
            const dy = e.clientY - c.y;
            return {
                x: limit((dx * c.by - dy * c.bx) / size, 0, 1),
                y: limit((dy * c.ax - dx * c.ay) / size, 0, 1),
            };
        },

        _angle(gx, gy) {
            const c = this._corners();
            const x = gx * (c.ax / (Math.hypot(c.ax, c.ay) || 1)) + gy * (c.bx / (Math.hypot(c.bx, c.by) || 1));
            const y = gx * (c.ay / (Math.hypot(c.ax, c.ay) || 1)) + gy * (c.by / (Math.hypot(c.bx, c.by) || 1));
            return (Math.atan2(y, x) * 180) / Math.PI;
        },

        _drawBoxes() {
            const edit = this.edit;
            if (!edit) return;
            const px = 1 / edit.scale;
            edit.boxes.textContent = '';
            edit.value.areas.forEach((area, i) => {
                const picked = i === edit.picked;
                const box = document.createElement('div');
                box.dataset.box = i;
                box.style.cssText = `position: absolute; cursor: move; border: ${1.5 * px}px solid ${picked ? '#fff' : 'rgba(255, 255, 255, 0.5)'}; box-shadow: 0 0 0 ${px}px rgba(0, 0, 0, 0.45);`;
                if (picked) {
                    for (const [name, x, y] of GRIPS) {
                        const grip = document.createElement('span');
                        grip.dataset.grip = name;
                        const turn = Math.round(this._angle(x * 2 - 1, y * 2 - 1) / 45);
                        grip.style.cssText = `position: absolute; left: ${x * 100}%; top: ${y * 100}%; width: ${10 * px}px; height: ${10 * px}px; margin: ${-5 * px}px; background: #fff; border: ${px}px solid #27272a; cursor: ${CURSORS[((turn % 4) + 4) % 4]};`;
                        box.appendChild(grip);
                    }
                    const remove = document.createElement('button');
                    remove.type = 'button';
                    remove.title = 'Remove this area';
                    remove.dataset.remove = i;
                    const place = area.y > 0.1 ? `bottom: calc(100% + ${9 * px}px)` : (area.y + area.height < 0.9 ? `top: calc(100% + ${9 * px}px)` : `top: ${9 * px}px`);
                    remove.style.cssText = `position: absolute; right: ${-5 * px}px; ${place}; width: ${22 * px}px; height: ${22 * px}px; padding: ${4 * px}px; border-radius: ${4 * px}px; background: #18181b; color: #f4f4f5; border: ${px}px solid #52525b; cursor: pointer;`;
                    remove.innerHTML = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" style="width: 100%; height: 100%; pointer-events: none;"><line x1="19" y1="5" x2="5" y2="19"></line><line x1="5" y1="5" x2="19" y2="19"></line></svg>';
                    box.appendChild(remove);
                }
                edit.boxes.appendChild(box);
            });
            this._placeBoxes();
        },

        _placeBoxes() {
            const edit = this.edit;
            edit.value.areas.forEach((area, i) => {
                const box = edit.boxes.children[i];
                if (!box) return;
                box.style.left = `${area.x * 100}%`;
                box.style.top = `${area.y * 100}%`;
                box.style.width = `${area.width * 100}%`;
                box.style.height = `${area.height * 100}%`;
            });
        },

        _change(areas) {
            this.edit.value = { ...this.edit.value, areas };
        },

        _tell() {
            this.edit?.onChange(this.edit.value.areas);
        },

        _drag(drag, at) {
            const from = drag.area;
            const dx = at.x - drag.from.x;
            const dy = at.y - drag.from.y;
            if (drag.grip === 'move') {
                return { ...from, x: limit(from.x + dx, 0, 1 - from.width), y: limit(from.y + dy, 0, 1 - from.height) };
            }
            let [left, top, right, bottom] = [from.x, from.y, from.x + from.width, from.y + from.height];
            if (drag.grip.includes('w')) left = limit(left + dx, 0, 1);
            if (drag.grip.includes('e')) right = limit(right + dx, 0, 1);
            if (drag.grip.includes('n')) top = limit(top + dy, 0, 1);
            if (drag.grip.includes('s')) bottom = limit(bottom + dy, 0, 1);
            return { x: Math.min(left, right), y: Math.min(top, bottom), width: Math.abs(right - left), height: Math.abs(bottom - top) };
        },

        _listen(picture) {
            for (const name of ['click', 'dblclick', 'mousedown', 'mousemove', 'contextmenu']) {
                picture.addEventListener(name, (e) => e.stopPropagation());
            }
            picture.addEventListener('pointerdown', (e) => {
                const edit = this.edit;
                if (e.button !== 0 || !edit) return;
                e.preventDefault();
                e.stopPropagation();
                const remove = e.target.closest('[data-remove]');
                if (remove) {
                    this._change(edit.value.areas.filter((_, i) => i !== Number(remove.dataset.remove)));
                    edit.picked = edit.value.areas.length - 1;
                    this._drawBoxes();
                    this._tell();
                    return;
                }
                const at = this._at(e);
                const box = e.target.closest('[data-box]');
                if (box) {
                    edit.picked = Number(box.dataset.box);
                    edit.drag = { grip: e.target.dataset.grip || 'move', from: at, area: edit.value.areas[edit.picked] };
                } else {
                    const area = { x: at.x, y: at.y, width: 0, height: 0 };
                    this._change([...edit.value.areas, area]);
                    edit.picked = edit.value.areas.length - 1;
                    edit.drag = { grip: 'se', from: at, area, isNew: true };
                }
                this._drawBoxes();
                picture.setPointerCapture(e.pointerId);
            });
            picture.addEventListener('pointermove', (e) => {
                e.stopPropagation();
                const edit = this.edit;
                if (!edit?.drag) return;
                const area = this._drag(edit.drag, this._at(e));
                this._change(edit.value.areas.map((a, i) => (i === edit.picked ? area : a)));
                this._placeBoxes();
            });
            const end = () => {
                const edit = this.edit;
                if (!edit?.drag) return;
                const before = edit.drag;
                edit.drag = null;
                const area = edit.value.areas[edit.picked];
                const tooSmall = area.width < SMALLEST || area.height < SMALLEST;
                if (tooSmall && before.isNew) {
                    this._change(edit.value.areas.filter((_, i) => i !== edit.picked));
                    edit.picked = edit.value.areas.length - 1;
                } else if (tooSmall) {
                    const width = Math.max(area.width, SMALLEST);
                    const height = Math.max(area.height, SMALLEST);
                    const fixed = { x: Math.min(area.x, 1 - width), y: Math.min(area.y, 1 - height), width, height };
                    this._change(edit.value.areas.map((a, i) => (i === edit.picked ? fixed : a)));
                }
                this._drawBoxes();
                if (!(tooSmall && before.isNew)) this._tell();
            };
            picture.addEventListener('pointerup', end);
            picture.addEventListener('pointercancel', end);
        },
    };

    window.__hybridcutBlur = blur;
})();
