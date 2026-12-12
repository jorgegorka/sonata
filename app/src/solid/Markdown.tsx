import { dynamic, type JSX } from "@solidjs/web";
import { createMemo, useContext } from "solid-js";
import { openUrl } from "@tauri-apps/plugin-opener";
import { unified } from "unified";
import remarkParse from "remark-parse";
import remarkGfm from "remark-gfm";
import remarkRehype from "remark-rehype";
import type { RootContent } from "hast";
import { linkAction } from "../links";
import { OpenLinkContext } from "./context";

const common = unified().use(remarkParse);
// Retain HTML as raw AST leaves so we can display the source as literal text.
// Nothing parses these leaves as markup or copies arbitrary node properties.
const standard = common().use(remarkRehype, { allowDangerousHtml: true }).freeze();
const gfm = common().use(remarkGfm).use(remarkRehype, { allowDangerousHtml: true }).freeze();
type Surface = "message" | "parts" | "hub" | "card";
const cardMarks = new Set(["strong", "em", "code", "del"]);
const tags = ["p", "em", "strong", "code", "del", "pre", "blockquote", "ul", "ol", "li", "table",
  "thead", "tbody", "tr", "th", "td", "h1", "h2", "h3", "h4", "h5", "h6", "sup", "section"] as const;

export function MessageLink(props: { href?: string; children: JSX.Element }) {
  const openInline = useContext(OpenLinkContext);
  const href = () => linkAction(props.href, { metaKey: false }) === "ignore" ? undefined : props.href;
  return <a href={href()} onClick={event => {
    event.preventDefault();
    const url = href();
    if (!url) return;
    if (linkAction(url, event) === "inline" && openInline) openInline(url);
    else void openUrl(url);
  }}>{props.children}</a>;
}

function nodeView(node: RootContent, surface: Surface): JSX.Element {
  if (node.type === "text" || node.type === "raw") return node.value;
  if (node.type !== "element") return null;
  const { tagName, properties } = node;
  const children = () => node.children.map(child => nodeView(child, surface));
  if (surface === "card" && !cardMarks.has(tagName)) return children();
  if (tagName === "a") return <MessageLink href={String(properties.href ?? "")}>{children()}</MessageLink>;
  if (tagName === "img") {
    const alt = String(properties.alt ?? "");
    const src = String(properties.src ?? "");
    if (surface === "hub" || !src || !/^https?:/i.test(src) && /^[^/?#]*:/.test(src)) return <span>{alt}</span>;
    return <img alt={alt} src={src} title={properties.title ? String(properties.title) : undefined} />;
  }
  if (tagName === "hr") return <hr />;
  if (tagName === "br") return <br />;
  if (tagName === "input") return <input type="checkbox" checked={!!properties.checked} disabled />;
  if (!tags.some(tag => tag === tagName)) return children();
  const Tag = dynamic(() => tagName as typeof tags[number]);
  return <Tag class={Array.isArray(properties.className) ? properties.className.join(" ") : undefined}
    start={typeof properties.start === "number" ? properties.start : undefined}
    align={properties.align === "left" || properties.align === "center" || properties.align === "right" ? properties.align : undefined}>
    {children()}
  </Tag>;
}

// Retain the parsed tree only while the owning immutable message is live.
// Reopening a drawer still mounts fresh DOM under the new layout and link context.
const cached = new WeakMap<object, Map<string, RootContent[]>>();
function parse(text: string, surface: Surface, owner?: object) {
  const parser = surface === "parts" ? standard : gfm;
  const read = () => parser.runSync(parser.parse(text)).children;
  if (!owner || surface !== "message") return read();
  let entries = cached.get(owner);
  if (!entries) cached.set(owner, entries = new Map());
  const existing = entries.get(text);
  if (existing) return existing;
  const nodes = read();
  entries.set(text, nodes);
  return nodes;
}

export function Markdown(props: { text: string; surface?: Surface; owner?: object }) {
  const content = createMemo(() => {
    const surface = props.surface ?? "message";
    return parse(props.text, surface, props.owner).map(node => nodeView(node, surface));
  });
  return <>{content()}</>;
}
