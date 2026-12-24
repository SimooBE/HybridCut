// Global themed right-click context menu for all text/number inputs, textareas, and selected text.
// Uses HybridCut's native Rust clipboard bridge (window.__hcClipboardCopy / __hcClipboardRequestPaste)
// with automatic fallback to navigator.clipboard so Cut/Copy/Paste work reliably in WebView2 without prompts.
(function () {
    if (window.__hcContextMenuInstalled) return;
    window.__hcContextMenuInstalled = true;

    const NON_TEXT_INPUT_TYPES = new Set([
        'checkbox', 'radio', 'range', 'button', 'submit', 'reset',
        'file', 'color', 'image', 'hidden'
    ]);

    let menuEl = null;
    let targetEl = null;
    let savedSelection = null; // { start, end } for editable controls, or null
    let pendingPasteTarget = null;
    let pendingPasteSel = null;

    function isEditableInput(el) {
        if (!el || el.nodeType !== 1) return false;
        const tag = el.tagName;
        if (tag === 'TEXTAREA') return true;
        if (tag === 'INPUT') {
            const t = (el.getAttribute('type') || 'text').toLowerCase();
            return !NON_TEXT_INPUT_TYPES.has(t);
        }
        return Boolean(el.isContentEditable);
    }

    function supportsSelectionOffsets(el) {
        if (!el) return false;
        if (el.tagName === 'TEXTAREA') return true;
        if (el.tagName === 'INPUT') {
            const t = (el.getAttribute('type') || 'text').toLowerCase();
            return t === 'text' || t === 'search' || t === 'url' || t === 'tel' || t === 'password';
        }
        return false;
    }

    function getSelectionInfo(el) {
        if (!isEditableInput(el)) {
            const selText = (window.getSelection && window.getSelection().toString()) || '';
            return { text: selText, start: 0, end: 0, hasSelection: selText.length > 0 };
        }
        if (supportsSelectionOffsets(el)) {
            try {
                const start = typeof el.selectionStart === 'number' ? el.selectionStart : 0;
                const end = typeof el.selectionEnd === 'number' ? el.selectionEnd : start;
                const val = el.value || '';
                const text = end > start ? val.slice(start, end) : '';
                return { text, start, end, hasSelection: end > start };
            } catch (_) {}
        }
        // Fallback for <input type="number"> or contenteditable
        const selText = (window.getSelection && window.getSelection().toString()) || '';
        const val = el.value != null ? String(el.value) : '';
        if (selText.length > 0) {
            return { text: selText, start: 0, end: val.length, hasSelection: true };
        }
        return { text: '', start: 0, end: 0, hasSelection: false };
    }

    function setNativeValueAndNotify(el, nextValue) {
        const proto = el.tagName === 'TEXTAREA'
            ? window.HTMLTextAreaElement.prototype
            : window.HTMLInputElement.prototype;
        const desc = Object.getOwnPropertyDescriptor(proto, 'value');
        if (desc && typeof desc.set === 'function') {
            desc.set.call(el, nextValue);
        } else {
            el.value = nextValue;
        }
        el.dispatchEvent(new Event('input', { bubbles: true }));
        el.dispatchEvent(new Event('change', { bubbles: true }));
    }

    function writeClipboard(text) {
        if (!text) return;
        if (typeof window.__hcClipboardCopy === 'function') {
            window.__hcClipboardCopy(text);
        } else if (navigator.clipboard && navigator.clipboard.writeText) {
            navigator.clipboard.writeText(text).catch(function () {});
        }
    }

    function applyPastedText(el, sel, text) {
        if (!el || el.disabled || el.readOnly) return;
        if (typeof text !== 'string' || text.length === 0) return;

        el.focus();

        if (el.tagName === 'INPUT' && (el.getAttribute('type') || '').toLowerCase() === 'number') {
            // For number inputs, strip commas/whitespace so numeric values paste cleanly.
            const cleaned = text.trim().replace(/,/g, '');
            const prev = el.value != null ? String(el.value) : '';
            const selected = (window.getSelection && window.getSelection().toString()) || '';
            const nextVal = (selected.length > 0 && selected === prev) ? cleaned : (prev === '' ? cleaned : cleaned);
            setNativeValueAndNotify(el, nextVal);
            return;
        }

        if (supportsSelectionOffsets(el)) {
            const val = el.value || '';
            const start = sel && typeof sel.start === 'number' ? sel.start : val.length;
            const end = sel && typeof sel.end === 'number' ? sel.end : start;
            try { el.setSelectionRange(start, end); } catch (_) {}

            // Prefer execCommand('insertText') to preserve native undo history when available.
            let inserted = false;
            try {
                inserted = document.execCommand('insertText', false, text);
            } catch (_) {}

            if (!inserted) {
                const nextVal = val.slice(0, start) + text + val.slice(end);
                setNativeValueAndNotify(el, nextVal);
                const caret = start + text.length;
                try { el.setSelectionRange(caret, caret); } catch (_) {}
            } else {
                // Ensure Dioxus listeners always observe the updated value.
                el.dispatchEvent(new Event('input', { bubbles: true }));
            }
            return;
        }

        if (el.isContentEditable) {
            try {
                document.execCommand('insertText', false, text);
            } catch (_) {}
        }
    }

    // Called by Rust IPC when native clipboard text is ready.
    window.__hcApplyClipboardPaste = function (text) {
        const el = pendingPasteTarget;
        const sel = pendingPasteSel;
        pendingPasteTarget = null;
        pendingPasteSel = null;
        applyPastedText(el, sel, text);
    };

    function doCut(el, sel) {
        if (!el || el.disabled || el.readOnly) return;
        const info = getSelectionInfo(el);
        const textToCopy = info.hasSelection ? info.text : (sel && sel.text ? sel.text : '');
        if (!textToCopy) return;
        writeClipboard(textToCopy);
        el.focus();

        if (el.tagName === 'INPUT' && (el.getAttribute('type') || '').toLowerCase() === 'number') {
            setNativeValueAndNotify(el, '');
            return;
        }

        if (supportsSelectionOffsets(el)) {
            const val = el.value || '';
            const start = info.hasSelection ? info.start : (sel ? sel.start : 0);
            const end = info.hasSelection ? info.end : (sel ? sel.end : 0);
            try { el.setSelectionRange(start, end); } catch (_) {}
            let deleted = false;
            try {
                deleted = document.execCommand('delete');
            } catch (_) {}
            if (!deleted) {
                const nextVal = val.slice(0, start) + val.slice(end);
                setNativeValueAndNotify(el, nextVal);
                try { el.setSelectionRange(start, start); } catch (_) {}
            } else {
                el.dispatchEvent(new Event('input', { bubbles: true }));
            }
        }
    }

    function doCopy(el, sel) {
        const info = getSelectionInfo(el);
        const textToCopy = info.hasSelection ? info.text : (sel && sel.text ? sel.text : '');
        if (textToCopy) {
            writeClipboard(textToCopy);
        }
    }

    function doPaste(el, sel) {
        if (!el || el.disabled || el.readOnly) return;
        if (typeof window.__hcClipboardRequestPaste === 'function') {
            pendingPasteTarget = el;
            pendingPasteSel = sel;
            window.__hcClipboardRequestPaste();
        } else if (navigator.clipboard && navigator.clipboard.readText) {
            navigator.clipboard.readText().then(function (txt) {
                applyPastedText(el, sel, txt);
            }).catch(function () {});
        }
    }

    function doSelectAll(el) {
        if (!el) return;
        el.focus();
        if (typeof el.select === 'function') {
            el.select();
        } else if (el.isContentEditable && window.getSelection) {
            const range = document.createRange();
            range.selectNodeContents(el);
            const selection = window.getSelection();
            selection.removeAllRanges();
            selection.addRange(range);
        }
    }

    function ensureMenu() {
        if (menuEl && document.body.contains(menuEl)) return menuEl;
        menuEl = document.createElement('div');
        menuEl.id = 'hc-input-ctx-menu';
        menuEl.setAttribute('role', 'menu');
        menuEl.style.display = 'none';
        // Prevent menu clicks from stealing focus from inputs (important for inputs that commit on blur).
        menuEl.addEventListener('mousedown', function (e) {
            e.preventDefault();
            e.stopPropagation();
        });
        menuEl.addEventListener('contextmenu', function (e) {
            e.preventDefault();
            e.stopPropagation();
        });
        document.body.appendChild(menuEl);
        return menuEl;
    }

    function hideMenu() {
        if (menuEl) {
            menuEl.style.display = 'none';
        }
        targetEl = null;
        savedSelection = null;
    }

    window.__hcHideContextMenu = hideMenu;

    function buildMenuButton(label, shortcut, disabled, onAction) {
        const btn = document.createElement('button');
        btn.type = 'button';
        btn.className = 'hc-ctx-item';
        btn.disabled = Boolean(disabled);

        const lblSpan = document.createElement('span');
        lblSpan.textContent = label;
        btn.appendChild(lblSpan);

        if (shortcut) {
            const keySpan = document.createElement('span');
            keySpan.className = 'hc-ctx-shortcut';
            keySpan.textContent = shortcut;
            btn.appendChild(keySpan);
        }

        btn.addEventListener('mousedown', function (e) {
            e.preventDefault();
            e.stopPropagation();
        });
        btn.addEventListener('click', function (e) {
            e.preventDefault();
            e.stopPropagation();
            if (btn.disabled) return;
            const el = targetEl;
            const sel = savedSelection;
            hideMenu();
            onAction(el, sel);
        });
        return btn;
    }

    function showMenuAt(x, y, items) {
        const menu = ensureMenu();
        menu.innerHTML = '';
        for (let i = 0; i < items.length; i++) {
            const item = items[i];
            if (item === 'sep') {
                const sep = document.createElement('div');
                sep.className = 'hc-ctx-sep';
                menu.appendChild(sep);
            } else {
                menu.appendChild(buildMenuButton(item.label, item.shortcut, item.disabled, item.action));
            }
        }
        menu.style.left = '0px';
        menu.style.top = '0px';
        menu.style.display = 'block';

        const rect = menu.getBoundingClientRect();
        const pad = 8;
        const maxLeft = Math.max(pad, window.innerWidth - rect.width - pad);
        const maxTop = Math.max(pad, window.innerHeight - rect.height - pad);
        const left = Math.min(Math.max(pad, x), maxLeft);
        const top = Math.min(Math.max(pad, y), maxTop);
        menu.style.left = left + 'px';
        menu.style.top = top + 'px';
    }

    document.addEventListener('contextmenu', function (e) {
        const el = e.target;
        const editable = isEditableInput(el);
        const selInfo = getSelectionInfo(el);

        if (!editable && !selInfo.hasSelection) {
            // Suppress WebView2's built-in browser menu (Back/Refresh/Print/Inspect)
            // without stopping propagation so app-specific right-click actions still work.
            e.preventDefault();
            hideMenu();
            return;
        }

        e.preventDefault();
        e.stopPropagation();

        targetEl = el;
        savedSelection = selInfo;

        if (editable) {
            const isReadOnly = Boolean(el.readOnly || el.disabled);
            const hasValue = el.value != null ? String(el.value).length > 0 : (el.textContent || '').length > 0;
            // For number inputs with a value but no drag-selection, allow Copy of the value too?
            // Keep standard behavior: Cut/Copy require a selection (or user can Select All first),
            // except if right-clicking a number input where selection offsets aren't exposed, allow Copy when value exists.
            const isNumberInput = el.tagName === 'INPUT' && (el.getAttribute('type') || '').toLowerCase() === 'number';
            const canCopy = selInfo.hasSelection || (isNumberInput && hasValue);
            const canCut = !isReadOnly && canCopy;
            const copyFallbackSel = (isNumberInput && !selInfo.hasSelection && hasValue)
                ? { text: String(el.value), start: 0, end: String(el.value).length, hasSelection: true }
                : selInfo;
            savedSelection = copyFallbackSel;

            showMenuAt(e.clientX, e.clientY, [
                { label: 'Cut', shortcut: 'Ctrl+X', disabled: !canCut, action: doCut },
                { label: 'Copy', shortcut: 'Ctrl+C', disabled: !canCopy, action: doCopy },
                { label: 'Paste', shortcut: 'Ctrl+V', disabled: isReadOnly, action: doPaste },
                'sep',
                { label: 'Select All', shortcut: 'Ctrl+A', disabled: !hasValue, action: doSelectAll },
            ]);
        } else {
            showMenuAt(e.clientX, e.clientY, [
                { label: 'Copy', shortcut: 'Ctrl+C', disabled: false, action: doCopy },
            ]);
        }
    }, true);

    document.addEventListener('mousedown', function (e) {
        if (menuEl && menuEl.style.display !== 'none' && !menuEl.contains(e.target)) {
            hideMenu();
        }
    }, true);

    document.addEventListener('keydown', function (e) {
        if (e.key === 'Escape' && menuEl && menuEl.style.display !== 'none') {
            hideMenu();
        }
    }, true);

    window.addEventListener('blur', hideMenu);
    window.addEventListener('resize', hideMenu);
    window.addEventListener('scroll', hideMenu, true);
})();
