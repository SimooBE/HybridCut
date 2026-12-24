// HybridCut Color Grading Engine (WebGL2 + Auto-Balance)
(function () {
    const VERTEX_SHADER_SRC = `#version 300 es
    in vec2 a_pos;
    out vec2 v_uv;
    void main() {
        v_uv = vec2(a_pos.x * 0.5 + 0.5, 0.5 - a_pos.y * 0.5);
        gl_Position = vec4(a_pos, 0.0, 1.0);
    }`;

    const FRAGMENT_SHADER_SRC = `#version 300 es
    precision highp float;
    in vec2 v_uv;
    out vec4 outColor;

    uniform sampler2D u_videoTex;
    uniform sampler2D u_curveTex;

    uniform float u_temp;
    uniform float u_tint;
    uniform vec4 u_lift;   // r, g, b, master
    uniform vec4 u_gamma;  // r, g, b, master
    uniform vec4 u_gain;   // r, g, b, master
    uniform vec4 u_offset; // r, g, b, master
    uniform float u_lumaMix;
    uniform float u_shadows;
    uniform float u_highlights;
    uniform float u_contrast;
    uniform float u_pivot;
    uniform int u_hasCurves;
    uniform float u_hue;
    uniform float u_saturation;
    uniform float u_colorBoost;
    uniform float u_midtoneDetail;
    uniform vec2 u_texelSize;

    uniform int u_gradeEnabled;
    uniform int u_splitEnabled;
    uniform float u_splitPos;
    uniform vec3 u_splitColor;

    vec3 applyColorGrade(vec3 rgbIn) {
        vec3 c = clamp(rgbIn, 0.0, 1.0);

        // 1. White Balance (Temperature & Tint) with Rec.709 Luma Preservation
        if (abs(u_temp) > 0.0001 || abs(u_tint) > 0.0001) {
            float temp = clamp(u_temp / 100.0, -1.0, 1.0);
            float tint = clamp(u_tint / 100.0, -1.0, 1.0);
            float gr = max(0.1, 1.0 + 0.28 * temp + 0.12 * tint);
            float gg = max(0.1, 1.0 - 0.18 * tint + 0.02 * temp);
            float gb = max(0.1, 1.0 - 0.28 * temp + 0.12 * tint);
            float lumaScale = max(0.1, 0.2126 * gr + 0.7152 * gg + 0.0722 * gb);
            c.r *= gr / lumaScale;
            c.g *= gg / lumaScale;
            c.b *= gb / lumaScale;
        }

        float lumaMix = clamp(u_lumaMix / 100.0, 0.0, 1.0);
        const vec3 lumaWeights = vec3(0.2126, 0.7152, 0.0722);

        // 2a. Offset (Global printer light)
        if (dot(abs(u_offset), vec4(1.0)) > 0.0001) {
            float dl = dot(u_offset.rgb, lumaWeights);
            vec3 d = (u_offset.rgb - lumaMix * dl) + vec3(u_offset.a);
            c += 0.45 * d;
        }

        // 2b. Lift (Shadows pivot around white 1.0)
        if (dot(abs(u_lift), vec4(1.0)) > 0.0001) {
            float dl = dot(u_lift.rgb, lumaWeights);
            vec3 l = 0.45 * ((u_lift.rgb - lumaMix * dl) + vec3(u_lift.a));
            c = c * (1.0 - l) + l;
        }

        // 2c. Gain (Highlights scale around black 0.0)
        if (dot(abs(u_gain), vec4(1.0)) > 0.0001) {
            float dl = dot(u_gain.rgb, lumaWeights);
            vec3 g = max(vec3(0.05), vec3(1.0) + 0.85 * ((u_gain.rgb - lumaMix * dl) + vec3(u_gain.a)));
            c *= g;
        }

        // 2d. Gamma (Midtones power law)
        if (dot(abs(u_gamma), vec4(1.0)) > 0.0001) {
            float dl = dot(u_gamma.rgb, lumaWeights);
            vec3 gm = clamp((u_gamma.rgb - lumaMix * dl) + vec3(u_gamma.a), -1.0, 1.0);
            vec3 expVal = pow(vec3(2.0), -1.35 * gm);
            c = pow(clamp(c, 0.0, 1.0), expVal);
        }

        // 3. Shadows & Highlights Tonal Zone Recovery
        if (abs(u_shadows) > 0.0001 || abs(u_highlights) > 0.0001) {
            float y = clamp(dot(c, lumaWeights), 0.0, 1.0);
            float sh = clamp(u_shadows / 100.0, -1.0, 1.0) * 0.35;
            float hl = clamp(u_highlights / 100.0, -1.0, 1.0) * 0.35;
            float invY = 1.0 - y;
            float wShadow = invY * invY * invY;
            float wHighlight = y * y * y;
            float delta = sh * wShadow * (1.0 - y * 0.5) + hl * wHighlight * (1.0 - y * 0.35);
            c += vec3(delta);
        }

        // 4. Contrast & Pivot (S-Curve)
        if (abs(u_contrast) > 0.0001) {
            float cNorm = clamp(u_contrast / 100.0, -1.0, 1.0);
            float cPower = cNorm >= 0.0 ? (1.0 + cNorm * 1.15) : max(0.15, 1.0 + cNorm * 0.72);
            float p = clamp(u_pivot, 0.1, 0.9);
            vec3 x = clamp(c, 0.0, 1.0);
            if (cPower >= 1.0) {
                for (int i = 0; i < 3; i++) {
                    float xi = x[i];
                    if (xi <= p) {
                        c[i] = p * pow(max(0.0, xi / p), cPower);
                    } else {
                        c[i] = 1.0 - (1.0 - p) * pow(max(0.0, (1.0 - xi) / (1.0 - p)), cPower);
                    }
                }
            } else {
                c = vec3(p) + (x - vec3(p)) * cPower;
            }
        }

        // 5. Custom Spline Curves (1D LUT Texture: R=Red, G=Green, B=Blue, A=Master)
        if (u_hasCurves == 1) {
            c = clamp(c, 0.0, 1.0);
            c.r = texture(u_curveTex, vec2(c.r, 0.5)).r;
            c.g = texture(u_curveTex, vec2(c.g, 0.5)).g;
            c.b = texture(u_curveTex, vec2(c.b, 0.5)).b;
            c.r = texture(u_curveTex, vec2(c.r, 0.5)).a;
            c.g = texture(u_curveTex, vec2(c.g, 0.5)).a;
            c.b = texture(u_curveTex, vec2(c.b, 0.5)).a;
        }

        // 6. Hue Rotation, Saturation & Color Boost (Skin-Protected Vibrance)
        if (abs(u_hue) > 0.0001 || abs(u_saturation) > 0.0001 || abs(u_colorBoost) > 0.0001) {
            c = clamp(c, 0.0, 1.0);
            float y = dot(c, lumaWeights);
            vec3 d = c - vec3(y);

            if (abs(u_hue) > 0.0001) {
                float theta = radians(u_hue);
                float cosA = cos(theta);
                float sinA = sin(theta);
                float cb = -0.1146 * d.r - 0.3854 * d.g + 0.5000 * d.b;
                float cr =  0.5000 * d.r - 0.4542 * d.g - 0.0458 * d.b;
                float cbRot = cb * cosA - cr * sinA;
                float crRot = cb * sinA + cr * cosA;
                d.r =  1.5748 * crRot;
                d.g = -0.1873 * cbRot - 0.4681 * crRot;
                d.b =  1.8556 * cbRot;
            }

            float satMult = max(0.0, 1.0 + u_saturation / 100.0);

            if (abs(u_colorBoost) > 0.0001) {
                float maxC = max(c.r, max(c.g, c.b));
                float minC = min(c.r, min(c.g, c.b));
                float curSat = clamp(maxC - minC, 0.0, 1.0);
                float vib = clamp(u_colorBoost / 100.0, -1.0, 1.0);
                float vibWeight = 1.0 - curSat * curSat;
                if (vib > 0.0 && c.r > c.g && c.g > c.b && (c.r - c.b) > 0.08) {
                    vibWeight *= 0.6;
                }
                satMult *= max(0.0, 1.0 + vib * vibWeight);
            }

            c = vec3(y) + d * satMult;
        }

        return clamp(c, 0.0, 1.0);
    }

    void main() {
        vec4 src = texture(u_videoTex, v_uv);

        if (u_splitEnabled == 1) {
            float dist = abs(v_uv.x - u_splitPos);
            if (dist < 0.0018) {
                outColor = vec4(u_splitColor, 1.0);
                return;
            }
            if (v_uv.x < u_splitPos) {
                outColor = src;
                return;
            }
        }

        if (u_gradeEnabled == 0) {
            outColor = src;
            return;
        }

        vec3 graded = applyColorGrade(src.rgb);

        // 7. Spatial Midtone Detail (Local Clarity / Softening)
        if (abs(u_midtoneDetail) > 0.5) {
            const vec3 lumaW = vec3(0.2126, 0.7152, 0.0722);
            vec2 stepUv = u_texelSize * 1.6;
            vec3 n1 = texture(u_videoTex, clamp(v_uv + vec2(stepUv.x, 0.0), 0.0, 1.0)).rgb;
            vec3 n2 = texture(u_videoTex, clamp(v_uv - vec2(stepUv.x, 0.0), 0.0, 1.0)).rgb;
            vec3 n3 = texture(u_videoTex, clamp(v_uv + vec2(0.0, stepUv.y), 0.0, 1.0)).rgb;
            vec3 n4 = texture(u_videoTex, clamp(v_uv - vec2(0.0, stepUv.y), 0.0, 1.0)).rgb;
            float yCenter = dot(src.rgb, lumaW);
            float yBlur = 0.25 * (dot(n1, lumaW) + dot(n2, lumaW) + dot(n3, lumaW) + dot(n4, lumaW));
            float detail = yCenter - yBlur;
            // Midtone bell curve weight: 4 * Y * (1 - Y) peaks at Y=0.5, 0 at 0 and 1
            float midWeight = 4.0 * yCenter * (1.0 - yCenter);
            float amount = (u_midtoneDetail / 100.0) * 1.6 * midWeight;
            graded = clamp(graded + vec3(detail * amount), 0.0, 1.0);
        }

        outColor = vec4(graded, src.a);
    }`;

    function evaluateMonotonicSplineJS(points, lutSize) {
        const nSamples = Math.max(2, lutSize || 256);
        if (!points || !points.length) {
            const arr = new Float32Array(nSamples);
            for (let i = 0; i < nSamples; i++) arr[i] = i / (nSamples - 1);
            return arr;
        }
        const sorted = points
            .map(p => ({ x: Math.max(0, Math.min(1, Number(p.x) || 0)), y: Math.max(0, Math.min(1, Number(p.y) || 0)) }))
            .sort((a, b) => a.x - b.x);

        const pts = [];
        for (const p of sorted) {
            if (pts.length > 0 && Math.abs(p.x - pts[pts.length - 1].x) < 1e-4) {
                pts[pts.length - 1].y = p.y;
            } else {
                pts.push(p);
            }
        }
        if (pts.length === 1) {
            const arr = new Float32Array(nSamples);
            arr.fill(pts[0].y);
            return arr;
        }

        const n = pts.length;
        const dx = new Float64Array(n - 1);
        const dy = new Float64Array(n - 1);
        const ms = new Float64Array(n - 1);
        for (let i = 0; i < n - 1; i++) {
            dx[i] = Math.max(1e-6, pts[i + 1].x - pts[i].x);
            dy[i] = pts[i + 1].y - pts[i].y;
            ms[i] = dy[i] / dx[i];
        }

        const c1 = new Float64Array(n);
        c1[0] = ms[0];
        c1[n - 1] = ms[n - 2];
        for (let i = 0; i < n - 2; i++) {
            const m0 = ms[i], m1 = ms[i + 1];
            if (m0 * m1 <= 0) {
                c1[i + 1] = 0;
            } else {
                const dx0 = dx[i], dx1 = dx[i + 1];
                const common = dx0 + dx1;
                c1[i + 1] = (3 * common) / ((common + dx1) / m0 + (common + dx0) / m1);
            }
        }

        for (let i = 0; i < n - 1; i++) {
            if (Math.abs(ms[i]) < 1e-9) {
                c1[i] = 0;
                c1[i + 1] = 0;
            } else {
                const alpha = c1[i] / ms[i];
                const beta = c1[i + 1] / ms[i];
                const hypot = Math.hypot(alpha, beta);
                if (hypot > 3.0) {
                    const tau = 3.0 / hypot;
                    c1[i] = tau * alpha * ms[i];
                    c1[i + 1] = tau * beta * ms[i];
                }
            }
        }

        const out = new Float32Array(nSamples);
        for (let sIdx = 0; sIdx < nSamples; sIdx++) {
            const x = sIdx / (nSamples - 1);
            let y;
            if (x <= pts[0].x) {
                y = pts[0].y;
            } else if (x >= pts[n - 1].x) {
                y = pts[n - 1].y;
            } else {
                let seg = 0;
                for (let i = 0; i < n - 1; i++) {
                    if (x >= pts[i].x && x <= pts[i + 1].x) {
                        seg = i;
                        break;
                    }
                }
                const h = dx[seg];
                const t = Math.max(0, Math.min(1, (x - pts[seg].x) / h));
                const t2 = t * t;
                const t3 = t2 * t;
                const h00 = 2 * t3 - 3 * t2 + 1;
                const h10 = t3 - 2 * t2 + t;
                const h01 = -2 * t3 + 3 * t2;
                const h11 = t3 - t2;
                y = h00 * pts[seg].y + h10 * h * c1[seg] + h01 * pts[seg + 1].y + h11 * h * c1[seg + 1];
            }
            out[sIdx] = Math.max(0, Math.min(1, y));
        }
        return out;
    }

    function isCurveNeutralJS(pts) {
        if (!pts || pts.length < 2) return true;
        if (pts.length === 2) {
            return Math.abs(pts[0].x) < 1e-3 && Math.abs(pts[0].y) < 1e-3 &&
                   Math.abs(pts[1].x - 1) < 1e-3 && Math.abs(pts[1].y - 1) < 1e-3;
        }
        return pts.every(p => Math.abs(p.x - p.y) < 1e-3);
    }

    const colorController = {
        state: {
            enabled: false,
            lift: { r: 0, g: 0, b: 0, master: 0 },
            gamma: { r: 0, g: 0, b: 0, master: 0 },
            gain: { r: 0, g: 0, b: 0, master: 0 },
            offset: { r: 0, g: 0, b: 0, master: 0 },
            luma_mix: 100,
            temperature: 0,
            tint: 0,
            contrast: 0,
            pivot: 0.435,
            midtone_detail: 0,
            color_boost: 0,
            shadows: 0,
            highlights: 0,
            saturation: 0,
            hue: 0,
            curves: {
                master: [{ x: 0, y: 0 }, { x: 1, y: 1 }],
                red: [{ x: 0, y: 0 }, { x: 1, y: 1 }],
                green: [{ x: 0, y: 0 }, { x: 1, y: 1 }],
                blue: [{ x: 0, y: 0 }, { x: 1, y: 1 }]
            }
        },
        splitEnabled: false,
        splitPos: 0.5,
        panelOpen: false,

        _canvas: null,
        _gl: null,
        _program: null,
        _videoTex: null,
        _curveTex: null,
        _uniforms: null,
        _curveLutBytes: new Uint8Array(256 * 4),
        _hasCurves: false,
        _rafId: null,
        _dirty: true,
        _boundVideo: null,
        _draggingSplit: false,
        _deckDragInitialized: false,
        _vao: null,

        init() {
            this.ensureCanvas();
            this.bindVideoEvents();
            this.initDeckDrag();
            this.startLoop();
        },

        hasAdjustments() {
            const s = this.state;
            if (!s) return false;
            const wheelActive = (w) => w && (
                Math.abs(w.r || 0) > 1e-4 || Math.abs(w.g || 0) > 1e-4 ||
                Math.abs(w.b || 0) > 1e-4 || Math.abs(w.master || 0) > 1e-4
            );
            return wheelActive(s.lift) || wheelActive(s.gamma) || wheelActive(s.gain) || wheelActive(s.offset)
                || Math.abs(s.temperature || 0) > 0.05
                || Math.abs(s.tint || 0) > 0.05
                || Math.abs(s.contrast || 0) > 0.05
                || Math.abs(s.midtone_detail || s.midtoneDetail || 0) > 0.05
                || Math.abs(s.color_boost || s.colorBoost || 0) > 0.05
                || Math.abs(s.shadows || 0) > 0.05
                || Math.abs(s.highlights || 0) > 0.05
                || Math.abs(s.saturation || 0) > 0.05
                || Math.abs(s.hue || 0) > 0.05
                || this._hasCurves;
        },

        isGradeActive() {
            if (this.splitEnabled && this.panelOpen) return true;
            const s = this.state;
            if (!s || !s.enabled) return false;
            return this.hasAdjustments();
        },

        setGradeState(payload) {
            if (!payload) return;
            if (payload.grade) {
                this.state = payload.grade;
                this.rebuildCurveTexture();
            }

            if (typeof payload.panelOpen === 'boolean') {
                this.panelOpen = payload.panelOpen;
            }

            const sp = (typeof payload.splitEnabled === 'boolean') ? payload.splitEnabled : payload.splitWipe;
            if (typeof sp === 'boolean') this.splitEnabled = sp;
            if (!this.panelOpen) {
                this.splitEnabled = false;
                this._draggingSplit = false;
            }

            if (typeof payload.splitPos === 'number') this.splitPos = Math.max(0.05, Math.min(0.95, payload.splitPos));

            this._dirty = true;
            this.ensureCanvas();
            this.updateSplitOverlayUI();
            this.renderFrame();
            if (this.isGradeActive() && !this._rafId) {
                this.startLoop();
            }
        },

        rebuildCurveTexture() {
            const curves = (this.state && this.state.curves) || {};
            const mPts = curves.master || [{ x: 0, y: 0 }, { x: 1, y: 1 }];
            const rPts = curves.red || [{ x: 0, y: 0 }, { x: 1, y: 1 }];
            const gPts = curves.green || [{ x: 0, y: 0 }, { x: 1, y: 1 }];
            const bPts = curves.blue || [{ x: 0, y: 0 }, { x: 1, y: 1 }];

            this._hasCurves = !(
                isCurveNeutralJS(mPts) &&
                isCurveNeutralJS(rPts) &&
                isCurveNeutralJS(gPts) &&
                isCurveNeutralJS(bPts)
            );

            const mLut = evaluateMonotonicSplineJS(mPts, 256);
            const rLut = evaluateMonotonicSplineJS(rPts, 256);
            const gLut = evaluateMonotonicSplineJS(gPts, 256);
            const bLut = evaluateMonotonicSplineJS(bPts, 256);

            for (let i = 0; i < 256; i++) {
                this._curveLutBytes[i * 4 + 0] = Math.round(rLut[i] * 255);
                this._curveLutBytes[i * 4 + 1] = Math.round(gLut[i] * 255);
                this._curveLutBytes[i * 4 + 2] = Math.round(bLut[i] * 255);
                this._curveLutBytes[i * 4 + 3] = Math.round(mLut[i] * 255);
            }

            if (this._gl && this._curveTex) {
                const gl = this._gl;
                gl.bindTexture(gl.TEXTURE_2D, this._curveTex);
                gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, 256, 1, 0, gl.RGBA, gl.UNSIGNED_BYTE, this._curveLutBytes);
            }
        },

        ensureCanvas() {
            const orientContainer = document.getElementById('hybridcut-video-orient');
            let canvas = document.getElementById('hybridcut-color-canvas');
            if (!canvas && orientContainer) {
                canvas = document.createElement('canvas');
                canvas.id = 'hybridcut-color-canvas';
                canvas.className = 'absolute inset-0 w-full h-full object-contain pointer-events-none z-20';
                canvas.style.cssText = 'position:absolute;inset:0;width:100%!important;height:100%!important;max-width:100%!important;max-height:100%!important;object-fit:contain!important;pointer-events:none;z-index:20;display:none;';
                orientContainer.appendChild(canvas);
            }
            if (canvas && (!this._canvas || this._canvas !== canvas || !this._gl)) {
                this._canvas = canvas;
                this.initWebGL(canvas);
            }

            // Ensure split-screen wipe handle overlay inside #hybridcut-canvas-container
            const outerContainer = document.getElementById('hybridcut-canvas-container');
            if (outerContainer && !document.getElementById('hybridcut-split-wipe-ui')) {
                const splitUi = document.createElement('div');
                splitUi.id = 'hybridcut-split-wipe-ui';
                splitUi.style.cssText = 'position:absolute;inset:0;pointer-events:none;z-index:25;display:none;';
                splitUi.innerHTML = `
                    <div id="hybridcut-split-badge-before" style="position:absolute;top:14px;left:50%;transform:translateX(-115%);padding:2px 8px;border-radius:6px;background:rgba(9,9,11,0.82);border:1px solid rgba(113,113,122,0.5);color:#a1a1aa;font-size:10px;font-family:monospace;font-weight:700;letter-spacing:0.08em;">ORIGINAL</div>
                    <div id="hybridcut-split-badge-after" style="position:absolute;top:14px;left:50%;transform:translateX(15%);padding:2px 8px;border-radius:6px;background:rgba(var(--accent-500-rgb),0.22);border:1px solid rgba(var(--accent-500-rgb),0.55);color:rgb(var(--accent-400-rgb));font-size:10px;font-family:monospace;font-weight:700;letter-spacing:0.08em;">GRADED</div>
                    <div id="hybridcut-split-handle" title="Drag to wipe Before / After comparison" style="position:absolute;top:0;bottom:0;left:50%;width:24px;transform:translateX(-50%);cursor:ew-resize;pointer-events:auto;display:flex;align-items:center;justify-content:center;">
                        <div style="width:26px;height:26px;border-radius:999px;background:#0f172a;border:2px solid rgb(var(--accent-500-rgb));box-shadow:0 4px 14px rgba(0,0,0,0.75);display:flex;align-items:center;justify-content:center;color:rgb(var(--accent-500-rgb));"><svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"><path d="M9 7 4 12l5 5"/><path d="M15 7l5 5-5 5"/></svg></div>
                    </div>
                `;
                outerContainer.appendChild(splitUi);

                const handle = splitUi.querySelector('#hybridcut-split-handle');
                if (handle) {
                    handle.addEventListener('mousedown', (e) => {
                        e.stopPropagation();
                        e.preventDefault();
                        this._draggingSplit = true;
                    });
                    handle.addEventListener('click', (e) => e.stopPropagation());
                }

                window.addEventListener('mousemove', (e) => {
                    if (!this._draggingSplit) return;
                    const videoEl = document.getElementById('hybridcut-video');
                    if (!videoEl) return;
                    const rect = this.getRenderedVideoRect(videoEl);
                    if (rect.width <= 10) return;
                    const relX = (e.clientX - rect.left) / rect.width;
                    this.splitPos = Math.max(0.05, Math.min(0.95, relX));
                    this._dirty = true;
                    this.updateSplitOverlayUI();
                    this.renderFrame(false);
                });

                window.addEventListener('mouseup', () => {
                    this._draggingSplit = false;
                });
            }
        },

        getRenderedVideoRect(videoEl) {
            const box = videoEl.getBoundingClientRect();
            const fc = document.getElementById('hybridcut-freeze-canvas');
            const fcVisible = Boolean(fc && fc.style.display === 'block' && fc.width > 0 && fc.height > 0);
            const vw = videoEl.videoWidth || (fcVisible ? fc.width : 16);
            const vh = videoEl.videoHeight || (fcVisible ? fc.height : 9);
            const videoRatio = vw / vh;
            const boxRatio = box.width / Math.max(1, box.height);
            let rw = box.width, rh = box.height, rx = box.left, ry = box.top;
            if (boxRatio > videoRatio) {
                rw = box.height * videoRatio;
                rx = box.left + (box.width - rw) * 0.5;
            } else {
                rh = box.width / videoRatio;
                ry = box.top + (box.height - rh) * 0.5;
            }
            return { left: rx, top: ry, width: rw, height: rh };
        },

        updateSplitOverlayUI() {
            const splitUi = document.getElementById('hybridcut-split-wipe-ui');
            if (!splitUi) return;
            const show = this.splitEnabled;
            splitUi.style.display = show ? 'block' : 'none';
            if (!show) return;

            const videoEl = document.getElementById('hybridcut-video');
            const outer = document.getElementById('hybridcut-canvas-container');
            if (!videoEl || !outer) return;

            const vRect = this.getRenderedVideoRect(videoEl);
            const oRect = outer.getBoundingClientRect();
            const splitX = (vRect.left - oRect.left) + vRect.width * this.splitPos;

            const handle = document.getElementById('hybridcut-split-handle');
            const beforeBadge = document.getElementById('hybridcut-split-badge-before');
            const afterBadge = document.getElementById('hybridcut-split-badge-after');
            if (handle) handle.style.left = `${splitX}px`;
            if (beforeBadge) beforeBadge.style.left = `${splitX}px`;
            if (afterBadge) afterBadge.style.left = `${splitX}px`;
        },

        initWebGL(canvas) {
            const gl = canvas.getContext('webgl2', { premultipliedAlpha: false, preserveDrawingBuffer: true });
            if (!gl) {
                console.warn('WebGL2 not available for color grading overlay');
                return;
            }
            this._gl = gl;

            const compileShader = (type, src) => {
                const sh = gl.createShader(type);
                gl.shaderSource(sh, src);
                gl.compileShader(sh);
                if (!gl.getShaderParameter(sh, gl.COMPILE_STATUS)) {
                    console.error('Shader compile error:', gl.getShaderInfoLog(sh));
                    gl.deleteShader(sh);
                    return null;
                }
                return sh;
            };

            const vs = compileShader(gl.VERTEX_SHADER, VERTEX_SHADER_SRC);
            const fs = compileShader(gl.FRAGMENT_SHADER, FRAGMENT_SHADER_SRC);
            if (!vs || !fs) return;

            const prog = gl.createProgram();
            gl.attachShader(prog, vs);
            gl.attachShader(prog, fs);
            gl.linkProgram(prog);
            if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) {
                console.error('Program link error:', gl.getProgramInfoLog(prog));
                return;
            }
            this._program = prog;
            gl.useProgram(prog);

            // Fullscreen quad with Vertex Array Object (VAO)
            const vao = gl.createVertexArray();
            gl.bindVertexArray(vao);
            this._vao = vao;

            const posBuf = gl.createBuffer();
            gl.bindBuffer(gl.ARRAY_BUFFER, posBuf);
            gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([
                -1, -1,  1, -1, -1,  1,
                -1,  1,  1, -1,  1,  1
            ]), gl.STATIC_DRAW);
            const posLoc = gl.getAttribLocation(prog, 'a_pos');
            gl.enableVertexAttribArray(posLoc);
            gl.vertexAttribPointer(posLoc, 2, gl.FLOAT, false, 0, 0);

            // Video texture
            const vTex = gl.createTexture();
            gl.bindTexture(gl.TEXTURE_2D, vTex);
            gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
            gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
            gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
            gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
            this._videoTex = vTex;

            // 1D Curve LUT texture (256x1 RGBA)
            const cTex = gl.createTexture();
            gl.bindTexture(gl.TEXTURE_2D, cTex);
            gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
            gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
            gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
            gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
            this._curveTex = cTex;
            this.rebuildCurveTexture();

            const u = (name) => gl.getUniformLocation(prog, name);
            this._uniforms = {
                videoTex: u('u_videoTex'),
                curveTex: u('u_curveTex'),
                temp: u('u_temp'),
                tint: u('u_tint'),
                lift: u('u_lift'),
                gamma: u('u_gamma'),
                gain: u('u_gain'),
                offset: u('u_offset'),
                lumaMix: u('u_lumaMix'),
                shadows: u('u_shadows'),
                highlights: u('u_highlights'),
                contrast: u('u_contrast'),
                pivot: u('u_pivot'),
                hasCurves: u('u_hasCurves'),
                hue: u('u_hue'),
                saturation: u('u_saturation'),
                colorBoost: u('u_colorBoost'),
                midtoneDetail: u('u_midtoneDetail'),
                texelSize: u('u_texelSize'),
                gradeEnabled: u('u_gradeEnabled'),
                splitEnabled: u('u_splitEnabled'),
                splitPos: u('u_splitPos'),
                splitColor: u('u_splitColor')
            };
        },

        bindVideoEvents() {
            const video = document.getElementById('hybridcut-video');
            if (!video || this._boundVideo === video) return;
            this._boundVideo = video;
            const onUpdate = () => {
                this._dirty = true;
                this.updateSplitOverlayUI();
                this.renderFrame();
            };
            video.addEventListener('seeked', onUpdate);
            video.addEventListener('seeking', onUpdate);
            video.addEventListener('timeupdate', onUpdate);
            video.addEventListener('loadeddata', onUpdate);
            video.addEventListener('loadedmetadata', onUpdate);
            video.addEventListener('play', onUpdate);
            video.addEventListener('pause', onUpdate);
            window.addEventListener('resize', () => {
                this._dirty = true;
                this.updateSplitOverlayUI();
                this.renderFrame();
                const style = getComputedStyle(document.documentElement);
                const curDx = parseFloat(style.getPropertyValue('--deck-dx')) || 0;
                const curDy = parseFloat(style.getPropertyValue('--deck-dy')) || 0;
                if (curDx !== 0 || curDy !== 0) {
                    const winW = window.innerWidth;
                    const winH = window.innerHeight;
                    const deck = document.getElementById('hybridcut-color-deck');
                    const dRect = deck ? deck.getBoundingClientRect() : { width: 820, height: 394 };
                    const deckW = dRect.width || 820;
                    const deckH = dRect.height || 394;
                    const maxDx = Math.max(0, (winW - deckW) / 2 - 16);
                    const maxDy = Math.max(0, (winH - deckH) / 2 - 16);
                    const clampedDx = Math.max(-maxDx, Math.min(maxDx, curDx));
                    const clampedDy = Math.max(-maxDy, Math.min(maxDy, curDy));
                    if (clampedDx !== curDx) {
                        document.documentElement.style.setProperty('--deck-dx', `${Math.round(clampedDx)}px`);
                    }
                    if (clampedDy !== curDy) {
                        document.documentElement.style.setProperty('--deck-dy', `${Math.round(clampedDy)}px`);
                    }
                }
            });
        },

        startLoop() {
            if (this._rafId) cancelAnimationFrame(this._rafId);
            const tick = () => {
                this.bindVideoEvents();
                // An inactive grade must not keep a second 60 Hz JavaScript loop
                // alive beside the video decoder. Render once to hide the overlay,
                // then wait until grading is enabled again.
                if (!this.isGradeActive()) {
                    this.renderFrame();
                    this._dirty = false;
                    this._rafId = null;
                    return;
                }
                const video = document.getElementById('hybridcut-video');
                const isPlaying = video && !video.paused && !video.ended;
                if (isPlaying || this._dirty) {
                    this.renderFrame();
                    if (!isPlaying) {
                        this._dirty = false;
                    }
                }
                this._rafId = requestAnimationFrame(tick);
            };
            this._rafId = requestAnimationFrame(tick);
        },

        renderFrame() {
            this.ensureCanvas();
            const video = document.getElementById('hybridcut-video');
            const canvas = this._canvas;
            if (!video || !canvas) return;

            const active = this.isGradeActive();
            if (!active) {
                canvas.style.display = 'none';
                this.updateSplitOverlayUI();
                return;
            }

            const fc = document.getElementById('hybridcut-freeze-canvas');
            const useFreeze = Boolean(fc && fc.style.display === 'block' && fc.width > 0 && fc.height > 0);
            const sourceEl = useFreeze ? fc : video;
            const srcWidth = useFreeze ? fc.width : video.videoWidth;
            const srcHeight = useFreeze ? fc.height : video.videoHeight;

            if ((!useFreeze && video.readyState < 2) || srcWidth === 0 || srcHeight === 0) {
                this._dirty = true;
                return;
            }

            canvas.style.display = 'block';
            const gl = this._gl;
            if (!gl || !this._program) return;

            if (canvas.width !== srcWidth || canvas.height !== srcHeight) {
                canvas.width = srcWidth;
                canvas.height = srcHeight;
            }

            gl.viewport(0, 0, canvas.width, canvas.height);
            gl.useProgram(this._program);
            if (this._vao) {
                gl.bindVertexArray(this._vao);
            }

            // Bind video or live preview frame
            gl.activeTexture(gl.TEXTURE0);
            gl.bindTexture(gl.TEXTURE_2D, this._videoTex);
            try {
                gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, sourceEl);
            } catch (e) {
                console.warn('[HybridCut Color] Failed texImage2D:', e);
                return;
            }
            gl.uniform1i(this._uniforms.videoTex, 0);

            // Bind 1D Curve LUT texture
            gl.activeTexture(gl.TEXTURE1);
            gl.bindTexture(gl.TEXTURE_2D, this._curveTex);
            gl.uniform1i(this._uniforms.curveTex, 1);

            const s = this.state || {};
            const lift = s.lift || {};
            const gamma = s.gamma || {};
            const gain = s.gain || {};
            const offset = s.offset || {};
            const u = this._uniforms;
            gl.uniform1f(u.temp, s.temperature || 0);
            gl.uniform1f(u.tint, s.tint || 0);
            gl.uniform4f(u.lift, lift.r || 0, lift.g || 0, lift.b || 0, lift.master || 0);
            gl.uniform4f(u.gamma, gamma.r || 0, gamma.g || 0, gamma.b || 0, gamma.master || 0);
            gl.uniform4f(u.gain, gain.r || 0, gain.g || 0, gain.b || 0, gain.master || 0);
            gl.uniform4f(u.offset, offset.r || 0, offset.g || 0, offset.b || 0, offset.master || 0);
            gl.uniform1f(u.lumaMix, s.luma_mix !== undefined ? s.luma_mix : (s.lumaMix !== undefined ? s.lumaMix : 100));
            gl.uniform1f(u.shadows, s.shadows || 0);
            gl.uniform1f(u.highlights, s.highlights || 0);
            gl.uniform1f(u.contrast, s.contrast || 0);
            gl.uniform1f(u.pivot, s.pivot !== undefined ? s.pivot : 0.435);
            gl.uniform1i(u.hasCurves, this._hasCurves ? 1 : 0);
            gl.uniform1f(u.hue, s.hue || 0);
            gl.uniform1f(u.saturation, s.saturation || 0);
            gl.uniform1f(u.colorBoost, s.color_boost !== undefined ? s.color_boost : (s.colorBoost || 0));
            gl.uniform1f(u.midtoneDetail, s.midtone_detail !== undefined ? s.midtone_detail : (s.midtoneDetail || 0));
            gl.uniform2f(u.texelSize, 1.0 / canvas.width, 1.0 / canvas.height);
            gl.uniform1i(u.gradeEnabled, s.enabled ? 1 : 0);
            gl.uniform1i(u.splitEnabled, (this.splitEnabled && this.panelOpen) ? 1 : 0);
            gl.uniform1f(u.splitPos, typeof this.splitPos === 'number' ? this.splitPos : 0.5);
            // Split line follows the accent color (CSS var "r, g, b").
            const acc = (getComputedStyle(document.documentElement).getPropertyValue('--accent-500-rgb') || '166, 255, 18')
                .split(',').map(function (v) { return (parseFloat(v) || 0) / 255; });
            gl.uniform3f(u.splitColor, acc[0] || 0, acc[1] || 0, acc[2] || 0);
            gl.drawArrays(gl.TRIANGLES, 0, 6);
        },

        captureSnapshotDataUrl(videoEl) {
            if (!videoEl) return null;
            if (this.isGradeActive() && this._canvas && this._gl) {
                const prevSplit = this.splitEnabled;
                this.splitEnabled = false;
                this.renderFrame();
                const dataUrl = this._canvas.toDataURL('image/png');
                this.splitEnabled = prevSplit;
                this.renderFrame();
                return dataUrl;
            }
            const c = document.createElement('canvas');
            c.width = videoEl.videoWidth || 1920;
            c.height = videoEl.videoHeight || 1080;
            const ctx = c.getContext('2d');
            ctx.drawImage(videoEl, 0, 0, c.width, c.height);
            return c.toDataURL('image/png');
        },

        autoBalanceCurrentFrame() {
            const video = document.getElementById('hybridcut-video');
            const fc = document.getElementById('hybridcut-freeze-canvas');
            const useFreeze = Boolean(fc && fc.style.display === 'block' && fc.width > 0 && fc.height > 0);
            const srcEl = useFreeze ? fc : video;
            if (!srcEl || (!useFreeze && video.readyState < 2)) return null;

            const c = document.createElement('canvas');
            c.width = 240;
            c.height = 135;
            const ctx = c.getContext('2d');
            ctx.drawImage(srcEl, 0, 0, c.width, c.height);
            const data = ctx.getImageData(0, 0, c.width, c.height).data;
            const nPixels = c.width * c.height;

            const histY = new Uint32Array(256);
            let sumMidR = 0, sumMidG = 0, sumMidB = 0, countMid = 0;
            let satSum = 0;

            for (let i = 0; i < data.length; i += 4) {
                const r = data[i] / 255, g = data[i + 1] / 255, b = data[i + 2] / 255;
                const y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                histY[Math.min(255, Math.floor(y * 255))]++;

                if (y > 0.18 && y < 0.82) {
                    sumMidR += r;
                    sumMidG += g;
                    sumMidB += b;
                    countMid++;
                }
                satSum += (Math.max(r, g, b) - Math.min(r, g, b));
            }

            // Find 1% black point and 99% white point
            let acc = 0, p01 = 0, p50 = 128, p99 = 255;
            for (let i = 0; i < 256; i++) {
                acc += histY[i];
                if (acc >= nPixels * 0.01 && p01 === 0) p01 = i;
                if (acc >= nPixels * 0.50 && p50 === 128) p50 = i;
                if (acc >= nPixels * 0.99) { p99 = i; break; }
            }

            const blackNorm = p01 / 255;
            const whiteNorm = p99 / 255;
            const medNorm = p50 / 255;

            // Brightness (midtone gamma) moves the median toward middle grey
            const gammaMaster = Math.max(-0.25, Math.min(0.28, (0.45 - medNorm) * 0.85));

            // White balance from midtones
            let temperature = 0, tint = 0;
            if (countMid > 50) {
                const avgR = sumMidR / countMid;
                const avgG = sumMidG / countMid;
                const avgB = sumMidB / countMid;
                const avgGray = (avgR + avgG + avgB) / 3;
                temperature = Math.round(Math.max(-45, Math.min(45, ((avgB - avgR) / Math.max(0.1, avgGray)) * 75)));
                tint = Math.round(Math.max(-35, Math.min(35, ((avgG - (avgR + avgB) * 0.5) / Math.max(0.1, avgGray)) * 65)));
            }

            const dynRange = whiteNorm - blackNorm;
            // Only add contrast / vibrance when the frame actually needs it.
            const contrast = dynRange < 0.72 ? Math.round((0.82 - dynRange) * 45) : 0;
            const avgSat = satSum / nPixels;
            const colorBoost = avgSat < 0.22 ? Math.round((0.26 - avgSat) * 85) : 0;

            const autoSettings = {
                ...this.state,
                enabled: true,
                lift: { r: 0, g: 0, b: 0, master: 0 },
                gamma: { r: 0, g: 0, b: 0, master: Number(gammaMaster.toFixed(3)) },
                gain: { r: 0, g: 0, b: 0, master: 0 },
                offset: { r: 0, g: 0, b: 0, master: 0 },
                temperature,
                tint,
                contrast,
                pivot: 0.435,
                shadows: 0,
                highlights: 0,
                saturation: 0,
                hue: 0,
                midtone_detail: 0,
                color_boost: colorBoost,
                curves: {
                    master: [{ x: 0, y: 0 }, { x: 1, y: 1 }],
                    red: [{ x: 0, y: 0 }, { x: 1, y: 1 }],
                    green: [{ x: 0, y: 0 }, { x: 1, y: 1 }],
                    blue: [{ x: 0, y: 0 }, { x: 1, y: 1 }]
                }
            };

            if (window.__sendColorGrade) {
                window.__sendColorGrade(autoSettings);
            }
            return autoSettings;
        },

        initDeckDrag() {
            if (this._deckDragInitialized) return;
            this._deckDragInitialized = true;

            let isDragging = false;
            let startMouseX = 0;
            let startMouseY = 0;
            let startDx = 0;
            let startDy = 0;

            const getDeckOffset = () => {
                const style = getComputedStyle(document.documentElement);
                const dxStr = style.getPropertyValue('--deck-dx').trim();
                const dyStr = style.getPropertyValue('--deck-dy').trim();
                return {
                    dx: parseFloat(dxStr) || 0,
                    dy: parseFloat(dyStr) || 0
                };
            };

            document.addEventListener('pointerdown', (e) => {
                if (e.button !== 0) return;
                const header = e.target.closest('#hybridcut-color-deck-header');
                if (!header) return;

                if (e.target.closest('button, input, select, textarea, a, [role="button"]')) {
                    return;
                }

                isDragging = true;
                startMouseX = e.clientX;
                startMouseY = e.clientY;
                const cur = getDeckOffset();
                startDx = cur.dx;
                startDy = cur.dy;

                try {
                    header.setPointerCapture(e.pointerId);
                } catch (_) {}
                header.style.cursor = 'grabbing';
                document.body.style.userSelect = 'none';

                e.stopPropagation();
            }, true);

            window.addEventListener('pointermove', (e) => {
                if (!isDragging) return;
                const deltaX = e.clientX - startMouseX;
                const deltaY = e.clientY - startMouseY;

                let nextDx = startDx + deltaX;
                let nextDy = startDy + deltaY;

                const winW = window.innerWidth;
                const winH = window.innerHeight;
                const deck = document.getElementById('hybridcut-color-deck');
                const dRect = deck ? deck.getBoundingClientRect() : { width: 820, height: 394 };
                const deckW = dRect.width || 820;
                const deckH = dRect.height || 394;

                const maxDx = Math.max(0, (winW - deckW) / 2 - 16);
                const minDx = -maxDx;

                const maxDy = Math.max(0, (winH - deckH) / 2 - 16);
                const minDy = -maxDy;

                nextDx = Math.max(minDx, Math.min(maxDx, nextDx));
                nextDy = Math.max(minDy, Math.min(maxDy, nextDy));

                document.documentElement.style.setProperty('--deck-dx', `${Math.round(nextDx)}px`);
                document.documentElement.style.setProperty('--deck-dy', `${Math.round(nextDy)}px`);
            }, true);

            const stopDrag = (e) => {
                if (!isDragging) return;
                isDragging = false;
                const header = document.getElementById('hybridcut-color-deck-header');
                if (header) {
                    header.style.cursor = 'grab';
                    if (e && e.pointerId !== undefined && header.hasPointerCapture && header.hasPointerCapture(e.pointerId)) {
                        try {
                            header.releasePointerCapture(e.pointerId);
                        } catch (_) {}
                    }
                }
                document.body.style.userSelect = '';
            };

            window.addEventListener('pointerup', stopDrag, true);
            window.addEventListener('pointercancel', stopDrag, true);
        }
    };

    window.__hybridcutColor = colorController;
    try {
        colorController.initDeckDrag();
    } catch (_) {}
})();
