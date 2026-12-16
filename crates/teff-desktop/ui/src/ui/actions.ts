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
