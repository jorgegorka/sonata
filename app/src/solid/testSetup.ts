// happy-dom 21 skips numeric zero instead of applying the DOMString conversion.
// Solid updates the existing text node on subsequent writes, as browsers allow.
const text = Object.getOwnPropertyDescriptor(Element.prototype, "textContent")!;
Object.defineProperty(Element.prototype, "textContent", {
  ...text,
  set(value) { text.set!.call(this, value == null ? "" : String(value)); },
});
