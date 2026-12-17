// Safe Markdown rendering for review text (comments, suggestion previews, and
// inline suggestion widgets). Uses the existing GFM markdown-it tokenizer
// configured with raw HTML disabled. Rendering is built through a small,
// serializable element model so tests can assert safety without a DOM, and
// DOM creation only uses textContent-equivalent nodes and whitelisted tags.
// Remote images never load; unsafe links render as plain text.

import type { Token } from "markdown-it";

import { GFM_TOKENIZER } from "./gfm";

export interface ReviewTextNode {
  kind: "text";
  text: string;
}

export interface ReviewElementNode {
  kind: "element";
  tag: string;
  attrs: Record<string, string>;
  children: ReviewMarkdownNode[];
}

export type ReviewMarkdownNode = ReviewTextNode | ReviewElementNode;

export interface ReviewMarkdownOptions {
  inline?: boolean;
  breaks?: boolean;
}

const SAFE_LINK_PROTOCOLS: Record<string, true> = {
  http: true,
  https: true,
  mailto: true,
};

function textNode(text: string): ReviewTextNode {
  return { kind: "text", text };
}

function elementNode(
  tag: string,
  attrs: Record<string, string>,
  children: ReviewMarkdownNode[],
): ReviewElementNode {
  return { kind: "element", tag, attrs, children };
}

function tokenStringAttr(token: Token, name: string): string | null {
  const value = token.attrGet(name);
  if (value === null) return null;
  return String(value);
}

/**
 * Return a safe href value, or null when the link must not be activated.
 * Accepts http(s), mailto, and non-scheme (relative/fragment) URLs; rejects
 * javascript:, vbscript:, data:, file:, and control-obfuscated schemes.
 */
export function safeReviewLink(raw: string): string | null {
  const trimmed = raw.trim();
  if (trimmed.length === 0) return null;
  if (/[\u0000-\u001f\u007f-\u009f]/.test(trimmed)) return null;
  const probe = trimmed
    .replace(/[\u0000-\u0020\u007f-\u009f]/g, "")
    .toLowerCase();
  if (probe.length === 0) return null;
  const scheme = /^([a-z][a-z0-9+.-]*):/.exec(probe);
  if (scheme !== null) {
    const protocol = scheme[1];
    if (protocol === undefined || SAFE_LINK_PROTOCOLS[protocol] !== true) {
      return null;
    }
  }
  return trimmed;
}

function imagePlaceholder(token: Token): ReviewMarkdownNode {
  const altSource =
    token.content.trim().length > 0
      ? token.content
      : (token.children ?? []).map((child) => child.content).join("");
  const alt = altSource.replace(/\s+/g, " ").trim();
  const attrs: Record<string, string> = {
    class: "teff-review-image",
    role: "img",
    "aria-label": alt.length > 0 ? alt : "image",
  };
  const title = tokenStringAttr(token, "title");
  if (title !== null && title.length > 0) attrs["title"] = title;
  return elementNode("span", attrs, [
    textNode(alt.length > 0 ? `[Image: ${alt}]` : "[Image]"),
  ]);
}

function linkNode(token: Token, children: ReviewMarkdownNode[]): ReviewMarkdownNode {
  const rawHref = tokenStringAttr(token, "href") ?? "";
  const href = safeReviewLink(rawHref);
  if (href === null) {
    return elementNode("span", { class: "teff-review-link-blocked" }, children);
  }
  const attrs: Record<string, string> = {
    class: "md-link teff-review-link",
    href,
    target: "_blank",
    rel: "noopener noreferrer nofollow",
  };
  const title = tokenStringAttr(token, "title");
  if (title !== null && title.length > 0) attrs["title"] = title;
  return elementNode("a", attrs, children);
}

function closeTypeFor(openType: string): string | null {
  if (openType.endsWith("_open")) {
    return `${openType.slice(0, -"_open".length)}_close`;
  }
  return null;
}

