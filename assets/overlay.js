(function () {
    const SMALLEST_TEXT = 0.015;
    const SMALLEST_IMAGE = 0.02;
    const LINE = 1.2;
    const limit = (v, low, high) => Math.max(low, Math.min(high, v));
    const GRIPS = [['nw', 0, 0, 'nwse'], ['ne', 1, 0, 'nesw'], ['sw', 0, 1, 'nesw'], ['se', 1, 1, 'nwse']];
    const images = new Map();
    const scratch = document.createElement('canvas');

    const overlay = {
        clips: [],
        edit: null,
        frame: null,
        port: 0,
        _running: false,
        _drawn: '',
        _loads: 0,

        setFrame(frame, port) {
            this.frame = frame;
            this.port = port;
            this._start();
        },

        setClips(clips) {
            this.clips = clips || [];
            this._start();
        },

        open(clip, items, onChange) {
            this.close();
            const container = document.getElementById('hybridcut-canvas-container');
            if (!container) return;
            const picture = document.createElement('div');
            picture.className = 'select-none pointer-events-auto';
            picture.style.cssText = 'position: absolute; z-index: 40; touch-action: none; cursor: default;';
            container.style.isolation = 'isolate';
            container.appendChild(picture);
            this.edit = { clip, items, onChange, picture, picked: items.length - 1, drag: null, opened: performance.now() };
            this._listen(picture);
            this._start();
            this._drawBoxes();
        },

        setItems(items, picked) {
            const edit = this.edit;
            if (!edit) return;
            const sameBoxes = items.length === edit.items.length && picked === edit.picked;
            edit.items = items;
            edit.picked = picked;
            if (!sameBoxes) edit.drag = null;
            if (sameBoxes) this._placeBoxes();
            else this._drawBoxes();
        },

        close() {
            if (!this.edit) return;
            this.edit.picture.remove();
            this.edit = null;
        },

        async render(items, width, height) {
            await Promise.all(items.filter((item) => item.kind === 'image').map((item) => this._loaded(item.path)));
            const canvas = document.createElement('canvas');
            this._draw(canvas, items, width, height);
            const blob = await new Promise((done) => canvas.toBlob(done, 'image/png'));
            if (!blob) throw new Error('The picture could not be made.');
            return new Promise((done, failed) => {
                const reader = new FileReader();
                reader.onload = () => done(reader.result.slice(reader.result.indexOf(',') + 1));
                reader.onerror = () => failed(reader.error);
                reader.readAsDataURL(blob);
            });
        },

        _image(path) {
            if (images.has(path)) return images.get(path);
            const image = new Image();
            image.crossOrigin = 'anonymous';
            image.done = new Promise((done, failed) => {
                image.onload = () => {
                    this._loads++;
                    done(image);
                };
                image.onerror = () => {
                    images.delete(path);
                    failed(new Error(`This image could not be opened:\n${path}`));
                };
            });
            image.done.catch(() => {});
            images.set(path, image);
            image.src = `http://127.0.0.1:${this.port}/file?path=${encodeURIComponent(path)}&t=${Date.now()}`;
            return image;
        },

        _loaded(path) {
            return this._image(path).done;
        },

        _measure(ctx, item, width, height) {
            if (item.kind === 'image') {
                const image = this._image(item.path);
                if (!image.naturalWidth) return null;
                const w = Math.max(1, item.size * width);
                return { image, w, h: Math.max(1, (w * image.naturalHeight) / image.naturalWidth) };
            }
            const px = Math.max(1, item.size * height);
            const lines = item.text.split('\n');
            ctx.font = `700 ${px}px "${item.font.replace(/["\\]/g, '')}", sans-serif`;
            const widest = Math.max(...lines.map((line) => ctx.measureText(line).width), px * 0.3);
            return { px, lines, w: widest + px * 0.6, h: lines.length * px * LINE + px * 0.16, font: ctx.font };
        },

        _paint(ctx, item, size, left, top) {
            if (size.image) {
                ctx.imageSmoothingEnabled = true;
                ctx.imageSmoothingQuality = 'high';
                ctx.drawImage(size.image, left, top, size.w, size.h);
                return;
            }
            const { px, lines, w, h } = size;
            if (item.style === 'box') {
                ctx.fillStyle = 'rgba(0, 0, 0, 0.62)';
                ctx.beginPath();
                if (ctx.roundRect) ctx.roundRect(left, top, w, h, px * 0.12);
                else ctx.rect(left, top, w, h);
                ctx.fill();
            }
            ctx.font = size.font;
            ctx.textAlign = 'center';
            ctx.textBaseline = 'alphabetic';
            const shape = ctx.measureText('Hg');
            const up = shape.fontBoundingBoxAscent || px * 0.9;
            const down = shape.fontBoundingBoxDescent || px * 0.22;
            const at = lines.map((line, i) => [line, left + w / 2, top + px * 0.08 + px * LINE * (i + 0.5) + (up - down) / 2]);
            if (item.style === 'outline') {
                ctx.lineJoin = 'round';
                ctx.lineWidth = px * 0.12;
                ctx.strokeStyle = '#111111';
                for (const line of at) ctx.strokeText(...line);
            }
            ctx.fillStyle = item.color;
            for (const line of at) ctx.fillText(...line);
        },

        _draw(canvas, items, width, height) {
            canvas.width = width;
            canvas.height = height;
            const ctx = canvas.getContext('2d');
            for (const item of items) {
                const size = this._measure(ctx, item, width, height);
                if (!size) continue;
                const left = Math.round(item.x * width - size.w / 2);
                const top = Math.round(item.y * height - size.h / 2);
                const alpha = limit(item.opacity / 100, 0, 1);
                if (alpha >= 1) {
                    this._paint(ctx, item, size, left, top);
                    continue;
                }
                const edge = Math.ceil((size.px || 0) * 0.1);
                scratch.width = Math.ceil(size.w) + edge * 2;
                scratch.height = Math.ceil(size.h) + edge * 2;
                this._paint(scratch.getContext('2d'), item, size, edge, edge);
                ctx.globalAlpha = alpha;
                ctx.drawImage(scratch, left - edge, top - edge);
                ctx.globalAlpha = 1;
            }
        },

        _start() {
            if (this._running) return;
            this._running = true;
            const step = () => {
                if (this.edit && !document.getElementById('clip-overlay-bar') && performance.now() - this.edit.opened > 1000) this.close();
                this._show();
                if (this.clips.length || this.edit) {
                    requestAnimationFrame(step);
                } else {
                    this._running = false;
                }
            };
            step();
        },

        _itemsNow() {
            const timeline = window.__hybridcutTimeline;
            if (!timeline || (!this.clips.length && !this.edit)) return null;
            const t = timeline.getCurrentTime() || 0;
            const holds = (c) => t >= c.start - 0.001 && t < c.end - 0.001;
            const order = timeline._order || [];
            const now = order[timeline._orderIndex];
            const playing = now && now.id && holds(now) ? now : order.find((c) => c.id && holds(c));
            const isNow = (c) => (playing ? c.id === playing.id : holds(c));
            if (this.edit && isNow(this.edit.clip)) return this.edit.items;
            return this.clips.find((c) => c.id !== this.edit?.clip.id && isNow(c))?.overlay || null;
        },

        _outputRect(container) {
            const { sourceWidth, sourceHeight, x, y, width, height } = this.frame;
            const scale = Math.min(container.clientWidth / sourceWidth, container.clientHeight / sourceHeight);
            return {
                left: (container.clientWidth - sourceWidth * scale) / 2 + x * scale,
                top: (container.clientHeight - sourceHeight * scale) / 2 + y * scale,
                width: width * scale,
                height: height * scale,
            };
        },

        _place(el, rect) {
            for (const side of ['left', 'top', 'width', 'height']) {
                const value = `${rect[side].toFixed(2)}px`;
                if (el.style[side] !== value) el.style[side] = value;
            }
        },

        _show() {
            const container = document.getElementById('hybridcut-canvas-container');
            const layer = document.getElementById('hybridcut-overlay-layer');
            if (!container || !layer || !this.frame) return;
            const items = this._itemsNow();
            const rect = this._outputRect(container);
            const edit = this.edit;
            if (edit) {
                edit.picture.style.display = items === edit.items ? '' : 'none';
                this._place(edit.picture, rect);
            }
            layer.style.display = items && items.length ? '' : 'none';
            if (!items || !items.length) return;
            this._place(layer, rect);
            const { width, height } = this.frame;
            let canvas = layer.firstElementChild;
            if (!canvas) {
                canvas = document.createElement('canvas');
                canvas.style.cssText = 'position: absolute; inset: 0; width: 100%; height: 100%;';
                layer.appendChild(canvas);
                this._drawn = '';
            }
            const wanted = JSON.stringify([items, width, height, this._loads]);
            if (this._drawn === wanted) return;
            this._drawn = wanted;
            this._draw(canvas, items, width, height);
            if (items === edit?.items) this._placeBoxes();
        },

        _drawBoxes() {
            const edit = this.edit;
            if (!edit) return;
            edit.picture.textContent = '';
            edit.items.forEach((item, i) => {
                const picked = i === edit.picked;
                const box = document.createElement('div');
                box.dataset.box = i;
                box.style.cssText = `position: absolute; cursor: move; border: 1.5px solid ${picked ? '#fff' : 'transparent'};${picked ? ' box-shadow: 0 0 0 1px rgba(0, 0, 0, 0.45);' : ''}`;
                if (picked) {
                    for (const [name, x, y, cursor] of GRIPS) {
                        const grip = document.createElement('span');
                        grip.dataset.grip = name;
                        grip.style.cssText = `position: absolute; left: ${x * 100}%; top: ${y * 100}%; width: 10px; height: 10px; margin: -5px; background: #fff; border: 1px solid #27272a; cursor: ${cursor}-resize;`;
                        box.appendChild(grip);
                    }
                    const remove = document.createElement('button');
                    remove.type = 'button';
                    remove.title = 'Remove';
                    remove.dataset.remove = i;
                    remove.style.cssText = 'position: absolute; right: -5px; width: 22px; height: 22px; padding: 4px; border-radius: 4px; background: #18181b; color: #f4f4f5; border: 1px solid #52525b; cursor: pointer;';
                    remove.innerHTML = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" style="width: 100%; height: 100%; pointer-events: none;"><line x1="19" y1="5" x2="5" y2="19"></line><line x1="5" y1="5" x2="19" y2="19"></line></svg>';
                    box.appendChild(remove);
                }
                edit.picture.appendChild(box);
            });
            this._placeBoxes();
        },

        _placeBoxes() {
            const edit = this.edit;
            if (!edit || !this.frame) return;
            const { width, height } = this.frame;
            const ctx = scratch.getContext('2d');
            edit.items.forEach((item, i) => {
                const box = edit.picture.children[i];
                if (!box) return;
                const size = this._measure(ctx, item, width, height) || { w: item.size * width, h: item.size * width };
                const w = size.w / width;
                const h = size.h / height;
                box.style.left = `${(item.x - w / 2) * 100}%`;
                box.style.top = `${(item.y - h / 2) * 100}%`;
                box.style.width = `${w * 100}%`;
                box.style.height = `${h * 100}%`;
                const remove = box.querySelector('[data-remove]');
                if (!remove) return;
                const above = item.y - h / 2 > 0.1;
                const below = item.y + h / 2 < 0.9;
                remove.style.bottom = above ? 'calc(100% + 9px)' : '';
                remove.style.top = above ? '' : (below ? 'calc(100% + 9px)' : '9px');
            });
        },

        _tell() {
            this.edit?.onChange({ items: this.edit.items, picked: this.edit.picked });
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
                if (document.activeElement && document.activeElement !== document.body) document.activeElement.blur();
                const remove = e.target.closest('[data-remove]');
                if (remove) {
                    edit.items = edit.items.filter((_, i) => i !== Number(remove.dataset.remove));
                    edit.picked = edit.items.length - 1;
                    this._drawBoxes();
                    this._tell();
                    return;
                }
                const box = e.target.closest('[data-box]');
                const picked = box ? Number(box.dataset.box) : -1;
                if (box) {
                    const rect = picture.getBoundingClientRect();
                    const item = edit.items[picked];
                    const middle = { x: rect.left + item.x * rect.width, y: rect.top + item.y * rect.height };
                    edit.drag = {
                        resizes: Boolean(e.target.dataset.grip),
                        from: { x: e.clientX, y: e.clientY },
                        item,
                        rect,
                        middle,
                        reach: Math.max(6, Math.hypot(e.clientX - middle.x, e.clientY - middle.y)),
                    };
                    picture.setPointerCapture(e.pointerId);
                }
                if (picked !== edit.picked) {
                    edit.picked = picked;
                    this._drawBoxes();
                    this._tell();
                }
            });
            picture.addEventListener('pointermove', (e) => {
                e.stopPropagation();
                const edit = this.edit;
                const drag = edit?.drag;
                if (!drag) return;
                const { item, rect } = drag;
                let changed;
                if (drag.resizes) {
                    const reach = Math.hypot(e.clientX - drag.middle.x, e.clientY - drag.middle.y);
                    const least = item.kind === 'image' ? SMALLEST_IMAGE : SMALLEST_TEXT;
                    changed = { ...item, size: limit((item.size * reach) / drag.reach, least, 3) };
                } else {
                    changed = {
                        ...item,
                        x: limit(item.x + (e.clientX - drag.from.x) / rect.width, 0, 1),
                        y: limit(item.y + (e.clientY - drag.from.y) / rect.height, 0, 1),
                    };
                }
                drag.moved = true;
                edit.items = edit.items.map((it, i) => (i === edit.picked ? changed : it));
                this._placeBoxes();
            });
            const end = () => {
                const edit = this.edit;
                if (!edit?.drag) return;
                const { moved } = edit.drag;
                edit.drag = null;
                if (moved) this._tell();
            };
            picture.addEventListener('pointerup', end);
            picture.addEventListener('pointercancel', end);
        },
    };

    window.__hybridcutOverlay = overlay;
})();
