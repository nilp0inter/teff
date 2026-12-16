// GitHub-Flavored Markdown (GFM) schema, parser, and serializer extending
// prosemirror-markdown with strikethrough, task lists, and pipe tables while
// remaining 100% compatible with CommonMark round-trips.

import MarkdownIt from "markdown-it";
import type { Token } from "markdown-it";
import {
  MarkdownParser,
  MarkdownSerializer,
  defaultMarkdownParser,
  defaultMarkdownSerializer,
  schema as commonmarkSchema,
} from "prosemirror-markdown";
import {
  type MarkSpec,
  type Node as ProseMirrorNode,
  type NodeSpec,
  Schema,
} from "prosemirror-model";
import { tableNodes } from "prosemirror-tables";

const baseNodes = commonmarkSchema.spec.nodes;
const baseListItem = baseNodes.get("list_item")!;

const gfmListItem: NodeSpec = {
  ...baseListItem,
  attrs: {
    checked: { default: null },
  },
  parseDOM: [
    {
      tag: "li",
      getAttrs(dom) {
        if (!(dom instanceof HTMLElement)) return { checked: null };
        const attr = dom.getAttribute("data-checked");
        if (attr === "true") return { checked: true };
        if (attr === "false") return { checked: false };
        return { checked: null };
      },
    },
  ],
  toDOM(node) {
    const checked = node.attrs["checked"] as boolean | null;
    if (checked === null) {
      return ["li", 0];
    }
    return [
      "li",
      {
        class: "teff-task-item",
        "data-task-item": "true",
        "data-checked": String(checked),
      },
      0,
    ];
  },
};

const gfmTableNodes = tableNodes({
  tableGroup: "block",
  cellContent: "paragraph+",
  cellAttributes: {},
});

const nodesWithTaskList = baseNodes.update("list_item", gfmListItem);
const allNodes = nodesWithTaskList.append(gfmTableNodes);

const strikethroughMark: MarkSpec = {
  parseDOM: [
    { tag: "s" },
    { tag: "del" },
    {
      style: "text-decoration",
      getAttrs: (value) =>
        typeof value === "string" && value.includes("line-through") ? {} : false,
    },
  ],
  toDOM() {
    return ["del", 0];
  },
};

const allMarks = commonmarkSchema.spec.marks.addToEnd(
  "strikethrough",
  strikethroughMark,
);

export const GFM_SCHEMA = new Schema({
  nodes: allNodes,
  marks: allMarks,
});

function createGfmTokenizer(): InstanceType<typeof MarkdownIt> {
  const md = new MarkdownIt("default", {
    html: false,
    linkify: false,
  });

  // Wrap table header/body inline cells in paragraph tokens so they match
  // prosemirror-tables' `paragraph+` cell content expression.
  md.core.ruler.push("teff_table_cell_paragraphs", (state) => {
    const out: Token[] = [];
    const tokens = state.tokens;
    for (let index = 0; index < tokens.length; index += 1) {
      const token = tokens[index]!;
      out.push(token);
      if (token.type === "th_open" || token.type === "td_open") {
        const next = tokens[index + 1];
        if (next !== undefined && next.type === "inline") {
          const pOpen = new state.Token("paragraph_open", "p", 1);
          pOpen.map = next.map;
          const pClose = new state.Token("paragraph_close", "p", -1);
          out.push(pOpen, next, pClose);
          index += 1;
        }
      }
    }
    state.tokens = out;
  });

  // Detect GFM task list items (`- [ ] text` / `- [x] text`) and annotate
  // the enclosing `list_item_open` token.
  md.core.ruler.push("teff_task_lists", (state) => {
    const tokens = state.tokens;
    for (let index = 0; index + 2 < tokens.length; index += 1) {
      const open = tokens[index]!;
      const pOpen = tokens[index + 1]!;
      const inline = tokens[index + 2]!;
      if (
        open.type !== "list_item_open" ||
        pOpen.type !== "paragraph_open" ||
        inline.type !== "inline"
      ) {
        continue;
      }
      const match = /^\[([ xX])\]\s+/.exec(inline.content);
      if (match === null) continue;
      const checked = match[1]!.toLowerCase() === "x";
      open.attrSet("data-teff-checked", String(checked));
      const prefixLen = match[0].length;
      inline.content = inline.content.slice(prefixLen);
      if (inline.children !== null && inline.children.length > 0) {
        const firstChild = inline.children[0]!;
        if (
          firstChild.type === "text" &&
          firstChild.content.startsWith(match[0])
        ) {
          firstChild.content = firstChild.content.slice(prefixLen);
        }
      }
    }
  });

  return md;
}

export const GFM_TOKENIZER = createGfmTokenizer();

export const GFM_PARSER = new MarkdownParser(GFM_SCHEMA, GFM_TOKENIZER, {
  ...defaultMarkdownParser.tokens,
  list_item: {
    block: "list_item",
    getAttrs(token) {
      const checked = token.attrGet("data-teff-checked");
      if (checked === "true") return { checked: true };
      if (checked === "false") return { checked: false };
      return { checked: null };
    },
  },
  s: { mark: "strikethrough" },
  table: { block: "table" },
  thead: { ignore: true },
  tbody: { ignore: true },
  tr: { block: "table_row" },
  th: { block: "table_header" },
  td: { block: "table_cell" },
});

function serializeCellInline(cell: ProseMirrorNode): string {
  const parts: string[] = [];
  cell.forEach((child) => {
    const text = GFM_SERIALIZER.serialize(
      GFM_SCHEMA.node("doc", null, [child]),
    ).trim();
    if (text.length > 0) parts.push(text);
  });
  return parts
    .join(" ")
    .replace(/\r?\n+/g, " ")
    .replace(/\|/g, "\\|");
}

export const GFM_SERIALIZER = new MarkdownSerializer(
  {
    ...defaultMarkdownSerializer.nodes,
    list_item(state, node) {
      const checked = node.attrs["checked"] as boolean | null;
      if (checked !== null) {
        state.write(checked ? "[x] " : "[ ] ");
      }
      state.renderContent(node);
    },
    table(state, node) {
      const rows: string[][] = [];
      node.forEach((row) => {
        const cells: string[] = [];
        row.forEach((cell) => {
          cells.push(serializeCellInline(cell));
        });
        rows.push(cells);
      });
      if (rows.length === 0) return;
      const columnCount = Math.max(1, ...rows.map((row) => row.length));
      const padRow = (cells: string[]): string => {
        const padded = Array.from(
          { length: columnCount },
          (_, index) => cells[index] ?? "",
        );
        return `| ${padded.join(" | ")} |`;
      };
      const header = rows[0] ?? [];
      state.write(padRow(header));
      state.write("\n");
      state.write(
        `| ${Array.from({ length: columnCount }, () => "---").join(" | ")} |`,
      );
      for (let index = 1; index < rows.length; index += 1) {
        state.write("\n");
        state.write(padRow(rows[index]!));
      }
      state.closeBlock(node);
    },
    table_row() {
      // Handled by `table`.
    },
    table_header() {
      // Handled by `table`.
    },
    table_cell() {
      // Handled by `table`.
    },
  },
  {
    ...defaultMarkdownSerializer.marks,
    strikethrough: {
      open: "~~",
      close: "~~",
      mixable: true,
      expelEnclosingWhitespace: true,
    },
  },
);