function convertInlineRange(
  tokens: Token[],
  start: number,
  stopType: string | null,
): { nodes: ReviewMarkdownNode[]; next: number } {
  const nodes: ReviewMarkdownNode[] = [];
  let index = start;
  while (index < tokens.length) {
    const token = tokens[index];
    if (token === undefined) break;
    index += 1;
    if (stopType !== null && token.type === stopType) {
      return { nodes, next: index };
    }
    if (token.type === "text" || token.type === "html_inline") {
      if (token.content.length > 0) nodes.push(textNode(token.content));
      continue;
    }
    if (token.type === "code_inline") {
      nodes.push(
        elementNode("code", { class: "md-inline-code teff-review-code" }, [
          textNode(token.content),
        ]),
      );
      continue;
    }
    if (token.type === "softbreak") {
      nodes.push(textNode(" "));
      continue;
    }
    if (token.type === "hardbreak") {
      nodes.push(elementNode("br", {}, []));
      continue;
    }
    if (token.type === "image") {
      nodes.push(imagePlaceholder(token));
      continue;
    }
    if (token.nesting === 1) {
      const closeType = closeTypeFor(token.type);
      if (closeType === null) {
        if (token.content.length > 0) nodes.push(textNode(token.content));
        continue;
      }
      const nested = convertInlineRange(tokens, index, closeType);
      index = nested.next;
      if (token.type === "strong_open") {
        nodes.push(
          elementNode("strong", { class: "md-strong" }, nested.nodes),
        );
      } else if (token.type === "em_open") {
        nodes.push(elementNode("em", { class: "md-em" }, nested.nodes));
      } else if (token.type === "s_open" || token.type === "del_open") {
        nodes.push(elementNode("s", { class: "md-strike" }, nested.nodes));
      } else if (token.type === "link_open") {
        nodes.push(linkNode(token, nested.nodes));
      } else {
        nodes.push(...nested.nodes);
      }
      continue;
    }
    if (token.nesting === -1) {
      if (stopType !== null) return { nodes, next: index };
      continue;
    }
    if (token.content.length > 0) nodes.push(textNode(token.content));
  }
  return { nodes, next: index };
}

function convertInlineNodes(tokens: Token[]): ReviewMarkdownNode[] {
  return convertInlineRange(tokens, 0, null).nodes;
}

function convertBlockContainer(
  token: Token,
  children: ReviewMarkdownNode[],
  inlineMode: boolean,
): ReviewMarkdownNode[] {
  switch (token.type) {
    case "paragraph_open":
      return inlineMode ? children : [elementNode("p", {}, children)];
    case "heading_open": {
      const match = /^h([1-6])$/.exec(token.tag);
      const level = match?.[1] ?? "1";
      const classes = `md-heading md-h${level}`;
      return [
        inlineMode
          ? elementNode("strong", { class: classes }, children)
          : elementNode(`h${level}`, { class: classes }, children),
      ];
    }
    case "blockquote_open":
      return [
        elementNode(inlineMode ? "span" : "blockquote", { class: "md-blockquote" }, children),
      ];
    case "bullet_list_open":
      return [
        elementNode(
          inlineMode ? "span" : "ul",
          { class: "teff-review-list" },
          children,
        ),
      ];
    case "ordered_list_open": {
      const attrs: Record<string, string> = { class: "teff-review-list" };
      if (!inlineMode) {
        const start = tokenStringAttr(token, "start");
        if (start !== null && /^[0-9]{1,9}$/.test(start)) attrs["start"] = start;
      }
      return [elementNode(inlineMode ? "span" : "ol", attrs, children)];
    }
    case "list_item_open": {
      const checked = tokenStringAttr(token, "data-teff-checked");
      const attrs: Record<string, string> = {};
      const prefix: ReviewMarkdownNode[] = [];
      if (checked === "true" || checked === "false") {
        const isChecked = checked === "true";
        attrs["class"] = "teff-task-item";
        attrs["data-checked"] = String(isChecked);
        prefix.push(
          elementNode("span", { class: "teff-task-marker" }, [
            textNode(isChecked ? "[x] " : "[ ] "),
          ]),
        );
      }
      return [
        elementNode(inlineMode ? "span" : "li", attrs, [...prefix, ...children]),
      ];
    }
    case "table_open":
      return [
        elementNode(
          inlineMode ? "span" : "table",
          { class: "teff-review-table" },
          children,
        ),
      ];
    case "thead_open":
      return [elementNode(inlineMode ? "span" : "thead", {}, children)];
    case "tbody_open":
      return [elementNode(inlineMode ? "span" : "tbody", {}, children)];
    case "tr_open":
      return [
        elementNode(
          inlineMode ? "span" : "tr",
          { class: "teff-review-row" },
          children,
        ),
      ];
    case "th_open":
    case "td_open":
      return [
        elementNode(
          inlineMode ? "span" : token.type === "th_open" ? "th" : "td",
          { class: "teff-review-cell" },
          children,
        ),
      ];
    default:
      return children;
  }
}

