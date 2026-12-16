export type Child = Node | string | null | undefined | false;

export type AttrValue = string | number | boolean | null | undefined;

export function el<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  attrs: Record<string, AttrValue> = {},
  ...children: Child[]
): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  for (const [key, value] of Object.entries(attrs)) {
    if (value === null || value === undefined || value === false) continue;
    if (value === true) {
      node.setAttribute(key, "");
    } else {
      node.setAttribute(key, String(value));
    }
  }
  for (const child of children) {
    if (child === null || child === undefined || child === false) continue;
    if (typeof child === "string") {
      node.append(document.createTextNode(child));
    } else {
      node.append(child);
    }
  }
  return node;
}

export function badge(label: string, kind: string): HTMLSpanElement {
  const safeKind = kind.replace(/[^a-zA-Z0-9_-]/g, "-");
  return el("span", { class: `badge badge-${safeKind}` }, label);
}

export function setHidden(element: HTMLElement, hidden: boolean): void {
  element.hidden = hidden;
}
