/**
 * Focuses an input or textarea reliably whenever a Svelte `{#if}` block mounts
 * it (native HTML `autofocus` only runs reliably on initial document load).
 */
export function focusOnMount(node: HTMLElement): { destroy: () => void } {
  const raf = requestAnimationFrame(() => {
    node.focus();
    if (
      node instanceof HTMLInputElement &&
      (node.type === "text" || node.type === "search" || node.type === "url")
    ) {
      node.select();
    }
  });
  return {
    destroy() {
      cancelAnimationFrame(raf);
    },
  };
}

const FOCUSABLE_SELECTOR =
  'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

export interface DialogFocusOptions {
  focus?: string;
  restore?: boolean;
}

export function focusDialog(
  node: HTMLElement,
  options: DialogFocusOptions = {},
): { destroy: () => void } {
  const previous =
    document.activeElement instanceof HTMLElement &&
    document.activeElement !== document.body
      ? document.activeElement
      : null;
  const restore = options.restore ?? true;

  const focusFirst = (): void => {
    const preferred =
      options.focus !== undefined
        ? node.querySelector<HTMLElement>(options.focus)
        : null;
    const fallback = Array.from(
      node.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR),
    ).find((element) => element.getClientRects().length > 0);
    const target = preferred ?? fallback ?? node;
    target.focus({ preventScroll: true });
  };
  const raf = requestAnimationFrame(focusFirst);

  const onKeydown = (event: KeyboardEvent): void => {
    if (event.key !== "Tab") return;
    const focusables = Array.from(
      node.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR),
    ).filter(
      (element) =>
        element.tabIndex >= 0 &&
        (element.getClientRects().length > 0 || element === document.activeElement),
    );
    if (focusables.length === 0) {
      event.preventDefault();
      node.focus({ preventScroll: true });
      return;
    }
    const first = focusables[0]!;
    const last = focusables[focusables.length - 1]!;
    const active = document.activeElement;
    if (event.shiftKey) {
      if (active === first || active === node || !node.contains(active)) {
        event.preventDefault();
        last.focus({ preventScroll: true });
      }
    } else if (active === last || active === node || !node.contains(active)) {
      event.preventDefault();
      first.focus({ preventScroll: true });
    }
  };
  node.addEventListener("keydown", onKeydown);

  return {
    destroy() {
      cancelAnimationFrame(raf);
      node.removeEventListener("keydown", onKeydown);
      if (
        restore &&
        previous !== null &&
        previous.isConnected &&
        !node.contains(previous)
      ) {
        requestAnimationFrame(() => {
          if (previous.isConnected) previous.focus({ preventScroll: true });
        });
      }
    },
  };
}
