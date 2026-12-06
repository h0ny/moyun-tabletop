export type ToastKind = 'info' | 'success' | 'error';

const MAX_VISIBLE_TOASTS = 4;
let stackEl: HTMLDivElement | null = null;

function ensureStack(): HTMLDivElement {
  if (stackEl && document.body.contains(stackEl)) {
    return stackEl;
  }
  stackEl = document.createElement('div');
  stackEl.className = 'toast-stack';
  stackEl.setAttribute('aria-live', 'polite');
  document.body.appendChild(stackEl);
  return stackEl;
}

export function showToast(message: string, kind: ToastKind = 'info', durationMs = 3200): void {
  const stack = ensureStack();
  while (stack.childElementCount >= MAX_VISIBLE_TOASTS) {
    stack.firstElementChild?.remove();
  }

  const el = document.createElement('div');
  el.className = `toast toast--${kind}`;
  el.setAttribute('role', kind === 'error' ? 'alert' : 'status');
  el.textContent = message;
  el.title = '点击关闭';
  stack.appendChild(el);

  let dismissed = false;
  let autoTimer = 0;
  let removeTimer = 0;
  const dismiss = () => {
    if (dismissed) return;
    dismissed = true;
    window.clearTimeout(autoTimer);
    window.clearTimeout(removeTimer);
    el.style.opacity = '0';
    el.style.transition = 'opacity 180ms ease';
    removeTimer = window.setTimeout(() => el.remove(), 190);
  };

  el.addEventListener('click', dismiss);
  autoTimer = window.setTimeout(dismiss, durationMs);
}
