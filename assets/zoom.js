(function () {
    const MOST = 10;
    const TELL_EVERY = 60;
    const limit = (v, low, high) => Math.max(low, Math.min(high, v));

    const zoom = {
        clips: [],
        edit: null,
        _running: false,
        _shown: '',

        setClips(clips) {
            this.clips = clips || [];
            this._start();
        },

        open(clip, area, onChange) {
            this.close();
            const orient = document.getElementById('hybridcut-video-orient');
            if (!orient) return;
            const picture = document.createElement('div');
            picture.className = 'absolute inset-0 select-none pointer-events-auto cursor-grab active:cursor-grabbing';
            picture.style.cssText = 'z-index: 40; touch-action: none;';
            orient.appendChild(picture);
            this.edit = { clip, area, onChange, picture, drag: null, told: 0, waiting: 0, opened: performance.now() };
            this._listen(picture);
            const crop = document.getElementById('hybridcut-crop-overlay');
            if (crop) crop.style.visibility = 'hidden';
            this._start();
        },

        setArea(area) {
            if (this.edit) this.edit.area = area;
        },

        _shownArea(area) {
            const size = Math.max(area.width, area.height);
            return this._area(area.x + (area.width - size) / 2, area.y + (area.height - size) / 2, size);
        },

        close() {
            if (!this.edit) return;
            clearTimeout(this.edit.waiting);
            this.edit.picture.remove();
            this.edit = null;
            const crop = document.getElementById('hybridcut-crop-overlay');
            if (crop) crop.style.visibility = '';
        },

        _start() {
            if (this._running) return;
            this._running = true;
            const step = () => {
                if (this.edit && !document.getElementById('clip-zoom-box') && performance.now() - this.edit.opened > 1000) this.close();
                this._show();
                if (this.clips.length || this.edit) {
                    requestAnimationFrame(step);
                } else {
                    this._running = false;
                }
            };
            step();
        },

        _areaNow() {
            const timeline = window.__hybridcutTimeline;
            if (!timeline || (!this.clips.length && !this.edit)) return null;
            const t = timeline.getCurrentTime() || 0;
            const holds = (c) => t >= c.start - 0.001 && t < c.end - 0.001;
            const order = timeline._order || [];
            const now = order[timeline._orderIndex];
            const playing = now && now.id && holds(now) ? now : order.find((c) => c.id && holds(c));
            const isNow = (c) => (playing ? c.id === playing.id : holds(c));
            if (this.edit && isNow(this.edit.clip)) return this.edit.area;
            return this.clips.find((c) => c.id !== this.edit?.clip.id && isNow(c))?.area || null;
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

        _show() {
            const frame = document.getElementById('hybridcut-zoom-frame');
            const layer = document.getElementById('hybridcut-zoom-layer');
            if (!frame || !layer) return;
            const wanted = this._areaNow();
            if (this.edit) this.edit.picture.style.display = wanted === this.edit.area ? '' : 'none';
            const area = wanted && this._shownArea(wanted);
            let move = '';
            let cut = '';
            if (area && area.width < 0.9995) {
                const rect = this._pictureRect(frame);
                const scale = 1 / area.width;
                const x = rect.left - scale * (rect.left + area.x * rect.width);
                const y = rect.top - scale * (rect.top + area.y * rect.height);
                move = `translate(${x.toFixed(2)}px, ${y.toFixed(2)}px) scale(${scale})`;
                cut = `inset(${rect.top.toFixed(2)}px ${rect.left.toFixed(2)}px)`;
            }
            if (this._shown === move + cut && layer.style.transform === (move ? this._applied : '')) return;
            this._shown = move + cut;
            layer.style.transformOrigin = '0 0';
            layer.style.transform = move;
            frame.style.clipPath = cut;
            this._applied = layer.style.transform;
        },

        _area(x, y, size) {
            return { x: limit(x, 0, 1 - size), y: limit(y, 0, 1 - size), width: size, height: size };
        },

        _pointer() {
            const orient = document.getElementById('hybridcut-video-orient');
            const seen = orient.getBoundingClientRect();
            const turned = getComputedStyle(orient).transform;
            const back = new DOMMatrix(turned === 'none' ? '' : turned).inverse();
            const rect = this._pictureRect(orient);
            const middle = { x: seen.left + seen.width / 2, y: seen.top + seen.height / 2 };
            const half = { x: orient.clientWidth / 2 - rect.left, y: orient.clientHeight / 2 - rect.top };
            const at = (e) => {
                const p = back.transformPoint({ x: e.clientX - middle.x, y: e.clientY - middle.y });
                return { x: (p.x + half.x) / rect.width, y: (p.y + half.y) / rect.height };
            };
            return { rect, at };
        },

        _tell(done) {
            const edit = this.edit;
            if (!edit) return;
            clearTimeout(edit.waiting);
            if (!done) edit.waiting = setTimeout(() => this._tell(true), 300);
            if (!done && performance.now() - edit.told < TELL_EVERY) return;
            edit.told = performance.now();
            edit.onChange({ ...edit.area, done });
        },

        _listen(picture) {
            for (const name of ['click', 'dblclick', 'mousedown', 'mousemove']) {
                picture.addEventListener(name, (e) => e.stopPropagation());
            }
            picture.addEventListener('wheel', (e) => {
                e.preventDefault();
                e.stopPropagation();
                if (!this.edit || this.edit.drag) return;
                const area = this._shownArea(this.edit.area);
                const at = this._pointer().at(e);
                const lines = e.deltaMode === 1 ? 30 : 1;
                const size = limit(area.width * Math.exp(limit(e.deltaY * lines, -150, 150) * 0.0012), 1 / MOST, 1);
                const x = limit(at.x, 0, 1);
                const y = limit(at.y, 0, 1);
                this.edit.area = this._area(area.x + x * (area.width - size), area.y + y * (area.width - size), size);
                this._tell(false);
            }, { passive: false });
            picture.addEventListener('pointerdown', (e) => {
                if (e.button !== 0 || !this.edit) return;
                e.preventDefault();
                e.stopPropagation();
                const pointer = this._pointer();
                this.edit.drag = { at: pointer.at, from: pointer.at(e), area: this._shownArea(this.edit.area) };
                picture.setPointerCapture(e.pointerId);
            });
            picture.addEventListener('pointermove', (e) => {
                e.stopPropagation();
                const drag = this.edit?.drag;
                if (!drag) return;
                const at = drag.at(e);
                const { x, y, width } = drag.area;
                this.edit.area = this._area(x - (at.x - drag.from.x) * width, y - (at.y - drag.from.y) * width, width);
            });
            const end = () => {
                if (!this.edit?.drag) return;
                this.edit.drag = null;
                this._tell(true);
            };
            picture.addEventListener('pointerup', end);
            picture.addEventListener('pointercancel', end);
        },
    };

    window.__hybridcutZoom = zoom;
})();
