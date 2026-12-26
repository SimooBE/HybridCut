(function () {
    'use strict';

    let toBuiltIn = new Map();
    let released = new Set();
    const held = new Map();

    function normalize(combo) {
        if (combo === 'Ctrl+Shift++') return 'Ctrl++';
        if (combo === 'Ctrl+Shift+-') return 'Ctrl+-';
        return combo;
    }

    function comboFromEvent(e) {
        let key = e.key;
        if (!key || ['Control', 'Shift', 'Alt', 'Meta', 'AltGraph', 'CapsLock', 'Tab', 'Dead', 'Process', 'Unidentified'].includes(key)) {
            return '';
        }
        const ctrl = e.ctrlKey || e.metaKey;
        if (e.code === 'Space' || key === ' ') {
            key = 'Space';
        } else if (key === '+' || key === '=') {
            key = ctrl ? '+' : key;
        } else if (key.length === 1) {
            key = key.toUpperCase();
            if (key === '<') key = ',';
            else if (key === '>') key = '.';
            else if (key === '_') key = '-';
        }
        const parts = [];
        if (ctrl) parts.push('Ctrl');
        if (e.altKey) parts.push('Alt');
        if (e.shiftKey) parts.push('Shift');
        parts.push(key);
        return normalize(parts.join('+'));
    }

    function codeFor(key) {
        if (/^[A-Z]$/.test(key)) return 'Key' + key;
        if (/^[0-9]$/.test(key)) return 'Digit' + key;
        return { ',': 'Comma', '.': 'Period', '+': 'Equal', '-': 'Minus' }[key] || key;
    }

    function send(type, combo, target, repeat) {
        const plus = combo.endsWith('++');
        const parts = (plus ? combo.slice(0, -2) : combo).split('+');
        const name = plus ? '+' : parts.pop();
        const shift = parts.includes('Shift');
        let key = name;
        if (name === 'Space') key = ' ';
        else if (/^[A-Z]$/.test(name) && !shift) key = name.toLowerCase();
        const ev = new KeyboardEvent(type, {
            key: key,
            code: codeFor(name),
            ctrlKey: parts.includes('Ctrl'),
            altKey: parts.includes('Alt'),
            shiftKey: shift,
            repeat: !!repeat,
            bubbles: true,
            cancelable: true,
            composed: true,
        });
        ev.__hcBuiltIn = true;
        target.dispatchEvent(ev);
    }

    function isEditable(el) {
        return !!el && (/^(INPUT|TEXTAREA|SELECT)$/.test(el.tagName || '') || el.isContentEditable);
    }

    window.addEventListener('keydown', function (e) {
        if (e.target !== document.body && e.target !== document.documentElement) return;
        const app = document.getElementById('hc-app');
        if (!app) return;
        e.stopImmediatePropagation();
        const copy = new KeyboardEvent('keydown', {
            key: e.key, code: e.code, repeat: e.repeat,
            ctrlKey: e.ctrlKey, altKey: e.altKey, shiftKey: e.shiftKey, metaKey: e.metaKey,
            bubbles: true, cancelable: true, composed: true,
        });
        copy.__hcBuiltIn = e.__hcBuiltIn;
        if (!app.dispatchEvent(copy)) e.preventDefault();
    }, true);

    window.addEventListener('keydown', function (e) {
        if (e.__hcBuiltIn) return;
        if (window.__stopKeyRecord === false && document.getElementById('hc-key-recording')) return;
        if (toBuiltIn.size === 0 && released.size === 0) return;
        const combo = comboFromEvent(e);
        if (!combo) return;

        const typing = isEditable(e.target);
        if (typing) {
            if (!e.ctrlKey && !e.metaKey && !/^F\d+$/.test(e.key)) return;
            if (/^Ctrl\+(Shift\+)?[ACVXYZ]$/.test(combo)) return;
        }

        const builtIn = toBuiltIn.get(combo);
        if (builtIn) {
            e.preventDefault();
            e.stopImmediatePropagation();
            held.set(e.code, builtIn);
            send('keydown', builtIn, e.target, e.repeat);
        } else if (released.has(combo)) {
            e.preventDefault();
            e.stopImmediatePropagation();
        }
    }, true);

    window.addEventListener('keyup', function (e) {
        if (e.__hcBuiltIn) return;
        const builtIn = held.get(e.code);
        if (!builtIn) return;
        held.delete(e.code);
        send('keyup', builtIn, e.target, false);
    }, true);

    window.addEventListener('blur', function () { held.clear(); });

    window.__hcComboFromEvent = comboFromEvent;

    window.__hcSetShortcuts = function (pairs) {
        toBuiltIn = new Map();
        released = new Set();
        const kept = new Set();
        for (const [builtIn, current] of pairs) {
            const from = normalize(current);
            const to = normalize(builtIn);
            if (from === to) {
                kept.add(to);
            } else {
                released.add(to);
                if (from) toBuiltIn.set(from, to);
            }
        }
        kept.forEach(function (c) { released.delete(c); });
    };

    window.addEventListener('keydown', function (e) {
        if (e.key !== 'Escape' || e.repeat || e.isComposing || e.defaultPrevented) return;
        let top = null;
        let topLayer = -1;
        for (const layer of document.querySelectorAll('#hc-app .fixed.inset-0')) {
            const z = parseInt(getComputedStyle(layer).zIndex, 10) || 0;
            if (z >= topLayer) {
                top = layer;
                topLayer = z;
            }
        }
        if (!top || (top.hasAttribute('tabindex') && top.contains(e.target))) return;
        e.preventDefault();
        top.click();
    });
})();