function convertBlockSelf(
  token: Token,
  inlineMode: boolean,
): ReviewMarkdownNode[] {
  switch (token.type) {
    case "fence":
    case "code_block": {
      const content = inlineMode
        ? token.content.replace(/\r?\n$/, "")
        : token.content;
      if (inlineMode) {
        return [
          elementNode(
            "code",
            { class: "md-inline-code md-code-block teff-review-block" },
            [textNode(content)],
          ),
        ];
      }
      return [
        elementNode("pre", { class: "md-code-block teff-review-block" }, [
          elementNode("code", { class: "teff-review-code" }, [textNode(content)]),
        ]),
      ];
    }
    case "hr":
      return inlineMode
        ? [
            elementNode("span", { class: "md-hr teff-review-block" }, [
              textNode("—"),
            ]),
          ]
        : [elementNode("hr", {}, [])];
    case "html_block":
      return token.content.length > 0 ? [textNode(token.content)] : [];
    case "inline":
      return convertInlineNodes(token.children ?? []);
    default:
      return token.content.length > 0 ? [textNode(token.content)] : [];
  }
}

function readBlockNodes(
  tokens: Token[],
  start: number,
  closeType: string | null,
  inlineMode: boolean,
): { nodes: ReviewMarkdownNode[]; next: number } {
  const nodes: ReviewMarkdownNode[] = [];
  let index = start;
  while (index < tokens.length) {
    const token = tokens[index];
    if (token === undefined) break;
    index += 1;
    if (closeType !== null && token.type === closeType) {
      return { nodes, next: index };
    }
    if (token.nesting === -1) {
      if (closeType !== null) return { nodes, next: index };
      continue;
    }
    let produced: ReviewMarkdownNode[] = [];
    if (token.type === "inline") {
      produced = convertInlineNodes(token.children ?? []);
    } else if (token.nesting === 1) {
      const childClose = closeTypeFor(token.type);
      if (childClose === null) {
        produced =
          token.content.length > 0 ? [textNode(token.content)] : [];
      } else {
        const nested = readBlockNodes(tokens, index, childClose, inlineMode);
        index = nested.next;
        produced = convertBlockContainer(token, nested.nodes, inlineMode);
      }
    } else {
      produced = convertBlockSelf(token, inlineMode);
    }
    if (produced.length > 0) {
      if (inlineMode && nodes.length > 0) nodes.push(textNode(" "));
      nodes.push(...produced);
    }
  }
  return { nodes, next: index };
}

/**
 * Parse Markdown into a safe node model. `inline` renders block wrappers as
 * inline spans so the result can be placed inside suggestion widgets.
 */
export function reviewMarkdownNodes(
  text: string,
  options: ReviewMarkdownOptions = {},
): ReviewMarkdownNode[] {
  if (text.length === 0) return [];
  const tokens = GFM_TOKENIZER.parse(text, {});
  if (options.breaks === true) {
    const applyBreaks = (list: Token[]): void => {
      for (const token of list) {
        if (token.type === "softbreak") {
          token.type = "hardbreak";
          token.tag = "br";
        }
        if (token.children !== null) applyBreaks(token.children);
      }
    };
    applyBreaks(tokens);
  }
  const inlineMode = options.inline ?? false;
  return readBlockNodes(tokens, 0, null, inlineMode).nodes;
}

interface RawCharSpan {
  rawStart: number;
  rawEnd: number;
}

const VOID_TAGS: Record<string, true> = { br: true, hr: true };

