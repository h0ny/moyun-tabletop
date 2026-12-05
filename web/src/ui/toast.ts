export type ToastKind = 'info' | 'success' | 'error';

let stackEl: HTMLDivElement | null = null;

function ensureStack(): HTMLDivElement {
  if (stackEl && document.body.contains(stackEl)) {
    return stackEl;
  }
  stackEl = document.createElement('div');
  stackEl.className = 'toast-stack';
  stackEl.setAttribute('role', 'status');
  stackEl.setAttribute('aria-live', 'polite');
  document.body.appendChild(stackEl);
  return stackEl;
}

export function showToast(message: string, kind: ToastKind = 'info', durationMs = 3200): void {
  const stack = ensureStack();
  const el = document.createElement('div');
  el.className = `toast toast--${kind}`;
  el.textContent = message;
  stack.appendChild(el);

  window.setTimeout(() => {
    el.style.opacity = '0';
    el.style.transition = 'opacity 180ms ease';
    window.setTimeout(() => el.remove(), 190);
  }, durationMs);
}
