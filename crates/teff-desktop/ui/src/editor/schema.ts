// The editor edits exactly the accepted Markdown body B. Teff markers,
// footnotes, and metadata are owned by the Rust backend and never enter the
// ProseMirror document. A single text block keeps every body byte reachable.

import { Schema, type Node as ProseMirrorNode } from "prosemirror-model";

export const teffSchema = new Schema({
  nodes: {
    doc: { content: "paragraph" },
    paragraph: {
      group: "block",
      content: "text*",
      whitespace: "pre",
      parseDOM: [{ tag: "p", preserveWhitespace: "full" }],
      toDOM() {
        return ["p", { class: "teff-body" }, 0];
      },
    },
    text: { group: "inline" },
  },
  marks: {},
});

export function bodyToDoc(body: string): ProseMirrorNode {
  const paragraph =
    body.length > 0
      ? teffSchema.node("paragraph", null, [teffSchema.text(body)])
      : teffSchema.node("paragraph");
  return teffSchema.node("doc", null, [paragraph]);
}

export function docToBody(doc: ProseMirrorNode): string {
  return doc.firstChild?.textContent ?? "";
}

export function docBodyLength(doc: ProseMirrorNode): number {
  return doc.firstChild?.textContent.length ?? 0;
}