function renderedTextOfNodes(nodes: ReviewMarkdownNode[]): string {
  const parts: string[] = [];
  const walk = (list: ReviewMarkdownNode[]): void => {
    for (const node of list) {
      if (node.kind === "text") parts.push(node.text);
      else walk(node.children);
    }
  };
  walk(nodes);
  return parts.join("");
}

function alignRenderedToRaw(raw: string, rendered: string): RawCharSpan[] {
  const spans: RawCharSpan[] = [];
  let cursor = 0;
  for (let index = 0; index < rendered.length; index += 1) {
    const char = rendered.charAt(index);
    if (
      char === " " &&
      cursor < raw.length &&
      (raw.charAt(cursor) === "\n" || raw.charAt(cursor) === "\r")
    ) {
      const newlineLength =
        raw.charAt(cursor) === "\r" && raw.charAt(cursor + 1) === "\n"
          ? 2
          : 1;
      spans.push({ rawStart: cursor, rawEnd: cursor + newlineLength });
      cursor += newlineLength;
      continue;
    }
    const found = raw.indexOf(char, cursor);
    if (found === -1) {
      spans.push({ rawStart: cursor, rawEnd: cursor });
      continue;
    }
    let rawEnd = found + 1;
    if (char === "&") {
      const entity = /^&[#a-zA-Z0-9]+;/.exec(raw.slice(found, found + 12));
      if (entity !== null) rawEnd = found + entity[0].length;
    }
    spans.push({ rawStart: found, rawEnd });
    cursor = rawEnd;
  }
  return spans;
}

function renderedOffsetForRawCaret(
  raw: string,
  rawOffset: number,
  rendered: string,
): number {
  if (rawOffset <= 0 || rendered.length === 0) return 0;
  if (rawOffset >= raw.length) return rendered.length;
  const spans = alignRenderedToRaw(raw, rendered);
  let offset = 0;
  for (const span of spans) {
    if (span.rawStart < rawOffset) offset += 1;
    else break;
  }
  return offset;
}

function markdownOffsetForRenderedOffset(
  raw: string,
  rendered: string,
  renderedOffset: number,
): number {
  if (raw.length === 0) return 0;
  const spans = alignRenderedToRaw(raw, rendered);
  if (spans.length === 0) return raw.length;
  const clamped = Math.floor(renderedOffset);
  if (clamped <= 0) {
    return Math.min(spans[0]?.rawStart ?? 0, raw.length);
  }
  if (clamped >= spans.length) {
    return Math.min(spans[spans.length - 1]?.rawEnd ?? raw.length, raw.length);
  }
  const previous = spans[clamped - 1];
  return Math.min(previous?.rawEnd ?? raw.length, raw.length);
}

/**
 * Convert a raw Markdown replacement offset (e.g. an editor caret into the
 * draft string) to the visible-text offset in the rendered widget.
 */
export function markdownCaretToRenderedOffset(
  text: string,
  rawOffset: number,
): number {
  const rendered = renderedTextOfNodes(
    reviewMarkdownNodes(text, { inline: true }),
  );
  return renderedOffsetForRawCaret(text, rawOffset, rendered);
}

/**
 * Convert a visible-text offset inside a rendered suggestion widget (as
 * measured by `Range.toString().length` or the widget click helper) back to
 * the raw Markdown replacement offset used by editor caret/edit state.
 * Boundaries between rendered runs have left affinity: they return the raw
 * offset directly after the preceding rendered character, which stays inside
 * closing Markdown delimiters (e.g. `**bold**` visible offset 4 -> raw 6).
 * For plain text this is an identity mapping.
 */
export function renderedOffsetToMarkdownOffset(
  text: string,
  renderedOffset: number,
): number {
  const rendered = renderedTextOfNodes(
    reviewMarkdownNodes(text, { inline: true }),
  );
  return markdownOffsetForRenderedOffset(text, rendered, renderedOffset);
}

function textLengthOfNodes(nodes: ReviewMarkdownNode[]): number {
  let total = 0;
  for (const node of nodes) {
    if (node.kind === "text") total += node.text.length;
    else total += textLengthOfNodes(node.children);
  }
  return total;
}

function insertCaretAtModelOffset(
  nodes: ReviewMarkdownNode[],
  offset: number,
  caretAttrs: Record<string, string>,
): ReviewMarkdownNode[] {
  const caret = (): ReviewMarkdownNode =>
    elementNode("span", { ...caretAttrs }, []);
  if (nodes.length === 0) return [caret()];
  const result: ReviewMarkdownNode[] = [];
  let remaining = Math.max(0, offset);
  let inserted = false;
  for (const node of nodes) {
    if (inserted) {
      result.push(node);
      continue;
    }
    if (node.kind === "text") {
      if (remaining <= 0) {
        result.push(caret(), node);
        inserted = true;
        remaining = 0;
        continue;
      }
      if (remaining < node.text.length) {
        const before = node.text.slice(0, remaining);
        const after = node.text.slice(remaining);
        if (before.length > 0) result.push(textNode(before));
        result.push(caret());
        if (after.length > 0) result.push(textNode(after));
        inserted = true;
        remaining = 0;
        continue;
      }
      if (remaining === node.text.length) {
        result.push(node, caret());
        inserted = true;
        remaining = 0;
        continue;
      }
      result.push(node);
      remaining -= node.text.length;
      continue;
    }
    if (VOID_TAGS[node.tag] === true) {
      if (remaining <= 0) {
        result.push(caret(), node);
        inserted = true;
        remaining = 0;
        continue;
      }
      result.push(node);
      continue;
    }
    const length = textLengthOfNodes(node.children);
    if (remaining <= 0) {
      result.push(caret(), node);
      inserted = true;
      remaining = 0;
      continue;
    }
    if (remaining < length) {
      result.push(
        elementNode(
          node.tag,
          { ...node.attrs },
          insertCaretAtModelOffset(node.children, remaining, caretAttrs),
        ),
      );
      inserted = true;
      remaining = 0;
      continue;
    }
    result.push(node);
    remaining -= length;
  }
  if (!inserted) result.push(caret());
  return result;
}

/**
 * Render Markdown plus an inline caret element at the mapped position of a
 * raw caret offset. The caret is placed at the exact visible character when
 * the offset is inside text, and snaps to the nearest boundary when the raw
 * offset lies in Markdown syntax.
 */
export function reviewMarkdownNodesWithCaret(
  text: string,
  rawOffset: number,
  caretAttrs: Record<string, string>,
  options: ReviewMarkdownOptions = {},
): ReviewMarkdownNode[] {
  const nodes = reviewMarkdownNodes(text, options);
  const rendered = renderedTextOfNodes(nodes);
  const clamped = Math.min(Math.max(rawOffset, 0), text.length);
  const renderedOffset = renderedOffsetForRawCaret(text, clamped, rendered);
  return insertCaretAtModelOffset(nodes, renderedOffset, caretAttrs);
}

function toDomNode(node: ReviewMarkdownNode): Node {
  if (node.kind === "text") return document.createTextNode(node.text);
  const element = document.createElement(node.tag);
  for (const [name, value] of Object.entries(node.attrs)) {
    element.setAttribute(name, value);
  }
  for (const child of node.children) {
    element.appendChild(toDomNode(child));
  }
  return element;
}

function nodesToDomFragment(nodes: ReviewMarkdownNode[]): DocumentFragment {
  const fragment = document.createDocumentFragment();
  for (const node of nodes) {
    fragment.appendChild(toDomNode(node));
  }
  return fragment;
}

export function reviewMarkdownFragment(
  text: string,
  options: ReviewMarkdownOptions = {},
): DocumentFragment {
  return nodesToDomFragment(reviewMarkdownNodes(text, options));
}

export function appendReviewMarkdownNodes(
  target: HTMLElement,
  nodes: ReviewMarkdownNode[],
): void {
  target.appendChild(nodesToDomFragment(nodes));
}

export function appendReviewMarkdown(
  target: HTMLElement,
  text: string,
  options: ReviewMarkdownOptions = {},
): void {
  if (text.length === 0) return;
  target.appendChild(reviewMarkdownFragment(text, options));
}

export function replaceReviewMarkdown(
  target: HTMLElement,
  text: string,
  options: ReviewMarkdownOptions = {},
): void {
  target.replaceChildren(reviewMarkdownFragment(text, options));
}
